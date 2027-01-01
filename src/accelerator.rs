#[cfg(any(feature = "cuda", feature = "rocm"))]
use std::ffi::{CStr, c_char, c_int};
#[cfg(any(feature = "cuda", feature = "rocm"))]
use std::ptr::NonNull;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use clap::ValueEnum;
use serde::Deserialize;

use crate::config::{Anchor, CompiledCondition, CompiledFilter, climate_cost};
use crate::domain::{Dimension, project_to_nether};
#[cfg(any(feature = "cuda", feature = "rocm"))]
use crate::i18n::tr_gpu_backend_message;
use crate::i18n::{is_zh, tr};
use crate::native::{
    self, GpuBiomePredicate, GpuBudget, GpuCandidate, GpuPairPredicate, GpuPredicate,
    GpuSpawnConfig, GpuStructureConfig,
};

#[cfg(all(feature = "cuda", feature = "rocm"))]
compile_error!("cuda and rocm features cannot be enabled simultaneously");

#[cfg(any(feature = "cuda", feature = "rocm"))]
const ERROR_CAPACITY: usize = 512;
#[cfg(any(feature = "cuda", feature = "rocm"))]
const DEVICE_NAME_CAPACITY: usize = 256;

const GPU_ANCHOR_ORIGIN: i32 = 0;
const GPU_ANCHOR_SPAWN: i32 = 1;
const GPU_ANCHOR_NETHER_SPAWN: i32 = 2;
const GPU_ANCHOR_COORDINATES: i32 = 3;
const GPU_ANCHOR_END_GATEWAY: i32 = 4;
const GPU_ANCHOR_SPAWN_BIOME: i32 = 5;
const GPU_PLACEMENT_END_DISTANCE: i32 = 1;
const GPU_END_LEGACY: i32 = 1;
const GPU_END_PRE_117: i32 = 2;
const GPU_END_MODERN: i32 = 3;
const GPU_END_118: i32 = 4;

// Mirror city_terrain's ChunkPrimer, Perlin and rotation transitions.
// These are independent of village and stronghold support.
fn end_surface_profile(version: native::Version) -> i32 {
    let mut parts = version.name.split('.');
    match (
        parts.next(),
        parts.next().and_then(|s| s.parse::<u32>().ok()),
    ) {
        (Some("1"), Some(..=12)) => GPU_END_LEGACY,
        (Some("1"), Some(13..=16)) => GPU_END_PRE_117,
        (Some("1"), Some(17..=18)) => GPU_END_118,
        (Some("1" | "26"), Some(_)) => GPU_END_MODERN,
        _ => 0,
    }
}

// Random-spread kinds from abi.h. Older Nether layouts have separate kinds.
const GPU_PLACEMENT_FORTRESS: i32 = 5;
const GPU_PLACEMENT_BASTION: i32 = 6;
const GPU_DENSITY_SCALE: u128 = 1_u128 << 32;
const GPU_PAIR_GROUPED: u32 = 1 << 31;
const GPU_PAIR_ANCHOR_SPAWN: u32 = 1 << 30;
const GPU_PAIR_ANCHOR_NETHER_SPAWN: u32 = 1 << 29;
const GPU_PAIR_SHIFT_MASK: u32 = 31;
const GPU_NETHER_COORDINATE_SHIFT: u32 = 3;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, ValueEnum)]
#[serde(rename_all = "snake_case")]
pub enum AcceleratorKind {
    #[default]
    Auto,
    Cpu,
    Cuda,
    #[serde(alias = "hip")]
    #[value(alias = "hip")]
    Rocm,
}

impl AcceleratorKind {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Cpu => "cpu",
            Self::Cuda => "cuda",
            Self::Rocm => "rocm",
        }
    }
}

#[derive(Debug, Clone)]
pub struct AcceleratorInfo {
    pub backend: &'static str,
    pub device: Option<u32>,
    pub device_name: Option<String>,
    pub note: Option<String>,
    pub predicate_count: usize,
}

impl AcceleratorInfo {
    pub fn description(&self) -> String {
        let description = match self.device {
            Some(device) => {
                let name = self
                    .device_name
                    .as_deref()
                    .map(|name| format!(" ({name})"))
                    .unwrap_or_default();
                if is_zh() {
                    format!(
                        "{}:{device}{name}，{} 个保守预筛选条件",
                        self.backend, self.predicate_count
                    )
                } else {
                    format!(
                        "{}:{device}{name}, {} conservative prefilter predicates",
                        self.backend, self.predicate_count
                    )
                }
            }
            None => self.backend.to_owned(),
        };
        match &self.note {
            Some(note) => {
                if is_zh() {
                    format!("{description}（{note}）")
                } else {
                    format!("{description} ({note})")
                }
            }
            None => description,
        }
    }
}

#[derive(Debug)]
struct LayerNether {
    id: i32,
    radius: u32,
    scan: u32,
}

// The native refinement radius is ceil(sqrt(2)*axis) on both generators.
fn square_extent(radius: u32) -> u32 {
    (u64::from(radius).pow(2) / 2).isqrt() as u32
}

fn layer_extent(radius: u32) -> i32 {
    square_extent(radius).div_ceil(8) as i32
}

// For each possible integer z, intersect the allowed x intervals. The
// same projected spawn must reach every required, unique viable start.
fn common_nether_anchor(starts: &[(i32, i32, u32)], x: i32, z: i32, extent: i32) -> bool {
    starts.is_empty()
        || (z - extent..=z + extent).any(|row| {
            let (mut lo, mut hi) = (x - extent, x + extent);
            for &(cx, cz, radius) in starts {
                let dz = row.abs_diff(cz);
                if dz > radius {
                    return false;
                }
                let dx = (u64::from(radius).pow(2) - u64::from(dz).pow(2)).isqrt() as i32;
                lo = lo.max(cx - dx);
                hi = hi.min(cx + dx);
                if lo > hi {
                    return false;
                }
            }
            true
        })
}

#[derive(Debug)]
pub struct GpuPlan {
    version: native::Version,
    pub(crate) configs: Vec<GpuStructureConfig>,
    pub(crate) predicates: Vec<GpuPredicate>,
    biomes: Vec<GpuBiomePredicate>,
    coarse_predicates: Option<Vec<GpuPredicate>>,
    outer_coarse_predicates: Option<Vec<GpuPredicate>>,
    outer_pair_predicates: Vec<GpuPairPredicate>,
    pre_spawn_predicates: Vec<GpuPredicate>,
    pair_predicates: Vec<GpuPairPredicate>,
    layer_nether: Vec<LayerNether>,
    needs_spawn: bool,
}

impl GpuPlan {
    pub(crate) fn compile(filter: &CompiledFilter) -> Result<Self> {
        let mut plan = Self {
            version: filter.version,
            configs: Vec::new(),
            predicates: Vec::new(),
            biomes: Vec::new(),
            coarse_predicates: None,
            outer_coarse_predicates: None,
            outer_pair_predicates: Vec::new(),
            pre_spawn_predicates: Vec::new(),
            pair_predicates: Vec::new(),
            layer_nether: Vec::new(),
            needs_spawn: false,
        };
        for condition in filter.requirements.iter() {
            plan.collect_required(condition)?;
        }
        plan.require_distinct_nether_starts();
        plan.optimize_predicate_order();
        plan.prepare_coarse_predicates()?;
        plan.prepare_outer_coarse_predicates()?;
        plan.prepare_pre_spawn_filter()?;
        // Spawn climate is consumed inside the estimator. The remaining
        // disks are individually schedulable, even with multiple structures.
        plan.biomes.sort_by_key(|p| {
            (
                p.anchor_kind != GPU_ANCHOR_SPAWN_BIOME,
                climate_cost(&p.bounds, p.radius),
                p.anchor_kind,
                p.anchor_x,
                p.anchor_z,
                p.bounds.min_p,
                p.bounds.max_p,
            )
        });
        plan.biomes.dedup();
        plan.needs_spawn |= plan
            .biomes
            .iter()
            .any(|p| matches!(p.anchor_kind, GPU_ANCHOR_SPAWN | GPU_ANCHOR_SPAWN_BIOME));
        Ok(plan)
    }

    fn collect_required(&mut self, condition: &CompiledCondition) -> Result<()> {
        match condition {
            CompiledCondition::SpawnBiome { targets } if self.version.gpu_spawn => {
                if let Some(bounds) = native::gpu_biome_bounds(self.version, targets)
                    && let Some(radius) = native::spawn_refinement_radius(self.version)?
                {
                    self.biomes.push(GpuBiomePredicate {
                        bounds,
                        radius: square_extent(radius),
                        anchor_kind: GPU_ANCHOR_SPAWN_BIOME,
                        ..Default::default()
                    });
                }
            }
            CompiledCondition::BiomeNear {
                dimension: Dimension::Overworld,
                targets,
                anchor,
                radius,
                y_min,
                y_max,
                min_count,
                ..
            } if *min_count > 0 && self.version.gpu_spawn => {
                let (anchor_kind, anchor_x, anchor_z) = match anchor {
                    Anchor::Origin => (GPU_ANCHOR_ORIGIN, 0, 0),
                    Anchor::Coordinates { x, z } => (GPU_ANCHOR_COORDINATES, *x, *z),
                    Anchor::Spawn => (GPU_ANCHOR_SPAWN, 0, 0),
                    _ => return Ok(()),
                };
                if let Some(predicate) =
                    native::gpu_biome_config(self.version, targets, *y_min, *y_max, *radius)
                {
                    self.biomes.push(GpuBiomePredicate {
                        anchor_kind,
                        anchor_x,
                        anchor_z,
                        ..predicate
                    });
                }
            }
            CompiledCondition::StructureNear {
                targets,
                anchor,
                radius,
                min_count,
                ..
            } if *min_count > 0 => {
                let configs = targets
                    .iter()
                    .map(|target| native::gpu_structure_config(self.version, target.id))
                    .collect::<Result<Vec<_>>>()?;
                if configs.iter().all(Option::is_some) {
                    // A layer-based search can rule out a basalt-delta
                    // bastion before generating the Overworld biome map.
                    if !self.version.gpu_spawn
                        && matches!(anchor, Anchor::NetherSpawn)
                        && let [target] = targets.as_slice()
                        && matches!(target.name.as_str(), "bastion_remnant" | "fortress")
                        && let [Some(config)] = configs.as_slice()
                        && *radius <= config.region_size as u32 * 16
                        && let Some(bound) = native::spawn_origin_radius(self.version)?
                    {
                        self.layer_nether.push(LayerNether {
                            id: target.id,
                            radius: *radius,
                            scan: *radius + bound.div_ceil(8) + 2,
                        });
                    }
                    self.push_predicate(
                        configs.into_iter().flatten(),
                        *anchor,
                        *radius,
                        *min_count,
                    )?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn push_predicate(
        &mut self,
        configs: impl Iterator<Item = GpuStructureConfig>,
        anchor: Anchor,
        radius: u32,
        minimum: u64,
    ) -> Result<()> {
        let (anchor_kind, anchor_x, anchor_z, radius) = match anchor {
            Anchor::Origin => (GPU_ANCHOR_ORIGIN, 0, 0, radius),
            Anchor::Spawn => {
                self.needs_spawn = true;
                (GPU_ANCHOR_SPAWN, 0, 0, radius)
            }
            Anchor::NetherSpawn => {
                self.needs_spawn = true;
                (GPU_ANCHOR_NETHER_SPAWN, 0, 0, radius)
            }
            Anchor::EndGateway => {
                let Some(margin) = native::end_gateway_gpu_margin(self.version)? else {
                    return Ok(());
                };
                let radius = radius.checked_add(margin).ok_or_else(|| {
                    anyhow!(
                        "{}",
                        tr(
                            "End gateway GPU envelope radius overflow",
                            "末地折跃门 GPU 包络半径溢出",
                        )
                    )
                })?;
                // The gateway vector is seed-dependent. Pass its margin in
                // the unused x slot so the ray test can recover the query disk.
                (GPU_ANCHOR_END_GATEWAY, i32::try_from(margin)?, 0, radius)
            }
            Anchor::Coordinates { x, z } => (GPU_ANCHOR_COORDINATES, x, z, radius),
        };
        let offset = u32::try_from(self.configs.len()).context(tr(
            "GPU structure config count exceeds u32",
            "GPU 结构配置数量超出 u32",
        ))?;
        self.configs.extend(configs);
        let end = u32::try_from(self.configs.len()).context(tr(
            "GPU structure config count exceeds u32",
            "GPU 结构配置数量超出 u32",
        ))?;
        let count = end.checked_sub(offset).ok_or_else(|| {
            anyhow!(
                "{}",
                tr(
                    "GPU structure config range overflow",
                    "GPU 结构配置范围溢出"
                )
            )
        })?;
        if count == 0 {
            bail!(
                "{}",
                tr(
                    "internal error: GPU prefilter predicate has no structure configs",
                    "内部错误：GPU 预筛选条件没有结构配置",
                )
            );
        }
        self.predicates.push(GpuPredicate {
            config_offset: offset,
            config_count: count,
            radius,
            anchor_kind,
            anchor_x,
            anchor_z,
            minimum,
        });
        Ok(())
    }

    fn prepare_coarse_predicates(&mut self) -> Result<()> {
        if !self.needs_spawn || self.predicates.is_empty() {
            return Ok(());
        }
        let Some(spawn_radius) = native::spawn_refinement_radius(self.version)? else {
            return Ok(());
        };
        // floor(x / 8) 在每个轴上最多再引入不足 1 格的取整误差；
        // 用 2 格覆盖二维误差的欧氏长度（sqrt(2)）。
        let nether_radius = spawn_radius.div_ceil(8).checked_add(2).ok_or_else(|| {
            anyhow!(
                "{}",
                tr(
                    "Nether spawn refinement radius overflow",
                    "下界出生点细化半径溢出",
                )
            )
        })?;
        let mut coarse = self.spawn_predicates();
        expand_spawn_predicates(
            &mut coarse,
            spawn_radius,
            nether_radius,
            tr("GPU coarse filter", "GPU 粗筛"),
        )?;
        coarse.sort_by_key(|predicate| predicate_order_key(&self.configs, predicate));
        self.coarse_predicates = Some(coarse);
        Ok(())
    }

    fn prepare_outer_coarse_predicates(&mut self) -> Result<()> {
        if self.coarse_predicates.is_none() {
            return Ok(());
        }
        let Some(config) = native::gpu_spawn_config(self.version)? else {
            return Ok(());
        };
        let Some(refinement_radius) = native::spawn_refinement_radius(self.version)? else {
            return Ok(());
        };
        let spawn_radius = config
            .inner_radius
            .checked_add(config.output_rounding_radius)
            .and_then(|radius| radius.checked_add(refinement_radius))
            .ok_or_else(|| {
                anyhow!(
                    "{}",
                    tr(
                        "GPU outer spawn envelope radius overflow",
                        "GPU 外层出生点包络半径溢出",
                    )
                )
            })?;
        let nether_radius = spawn_radius.div_ceil(8).checked_add(2).ok_or_else(|| {
            anyhow!(
                "{}",
                tr(
                    "GPU outer Nether spawn envelope radius overflow",
                    "GPU 外层下界出生点包络半径溢出",
                )
            )
        })?;
        let mut predicates = self.spawn_predicates();
        expand_spawn_predicates(
            &mut predicates,
            spawn_radius,
            nether_radius,
            tr("GPU outer coarse filter", "GPU 外层粗筛"),
        )?;
        predicates.sort_by_key(|predicate| predicate_order_key(&self.configs, predicate));
        self.outer_pair_predicates = build_same_anchor_pairs(
            &self.configs,
            &self.predicates,
            spawn_radius,
            nether_radius,
            true,
        );
        append_grouped_cross_dimension_pairs(
            &mut self.outer_pair_predicates,
            &self.configs,
            &self.predicates,
            spawn_radius,
            true,
        );
        self.outer_coarse_predicates = Some(predicates);
        Ok(())
    }

    // Modern fortress placement enumerates the full shared grid. Each viable
    // bastion displaces one fortress. Count the strongest contained bastion
    // requirement once, even if several selectors describe the same start.
    fn require_distinct_nether_starts(&mut self) {
        let single = |p: &GpuPredicate, kind| {
            p.anchor_kind == GPU_ANCHOR_NETHER_SPAWN
                && p.config_count == 1
                && self.configs[p.config_offset as usize].kind == kind
        };
        let bastions = self
            .predicates
            .iter()
            .copied()
            .filter(|p| single(p, GPU_PLACEMENT_BASTION))
            .collect::<Vec<_>>();
        for fortress in &mut self.predicates {
            if !single(fortress, GPU_PLACEMENT_FORTRESS) {
                continue;
            }
            let grid = self.configs[fortress.config_offset as usize];
            let required = bastions
                .iter()
                .filter(|b| b.radius <= fortress.radius)
                .filter(|b| {
                    let other = self.configs[b.config_offset as usize];
                    (grid.salt, grid.region_size, grid.chunk_range)
                        == (other.salt, other.region_size, other.chunk_range)
                })
                .map(|b| b.minimum)
                .max()
                .unwrap_or(0);
            fortress.minimum = fortress.minimum.saturating_add(required);
        }
    }

    fn optimize_predicate_order(&mut self) {
        let configs = &self.configs;
        self.predicates
            .sort_by_key(|predicate| predicate_order_key(configs, predicate));
    }

    fn spawn_predicates(&self) -> Vec<GpuPredicate> {
        self.predicates
            .iter()
            .copied()
            .filter(spawn_dependent)
            .collect()
    }

    fn prepare_pre_spawn_filter(&mut self) -> Result<()> {
        // 固定坐标、原点和折跃门不需要出生点。即使旧版没有包络也先执行它们。
        self.pre_spawn_predicates.extend(
            self.predicates
                .iter()
                .copied()
                .filter(|p| !spawn_dependent(p)),
        );
        if !self.needs_spawn {
            return Ok(());
        }
        let Some(spawn_radius) = native::spawn_origin_radius(self.version)? else {
            return Ok(());
        };
        let nether_radius = spawn_radius.div_ceil(8) + 2;
        let mut envelopes = self.spawn_predicates();
        expand_spawn_predicates(
            &mut envelopes,
            spawn_radius,
            nether_radius,
            tr("GPU pre-spawn filter", "GPU 出生点前预筛"),
        )?;
        for predicate in &mut envelopes {
            predicate.anchor_kind = GPU_ANCHOR_ORIGIN;
        }
        envelopes.sort_by_key(|predicate| predicate_order_key(&self.configs, predicate));
        self.pre_spawn_predicates.extend(envelopes);

        self.pair_predicates = build_same_anchor_pairs(
            &self.configs,
            &self.predicates,
            spawn_radius,
            nether_radius,
            false,
        );

        append_grouped_cross_dimension_pairs(
            &mut self.pair_predicates,
            &self.configs,
            &self.predicates,
            spawn_radius,
            false,
        );
        Ok(())
    }

    pub const fn needs_spawn(&self) -> bool {
        self.needs_spawn
    }

    pub const fn has_coarse_stage(&self) -> bool {
        self.coarse_predicates.is_some()
    }

    pub const fn has_outer_coarse_stage(&self) -> bool {
        self.outer_coarse_predicates.is_some()
    }

    pub const fn has_pre_spawn_stage(&self) -> bool {
        !self.pre_spawn_predicates.is_empty() || !self.pair_predicates.is_empty()
    }

    pub(crate) fn cpu_pre_spawn_matches(&self, seed: i64) -> bool {
        native::pre_spawn_matches(
            seed,
            &self.configs,
            &self.pre_spawn_predicates,
            &self.pair_predicates,
        )
    }

    // Run the same inner envelope before the CPU spiral. The native context
    // keeps the estimate (and legacy biome map) for the subsequent spawn call.
    pub(crate) fn cpu_coarse_matches(
        &self,
        seed: i64,
        context: &mut native::NativeContext,
    ) -> Result<bool> {
        let Some(coarse) = &self.coarse_predicates else {
            return Ok(true);
        };
        let mut unique = Vec::new();
        for p in &self.layer_nether {
            let scan = context.find_structure(p.id, 0, 0, p.scan, 2, true)?;
            if scan.found == 0 {
                return Ok(false);
            }
            // Multiple starts give alternatives. Never constrain the
            // anchor to the first hit in a truncated scan.
            if scan.found == 1 {
                let pos = scan.hits[0].position;
                unique.push((pos.x, pos.z, p.radius));
            }
        }
        if !unique.is_empty()
            && let Some(radius) = native::spawn_origin_radius(self.version)?
            && !common_nether_anchor(&unique, 0, 0, layer_extent(radius))
        {
            return Ok(false);
        }
        let pos = context.estimated_spawn()?;
        let nether = (project_to_nether(pos.x), project_to_nether(pos.z));
        if !unique.is_empty()
            && let Some(radius) = native::spawn_refinement_radius(self.version)?
            && !common_nether_anchor(&unique, nether.0, nether.1, layer_extent(radius))
        {
            return Ok(false);
        }
        Ok(coarse.iter().all(|p| {
            let (anchor_x, anchor_z) = if p.anchor_kind == GPU_ANCHOR_NETHER_SPAWN {
                nether
            } else {
                (pos.x, pos.z)
            };
            let fixed = GpuPredicate {
                anchor_kind: GPU_ANCHOR_COORDINATES,
                anchor_x,
                anchor_z,
                ..*p
            };
            native::pre_spawn_matches(seed, &self.configs, &[fixed], &[])
        }))
    }
}

fn spawn_dependent(predicate: &GpuPredicate) -> bool {
    matches!(
        predicate.anchor_kind,
        GPU_ANCHOR_SPAWN | GPU_ANCHOR_NETHER_SPAWN
    )
}

fn expand_spawn_predicates(
    predicates: &mut [GpuPredicate],
    spawn_radius: u32,
    nether_radius: u32,
    stage: &str,
) -> Result<()> {
    for predicate in predicates {
        let expansion = match predicate.anchor_kind {
            GPU_ANCHOR_SPAWN => spawn_radius,
            GPU_ANCHOR_NETHER_SPAWN => nether_radius,
            _ => 0,
        };
        predicate.radius = predicate.radius.checked_add(expansion).ok_or_else(|| {
            if is_zh() {
                anyhow!("{stage}半径溢出")
            } else {
                anyhow!("{stage} radius overflow")
            }
        })?;
    }
    Ok(())
}

fn build_same_anchor_pairs(
    configs: &[GpuStructureConfig],
    predicates: &[GpuPredicate],
    spawn_radius: u32,
    nether_radius: u32,
    candidate_relative: bool,
) -> Vec<GpuPairPredicate> {
    let mut pairs = Vec::new();
    for (anchor_kind, anchor_radius, candidate_anchor_flag) in [
        (GPU_ANCHOR_SPAWN, spawn_radius, GPU_PAIR_ANCHOR_SPAWN),
        (
            GPU_ANCHOR_NETHER_SPAWN,
            nether_radius,
            GPU_PAIR_ANCHOR_NETHER_SPAWN,
        ),
    ] {
        let anchored = predicates
            .iter()
            .filter(|predicate| {
                predicate.anchor_kind == anchor_kind
                    && predicate_supports_pair_filter(configs, predicate)
            })
            .collect::<Vec<_>>();
        for left_index in 0..anchored.len() {
            for right_index in left_index + 1..anchored.len() {
                let left = anchored[left_index];
                let right = anchored[right_index];
                let mut pair = GpuPairPredicate {
                    left_config_offset: left.config_offset,
                    left_config_count: left.config_count,
                    right_config_offset: right.config_offset,
                    right_config_count: right.config_count,
                    left_radius: left.radius,
                    right_radius: right.radius,
                    anchor_radius,
                    left_coordinate_shift: if candidate_relative {
                        candidate_anchor_flag
                    } else {
                        0
                    },
                };
                if pair_left_scan_score(configs, &pair, false)
                    > pair_left_scan_score(configs, &pair, true)
                {
                    std::mem::swap(&mut pair.left_config_offset, &mut pair.right_config_offset);
                    std::mem::swap(&mut pair.left_config_count, &mut pair.right_config_count);
                    std::mem::swap(&mut pair.left_radius, &mut pair.right_radius);
                }
                if pair_is_selective(configs, &pair) {
                    pairs.push(pair);
                }
            }
        }
    }
    pairs.sort_by_key(|predicate| pair_density_score(configs, predicate));
    pairs
}

fn append_grouped_cross_dimension_pairs(
    pairs: &mut Vec<GpuPairPredicate>,
    configs: &[GpuStructureConfig],
    predicates: &[GpuPredicate],
    spawn_radius: u32,
    candidate_relative: bool,
) {
    let flags = GPU_PAIR_GROUPED
        | if candidate_relative {
            GPU_PAIR_ANCHOR_SPAWN
        } else {
            0
        };
    let make_pair = |pivot: &GpuPredicate, right: &GpuPredicate| GpuPairPredicate {
        left_config_offset: pivot.config_offset,
        left_config_count: pivot.config_count,
        right_config_offset: right.config_offset,
        right_config_count: right.config_count,
        left_radius: pivot.radius,
        right_radius: right.radius,
        anchor_radius: spawn_radius,
        left_coordinate_shift: flags
            | if right.anchor_kind == GPU_ANCHOR_NETHER_SPAWN {
                GPU_NETHER_COORDINATE_SHIFT
            } else {
                0
            },
    };
    let eligible = predicates
        .iter()
        .filter(|p| spawn_dependent(p) && predicate_supports_pair_filter(configs, p))
        .collect::<Vec<_>>();
    // Any Spawn + NetherSpawn pair suffices. Choose one common pivot so all
    // grouped tests constrain the same possible Overworld placement.
    let Some(pivot) = eligible
        .iter()
        .copied()
        .filter(|p| p.anchor_kind == GPU_ANCHOR_SPAWN)
        .filter_map(|left| {
            let best = eligible
                .iter()
                .copied()
                .filter(|p| p.anchor_kind == GPU_ANCHOR_NETHER_SPAWN)
                .map(|right| make_pair(left, right))
                .filter(|pair| pair_is_selective(configs, pair))
                .map(|pair| pair_density_score(configs, &pair))
                .min()?;
            Some((best, left))
        })
        .min_by_key(|(score, _)| *score)
        .map(|(_, left)| left)
    else {
        return;
    };
    let mut grouped = eligible
        .into_iter()
        .filter(|right| right.config_offset != pivot.config_offset)
        .map(|right| make_pair(pivot, right))
        .filter(|pair| pair_is_selective(configs, pair))
        .collect::<Vec<_>>();
    // Sharing one pivot for every right side implies each individual
    // same-anchor pair, including those whose cheaper scan was reversed.
    // Offsets uniquely identify the predicates in this plan.
    pairs.retain(|pair| {
        !grouped.iter().any(|group| {
            let left = pair.left_config_offset;
            let right = pair.right_config_offset;
            group.left_coordinate_shift & GPU_PAIR_SHIFT_MASK == 0
                && ((left == group.left_config_offset && right == group.right_config_offset)
                    || (right == group.left_config_offset && left == group.right_config_offset))
        })
    });
    grouped.sort_by_key(|pair| pair_density_score(configs, pair));
    pairs.extend(grouped);
}

fn config_density(configs: &[GpuStructureConfig], offset: u32, count: u32) -> u128 {
    let start = offset as usize;
    let end = start + count as usize;
    configs[start..end].iter().fold(0_u128, |total, config| {
        let region_span = config.region_size as u128 * 16;
        let region_area = region_span * region_span;
        total.saturating_add(GPU_DENSITY_SCALE.div_ceil(region_area))
    })
}

fn predicate_density_score(configs: &[GpuStructureConfig], predicate: &GpuPredicate) -> u128 {
    // 随机分区放置在圆形范围内的期望候选数与 radius² / region_area 成正比。
    // 分数仅用于 AND 短路顺序；使用定点比例避免浮点排序的不确定性。
    let density = config_density(configs, predicate.config_offset, predicate.config_count);
    let radius = u128::from(predicate.radius);
    let minimum = u128::from(predicate.minimum.max(1));
    radius.saturating_mul(radius).saturating_mul(density) / minimum
}

fn predicate_supports_pair_filter(
    configs: &[GpuStructureConfig],
    predicate: &GpuPredicate,
) -> bool {
    let start = predicate.config_offset as usize;
    let end = start + predicate.config_count as usize;
    configs[start..end]
        .iter()
        .all(|config| config.kind != native::GPU_PLACEMENT_STRONGHOLD)
}

fn predicate_order_key(configs: &[GpuStructureConfig], predicate: &GpuPredicate) -> (bool, u128) {
    // Concentric rings require sequential trigonometry per seed. Evaluate
    // cheaper random-spread predicates first so most candidates short-circuit.
    (
        !predicate_supports_pair_filter(configs, predicate),
        predicate_density_score(configs, predicate),
    )
}

fn pair_left_scan_score(
    configs: &[GpuStructureConfig],
    predicate: &GpuPairPredicate,
    swapped: bool,
) -> u128 {
    let (offset, count, radius) = if swapped {
        (
            predicate.right_config_offset,
            predicate.right_config_count,
            predicate.right_radius,
        )
    } else {
        (
            predicate.left_config_offset,
            predicate.left_config_count,
            predicate.left_radius,
        )
    };
    let envelope = u128::from(predicate.anchor_radius) + u128::from(radius);
    envelope
        .saturating_mul(envelope)
        .saturating_mul(config_density(configs, offset, count))
}

fn pair_right_scan_score(configs: &[GpuStructureConfig], predicate: &GpuPairPredicate) -> u128 {
    let shift = predicate.left_coordinate_shift & GPU_PAIR_SHIFT_MASK;
    let scale = 1_u128 << shift;
    let pair_radius = if shift == 0 {
        u128::from(predicate.left_radius) + u128::from(predicate.right_radius)
    } else {
        u128::from(predicate.left_radius).div_ceil(scale) + u128::from(predicate.right_radius) + 2
    };
    pair_radius
        .saturating_mul(pair_radius)
        .saturating_mul(config_density(
            configs,
            predicate.right_config_offset,
            predicate.right_config_count,
        ))
}

fn pair_is_selective(configs: &[GpuStructureConfig], pair: &GpuPairPredicate) -> bool {
    // Beyond two region widths the right disk covers ~12 regions. For
    // cross-dimension scans also skip dense pivots (e.g. per-chunk treasure).
    // Omitting an optional necessary test can only keep more candidates.
    let projected = pair.left_coordinate_shift & GPU_PAIR_SHIFT_MASK != 0;
    let right = pair_right_scan_score(configs, pair);
    if projected {
        right < GPU_DENSITY_SCALE
            && pair_left_scan_score(configs, pair, false) < 64 * GPU_DENSITY_SCALE
    } else {
        right < 4 * GPU_DENSITY_SCALE
    }
}

fn pair_density_score(configs: &[GpuStructureConfig], predicate: &GpuPairPredicate) -> u128 {
    // Keep fractional region counts when ranking small projected radii.
    let left = pair_left_scan_score(configs, predicate, false);
    let right = pair_right_scan_score(configs, predicate);
    left.saturating_mul(right)
}

pub(crate) struct CaveGrids {
    index: usize,
    plan: Arc<GpuPlan>,
    words: Vec<u32>,
}

impl CaveGrids {
    pub fn for_query(&self, slot: usize, condition: &CompiledCondition) -> Option<&[u32]> {
        let p = &self.plan.biomes[self.index];
        let CompiledCondition::BiomeNear {
            dimension: Dimension::Overworld,
            targets,
            anchor,
            radius,
            y_min,
            y_max,
            ..
        } = condition
        else {
            return None;
        };
        let anchor_matches = match anchor {
            Anchor::Origin => p.anchor_kind == GPU_ANCHOR_ORIGIN,
            Anchor::Spawn => p.anchor_kind == GPU_ANCHOR_SPAWN,
            Anchor::Coordinates { x, z } => {
                p.anchor_kind == GPU_ANCHOR_COORDINATES && (*x, *z) == (p.anchor_x, p.anchor_z)
            }
            _ => false,
        };
        if !anchor_matches
            || *radius != p.radius
            || targets.len() != 1
            || targets[0].id != p.cave.biome_id
            || y_min.div_euclid(4) != p.cave.qy_min
            || y_max.div_euclid(4) != p.cave.qy_max
        {
            return None;
        }
        let stride = p.cave.mask_words as usize;
        self.words.get(slot * stride..(slot + 1) * stride)
    }
}

// The estimator, outer indices and refinement are one dependent chain.
// Only standalone necessary masks enter the two reorderable queues.
const LOW_YIELD_BATCHES: u8 = 3;
const REPROBE_BATCHES: u8 = 16;

#[derive(Default)]
pub(crate) struct StageFeedback {
    cost: f64,
    rejection: f64,
    low_yield: u8,
    cooldown: u8,
}

impl StageFeedback {
    pub(crate) fn active(&mut self) -> bool {
        if self.cooldown == 0 {
            return true;
        }
        self.cooldown -= 1;
        false
    }

    pub(crate) fn observe(
        &mut self,
        n: usize,
        rejected: usize,
        elapsed: Duration,
        validation_ns: f64,
        reusable: bool,
    ) {
        let cost = elapsed.as_nanos().max(1) as f64 / n as f64;
        let rejection = rejected as f64 / n as f64;
        let weight = if self.cost == 0.0 { 1.0 } else { 0.25 };
        self.cost += weight * (cost - self.cost);
        self.rejection += weight * (rejection - self.rejection);
        // The cave grid also reduces the CPU cost of surviving candidates.
        // A zero-reject grid is not necessarily redundant.
        if !reusable && rejection <= 0.005 && rejection * validation_ns < cost {
            self.low_yield += 1;
            if self.low_yield >= LOW_YIELD_BATCHES {
                self.cooldown = REPROBE_BATCHES;
                self.low_yield = LOW_YIELD_BATCHES - 1;
            }
        } else {
            self.low_yield = 0;
        }
    }

    pub(crate) fn log_pause(&self, label: impl FnOnce() -> String) {
        if self.cooldown == REPROBE_BATCHES {
            let name = label();
            if is_zh() {
                eprintln!("GPU 暂停低收益阶段 {name}，跳过 {REPROBE_BATCHES} 批后复测");
            } else {
                eprintln!(
                    "GPU skipping low-yield stage {name} for {REPROBE_BATCHES} batches before probing"
                );
            }
        }
    }

    fn score(&self) -> f64 {
        self.cost / self.rejection.max(f64::EPSILON)
    }
}

pub(crate) struct GpuStage {
    // None reuses the primary context; its identity must survive sorting.
    backend: Option<BackendContext>,
    biome: Option<usize>,
    pub(crate) feedback: StageFeedback,
}

impl GpuStage {
    fn new(backend: Option<BackendContext>, biome: Option<usize>) -> Self {
        Self {
            backend,
            biome,
            feedback: StageFeedback::default(),
        }
    }

    fn reset(&mut self, plan: &GpuPlan) {
        self.feedback = StageFeedback::default();
        let Some(i) = self.biome else { return };
        let p = &plan.biomes[i];
        // A surface box spanning the climate origin on every axis often
        // admits the whole spawn disk after several placement filters.
        // Let CPU validation handle the first batch, then measure normally.
        if plan.predicates.len() > 1
            && p.anchor_kind == GPU_ANCHOR_SPAWN
            && p.cave.count == 0
            && p.bounds.min_p.iter().all(|&v| v < 0)
            && p.bounds.max_p.iter().all(|&v| v > 0)
        {
            self.feedback.cooldown = 1;
        }
    }

    pub(crate) fn filter(
        &mut self,
        primary: &mut BackendContext,
        plan: &Arc<GpuPlan>,
        candidates: &[GpuCandidate],
        matches: &mut Vec<u8>,
        grids: &mut Option<CaveGrids>,
    ) -> Result<()> {
        let grid = self
            .biome
            .filter(|&i| grids.is_none() && plan.biomes[i].cave.mask_words > 0);
        let mut words = grid.map_or_else(Vec::new, |i| {
            vec![0; plan.biomes[i].cave.mask_words as usize * candidates.len()]
        });
        self.backend
            .as_mut()
            .unwrap_or(primary)
            .filter_into(candidates, matches, &mut words)?;
        if let Some(index) = grid {
            *grids = Some(CaveGrids {
                plan: Arc::clone(plan),
                index,
                words,
            });
        }
        Ok(())
    }

    pub(crate) fn label(&self) -> String {
        self.biome.map_or_else(
            || tr("placement", "结构放置").to_owned(),
            |i| format!("{} #{i}", tr("climate", "气候")),
        )
    }
}

pub(crate) struct StageQueue {
    stages: Vec<GpuStage>,
}

impl StageQueue {
    fn new(stages: Vec<GpuStage>) -> Self {
        Self { stages }
    }

    pub fn stages(&mut self) -> &mut [GpuStage] {
        &mut self.stages
    }

    pub fn finish(&mut self, progress: bool) {
        // A downstream mask with no inputs has no measured score yet.
        for measured in self
            .stages
            .chunk_by_mut(|a, b| a.feedback.cost > 0.0 && b.feedback.cost > 0.0)
        {
            let first = measured[0].biome;
            measured.sort_by(|a, b| a.feedback.score().total_cmp(&b.feedback.score()));
            if progress && measured[0].biome != first {
                let order = measured
                    .iter()
                    .map(GpuStage::label)
                    .collect::<Vec<_>>()
                    .join(" → ");
                eprintln!("{} {order}", tr("GPU filter order", "GPU 预筛顺序"));
            }
        }
    }
}

pub enum SearchAccelerator {
    Cpu(AcceleratorInfo),
    Gpu {
        info: AcceleratorInfo,
        plan: Arc<GpuPlan>,
        cache_stride: usize,
        backend: BackendContext,
        coarse_backend: Option<BackendContext>,
        outer_coarse_backend: Option<BackendContext>,
        queues: Box<[StageQueue; 2]>,
    },
}

impl SearchAccelerator {
    pub fn prepare(
        requested: AcceleratorKind,
        requested_device: Option<u32>,
        filter: &CompiledFilter,
        limit_mb: Option<std::num::NonZeroU32>,
        batch_size: &mut usize,
    ) -> Result<Self> {
        if requested == AcceleratorKind::Cpu {
            if requested_device.is_some() {
                bail!(
                    "{}",
                    tr(
                        "--gpu-device cannot be used with --accelerator cpu",
                        "--gpu-device 不能与 --accelerator cpu 同时使用",
                    )
                );
            }
            return Ok(Self::cpu(None));
        }

        let mut plan = GpuPlan::compile(filter)?;
        // Only device plans use the optional End surface kernel.
        for config in &mut plan.configs {
            if config.flags & GPU_PLACEMENT_END_DISTANCE != 0 {
                config.reserved = end_surface_profile(plan.version);
            }
        }
        if plan.predicates.is_empty() && plan.biomes.is_empty() {
            let reason = tr(
                "no structure placement or biome climate predicates can be safely offloaded",
                "当前条件没有可安全下推的结构放置或生物群系气候筛选",
            );
            return if requested == AcceleratorKind::Auto {
                Ok(Self::cpu(Some(reason.to_owned())))
            } else if is_zh() {
                bail!("无法启用 {}：{reason}", requested.label())
            } else {
                bail!("cannot enable {}: {reason}", requested.label())
            };
        }

        let Some(compiled) = compiled_backend() else {
            if requested != AcceleratorKind::Auto {
                bail!(
                    "{}",
                    tr(
                        "this binary does not include a GPU backend; rebuild with `cargo build --release --features cuda` for CUDA or `cargo build --release --features rocm` for ROCm/HIP",
                        "当前二进制未包含 GPU 后端；CUDA 请使用 `cargo build --release --features cuda`，ROCm/HIP 请使用 `cargo build --release --features rocm`",
                    )
                );
            }
            return Ok(Self::cpu(Some(
                tr(
                    "this binary was built without a CUDA/ROCm backend",
                    "当前二进制未编译 CUDA/ROCm 后端",
                )
                .to_owned(),
            )));
        };
        if requested != AcceleratorKind::Auto && requested != compiled {
            if is_zh() {
                bail!(
                    "当前二进制包含 {} 后端，不能使用 --accelerator {}",
                    compiled.label(),
                    requested.label()
                );
            } else {
                bail!(
                    "this binary includes the {} backend, cannot use --accelerator {}",
                    compiled.label(),
                    requested.label()
                );
            }
        }

        let count = match BackendContext::device_count() {
            Ok(count) => count,
            Err(error) if requested == AcceleratorKind::Auto => {
                let note = if is_zh() {
                    format!("{} 运行时不可用：{error:#}", compiled.label())
                } else {
                    format!("{} runtime unavailable: {error:#}", compiled.label())
                };
                return Ok(Self::cpu(Some(note)));
            }
            Err(error) => return Err(error),
        };
        if count == 0 {
            let reason = if is_zh() {
                format!("没有检测到 {} 设备", compiled.label())
            } else {
                format!("no {} devices detected", compiled.label())
            };
            return if requested == AcceleratorKind::Auto {
                Ok(Self::cpu(Some(reason)))
            } else {
                bail!("{reason}")
            };
        }
        let device = requested_device.unwrap_or(0);
        if device >= count {
            if is_zh() {
                bail!(
                    "GPU 设备索引 {device} 超出范围；{} 后端检测到 {count} 个设备",
                    compiled.label()
                );
            } else {
                bail!(
                    "GPU device index {device} out of range; {} backend detected {count} devices",
                    compiled.label()
                );
            }
        }
        let (device_name, device_note) = match BackendContext::device_name(device) {
            Ok(name) => (Some(name), None),
            Err(error) => (
                None,
                Some(if is_zh() {
                    format!("无法读取设备名称，但设备初始化成功：{error:#}")
                } else {
                    format!("failed to read device name, but device initialized: {error:#}")
                }),
            ),
        };
        let spawn_config = (plan.needs_spawn() || !plan.biomes.is_empty())
            .then(|| native::gpu_spawn_config(plan.version))
            .transpose()?
            .flatten();
        let backends = match (|| -> Result<_> {
            let mut exact = if plan.needs_spawn() {
                plan.spawn_predicates()
            } else {
                plan.predicates.clone()
            };
            // Modern placement masks are cheaper than End surface noise.
            // Layer-based searches benefit from the opposite order.
            if plan.has_outer_coarse_stage() {
                plan.pre_spawn_predicates.retain(|p| {
                    if p.anchor_kind == GPU_ANCHOR_END_GATEWAY {
                        exact.push(*p);
                        false
                    } else {
                        true
                    }
                });
            }
            let mut budget = GpuBudget::new(limit_mb);
            // A context needs at least one predicate. Reserve the primary
            // for placement and/or fused spawn climate, otherwise give it
            // the first area scan. Do not run a spawn-only mask as a disk.
            let fused = plan
                .biomes
                .first()
                .is_some_and(|p| p.anchor_kind == GPU_ANCHOR_SPAWN_BIOME);
            let primary_biomes = usize::from(fused || exact.is_empty());
            let backend = BackendContext::create_with_spawn(
                device,
                &plan.configs,
                &exact,
                &[],
                spawn_config.as_ref(),
                &plan.biomes[..primary_biomes],
                &mut budget,
            )?;
            let mut create = |predicates: &[GpuPredicate], pairs: &[GpuPairPredicate]| {
                BackendContext::create_with_spawn(
                    device,
                    &plan.configs,
                    predicates,
                    pairs,
                    None,
                    &[],
                    &mut budget,
                )
            };
            let coarse_backend = plan
                .coarse_predicates
                .as_ref()
                .filter(|_| spawn_config.is_some())
                .map(|predicates| create(predicates, &[]))
                .transpose()?;
            let outer_coarse_backend = plan
                .outer_coarse_predicates
                .as_ref()
                .map(|predicates| create(predicates, &plan.outer_pair_predicates))
                .transpose()?;
            let pre_spawn_backend = (plan.needs_spawn() && plan.has_pre_spawn_stage())
                .then(|| create(&plan.pre_spawn_predicates, &plan.pair_predicates))
                .transpose()?;
            let mut early = Vec::new();
            let mut late = Vec::new();
            if let Some(pre) = pre_spawn_backend {
                early.push(GpuStage::new(Some(pre), None));
            }
            if !exact.is_empty() {
                late.push(GpuStage::new(None, None));
            }
            for (i, biome) in plan.biomes.iter().enumerate().skip(usize::from(fused)) {
                let context = (i >= primary_biomes)
                    .then(|| {
                        BackendContext::create_with_spawn(
                            device,
                            &[],
                            &[],
                            &[],
                            spawn_config.as_ref(),
                            std::slice::from_ref(biome),
                            &mut budget,
                        )
                    })
                    .transpose()?;
                let queue = if plan.needs_spawn()
                    && biome.anchor_kind != GPU_ANCHOR_SPAWN
                    && biome.cave.mask_words == 0
                {
                    &mut early
                } else {
                    &mut late
                };
                queue.push(GpuStage::new(context, Some(i)));
            }
            #[cfg(any(feature = "cuda", feature = "rocm"))]
            {
                let mut contexts = [
                    Some(&backend),
                    coarse_backend.as_ref(),
                    outer_coarse_backend.as_ref(),
                ]
                .into_iter()
                .flatten()
                .chain(
                    early
                        .iter()
                        .chain(&late)
                        .filter_map(|stage| stage.backend.as_ref()),
                )
                .map(|ctx| ctx.raw.as_ptr())
                .collect::<Vec<_>>();
                let capacity = unsafe {
                    mcseed_gpu_configure_memory(
                        contexts.as_mut_ptr(),
                        contexts.len(),
                        budget,
                        *batch_size,
                    )
                };
                if capacity == 0 {
                    bail!(
                        "{}",
                        tr(
                            "GPU memory budget too small for batch buffers",
                            "GPU 显存预算不足以分配批缓冲区"
                        )
                    );
                }
                *batch_size = capacity;
            }
            #[cfg(not(any(feature = "cuda", feature = "rocm")))]
            let _ = batch_size;
            Ok((
                backend,
                coarse_backend,
                outer_coarse_backend,
                Box::new([StageQueue::new(early), StageQueue::new(late)]),
                if plan.has_outer_coarse_stage() {
                    budget.cache_stride
                } else {
                    0
                },
            ))
        })() {
            Ok(backends) => backends,
            Err(error) if requested == AcceleratorKind::Auto => {
                let note = if is_zh() {
                    format!("{} 初始化失败：{error:#}", compiled.label())
                } else {
                    format!("{} initialization failed: {error:#}", compiled.label())
                };
                return Ok(Self::cpu(Some(note)));
            }
            Err(error) => return Err(error),
        };
        let device_note = if !plan.biomes.is_empty() {
            let climate = tr("biome climate filter", "生物群系气候预筛");
            Some(
                device_note.map_or_else(|| climate.to_owned(), |note| format!("{note}, {climate}")),
            )
        } else {
            device_note
        };
        Ok(Self::Gpu {
            info: AcceleratorInfo {
                backend: compiled.label(),
                device: Some(device),
                device_name,
                note: device_note,
                predicate_count: plan.predicates.len()
                    + plan.pair_predicates.len()
                    + plan.biomes.len(),
            },
            plan: Arc::new(plan),
            backend: backends.0,
            coarse_backend: backends.1,
            outer_coarse_backend: backends.2,
            queues: backends.3,
            cache_stride: backends.4,
        })
    }

    fn cpu(note: Option<String>) -> Self {
        Self::Cpu(AcceleratorInfo {
            backend: "cpu",
            device: None,
            device_name: None,
            note,
            predicate_count: 0,
        })
    }

    pub const fn info(&self) -> &AcceleratorInfo {
        match self {
            Self::Cpu(info) | Self::Gpu { info, .. } => info,
        }
    }

    pub const fn gpu_cache_stride(&self) -> Option<usize> {
        match self {
            Self::Gpu { cache_stride, .. } => Some(*cache_stride),
            Self::Cpu(_) => None,
        }
    }

    pub const fn is_gpu(&self) -> bool {
        matches!(self, Self::Gpu { .. })
    }

    pub fn has_biome_filter(&self) -> bool {
        matches!(self, Self::Gpu { plan, .. } if !plan.biomes.is_empty())
    }

    pub fn has_spawn_climate(&self) -> bool {
        matches!(self, Self::Gpu { plan, .. }
            if plan.biomes.first().is_some_and(|p| p.anchor_kind == GPU_ANCHOR_SPAWN_BIOME))
    }

    pub fn needs_spawn(&self) -> bool {
        match self {
            Self::Gpu { plan, .. } => plan.needs_spawn(),
            Self::Cpu(_) => false,
        }
    }

    // With at least one expected start per required hit in the search
    // disk, a single placement mask usually rejects little after the inner
    // envelope. Keep the surface context on the validating worker instead.
    pub fn refine_during_validation(&self) -> bool {
        let Self::Gpu { plan, .. } = self else {
            return false;
        };
        if self.has_spawn_climate() && plan.biomes.len() == 1 && !plan.has_outer_coarse_stage() {
            return true;
        }
        let [p] = plan.predicates.as_slice() else {
            return false;
        };
        p.anchor_kind == GPU_ANCHOR_SPAWN
            && plan.biomes.is_empty()
            && self.has_gpu_spawn_estimator()
            && predicate_supports_pair_filter(&plan.configs, p)
            && predicate_density_score(&plan.configs, p) as f64 * std::f64::consts::PI
                >= GPU_DENSITY_SCALE as f64
    }

    pub fn layer_spawn_plan(&self) -> Option<&Arc<GpuPlan>> {
        match self {
            Self::Gpu { plan, .. }
                if plan.has_coarse_stage() && !self.has_gpu_spawn_estimator() =>
            {
                Some(plan)
            }
            _ => None,
        }
    }

    pub fn has_pre_spawn_stage(&self) -> bool {
        match self {
            Self::Gpu { queues, .. } => !queues[0].stages.is_empty(),
            Self::Cpu(_) => false,
        }
    }

    pub fn has_outer_coarse_stage(&self) -> bool {
        match self {
            Self::Gpu { plan, .. } => plan.has_outer_coarse_stage(),
            Self::Cpu(_) => false,
        }
    }

    pub fn has_gpu_spawn_estimator(&self) -> bool {
        match self {
            Self::Gpu { backend, plan, .. } => plan.needs_spawn() && backend.has_spawn_estimator(),
            Self::Cpu(_) => false,
        }
    }

    pub fn estimate_spawns(&mut self, candidates: &[GpuCandidate]) -> Result<Vec<GpuCandidate>> {
        match self {
            Self::Gpu { backend, .. } => backend.estimate_spawns(candidates),
            Self::Cpu(_) => bail!(
                "{}",
                tr(
                    "GPU spawn pipeline is unavailable",
                    "GPU 出生点流水线不可用"
                )
            ),
        }
    }

    /// Keep estimates resident until the matching coarse kernel has consumed them.
    /// No indices requests an outer scan. Inner indices refer to the last outer batch.
    pub fn spawn_filter(
        &mut self,
        candidates: &mut [GpuCandidate],
        indices: Option<&[u32]>,
        matches: &mut Vec<u8>,
    ) -> Result<()> {
        if self.has_spawn_climate()
            && !self.has_outer_coarse_stage()
            && let Self::Gpu { backend, .. } = self
        {
            return backend.spawn_filter(backend, candidates, None, matches);
        }
        let Self::Gpu {
            backend,
            outer_coarse_backend: Some(outer),
            coarse_backend: Some(inner),
            ..
        } = self
        else {
            bail!(
                "{}",
                tr(
                    "GPU spawn pipeline is unavailable",
                    "GPU 出生点流水线不可用"
                )
            );
        };
        let plan = if indices.is_some() { inner } else { outer };
        backend.spawn_filter(plan, candidates, indices, matches)
    }

    pub fn has_independent_stages(&self) -> bool {
        matches!(self, Self::Gpu { queues, .. } if queues.iter().any(|queue| queue.stages.len() > 1))
    }

    pub fn begin_search(&mut self) {
        if let Self::Gpu { plan, queues, .. } = self {
            for queue in queues.iter_mut() {
                // A warmup or tuning trial must not suppress a formal stage.
                queue.stages.sort_by_key(|stage| stage.biome);
                for stage in &mut queue.stages {
                    stage.reset(plan);
                }
            }
        }
    }

    pub fn stages(
        &mut self,
        early: bool,
    ) -> Result<(&mut BackendContext, &Arc<GpuPlan>, &mut StageQueue)> {
        match self {
            Self::Gpu {
                backend,
                plan,
                queues,
                ..
            } => Ok((backend, plan, &mut queues[usize::from(!early)])),
            Self::Cpu(_) => bail!(
                "{}",
                tr(
                    "CPU search invoked GPU prefilter",
                    "CPU 搜索调用了 GPU 预筛选"
                )
            ),
        }
    }
}

const fn compiled_backend() -> Option<AcceleratorKind> {
    #[cfg(feature = "cuda")]
    {
        return Some(AcceleratorKind::Cuda);
    }
    #[cfg(feature = "rocm")]
    {
        return Some(AcceleratorKind::Rocm);
    }
    #[allow(unreachable_code)]
    None
}

#[cfg(any(feature = "cuda", feature = "rocm"))]
#[repr(C)]
struct RawBackendContext {
    _private: [u8; 0],
}

#[cfg(any(feature = "cuda", feature = "rocm"))]
unsafe extern "C" {
    fn mcseed_gpu_device_count(
        count: *mut c_int,
        error: *mut c_char,
        error_capacity: usize,
    ) -> c_int;
    fn mcseed_gpu_device_name(
        device: c_int,
        name: *mut c_char,
        name_capacity: usize,
        error: *mut c_char,
        error_capacity: usize,
    ) -> c_int;
    fn mcseed_gpu_context_create(
        device: c_int,
        configs: *const GpuStructureConfig,
        config_count: usize,
        predicates: *const GpuPredicate,
        predicate_count: usize,
        pair_predicates: *const GpuPairPredicate,
        pair_predicate_count: usize,
        spawn_config: *const GpuSpawnConfig,
        biomes: *const GpuBiomePredicate,
        biome_count: usize,
        budget: *mut GpuBudget,
        error: *mut c_char,
        error_capacity: usize,
    ) -> *mut RawBackendContext;
    fn mcseed_gpu_configure_memory(
        contexts: *mut *mut RawBackendContext,
        count: usize,
        budget: GpuBudget,
        requested: usize,
    ) -> usize;
    fn mcseed_gpu_context_destroy(context: *mut RawBackendContext);
    fn mcseed_gpu_filter(
        context: *mut RawBackendContext,
        candidates: *const GpuCandidate,
        candidate_count: usize,
        matches: *mut u8,
        grids: *mut u32,
        grid_words: usize,
        error: *mut c_char,
        error_capacity: usize,
    ) -> c_int;
    fn mcseed_gpu_spawn_filter(
        context: *mut RawBackendContext,
        plan: *const RawBackendContext,
        candidates: *mut GpuCandidate,
        state_indices: *const u32,
        candidate_count: usize,
        matches: *mut u8,
        error: *mut c_char,
        error_capacity: usize,
    ) -> c_int;
    fn mcseed_gpu_estimate_spawns(
        context: *mut RawBackendContext,
        candidates: *const GpuCandidate,
        candidate_count: usize,
        estimates: *mut GpuCandidate,
        error: *mut c_char,
        error_capacity: usize,
    ) -> c_int;
    #[cfg(test)]
    fn mcseed_gpu_estimate_spawn_outer(
        context: *mut RawBackendContext,
        candidates: *const GpuCandidate,
        candidate_count: usize,
        estimates: *mut GpuCandidate,
        error: *mut c_char,
        error_capacity: usize,
    ) -> c_int;
    #[cfg(test)]
    fn mcseed_gpu_refine_cached_spawn_estimates(
        context: *mut RawBackendContext,
        candidates: *const GpuCandidate,
        state_indices: *const u32,
        candidate_count: usize,
        estimates: *mut GpuCandidate,
        error: *mut c_char,
        error_capacity: usize,
    ) -> c_int;
}

#[cfg(any(feature = "cuda", feature = "rocm"))]
pub(crate) struct BackendContext {
    raw: NonNull<RawBackendContext>,
    spawn_estimator: bool,
}

#[cfg(not(any(feature = "cuda", feature = "rocm")))]
pub(crate) struct BackendContext;

#[cfg(any(feature = "cuda", feature = "rocm"))]
impl BackendContext {
    fn device_count() -> Result<u32> {
        let mut count = 0;
        let mut error = error_buffer();
        let status =
            unsafe { mcseed_gpu_device_count(&mut count, error.as_mut_ptr(), error.len()) };
        ensure_backend_status(status, &error, tr("detect GPU devices", "检测 GPU 设备"))?;
        u32::try_from(count).context(tr(
            "GPU backend returned negative device count",
            "GPU 后端返回了负设备数量",
        ))
    }

    fn device_name(device: u32) -> Result<String> {
        let device = c_int::try_from(device)
            .context(tr("GPU device index exceeds i32", "GPU 设备索引超出 i32"))?;
        let mut name = [0 as c_char; DEVICE_NAME_CAPACITY];
        let mut error = error_buffer();
        let status = unsafe {
            mcseed_gpu_device_name(
                device,
                name.as_mut_ptr(),
                name.len(),
                error.as_mut_ptr(),
                error.len(),
            )
        };
        ensure_backend_status(
            status,
            &error,
            tr("read GPU device name", "读取 GPU 设备名称"),
        )?;
        Ok(unsafe { CStr::from_ptr(name.as_ptr()) }
            .to_string_lossy()
            .into_owned())
    }

    #[cfg(test)]
    fn create(
        device: u32,
        configs: &[GpuStructureConfig],
        predicates: &[GpuPredicate],
        pair_predicates: &[GpuPairPredicate],
    ) -> Result<Self> {
        Self::create_with_spawn(
            device,
            configs,
            predicates,
            pair_predicates,
            None,
            &[],
            &mut GpuBudget::new(None),
        )
    }

    fn create_with_spawn(
        device: u32,
        configs: &[GpuStructureConfig],
        predicates: &[GpuPredicate],
        pair_predicates: &[GpuPairPredicate],
        spawn_config: Option<&GpuSpawnConfig>,
        biomes: &[GpuBiomePredicate],
        budget: &mut GpuBudget,
    ) -> Result<Self> {
        let device = c_int::try_from(device)
            .context(tr("GPU device index exceeds i32", "GPU 设备索引超出 i32"))?;
        let mut error = error_buffer();
        let predicates_pointer = if predicates.is_empty() {
            std::ptr::null()
        } else {
            predicates.as_ptr()
        };
        let pair_predicates_pointer = if pair_predicates.is_empty() {
            std::ptr::null()
        } else {
            pair_predicates.as_ptr()
        };
        let spawn_config_pointer = spawn_config.map_or(std::ptr::null(), std::ptr::from_ref);
        let raw = unsafe {
            mcseed_gpu_context_create(
                device,
                configs.as_ptr(),
                configs.len(),
                predicates_pointer,
                predicates.len(),
                pair_predicates_pointer,
                pair_predicates.len(),
                spawn_config_pointer,
                biomes.as_ptr(),
                biomes.len(),
                budget,
                error.as_mut_ptr(),
                error.len(),
            )
        };
        let raw = NonNull::new(raw).ok_or_else(|| {
            if is_zh() {
                anyhow!("创建 GPU 上下文失败：{}", error_message(&error))
            } else {
                anyhow!("failed to create GPU context: {}", error_message(&error))
            }
        })?;
        Ok(Self {
            raw,
            spawn_estimator: spawn_config.is_some(),
        })
    }

    const fn has_spawn_estimator(&self) -> bool {
        self.spawn_estimator
    }

    fn filter_into(
        &mut self,
        candidates: &[GpuCandidate],
        matches: &mut Vec<u8>,
        grids: &mut [u32],
    ) -> Result<()> {
        matches.resize(candidates.len(), 0);
        let mut error = error_buffer();
        let status = unsafe {
            mcseed_gpu_filter(
                self.raw.as_ptr(),
                candidates.as_ptr(),
                candidates.len(),
                matches.as_mut_ptr(),
                if grids.is_empty() {
                    std::ptr::null_mut()
                } else {
                    grids.as_mut_ptr()
                },
                grids.len(),
                error.as_mut_ptr(),
                error.len(),
            )
        };
        ensure_backend_status(status, &error, tr("run GPU prefilter", "执行 GPU 预筛选"))?;
        Self::validate_mask(matches)
    }

    fn spawn_filter(
        &self,
        plan: &Self,
        candidates: &mut [GpuCandidate],
        indices: Option<&[u32]>,
        matches: &mut Vec<u8>,
    ) -> Result<()> {
        if indices.is_some_and(|slots| slots.len() != candidates.len()) {
            bail!(
                "{}",
                tr(
                    "GPU spawn state index count mismatch",
                    "GPU 出生点状态索引数量不一致"
                )
            );
        }
        matches.resize(candidates.len(), 0);
        let mut error = error_buffer();
        // Both contexts are created on the same device. All copies and kernels
        // finish before the FFI call returns, including the pageable fallback.
        let status = unsafe {
            mcseed_gpu_spawn_filter(
                self.raw.as_ptr(),
                plan.raw.as_ptr(),
                candidates.as_mut_ptr(),
                indices.map_or(std::ptr::null(), <[u32]>::as_ptr),
                candidates.len(),
                matches.as_mut_ptr(),
                error.as_mut_ptr(),
                error.len(),
            )
        };
        ensure_backend_status(
            status,
            &error,
            tr("run GPU spawn filter", "执行 GPU 出生点筛选"),
        )?;
        Self::validate_mask(matches)
    }

    fn validate_mask(matches: &[u8]) -> Result<()> {
        if matches.iter().any(|value| *value > 1) {
            bail!(
                "{}",
                tr(
                    "GPU prefilter returned invalid boolean value",
                    "GPU 预筛选返回了无效布尔值",
                )
            );
        }
        Ok(())
    }
}

#[cfg(any(feature = "cuda", feature = "rocm"))]
impl BackendContext {
    #[cfg(test)]
    fn filter(&mut self, candidates: &[GpuCandidate]) -> Result<Vec<u8>> {
        let mut matches = Vec::new();
        self.filter_into(candidates, &mut matches, &mut [])?;
        Ok(matches)
    }

    fn estimate_spawns(&mut self, candidates: &[GpuCandidate]) -> Result<Vec<GpuCandidate>> {
        self.run_spawn_estimator(
            candidates,
            mcseed_gpu_estimate_spawns,
            tr("run GPU spawn estimation", "执行 GPU 出生点估算"),
        )
    }

    #[cfg(test)]
    fn estimate_spawn_outer(&mut self, candidates: &[GpuCandidate]) -> Result<Vec<GpuCandidate>> {
        self.run_spawn_estimator(
            candidates,
            mcseed_gpu_estimate_spawn_outer,
            tr("run GPU outer spawn estimation", "执行 GPU 外层出生点估算"),
        )
    }

    #[cfg(test)]
    fn refine_spawn_estimates(
        &mut self,
        candidates: &[GpuCandidate],
        state_indices: &[u32],
    ) -> Result<Vec<GpuCandidate>> {
        if !self.spawn_estimator {
            bail!(
                "{}",
                tr(
                    "GPU spawn estimation is not enabled for this context",
                    "当前 GPU 上下文未启用出生点估算",
                )
            );
        }
        if candidates.len() != state_indices.len() {
            bail!(
                "{}",
                tr(
                    "GPU inner spawn candidate count mismatches cached state index count",
                    "GPU 内层出生点候选数与缓存状态索引数不一致",
                )
            );
        }
        let mut estimates = candidates.to_vec();
        let mut error = error_buffer();
        let status = unsafe {
            mcseed_gpu_refine_cached_spawn_estimates(
                self.raw.as_ptr(),
                candidates.as_ptr(),
                state_indices.as_ptr(),
                candidates.len(),
                estimates.as_mut_ptr(),
                error.as_mut_ptr(),
                error.len(),
            )
        };
        ensure_backend_status(
            status,
            &error,
            tr("run GPU inner spawn refinement", "执行 GPU 内层出生点细化"),
        )?;
        if estimates
            .iter()
            .zip(candidates)
            .any(|(estimate, candidate)| estimate.seed != candidate.seed)
        {
            bail!(
                "{}",
                tr(
                    "GPU inner spawn refinement altered candidate seed order",
                    "GPU 内层出生点细化改变了候选种子顺序",
                )
            );
        }
        Ok(estimates)
    }

    fn run_spawn_estimator(
        &mut self,
        candidates: &[GpuCandidate],
        estimator: unsafe extern "C" fn(
            *mut RawBackendContext,
            *const GpuCandidate,
            usize,
            *mut GpuCandidate,
            *mut c_char,
            usize,
        ) -> c_int,
        operation: &str,
    ) -> Result<Vec<GpuCandidate>> {
        if !self.spawn_estimator {
            bail!(
                "{}",
                tr(
                    "GPU spawn estimation is not enabled for this context",
                    "当前 GPU 上下文未启用出生点估算",
                )
            );
        }
        let mut estimates = candidates.to_vec();
        let mut error = error_buffer();
        let status = unsafe {
            estimator(
                self.raw.as_ptr(),
                candidates.as_ptr(),
                candidates.len(),
                estimates.as_mut_ptr(),
                error.as_mut_ptr(),
                error.len(),
            )
        };
        ensure_backend_status(status, &error, operation)?;
        if estimates
            .iter()
            .zip(candidates)
            .any(|(estimate, candidate)| estimate.seed != candidate.seed)
        {
            if is_zh() {
                bail!("{operation}改变了候选种子顺序");
            } else {
                bail!("{operation} altered candidate seed order");
            }
        }
        Ok(estimates)
    }
}

#[cfg(not(any(feature = "cuda", feature = "rocm")))]
impl BackendContext {
    fn device_count() -> Result<u32> {
        bail!(
            "{}",
            tr(
                "this binary does not include a GPU backend",
                "当前二进制未包含 GPU 后端",
            )
        )
    }

    fn device_name(_device: u32) -> Result<String> {
        bail!(
            "{}",
            tr(
                "this binary does not include a GPU backend",
                "当前二进制未包含 GPU 后端",
            )
        )
    }

    fn create_with_spawn(
        _device: u32,
        _configs: &[GpuStructureConfig],
        _predicates: &[GpuPredicate],
        _pair_predicates: &[GpuPairPredicate],
        _spawn_config: Option<&GpuSpawnConfig>,
        _biomes: &[GpuBiomePredicate],
        _budget: &mut GpuBudget,
    ) -> Result<Self> {
        bail!(
            "{}",
            tr(
                "this binary does not include a GPU backend",
                "当前二进制未包含 GPU 后端",
            )
        )
    }

    const fn has_spawn_estimator(&self) -> bool {
        false
    }

    fn estimate_spawns(&mut self, _candidates: &[GpuCandidate]) -> Result<Vec<GpuCandidate>> {
        bail!(
            "{}",
            tr(
                "this binary does not include a GPU backend",
                "当前二进制未包含 GPU 后端"
            )
        )
    }

    fn filter_into(
        &mut self,
        _candidates: &[GpuCandidate],
        _matches: &mut Vec<u8>,
        _grids: &mut [u32],
    ) -> Result<()> {
        bail!(
            "{}",
            tr(
                "this binary does not include a GPU backend",
                "当前二进制未包含 GPU 后端"
            )
        )
    }

    fn spawn_filter(
        &self,
        _plan: &Self,
        _candidates: &mut [GpuCandidate],
        _indices: Option<&[u32]>,
        _matches: &mut Vec<u8>,
    ) -> Result<()> {
        bail!(
            "{}",
            tr(
                "this binary does not include a GPU backend",
                "当前二进制未包含 GPU 后端"
            )
        )
    }
}

#[cfg(any(feature = "cuda", feature = "rocm"))]
impl Drop for BackendContext {
    fn drop(&mut self) {
        unsafe { mcseed_gpu_context_destroy(self.raw.as_ptr()) };
    }
}

#[cfg(any(feature = "cuda", feature = "rocm"))]
fn error_buffer() -> [c_char; ERROR_CAPACITY] {
    [0; ERROR_CAPACITY]
}

#[cfg(any(feature = "cuda", feature = "rocm"))]
fn error_message(buffer: &[c_char]) -> String {
    if buffer.is_empty() || buffer[0] == 0 {
        return tr(
            "GPU backend did not provide error details",
            "GPU 后端未提供错误详情",
        )
        .to_owned();
    }
    let raw = unsafe { CStr::from_ptr(buffer.as_ptr()) }
        .to_string_lossy()
        .into_owned();
    tr_gpu_backend_message(&raw)
}

#[cfg(any(feature = "cuda", feature = "rocm"))]
fn ensure_backend_status(status: i32, error: &[c_char], operation: &str) -> Result<()> {
    if status == 0 {
        Ok(())
    } else if is_zh() {
        bail!(
            "{operation}失败（错误码 {status}）：{}",
            error_message(error)
        )
    } else {
        bail!(
            "{operation} failed (status {status}): {}",
            error_message(error)
        )
    }
}

#[cfg(test)]
mod tests {
    #[cfg(any(feature = "cuda", feature = "rocm"))]
    use super::BackendContext;
    use super::{
        AcceleratorInfo, AcceleratorKind, GPU_ANCHOR_COORDINATES, GPU_ANCHOR_END_GATEWAY,
        GPU_NETHER_COORDINATE_SHIFT, GPU_PAIR_ANCHOR_NETHER_SPAWN, GPU_PAIR_ANCHOR_SPAWN,
        GPU_PAIR_GROUPED, GPU_PAIR_SHIFT_MASK, GpuPlan, SearchAccelerator, pair_density_score,
        predicate_density_score,
    };
    use crate::config::{CompiledFilter, conditions_from_flags};
    use crate::native::Version;
    #[cfg(any(feature = "cuda", feature = "rocm"))]
    use crate::native::gpu_spawn_config;
    use crate::native::{
        GpuCandidate, NativeContext, gpu_reference_filter, gpu_reference_pair_filter,
        gpu_structure_config, structure_by_name, structures,
    };

    fn filter_from_structure(specification: &str) -> CompiledFilter {
        let specifications = conditions_from_flags(&[], &[], &[specification.to_owned()], &[], &[])
            .expect("结构条件应可解析");
        CompiledFilter::compile(Version::default(), specifications).expect("结构条件应可编译")
    }

    #[test]
    fn accelerator_description_keeps_device_identity_when_the_name_is_unavailable() {
        let info = AcceleratorInfo {
            backend: "rocm",
            device: Some(2),
            device_name: None,
            note: Some("device name unavailable".to_owned()),
            predicate_count: 3,
        };
        assert_eq!(
            info.description(),
            "rocm:2, 3 conservative prefilter predicates (device name unavailable)"
        );
    }

    #[test]
    fn registry_exposes_every_gpu_prefilter_family() {
        let unsupported: Vec<String> = structures(Version::default())
            .expect("结构注册表")
            .into_iter()
            .filter_map(|structure| {
                gpu_structure_config(Version::default(), structure.id)
                    .expect("GPU 放置配置")
                    .is_none()
                    .then_some(structure.name)
            })
            .collect();
        assert_eq!(unsupported, ["mineshaft"]);
    }

    #[test]
    fn plan_extracts_only_logically_required_conditions() {
        let filter = filter_from_structure("village:1024");
        let plan = GpuPlan::compile(&filter).expect("GPU 计划");
        assert_eq!(plan.predicates.len(), 1);
        assert_eq!(plan.configs.len(), 1);
        assert!(plan.needs_spawn());
        assert!(plan.has_coarse_stage());
        assert!(plan.has_outer_coarse_stage());
        assert_eq!(
            plan.coarse_predicates.as_ref().expect("粗筛条件")[0].radius,
            1_149
        );
        assert_eq!(
            plan.outer_coarse_predicates.as_ref().expect("外层粗筛条件")[0].radius,
            1_673
        );
        assert_eq!(plan.pre_spawn_predicates[0].radius, 3_721);

        let combined = filter_from_structure("village,stronghold:1024");
        let combined_plan = GpuPlan::compile(&combined).expect("GPU 计划");
        assert_eq!(combined_plan.predicates.len(), 1);
        assert_eq!(combined_plan.configs.len(), 2);
        assert!(
            combined_plan
                .configs
                .iter()
                .any(|config| config.kind == crate::native::GPU_PLACEMENT_STRONGHOLD)
        );
    }

    #[test]
    fn spawn_climate_requires_a_mandatory_selective_target() {
        for (conditions, count) in [
            (
                r#"[{"type":"spawn_biome","any_of":["forest","plains"]}]"#,
                1,
            ),
            (
                r#"[{"type":"spawn_biome","any_of":["mushroom_fields","plains"]}]"#,
                0,
            ),
            (
                r#"[{"type":"any","conditions":[{"type":"spawn_biome","any_of":["forest"]}]},
                  {"type":"not","condition":{"type":"spawn_biome","any_of":["desert"]}}]"#,
                1,
            ),
        ] {
            let filter = CompiledFilter::compile(
                Version::default(),
                serde_json::from_str(conditions).unwrap(),
            )
            .unwrap();
            let plan = GpuPlan::compile(&filter).unwrap();
            assert_eq!(plan.biomes.len(), count);
            assert_eq!(plan.needs_spawn(), count != 0);
        }
    }

    #[test]
    fn common_nether_anchor_matches_integer_disks_including_tangencies() {
        for x in -10..=10 {
            for z in -10..=10 {
                let starts = [(x, z, 5), (-3, 1, 4)];
                let expected = (-4_i32..=2).any(|u| {
                    (-1_i32..=5).any(|v| {
                        starts
                            .iter()
                            .all(|&(a, b, r)| u.abs_diff(a).pow(2) + v.abs_diff(b).pow(2) <= r * r)
                    })
                });
                assert_eq!(super::common_nether_anchor(&starts, -1, 2, 3), expected);
            }
        }
    }

    #[test]
    fn climate_plan_only_extracts_positive_required_overworld_searches() {
        let specs = serde_json::from_str(r#"[
            {"type":"biome_near","any_of":["mushroom_fields"],"anchor":"origin","radius":256},
            {"type":"biome_near","any_of":["crimson_forest"],"radius":32},
            {"type":"biome_near","any_of":["mushroom_fields","plains"],"radius":32},
            {"type":"biome_near","any_of":["mushroom_fields"],"radius":32,"min_count":0,"max_count":0},
            {"type":"not","condition":{"type":"biome_near","any_of":["pale_garden"],"radius":32}},
            {"type":"any","conditions":[{"type":"biome_near","any_of":["cherry_grove"],"radius":32}]}
        ]"#).unwrap();
        let filter = CompiledFilter::compile(Version::default(), specs).unwrap();
        let plan = GpuPlan::compile(&filter).unwrap();
        assert_eq!(plan.biomes.len(), 2);
        assert_eq!(
            plan.biomes.iter().map(|p| p.radius).collect::<Vec<_>>(),
            [32, 256]
        );
        assert!(plan.needs_spawn());
        assert!(plan.predicates.is_empty());
    }

    #[test]
    fn pre_spawn_keeps_independent_requirements_without_an_origin_bound() {
        let specs = serde_json::from_str::<Vec<crate::config::ConditionSpec>>(r#"[
            {"type":"structure_near","any_of":["village"],"radius":512},
            {"type":"structure_near","any_of":["fortress"],"radius":256},
            {"type":"structure_near","any_of":["fortress"],"anchor":"origin","radius":192},
            {"type":"structure_near","any_of":["village"],"anchor":{"x":-48,"z":16},"radius":240},
            {"type":"not","condition":{"type":"structure_near","any_of":["village"],"anchor":"origin","radius":32}},
            {"type":"any","conditions":[{"type":"structure_near","any_of":["village"],"anchor":"origin","radius":32},
                {"type":"not","condition":{"type":"structure_near","any_of":["fortress"],"radius":32}}]},
            {"type":"structure_near","any_of":["village"],"anchor":"origin","radius":64,"min_count":0,"max_count":0}
        ]"#).unwrap();
        for name in ["1.7.10", "1.8.9", "1.12.2", "1.16.5", "26.2"] {
            let version = Version::resolve(name).unwrap();
            let filter = CompiledFilter::compile(version, specs.clone()).unwrap();
            let plan = GpuPlan::compile(&filter).unwrap();
            assert_eq!(plan.predicates.len(), 4);
            assert_eq!(plan.spawn_predicates().len(), 2);
            let independent = &plan.pre_spawn_predicates[..2];
            assert!(
                independent
                    .iter()
                    .any(|p| p.anchor_kind == super::GPU_ANCHOR_ORIGIN && p.radius == 192)
            );
            assert!(
                independent
                    .iter()
                    .any(|p| p.anchor_kind == GPU_ANCHOR_COORDINATES
                        && (p.anchor_x, p.anchor_z) == (-48, 16))
            );
            if !plan.has_coarse_stage() {
                assert_eq!(plan.pre_spawn_predicates.len(), 2);
                assert!(plan.pair_predicates.is_empty());
            }
            assert!((-128..128).any(|seed| !plan.cpu_pre_spawn_matches(seed)));
            assert!((-128..128).any(|seed| plan.cpu_pre_spawn_matches(seed)));
        }
    }

    #[test]
    fn small_cross_dimension_queries_pick_selective_pairs_only() {
        for name in ["1.16.5", "26.2"] {
            let version = Version::resolve(name).unwrap();
            let build = |queries: &[&str]| {
                let queries = queries.iter().map(|q| q.to_string()).collect::<Vec<_>>();
                let specs = conditions_from_flags(&[], &[], &queries, &[], &[]).unwrap();
                GpuPlan::compile(&CompiledFilter::compile(version, specs).unwrap()).unwrap()
            };
            let pair = build(&["village:256", "fortress:128"]);
            assert_eq!(pair.pair_predicates.len(), 1);
            assert_eq!(
                pair.pair_predicates[0].left_coordinate_shift,
                GPU_PAIR_GROUPED | GPU_NETHER_COORDINATE_SHIFT
            );
            let mixed = build(&["village:256", "fortress:128", "bastion:96", "end_city:512"]);
            assert_eq!(
                mixed.pre_spawn_predicates[0].anchor_kind,
                GPU_ANCHOR_END_GATEWAY
            );
            assert_eq!(mixed.coarse_predicates.as_ref().unwrap().len(), 3);
            let grouped = mixed
                .pair_predicates
                .iter()
                .filter(|p| p.left_coordinate_shift & GPU_PAIR_GROUPED != 0)
                .collect::<Vec<_>>();
            assert_eq!(grouped.len(), 2);
            assert_eq!(grouped[0].right_radius, 96);
            assert_eq!(mixed.has_outer_coarse_stage(), version.gpu_spawn);
            assert!(
                build(&["village:1024", "fortress:1024"])
                    .pair_predicates
                    .is_empty()
            );
            assert!(
                build(&["buried_treasure:64", "fortress:64"])
                    .pair_predicates
                    .is_empty()
            );
        }
    }

    #[test]
    fn shared_nether_grid_requires_distinct_viable_starts() {
        let version = Version::default();
        let specs = conditions_from_flags(
            &[],
            &[],
            &[
                "bastion:160".into(),
                "bastion:128".into(),
                "fortress:192".into(),
            ],
            &[],
            &[],
        )
        .unwrap();
        let plan = GpuPlan::compile(&CompiledFilter::compile(version, specs).unwrap()).unwrap();
        let fortress = structure_by_name(version, "fortress").unwrap();
        let bastion = structure_by_name(version, "bastion_remnant").unwrap();
        let config = gpu_structure_config(version, fortress.id).unwrap().unwrap();
        let p = plan
            .predicates
            .iter()
            .find(|p| plan.configs[p.config_offset as usize] == config)
            .unwrap();
        // One bastion can satisfy both nested radii.
        assert_eq!(p.minimum, 2);
        let mut context = NativeContext::new(version).unwrap();
        let mut hits = 0;
        let mut rejected = 0;
        for seed in -256_i64..256 {
            context.set_seed(seed);
            let candidate = GpuCandidate {
                seed: seed as u64,
                spawn_x: (seed as i32 * 31) % 1024,
                spawn_z: (seed as i32 * 53) % 1024,
            };
            let x = candidate.spawn_x.div_euclid(8);
            let z = candidate.spawn_z.div_euclid(8);
            let exact = context
                .find_structure(bastion.id, x, z, 128, 1, false)
                .unwrap()
                .found
                > 0
                && context
                    .find_structure(fortress.id, x, z, 192, 1, false)
                    .unwrap()
                    .found
                    > 0;
            let keep = gpu_reference_filter(&[candidate], &plan.configs, &plan.predicates)[0] == 1;
            if exact {
                hits += 1;
                assert!(keep && plan.cpu_pre_spawn_matches(seed), "seed {seed}");
            } else if !keep {
                rejected += 1;
            }
        }
        assert!(hits > 0 && rejected > 0);
    }

    #[test]
    fn nether_count_does_not_combine_alternatives_or_independent_grids() {
        for (version, other) in [
            ("1.16.5", "bastion:128"),
            ("26.2", "bastion:256"),
            ("26.2", "bastion,fortress:128"),
        ] {
            let specs =
                conditions_from_flags(&[], &[], &["fortress:192".into(), other.into()], &[], &[])
                    .unwrap();
            let filter =
                CompiledFilter::compile(Version::resolve(version).unwrap(), specs).unwrap();
            let plan = GpuPlan::compile(&filter).unwrap();
            assert!(plan.predicates.iter().all(|p| p.minimum == 1));
        }
    }

    #[test]
    fn end_gateway_plan_uses_a_conservative_seed_dependent_anchor() {
        let filter = filter_from_structure("end_city:500");
        let plan = GpuPlan::compile(&filter).expect("末地折跃门 GPU 计划");
        assert_eq!(plan.predicates.len(), 1);
        assert_eq!(plan.predicates[0].anchor_kind, GPU_ANCHOR_END_GATEWAY);
        assert_eq!(plan.predicates[0].radius, 820);
        assert!(!plan.needs_spawn());
        assert!(!plan.has_coarse_stage());

        let mut native = NativeContext::new(Version::default()).expect("末地生成器");
        let mut exact_hits = 0;
        for seed in 0_i64..16 {
            native.set_seed(seed);
            let exit = native.first_end_gateway_exit().expect("外岛折跃门出口");
            let end_city = structure_by_name(Version::default(), "end_city").expect("末地城注册项");
            let exact = native
                .find_structure(end_city.id, exit.x, exit.z, 500, 1, false)
                .expect("精确末地城扫描")
                .found
                > 0;
            let candidate = GpuCandidate {
                seed: seed as u64,
                spawn_x: 0,
                spawn_z: 0,
            };
            let retained = gpu_reference_filter(&[candidate], &plan.configs, &plan.predicates)[0];
            if exact {
                exact_hits += 1;
                assert_eq!(retained, 1, "seed {seed} 的末地城命中被折跃门包络淘汰");
            }
        }
        assert!(exact_hits > 0, "样本应覆盖末地城精确命中");
    }

    #[test]
    fn stronghold_prefilter_runs_last_and_stays_out_of_pair_scans() {
        let specifications = conditions_from_flags(
            &[],
            &[],
            &[
                "stronghold:500".to_owned(),
                "village:100".to_owned(),
                "ruined_portal:100".to_owned(),
            ],
            &[],
            &[],
        )
        .expect("强要塞组合条件应可解析");
        let filter = CompiledFilter::compile(Version::default(), specifications)
            .expect("强要塞组合条件应可编译");
        let plan = GpuPlan::compile(&filter).expect("强要塞组合 GPU 计划");
        let is_stronghold = |predicate: &crate::native::GpuPredicate| {
            let start = predicate.config_offset as usize;
            let end = start + predicate.config_count as usize;
            plan.configs[start..end]
                .iter()
                .any(|config| config.kind == crate::native::GPU_PLACEMENT_STRONGHOLD)
        };
        assert_eq!(plan.predicates.len(), 3);
        assert!(is_stronghold(plan.predicates.last().expect("精筛条件")));
        assert!(is_stronghold(
            plan.coarse_predicates
                .as_ref()
                .expect("粗筛条件")
                .last()
                .expect("强要塞粗筛条件")
        ));
        assert_eq!(plan.pair_predicates.len(), 1);
    }

    #[test]
    fn plan_extracts_all_accelerable_stages_from_a_combined_query() {
        let specifications = conditions_from_flags(
            &["plains".to_owned()],
            &[],
            &[
                "ruined_portal:100".to_owned(),
                "fortress:200".to_owned(),
                "bastion_remnant:200".to_owned(),
                "ancient_city:500".to_owned(),
            ],
            &["village:blacksmith:100".to_owned()],
            &["6..12".to_owned()],
        )
        .expect("组合条件应可解析");
        let filter =
            CompiledFilter::compile(Version::default(), specifications).expect("组合条件应可编译");
        let plan = GpuPlan::compile(&filter).expect("GPU 计划");
        assert_eq!(plan.predicates.len(), 5);
        assert_eq!(plan.configs.len(), 5);
        assert!(plan.needs_spawn());
        let coarse = plan
            .coarse_predicates
            .as_ref()
            .expect("组合查询应有粗筛阶段");
        assert_eq!(coarse.len(), 5);
        let scores = plan
            .predicates
            .iter()
            .map(|predicate| predicate_density_score(&plan.configs, predicate))
            .collect::<Vec<_>>();
        assert!(scores.windows(2).all(|window| window[0] <= window[1]));
        let coarse_scores = coarse
            .iter()
            .map(|predicate| predicate_density_score(&plan.configs, predicate))
            .collect::<Vec<_>>();
        assert!(
            coarse_scores
                .windows(2)
                .all(|window| window[0] <= window[1])
        );
        let mut coarse_radii = coarse
            .iter()
            .map(|predicate| predicate.radius)
            .collect::<Vec<_>>();
        coarse_radii.sort_unstable();
        assert_eq!(coarse_radii, [218, 218, 225, 225, 625]);
        let mut outer_radii = plan
            .outer_coarse_predicates
            .as_ref()
            .expect("组合查询应有外层粗筛阶段")
            .iter()
            .map(|predicate| predicate.radius)
            .collect::<Vec<_>>();
        outer_radii.sort_unstable();
        assert_eq!(outer_radii, [284, 284, 749, 749, 1_149]);
        assert_eq!(plan.outer_pair_predicates.len(), 6);
        assert!(plan.outer_pair_predicates.iter().all(|predicate| {
            predicate.left_coordinate_shift & (GPU_PAIR_ANCHOR_SPAWN | GPU_PAIR_ANCHOR_NETHER_SPAWN)
                != 0
        }));
        assert_eq!(
            plan.outer_pair_predicates
                .iter()
                .filter(|predicate| predicate.left_coordinate_shift & GPU_PAIR_GROUPED != 0)
                .count(),
            4
        );
        let mut pre_spawn_radii = plan
            .pre_spawn_predicates
            .iter()
            .map(|predicate| predicate.radius)
            .collect::<Vec<_>>();
        pre_spawn_radii.sort_unstable();
        assert_eq!(pre_spawn_radii, [540, 540, 2_797, 2_797, 3_197]);
        assert!(plan.has_pre_spawn_stage());
        assert_eq!(plan.pair_predicates.len(), 6);
        let pair_scores = plan
            .pair_predicates
            .iter()
            .map(|predicate| pair_density_score(&plan.configs, predicate))
            .collect::<Vec<_>>();
        assert!(
            pair_scores[..2]
                .windows(2)
                .all(|window| window[0] <= window[1])
        );
        let mut anchor_radii = plan
            .pair_predicates
            .iter()
            .map(|predicate| predicate.anchor_radius)
            .collect::<Vec<_>>();
        anchor_radii.sort_unstable();
        assert_eq!(anchor_radii, [340, 2_697, 2_697, 2_697, 2_697, 2_697]);
        assert_eq!(
            plan.pair_predicates
                .iter()
                .filter(|predicate| predicate.left_coordinate_shift & GPU_PAIR_GROUPED != 0)
                .count(),
            4
        );
        assert_eq!(
            plan.pair_predicates
                .iter()
                .filter(|predicate| {
                    predicate.left_coordinate_shift & GPU_PAIR_SHIFT_MASK
                        == GPU_NETHER_COORDINATE_SHIFT
                })
                .count(),
            2
        );
    }

    #[test]
    fn pre_spawn_pair_filter_never_rejects_exact_colocated_hits() {
        let specifications = conditions_from_flags(
            &[],
            &[],
            &["village:512".to_owned(), "ruined_portal:512".to_owned()],
            &[],
            &[],
        )
        .expect("共址条件应可解析");
        let filter =
            CompiledFilter::compile(Version::default(), specifications).expect("共址条件应可编译");
        let plan = GpuPlan::compile(&filter).expect("GPU 计划");
        assert_eq!(plan.pair_predicates.len(), 1);

        let mut native = NativeContext::new(Version::default()).expect("原生上下文");
        let mut exact_candidates = Vec::new();
        let mut origin_candidates = Vec::new();
        for seed in 0_i64..128 {
            native.set_seed(seed);
            let spawn = native.spawn_raw().expect("最终出生点");
            exact_candidates.push(GpuCandidate {
                seed: seed as u64,
                spawn_x: spawn.position.x,
                spawn_z: spawn.position.z,
            });
            origin_candidates.push(GpuCandidate {
                seed: seed as u64,
                spawn_x: 0,
                spawn_z: 0,
            });
        }
        let exact = gpu_reference_filter(&exact_candidates, &plan.configs, &plan.predicates);
        let envelopes = gpu_reference_filter(
            &origin_candidates,
            &plan.configs,
            &plan.pre_spawn_predicates,
        );
        let paired =
            gpu_reference_pair_filter(&origin_candidates, &plan.configs, &plan.pair_predicates);
        assert!(exact.contains(&1), "样本应覆盖精确共址命中");
        for (seed, exact_match) in exact.into_iter().enumerate() {
            if exact_match == 1 {
                assert_eq!(envelopes[seed], 1, "seed {seed} 被出生点前原点包络错误淘汰");
                assert_eq!(paired[seed], 1, "seed {seed} 被出生点前预筛错误淘汰");
            }
        }
    }

    #[test]
    fn grouped_cross_dimension_filter_never_rejects_exact_colocated_hits() {
        let specifications = conditions_from_flags(
            &[],
            &[],
            &[
                "village:320".to_owned(),
                "ruined_portal:320".to_owned(),
                "ancient_city:320".to_owned(),
                "fortress:192".to_owned(),
                "bastion_remnant:192".to_owned(),
            ],
            &[],
            &[],
        )
        .expect("跨维共址条件应可解析");
        let filter = CompiledFilter::compile(Version::default(), specifications)
            .expect("跨维共址条件应可编译");
        let plan = GpuPlan::compile(&filter).expect("跨维共址 GPU 计划");
        assert_eq!(plan.pair_predicates.len(), 6);
        assert!(
            plan.pair_predicates[2..]
                .iter()
                .all(|predicate| predicate.left_coordinate_shift & GPU_PAIR_GROUPED != 0)
        );

        let mut native = NativeContext::new(Version::default()).expect("原生上下文");
        let mut exact_candidates = Vec::new();
        let mut origin_candidates = Vec::new();
        for seed in 0_i64..256 {
            native.set_seed(seed);
            let spawn = native.spawn_raw().expect("最终出生点");
            exact_candidates.push(GpuCandidate {
                seed: seed as u64,
                spawn_x: spawn.position.x,
                spawn_z: spawn.position.z,
            });
            origin_candidates.push(GpuCandidate {
                seed: seed as u64,
                spawn_x: 0,
                spawn_z: 0,
            });
        }
        let exact = gpu_reference_filter(&exact_candidates, &plan.configs, &plan.predicates);
        let paired =
            gpu_reference_pair_filter(&origin_candidates, &plan.configs, &plan.pair_predicates);
        assert!(exact.contains(&1), "样本应覆盖跨维精确共址命中");
        for (seed, exact_match) in exact.into_iter().enumerate() {
            if exact_match == 1 {
                assert_eq!(paired[seed], 1, "seed {seed} 被跨维共址预筛错误淘汰");
            }
        }
    }

    #[test]
    fn outer_anchor_pair_filter_never_rejects_exact_colocated_hits() {
        let specifications = conditions_from_flags(
            &[],
            &[],
            &[
                "village:320".to_owned(),
                "ruined_portal:320".to_owned(),
                "fortress:192".to_owned(),
                "bastion_remnant:192".to_owned(),
            ],
            &[],
            &[],
        )
        .expect("外层共锚条件应可解析");
        let filter = CompiledFilter::compile(Version::default(), specifications)
            .expect("外层共锚条件应可编译");
        let plan = GpuPlan::compile(&filter).expect("外层共锚 GPU 计划");
        assert_eq!(plan.outer_pair_predicates.len(), 4);

        let mut native = NativeContext::new(Version::default()).expect("原生上下文");
        let mut exact_candidates = Vec::new();
        let mut displaced_candidates = Vec::new();
        for seed in 0_i64..256 {
            native.set_seed(seed);
            let spawn = native.spawn_raw().expect("最终出生点");
            exact_candidates.push(GpuCandidate {
                seed: seed as u64,
                spawn_x: spawn.position.x,
                spawn_z: spawn.position.z,
            });
            // sqrt(400² + 400²) < 649，覆盖外层锚点允许的保守误差。
            displaced_candidates.push(GpuCandidate {
                seed: seed as u64,
                spawn_x: spawn.position.x + 400,
                spawn_z: spawn.position.z - 400,
            });
        }
        let exact = gpu_reference_filter(&exact_candidates, &plan.configs, &plan.predicates);
        let paired = gpu_reference_pair_filter(
            &displaced_candidates,
            &plan.configs,
            &plan.outer_pair_predicates,
        );
        assert!(exact.contains(&1), "样本应覆盖外层精确共锚命中");
        for (seed, exact_match) in exact.into_iter().enumerate() {
            if exact_match == 1 {
                assert_eq!(paired[seed], 1, "seed {seed} 被外层共锚预筛错误淘汰");
            }
        }
    }

    #[test]
    fn cpu_reference_prefilter_never_rejects_exact_village_hits() {
        let filter = filter_from_structure("village:1024");
        let plan = GpuPlan::compile(&filter).expect("GPU 计划");
        let village = structure_by_name(Version::default(), "village").expect("村庄");
        let mut native = NativeContext::new(Version::default()).expect("原生上下文");
        let mut candidates = Vec::new();
        let mut exact = Vec::new();
        for seed in 0_i64..32 {
            native.set_seed(seed);
            let spawn = native.spawn_raw().expect("出生点");
            let scan = native
                .find_structure(
                    village.id,
                    spawn.position.x,
                    spawn.position.z,
                    1_024,
                    1,
                    false,
                )
                .expect("村庄扫描");
            candidates.push(GpuCandidate {
                seed: seed as u64,
                spawn_x: spawn.position.x,
                spawn_z: spawn.position.z,
            });
            exact.push(scan.found > 0);
        }
        let matches = gpu_reference_filter(&candidates, &plan.configs, &plan.predicates);
        assert!(exact.iter().any(|matched| *matched));
        for (index, exact_match) in exact.into_iter().enumerate() {
            if exact_match {
                assert_eq!(matches[index], 1, "seed {index} 被错误淘汰");
            }
        }
    }

    #[test]
    fn estimated_spawn_coarse_stage_contains_every_exact_placement_hit() {
        let mut native = NativeContext::new(Version::default()).expect("原生上下文");
        let mut estimated_candidates = Vec::new();
        let mut exact_candidates = Vec::new();
        for seed in 0_i64..128 {
            native.set_seed(seed);
            let estimated = native.estimated_spawn().expect("估计出生点");
            let spawn = native.spawn_raw().expect("最终出生点");
            estimated_candidates.push(GpuCandidate {
                seed: seed as u64,
                spawn_x: estimated.x,
                spawn_z: estimated.z,
            });
            exact_candidates.push(GpuCandidate {
                seed: seed as u64,
                spawn_x: spawn.position.x,
                spawn_z: spawn.position.z,
            });
        }
        for specification in ["village:128", "fortress:200"] {
            let filter = filter_from_structure(specification);
            let plan = GpuPlan::compile(&filter).expect("GPU 计划");
            let coarse = plan.coarse_predicates.as_ref().expect("粗筛条件");
            let coarse_matches = gpu_reference_filter(&estimated_candidates, &plan.configs, coarse);
            let exact_matches =
                gpu_reference_filter(&exact_candidates, &plan.configs, &plan.predicates);
            assert!(exact_matches.contains(&1), "{specification} 样本应有命中");
            for (index, exact) in exact_matches.into_iter().enumerate() {
                if exact == 1 {
                    assert_eq!(
                        coarse_matches[index], 1,
                        "{specification} 的 seed {index} 被粗筛错误淘汰"
                    );
                }
            }
        }
    }

    #[test]
    fn cpu_reference_is_conservative_for_all_supported_structure_families() {
        let mut native = NativeContext::new(Version::default()).expect("原生上下文");
        let mut exact_hits = 0;
        for structure in structures(Version::default()).expect("结构注册表") {
            let Some(config) =
                gpu_structure_config(Version::default(), structure.id).expect("GPU 放置配置")
            else {
                continue;
            };
            let radius = if structure.name == "end_city" {
                2_048
            } else {
                512
            };
            let predicate = crate::native::GpuPredicate {
                config_offset: 0,
                config_count: 1,
                radius,
                anchor_kind: 0,
                anchor_x: 0,
                anchor_z: 0,
                minimum: 1,
            };
            for seed in 0_i64..4 {
                native.set_seed(seed);
                let exact = native
                    .find_structure(structure.id, 0, 0, radius, 1, false)
                    .expect("精确结构扫描")
                    .found
                    > 0;
                let candidate = GpuCandidate {
                    seed: seed as u64,
                    spawn_x: 0,
                    spawn_z: 0,
                };
                let placement = gpu_reference_filter(&[candidate], &[config], &[predicate]);
                if exact {
                    exact_hits += 1;
                    assert_eq!(
                        placement[0], 1,
                        "结构 {} 的 seed {seed} 被保守预筛选错误淘汰",
                        structure.name
                    );
                }
            }
        }
        assert!(exact_hits > 10, "样本应覆盖足够多的精确结构命中");
    }

    #[test]
    fn stronghold_envelope_never_rejects_biome_adjusted_hits() {
        let stronghold = structure_by_name(Version::default(), "stronghold").expect("强要塞注册项");
        let config = gpu_structure_config(Version::default(), stronghold.id)
            .expect("强要塞 GPU 配置")
            .expect("当前版本应支持强要塞 GPU 粗筛");
        assert_eq!(config.kind, crate::native::GPU_PLACEMENT_STRONGHOLD);
        assert_eq!(
            (
                config.salt,
                config.region_size,
                config.chunk_range,
                config.reserved,
            ),
            (128, 32, 3, 144)
        );
        let candidates = (-16_i64..16)
            .map(|seed| GpuCandidate {
                seed: seed as u64,
                spawn_x: 0,
                spawn_z: 0,
            })
            .collect::<Vec<_>>();
        let cases = [
            (0, 0, 3_000, 2_u64),
            (2_000, 0, 500, 1_u64),
            (-1_800, 800, 600, 1_u64),
        ];
        let mut native = NativeContext::new(Version::default()).expect("原生上下文");
        let mut exact_hits = 0;
        for (anchor_x, anchor_z, radius, minimum) in cases {
            let predicate = crate::native::GpuPredicate {
                config_offset: 0,
                config_count: 1,
                radius,
                anchor_kind: GPU_ANCHOR_COORDINATES,
                anchor_x,
                anchor_z,
                minimum,
            };
            let placement = gpu_reference_filter(&candidates, &[config], &[predicate]);
            for (index, candidate) in candidates.iter().enumerate() {
                native.set_seed(candidate.seed as i64);
                let exact = native
                    .find_structure(stronghold.id, anchor_x, anchor_z, radius, minimum, false)
                    .expect("精确强要塞扫描")
                    .found
                    >= minimum;
                if exact {
                    exact_hits += 1;
                    assert_eq!(
                        placement[index], 1,
                        "seed {} 的精确强要塞命中被 GPU 包络淘汰",
                        candidate.seed as i64
                    );
                }
            }
        }
        assert!(exact_hits >= 32, "样本应覆盖足够多的强要塞精确命中");
    }

    #[cfg(any(feature = "cuda", feature = "rocm"))]
    #[test]
    fn compiled_gpu_kernel_matches_all_shared_placement_algorithms_when_available() {
        let Ok(device_count) = BackendContext::device_count() else {
            return;
        };
        if device_count == 0 {
            return;
        }
        let candidates: Vec<GpuCandidate> = (-2_048_i64..2_048)
            .map(|seed| GpuCandidate {
                seed: seed as u64,
                spawn_x: 0,
                spawn_z: 0,
            })
            .collect();
        let mut saw_rejected = false;
        let mut saw_retained = false;
        for version in Version::all() {
            for structure in structures(version).expect("结构注册表") {
                let Some(config) =
                    gpu_structure_config(version, structure.id).expect("GPU 放置配置")
                else {
                    continue;
                };
                let radius = if structure.name == "end_city" {
                    1_536
                } else {
                    256
                };
                let predicates = [crate::native::GpuPredicate {
                    config_count: 1,
                    radius,
                    minimum: 1,
                    ..Default::default()
                }];
                let expected = gpu_reference_filter(&candidates, &[config], &predicates);
                saw_rejected |= expected.contains(&0);
                saw_retained |= expected.contains(&1);
                let mut backend = BackendContext::create(0, &[config], &predicates, &[])
                    .expect("创建 GPU 上下文");
                let actual = backend.filter(&candidates).expect("执行 GPU 内核");
                assert_eq!(
                    actual, expected,
                    "{} 结构 {} 的 GPU 结果不一致",
                    version.name, structure.name
                );
            }
        }
        assert!(
            saw_rejected && saw_retained,
            "设备测试必须同时覆盖保留与淘汰"
        );

        {
            let stronghold =
                structure_by_name(Version::default(), "stronghold").expect("强要塞注册项");
            let config = gpu_structure_config(Version::default(), stronghold.id)
                .expect("强要塞 GPU 配置")
                .expect("当前版本应支持强要塞 GPU 粗筛");
            let predicate = crate::native::GpuPredicate {
                config_offset: 0,
                config_count: 1,
                radius: 500,
                anchor_kind: GPU_ANCHOR_COORDINATES,
                anchor_x: 2_000,
                anchor_z: 0,
                minimum: 1,
            };
            let expected = gpu_reference_filter(&candidates, &[config], &[predicate]);
            assert!(expected.contains(&0) && expected.contains(&1));
            let mut backend = BackendContext::create(0, &[config], &[predicate], &[])
                .expect("创建强要塞 GPU 粗筛上下文");
            let actual = backend.filter(&candidates).expect("执行强要塞 GPU 粗筛");
            assert_eq!(actual, expected, "强要塞 GPU 包络与 CPU 参考不一致");
        }

        {
            let plan = GpuPlan::compile(&filter_from_structure("end_city:500"))
                .expect("末地折跃门 GPU 计划");
            let expected = gpu_reference_filter(&candidates, &plan.configs, &plan.predicates);
            let mut backend = BackendContext::create(0, &plan.configs, &plan.predicates, &[])
                .expect("创建末地折跃门 GPU 粗筛上下文");
            let actual = backend
                .filter(&candidates)
                .expect("执行末地折跃门 GPU 粗筛");
            assert_eq!(actual, expected, "末地折跃门 GPU 包络与 CPU 参考不一致");
        }

        let specifications = conditions_from_flags(
            &[],
            &[],
            &["fortress:200".to_owned(), "bastion_remnant:200".to_owned()],
            &[],
            &[],
        )
        .expect("下界共址条件应可解析");
        let filter = CompiledFilter::compile(Version::default(), specifications)
            .expect("下界共址条件应可编译");
        let plan = GpuPlan::compile(&filter).expect("下界共址 GPU 计划");
        let expected = gpu_reference_pair_filter(&candidates, &plan.configs, &plan.pair_predicates);
        assert!(expected.contains(&0) && expected.contains(&1));
        let mut backend = BackendContext::create(0, &plan.configs, &[], &plan.pair_predicates)
            .expect("创建 GPU 共址预筛上下文");
        let actual = backend.filter(&candidates).expect("执行 GPU 共址预筛内核");
        assert_eq!(actual, expected, "GPU 共址预筛结果与 CPU 参考实现不一致");

        let specifications = conditions_from_flags(
            &[],
            &[],
            &[
                "village:320".to_owned(),
                "ruined_portal:320".to_owned(),
                "ancient_city:320".to_owned(),
                "fortress:192".to_owned(),
                "bastion_remnant:192".to_owned(),
            ],
            &[],
            &[],
        )
        .expect("跨维共址条件应可解析");
        let filter = CompiledFilter::compile(Version::default(), specifications)
            .expect("跨维共址条件应可编译");
        let plan = GpuPlan::compile(&filter).expect("跨维共址 GPU 计划");
        let expected = gpu_reference_pair_filter(&candidates, &plan.configs, &plan.pair_predicates);
        assert_eq!(expected.len(), candidates.len());
        let mut backend = BackendContext::create(0, &plan.configs, &[], &plan.pair_predicates)
            .expect("创建 GPU 跨维共址预筛上下文");
        let actual = backend
            .filter(&candidates)
            .expect("执行 GPU 跨维共址预筛内核");
        assert_eq!(actual, expected, "GPU 跨维共址结果与 CPU 参考实现不一致");

        let outer_candidates = candidates
            .iter()
            .map(|candidate| GpuCandidate {
                seed: candidate.seed,
                spawn_x: (candidate.seed as i64 as i32).wrapping_mul(3),
                spawn_z: (candidate.seed as i64 as i32).wrapping_mul(-2),
            })
            .collect::<Vec<_>>();
        let expected = gpu_reference_pair_filter(
            &outer_candidates,
            &plan.configs,
            &plan.outer_pair_predicates,
        );
        assert!(expected.contains(&0) && expected.contains(&1));
        let mut backend =
            BackendContext::create(0, &plan.configs, &[], &plan.outer_pair_predicates)
                .expect("创建 GPU 外层共锚预筛上下文");
        let actual = backend
            .filter(&outer_candidates)
            .expect("执行 GPU 外层共锚预筛内核");
        assert_eq!(actual, expected, "GPU 外层共锚结果与 CPU 参考实现不一致");
    }

    #[cfg(any(feature = "cuda", feature = "rocm"))]
    #[test]
    fn compiled_gpu_fused_filters_preserve_slots_and_partial_batches() {
        if !matches!(BackendContext::device_count(), Ok(1..)) {
            return;
        }
        let filter = filter_from_structure("village:128");
        let plan = GpuPlan::compile(&filter).unwrap();
        let config = gpu_spawn_config(filter.version).unwrap().unwrap();
        let mut backend = BackendContext::create_with_spawn(
            0,
            &plan.configs,
            &plan.predicates,
            &[],
            Some(&config),
            &[],
            &mut super::GpuBudget::new(None),
        )
        .unwrap();
        // Exercise the global plan path and an uneven split between streams.
        let many = vec![plan.predicates[0]; 129];
        let large = BackendContext::create(0, &plan.configs, &many, &[]).unwrap();
        let coarse = plan.coarse_predicates.as_ref().unwrap();
        let small = BackendContext::create(0, &plan.configs, coarse, &[]).unwrap();
        let mut mask = Vec::new();
        for count in [5, 8193, 257, 0] {
            let mut batch: Vec<_> = (0..count)
                .map(|i| GpuCandidate {
                    seed: (i as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15),
                    ..Default::default()
                })
                .collect();
            backend
                .spawn_filter(&large, &mut batch, None, &mut mask)
                .unwrap();
            assert_eq!(
                mask,
                gpu_reference_filter(&batch, &plan.configs, &plan.predicates)
            );
            let mut slots: Vec<u32> = (0..count).rev().step_by(3).collect();
            let mut compact: Vec<_> = slots.iter().map(|i| batch[*i as usize]).collect();
            // Missing and stale entries must regenerate the correct seed.
            if slots.len() >= 2 {
                slots[0] = u32::MAX;
                slots[1] += 1;
            }
            let full = backend.estimate_spawns(&compact).unwrap();
            backend
                .spawn_filter(&small, &mut compact, Some(&slots), &mut mask)
                .unwrap();
            assert_eq!(compact, full);
            assert_eq!(mask, gpu_reference_filter(&full, &plan.configs, coarse));
        }
    }

    #[cfg(any(feature = "cuda", feature = "rocm"))]
    fn assert_gpu_spawn_estimator_matches_cpu(version: Version, start: i64, end: i64) {
        let specs = conditions_from_flags(&[], &[], &["village:128".into()], &[], &[]).unwrap();
        let filter = CompiledFilter::compile(version, specs).unwrap();
        let plan = GpuPlan::compile(&filter).expect("GPU 计划");
        let spawn_config = gpu_spawn_config(version)
            .expect("GPU 出生点配置")
            .expect("当前版本应支持 GPU 出生点估算");
        let candidates = (start..end)
            .chain([
                i64::MIN,
                i64::MAX,
                0x1234_5678_9abc_def0,
                -0x1234_5678_9abc_def0,
            ])
            .map(|seed| GpuCandidate {
                seed: seed as u64,
                spawn_x: 0,
                spawn_z: 0,
            })
            .collect::<Vec<_>>();
        let mut backend = BackendContext::create_with_spawn(
            0,
            &plan.configs,
            &plan.predicates,
            &[],
            Some(&spawn_config),
            &[],
            &mut super::GpuBudget::new(None),
        )
        .expect("创建 GPU 出生点上下文");
        let gpu_started = std::time::Instant::now();
        let outer = backend
            .estimate_spawn_outer(&candidates)
            .expect("执行 GPU 外层出生点估算");
        let state_indices = (0..outer.len())
            .map(|index| u32::try_from(index).expect("GPU 出生点状态索引"))
            .collect::<Vec<_>>();
        let staged = backend
            .refine_spawn_estimates(&outer, &state_indices)
            .expect("执行 GPU 内层出生点细化");
        let actual = backend
            .estimate_spawns(&candidates)
            .expect("执行 GPU 出生点估算");
        let gpu_elapsed = gpu_started.elapsed();
        assert_eq!(staged, actual, "分级 GPU 出生点估算必须与完整内核一致");
        let mut native = NativeContext::new(version).expect("CPU 世界生成器");
        let cpu_started = std::time::Instant::now();
        let refinement_radius = crate::native::spawn_refinement_radius(version)
            .expect("出生点细化半径")
            .expect("当前版本应支持出生点细化");
        let outer_bound =
            spawn_config.inner_radius + spawn_config.output_rounding_radius + refinement_radius;
        for ((candidate, outer), estimate) in candidates.iter().zip(outer).zip(actual) {
            native.set_seed(candidate.seed as i64);
            let expected = native.estimated_spawn().expect("CPU 出生点估算");
            let reference = native
                .estimated_spawn_reference()
                .expect("CPU 原始出生点估算");
            assert_eq!(
                expected, reference,
                "{} seed {} 的 CPU 优化估算与参考算法不一致",
                version.name, candidate.seed as i64
            );
            assert_eq!(
                (estimate.spawn_x, estimate.spawn_z),
                (expected.x, expected.z),
                "{} seed {} 的 GPU 出生点估算不一致",
                version.name,
                candidate.seed as i64
            );
            let spawn = native.spawn_raw().expect("CPU 最终出生点");
            let dx = i64::from(spawn.position.x) - i64::from(outer.spawn_x);
            let dz = i64::from(spawn.position.z) - i64::from(outer.spawn_z);
            assert!(
                dx * dx + dz * dz <= i64::from(outer_bound) * i64::from(outer_bound),
                "seed {} 的最终出生点超出 GPU 外层安全包络",
                candidate.seed as i64
            );
        }
        eprintln!(
            "{} 出生点估算对照，{} seeds，GPU {:.3}s，CPU {:.3}s",
            version.name,
            candidates.len(),
            gpu_elapsed.as_secs_f64(),
            cpu_started.elapsed().as_secs_f64()
        );
    }

    #[cfg(any(feature = "cuda", feature = "rocm"))]
    #[test]
    fn compiled_gpu_spawn_estimator_matches_cpu_when_available() {
        if !matches!(BackendContext::device_count(), Ok(1..)) {
            return;
        }
        for version in Version::all().into_iter().filter(|v| v.gpu_spawn) {
            assert_gpu_spawn_estimator_matches_cpu(version, -128, 128);
        }
    }

    #[cfg(any(feature = "cuda", feature = "rocm"))]
    #[test]
    #[ignore = "有限规模 GPU/CPU 精确性验证；不纳入日常测试"]
    fn compiled_gpu_spawn_estimator_matches_cpu_for_ten_thousand_seeds() {
        for name in ["26.2", "1.18.2", "26.3", "26.4", "26.4.1"] {
            assert_gpu_spawn_estimator_matches_cpu(Version::resolve(name).unwrap(), 0, 10_000);
        }
    }

    #[test]
    fn cpu_selection_rejects_a_gpu_device_index() {
        let filter = filter_from_structure("village:1024");
        let error =
            SearchAccelerator::prepare(AcceleratorKind::Cpu, Some(0), &filter, None, &mut 1)
                .err()
                .expect("CPU 模式应拒绝 GPU 索引");
        assert!(error.to_string().contains("gpu-device"));
    }

    #[test]
    fn first_batch_only_defers_central_surface_disks_after_multiple_placements() {
        for (biome, structures, deferred) in [
            ("plains,forest", 2, true),
            ("plains,forest", 1, false),
            ("mushroom_fields", 2, false),
            ("ice_caves", 2, false),
        ] {
            let flags = ["village:384".into(), "trial_chambers:384".into()];
            let specs = conditions_from_flags(
                &[],
                &[format!("overworld:{biome}:256:64")],
                &flags[..structures],
                &[],
                &[],
            )
            .unwrap();
            let filter = CompiledFilter::compile(Version::default(), specs).unwrap();
            let plan = GpuPlan::compile(&filter).unwrap();
            let mut stage = super::GpuStage::new(None, Some(0));
            for _ in 0..2 {
                stage.reset(&plan);
                assert_eq!(stage.feedback.active(), !deferred, "{biome} {structures}");
                assert!(stage.feedback.active());
            }
        }
    }

    #[test]
    fn stage_order_uses_cost_per_rejection_and_reprobes() {
        use super::{GpuStage, LOW_YIELD_BATCHES, REPROBE_BATCHES, StageQueue};
        use std::time::Duration;
        let mut queue = StageQueue::new(vec![
            GpuStage::new(None, Some(0)),
            GpuStage::new(None, Some(1)),
        ]);
        queue.stages[0]
            .feedback
            .observe(100, 1, Duration::from_micros(10), 0.0, false);
        queue.stages[1]
            .feedback
            .observe(100, 80, Duration::from_micros(50), 0.0, false);
        queue.finish(false);
        assert_eq!(queue.stages[0].biome, Some(1));
        let stage = &mut queue.stages[1].feedback;
        for _ in 0..LOW_YIELD_BATCHES {
            assert!(stage.active());
            stage.observe(512, 1, Duration::from_micros(50), 100.0, false);
        }
        for _ in 0..REPROBE_BATCHES {
            assert!(!stage.active());
        }
        assert!(stage.active());
        stage.observe(512, 502, Duration::from_micros(50), 100.0, false);
        assert!(stage.active());
        assert_eq!(stage.low_yield, 0);
        for _ in 0..LOW_YIELD_BATCHES {
            stage.observe(64, 0, Duration::from_micros(80), 0.0, true);
        }
        assert!(
            stage.active(),
            "a reusable grid can save CPU work even at full retention"
        );
    }

    #[test]
    fn common_covers_include_parent_counts_heights_and_all_anchors() {
        let specs = serde_json::from_str(r#"[
          {"type":"any","conditions":[
            {"type":"all","conditions":[
              {"type":"structure_piece_near","structure":"village","any_of":["blacksmith"],"min_count":2,"radius":240},
              {"type":"biome_near","any_of":["cherry_grove"],"anchor":"origin","radius":32,"y":-9},
              {"type":"structure_near","any_of":["end_city"],"radius":384},
              {"type":"structure_near","any_of":["fortress"],"radius":128}]},
            {"type":"all","conditions":[
              {"type":"structure_near","any_of":["village"],"min_count":3,"radius":320},
              {"type":"biome_near","any_of":["cherry_grove"],"anchor":{"x":-7,"z":12},"radius":20,"y":64},
              {"type":"structure_near","any_of":["end_city"],"radius":448},
              {"type":"structure_near","any_of":["bastion_remnant"],"radius":160}]}
          ]},
          {"type":"biome_near","any_of":["mushroom_fields"],"radius":128},
          {"type":"spawn_biome","any_of":["plains","forest"]}
        ]"#).unwrap();
        let filter = CompiledFilter::compile(Version::default(), specs).unwrap();
        let plan = GpuPlan::compile(&filter).unwrap();
        assert_eq!(plan.predicates.len(), 3);
        assert_eq!(plan.biomes.len(), 3);
        assert!(plan.has_outer_coarse_stage() && plan.has_pre_spawn_stage());
        assert!(
            plan.predicates
                .iter()
                .any(|p| p.anchor_kind == super::GPU_ANCHOR_SPAWN
                    && p.minimum == 1
                    && p.radius == 320)
        );
        assert!(
            plan.predicates
                .iter()
                .any(|p| p.anchor_kind == super::GPU_ANCHOR_NETHER_SPAWN
                    && p.config_count == 2
                    && p.radius == 160)
        );
        assert!(
            plan.predicates
                .iter()
                .any(|p| p.anchor_kind == GPU_ANCHOR_END_GATEWAY)
        );
        assert!(filter.requirements.iter().any(|c| matches!(
            c,
            crate::config::CompiledCondition::BiomeNear {
                y_min: -9,
                y_max: 64,
                radius: 39,
                ..
            }
        )));
    }

    #[test]
    fn disjunction_with_unconstrained_or_negative_branch_cannot_reject() {
        for branch in [
            r#"{"type":"not","condition":{"type":"structure_near","any_of":["village"],"radius":32}}"#,
            r#"{"type":"structure_near","any_of":["village"],"radius":32,"min_count":0,"max_count":1}"#,
            r#"{"type":"stronghold_eyes","min_eyes":2}"#,
        ] {
            let specs = serde_json::from_str(&format!(
                r#"[{{"type":"any","conditions":[
                {{"type":"structure_near","any_of":["village"],"radius":32}}, {branch}]}}]"#
            ))
            .unwrap();
            let filter = CompiledFilter::compile(Version::default(), specs).unwrap();
            assert!(filter.requirements.is_empty());
            assert!(GpuPlan::compile(&filter).unwrap().predicates.is_empty());
        }
    }
}
