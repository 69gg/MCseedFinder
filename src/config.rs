use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::str::FromStr;
use std::sync::Arc;

use anyhow::{Context, Result, anyhow, bail};
use clap::CommandFactory;
use serde::Deserialize;

use crate::accelerator::AcceleratorKind;
use crate::domain::Dimension;
use crate::i18n::{is_zh, tr};
use crate::native::{self, BiomeInfo, StructureInfo, Version};

// These options may be omitted. Explicit null is not a boolean or a count.
fn present<'de, T: Deserialize<'de>, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

pub const MAX_RADIUS: u32 = 30_000_000;

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SearchFileConfig {
    pub start: Option<i128>,
    pub end: Option<i128>,
    pub random: Option<bool>,
    pub random_seed: Option<u64>,
    pub max_attempts: Option<u128>,
    pub results: Option<usize>,
    pub threads: Option<usize>,
    pub batch_size: Option<usize>,
    pub accelerator: Option<AcceleratorKind>,
    pub gpu_device: Option<u32>,
    #[serde(default, deserialize_with = "present")]
    pub gpu_memory_limit_mb: Option<std::num::NonZeroU32>,
    #[serde(default, deserialize_with = "present")]
    pub auto_tune: Option<bool>,
    #[serde(default, deserialize_with = "present")]
    pub warmup: Option<bool>,
    #[serde(default, deserialize_with = "present")]
    pub warmup_seeds: Option<std::num::NonZeroU32>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileConfig {
    #[serde(default = "default_version")]
    pub version: String,
    #[serde(default)]
    pub search: SearchFileConfig,
    #[serde(default)]
    pub conditions: Vec<ConditionSpec>,
}

impl Default for FileConfig {
    fn default() -> Self {
        Self {
            version: default_version(),
            search: SearchFileConfig::default(),
            conditions: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum ConditionSpec {
    SpawnBiome {
        #[serde(alias = "biomes")]
        any_of: Vec<String>,
    },
    BiomeNear {
        #[serde(default)]
        dimension: Option<Dimension>,
        #[serde(alias = "biomes")]
        any_of: Vec<String>,
        #[serde(default)]
        anchor: Option<AnchorSpec>,
        radius: u32,
        #[serde(default)]
        y: Option<i32>,
        #[serde(default)]
        y_min: Option<i32>,
        #[serde(default)]
        y_max: Option<i32>,
        #[serde(default = "default_min_count")]
        min_count: u64,
        #[serde(default)]
        max_count: Option<u64>,
    },
    StructureNear {
        #[serde(default)]
        dimension: Option<Dimension>,
        #[serde(alias = "structures")]
        any_of: Vec<String>,
        #[serde(default)]
        anchor: Option<AnchorSpec>,
        radius: u32,
        #[serde(default = "default_min_count")]
        min_count: u64,
        #[serde(default)]
        max_count: Option<u64>,
    },
    #[serde(alias = "substructure_near")]
    StructurePieceNear {
        structure: String,
        #[serde(alias = "pieces")]
        any_of: Vec<String>,
        #[serde(default)]
        anchor: Option<AnchorSpec>,
        radius: u32,
        #[serde(default = "default_min_count")]
        min_count: u64,
        #[serde(default)]
        max_count: Option<u64>,
    },
    StrongholdEyes {
        #[serde(default)]
        anchor: Option<AnchorSpec>,
        #[serde(default)]
        eyes: Option<u8>,
        #[serde(default)]
        min_eyes: Option<u8>,
        #[serde(default)]
        max_eyes: Option<u8>,
    },
    All {
        conditions: Vec<ConditionSpec>,
    },
    Any {
        conditions: Vec<ConditionSpec>,
    },
    Not {
        condition: Box<ConditionSpec>,
    },
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum AnchorSpec {
    Named(AnchorName),
    Coordinates(CoordinateAnchor),
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnchorName {
    Origin,
    Spawn,
    NetherSpawn,
    #[serde(alias = "end_gateway_exit")]
    EndGateway,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CoordinateAnchor {
    pub x: i32,
    pub z: i32,
}

#[derive(Debug, Clone)]
pub struct CompiledFilter {
    pub version: Version,
    pub root: CompiledCondition,
    pub search_root: CompiledCondition,
    /// Positive implications shared by placement, climate and surface checks.
    pub requirements: Arc<[CompiledCondition]>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompiledCondition {
    SpawnBiome {
        targets: Vec<BiomeInfo>,
    },
    BiomeNear {
        dimension: Dimension,
        targets: Vec<BiomeInfo>,
        anchor: Anchor,
        radius: u32,
        y_min: i32,
        y_max: i32,
        min_count: u64,
        max_count: Option<u64>,
    },
    StructureNear {
        dimension: Dimension,
        targets: Vec<StructureInfo>,
        anchor: Anchor,
        radius: u32,
        min_count: u64,
        max_count: Option<u64>,
    },
    StructurePieceNear {
        parent: StructureInfo,
        selectors: Vec<String>,
        anchor: Anchor,
        radius: u32,
        min_count: u64,
        max_count: Option<u64>,
    },
    StrongholdEyes {
        anchor: Anchor,
        min_eyes: u8,
        max_eyes: u8,
    },
    All(Vec<CompiledCondition>),
    Any(Vec<CompiledCondition>),
    Not(Box<CompiledCondition>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Anchor {
    Origin,
    Spawn,
    NetherSpawn,
    EndGateway,
    Coordinates { x: i32, z: i32 },
}

// A necessary condition may admit extra seeds. AND concatenates such
// conditions. OR needs a cover from *every* branch, including negated ones.
// Keep at most one cover per left-hand requirement rather than expanding DNF.
impl CompiledCondition {
    fn requirements(&self, negated: bool, spawn_bound: Option<u32>) -> Vec<Self> {
        use CompiledCondition::*;
        let minimum = |min: u64, max: Option<u64>| {
            if negated {
                (min == 0).then_some(max).flatten()?.checked_add(1)
            } else {
                (min > 0).then_some(min)
            }
        };
        let mut required = Vec::new();
        match self {
            Not(child) => return child.requirements(!negated, spawn_bound),
            All(children) | Any(children) => {
                let conjunction = matches!(self, All(_)) != negated;
                let mut branches = children
                    .iter()
                    .map(|c| c.requirements(negated, spawn_bound));
                required = branches.next().unwrap_or_default();
                for branch in branches {
                    if conjunction {
                        for item in branch {
                            if let SpawnBiome { targets } = &item
                                && let Some(SpawnBiome { targets: current }) =
                                    required.iter_mut().find(|c| matches!(c, SpawnBiome { .. }))
                            {
                                current.retain(|t| targets.contains(t));
                            } else if !required.contains(&item) {
                                required.push(item);
                            }
                        }
                    } else {
                        required = required
                            .iter()
                            .filter_map(|left| {
                                branch
                                    .iter()
                                    .filter_map(|right| left.cover(right, spawn_bound))
                                    .min_by_key(|(score, _)| *score)
                                    .map(|(_, cover)| cover)
                            })
                            .collect();
                        if required.is_empty() {
                            break;
                        }
                    }
                }
            }
            SpawnBiome { .. } if !negated => required.push(self.clone()),
            StructurePieceNear {
                parent,
                anchor,
                radius,
                min_count,
                max_count,
                ..
            } if minimum(*min_count, *max_count).is_some() => {
                // Several pieces may all belong to the same start.
                required.push(StructureNear {
                    dimension: parent.dimension,
                    targets: vec![parent.clone()],
                    anchor: *anchor,
                    radius: *radius,
                    min_count: 1,
                    max_count: None,
                });
            }
            StructureNear {
                min_count,
                max_count,
                ..
            }
            | BiomeNear {
                min_count,
                max_count,
                ..
            } => {
                if let Some(lower) = minimum(*min_count, *max_count) {
                    let mut leaf = self.clone();
                    match &mut leaf {
                        StructureNear {
                            min_count,
                            max_count,
                            ..
                        }
                        | BiomeNear {
                            min_count,
                            max_count,
                            ..
                        } => {
                            *min_count = lower;
                            *max_count = None;
                        }
                        _ => unreachable!(),
                    }
                    required.push(leaf);
                }
            }
            // No placement radius follows from the nearest portal's eyes.
            _ => {}
        }
        required
    }

    fn cover(&self, other: &Self, spawn_bound: Option<u32>) -> Option<((usize, u32), Self)> {
        use CompiledCondition::*;
        fn union<T: Clone + Eq>(a: &[T], b: &[T]) -> Vec<T> {
            a.iter()
                .chain(b.iter().filter(|t| !a.contains(t)))
                .cloned()
                .collect()
        }
        match (self, other) {
            (SpawnBiome { targets: a }, SpawnBiome { targets: b }) => {
                let targets = union(a, b);
                Some(((targets.len(), 0), SpawnBiome { targets }))
            }
            (
                StructureNear {
                    dimension,
                    targets: a,
                    anchor,
                    radius,
                    min_count,
                    ..
                },
                StructureNear {
                    dimension: d,
                    targets: b,
                    anchor: center,
                    radius: r,
                    min_count: n,
                    ..
                },
            ) if dimension == d => {
                let targets = union(a, b);
                let (anchor, radius) = covering_disk(*anchor, *radius, *center, *r, spawn_bound)?;
                Some((
                    (targets.len(), radius),
                    StructureNear {
                        dimension: *dimension,
                        targets,
                        anchor,
                        radius,
                        min_count: *min_count.min(n),
                        max_count: None,
                    },
                ))
            }
            (
                BiomeNear {
                    dimension,
                    targets: a,
                    anchor,
                    radius,
                    y_min,
                    y_max,
                    ..
                },
                BiomeNear {
                    dimension: d,
                    targets: b,
                    anchor: center,
                    radius: r,
                    y_min: lo,
                    y_max: hi,
                    ..
                },
            ) if dimension == d => {
                let targets = union(a, b);
                let (anchor, radius) = covering_disk(*anchor, *radius, *center, *r, spawn_bound)?;
                Some((
                    (targets.len(), radius),
                    BiomeNear {
                        dimension: *dimension,
                        targets,
                        anchor,
                        radius,
                        y_min: *y_min.min(lo),
                        y_max: *y_max.max(hi),
                        min_count: 1,
                        max_count: None,
                    },
                ))
            }
            _ => None,
        }
    }
}

fn covering_disk(
    a: Anchor,
    r: u32,
    b: Anchor,
    s: u32,
    spawn_bound: Option<u32>,
) -> Option<(Anchor, u32)> {
    if a == b {
        return Some((a, r.max(s)));
    }
    // Mixed anchors can share a world-origin envelope only when the
    // version supplies a bound. Projecting to the Nether rounds each axis.
    let fixed = |anchor, radius: u32| match anchor {
        Anchor::Origin => Some((0, 0, radius)),
        Anchor::Coordinates { x, z } => Some((x, z, radius)),
        Anchor::Spawn => Some((0, 0, radius.checked_add(spawn_bound?)?)),
        Anchor::NetherSpawn => Some((0, 0, radius.checked_add(spawn_bound?.div_ceil(8) + 2)?)),
        Anchor::EndGateway => None,
    };
    let (ax, az, r) = fixed(a, r)?;
    let (bx, bz, s) = fixed(b, s)?;
    // All coordinates are within +/- MAX_RADIUS. Round the distance up,
    // including both center rounding and quart cells at disk boundaries.
    let (x, z) = ((ax + bx) / 2, (az + bz) / 2);
    let extent = |cx: i32, cz: i32, radius: u32| {
        let d2 = u64::from(x.abs_diff(cx)).pow(2) + u64::from(z.abs_diff(cz)).pow(2);
        let floor = d2.isqrt();
        radius + (floor + u64::from(floor * floor < d2)) as u32
    };
    let radius = extent(ax, az, r).max(extent(bx, bz, s));
    (radius <= MAX_RADIUS).then_some((Anchor::Coordinates { x, z }, radius))
}

impl Anchor {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Origin => "origin",
            Self::Spawn => "spawn",
            Self::NetherSpawn => "nether_spawn",
            Self::EndGateway => "end_gateway",
            Self::Coordinates { .. } => "coordinates",
        }
    }
}

pub fn load_file(path: Option<&Path>) -> Result<FileConfig> {
    let Some(path) = path else {
        return Ok(FileConfig::default());
    };
    let content = fs::read_to_string(path).with_context(|| {
        if is_zh() {
            format!("无法读取配置文件 {}", path.display())
        } else {
            format!("failed to read config file {}", path.display())
        }
    })?;
    let config: FileConfig = serde_json::from_str(&content).with_context(|| {
        if is_zh() {
            format!("配置文件 {} 格式错误", path.display())
        } else {
            format!("invalid JSON in config file {}", path.display())
        }
    })?;
    Ok(config)
}

impl CompiledFilter {
    pub fn compile(version: Version, specifications: Vec<ConditionSpec>) -> Result<Self> {
        let conditions = specifications
            .into_iter()
            .map(|spec| compile_condition(version, spec))
            .collect::<Result<Vec<_>>>()?;
        let root = CompiledCondition::All(conditions);
        // Keep the entire declaration tree intact, even inside any/not.
        // Only the disposable validation tree may be flattened or reordered.
        let costs = SearchCosts {
            version,
            gateway_margin: native::end_gateway_gpu_margin(version)?,
            legacy_village: version.legacy_village,
        };
        let search_root = costs.search_order(root.clone());
        let requirements = root
            .requirements(false, native::spawn_origin_radius(version)?)
            .into();
        Ok(Self {
            version,
            root,
            search_root,
            requirements,
        })
    }
}

pub fn conditions_from_flags(
    spawn_biomes: &[String],
    biome_near: &[String],
    structure_near: &[String],
    piece_near: &[String],
    stronghold_eyes: &[String],
) -> Result<Vec<ConditionSpec>> {
    let mut conditions = Vec::new();
    if !spawn_biomes.is_empty() {
        let any_of = split_names(spawn_biomes.iter().map(String::as_str))?;
        conditions.push(ConditionSpec::SpawnBiome { any_of });
    }
    for specification in biome_near {
        conditions.push(parse_biome_near(specification)?);
    }
    for specification in structure_near {
        conditions.push(parse_structure_near(specification)?);
    }
    for specification in piece_near {
        conditions.push(parse_piece_near(specification)?);
    }
    for specification in stronghold_eyes {
        conditions.push(parse_stronghold_eyes(specification)?);
    }
    // FilterArgs groups repeatable flags by type. Recover interleaved positions
    // with the same clap schema (including aliases and --arg=value). Repeated
    // --spawn-biome flags describe one disjunction at the first occurrence.
    let groups = [
        ("spawn_biome", usize::from(!spawn_biomes.is_empty())),
        ("biome_near", biome_near.len()),
        ("structure_near", structure_near.len()),
        ("piece_near", piece_near.len()),
        ("stronghold_eyes", stronghold_eyes.len()),
    ];
    if groups.iter().filter(|(_, n)| *n > 0).count() > 1
        && let Ok(matches) = crate::cli::Cli::command().try_get_matches()
        && let Some(("find" | "check", args)) = matches.subcommand()
    {
        let positions: Vec<_> = groups
            .into_iter()
            .flat_map(|(id, n)| args.indices_of(id).into_iter().flatten().take(n))
            .collect();
        if positions.len() == conditions.len() {
            let mut indexed: Vec<_> = positions.into_iter().zip(conditions).collect();
            indexed.sort_unstable_by_key(|(position, _)| *position);
            return Ok(indexed.into_iter().map(|(_, spec)| spec).collect());
        }
    }
    Ok(conditions)
}

fn parse_biome_near(value: &str) -> Result<ConditionSpec> {
    let parts: Vec<&str> = value.split(':').collect();
    if !(3..=4).contains(&parts.len()) {
        if is_zh() {
            bail!(
                "生物群系条件 {value:?} 格式错误；应为 DIMENSION:BIOME[,BIOME]:RADIUS[:Y|Y_MIN..Y_MAX]"
            );
        } else {
            bail!(
                "invalid biome filter {value:?}; expected DIMENSION:BIOME[,BIOME]:RADIUS[:Y|Y_MIN..Y_MAX]"
            );
        }
    }
    let dimension = Dimension::from_str(parts[0]).map_err(|error| anyhow!(error))?;
    let any_of = split_names(std::iter::once(parts[1]))?;
    let radius = parse_radius(parts[2], value)?;
    let (y, y_min, y_max) = if parts.len() == 4 {
        if let Some((minimum, maximum)) = parts[3].split_once("..") {
            (
                None,
                Some(parse_i32(minimum, "Y_MIN", value)?),
                Some(parse_i32(maximum, "Y_MAX", value)?),
            )
        } else {
            (Some(parse_i32(parts[3], "Y", value)?), None, None)
        }
    } else {
        (None, None, None)
    };
    Ok(ConditionSpec::BiomeNear {
        dimension: Some(dimension),
        any_of,
        anchor: None,
        radius,
        y,
        y_min,
        y_max,
        min_count: default_min_count(),
        max_count: None,
    })
}

fn parse_structure_near(value: &str) -> Result<ConditionSpec> {
    let (names, radius) = value.rsplit_once(':').ok_or_else(|| {
        if is_zh() {
            anyhow!("结构条件 {value:?} 格式错误；应为 STRUCTURE[,STRUCTURE]:RADIUS")
        } else {
            anyhow!("invalid structure filter {value:?}; expected STRUCTURE[,STRUCTURE]:RADIUS")
        }
    })?;
    Ok(ConditionSpec::StructureNear {
        dimension: None,
        any_of: split_names(std::iter::once(names))?,
        anchor: None,
        radius: parse_radius(radius, value)?,
        min_count: default_min_count(),
        max_count: None,
    })
}

fn parse_piece_near(value: &str) -> Result<ConditionSpec> {
    let (head, radius) = value.rsplit_once(':').ok_or_else(|| {
        if is_zh() {
            anyhow!("子结构条件 {value:?} 格式错误；应为 STRUCTURE:PIECE[,PIECE]:RADIUS")
        } else {
            anyhow!("invalid piece filter {value:?}; expected STRUCTURE:PIECE[,PIECE]:RADIUS")
        }
    })?;
    let head = head.strip_prefix("minecraft:").unwrap_or(head);
    let (structure, pieces) = head.split_once(':').ok_or_else(|| {
        if is_zh() {
            anyhow!("子结构条件 {value:?} 格式错误；应为 STRUCTURE:PIECE[,PIECE]:RADIUS")
        } else {
            anyhow!("invalid piece filter {value:?}; expected STRUCTURE:PIECE[,PIECE]:RADIUS")
        }
    })?;
    if structure.trim().is_empty() {
        if is_zh() {
            bail!("子结构条件 {value:?} 的父结构不能为空");
        } else {
            bail!("parent structure in piece filter {value:?} cannot be empty");
        }
    }
    Ok(ConditionSpec::StructurePieceNear {
        structure: structure.trim().to_owned(),
        any_of: split_names(std::iter::once(pieces))?,
        anchor: None,
        radius: parse_radius(radius, value)?,
        min_count: default_min_count(),
        max_count: None,
    })
}

fn parse_stronghold_eyes(value: &str) -> Result<ConditionSpec> {
    let value = value.trim();
    if value.is_empty() {
        bail!(
            "{}",
            tr(
                "stronghold eyes filter cannot be empty; expected EYES or MIN..MAX",
                "要塞眼数不能为空；应为 EYES 或 MIN..MAX",
            )
        );
    }
    if let Some((minimum, maximum)) = value.split_once("..") {
        if minimum.is_empty() || maximum.is_empty() {
            if is_zh() {
                bail!("要塞眼数 {value:?} 格式错误；范围应为 MIN..MAX");
            } else {
                bail!("invalid stronghold eyes {value:?}; expected range MIN..MAX");
            }
        }
        Ok(ConditionSpec::StrongholdEyes {
            anchor: None,
            eyes: None,
            min_eyes: Some(parse_eye_count(minimum, value)?),
            max_eyes: Some(parse_eye_count(maximum, value)?),
        })
    } else {
        Ok(ConditionSpec::StrongholdEyes {
            anchor: None,
            eyes: Some(parse_eye_count(value, value)?),
            min_eyes: None,
            max_eyes: None,
        })
    }
}

fn compile_condition(version: Version, specification: ConditionSpec) -> Result<CompiledCondition> {
    match specification {
        ConditionSpec::SpawnBiome { any_of } => {
            let targets = resolve_biomes(version, any_of)?;
            require_dimension(
                tr("spawn biome", "出生生物群系"),
                &targets,
                Dimension::Overworld,
            )?;
            Ok(CompiledCondition::SpawnBiome { targets })
        }
        ConditionSpec::BiomeNear {
            dimension,
            any_of,
            anchor,
            radius,
            y,
            y_min,
            y_max,
            min_count,
            max_count,
        } => {
            validate_radius(radius)?;
            validate_counts(min_count, max_count)?;
            if y.is_some() && (y_min.is_some() || y_max.is_some()) {
                bail!(
                    "{}",
                    tr(
                        "biome_near cannot set both y and y_min/y_max",
                        "biome_near 不能同时设置 y 和 y_min/y_max",
                    )
                );
            }
            let targets = resolve_biomes(version, any_of)?;
            let inferred_dimension = common_biome_dimension(&targets)?;
            let dimension = dimension.unwrap_or(inferred_dimension);
            require_dimension(tr("biome", "生物群系"), &targets, dimension)?;
            let (y_min, y_max) = resolve_y_range(version, dimension, y, y_min, y_max)?;
            Ok(CompiledCondition::BiomeNear {
                dimension,
                targets,
                anchor: compile_anchor(version, anchor, dimension)?,
                radius,
                y_min,
                y_max,
                min_count,
                max_count,
            })
        }
        ConditionSpec::StructureNear {
            dimension,
            any_of,
            anchor,
            radius,
            min_count,
            max_count,
        } => {
            validate_radius(radius)?;
            validate_counts(min_count, max_count)?;
            let targets = resolve_structures(version, any_of)?;
            let inferred_dimension = common_structure_dimension(&targets)?;
            let dimension = dimension.unwrap_or(inferred_dimension);
            for target in &targets {
                if target.dimension != dimension {
                    if is_zh() {
                        bail!(
                            "结构 {} 属于 {}，不能用于 {} 条件",
                            target.name,
                            target.dimension,
                            dimension
                        );
                    } else {
                        bail!(
                            "structure {} belongs to {}, cannot be used in a {} condition",
                            target.name,
                            target.dimension,
                            dimension
                        );
                    }
                }
            }
            Ok(CompiledCondition::StructureNear {
                dimension,
                targets,
                anchor: compile_anchor(version, anchor, dimension)?,
                radius,
                min_count,
                max_count,
            })
        }
        ConditionSpec::StructurePieceNear {
            structure,
            any_of,
            anchor,
            radius,
            min_count,
            max_count,
        } => {
            validate_radius(radius)?;
            validate_counts(min_count, max_count)?;
            let parent = native::structure_by_name(version, &structure)?;
            if any_of.is_empty() {
                bail!(
                    "{}",
                    tr(
                        "piece selector list cannot be empty",
                        "子结构选择器列表不能为空",
                    )
                );
            }
            let mut seen = HashSet::new();
            let selectors = any_of
                .into_iter()
                .map(|name| native::piece_selector(version, parent.id, &name))
                .collect::<Result<Vec<_>>>()?
                .into_iter()
                .filter(|name| seen.insert(name.clone()))
                .collect::<Vec<_>>();
            Ok(CompiledCondition::StructurePieceNear {
                anchor: compile_anchor(version, anchor, parent.dimension)?,
                parent,
                selectors,
                radius,
                min_count,
                max_count,
            })
        }
        ConditionSpec::StrongholdEyes {
            anchor,
            eyes,
            min_eyes,
            max_eyes,
        } => {
            let (min_eyes, max_eyes) = resolve_eye_range(eyes, min_eyes, max_eyes)?;
            Ok(CompiledCondition::StrongholdEyes {
                anchor: compile_anchor(version, anchor, Dimension::Overworld)?,
                min_eyes,
                max_eyes,
            })
        }
        ConditionSpec::All { conditions } => {
            if conditions.is_empty() {
                bail!(
                    "{}",
                    tr(
                        "`all` condition must contain at least one child condition",
                        "all 条件至少要包含一个子条件",
                    )
                );
            }
            let compiled = conditions
                .into_iter()
                .map(|spec| compile_condition(version, spec))
                .collect::<Result<Vec<_>>>()?;
            Ok(CompiledCondition::All(compiled))
        }
        ConditionSpec::Any { conditions } => {
            if conditions.is_empty() {
                bail!(
                    "{}",
                    tr(
                        "`any` condition must contain at least one child condition",
                        "any 条件至少要包含一个子条件",
                    )
                );
            }
            let compiled = conditions
                .into_iter()
                .map(|spec| compile_condition(version, spec))
                .collect::<Result<Vec<_>>>()?;
            Ok(CompiledCondition::Any(compiled))
        }
        ConditionSpec::Not { condition } => Ok(CompiledCondition::Not(Box::new(
            compile_condition(version, *condition)?,
        ))),
    }
}

fn resolve_biomes(version: Version, names: Vec<String>) -> Result<Vec<BiomeInfo>> {
    if names.is_empty() {
        bail!(
            "{}",
            tr("biome list cannot be empty", "生物群系列表不能为空")
        );
    }
    deduplicate(
        names
            .into_iter()
            .map(|name| native::biome_by_name(version, &name))
            .collect::<Result<Vec<_>>>()?,
        |entry| entry.id,
    )
}

fn resolve_structures(version: Version, names: Vec<String>) -> Result<Vec<StructureInfo>> {
    if names.is_empty() {
        bail!(
            "{}",
            tr("structure list cannot be empty", "结构列表不能为空")
        );
    }
    deduplicate(
        names
            .into_iter()
            .map(|name| native::structure_by_name(version, &name))
            .collect::<Result<Vec<_>>>()?,
        |entry| entry.id,
    )
}

fn deduplicate<T, F>(values: Vec<T>, key: F) -> Result<Vec<T>>
where
    F: Fn(&T) -> i32,
{
    let mut seen = HashSet::new();
    let unique: Vec<T> = values
        .into_iter()
        .filter(|value| seen.insert(key(value)))
        .collect();
    if unique.is_empty() {
        bail!(
            "{}",
            tr("filter targets cannot be empty", "筛选目标不能为空")
        );
    }
    Ok(unique)
}

fn require_dimension(label: &str, targets: &[BiomeInfo], dimension: Dimension) -> Result<()> {
    for target in targets {
        if target.dimension != dimension {
            if is_zh() {
                bail!(
                    "{label} {} 属于 {}，不能用于 {} 条件",
                    target.name,
                    target.dimension,
                    dimension
                );
            } else {
                bail!(
                    "{label} {} belongs to {}, cannot be used in a {} condition",
                    target.name,
                    target.dimension,
                    dimension
                );
            }
        }
    }
    Ok(())
}

fn common_biome_dimension(targets: &[BiomeInfo]) -> Result<Dimension> {
    let dimension = targets
        .first()
        .ok_or_else(|| {
            anyhow!(
                "{}",
                tr("biome list cannot be empty", "生物群系列表不能为空")
            )
        })?
        .dimension;
    require_dimension(tr("biome", "生物群系"), targets, dimension)?;
    Ok(dimension)
}

fn common_structure_dimension(targets: &[StructureInfo]) -> Result<Dimension> {
    let dimension = targets
        .first()
        .ok_or_else(|| {
            anyhow!(
                "{}",
                tr("structure list cannot be empty", "结构列表不能为空")
            )
        })?
        .dimension;
    for target in targets {
        if target.dimension != dimension {
            if is_zh() {
                bail!(
                    "同一个 structure_near 中的结构必须处于同一维度；{} 属于 {}",
                    target.name,
                    target.dimension
                );
            } else {
                bail!(
                    "structures in the same structure_near must share a dimension; {} belongs to {}",
                    target.name,
                    target.dimension
                );
            }
        }
    }
    Ok(dimension)
}

fn compile_anchor(
    version: Version,
    anchor: Option<AnchorSpec>,
    dimension: Dimension,
) -> Result<Anchor> {
    let anchor = match anchor {
        Some(AnchorSpec::Named(AnchorName::Origin)) => Anchor::Origin,
        Some(AnchorSpec::Named(AnchorName::Spawn)) => Anchor::Spawn,
        Some(AnchorSpec::Named(AnchorName::NetherSpawn)) => Anchor::NetherSpawn,
        Some(AnchorSpec::Named(AnchorName::EndGateway)) => {
            if !version.end_gateway {
                if is_zh() {
                    bail!(
                        "Minecraft {} 不支持末地折跃门锚点 end_gateway，请使用 origin",
                        version.name
                    );
                }
                bail!(
                    "Minecraft {} does not support end_gateway. Use origin instead",
                    version.name
                );
            }
            Anchor::EndGateway
        }
        Some(AnchorSpec::Coordinates(value)) => {
            if value.x.unsigned_abs() > MAX_RADIUS || value.z.unsigned_abs() > MAX_RADIUS {
                if is_zh() {
                    bail!(
                        "自定义锚点必须位于世界边界 ±{MAX_RADIUS} 内，实际为 ({}, {})",
                        value.x,
                        value.z
                    );
                } else {
                    bail!(
                        "custom anchor must be within world border ±{MAX_RADIUS}, got ({}, {})",
                        value.x,
                        value.z
                    );
                }
            }
            Anchor::Coordinates {
                x: value.x,
                z: value.z,
            }
        }
        None => match dimension {
            Dimension::Overworld => Anchor::Spawn,
            Dimension::Nether => Anchor::NetherSpawn,
            Dimension::End if version.end_gateway => Anchor::EndGateway,
            Dimension::End => Anchor::Origin,
        },
    };
    Ok(anchor)
}

fn resolve_y_range(
    version: Version,
    dimension: Dimension,
    y: Option<i32>,
    y_min: Option<i32>,
    y_max: Option<i32>,
) -> Result<(i32, i32)> {
    let (world_minimum, world_maximum) = match dimension {
        Dimension::Overworld => (version.y_min, version.y_max),
        Dimension::Nether => (0, 127),
        Dimension::End => (0, 255),
    };
    let default_y = 64.clamp(world_minimum, world_maximum);
    let (minimum, maximum) = if let Some(y) = y {
        (y, y)
    } else {
        match (y_min, y_max) {
            (Some(minimum), Some(maximum)) => (minimum, maximum),
            (Some(value), None) | (None, Some(value)) => (value, value),
            (None, None) => (default_y, default_y),
        }
    };
    if minimum > maximum {
        if is_zh() {
            bail!("Y 范围无效：{minimum} 大于 {maximum}");
        } else {
            bail!("invalid Y range: {minimum} is greater than {maximum}");
        }
    }
    if minimum < world_minimum || maximum > world_maximum {
        if is_zh() {
            bail!(
                "{} 的 Y 范围必须在 {}..={} 内，实际为 {}..={}",
                dimension,
                world_minimum,
                world_maximum,
                minimum,
                maximum
            );
        } else {
            bail!(
                "Y range for {} must be within {}..={}, got {}..={}",
                dimension,
                world_minimum,
                world_maximum,
                minimum,
                maximum
            );
        }
    }
    Ok((minimum, maximum))
}

fn validate_radius(radius: u32) -> Result<()> {
    if radius > MAX_RADIUS {
        if is_zh() {
            bail!("半径不能超过世界边界 {MAX_RADIUS} 格，实际为 {radius}");
        } else {
            bail!("radius cannot exceed world border {MAX_RADIUS} blocks, got {radius}");
        }
    }
    Ok(())
}

fn validate_counts(minimum: u64, maximum: Option<u64>) -> Result<()> {
    if let Some(maximum) = maximum {
        if maximum < minimum {
            if is_zh() {
                bail!("max_count ({maximum}) 不能小于 min_count ({minimum})");
            } else {
                bail!("max_count ({maximum}) cannot be less than min_count ({minimum})");
            }
        }
    } else if minimum == 0 {
        bail!(
            "{}",
            tr(
                "condition with min_count=0 and no max_count has no filtering effect",
                "min_count=0 且未设置 max_count 的条件没有筛选作用",
            )
        );
    }
    Ok(())
}

fn parse_eye_count(value: &str, specification: &str) -> Result<u8> {
    let count = value.parse::<u8>().with_context(|| {
        if is_zh() {
            format!("要塞眼数 {specification:?} 中的 {value:?} 不是 0..12 的整数")
        } else {
            format!(
                "value {value:?} in stronghold eyes {specification:?} is not an integer in 0..=12"
            )
        }
    })?;
    if count > 12 {
        if is_zh() {
            bail!("要塞眼数不能超过 12，实际为 {count}");
        } else {
            bail!("stronghold eye count cannot exceed 12, got {count}");
        }
    }
    Ok(count)
}

fn resolve_eye_range(
    eyes: Option<u8>,
    minimum: Option<u8>,
    maximum: Option<u8>,
) -> Result<(u8, u8)> {
    if let Some(eyes) = eyes {
        if minimum.is_some() || maximum.is_some() {
            bail!(
                "{}",
                tr(
                    "stronghold_eyes cannot set both eyes and min_eyes/max_eyes",
                    "stronghold_eyes 不能同时设置 eyes 和 min_eyes/max_eyes",
                )
            );
        }
        if eyes > 12 {
            if is_zh() {
                bail!("要塞眼数不能超过 12，实际为 {eyes}");
            } else {
                bail!("stronghold eye count cannot exceed 12, got {eyes}");
            }
        }
        return Ok((eyes, eyes));
    }
    let minimum = minimum.unwrap_or(0);
    let maximum = maximum.unwrap_or(12);
    if minimum > 12 || maximum > 12 {
        if is_zh() {
            bail!("要塞眼数范围必须位于 0..=12，实际为 {minimum}..={maximum}");
        } else {
            bail!("stronghold eye count range must be within 0..=12, got {minimum}..={maximum}");
        }
    }
    if maximum < minimum {
        if is_zh() {
            bail!("max_eyes ({maximum}) 不能小于 min_eyes ({minimum})");
        } else {
            bail!("max_eyes ({maximum}) cannot be less than min_eyes ({minimum})");
        }
    }
    Ok((minimum, maximum))
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum SearchCost {
    FixedStructure,
    FixedPiece,
    SpawnBiome,
    Structure,
    Piece,
    LegacyVillage,
    GatewayTerrain,
    Village,
    Stronghold,
    BiomeScan,
}

// A cold-start hint only. Map the open-ended climate box to a bounded
// volume around zero, with the native fixed-point climate unit as scale.
// This estimate is never used as an acceptance test.
pub(crate) fn climate_cost(bounds: &native::GpuBiomeBounds, radius: u32) -> u64 {
    // Estimate overlap with the nominal [-1, 1] interval on each axis.
    // Outlying boxes still reach the native kernel with unmodified bounds.
    const CLIMATE_UNIT: f64 = 10_000.0;
    let cdf = |value: i32| (0.5 + f64::from(value) / (2.0 * CLIMATE_UNIT)).clamp(0.0, 1.0);
    let retained: f64 = bounds
        .min_p
        .iter()
        .zip(bounds.max_p)
        .map(|(&lo, hi)| cdf(hi) - cdf(lo))
        .product();
    let side = f64::from(radius) + 1.0;
    (side * side / (1.0 - retained).max(f64::EPSILON)).ceil() as u64
}

struct SearchCosts {
    version: Version,
    gateway_margin: Option<u32>,
    legacy_village: bool,
}

impl SearchCosts {
    fn search_order(&self, condition: CompiledCondition) -> CompiledCondition {
        use CompiledCondition::{All, Any, Not};
        match condition {
            All(children) => {
                let mut required = Vec::with_capacity(children.len());
                for child in children.into_iter().map(|child| self.search_order(child)) {
                    match child {
                        All(nested) => required.extend(nested),
                        other => required.push(other),
                    }
                }
                required.sort_by_cached_key(|child| {
                    let cost = self.search_cost(child);
                    let climate = match child {
                        CompiledCondition::BiomeNear {
                            targets,
                            radius,
                            dimension: Dimension::Overworld,
                            ..
                        } if self.version.gpu_spawn => {
                            native::gpu_biome_bounds(self.version, targets)
                                .map_or(u64::MAX, |bounds| climate_cost(&bounds, *radius))
                        }
                        _ => 0,
                    };
                    (cost, climate)
                });
                All(required)
            }
            Any(children) => {
                let mut branches: Vec<_> = children
                    .into_iter()
                    .map(|child| self.search_order(child))
                    .collect();
                branches.sort_by_key(|child| self.search_cost(child));
                Any(branches)
            }
            Not(child) => Not(Box::new(self.search_order(*child))),
            leaf => leaf,
        }
    }

    fn search_cost(&self, condition: &CompiledCondition) -> (SearchCost, u32) {
        use SearchCost::*;
        // The nominal gateway envelope already ran before spawn. Wide searches
        // usually pass that test. Resolve the real 33x33 exit after cheap starts.
        let wide_gateway = |anchor: &Anchor, radius: u32| {
            matches!(anchor, Anchor::EndGateway)
                && self.gateway_margin.is_some_and(|margin| radius > margin)
        };
        let fixed = |anchor: &Anchor| !matches!(anchor, Anchor::Spawn | Anchor::NetherSpawn);
        match condition {
            CompiledCondition::StructureNear {
                anchor,
                targets,
                radius,
                ..
            } => {
                let cost = if targets.iter().any(|t| t.name == "stronghold") {
                    Stronghold
                } else if wide_gateway(anchor, *radius) {
                    GatewayTerrain
                } else if fixed(anchor) {
                    FixedStructure
                } else {
                    Structure
                };
                (cost, *radius)
            }
            CompiledCondition::StructurePieceNear {
                anchor,
                parent,
                radius,
                ..
            } => {
                let cost = match parent.name.as_str() {
                    "stronghold" => Stronghold,
                    "village" if self.legacy_village => LegacyVillage,
                    "village" => Village,
                    _ if wide_gateway(anchor, *radius) => GatewayTerrain,
                    _ if fixed(anchor) => FixedPiece,
                    _ => Piece,
                };
                (cost, *radius)
            }
            CompiledCondition::SpawnBiome { .. } => (SpawnBiome, 0),
            CompiledCondition::StrongholdEyes { .. } => (Stronghold, 0),
            CompiledCondition::BiomeNear { radius, .. } => (BiomeScan, *radius),
            CompiledCondition::All(children) | CompiledCondition::Any(children) => children
                .iter()
                .map(|child| self.search_cost(child))
                .max()
                .unwrap_or((SpawnBiome, 0)),
            CompiledCondition::Not(child) => self.search_cost(child),
        }
    }
}

fn split_names<'a>(values: impl Iterator<Item = &'a str>) -> Result<Vec<String>> {
    let names: Vec<String> = values
        .flat_map(|value| value.split(','))
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)
        .collect();
    if names.is_empty() {
        bail!("{}", tr("filter names cannot be empty", "筛选名称不能为空"));
    }
    Ok(names)
}

fn parse_radius(value: &str, specification: &str) -> Result<u32> {
    let radius = value.parse::<u32>().with_context(|| {
        if is_zh() {
            format!("条件 {specification:?} 中的半径不是非负整数")
        } else {
            format!("radius in condition {specification:?} is not a non-negative integer")
        }
    })?;
    validate_radius(radius)?;
    Ok(radius)
}

fn parse_i32(value: &str, label: &str, specification: &str) -> Result<i32> {
    value.parse::<i32>().with_context(|| {
        if is_zh() {
            format!("条件 {specification:?} 中的 {label} 不是整数")
        } else {
            format!("{label} in condition {specification:?} is not an integer")
        }
    })
}

fn default_version() -> String {
    Version::default().name.to_owned()
}

const fn default_min_count() -> u64 {
    1
}

#[cfg(test)]
mod tests {
    use super::{Anchor, CompiledCondition, CompiledFilter, FileConfig, conditions_from_flags};
    use crate::accelerator::AcceleratorKind;
    use crate::native::Version;

    #[test]
    fn rejects_unknown_json_fields() {
        let error = serde_json::from_str::<FileConfig>(
            r#"{"version":"26.2","unknown":true,"conditions":[]}"#,
        )
        .expect_err("未知字段必须报错");
        assert!(error.to_string().contains("unknown field"));

        let nested_error = serde_json::from_str::<FileConfig>(
            r#"{"conditions":[{"type":"spawn_biome","any_of":["plains"],"raduis":1}]}"#,
        )
        .expect_err("条件内的未知字段必须报错");
        assert!(nested_error.to_string().contains("unknown field"));
    }

    #[test]
    fn rejects_conflicting_stronghold_eye_fields() {
        let file: FileConfig = serde_json::from_str(
            r#"{"conditions":[{"type":"stronghold_eyes","eyes":2,"min_eyes":1}]}"#,
        )
        .expect("JSON 语法有效");
        let error =
            CompiledFilter::compile(Version::resolve(&file.version).unwrap(), file.conditions)
                .expect_err("exact eye count and range cannot be set together");
        assert!(error.to_string().contains("cannot set both"));
    }

    #[test]
    fn parses_gpu_search_settings_and_hip_alias() {
        let rocm: FileConfig =
            serde_json::from_str(r#"{"search":{"accelerator":"rocm","gpu_device":2}}"#)
                .expect("ROCm 搜索配置应有效");
        assert_eq!(rocm.search.accelerator, Some(AcceleratorKind::Rocm));
        assert_eq!(rocm.search.gpu_device, Some(2));

        let hip: FileConfig =
            serde_json::from_str(r#"{"search":{"accelerator":"hip"}}"#).expect("HIP 别名应有效");
        assert_eq!(hip.search.accelerator, Some(AcceleratorKind::Rocm));
    }

    #[test]
    fn search_order_separates_cheap_anchors_and_expensive_layouts_from_report_order() {
        use CompiledCondition::*;
        let specs = conditions_from_flags(
            &["plains".into()],
            &["overworld:cherry_grove:1024:64".into()],
            &[
                "village:384".into(),
                "fortress:128".into(),
                "end_city:96".into(),
            ],
            &[
                "village:blacksmith:512".into(),
                "fortress:blaze_spawner:256".into(),
            ],
            &["2..5".into()],
        )
        .unwrap();
        let filter = CompiledFilter::compile(Version::default(), specs).unwrap();
        let (All(search), All(display)) = (filter.search_root, filter.root) else {
            panic!()
        };
        assert!(matches!(
            search.as_slice(),
            [
                StructureNear {
                    anchor: Anchor::EndGateway,
                    ..
                },
                SpawnBiome { .. },
                StructureNear {
                    anchor: Anchor::NetherSpawn,
                    ..
                },
                StructureNear {
                    anchor: Anchor::Spawn,
                    ..
                },
                StructurePieceNear { radius: 256, .. },
                StructurePieceNear { radius: 512, .. },
                StrongholdEyes { .. },
                BiomeNear { .. }
            ]
        ));
        assert!(matches!(
            display.as_slice(),
            [
                SpawnBiome { .. },
                BiomeNear { .. },
                StructureNear {
                    anchor: Anchor::Spawn,
                    ..
                },
                StructureNear {
                    anchor: Anchor::NetherSpawn,
                    ..
                },
                StructureNear {
                    anchor: Anchor::EndGateway,
                    ..
                },
                StructurePieceNear { radius: 512, .. },
                StructurePieceNear { radius: 256, .. },
                StrongholdEyes { .. },
            ]
        ));
    }

    #[test]
    fn parses_common_cli_filters() {
        let specs = conditions_from_flags(
            &["plains,forest".to_owned()],
            &["nether:warped_forest,crimson_forest:256:32..96".to_owned()],
            &["village:512".to_owned(), "fortress,bastion:256".to_owned()],
            &["village:blacksmith,library:1024".to_owned()],
            &["2..5".to_owned()],
        )
        .expect("CLI 条件应可解析");
        let filter = CompiledFilter::compile(Version::default(), specs).expect("条件应可编译");
        let CompiledCondition::All(conditions) = filter.root else {
            panic!("根条件应为 all");
        };
        assert_eq!(conditions.len(), 6);
        assert!(conditions.iter().any(|condition| matches!(
            condition,
            CompiledCondition::StructureNear {
                anchor: Anchor::NetherSpawn,
                ..
            }
        )));
        assert!(conditions.iter().any(|condition| matches!(
            condition,
            CompiledCondition::StrongholdEyes {
                anchor: Anchor::Spawn,
                min_eyes: 2,
                max_eyes: 5,
            }
        )));
    }

    #[test]
    fn end_conditions_default_to_the_first_gateway_exit() {
        let specifications = conditions_from_flags(
            &[],
            &["end:end_highlands:64".to_owned()],
            &["end_city:500".to_owned()],
            &[],
            &[],
        )
        .expect("末地 CLI 条件应可解析");
        let filter =
            CompiledFilter::compile(Version::default(), specifications).expect("末地条件应可编译");
        let CompiledCondition::All(conditions) = filter.root else {
            panic!("根条件应为 all");
        };
        assert_eq!(conditions.len(), 2);
        assert!(conditions.iter().all(|condition| matches!(
            condition,
            CompiledCondition::BiomeNear {
                anchor: Anchor::EndGateway,
                ..
            } | CompiledCondition::StructureNear {
                anchor: Anchor::EndGateway,
                ..
            }
        )));

        let file: FileConfig = serde_json::from_str(
            r#"{"conditions":[
                {"type":"structure_near","any_of":["end_city"],"anchor":"origin","radius":500},
                {"type":"structure_near","any_of":["end_city"],"anchor":"end_gateway","radius":500},
                {"type":"structure_near","any_of":["end_city"],"anchor":"end_gateway_exit","radius":500}
            ]}"#,
        )
        .expect("显式末地锚点应可解析");
        let explicit =
            CompiledFilter::compile(Version::resolve(&file.version).unwrap(), file.conditions)
                .expect("显式末地锚点应可编译");
        let CompiledCondition::All(conditions) = explicit.root else {
            panic!("根条件应为 all");
        };
        assert!(matches!(
            conditions[0],
            CompiledCondition::StructureNear {
                anchor: Anchor::Origin,
                ..
            }
        ));
        assert!(matches!(
            conditions[1],
            CompiledCondition::StructureNear {
                anchor: Anchor::EndGateway,
                ..
            }
        ));
        assert!(matches!(
            conditions[2],
            CompiledCondition::StructureNear {
                anchor: Anchor::EndGateway,
                ..
            }
        ));
    }

    #[test]
    fn biome_y_limits_and_end_anchors_follow_each_version() {
        use crate::domain::Dimension;
        for version in Version::all() {
            for (dimension, lo, hi) in [
                (Dimension::Overworld, version.y_min, version.y_max),
                (Dimension::Nether, 0, 127),
                (Dimension::End, 0, 255),
            ] {
                let range = |min, max| super::resolve_y_range(version, dimension, None, min, max);
                assert_eq!(range(None, None).unwrap(), (64, 64));
                assert_eq!(range(Some(lo), Some(hi)).unwrap(), (lo, hi));
                assert!(range(Some(lo - 1), None).is_err());
                assert!(range(None, Some(hi + 1)).is_err());
            }
            let anchor = super::compile_anchor(version, None, Dimension::End).unwrap();
            assert_eq!(matches!(anchor, Anchor::EndGateway), version.end_gateway);
            for alias in ["end_gateway", "end_gateway_exit"] {
                let anchor = serde_json::from_value(serde_json::json!(alias)).unwrap();
                assert_eq!(
                    super::compile_anchor(version, Some(anchor), Dimension::End).is_ok(),
                    version.end_gateway
                );
            }
        }
    }

    #[test]
    fn tuning_fields_are_optional_but_strict() {
        let defaults: FileConfig = serde_json::from_str("{}").unwrap();
        assert_eq!(defaults.search.auto_tune, None);
        assert_eq!(defaults.search.gpu_memory_limit_mb, None);
        let valid: FileConfig = serde_json::from_str(r#"{"search":{"auto_tune":true,"gpu_memory_limit_mb":1,"warmup":false,"warmup_seeds":3}}"#).unwrap();
        assert_eq!(valid.search.auto_tune, Some(true));
        assert_eq!(valid.search.gpu_memory_limit_mb.unwrap().get(), 1);
        for field in [
            r#""auto_tune":1"#,
            r#""auto_tune":"false""#,
            r#""auto_tune":null"#,
            r#""gpu_memory_limit_mb":0"#,
            r#""gpu_memory_limit_mb":-1"#,
            r#""gpu_memory_limit_mb":4294967296"#,
            r#""gpu_memory_limit_mb":1.5"#,
            r#""gpu_memory_limit_mb":null"#,
            r#""gpu_memory_limit_mb":"1""#,
            r#""warmup":1"#,
            r#""warmup_seeds":0"#,
            r#""auto_tun":true"#,
        ] {
            let json = format!(r#"{{"search":{{{field}}}}}"#);
            assert!(serde_json::from_str::<FileConfig>(&json).is_err(), "{json}");
        }
    }

    #[test]
    fn all_tracked_examples_parse_and_compile() {
        let examples = [
            include_str!("../examples/village_and_nether.json"),
            include_str!("../examples/advanced.json"),
            include_str!("../examples/sulfur_caves.json"),
            include_str!("../examples/random_search.json"),
            include_str!("../examples/village_blacksmith.json"),
            include_str!("../examples/stronghold_eyes.json"),
            include_str!("../examples/cross_dim_26_2_speedrun.json"),
            include_str!("../examples/cross_dim_1_21_1_all_in_one.json"),
            include_str!("../examples/cross_dim_1_20_1_survival.json"),
            include_str!("../examples/speedrun_1_16_5_fsg.json"),
            include_str!("../examples/legacy_1_12_2_blacksmith_end.json"),
            include_str!("../examples/legacy_1_7_10_classic.json"),
            include_str!("../examples/spawn_blacksmith_stronghold_26_2.json"),
        ];
        for json in examples {
            let file: FileConfig = serde_json::from_str(json).expect("示例 JSON 应有效");
            CompiledFilter::compile(Version::resolve(&file.version).unwrap(), file.conditions)
                .expect("示例条件应可编译");
        }
    }

    #[test]
    fn common_disks_require_proven_anchor_bounds() {
        use super::{MAX_RADIUS, covering_disk};
        let fixed = Anchor::Coordinates { x: -3, z: 9 };
        assert_eq!(covering_disk(Anchor::Spawn, 12, fixed, 8, None), None);
        assert_eq!(
            covering_disk(Anchor::EndGateway, 12, fixed, 8, Some(80)),
            None
        );
        assert_eq!(
            covering_disk(Anchor::NetherSpawn, 3, Anchor::Origin, 1, Some(81)),
            Some((Anchor::Coordinates { x: 0, z: 0 }, 16))
        );
        assert!(covering_disk(Anchor::Spawn, MAX_RADIUS, fixed, 8, Some(80)).is_none());
        for a in -4i32..5 {
            for b in -4i32..5 {
                let other = Anchor::Coordinates { x: a, z: b };
                let (Anchor::Coordinates { x, z }, radius) =
                    covering_disk(fixed, 7, other, 9, None).unwrap()
                else {
                    panic!()
                };
                for (cx, cz, r) in [(-3, 9, 7), (a, b, 9)] {
                    assert!(x.abs_diff(cx).pow(2) + z.abs_diff(cz).pow(2) <= (radius - r).pow(2));
                }
            }
        }
    }

    #[test]
    fn de_morgan_preserves_only_necessary_positive_counts() {
        let specs = serde_json::from_str(
            r#"[{"type":"not","condition":{"type":"any","conditions":[
            {"type":"structure_near","any_of":["village"],"radius":256,"min_count":0,"max_count":2},
            {"type":"structure_near","any_of":["village"],"radius":64,"min_count":1,"max_count":5},
            {"type":"not","condition":{"type":"spawn_biome","any_of":["plains","forest"]}}
        ]}},{"type":"spawn_biome","any_of":["forest","desert"]}]"#,
        )
        .unwrap();
        let filter = CompiledFilter::compile(Version::default(), specs).unwrap();
        assert!(matches!(&*filter.requirements, [
            CompiledCondition::StructureNear {min_count:3,max_count:None, ..},
            CompiledCondition::SpawnBiome {targets}
        ] if targets.len()==1 && targets[0].name=="forest"));
    }
}
