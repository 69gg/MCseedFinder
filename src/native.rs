use std::ffi::{CStr, CString, c_char, c_int, c_uint, c_ulonglong};
use std::ptr::NonNull;

use anyhow::{Context, Result, anyhow, bail};

use crate::domain::{Dimension, Position, SpawnInfo};
use crate::i18n::{is_zh, tr};

const HIT_CAPACITY: usize = 8;

#[repr(C)]
struct RawVersion {
    name: *const c_char,
    mc: i32,
    y_min: i32,
    y_max: i32,
    stronghold_count: i32,
    stronghold_distance: i32,
    stronghold_spread: i32,
    end_gateway: i32,
    gpu_spawn_algorithm: i32,
    gpu_stronghold: i32,
    gpu_end_gateway: i32,
    legacy_village: i32,
}

#[derive(Debug, Clone, Copy, serde::Serialize)]
pub struct Version {
    #[serde(skip)]
    id: i32,
    pub name: &'static str,
    pub y_min: i32,
    pub y_max: i32,
    pub stronghold_count: i32,
    pub stronghold_distance: i32,
    pub stronghold_spread: i32,
    pub end_gateway: bool,
    pub gpu_spawn: bool,
    pub gpu_stronghold: bool,
    pub gpu_end_gateway: bool,
    #[serde(skip)]
    pub legacy_village: bool,
    pub default: bool,
}

impl Version {
    fn at(id: i32) -> Self {
        // The native registry and its names have static storage. Only IDs
        // obtained from that same registry reach this private constructor.
        let raw = unsafe { mcseed_version_at(id).as_ref() }.expect("invalid native version ID");
        let name = unsafe { CStr::from_ptr(raw.name) }
            .to_str()
            .expect("invalid version name");
        Self {
            id,
            name,
            y_min: raw.y_min,
            y_max: raw.y_max,
            stronghold_count: raw.stronghold_count,
            stronghold_distance: raw.stronghold_distance,
            stronghold_spread: raw.stronghold_spread,
            end_gateway: raw.end_gateway != 0,
            gpu_spawn: raw.gpu_spawn_algorithm != 0,
            gpu_stronghold: raw.gpu_stronghold != 0,
            gpu_end_gateway: raw.gpu_end_gateway != 0,
            legacy_village: raw.legacy_village != 0,
            default: id == unsafe { mcseed_default_version_id() },
        }
    }

    pub fn all() -> Vec<Self> {
        (0..unsafe { mcseed_version_count() })
            .map(Self::at)
            .collect()
    }

    fn list_command(self, kind: &str) -> String {
        if self.default {
            format!("mcseed-finder list {kind}")
        } else {
            format!("mcseed-finder --mc-version {} list {kind}", self.name)
        }
    }

    pub fn resolve(name: &str) -> Result<Self> {
        let id = CString::new(name).map_or(-1, |name| unsafe {
            mcseed_version_id_from_name(name.as_ptr())
        });
        if id < 0 {
            if is_zh() {
                bail!(
                    "不支持 Minecraft 版本 {name:?}，请运行 `mcseed-finder list versions` 查看可用版本"
                );
            }
            bail!(
                "unsupported Minecraft version {name:?}. Run `mcseed-finder list versions` for supported versions"
            );
        }
        Ok(Self::at(id))
    }
}

impl Default for Version {
    fn default() -> Self {
        Self::at(unsafe { mcseed_default_version_id() })
    }
}

#[repr(C)]
struct RawContext {
    _private: [u8; 0],
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct RawHit {
    x: i32,
    y: i32,
    z: i32,
    id: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RawPieceHit {
    x: i32,
    y: i32,
    z: i32,
    parent_x: i32,
    parent_z: i32,
    eye_mask: i32,
    name: *const c_char,
}

impl Default for RawPieceHit {
    fn default() -> Self {
        Self {
            x: 0,
            y: i32::MIN,
            z: 0,
            parent_x: 0,
            parent_z: 0,
            eye_mask: -1,
            name: std::ptr::null(),
        }
    }
}

unsafe extern "C" {
    fn mcseed_version_count() -> c_int;
    fn mcseed_default_version_id() -> c_int;
    fn mcseed_version_at(id: c_int) -> *const RawVersion;
    fn mcseed_version_id_from_name(name: *const c_char) -> c_int;
    fn mcseed_context_create_for_version(version_id: c_int) -> *mut RawContext;
    fn mcseed_context_destroy(context: *mut RawContext);
    fn mcseed_context_set_seed(context: *mut RawContext, seed: c_ulonglong);
    fn mcseed_context_set_spawn_anchor(context: *mut RawContext, x: c_int, z: c_int);
    fn mcseed_spawn(context: *mut RawContext, spawn: *mut RawHit, biome_id: *mut c_int) -> c_int;
    fn mcseed_spawn_from_estimate(
        context: *mut RawContext,
        estimate_x: c_int,
        estimate_z: c_int,
        spawn: *mut RawHit,
        biome_id: *mut c_int,
    ) -> c_int;
    fn mcseed_estimated_spawn(context: *mut RawContext, spawn: *mut RawHit) -> c_int;
    #[cfg(test)]
    fn mcseed_estimated_spawn_reference(context: *mut RawContext, spawn: *mut RawHit) -> c_int;
    fn mcseed_spawn_refinement_radius(version_id: c_int, radius: *mut c_uint) -> c_int;
    fn mcseed_spawn_origin_radius(version_id: c_int, radius: *mut c_uint) -> c_int;
    fn mcseed_first_end_gateway_exit(context: *mut RawContext, exit: *mut RawHit) -> c_int;
    fn mcseed_end_gateway_gpu_margin(version_id: c_int, radius: *mut c_uint) -> c_int;
    fn mcseed_spawn_search_config(version_id: c_int, config: *mut GpuSpawnConfig) -> c_int;
    fn mcseed_gpu_biome_bounds(
        version_id: c_int,
        biome_ids: *const c_int,
        biome_count: usize,
        bounds: *mut GpuBiomeBounds,
    ) -> c_int;
    fn mcseed_gpu_biome_config(
        version_id: c_int,
        biome_ids: *const c_int,
        biome_count: usize,
        y_min: c_int,
        y_max: c_int,
        radius: u32,
        predicate: *mut GpuBiomePredicate,
    ) -> c_int;

    fn mcseed_biome_count(version_id: c_int) -> c_int;
    fn mcseed_biome_name_at(version_id: c_int, index: c_int) -> *const c_char;
    fn mcseed_biome_id_at(version_id: c_int, index: c_int) -> c_int;
    fn mcseed_biome_dimension_at(version_id: c_int, index: c_int) -> c_int;
    fn mcseed_biome_id_from_name(version_id: c_int, name: *const c_char) -> c_int;
    fn mcseed_biome_name_from_id(version_id: c_int, id: c_int) -> *const c_char;

    fn mcseed_structure_count(version_id: c_int) -> c_int;
    fn mcseed_structure_name_at(version_id: c_int, index: c_int) -> *const c_char;
    fn mcseed_structure_id_at(version_id: c_int, index: c_int) -> c_int;
    fn mcseed_structure_dimension_at(version_id: c_int, index: c_int) -> c_int;
    fn mcseed_structure_accuracy_at(version_id: c_int, index: c_int) -> c_int;
    fn mcseed_structure_id_from_name(version_id: c_int, name: *const c_char) -> c_int;
    fn mcseed_structure_gpu_config(
        version_id: c_int,
        structure_id: c_int,
        config: *mut GpuStructureConfig,
    ) -> c_int;

    fn mcseed_piece_count(version_id: c_int) -> c_int;
    fn mcseed_piece_name_at(version_id: c_int, index: c_int) -> *const c_char;
    fn mcseed_piece_structure_id_at(version_id: c_int, index: c_int) -> c_int;
    fn mcseed_piece_accuracy_at(version_id: c_int, index: c_int) -> c_int;
    fn mcseed_piece_is_group_at(version_id: c_int, index: c_int) -> c_int;
    fn mcseed_piece_selector_valid(
        version_id: c_int,
        structure_id: c_int,
        name: *const c_char,
    ) -> c_int;

    fn mcseed_find_biomes_masked(
        context: *mut RawContext,
        dimension: c_int,
        biome_ids: *const c_int,
        biome_count: usize,
        anchor_x: c_int,
        anchor_z: c_int,
        radius: c_uint,
        y_min: c_int,
        y_max: c_int,
        limit: c_ulonglong,
        hits: *mut RawHit,
        hit_capacity: usize,
        found: *mut c_ulonglong,
        limit_reached: *mut c_int,
        grid_words: *const u32,
        word_count: usize,
    ) -> c_int;

    fn mcseed_find_structure(
        context: *mut RawContext,
        structure_id: c_int,
        anchor_x: c_int,
        anchor_z: c_int,
        radius: c_uint,
        limit: c_ulonglong,
        hits: *mut RawHit,
        hit_capacity: usize,
        found: *mut c_ulonglong,
        limit_reached: *mut c_int,
    ) -> c_int;

    fn mcseed_find_structure_pieces(
        context: *mut RawContext,
        structure_id: c_int,
        selectors: *const *const c_char,
        selector_count: usize,
        anchor_x: c_int,
        anchor_z: c_int,
        radius: c_uint,
        limit: c_ulonglong,
        hits: *mut RawPieceHit,
        hit_capacity: usize,
        found: *mut c_ulonglong,
        limit_reached: *mut c_int,
    ) -> c_int;

    fn mcseed_nearest_stronghold_portal(
        context: *mut RawContext,
        anchor_x: c_int,
        anchor_z: c_int,
        hit: *mut RawPieceHit,
    ) -> c_int;

    fn mcseed_gpu_reference_filter(
        candidates: *const GpuCandidate,
        candidate_count: usize,
        configs: *const GpuStructureConfig,
        config_count: usize,
        predicates: *const GpuPredicate,
        predicate_count: usize,
        matches: *mut u8,
    );
    fn mcseed_gpu_reference_pair_filter(
        candidates: *const GpuCandidate,
        candidate_count: usize,
        configs: *const GpuStructureConfig,
        config_count: usize,
        predicates: *const GpuPairPredicate,
        predicate_count: usize,
        matches: *mut u8,
    );
}

/// Shared by all filter plans while creating a single GPU pipeline.
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct GpuBudget {
    pub remaining: usize,
    pub batch_stride: usize,
    pub cache_stride: usize,
}

impl GpuBudget {
    pub fn new(limit_mb: Option<std::num::NonZeroU32>) -> Self {
        Self {
            remaining: limit_mb
                .map_or(usize::MAX, |mb| (mb.get() as usize).saturating_mul(1 << 20)),
            batch_stride: 0,
            cache_stride: 0,
        }
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct GpuStructureConfig {
    pub kind: i32,
    pub salt: i32,
    pub region_size: i32,
    pub chunk_range: i32,
    pub flags: i32,
    pub reserved: i32,
}

pub(crate) const GPU_PLACEMENT_STRONGHOLD: i32 = 7;

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct GpuBiomeBounds {
    pub min_p: [i32; GPU_SPAWN_NOISE_COUNT - 1],
    pub max_p: [i32; GPU_SPAWN_NOISE_COUNT - 1],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct GpuCaveLeaf {
    horizontal: GpuBiomeBounds,
    depth_min: i32,
    depth_max: i32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct GpuCaveConfig {
    surface: GpuBiomeBounds,
    leaves: [GpuCaveLeaf; 8],
    rounding: [i32; GPU_SPAWN_NOISE_COUNT - 1],
    pub qy_min: i32,
    pub qy_max: i32,
    exclusive_max: i32,
    pub count: u32,
    version_id: i32,
    pub biome_id: i32,
    pub mask_words: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct GpuBiomePredicate {
    pub bounds: GpuBiomeBounds,
    pub radius: u32,
    pub anchor_kind: i32,
    pub anchor_x: i32,
    pub anchor_z: i32,
    pub cave: GpuCaveConfig,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct GpuPredicate {
    pub config_offset: u32,
    pub config_count: u32,
    pub radius: u32,
    pub anchor_kind: i32,
    pub anchor_x: i32,
    pub anchor_z: i32,
    pub minimum: u64,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct GpuPairPredicate {
    pub left_config_offset: u32,
    pub left_config_count: u32,
    pub right_config_offset: u32,
    pub right_config_count: u32,
    pub left_radius: u32,
    pub right_radius: u32,
    pub anchor_radius: u32,
    pub left_coordinate_shift: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct GpuCandidate {
    pub seed: u64,
    pub spawn_x: i32,
    pub spawn_z: i32,
}

pub(crate) const GPU_SPAWN_MULTI_NOISE_ORIGIN_BIAS: u32 = 1;
const GPU_SPAWN_MULTI_NOISE_QUARTIC: u32 = 2;
pub(crate) const GPU_SPAWN_NOISE_COUNT: usize = 6;
pub(crate) const GPU_SPAWN_TARGET_COUNT: usize = 7;
pub(crate) const GPU_SPAWN_MAX_PERLINS: usize = 48;

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct GpuSpawnNoise {
    pub octave_a_offset: u32,
    pub octave_a_count: u32,
    pub octave_b_offset: u32,
    pub octave_b_count: u32,
    pub amplitude: f64,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct GpuSpawnPerlin {
    pub parameter_seed_xor_lo: u64,
    pub parameter_seed_xor_hi: u64,
    pub octave_seed_xor_lo: u64,
    pub octave_seed_xor_hi: u64,
    pub amplitude: f64,
    pub lacunarity: f64,
    pub half: u32,
    pub reserved: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct GpuSpawnConfig {
    pub algorithm: u32,
    pub noise_count: u32,
    pub perlin_count: u32,
    pub outer_radius: u32,
    pub outer_step: u32,
    pub inner_radius: u32,
    pub inner_step: u32,
    pub output_rounding_radius: u32,
    pub fitness_scale: u64,
    pub noises: [GpuSpawnNoise; GPU_SPAWN_NOISE_COUNT],
    pub perlins: [GpuSpawnPerlin; GPU_SPAWN_MAX_PERLINS],
    pub targets: [[i64; 2]; GPU_SPAWN_TARGET_COUNT],
}

impl Default for GpuSpawnConfig {
    fn default() -> Self {
        Self {
            algorithm: 0,
            noise_count: 0,
            perlin_count: 0,
            outer_radius: 0,
            outer_step: 0,
            inner_radius: 0,
            inner_step: 0,
            output_rounding_radius: 0,
            fitness_scale: 0,
            noises: [GpuSpawnNoise::default(); GPU_SPAWN_NOISE_COUNT],
            perlins: [GpuSpawnPerlin::default(); GPU_SPAWN_MAX_PERLINS],
            targets: [[0; 2]; GPU_SPAWN_TARGET_COUNT],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BiomeInfo {
    pub id: i32,
    pub name: String,
    pub dimension: Dimension,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StructureInfo {
    pub id: i32,
    pub name: String,
    pub dimension: Dimension,
    pub accuracy: StructureAccuracy,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PieceInfo {
    pub structure_id: i32,
    pub name: String,
    pub accuracy: PieceAccuracy,
    pub is_group: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PieceAccuracy {
    Exact,
    ApproximateTerrain,
    Partial,
}

impl PieceAccuracy {
    pub fn description(self) -> &'static str {
        match self {
            Self::Exact => tr(
                "exact piece types and horizontal layout",
                "部件类型与水平布局精确",
            ),
            Self::ApproximateTerrain => tr(
                "exact template pools and RNG sequence, approximate surface terrain",
                "模板池与随机序列精确，地表高度近似",
            ),
            Self::Partial => tr(
                "only a stable subset of pieces is implemented natively",
                "底层只实现该结构的稳定部件子集",
            ),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StructureAccuracy {
    PlacementAndBiome,
    ApproximateTerrain,
    CandidateOnly,
}

impl StructureAccuracy {
    pub fn description(self) -> &'static str {
        match self {
            Self::PlacementAndBiome => tr(
                "placement, biome, and terrain checks",
                "放置、生物群系及可用地形校验",
            ),
            Self::ApproximateTerrain => tr(
                "exact placement and biome, approximate surface terrain",
                "放置与生物群系精确，地表高度近似",
            ),
            Self::CandidateOnly => tr(
                "exact placement and biome; internal terrain may reject generation",
                "放置与生物群系精确，内部地形可能使生成失败",
            ),
        }
    }
}

#[derive(Debug, Clone)]
pub struct NativeHit {
    pub position: Position,
    pub id: i32,
}

#[derive(Debug, Clone)]
pub struct ScanResult {
    pub found: u64,
    pub limit_reached: bool,
    pub hits: Vec<NativeHit>,
}

#[derive(Debug, Clone)]
pub struct NativePieceHit {
    pub name: String,
    pub position: Position,
    pub parent_position: Position,
    pub eye_mask: Option<u16>,
}

#[derive(Debug, Clone)]
pub struct PieceScanResult {
    pub found: u64,
    pub limit_reached: bool,
    pub hits: Vec<NativePieceHit>,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct NativeSpawn {
    pub position: Position,
    pub biome_id: i32,
}

impl NativeSpawn {
    pub fn into_info(self, version: Version) -> Result<SpawnInfo> {
        let biome = biome_name(version, self.biome_id).ok_or_else(|| {
            if is_zh() {
                anyhow!("出生点返回了未知生物群系 ID {}", self.biome_id)
            } else {
                anyhow!("spawn returned unknown biome ID {}", self.biome_id)
            }
        })?;
        Ok(SpawnInfo {
            position: self.position,
            biome,
            biome_id: self.biome_id,
        })
    }
}

pub struct NativeContext {
    pub version: Version,
    raw: NonNull<RawContext>,
}

impl NativeContext {
    pub fn new(version: Version) -> Result<Self> {
        let raw = unsafe { mcseed_context_create_for_version(version.id) };
        let raw = NonNull::new(raw).ok_or_else(|| {
            anyhow!(
                "{}",
                tr("failed to allocate world generator", "无法分配世界生成器")
            )
        })?;
        Ok(Self { raw, version })
    }

    pub fn set_seed(&mut self, seed: i64) {
        unsafe { mcseed_context_set_seed(self.raw.as_ptr(), seed as u64) };
    }

    pub(crate) fn spawn_raw(&mut self) -> Result<NativeSpawn> {
        let mut raw_hit = RawHit::default();
        let mut biome_id = -1;
        let status = unsafe { mcseed_spawn(self.raw.as_ptr(), &mut raw_hit, &mut biome_id) };
        ensure_status(status, tr("compute spawn", "计算出生点"))?;
        Ok(NativeSpawn {
            position: Position {
                x: raw_hit.x,
                y: Some(raw_hit.y),
                z: raw_hit.z,
            },
            biome_id,
        })
    }

    pub(crate) fn set_spawn_anchor(&mut self, position: Position) {
        unsafe { mcseed_context_set_spawn_anchor(self.raw.as_ptr(), position.x, position.z) };
    }

    pub(crate) fn spawn_anchor(&mut self, estimate: Option<Position>) -> Result<Position> {
        let mut hit = RawHit::default();
        let status = unsafe {
            match estimate {
                Some(pos) => mcseed_spawn_from_estimate(
                    self.raw.as_ptr(),
                    pos.x,
                    pos.z,
                    &mut hit,
                    std::ptr::null_mut(),
                ),
                None => mcseed_spawn(self.raw.as_ptr(), &mut hit, std::ptr::null_mut()),
            }
        };
        ensure_status(status, tr("compute spawn anchor", "计算出生点水平坐标"))?;
        Ok(Position {
            x: hit.x,
            y: None,
            z: hit.z,
        })
    }

    #[cfg(test)]
    fn spawn_from_estimate(&mut self, estimate: Position) -> Result<NativeSpawn> {
        self.spawn_anchor(Some(estimate))?;
        self.spawn_raw()
    }

    pub fn spawn(&mut self) -> Result<SpawnInfo> {
        self.spawn_raw()?.into_info(self.version)
    }

    pub(crate) fn first_end_gateway_exit(&mut self) -> Result<Position> {
        let mut raw_hit = RawHit::default();
        let status = unsafe { mcseed_first_end_gateway_exit(self.raw.as_ptr(), &mut raw_hit) };
        ensure_status(
            status,
            tr(
                "compute first End gateway outer-island exit",
                "计算首个末地折跃门的外岛出口",
            ),
        )?;
        Ok(Position {
            x: raw_hit.x,
            y: None,
            z: raw_hit.z,
        })
    }

    pub(crate) fn estimated_spawn(&mut self) -> Result<Position> {
        let mut raw_hit = RawHit::default();
        let status = unsafe { mcseed_estimated_spawn(self.raw.as_ptr(), &mut raw_hit) };
        ensure_status(status, tr("estimate spawn", "估算出生点"))?;
        Ok(Position {
            x: raw_hit.x,
            y: None,
            z: raw_hit.z,
        })
    }

    #[cfg(test)]
    pub(crate) fn estimated_spawn_reference(&mut self) -> Result<Position> {
        let mut raw_hit = RawHit::default();
        let status = unsafe { mcseed_estimated_spawn_reference(self.raw.as_ptr(), &mut raw_hit) };
        ensure_status(
            status,
            tr(
                "estimate spawn with reference algorithm",
                "使用参考算法估算出生点",
            ),
        )?;
        Ok(Position {
            x: raw_hit.x,
            y: None,
            z: raw_hit.z,
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn find_biomes(
        &mut self,
        dimension: Dimension,
        biome_ids: &[i32],
        anchor_x: i32,
        anchor_z: i32,
        radius: u32,
        y_min: i32,
        y_max: i32,
        limit: u64,
        collect_hits: bool,
        grid: Option<&[u32]>,
    ) -> Result<ScanResult> {
        let mut raw_hits = if collect_hits {
            vec![RawHit::default(); HIT_CAPACITY]
        } else {
            Vec::new()
        };
        let mut found = 0;
        let mut limit_reached = 0;
        let (hits_pointer, hit_capacity) = hit_buffer(&mut raw_hits);
        let status = unsafe {
            mcseed_find_biomes_masked(
                self.raw.as_ptr(),
                dimension.as_raw(),
                biome_ids.as_ptr(),
                biome_ids.len(),
                anchor_x,
                anchor_z,
                radius,
                y_min,
                y_max,
                limit,
                hits_pointer,
                hit_capacity,
                &mut found,
                &mut limit_reached,
                grid.map_or(std::ptr::null(), <[u32]>::as_ptr),
                grid.map_or(0, <[u32]>::len),
            )
        };
        ensure_status(status, tr("scan biomes", "扫描生物群系"))?;
        Ok(scan_result(raw_hits, found, limit_reached))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn find_structure(
        &mut self,
        structure_id: i32,
        anchor_x: i32,
        anchor_z: i32,
        radius: u32,
        limit: u64,
        collect_hits: bool,
    ) -> Result<ScanResult> {
        let mut raw_hits = if collect_hits {
            vec![RawHit::default(); HIT_CAPACITY]
        } else {
            Vec::new()
        };
        let mut found = 0;
        let mut limit_reached = 0;
        let (hits_pointer, hit_capacity) = hit_buffer(&mut raw_hits);
        let status = unsafe {
            mcseed_find_structure(
                self.raw.as_ptr(),
                structure_id,
                anchor_x,
                anchor_z,
                radius,
                limit,
                hits_pointer,
                hit_capacity,
                &mut found,
                &mut limit_reached,
            )
        };
        ensure_status(status, tr("scan structures", "扫描结构"))?;
        Ok(scan_result(raw_hits, found, limit_reached))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn find_structure_pieces(
        &mut self,
        structure_id: i32,
        selectors: &[String],
        anchor_x: i32,
        anchor_z: i32,
        radius: u32,
        limit: u64,
        collect_hits: bool,
    ) -> Result<PieceScanResult> {
        if selectors.is_empty() {
            bail!(
                "{}",
                tr(
                    "piece selector list cannot be empty",
                    "子结构选择器不能为空"
                )
            );
        }
        let selectors = selectors
            .iter()
            .map(|selector| {
                CString::new(selector.as_str()).context(tr(
                    "piece selector contains NUL byte",
                    "子结构选择器包含 NUL 字符",
                ))
            })
            .collect::<Result<Vec<_>>>()?;
        let selector_pointers: Vec<*const c_char> =
            selectors.iter().map(|selector| selector.as_ptr()).collect();
        let mut raw_hits = if collect_hits {
            vec![RawPieceHit::default(); HIT_CAPACITY]
        } else {
            Vec::new()
        };
        let mut found = 0;
        let mut limit_reached = 0;
        let (hits_pointer, hit_capacity) = if raw_hits.is_empty() {
            (std::ptr::null_mut(), 0)
        } else {
            (raw_hits.as_mut_ptr(), raw_hits.len())
        };
        let status = unsafe {
            mcseed_find_structure_pieces(
                self.raw.as_ptr(),
                structure_id,
                selector_pointers.as_ptr(),
                selector_pointers.len(),
                anchor_x,
                anchor_z,
                radius,
                limit,
                hits_pointer,
                hit_capacity,
                &mut found,
                &mut limit_reached,
            )
        };
        ensure_status(status, tr("scan structure pieces", "扫描结构子部件"))?;
        let stored = usize::try_from(found)
            .unwrap_or(usize::MAX)
            .min(raw_hits.len());
        let hits = raw_hits
            .into_iter()
            .take(stored)
            .map(native_piece_hit)
            .collect::<Result<Vec<_>>>()?;
        Ok(PieceScanResult {
            found,
            limit_reached: limit_reached != 0,
            hits,
        })
    }

    pub fn nearest_stronghold_portal(
        &mut self,
        anchor_x: i32,
        anchor_z: i32,
    ) -> Result<NativePieceHit> {
        let mut raw_hit = RawPieceHit::default();
        let status = unsafe {
            mcseed_nearest_stronghold_portal(self.raw.as_ptr(), anchor_x, anchor_z, &mut raw_hit)
        };
        ensure_status(
            status,
            tr(
                "locate nearest stronghold portal room",
                "定位最近要塞传送门房",
            ),
        )?;
        native_piece_hit(raw_hit)
    }
}

fn native_piece_hit(hit: RawPieceHit) -> Result<NativePieceHit> {
    let eye_mask = match hit.eye_mask {
        -1 => None,
        0..=0x0fff => Some(
            u16::try_from(hit.eye_mask)
                .context(tr("invalid end portal eye mask", "末地传送门眼框掩码无效"))?,
        ),
        value => {
            if is_zh() {
                bail!("末地传送门眼框掩码超出 12 位范围：{value}");
            } else {
                bail!("end portal eye mask out of 12-bit range: {value}");
            }
        }
    };
    Ok(NativePieceHit {
        name: required_c_string(hit.name)?,
        position: Position {
            x: hit.x,
            y: (hit.y != i32::MIN).then_some(hit.y),
            z: hit.z,
        },
        parent_position: Position {
            x: hit.parent_x,
            y: None,
            z: hit.parent_z,
        },
        eye_mask,
    })
}

impl Drop for NativeContext {
    fn drop(&mut self) {
        unsafe { mcseed_context_destroy(self.raw.as_ptr()) };
    }
}

pub fn biomes(version: Version) -> Result<Vec<BiomeInfo>> {
    let count = unsafe { mcseed_biome_count(version.id) };
    if count < 0 {
        bail!(
            "{}",
            tr("failed to read biome registry", "读取生物群系列表失败")
        );
    }
    (0..count)
        .map(|index| {
            let id = unsafe { mcseed_biome_id_at(version.id, index) };
            let dimension = unsafe { mcseed_biome_dimension_at(version.id, index) };
            Ok(BiomeInfo {
                id,
                name: required_c_string(unsafe { mcseed_biome_name_at(version.id, index) })?,
                dimension: Dimension::from_raw(dimension).ok_or_else(|| {
                    if is_zh() {
                        anyhow!("生物群系 {id} 的维度无效：{dimension}")
                    } else {
                        anyhow!("invalid dimension for biome {id}: {dimension}")
                    }
                })?,
            })
        })
        .collect()
}

pub fn structures(version: Version) -> Result<Vec<StructureInfo>> {
    let count = unsafe { mcseed_structure_count(version.id) };
    if count < 0 {
        bail!(
            "{}",
            tr("failed to read structure registry", "读取结构列表失败")
        );
    }
    (0..count)
        .map(|index| {
            let id = unsafe { mcseed_structure_id_at(version.id, index) };
            let dimension = unsafe { mcseed_structure_dimension_at(version.id, index) };
            let accuracy = match unsafe { mcseed_structure_accuracy_at(version.id, index) } {
                0 => StructureAccuracy::PlacementAndBiome,
                1 => StructureAccuracy::ApproximateTerrain,
                2 => StructureAccuracy::CandidateOnly,
                value => {
                    if is_zh() {
                        bail!("结构 {id} 的精度等级无效：{value}");
                    } else {
                        bail!("invalid accuracy level for structure {id}: {value}");
                    }
                }
            };
            Ok(StructureInfo {
                id,
                name: required_c_string(unsafe { mcseed_structure_name_at(version.id, index) })?,
                dimension: Dimension::from_raw(dimension).ok_or_else(|| {
                    if is_zh() {
                        anyhow!("结构 {id} 的维度无效：{dimension}")
                    } else {
                        anyhow!("invalid dimension for structure {id}: {dimension}")
                    }
                })?,
                accuracy,
            })
        })
        .collect()
}

pub fn pieces(version: Version) -> Result<Vec<PieceInfo>> {
    let count = unsafe { mcseed_piece_count(version.id) };
    if count < 0 {
        bail!(
            "{}",
            tr("failed to read piece registry", "读取子结构列表失败")
        );
    }
    (0..count)
        .map(|index| {
            let structure_id = unsafe { mcseed_piece_structure_id_at(version.id, index) };
            let accuracy = match unsafe { mcseed_piece_accuracy_at(version.id, index) } {
                0 => PieceAccuracy::Exact,
                1 => PieceAccuracy::ApproximateTerrain,
                2 => PieceAccuracy::Partial,
                value => {
                    if is_zh() {
                        bail!("子结构注册项 {index} 的精度等级无效：{value}");
                    } else {
                        bail!("invalid accuracy level for piece entry {index}: {value}");
                    }
                }
            };
            let is_group = match unsafe { mcseed_piece_is_group_at(version.id, index) } {
                0 => false,
                1 => true,
                value => {
                    if is_zh() {
                        bail!("子结构注册项 {index} 的分组标志无效：{value}");
                    } else {
                        bail!("invalid group flag for piece entry {index}: {value}");
                    }
                }
            };
            Ok(PieceInfo {
                structure_id,
                name: required_c_string(unsafe { mcseed_piece_name_at(version.id, index) })?,
                accuracy,
                is_group,
            })
        })
        .collect()
}

pub fn biome_by_name(version: Version, name: &str) -> Result<BiomeInfo> {
    let normalized = normalize_resource_name(name);
    let c_name = CString::new(normalized.as_str()).context(tr(
        "biome name contains NUL byte",
        "生物群系名称包含 NUL 字符",
    ))?;
    let id = unsafe { mcseed_biome_id_from_name(version.id, c_name.as_ptr()) };
    if id < 0 {
        let command = version.list_command("biomes");
        if is_zh() {
            bail!("未知生物群系 {name:?}；运行 `{command}` 查看名称");
        } else {
            bail!("unknown biome {name:?}; run `{command}` to list valid names");
        }
    }
    let info = biomes(version)?
        .into_iter()
        .find(|candidate| candidate.id == id)
        .ok_or_else(|| {
            if is_zh() {
                anyhow!("生物群系注册表中缺少 ID {id}")
            } else {
                anyhow!("biome registry missing ID {id}")
            }
        })?;
    Ok(info)
}

pub fn structure_by_name(version: Version, name: &str) -> Result<StructureInfo> {
    let normalized = normalize_resource_name(name);
    let c_name = CString::new(normalized.as_str()).context(tr(
        "structure name contains NUL byte",
        "结构名称包含 NUL 字符",
    ))?;
    let id = unsafe { mcseed_structure_id_from_name(version.id, c_name.as_ptr()) };
    if id < 0 {
        let command = version.list_command("structures");
        if is_zh() {
            bail!("未知结构 {name:?}；运行 `{command}` 查看名称");
        } else {
            bail!("unknown structure {name:?}; run `{command}` to list valid names");
        }
    }
    structures(version)?
        .into_iter()
        .find(|candidate| candidate.id == id)
        .ok_or_else(|| {
            if is_zh() {
                anyhow!("结构注册表中缺少 ID {id}")
            } else {
                anyhow!("structure registry missing ID {id}")
            }
        })
}

pub(crate) fn gpu_structure_config(
    version: Version,
    structure_id: i32,
) -> Result<Option<GpuStructureConfig>> {
    let mut config = GpuStructureConfig::default();
    match unsafe { mcseed_structure_gpu_config(version.id, structure_id, &mut config) } {
        1 => {
            if config.kind <= 0 || config.region_size <= 0 || config.chunk_range <= 0 {
                if is_zh() {
                    bail!("结构 {structure_id} 返回了无效的 GPU 放置配置");
                } else {
                    bail!("structure {structure_id} returned invalid GPU placement config");
                }
            }
            if config.kind == GPU_PLACEMENT_STRONGHOLD && (config.salt <= 0 || config.reserved < 0)
            {
                if is_zh() {
                    bail!("结构 {structure_id} 返回了无效的 GPU 强要塞配置");
                } else {
                    bail!("structure {structure_id} returned invalid GPU stronghold config");
                }
            }
            Ok(Some(config))
        }
        0 => Ok(None),
        status => {
            if is_zh() {
                bail!("读取结构 {structure_id} 的 GPU 放置配置失败（错误码 {status}）");
            } else {
                bail!(
                    "failed to read GPU placement config for structure {structure_id} (status {status})"
                );
            }
        }
    }
}

pub(crate) fn spawn_refinement_radius(version: Version) -> Result<Option<u32>> {
    let mut radius = 0;
    match unsafe { mcseed_spawn_refinement_radius(version.id, &mut radius) } {
        1 => Ok(Some(radius)),
        0 => Ok(None),
        status => {
            if is_zh() {
                bail!("读取出生点细化半径失败（错误码 {status}）");
            } else {
                bail!("failed to read spawn refinement radius (status {status})");
            }
        }
    }
}

pub(crate) fn spawn_origin_radius(version: Version) -> Result<Option<u32>> {
    let mut radius = 0;
    match unsafe { mcseed_spawn_origin_radius(version.id, &mut radius) } {
        1 => Ok(Some(radius)),
        0 => Ok(None),
        status => {
            if is_zh() {
                bail!("读取出生点原点半径失败（错误码 {status}）");
            } else {
                bail!("failed to read spawn origin radius (status {status})");
            }
        }
    }
}

pub(crate) fn end_gateway_gpu_margin(version: Version) -> Result<Option<u32>> {
    let mut radius = 0;
    match unsafe { mcseed_end_gateway_gpu_margin(version.id, &mut radius) } {
        1 => Ok(Some(radius)),
        0 => Ok(None),
        status => {
            if is_zh() {
                bail!("读取末地折跃门 GPU 包络半径失败（错误码 {status}）");
            } else {
                bail!("failed to read End gateway GPU margin (status {status})");
            }
        }
    }
}

pub(crate) fn gpu_biome_bounds(version: Version, targets: &[BiomeInfo]) -> Option<GpuBiomeBounds> {
    let ids: Vec<_> = targets.iter().map(|target| target.id).collect();
    let mut bounds = GpuBiomeBounds::default();
    let status =
        unsafe { mcseed_gpu_biome_bounds(version.id, ids.as_ptr(), ids.len(), &mut bounds) };
    (status == 1).then_some(bounds)
}

pub(crate) fn gpu_biome_config(
    version: Version,
    targets: &[BiomeInfo],
    y_min: i32,
    y_max: i32,
    radius: u32,
) -> Option<GpuBiomePredicate> {
    let ids: Vec<_> = targets.iter().map(|target| target.id).collect();
    let mut predicate = GpuBiomePredicate::default();
    let status = unsafe {
        mcseed_gpu_biome_config(
            version.id,
            ids.as_ptr(),
            ids.len(),
            y_min,
            y_max,
            radius,
            &mut predicate,
        )
    };
    (status == 1).then_some(predicate)
}

pub(crate) fn gpu_spawn_config(version: Version) -> Result<Option<GpuSpawnConfig>> {
    let mut config = GpuSpawnConfig::default();
    match unsafe { mcseed_spawn_search_config(version.id, &mut config) } {
        1 => {
            if !matches!(
                config.algorithm,
                GPU_SPAWN_MULTI_NOISE_ORIGIN_BIAS | GPU_SPAWN_MULTI_NOISE_QUARTIC
            ) || config.noise_count as usize != GPU_SPAWN_NOISE_COUNT
                || config.perlin_count as usize > GPU_SPAWN_MAX_PERLINS
                || config.perlin_count == 0
                || config.outer_step == 0
                || config.inner_step == 0
                || config.outer_radius < config.outer_step
                || config.inner_radius < config.inner_step
                || config.output_rounding_radius == 0
                || config.fitness_scale == 0
            {
                bail!(
                    "{}",
                    tr(
                        "active version returned invalid GPU spawn config",
                        "当前版本返回了无效的 GPU 出生点配置",
                    )
                );
            }
            for noise in &config.noises {
                let a_end = noise
                    .octave_a_offset
                    .checked_add(noise.octave_a_count)
                    .ok_or_else(|| {
                        anyhow!(
                            "{}",
                            tr(
                                "GPU spawn octave A range overflow",
                                "GPU 出生点 octave A 范围溢出",
                            )
                        )
                    })?;
                let b_end = noise
                    .octave_b_offset
                    .checked_add(noise.octave_b_count)
                    .ok_or_else(|| {
                        anyhow!(
                            "{}",
                            tr(
                                "GPU spawn octave B range overflow",
                                "GPU 出生点 octave B 范围溢出",
                            )
                        )
                    })?;
                if a_end > config.perlin_count || b_end > config.perlin_count {
                    bail!(
                        "{}",
                        tr(
                            "GPU spawn noise references an out-of-range Perlin octave",
                            "GPU 出生点噪声引用了范围外的 Perlin octave",
                        )
                    );
                }
            }
            Ok(Some(config))
        }
        0 => Ok(None),
        status => {
            if is_zh() {
                bail!("读取 GPU 出生点配置失败（错误码 {status}）");
            } else {
                bail!("failed to read GPU spawn config (status {status})");
            }
        }
    }
}

pub(crate) fn pre_spawn_matches(
    seed: i64,
    configs: &[GpuStructureConfig],
    predicates: &[GpuPredicate],
    pairs: &[GpuPairPredicate],
) -> bool {
    let candidate = GpuCandidate {
        seed: seed as u64,
        ..Default::default()
    };
    let mut retained = 1;
    unsafe {
        if !predicates.is_empty() {
            mcseed_gpu_reference_filter(
                &candidate,
                1,
                configs.as_ptr(),
                configs.len(),
                predicates.as_ptr(),
                predicates.len(),
                &mut retained,
            );
        }
        if retained != 0 && !pairs.is_empty() {
            mcseed_gpu_reference_pair_filter(
                &candidate,
                1,
                configs.as_ptr(),
                configs.len(),
                pairs.as_ptr(),
                pairs.len(),
                &mut retained,
            );
        }
    }
    retained != 0
}

#[cfg(test)]
pub(crate) fn gpu_reference_filter(
    candidates: &[GpuCandidate],
    configs: &[GpuStructureConfig],
    predicates: &[GpuPredicate],
) -> Vec<u8> {
    let mut matches = vec![0; candidates.len()];
    unsafe {
        mcseed_gpu_reference_filter(
            candidates.as_ptr(),
            candidates.len(),
            configs.as_ptr(),
            configs.len(),
            predicates.as_ptr(),
            predicates.len(),
            matches.as_mut_ptr(),
        )
    };
    matches
}

#[cfg(test)]
pub(crate) fn gpu_reference_pair_filter(
    candidates: &[GpuCandidate],
    configs: &[GpuStructureConfig],
    predicates: &[GpuPairPredicate],
) -> Vec<u8> {
    let mut matches = vec![0; candidates.len()];
    unsafe {
        mcseed_gpu_reference_pair_filter(
            candidates.as_ptr(),
            candidates.len(),
            configs.as_ptr(),
            configs.len(),
            predicates.as_ptr(),
            predicates.len(),
            matches.as_mut_ptr(),
        )
    };
    matches
}

pub fn piece_selector(version: Version, structure_id: i32, name: &str) -> Result<String> {
    let normalized = normalize_resource_name(name);
    let c_name = CString::new(normalized.as_str()).context(tr(
        "piece selector contains NUL byte",
        "子结构名称包含 NUL 字符",
    ))?;
    let valid = unsafe { mcseed_piece_selector_valid(version.id, structure_id, c_name.as_ptr()) };
    if valid == 0 {
        let command = version.list_command("pieces");
        let structure = structures(version)?
            .into_iter()
            .find(|candidate| candidate.id == structure_id)
            .map(|candidate| candidate.name)
            .unwrap_or_else(|| structure_id.to_string());
        if is_zh() {
            bail!("结构 {structure} 不支持子结构选择器 {name:?}；运行 `{command}` 查看名称");
        } else {
            bail!(
                "structure {structure} does not support piece selector {name:?}; run `{command}` to list valid names"
            );
        }
    }
    Ok(normalized)
}

pub fn biome_name(version: Version, id: i32) -> Option<String> {
    optional_c_string(unsafe { mcseed_biome_name_from_id(version.id, id) })
}

fn normalize_resource_name(value: &str) -> String {
    value.trim().to_ascii_lowercase().replace(['-', ' '], "_")
}

fn hit_buffer(raw_hits: &mut [RawHit]) -> (*mut RawHit, usize) {
    if raw_hits.is_empty() {
        (std::ptr::null_mut(), 0)
    } else {
        (raw_hits.as_mut_ptr(), raw_hits.len())
    }
}

fn scan_result(raw_hits: Vec<RawHit>, found: u64, limit_reached: i32) -> ScanResult {
    let stored = usize::try_from(found)
        .unwrap_or(usize::MAX)
        .min(raw_hits.len());
    let hits = raw_hits
        .into_iter()
        .take(stored)
        .map(|hit| NativeHit {
            position: Position {
                x: hit.x,
                y: (hit.y != i32::MIN).then_some(hit.y),
                z: hit.z,
            },
            id: hit.id,
        })
        .collect();
    ScanResult {
        found,
        limit_reached: limit_reached != 0,
        hits,
    }
}

fn ensure_status(status: i32, operation: &str) -> Result<()> {
    if status == 0 {
        Ok(())
    } else if is_zh() {
        bail!("{operation}失败（原生世界生成器错误码 {status}）")
    } else {
        bail!("{operation} failed (native worldgen status {status})")
    }
}

fn required_c_string(pointer: *const c_char) -> Result<String> {
    optional_c_string(pointer).ok_or_else(|| {
        anyhow!(
            "{}",
            tr(
                "native registry returned an empty string",
                "原生注册表返回了空名称",
            )
        )
    })
}

fn optional_c_string(pointer: *const c_char) -> Option<String> {
    if pointer.is_null() {
        return None;
    }
    let value = unsafe { CStr::from_ptr(pointer) };
    Some(value.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::Version;
    use super::{
        GPU_SPAWN_MAX_PERLINS, GpuCandidate, GpuPairPredicate, GpuPredicate, GpuSpawnConfig,
        GpuSpawnNoise, GpuSpawnPerlin, GpuStructureConfig, NativeContext, PieceAccuracy,
        biome_by_name, biomes, end_gateway_gpu_margin, gpu_biome_bounds, gpu_spawn_config,
        gpu_structure_config, piece_selector, pieces, spawn_origin_radius, spawn_refinement_radius,
        structure_by_name, structures,
    };
    use crate::domain::Dimension;

    #[test]
    fn registries_include_26_4_additions_and_all_structure_families() {
        let sulfur =
            biome_by_name(Version::default(), "minecraft:sulfur-caves").expect("硫磺洞穴应受支持");
        assert_eq!(sulfur.name, "sulfur_caves");
        assert_eq!(sulfur.dimension, Dimension::Overworld);

        let fossil =
            structure_by_name(Version::default(), "nether_fossil").expect("下界化石应受支持");
        assert_eq!(fossil.dimension, Dimension::Nether);
        assert_eq!(structures(Version::default()).expect("结构列表").len(), 23);
        assert!(biomes(Version::default()).expect("生物群系列表").len() > 50);
    }

    #[test]
    fn climate_bounds_preserve_cave_advantages_and_open_edges() {
        for name in ["26.3", "26.4", "26.4.1"] {
            let version = Version::resolve(name).unwrap();
            let bounds = |biome| {
                let target = biome_by_name(version, biome).unwrap();
                assert_eq!(target.dimension, Dimension::Overworld);
                gpu_biome_bounds(version, &[target]).expect("GPU 应能预筛该群系")
            };
            let forest = bounds("dappled_forest");
            assert!(forest.min_p[0] <= -4500 && forest.max_p[0] >= -1500);
            assert_eq!(forest.max_p[4], i32::MAX);
            let sulfur = bounds("sulfur_caves");
            assert_eq!(sulfur.min_p[4], i32::MIN);
            assert!((-3500..0).contains(&sulfur.max_p[4]));
            if name != "26.3" {
                let ice = bounds("ice_caves");
                assert_eq!(ice.max_p[4], i32::MAX);
                assert!(ice.min_p[4] <= 0 && ice.min_p[4] > i32::MIN);
                assert!(ice.max_p[0] >= 500 && ice.max_p[0] < 10000);
            }
            let dark = bounds("deep_dark");
            assert!((-3750..10000).contains(&dark.max_p[3]));
        }
    }

    #[test]
    fn cave_plans_keep_leaf_intervals_and_floor_negative_heights() {
        for (name, exclusive) in [("26.2", 0), ("26.3", 0), ("26.4", 1), ("26.4.1", 1)] {
            let version = Version::resolve(name).unwrap();
            let cave = |names: &[&str]| {
                let targets: Vec<_> = names
                    .iter()
                    .map(|name| biome_by_name(version, name).unwrap())
                    .collect();
                super::gpu_biome_config(version, &targets, -17, -1, 537)
                    .unwrap()
                    .cave
            };
            let sulfur = cave(&["sulfur_caves"]);
            assert_eq!((sulfur.qy_min, sulfur.qy_max), (-5, -1));
            assert_eq!(sulfur.exclusive_max, exclusive);
            assert_eq!(sulfur.count, 1);
            assert!(sulfur.mask_words > 0);
            assert_eq!(sulfur.surface.max_p[4], 10000 - exclusive);
            assert_eq!(sulfur.leaves[0].horizontal.min_p[4], -11000);
            assert_eq!(sulfur.leaves[0].horizontal.max_p[4], -8500 - exclusive);
            assert_eq!(sulfur.leaves[0].depth_max, 9000 - exclusive);
            assert_eq!(sulfur.rounding.iter().all(|&r| r > 2), name != "26.2");
            let dark = cave(&["deep_dark"]).leaves[0];
            assert_eq!((dark.depth_min, dark.depth_max), (11000, 11000 - exclusive));
            let multiple = cave(&["dripstone_caves", "lush_caves", "deep_dark"]);
            assert_eq!(multiple.count, 3);
            assert_eq!(multiple.mask_words, 0);
            if exclusive != 0 {
                let ice = cave(&["ice_caves"]).leaves[0];
                assert_eq!(ice.horizontal.max_p[4], 10999);
                assert_eq!(ice.horizontal.max_p[1], 6999);
            }
            let surface = biome_by_name(version, "plains").unwrap();
            let cave = biome_by_name(version, "sulfur_caves").unwrap();
            let mixed = super::gpu_biome_config(version, &[surface, cave], -64, 319, 16);
            assert!(mixed.is_none_or(|p| p.cave.count == 0));
        }
    }

    #[test]
    fn camps_use_random_spread_and_biome_validation() {
        for name in ["26.3", "26.4", "26.4.1"] {
            let version = Version::resolve(name).unwrap();
            let camp = structure_by_name(version, "abandoned_camp").unwrap();
            assert_eq!(camp.dimension, Dimension::Overworld);
            let config = gpu_structure_config(version, camp.id).unwrap().unwrap();
            assert_eq!(
                (config.salt, config.region_size, config.chunk_range),
                (91231127, 37, 29)
            );
            let mut context = NativeContext::new(version).unwrap();
            context.set_seed(0);
            let scan = context
                .find_structure(camp.id, -32, 0, 2048, 1, true)
                .unwrap();
            assert_eq!(scan.found, 1);
            let hit = &scan.hits[0].position;
            assert_eq!((hit.x, hit.z), (-848, -1728));
        }
    }

    #[test]
    fn legacy_stronghold_and_portal_scans_stop_after_three() {
        for name in ["1.7.10", "1.8.9"] {
            let version = Version::resolve(name).unwrap();
            let mut context = NativeContext::new(version).unwrap();
            let id = structure_by_name(version, "stronghold").unwrap().id;
            context.set_seed(0);
            let starts = context.find_structure(id, 0, 0, 30000, 4, true).unwrap();
            assert_eq!(starts.found, 3);
            let rooms = context
                .find_structure_pieces(id, &["portal_room".into()], 0, 0, 30000, 4, true)
                .unwrap();
            assert_eq!(rooms.found, 3);
            for (start, room) in starts.hits.iter().zip(&rooms.hits) {
                assert_eq!(start.position, room.parent_position);
                let portal = context
                    .nearest_stronghold_portal(start.position.x, start.position.z)
                    .unwrap();
                assert_eq!(portal.position, room.position);
                assert_eq!(portal.eye_mask, room.eye_mask);
            }
        }
    }

    #[test]
    fn version_contexts_keep_distinct_spawn_algorithms_and_biome_names() {
        let mut contexts = Version::all()
            .into_iter()
            .map(|v| NativeContext::new(v).unwrap())
            .collect::<Vec<_>>();
        for seed in [1, -1, 1] {
            for ctx in &mut contexts {
                let v = ctx.version;
                ctx.set_seed(seed);
                let estimate = ctx.estimated_spawn().unwrap();
                assert_eq!(estimate, ctx.estimated_spawn_reference().unwrap());
                assert_eq!(gpu_spawn_config(v).unwrap().is_some(), v.gpu_spawn);
                let spawn = ctx.spawn().unwrap();
                assert_eq!(biome_by_name(v, &spawn.biome).unwrap().id, spawn.biome_id);
                if v.gpu_spawn && seed == 1 {
                    let expected = match v.name {
                        "26.4.1" | "26.4" | "26.3" | "26.2" | "1.21.11" | "1.21.4" => (160, 160),
                        _ => (112, 176),
                    };
                    assert_eq!((spawn.position.x, spawn.position.z), expected, "{}", v.name);
                }
            }
        }
    }

    #[test]
    fn gpu_ffi_layout_matches_the_native_abi() {
        assert_eq!(std::mem::size_of::<super::GpuBiomeBounds>(), 40);
        assert_eq!(std::mem::size_of::<super::GpuCaveLeaf>(), 48);
        assert_eq!(std::mem::size_of::<super::GpuCaveConfig>(), 472);
        assert_eq!(std::mem::offset_of!(super::GpuCaveConfig, count), 456);
        assert_eq!(std::mem::offset_of!(super::GpuBiomePredicate, cave), 56);
        assert_eq!(std::mem::size_of::<super::GpuBiomePredicate>(), 528);
        assert_eq!(std::mem::size_of::<GpuStructureConfig>(), 24);
        assert_eq!(std::mem::size_of::<GpuPredicate>(), 32);
        assert_eq!(std::mem::size_of::<GpuPairPredicate>(), 32);
        assert_eq!(std::mem::size_of::<GpuCandidate>(), 16);
        assert_eq!(std::mem::size_of::<GpuSpawnNoise>(), 24);
        assert_eq!(std::mem::size_of::<GpuSpawnPerlin>(), 56);
        assert_eq!(std::mem::size_of::<GpuSpawnConfig>(), 2_984);
    }

    #[test]
    fn spawn_target_maxima_become_exclusive_in_26_4() {
        for (name, expected_x) in [("26.3", -104), ("26.4", 104), ("26.4.1", 104)] {
            let version = Version::resolve(name).unwrap();
            let config = gpu_spawn_config(version).unwrap().unwrap();
            assert_eq!(config.targets[4], [0, 0]);
            assert_eq!(
                config.targets[5][1],
                if name == "26.3" { -1600 } else { -1601 }
            );
            let mut context = NativeContext::new(version).unwrap();
            context.set_seed(1443);
            let pos = context.estimated_spawn().unwrap();
            assert_eq!(pos, context.estimated_spawn_reference().unwrap());
            assert_eq!((pos.x, pos.z), (expected_x, -24), "{name}");
        }
    }

    #[test]
    fn active_version_exposes_a_complete_gpu_spawn_profile() {
        let config = gpu_spawn_config(Version::default())
            .expect("GPU 出生点配置")
            .expect("当前版本应支持 GPU 出生点估算");
        assert_eq!(config.perlin_count, 46);
        assert!(config.perlin_count as usize <= GPU_SPAWN_MAX_PERLINS);
        assert_eq!((config.outer_radius, config.outer_step), (2_048, 512));
        assert_eq!((config.inner_radius, config.inner_step), (512, 32));
        assert_eq!(config.output_rounding_radius, 12);
        assert_eq!(config.fitness_scale, 2_048 * 2_048);
        assert_eq!(
            config
                .noises
                .iter()
                .map(|noise| noise.octave_a_count + noise.octave_b_count)
                .sum::<u32>(),
            config.perlin_count
        );
    }

    #[test]
    fn active_version_exposes_a_cached_first_end_gateway_exit() {
        assert_eq!(
            end_gateway_gpu_margin(Version::default())
                .expect("末地折跃门 GPU 能力")
                .expect("当前版本应支持末地折跃门 GPU 包络"),
            320
        );
        let mut context = NativeContext::new(Version::default()).expect("末地生成器");
        context.set_seed(0);
        let first = context.first_end_gateway_exit().expect("首个外岛出口");
        let cached = context.first_end_gateway_exit().expect("缓存的外岛出口");
        assert_eq!(cached, first);
        context.set_seed(12_345);
        let next_seed = context
            .first_end_gateway_exit()
            .expect("另一种子的外岛出口");
        assert_ne!(next_seed, first);
    }

    #[test]
    fn estimated_spawn_bound_contains_the_final_spawn() {
        let radius = spawn_refinement_radius(Version::default())
            .expect("出生点细化能力")
            .expect("当前版本应提供严格细化半径");
        assert_eq!(radius, 125);
        let radius_squared = u64::from(radius) * u64::from(radius);
        let mut context = NativeContext::new(Version::default()).expect("生成器");
        let mut direct_context = NativeContext::new(Version::default()).expect("直接出生点生成器");
        let mut supplied_context =
            NativeContext::new(Version::default()).expect("外部估算点生成器");
        for seed in -16_i64..16 {
            context.set_seed(seed);
            let reference = context
                .estimated_spawn_reference()
                .expect("参考算法估计出生点");
            let estimated = context.estimated_spawn().expect("估计出生点");
            assert_eq!(
                estimated, reference,
                "seed {seed} 的优化出生点估算与参考算法不一致"
            );
            let final_spawn = context.spawn_raw().expect("最终出生点");
            direct_context.set_seed(seed);
            let direct_spawn = direct_context.spawn_raw().expect("直接计算最终出生点");
            supplied_context.set_seed(seed);
            let supplied_spawn = supplied_context
                .spawn_from_estimate(estimated)
                .expect("从外部估算点细化出生点");
            assert_eq!(
                final_spawn.position, direct_spawn.position,
                "seed {seed} 复用估计点后改变了最终出生位置"
            );
            assert_eq!(
                final_spawn.biome_id, direct_spawn.biome_id,
                "seed {seed} 复用估计点后改变了出生生物群系"
            );
            assert_eq!(
                supplied_spawn.position, direct_spawn.position,
                "seed {seed} 从外部估算点细化后改变了最终出生位置"
            );
            assert_eq!(
                supplied_spawn.biome_id, direct_spawn.biome_id,
                "seed {seed} 从外部估算点细化后改变了出生生物群系"
            );
            let dx = i64::from(final_spawn.position.x) - i64::from(estimated.x);
            let dz = i64::from(final_spawn.position.z) - i64::from(estimated.z);
            assert!(
                (dx * dx + dz * dz) as u64 <= radius_squared,
                "seed {seed} 的出生点细化超出严格边界"
            );
        }
    }

    #[test]
    fn layer_spawn_stays_inside_both_envelopes_and_refines_without_rng() {
        let version = Version::resolve("1.16.5").unwrap();
        let refinement = i64::from(spawn_refinement_radius(version).unwrap().unwrap());
        let origin = i64::from(spawn_origin_radius(version).unwrap().unwrap());
        assert_eq!((refinement, origin), (380, 742));
        assert!(gpu_spawn_config(version).unwrap().is_none());
        let mut context = NativeContext::new(version).unwrap();
        for seed in -1024..1024 {
            context.set_seed(seed);
            let estimate = context.estimated_spawn().unwrap();
            let spawn = context.spawn_raw().unwrap();
            let x = i64::from(spawn.position.x);
            let z = i64::from(spawn.position.z);
            let dx = x - i64::from(estimate.x);
            let dz = z - i64::from(estimate.z);
            assert!(x * x + z * z < origin * origin, "seed {seed}");
            assert!(dx * dx + dz * dz < refinement * refinement, "seed {seed}");
            context.set_seed(seed);
            let refined = context.spawn_from_estimate(estimate).unwrap();
            assert_eq!(refined.position, spawn.position, "seed {seed}");
            assert_eq!(refined.biome_id, spawn.biome_id, "seed {seed}");
        }
    }

    #[test]
    fn origin_bound_contains_the_final_spawn() {
        let radius = spawn_origin_radius(Version::default())
            .expect("出生点原点边界能力")
            .expect("当前版本应提供严格原点边界");
        assert_eq!(radius, 2_697);
        let radius_squared = u64::from(radius) * u64::from(radius);
        let mut context = NativeContext::new(Version::default()).expect("生成器");
        for seed in -32_i64..32 {
            context.set_seed(seed);
            let spawn = context.spawn_raw().expect("最终出生点");
            let x = i64::from(spawn.position.x);
            let z = i64::from(spawn.position.z);
            assert!(
                (x * x + z * z) as u64 <= radius_squared,
                "seed {seed} 的最终出生点超出严格原点边界"
            );
        }
    }

    #[test]
    #[ignore = "有限规模性能与正确性验证；不纳入日常测试"]
    fn optimized_spawn_estimate_matches_reference_for_ten_thousand_seeds() {
        let mut context = NativeContext::new(Version::default()).expect("生成器");
        for seed in 0_i64..10_000 {
            context.set_seed(seed);
            let reference = context
                .estimated_spawn_reference()
                .expect("参考算法估计出生点");
            let optimized = context.estimated_spawn().expect("优化算法估计出生点");
            assert_eq!(optimized, reference, "seed {seed} 的出生点估算不一致");
        }
    }

    #[test]
    fn structure_aliases_are_normalized() {
        let temple = structure_by_name(Version::default(), "Jungle-Temple").expect("别名应受支持");
        assert_eq!(temple.name, "jungle_pyramid");
        let mansion =
            structure_by_name(Version::default(), "woodland mansion").expect("别名应受支持");
        assert_eq!(mansion.name, "mansion");
    }

    #[test]
    fn piece_registry_exposes_groups_and_exact_templates() {
        let village = structure_by_name(Version::default(), "village").expect("村庄注册项");
        let shipwreck = structure_by_name(Version::default(), "shipwreck").expect("沉船注册项");
        let entries = pieces(Version::default()).expect("子结构注册表");
        assert!(entries.len() > 500);
        assert!(entries.iter().any(|entry| {
            entry.structure_id == village.id && entry.name == "blacksmith" && entry.is_group
        }));
        assert!(entries.iter().any(|entry| {
            entry.structure_id == village.id
                && entry.name == "village/snowy/houses/snowy_weapon_smith_1"
                && !entry.is_group
                && entry.accuracy == PieceAccuracy::ApproximateTerrain
        }));
        assert!(entries.iter().any(|entry| {
            entry.structure_id == shipwreck.id
                && entry.name == "shipwreck/with_mast"
                && entry.accuracy == PieceAccuracy::Exact
        }));
        assert_eq!(
            piece_selector(Version::default(), village.id, "Blacksmith").expect("分组选择器"),
            "blacksmith"
        );
        assert_eq!(
            piece_selector(Version::default(), village.id, "Librarian").expect("职业别名"),
            "librarian"
        );
        assert!(piece_selector(Version::default(), village.id, "not_a_house").is_err());
    }

    #[test]
    fn seed_zero_matches_known_26_2_regression_values() {
        let version = Version::resolve("26.2").unwrap();
        let mut context = NativeContext::new(version).expect("生成器");
        context.set_seed(0);
        let spawn = context.spawn().expect("出生点");
        assert_eq!(
            (spawn.position.x, spawn.position.y, spawn.position.z),
            (-32, Some(65), 0)
        );
        assert_eq!(spawn.biome, "forest");

        let village = structure_by_name(version, "village").expect("村庄注册项");
        let village_scan = context
            .find_structure(village.id, -32, 0, 1_024, 1, true)
            .expect("村庄扫描");
        assert_eq!(village_scan.found, 1);
        assert_eq!(
            (
                village_scan.hits[0].position.x,
                village_scan.hits[0].position.z
            ),
            (272, 944)
        );

        let blacksmith_scan = context
            .find_structure_pieces(
                village.id,
                &["blacksmith".to_owned()],
                -32,
                0,
                1_024,
                1,
                true,
            )
            .expect("铁匠铺扫描");
        assert_eq!(blacksmith_scan.found, 1);
        assert_eq!(
            blacksmith_scan.hits[0].name,
            "village/plains/houses/plains_weaponsmith_1"
        );
        assert_eq!(
            (
                blacksmith_scan.hits[0].position.x,
                blacksmith_scan.hits[0].position.y,
                blacksmith_scan.hits[0].position.z,
            ),
            (267, Some(71), 960)
        );
        assert_eq!(
            (
                blacksmith_scan.hits[0].parent_position.x,
                blacksmith_scan.hits[0].parent_position.z,
            ),
            (272, 944)
        );

        let portal = context
            .nearest_stronghold_portal(-32, 0)
            .expect("最近要塞传送门房");
        assert_eq!(portal.name, "stronghold/portal_room");
        assert_eq!(
            (portal.parent_position.x, portal.parent_position.z),
            (-204, -1692)
        );
        assert_eq!((portal.position.x, portal.position.z), (-196, -1728));
        assert_eq!(portal.eye_mask, Some(0x030));

        let fossil = structure_by_name(version, "nether_fossil").expect("下界化石注册项");
        let fossil_scan = context
            .find_structure(fossil.id, -4, 0, 512, 1, true)
            .expect("下界化石扫描");
        assert_eq!(fossil_scan.found, 1);
        assert_eq!(
            (
                fossil_scan.hits[0].position.x,
                fossil_scan.hits[0].position.z
            ),
            (-32, -480)
        );

        let gateway = context.first_end_gateway_exit().expect("首个外岛折跃门");
        assert_eq!((gateway.x, gateway.z), (1028, -1));

        context.set_seed(-1);
        let negative_spawn = context.spawn().expect("负种子出生点");
        assert_eq!(negative_spawn.biome, "plains");
        assert_ne!(negative_spawn.biome, "sulfur_caves");
    }
}
