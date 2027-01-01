use std::cmp::min;
use std::collections::hash_map::RandomState;
use std::hash::BuildHasher;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use serde::Serialize;

use crate::accelerator::{
    AcceleratorInfo, AcceleratorKind, CaveGrids, GpuPlan, SearchAccelerator, StageFeedback,
};
use crate::config::{Anchor, CompiledCondition, CompiledFilter};
use crate::domain::{Dimension, Position, SpawnInfo, project_to_nether};
use crate::i18n::{is_zh, tr};
use crate::native::{self, GpuCandidate, NativeContext, NativeHit, NativePieceHit};

pub const DEFAULT_START: i128 = 0;
pub const DEFAULT_END: i128 = 1_000_000;
pub const DEFAULT_RESULTS: usize = 1;
pub const DEFAULT_BATCH_SIZE: usize = 4_096;
pub const FULL_SEED_SPACE: u128 = 1_u128 << 64;

const RANDOM_SEARCH_DOMAIN: &str = "mcseed-finder/random-search/v1";
const SPLITMIX64_GAMMA: u64 = 0x9e37_79b9_7f4a_7c15;
const SPLITMIX64_MIX_1: u64 = 0xbf58_476d_1ce4_e5b9;
const SPLITMIX64_MIX_2: u64 = 0x94d0_49bb_1331_11eb;
const DYNAMIC_SHARDS_PER_WORKER: usize = 32;

#[derive(Debug, Clone, Copy)]
pub enum SearchMode {
    Sequential {
        start: i128,
        end: i128,
    },
    Random {
        random_seed: u64,
        max_attempts: u128,
    },
}

#[derive(Debug, Clone)]
pub struct SearchSettings {
    pub mode: SearchMode,
    pub results: usize,
    pub threads: usize,
    pub batch_size: usize,
    pub accelerator: AcceleratorKind,
    pub gpu_device: Option<u32>,
    pub gpu_memory_limit_mb: Option<std::num::NonZeroU32>,
    /// Probe workers evaluate the filter but never collect or publish reports.
    pub probe_duration: Option<Duration>,
    pub progress: bool,
}

impl SearchSettings {
    pub fn prepare(&mut self, filter: &CompiledFilter) -> Result<SearchAccelerator> {
        SearchAccelerator::prepare(
            self.accelerator,
            self.gpu_device,
            filter,
            self.gpu_memory_limit_mb,
            &mut self.batch_size,
        )
    }

    fn probe_finished(&self, started: Instant) -> bool {
        self.probe_duration
            .is_some_and(|duration| started.elapsed() >= duration)
    }

    fn result_limit(&self, found: usize) -> usize {
        if self.probe_duration.is_some() {
            0
        } else {
            self.results - found
        }
    }

    pub fn validate(&self) -> Result<()> {
        match self.mode {
            SearchMode::Sequential { start, end } => {
                const END_AFTER_I64_MAX: i128 = i64::MAX as i128 + 1;
                if start < i64::MIN as i128 {
                    if is_zh() {
                        bail!("--start 小于 Minecraft 可用的最小种子 {}", i64::MIN);
                    } else {
                        bail!("--start is below the minimum Minecraft seed {}", i64::MIN);
                    }
                }
                if end > END_AFTER_I64_MAX {
                    if is_zh() {
                        bail!("--end 最大只能是 {END_AFTER_I64_MAX}（i64::MAX 后一个值）");
                    } else {
                        bail!("--end cannot exceed {END_AFTER_I64_MAX} (one past i64::MAX)");
                    }
                }
                if start >= end {
                    if is_zh() {
                        bail!("种子范围必须满足 start < end，当前为 {start}..{end}");
                    } else {
                        bail!("seed range must satisfy start < end, got {start}..{end}");
                    }
                }
            }
            SearchMode::Random { max_attempts, .. } => {
                if max_attempts == 0 {
                    bail!(
                        "{}",
                        tr(
                            "--max-attempts must be greater than 0",
                            "--max-attempts 必须大于 0",
                        )
                    );
                }
                if max_attempts > FULL_SEED_SPACE {
                    if is_zh() {
                        bail!("--max-attempts 不能超过完整 64 位种子空间 {FULL_SEED_SPACE}");
                    } else {
                        bail!(
                            "--max-attempts cannot exceed full 64-bit seed space {FULL_SEED_SPACE}"
                        );
                    }
                }
            }
        }
        if self.results == 0 {
            bail!(
                "{}",
                tr("result count must be greater than 0", "结果数量必须大于 0")
            );
        }
        if self.threads == 0 {
            bail!(
                "{}",
                tr("thread count must be greater than 0", "线程数必须大于 0")
            );
        }
        if self.batch_size == 0 {
            bail!(
                "{}",
                tr("batch size must be greater than 0", "批大小必须大于 0")
            );
        }
        if self.accelerator == AcceleratorKind::Cpu && self.gpu_device.is_some() {
            bail!(
                "{}",
                tr(
                    "--gpu-device cannot be used with --accelerator cpu",
                    "--gpu-device 不能与 --accelerator cpu 同时使用",
                )
            );
        }
        Ok(())
    }
}

impl SearchMode {
    pub(crate) fn candidate_count(self) -> u128 {
        match self {
            Self::Sequential { start, end } => u128::try_from(end - start)
                .expect("validated sequential seed range length must fit in u128"),
            Self::Random { max_attempts, .. } => max_attempts,
        }
    }

    fn seed_at(self, index: u128) -> Result<i64> {
        match self {
            Self::Sequential { start, .. } => {
                let offset = i128::try_from(index).context(tr(
                    "sequential seed offset exceeds i128 range",
                    "顺序种子偏移超出 i128 范围",
                ))?;
                let seed = start.checked_add(offset).ok_or_else(|| {
                    anyhow!(
                        "{}",
                        tr("sequential seed calculation overflow", "顺序种子计算溢出")
                    )
                })?;
                i64::try_from(seed).with_context(|| {
                    if is_zh() {
                        format!("种子 {seed} 超出 i64 范围")
                    } else {
                        format!("seed {seed} exceeds i64 range")
                    }
                })
            }
            Self::Random { random_seed, .. } => {
                let index = u64::try_from(index).context(tr(
                    "random seed index exceeds 64-bit space",
                    "随机种子索引超出 64 位空间",
                ))?;
                let bits = splitmix64_permutation(index.wrapping_add(random_seed));
                Ok(i64::from_ne_bytes(bits.to_ne_bytes()))
            }
        }
    }
}

/// 生成当前搜索会话使用的随机化键。它只决定遍历顺序，不参与 Minecraft 世界生成。
pub fn generate_random_search_seed() -> u64 {
    RandomState::new().hash_one(RANDOM_SEARCH_DOMAIN)
}

/// SplitMix64 的输出变换由加法、奇数乘法和可逆 xor-shift 组成，因此是 u64 全排列。
fn splitmix64_permutation(value: u64) -> u64 {
    let mut mixed = value.wrapping_add(SPLITMIX64_GAMMA);
    mixed = (mixed ^ (mixed >> 30)).wrapping_mul(SPLITMIX64_MIX_1);
    mixed = (mixed ^ (mixed >> 27)).wrapping_mul(SPLITMIX64_MIX_2);
    mixed ^ (mixed >> 31)
}

#[derive(Debug, Clone, Serialize)]
pub struct HitReport {
    pub name: String,
    pub dimension: Dimension,
    pub position: Position,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_position: Option<Position>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub eye_count: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub eye_mask: Option<u16>,
    pub distance: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ConditionReport {
    pub condition: String,
    pub matched: bool,
    pub description: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub observed_count: Option<u64>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub count_is_lower_bound: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hits: Vec<HitReport>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<ConditionReport>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SeedReport {
    pub version: &'static str,
    pub seed: i64,
    pub matched: bool,
    pub spawn: SpawnInfo,
    pub filter: ConditionReport,
}

#[derive(Debug)]
pub struct SearchOutcome {
    pub reports: Vec<SeedReport>,
    pub checked: u128,
    pub elapsed: Duration,
    pub mode: SearchMode,
    pub requested_results: usize,
    pub exhausted: bool,
    pub accelerator: AcceleratorInfo,
    pub gpu_candidates: u128,
    pub gpu_survivors: u128,
    pub gpu_pre_spawn_candidates: u128,
    pub gpu_pre_spawn_survivors: u128,
    pub gpu_outer_coarse_candidates: u128,
    pub gpu_outer_coarse_survivors: u128,
    pub gpu_coarse_candidates: u128,
    pub gpu_coarse_survivors: u128,
    pub gpu_timings: Option<GpuStageTimings>,
}

/// Wall time on the coordinator. Fused GPU estimates include their mask
/// kernels. Coarse time then measures host compaction. CPU stages count
/// only waits that remain after GPU prefetch, so intervals do not overlap.
#[derive(Debug, Clone, Copy, Default)]
pub struct GpuStageTimings {
    pub candidate_preparation: Duration,
    pub pre_spawn_filter: Duration,
    pub spawn_outer_estimation: Duration,
    pub outer_coarse_filter: Duration,
    pub spawn_estimation: Duration,
    pub coarse_filter: Duration,
    pub spawn_refinement: Duration,
    pub exact_filter: Duration,
    pub cpu_validation: Duration,
}

impl GpuStageTimings {
    pub fn measured(self) -> Duration {
        self.candidate_preparation
            + self.pre_spawn_filter
            + self.spawn_outer_estimation
            + self.outer_coarse_filter
            + self.spawn_estimation
            + self.coarse_filter
            + self.spawn_refinement
            + self.exact_filter
            + self.cpu_validation
    }

    fn accumulate(&mut self, other: Self) {
        self.candidate_preparation += other.candidate_preparation;
        self.pre_spawn_filter += other.pre_spawn_filter;
        self.spawn_outer_estimation += other.spawn_outer_estimation;
        self.outer_coarse_filter += other.outer_coarse_filter;
        self.spawn_estimation += other.spawn_estimation;
        self.coarse_filter += other.coarse_filter;
        self.spawn_refinement += other.spawn_refinement;
        self.exact_filter += other.exact_filter;
        self.cpu_validation += other.cpu_validation;
    }
}

// Stable slot numbers belong to edges of the search tree, never to their
// current position. Each worker writes a private batch of counters.
const SAMPLE_INTERVAL: u64 = 128;
const MIN_OBSERVATIONS: u64 = 16;

#[derive(Clone, Copy, Default)]
struct Observations {
    evals: u64,
    rejects: u64,
    samples: u64,
    elapsed_ns: u64,
    phase: u64,
}

impl Observations {
    #[inline]
    fn sampling(&self) -> bool {
        (self.phase + self.evals).is_multiple_of(SAMPLE_INTERVAL)
    }

    #[inline]
    fn record(&mut self, matched: bool, timer: Option<Instant>) {
        self.evals += 1;
        self.rejects += u64::from(!matched);
        if let Some(start) = timer {
            self.elapsed_ns += start.elapsed().as_nanos() as u64;
            self.samples += 1;
        }
    }

    // Preserve the sampling phase across small batches and sparse tails.
    fn drain(batch: &mut [Self]) -> Vec<Self> {
        batch
            .iter_mut()
            .map(|s| {
                let local = std::mem::take(s);
                s.phase = (local.phase + local.evals) % SAMPLE_INTERVAL;
                local
            })
            .collect()
    }

    fn merge(&mut self, batch: Self) {
        self.evals += batch.evals;
        self.rejects += batch.rejects;
        self.samples += batch.samples;
        self.elapsed_ns += batch.elapsed_ns;
    }

    fn score(self) -> f64 {
        let average = self.elapsed_ns as f64 / self.samples.max(1) as f64;
        // Beta(1, 1) keeps an all-pass sample finite.
        average * (self.evals + 2) as f64 / (self.rejects + 1) as f64
    }
}

#[derive(Clone, Default)]
struct ValidationOrder {
    index: usize,
    slot: usize,
    children: Vec<Self>,
}

impl ValidationOrder {
    fn build(condition: &CompiledCondition, slots: &mut usize) -> Self {
        use CompiledCondition::*;
        let children = match condition {
            All(children) | Any(children) => children.as_slice(),
            Not(child) => std::slice::from_ref(child.as_ref()),
            _ => return Self::default(),
        };
        let adaptive = matches!(condition, All(_)) && children.len() > 1;
        let children = children
            .iter()
            .enumerate()
            .map(|(index, child)| {
                let slot = *slots;
                *slots += usize::from(adaptive);
                Self {
                    index,
                    slot,
                    ..Self::build(child, slots)
                }
            })
            .collect();
        Self {
            children,
            ..Self::default()
        }
    }

    fn matches(
        &self,
        condition: &CompiledCondition,
        eval: &mut Evaluation<'_>,
        stats: &mut [Observations],
    ) -> Result<bool> {
        use CompiledCondition::*;
        match condition {
            All(children) if children.len() > 1 => {
                for step in &self.children {
                    let child = &children[step.index];
                    let slot = step.slot;
                    let timer = if stats[slot].sampling() {
                        // Charge a shared spawn once per seed, outside the
                        // sampled marginal cost of an individual query.
                        if matches!(
                            child,
                            StructureNear {
                                anchor: Anchor::Spawn | Anchor::NetherSpawn,
                                ..
                            } | StructurePieceNear {
                                anchor: Anchor::Spawn | Anchor::NetherSpawn,
                                ..
                            } | StrongholdEyes {
                                anchor: Anchor::Spawn | Anchor::NetherSpawn,
                                ..
                            } | BiomeNear {
                                anchor: Anchor::Spawn | Anchor::NetherSpawn,
                                ..
                            }
                        ) {
                            eval.native.spawn_anchor(None)?;
                        }
                        Some(Instant::now())
                    } else {
                        None
                    };
                    let matched = step.matches(child, eval, stats)?;
                    stats[slot].record(matched, timer);
                    if !matched {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            All(children) | Any(children) => {
                let all = matches!(condition, All(_));
                for step in &self.children {
                    if step.matches(&children[step.index], eval, stats)? != all {
                        return Ok(!all);
                    }
                }
                Ok(all)
            }
            Not(child) => Ok(!self.children[0].matches(child, eval, stats)?),
            _ => Ok(eval.evaluate(condition, false)?.matched),
        }
    }

    fn reorder(&mut self, condition: &CompiledCondition, stats: &[Observations], progress: bool) {
        use CompiledCondition::*;
        let children = match condition {
            All(children) | Any(children) => children.as_slice(),
            Not(child) => std::slice::from_ref(child.as_ref()),
            _ => return,
        };
        for step in &mut self.children {
            step.reorder(&children[step.index], stats, progress);
        }
        if !matches!(condition, All(_)) || children.len() < 2 {
            return;
        }
        // Keep fixed-anchor starts before spawn and preserve the viable
        // village -> gateway / selective eyes -> layout short circuit.
        let protected = children
            .iter()
            .any(|c| matches!(c, StructurePieceNear {parent, ..} if parent.name == "village"))
            && children.iter().any(|c| matches!(c, StructureNear {targets,..} if targets.iter().any(|t| t.name == "village"))
                || matches!(c, StrongholdEyes {min_eyes, max_eyes,..} if *min_eyes > 1 || *max_eyes == 0));
        let group = |step: &ValidationOrder| match &children[step.index] {
            StructureNear {
                anchor: Anchor::Origin | Anchor::Coordinates { .. },
                ..
            } => 0,
            SpawnBiome { .. } => 1,
            StructureNear { targets, .. }
                if protected && targets.iter().any(|t| t.name == "village") =>
            {
                2
            }
            StrongholdEyes {
                min_eyes, max_eyes, ..
            } if protected && (*min_eyes > 1 || *max_eyes == 0) => 3,
            StructurePieceNear { parent, .. } if parent.name == "village" && protected => 4,
            _ => 5,
        };
        let ready = |step: &ValidationOrder| stats[step.slot].evals >= MIN_OBSERVATIONS;
        for group in self
            .children
            .chunk_by_mut(|a, b| group(a) == group(b) && ready(a) && ready(b))
        {
            if group.len() < 2 {
                continue;
            }
            let first = group[0].slot;
            group.sort_by(|a, b| stats[a.slot].score().total_cmp(&stats[b.slot].score()));
            if progress && group[0].slot != first {
                eprintln!(
                    "{} {:?}",
                    tr("CPU validation order (slots)", "CPU 复核顺序（条件编号）"),
                    group.iter().map(|s| s.slot).collect::<Vec<_>>()
                );
            }
        }
    }
}

struct ValidationFeedback<'a> {
    root: &'a CompiledCondition,
    order: Arc<ValidationOrder>,
    stats: Vec<Observations>,
    progress: bool,
}

impl<'a> ValidationFeedback<'a> {
    fn new(root: &'a CompiledCondition, progress: bool) -> Self {
        let mut slots = 0;
        let order = Arc::new(ValidationOrder::build(root, &mut slots));
        Self {
            root,
            order,
            stats: vec![Observations::default(); slots],
            progress,
        }
    }

    fn finish_batch(&mut self) {
        if self.stats.is_empty() {
            return;
        }
        Arc::make_mut(&mut self.order).reorder(self.root, &self.stats, self.progress);
        // Age a long history so later changes in selectivity can be learned.
        for stat in &mut self.stats {
            if stat.evals >= (SAMPLE_INTERVAL * SAMPLE_INTERVAL) && stat.samples > 1 {
                stat.evals /= 2;
                stat.rejects /= 2;
                stat.elapsed_ns /= 2;
                stat.samples /= 2;
            }
        }
    }
}

struct WorkItem {
    order: Arc<ValidationOrder>,
    start: u128,
    shards: Shards,
    result_limit: usize,
}

#[derive(Clone, Copy)]
struct PreparedCandidate {
    grid_slot: usize,
    index: u128,
    seed: i64,
    estimated_spawn: Option<Position>,
    spawn: Option<Position>,
}

struct CandidateJob {
    grids: Option<CaveGrids>,
    candidates: Vec<PreparedCandidate>,
    shards: Shards,
}

// Both backends claim monotonically increasing ranges. The channels publish
// the batch, so the counter only assigns work and needs no memory barrier.
struct Shards {
    next: AtomicUsize,
    size: usize,
    len: usize,
}

impl Shards {
    fn new(len: usize, worker_count: usize) -> Self {
        let shards = worker_count
            .saturating_mul(DYNAMIC_SHARDS_PER_WORKER)
            .max(1);
        Self {
            next: AtomicUsize::new(0),
            size: (len / shards).max(1),
            len,
        }
    }

    fn claim(&self) -> Option<std::ops::Range<usize>> {
        let shard = self.next.fetch_add(1, Ordering::Relaxed);
        let start = shard.saturating_mul(self.size);
        (start < self.len).then(|| start..start.saturating_add(self.size).min(self.len))
    }
}

impl CandidateJob {
    fn new(candidates: Vec<PreparedCandidate>, worker_count: usize) -> Self {
        Self {
            grids: None,
            shards: Shards::new(candidates.len(), worker_count),
            candidates,
        }
    }

    fn take_chunk(&self) -> Option<&[PreparedCandidate]> {
        self.shards.claim().map(|range| &self.candidates[range])
    }
}

impl PreparedCandidate {
    fn gpu_candidate(&self, preparation: SpawnPreparation) -> Result<GpuCandidate> {
        let position = match preparation {
            SpawnPreparation::None => None,
            SpawnPreparation::Estimate => Some(self.estimated_spawn.ok_or_else(|| {
                anyhow!(
                    "{}",
                    tr(
                        "GPU coarse filter candidate missing estimated spawn",
                        "GPU 粗筛候选缺少估计出生点",
                    )
                )
            })?),
            SpawnPreparation::Exact => Some(self.spawn.ok_or_else(|| {
                anyhow!(
                    "{}",
                    tr(
                        "GPU exact filter candidate missing full spawn",
                        "GPU 精筛候选缺少完整出生点",
                    )
                )
            })?),
        };
        let (spawn_x, spawn_z) = position
            .map(|position| (position.x, position.z))
            .unwrap_or((0, 0));
        Ok(GpuCandidate {
            seed: self.seed as u64,
            spawn_x,
            spawn_z,
        })
    }
}

#[derive(Clone, Copy)]
enum SpawnPreparation {
    None,
    Estimate,
    Exact,
}

enum WorkerCommand {
    Search(Arc<WorkItem>),
    PrepareSpawn(Arc<CandidateJob>, Vec<PreparedCandidate>),
    Evaluate(Arc<CandidateJob>, usize, Arc<ValidationOrder>),
}

struct IndexedReport {
    index: u128,
    report: SeedReport,
}

struct WorkResult {
    stats: Vec<Observations>,
    reports: Vec<IndexedReport>,
    checked: u128,
}

#[derive(Default)]
struct GpuSpawnPipelineBatch {
    skip_coarse: bool,
    grids: Option<CaveGrids>,
    end: u128,
    active_workers: usize,
    candidate_count: usize,
    candidates: Vec<PreparedCandidate>,
    pre_spawn_candidates: u128,
    pre_spawn_survivors: u128,
    outer_coarse_candidates: u128,
    outer_coarse_survivors: u128,
    coarse_candidates: u128,
    coarse_survivors: u128,
    timings: GpuStageTimings,
}

enum WorkerReply {
    Ready(Result<()>),
    Prepared(Result<Vec<PreparedCandidate>>),
    Complete(Result<WorkResult>),
}

struct Evaluation<'a> {
    native: &'a mut NativeContext,
    spawn: Option<SpawnInfo>,
    end_gateway: Option<Position>,
    stronghold_portals: Vec<(i32, i32, NativePieceHit)>,
    village_scan: Option<VillageScan>,
    end_scan: Option<(StructureQuery, native::ScanResult)>,
    keep_scan_hits: bool,
    biome_scan: Option<(BiomeQuery, native::ScanResult)>,
    cave_grid: Option<(&'a CaveGrids, usize)>,
}

#[derive(PartialEq)]
struct BiomeQuery {
    dimension: Dimension,
    ids: Vec<i32>,
    anchor: (i32, i32),
    radius: u32,
    y_range: (i32, i32),
    limit: u64,
}

#[derive(PartialEq)]
struct StructureQuery {
    id: i32,
    anchor: (i32, i32),
    radius: u32,
    limit: u64,
}

// Per-seed only. The report tree may visit identical village selectors in
// another order, so the entire native query must match before reusing hits.
struct VillageScan {
    selectors: Vec<String>,
    anchor: (i32, i32),
    radius: u32,
    limit: u64,
    result: native::PieceScanResult,
}

struct ConditionOutcome {
    matched: bool,
    report: Option<ConditionReport>,
}

pub fn evaluate_seed(seed: i64, filter: &CompiledFilter) -> Result<SeedReport> {
    let mut native = NativeContext::new(filter.version)?;
    native.set_seed(seed);
    let mut evaluation = Evaluation::new(&mut native);
    evaluation.report(seed, filter)
}

// Require a viable parent before resolving gateway terrain or a selective
// portal. Defer village layout to survivors. The report tree is unchanged.
fn plan_validation(filter: &mut CompiledFilter) {
    if filter.version.legacy_village {
        return;
    }
    plan_conjunctions(&mut filter.search_root, filter.version.gpu_stronghold);
}

fn plan_conjunctions(condition: &mut CompiledCondition, gpu_stronghold: bool) {
    use CompiledCondition::*;
    let all = matches!(condition, All(_));
    let required = match condition {
        All(children) | Any(children) => {
            for child in children.iter_mut() {
                plan_conjunctions(child, gpu_stronghold);
            }
            children
        }
        Not(child) => return plan_conjunctions(child, gpu_stronghold),
        _ => return,
    };
    if !all {
        return;
    }
    let eyes = required.iter().position(|condition| {
        matches!(
            condition,
            CompiledCondition::StrongholdEyes { min_eyes, max_eyes, .. }
                if gpu_stronghold && (*min_eyes > 1 || *max_eyes == 0)
        )
    });
    let Some((village, viable)) = required[..eyes.unwrap_or(required.len())]
        .iter()
        .enumerate()
        .find_map(|(i, condition)| match condition {
            CompiledCondition::StructurePieceNear {
                parent,
                anchor,
                radius,
                min_count,
                ..
            } if parent.name == "village" && *min_count > 0 => Some((
                i,
                CompiledCondition::StructureNear {
                    dimension: parent.dimension,
                    targets: vec![parent.clone()],
                    anchor: *anchor,
                    radius: *radius,
                    min_count: 1,
                    max_count: None,
                },
            )),
            _ => None,
        })
    else {
        return;
    };
    let gateway = required[..village].iter().position(|condition| {
        matches!(
            condition,
            CompiledCondition::StructureNear {
                anchor: Anchor::EndGateway,
                ..
            } | CompiledCondition::StructurePieceNear {
                anchor: Anchor::EndGateway,
                ..
            }
        )
    });
    if let Some(eyes) = eyes {
        required[village..=eyes].rotate_right(1);
    }
    if eyes.is_some() || gateway.is_some() {
        required.insert(gateway.unwrap_or(village), viable);
    }
}

// The same implication analysis guards the exact surface check and
// the GPU climate mask. Never test just one disjunct here.
fn required_spawn_biomes(filter: &CompiledFilter) -> Option<&[native::BiomeInfo]> {
    filter
        .requirements
        .iter()
        .find_map(|condition| match condition {
            CompiledCondition::SpawnBiome { targets } => Some(targets.as_slice()),
            _ => None,
        })
}

pub fn search(
    mut filter: Arc<CompiledFilter>,
    settings: &SearchSettings,
    accelerator: &mut SearchAccelerator,
) -> Result<SearchOutcome> {
    settings.validate()?;
    let started = Instant::now();
    plan_validation(Arc::make_mut(&mut filter));
    let candidate_count = settings.mode.candidate_count();
    // Layer generators can spend most of the search on the spawn map or
    // random walk. Resolve fixed starts (including their biome checks)
    // before either, once per seed. Leave the reporting tree untouched.
    let mut fixed = Vec::new();
    if accelerator.needs_spawn()
        && !filter.version.gpu_spawn
        && let CompiledCondition::All(children) = &mut Arc::make_mut(&mut filter).search_root
    {
        fixed.extend(children.extract_if(.., |c| {
            matches!(
                c, CompiledCondition::StructureNear {
                    anchor: Anchor::Origin | Anchor::Coordinates { .. },
                    dimension: Dimension::Overworld,
                    targets, ..
                } if targets.iter().all(|t| t.name != "stronghold")
            )
        }));
    }
    let early_biomes = accelerator
        .has_biome_filter()
        .then(|| required_spawn_biomes(&filter))
        .flatten();
    let cpu_prefilter = if accelerator.is_gpu() {
        accelerator.layer_spawn_plan().cloned()
    } else {
        let plan = GpuPlan::compile(&filter)?;
        plan.has_pre_spawn_stage().then(|| Arc::new(plan))
    };
    let worker_count = min(
        settings.threads,
        usize::try_from(candidate_count).unwrap_or(settings.threads),
    );

    let mut feedback = ValidationFeedback::new(&filter.search_root, settings.progress);
    let slots = feedback.stats.len();
    std::thread::scope(|scope| -> Result<SearchOutcome> {
        let mut task_senders = Vec::with_capacity(worker_count);
        let mut reply_receivers = Vec::with_capacity(worker_count);
        let mut handles = Vec::with_capacity(worker_count);

        for worker in 0..worker_count {
            let (task_sender, task_receiver) = mpsc::channel::<WorkerCommand>();
            let (reply_sender, reply_receiver) = mpsc::channel::<WorkerReply>();
            let filter = Arc::clone(&filter);
            let cpu_prefilter = cpu_prefilter.as_deref();
            let fixed = fixed.as_slice();
            let mode = settings.mode;
            let handle = std::thread::Builder::new()
                .name(format!("mcseed-worker-{}", worker + 1))
                .spawn_scoped(scope, move || {
                    let mut native = match NativeContext::new(filter.version) {
                        Ok(native) => native,
                        Err(error) => {
                            let _ = reply_sender.send(WorkerReply::Ready(Err(error)));
                            return;
                        }
                    };
                    if reply_sender.send(WorkerReply::Ready(Ok(()))).is_err() {
                        return;
                    }
                    let mut stats = vec![Observations::default(); slots];
                    while let Ok(command) = task_receiver.recv() {
                        let reply = match command {
                            WorkerCommand::Search(work) => {
                                WorkerReply::Complete(search_index_range(
                                    &work,
                                    mode,
                                    &filter,
                                    cpu_prefilter,
                                    &mut native,
                                    &mut stats,
                                ))
                            }
                            WorkerCommand::PrepareSpawn(job, buffer) => {
                                WorkerReply::Prepared(prepare_spawn_job(
                                    &job,
                                    buffer,
                                    &mut native,
                                    cpu_prefilter,
                                    early_biomes,
                                    fixed,
                                ))
                            }
                            WorkerCommand::Evaluate(job, result_limit, order) => {
                                WorkerReply::Complete(evaluate_prepared_range(
                                    &job,
                                    result_limit,
                                    &filter,
                                    &mut native,
                                    &order,
                                    &mut stats,
                                ))
                            }
                        };
                        if reply_sender.send(reply).is_err() {
                            break;
                        }
                    }
                })
                .with_context(|| {
                    if is_zh() {
                        format!("无法启动搜索工作线程 {}", worker + 1)
                    } else {
                        format!("failed to spawn search worker {}", worker + 1)
                    }
                })?;
            handles.push(handle);
            task_senders.push(task_sender);
            reply_receivers.push(reply_receiver);
        }

        let coordinator_result = (|| -> Result<SearchOutcome> {
            for receiver in &reply_receivers {
                match receiver.recv().context(tr(
                    "search worker disconnected during initialization",
                    "搜索工作线程在初始化时断开",
                ))? {
                    WorkerReply::Ready(result) => result?,
                    WorkerReply::Prepared(_) | WorkerReply::Complete(_) => {
                        bail!(
                            "{}",
                            tr(
                                "search worker returned invalid initialization message",
                                "搜索工作线程返回了无效的初始化消息",
                            )
                        )
                    }
                }
            }

            if accelerator.is_gpu() {
                return search_gpu_pipeline(
                    settings,
                    accelerator,
                    &task_senders,
                    &reply_receivers,
                    candidate_count,
                    &mut feedback,
                    started,
                );
            }

            let mut cursor = 0_u128;
            let mut checked = 0_u128;
            let mut reports = Vec::new();
            while cursor < candidate_count && reports.len() < settings.results {
                let batch_end = min(
                    cursor.saturating_add(settings.batch_size as u128),
                    candidate_count,
                );
                let batch_length = batch_end - cursor;
                let active_workers = min(worker_count, batch_length as usize);
                let remaining = settings.result_limit(reports.len());

                let work = Arc::new(WorkItem {
                    order: Arc::clone(&feedback.order),
                    start: cursor,
                    shards: Shards::new(batch_length as usize, active_workers),
                    result_limit: remaining,
                });
                for (worker, sender) in task_senders.iter().take(active_workers).enumerate() {
                    sender
                        .send(WorkerCommand::Search(Arc::clone(&work)))
                        .with_context(|| {
                            if is_zh() {
                                format!("无法向搜索工作线程 {} 派发任务", worker + 1)
                            } else {
                                format!("failed to dispatch task to worker {}", worker + 1)
                            }
                        })?;
                }

                drop(work);
                checked += collect_reports(
                    &reply_receivers[..active_workers],
                    &mut reports,
                    remaining,
                    &mut feedback,
                )?;
                cursor = batch_end;
                if settings.probe_finished(started) {
                    break;
                }

                if settings.progress {
                    let rate = checked as f64 / started.elapsed().as_secs_f64().max(0.001);
                    if is_zh() {
                        eprintln!(
                            "已检查 {checked} 个种子，找到 {} 个，{rate:.0} seeds/s",
                            reports.len()
                        );
                    } else {
                        eprintln!(
                            "Checked {checked} seeds, found {} matches, {rate:.0} seeds/s",
                            reports.len()
                        );
                    }
                }
            }

            Ok(SearchOutcome {
                exhausted: cursor >= candidate_count && reports.len() < settings.results,
                reports,
                checked,
                elapsed: started.elapsed(),
                mode: settings.mode,
                requested_results: settings.results,
                accelerator: accelerator.info().clone(),
                gpu_candidates: 0,
                gpu_survivors: 0,
                gpu_pre_spawn_candidates: 0,
                gpu_pre_spawn_survivors: 0,
                gpu_outer_coarse_candidates: 0,
                gpu_outer_coarse_survivors: 0,
                gpu_coarse_candidates: 0,
                gpu_coarse_survivors: 0,
                gpu_timings: None,
            })
        })();

        drop(task_senders);
        let mut worker_panicked = false;
        for handle in handles {
            worker_panicked |= handle.join().is_err();
        }
        if worker_panicked {
            bail!(
                "{}",
                tr("search worker exited unexpectedly", "搜索工作线程意外退出")
            );
        }
        coordinator_result
    })
}

fn collect_reports(
    receivers: &[mpsc::Receiver<WorkerReply>],
    reports: &mut Vec<SeedReport>,
    remaining: usize,
    feedback: &mut ValidationFeedback<'_>,
) -> Result<u128> {
    let mut batch = Vec::new();
    let mut checked = 0;
    for (worker, receiver) in receivers.iter().enumerate() {
        let reply = receiver.recv().with_context(|| {
            if is_zh() {
                format!("搜索工作线程 {} 意外断开", worker + 1)
            } else {
                format!("search worker {} disconnected unexpectedly", worker + 1)
            }
        })?;
        let WorkerReply::Complete(result) = reply else {
            bail!(
                "{}",
                tr(
                    "search worker returned invalid completion message",
                    "搜索工作线程返回了无效的完成消息"
                )
            );
        };
        let result = result?;
        for (total, local) in feedback.stats.iter_mut().zip(result.stats) {
            total.merge(local);
        }
        checked += result.checked;
        batch.extend(result.reports);
    }
    feedback.finish_batch();
    batch.sort_unstable_by_key(|report| report.index);
    reports.extend(
        batch
            .into_iter()
            .take(remaining)
            .map(|indexed| indexed.report),
    );
    Ok(checked)
}

#[derive(Default)]
struct GpuBuffers {
    coarse: StageFeedback,
    progress: bool,
    validation_ns: f64,
    input: Vec<GpuCandidate>,
    mask: Vec<u8>,
    state_indices: Vec<u32>,
}

impl GpuBuffers {
    fn load(
        &mut self,
        candidates: &[PreparedCandidate],
        preparation: SpawnPreparation,
    ) -> Result<()> {
        self.input.clear();
        self.input.reserve(candidates.len());
        for candidate in candidates {
            self.input.push(candidate.gpu_candidate(preparation)?);
        }
        Ok(())
    }

    // Compact in scan order. Never reintroduce rejects as fake origin anchors.
    fn retain(&self, candidates: &mut Vec<PreparedCandidate>) {
        debug_assert_eq!(candidates.len(), self.mask.len());
        let mut mask = self.mask.iter();
        candidates.retain(|_| mask.next() == Some(&1));
    }

    fn estimate(
        &mut self,
        accelerator: &mut SearchAccelerator,
        batch: &mut GpuSpawnPipelineBatch,
        outer: bool,
    ) -> Result<()> {
        let start = Instant::now();
        let candidates = &mut batch.candidates;
        let count = candidates.len() as u128;
        let inner = !outer && accelerator.has_outer_coarse_stage();
        self.load(
            candidates,
            if inner {
                SpawnPreparation::Estimate
            } else {
                SpawnPreparation::None
            },
        )?;
        let indices = inner.then_some(self.state_indices.as_slice());
        accelerator.spawn_filter(&mut self.input, indices, &mut self.mask)?;
        // Device filtering is part of the fused estimate. Charge only host
        // compaction to coarse_filter, avoiding a timing barrier on the GPU.
        let elapsed = start.elapsed();
        let compact = Instant::now();
        if outer {
            self.state_indices.clear();
        }
        for (i, (candidate, estimate)) in candidates.iter_mut().zip(&self.input).enumerate() {
            if estimate.seed != candidate.seed as u64 {
                bail!(
                    "{}",
                    tr(
                        "GPU spawn estimator altered seed order",
                        "GPU 出生点估算改变了种子顺序"
                    )
                );
            }
            if self.mask[i] == 0 {
                continue;
            }
            if outer {
                self.state_indices.push(u32::try_from(i)?);
            }
            candidate.estimated_spawn = Some(Position {
                x: estimate.spawn_x,
                y: None,
                z: estimate.spawn_z,
            });
        }
        self.retain(candidates);
        if outer {
            batch.outer_coarse_candidates = count;
            batch.outer_coarse_survivors = candidates.len() as u128;
            batch.timings.spawn_outer_estimation += elapsed;
            batch.timings.outer_coarse_filter += compact.elapsed();
        } else {
            batch.coarse_candidates = count;
            batch.coarse_survivors = candidates.len() as u128;
            batch.timings.spawn_estimation += elapsed;
            batch.timings.coarse_filter += compact.elapsed();
        }
        Ok(())
    }

    // When there is no spawn anchor the prefilter is also the final mask.
    // Defer it to the same overlap window as the inner estimate.
    fn finish_batch(
        &mut self,
        accelerator: &mut SearchAccelerator,
        batch: &mut GpuSpawnPipelineBatch,
    ) -> Result<()> {
        if !batch.skip_coarse
            && (accelerator.has_outer_coarse_stage() || accelerator.has_spawn_climate())
        {
            self.estimate(accelerator, batch, false)?;
            // Outer and inner masks share cached slots. Measure the chain
            // as a unit and never pair an inner scan with stale outer slots.
            let input = batch.outer_coarse_candidates.max(batch.coarse_candidates) as usize;
            if input > 0 {
                let elapsed = batch.timings.spawn_outer_estimation
                    + batch.timings.spawn_estimation
                    + batch.timings.outer_coarse_filter
                    + batch.timings.coarse_filter;
                self.coarse.observe(
                    input,
                    input - batch.candidates.len(),
                    elapsed,
                    self.validation_ns,
                    false,
                );
                if self.progress {
                    self.coarse
                        .log_pause(|| tr("spawn envelopes", "出生点包络").to_owned());
                }
            }
        } else if accelerator.has_gpu_spawn_estimator() {
            // Without the masks, run the full estimator in one launch.
            // The surface refinement and exact validation are unchanged.
            let started = Instant::now();
            self.load(&batch.candidates, SpawnPreparation::None)?;
            let estimates = accelerator.estimate_spawns(&self.input)?;
            for (candidate, estimate) in batch.candidates.iter_mut().zip(estimates) {
                candidate.estimated_spawn = Some(Position {
                    x: estimate.spawn_x,
                    y: None,
                    z: estimate.spawn_z,
                });
            }
            batch.timings.spawn_estimation += started.elapsed();
        } else if !accelerator.needs_spawn() {
            self.pre_filter(accelerator, batch)?;
        }
        Ok(())
    }

    fn run_stages(
        &mut self,
        accelerator: &mut SearchAccelerator,
        batch: &mut GpuSpawnPipelineBatch,
        preparation: SpawnPreparation,
    ) -> Result<()> {
        let early = accelerator.needs_spawn() && matches!(preparation, SpawnPreparation::None);
        let (primary, plan, queue) = accelerator.stages(early)?;
        for stage in queue.stages() {
            if batch.candidates.is_empty() {
                break;
            }
            if !stage.feedback.active() {
                continue;
            }
            let started = Instant::now();
            self.load(&batch.candidates, preparation)?;
            let had_grid = batch.grids.is_some();
            stage.filter(primary, plan, &self.input, &mut self.mask, &mut batch.grids)?;
            // Bind each candidate to the exporting pass's slot, before any
            // further compaction or reordering by the parallel workers.
            if !had_grid && batch.grids.is_some() {
                for (slot, candidate) in batch.candidates.iter_mut().enumerate() {
                    candidate.grid_slot = slot;
                }
            }
            self.retain(&mut batch.candidates);
            stage.feedback.observe(
                self.input.len(),
                self.input.len() - batch.candidates.len(),
                started.elapsed(),
                self.validation_ns,
                !had_grid && batch.grids.is_some(),
            );
            if self.progress {
                stage.feedback.log_pause(|| stage.label());
            }
        }
        queue.finish(self.progress);
        Ok(())
    }

    fn pre_filter(
        &mut self,
        accelerator: &mut SearchAccelerator,
        batch: &mut GpuSpawnPipelineBatch,
    ) -> Result<()> {
        let start = Instant::now();
        self.run_stages(accelerator, batch, SpawnPreparation::None)?;
        if !accelerator.needs_spawn() && accelerator.has_biome_filter() {
            batch.timings.exact_filter += start.elapsed();
            return Ok(());
        }
        batch.pre_spawn_candidates = batch.candidate_count as u128;
        batch.pre_spawn_survivors = batch.candidates.len() as u128;
        batch.timings.pre_spawn_filter += start.elapsed();
        Ok(())
    }

    fn begin_batch(
        &mut self,
        accelerator: &mut SearchAccelerator,
        settings: &SearchSettings,
        start: u128,
        end: u128,
        mut candidates: Vec<PreparedCandidate>,
    ) -> Result<GpuSpawnPipelineBatch> {
        let started = Instant::now();
        let candidate_count = usize::try_from(end - start)?;
        candidates.clear();
        candidates.reserve(candidate_count);
        for index in start..end {
            candidates.push(PreparedCandidate {
                grid_slot: candidates.len(),
                index,
                seed: settings.mode.seed_at(index)?,
                estimated_spawn: None,
                spawn: None,
            });
        }
        let mut batch = GpuSpawnPipelineBatch {
            end,
            active_workers: min(settings.threads, candidate_count),
            candidate_count,
            candidates,
            ..Default::default()
        };
        batch.timings.candidate_preparation = started.elapsed();
        if accelerator.needs_spawn() && accelerator.has_pre_spawn_stage() {
            self.pre_filter(accelerator, &mut batch)?;
        }
        batch.skip_coarse = !self.coarse.active();
        if !batch.skip_coarse && accelerator.has_outer_coarse_stage() {
            self.estimate(accelerator, &mut batch, true)?;
        }
        Ok(batch)
    }
}

struct GpuWorkers<'a> {
    tasks: &'a [mpsc::Sender<WorkerCommand>],
    replies: &'a [mpsc::Receiver<WorkerReply>],
    buffers: Vec<Vec<PreparedCandidate>>,
}

impl GpuWorkers<'_> {
    fn prepare(&mut self, batch: &mut GpuSpawnPipelineBatch) -> Result<Arc<CandidateJob>> {
        batch.active_workers = min(batch.active_workers, batch.candidates.len());
        let job = Arc::new(CandidateJob::new(
            std::mem::take(&mut batch.candidates),
            batch.active_workers,
        ));
        for (sender, buffer) in self
            .tasks
            .iter()
            .zip(&mut self.buffers)
            .take(batch.active_workers)
        {
            sender
                .send(WorkerCommand::PrepareSpawn(
                    Arc::clone(&job),
                    std::mem::take(buffer),
                ))
                .context(tr("failed to dispatch spawn job", "无法派发出生点任务"))?;
        }
        Ok(job)
    }

    fn collect(&mut self, batch: &mut GpuSpawnPipelineBatch, job: Arc<CandidateJob>) -> Result<()> {
        for (receiver, buffer) in self
            .replies
            .iter()
            .zip(&mut self.buffers)
            .take(batch.active_workers)
        {
            let WorkerReply::Prepared(result) = receiver.recv()? else {
                bail!(
                    "{}",
                    tr("invalid spawn worker reply", "出生点线程返回了无效消息")
                );
            };
            *buffer = result?;
        }
        batch.candidates = recycle_candidates(job);
        for buffer in self.buffers.iter_mut().take(batch.active_workers) {
            batch.candidates.append(buffer);
        }
        Ok(())
    }
}

fn recycle_candidates(job: Arc<CandidateJob>) -> Vec<PreparedCandidate> {
    let mut candidates = Arc::into_inner(job)
        .map(|job| job.candidates)
        .unwrap_or_default();
    candidates.clear();
    candidates
}

fn search_gpu_pipeline(
    settings: &SearchSettings,
    accelerator: &mut SearchAccelerator,
    task_senders: &[mpsc::Sender<WorkerCommand>],
    reply_receivers: &[mpsc::Receiver<WorkerReply>],
    candidate_count: u128,
    feedback: &mut ValidationFeedback<'_>,
    started: Instant,
) -> Result<SearchOutcome> {
    accelerator.begin_search();
    let worker_count = task_senders.len();
    let mut workers = GpuWorkers {
        tasks: task_senders,
        replies: reply_receivers,
        buffers: (0..worker_count).map(|_| Vec::new()).collect(),
    };
    let mut buffers = GpuBuffers {
        progress: settings.progress,
        ..Default::default()
    };
    let layer_coarse = accelerator.layer_spawn_plan().is_some();
    let separate_surface = accelerator.needs_spawn() && !accelerator.refine_during_validation();
    // A full spawn search and CPU validation are independent across seeds.
    // Avoid a single long GPU-only fill followed by a CPU-only drain in
    // short windows. Probes still measure the requested full batch size.
    let mut window = settings.batch_size as u128;
    if accelerator.has_spawn_climate() && !separate_surface && settings.probe_duration.is_none() {
        let min_window = worker_count * DYNAMIC_SHARDS_PER_WORKER;
        window = window.min(candidate_count.div_ceil(4).max(min_window as u128));
    }
    let first_end = min(window, candidate_count);
    let mut current = buffers.begin_batch(accelerator, settings, 0, first_end, Vec::new())?;
    buffers.finish_batch(accelerator, &mut current)?;
    let mut spare = Vec::new();
    let mut checked = 0_u128;
    let mut reports = Vec::new();
    let mut gpu_candidates_checked = 0_u128;
    let mut gpu_survivors = 0_u128;
    let mut gpu_pre_spawn_candidates = 0_u128;
    let mut gpu_pre_spawn_survivors = 0_u128;
    let mut gpu_outer_coarse_candidates = 0_u128;
    let mut gpu_outer_coarse_survivors = 0_u128;
    let mut gpu_coarse_candidates = 0_u128;
    let mut gpu_coarse_survivors = 0_u128;
    let mut gpu_timings = GpuStageTimings::default();

    loop {
        // Layer-based estimates, their mask and the spiral share one native
        // context. Charge this fused work to surface refinement.
        if layer_coarse {
            current.coarse_candidates = current.candidates.len() as u128;
        }

        let surface = separate_surface
            .then(|| workers.prepare(&mut current))
            .transpose()?;

        // Double buffer in search order. The GPU computes the next outer
        // anchors during surface refinement. Its cache survives the exact
        // placement mask, so the inner pass can overlap CPU validation.
        // A timed GPU probe must exercise both sides of the double buffer.
        // Explicit warmup windows and formal searches still end at candidate_count.
        let first_probe_batch = settings.probe_duration.is_some() && current.end == first_end;
        let mut prefetched = if current.end < candidate_count
            && (first_probe_batch || !settings.probe_finished(started))
        {
            let end = min(current.end.saturating_add(window), candidate_count);
            Some(buffers.begin_batch(
                accelerator,
                settings,
                current.end,
                end,
                std::mem::take(&mut spare),
            )?)
        } else {
            None
        };

        if let Some(job) = surface {
            let start = Instant::now();
            workers.collect(&mut current, job)?;
            if layer_coarse {
                current.coarse_survivors = current.candidates.len() as u128;
            }
            current.timings.spawn_refinement += start.elapsed();

            let start = Instant::now();
            buffers.run_stages(accelerator, &mut current, SpawnPreparation::Exact)?;
            current.timings.exact_filter += start.elapsed();
        }

        let remaining = settings.result_limit(reports.len());
        let survivor_count = current.candidates.len();
        current.active_workers = min(current.active_workers, survivor_count);
        checked += (current.candidate_count - survivor_count) as u128;
        current.candidates.sort_unstable_by_key(|c| c.index);
        let mut validation = CandidateJob::new(
            std::mem::take(&mut current.candidates),
            current.active_workers,
        );
        validation.grids = current.grids.take();
        let validation = Arc::new(validation);
        for sender in task_senders.iter().take(current.active_workers) {
            sender
                .send(WorkerCommand::Evaluate(
                    Arc::clone(&validation),
                    remaining,
                    Arc::clone(&feedback.order),
                ))
                .context(tr(
                    "failed to dispatch exact validation",
                    "无法派发精确复核任务",
                ))?;
        }
        if let Some(next) = &mut prefetched {
            buffers.finish_batch(accelerator, next)?;
        }
        let validation_started = Instant::now();
        checked += collect_reports(
            &reply_receivers[..current.active_workers],
            &mut reports,
            remaining,
            feedback,
        )?;
        current.timings.cpu_validation += validation_started.elapsed();
        if survivor_count > 0 {
            buffers.validation_ns =
                current.timings.cpu_validation.as_nanos() as f64 / survivor_count as f64;
        }
        spare = recycle_candidates(validation);

        // Every stage counts a subset of the search domain (at most 2^64).
        gpu_candidates_checked += current.candidate_count as u128;
        gpu_survivors += survivor_count as u128;
        gpu_pre_spawn_candidates += current.pre_spawn_candidates;
        gpu_pre_spawn_survivors += current.pre_spawn_survivors;
        gpu_outer_coarse_candidates += current.outer_coarse_candidates;
        gpu_outer_coarse_survivors += current.outer_coarse_survivors;
        gpu_coarse_candidates += current.coarse_candidates;
        gpu_coarse_survivors += current.coarse_survivors;
        gpu_timings.accumulate(current.timings);
        if settings.progress {
            let rate = checked as f64 / started.elapsed().as_secs_f64().max(0.001);
            let stages = [
                (
                    tr("pre-spawn", "出生点前"),
                    gpu_pre_spawn_survivors,
                    gpu_pre_spawn_candidates,
                ),
                (
                    tr("outer coarse", "外层粗筛"),
                    gpu_outer_coarse_survivors,
                    gpu_outer_coarse_candidates,
                ),
                (
                    tr("coarse", "粗筛"),
                    gpu_coarse_survivors,
                    gpu_coarse_candidates,
                ),
                (
                    tr("retained", "最终保留"),
                    gpu_survivors,
                    gpu_candidates_checked,
                ),
            ]
            .into_iter()
            .filter(|(_, _, total)| *total != 0)
            .map(|(name, kept, total)| format!("{name} {kept}/{total}"))
            .collect::<Vec<_>>()
            .join(tr(", ", "，"));
            if is_zh() {
                eprintln!(
                    "已检查 {checked} 个种子，找到 {} 个，{rate:.0} seeds/s；GPU {stages}",
                    reports.len()
                );
            } else {
                eprintln!(
                    "Checked {checked} seeds, found {} matches, {rate:.0} seeds/s; GPU {stages}",
                    reports.len()
                );
            }
        }

        if reports.len() >= settings.results {
            break;
        }
        let Some(next) = prefetched else {
            break;
        };
        current = next;
    }

    Ok(SearchOutcome {
        exhausted: current.end >= candidate_count && reports.len() < settings.results,
        reports,
        checked,
        elapsed: started.elapsed(),
        mode: settings.mode,
        requested_results: settings.results,
        accelerator: accelerator.info().clone(),
        gpu_candidates: gpu_candidates_checked,
        gpu_survivors,
        gpu_pre_spawn_candidates,
        gpu_pre_spawn_survivors,
        gpu_outer_coarse_candidates,
        gpu_outer_coarse_survivors,
        gpu_coarse_candidates,
        gpu_coarse_survivors,
        gpu_timings: Some(gpu_timings),
    })
}

fn search_index_range(
    work: &WorkItem,
    mode: SearchMode,
    filter: &CompiledFilter,
    prefilter: Option<&GpuPlan>,
    native: &mut NativeContext,
    stats: &mut [Observations],
) -> Result<WorkResult> {
    let mut reports = Vec::new();
    let mut checked = 0_u128;
    // Preserve the cheap fixed-anchor short circuit. Do not initialize the
    // overworld early if exact validation can reject without a spawn.
    let coarse = prefilter.filter(|_| {
        let CompiledCondition::All(children) = &filter.search_root else {
            return false;
        };
        matches!(
            children.first(),
            Some(
                CompiledCondition::StructureNear {
                    anchor: Anchor::Spawn | Anchor::NetherSpawn,
                    ..
                } | CompiledCondition::StructurePieceNear {
                    anchor: Anchor::Spawn | Anchor::NetherSpawn,
                    ..
                }
            )
        )
    });
    for offset in std::iter::from_fn(|| work.shards.claim()).flatten() {
        let index = work.start + offset as u128;
        let seed = mode.seed_at(index)?;
        checked += 1;
        if prefilter.is_some_and(|plan| !plan.cpu_pre_spawn_matches(seed)) {
            continue;
        }
        native.set_seed(seed);
        if let Some(plan) = coarse
            && !plan.cpu_coarse_matches(seed, native)?
        {
            continue;
        }
        let mut evaluation = Evaluation::new(native);
        evaluation.keep_scan_hits = work.result_limit > 0;
        let matched = work
            .order
            .matches(&filter.search_root, &mut evaluation, stats)?;
        if matched && work.result_limit > 0 {
            reports.push(IndexedReport {
                index,
                report: evaluation.report(seed, filter)?,
            });
            if reports.len() >= work.result_limit {
                break;
            }
        }
    }
    Ok(WorkResult {
        reports,
        checked,
        stats: Observations::drain(stats),
    })
}

fn prepare_spawn_job(
    job: &CandidateJob,
    mut prepared: Vec<PreparedCandidate>,
    native: &mut NativeContext,
    layer_plan: Option<&GpuPlan>,
    early_biomes: Option<&[native::BiomeInfo]>,
    fixed: &[CompiledCondition],
) -> Result<Vec<PreparedCandidate>> {
    prepared.clear();
    while let Some(chunk) = job.take_chunk() {
        'seed: for mut candidate in chunk.iter().copied() {
            native.set_seed(candidate.seed);
            for condition in fixed {
                if !Evaluation::new(native).evaluate(condition, false)?.matched {
                    continue 'seed;
                }
            }
            if let Some(plan) = layer_plan
                && !plan.cpu_coarse_matches(candidate.seed, native)?
            {
                continue;
            }
            // Legacy random walks without an estimate must start at locateBiome.
            candidate.spawn = Some(native.spawn_anchor(candidate.estimated_spawn)?);
            // Reuse the surface height while it is still resident.
            // Skip the whole GPU climate disk for a rejected spawn.
            if let Some(targets) = early_biomes {
                let biome = native.spawn_raw()?.biome_id;
                if !targets.iter().any(|target| target.id == biome) {
                    continue;
                }
            }
            prepared.push(candidate);
        }
    }
    Ok(prepared)
}

fn evaluate_prepared_range(
    job: &CandidateJob,
    result_limit: usize,
    filter: &CompiledFilter,
    native: &mut NativeContext,
    order: &ValidationOrder,
    stats: &mut [Observations],
) -> Result<WorkResult> {
    let mut reports = Vec::new();
    let mut checked = 0_u128;
    'shards: while let Some(chunk) = job.take_chunk() {
        for candidate in chunk {
            checked += 1;
            native.set_seed(candidate.seed);
            if let Some(anchor) = candidate.spawn {
                native.set_spawn_anchor(anchor);
            } else if let Some(estimate) = candidate.estimated_spawn {
                // Dense single-structure search. Refine and validate with the
                // same generator, preserving the surface height for reports.
                native.spawn_anchor(Some(estimate))?;
            }
            let mut evaluation = Evaluation::new(native);
            evaluation.cave_grid = job.grids.as_ref().map(|grids| (grids, candidate.grid_slot));
            // Preserve exact witnesses for the report, except during probes.
            evaluation.keep_scan_hits = result_limit > 0;
            if order.matches(&filter.search_root, &mut evaluation, stats)? && result_limit > 0 {
                reports.push(IndexedReport {
                    index: candidate.index,
                    report: evaluation.report(candidate.seed, filter)?,
                });
                // Each worker visits increasing indices. Any unclaimed tail
                // follows at least result_limit matches from this worker.
                if reports.len() >= result_limit {
                    break 'shards;
                }
            }
        }
    }
    Ok(WorkResult {
        reports,
        checked,
        stats: Observations::drain(stats),
    })
}

impl<'a> Evaluation<'a> {
    fn new(native: &'a mut NativeContext) -> Self {
        Self {
            native,
            spawn: None,
            end_gateway: None,
            stronghold_portals: Vec::new(),
            village_scan: None,
            end_scan: None,
            keep_scan_hits: false,
            biome_scan: None,
            cave_grid: None,
        }
    }

    fn report(&mut self, seed: i64, filter: &CompiledFilter) -> Result<SeedReport> {
        let filter_report = self.evaluate(&filter.root, true)?.report.ok_or_else(|| {
            anyhow!(
                "{}",
                tr(
                    "internal error: missing condition report",
                    "内部错误：缺少条件报告"
                )
            )
        })?;
        let spawn = self.spawn()?.clone();
        Ok(SeedReport {
            version: filter.version.name,
            seed,
            matched: filter_report.matched,
            spawn,
            filter: filter_report,
        })
    }

    fn evaluate(
        &mut self,
        condition: &CompiledCondition,
        collect: bool,
    ) -> Result<ConditionOutcome> {
        match condition {
            CompiledCondition::SpawnBiome { targets } => {
                let spawn = self.spawn()?.clone();
                let matched = targets.iter().any(|target| target.id == spawn.biome_id);
                let report = collect.then(|| ConditionReport {
                    condition: "spawn_biome".to_owned(),
                    matched,
                    description: if is_zh() {
                        format!(
                            "出生生物群系 {}，目标为 [{}]",
                            spawn.biome,
                            join_names(targets.iter().map(|target| target.name.as_str()))
                        )
                    } else {
                        format!(
                            "spawn biome {}, expected [{}]",
                            spawn.biome,
                            join_names(targets.iter().map(|target| target.name.as_str()))
                        )
                    },
                    observed_count: Some(u64::from(matched)),
                    count_is_lower_bound: false,
                    hits: Vec::new(),
                    children: Vec::new(),
                });
                Ok(ConditionOutcome { matched, report })
            }
            CompiledCondition::BiomeNear {
                dimension,
                targets,
                anchor,
                radius,
                y_min,
                y_max,
                min_count,
                max_count,
            } => {
                let (anchor_x, anchor_z) = self.resolve_anchor(*anchor)?;
                let limit = scan_limit(*min_count, *max_count)?;
                let query = BiomeQuery {
                    dimension: *dimension,
                    ids: targets.iter().map(|target| target.id).collect(),
                    anchor: (anchor_x, anchor_z),
                    radius: *radius,
                    y_range: (*y_min, *y_max),
                    limit,
                };
                let scan = if let Some((_, scan)) = self
                    .biome_scan
                    .take_if(|(previous, _)| collect && *previous == query)
                {
                    scan
                } else {
                    self.native.find_biomes(
                        *dimension,
                        &query.ids,
                        anchor_x,
                        anchor_z,
                        *radius,
                        *y_min,
                        *y_max,
                        limit,
                        collect || self.keep_scan_hits,
                        self.cave_grid
                            .and_then(|(grids, slot)| grids.for_query(slot, condition)),
                    )?
                };
                let matched = count_matches(scan.found, *min_count, *max_count);
                if !collect && matched && self.keep_scan_hits {
                    self.biome_scan = Some((query, scan));
                    return Ok(ConditionOutcome {
                        matched,
                        report: None,
                    });
                }
                let report = collect.then(|| ConditionReport {
                    condition: "biome_near".to_owned(),
                    matched,
                    description: if is_zh() {
                        format!(
                            "{} 中 [{}] 距 {} ({anchor_x}, {anchor_z}) 不超过 {} 格，Y={}..={}；{}",
                            dimension,
                            join_names(targets.iter().map(|target| target.name.as_str())),
                            anchor.label(),
                            radius,
                            y_min,
                            y_max,
                            count_description(
                                scan.found,
                                scan.limit_reached,
                                *min_count,
                                *max_count
                            )
                        )
                    } else {
                        format!(
                            "[{}] in {} within {} blocks of {} ({anchor_x}, {anchor_z}), Y={}..={}; {}",
                            join_names(targets.iter().map(|target| target.name.as_str())),
                            dimension,
                            radius,
                            anchor.label(),
                            y_min,
                            y_max,
                            count_description(
                                scan.found,
                                scan.limit_reached,
                                *min_count,
                                *max_count
                            )
                        )
                    },
                    observed_count: Some(scan.found),
                    count_is_lower_bound: scan.limit_reached,
                    hits: scan
                        .hits
                        .iter()
                        .map(|hit| biome_hit(self.native.version, *dimension, hit, anchor_x, anchor_z))
                        .collect(),
                    children: Vec::new(),
                });
                Ok(ConditionOutcome { matched, report })
            }
            CompiledCondition::StructureNear {
                dimension,
                targets,
                anchor,
                radius,
                min_count,
                max_count,
            } => {
                let (anchor_x, anchor_z) = self.resolve_anchor(*anchor)?;
                let limit = scan_limit(*min_count, *max_count)?;
                let mut found = 0_u64;
                let mut lower_bound = false;
                let mut hits = Vec::new();
                for target in targets {
                    if found >= limit {
                        lower_bound = true;
                        break;
                    }
                    let query = StructureQuery {
                        id: target.id,
                        anchor: (anchor_x, anchor_z),
                        radius: *radius,
                        limit: limit - found,
                    };
                    let remember = *dimension == Dimension::End && self.keep_scan_hits;
                    let scan = if let Some((_, scan)) = self
                        .end_scan
                        .take_if(|(previous, _)| collect && *previous == query)
                    {
                        scan
                    } else {
                        self.native.find_structure(
                            target.id,
                            anchor_x,
                            anchor_z,
                            *radius,
                            query.limit,
                            collect || remember,
                        )?
                    };
                    found = found.checked_add(scan.found).ok_or_else(|| {
                        anyhow!("{}", tr("structure count overflow", "结构计数溢出"))
                    })?;
                    lower_bound |= scan.limit_reached;
                    if !collect && remember {
                        self.end_scan = Some((query, scan));
                        continue;
                    }
                    if collect {
                        hits.extend(scan.hits.iter().map(|hit| HitReport {
                            name: target.name.clone(),
                            dimension: *dimension,
                            position: hit.position,
                            parent_position: None,
                            eye_count: None,
                            eye_mask: None,
                            distance: horizontal_distance(
                                hit.position.x,
                                hit.position.z,
                                anchor_x,
                                anchor_z,
                            ),
                        }));
                    }
                }
                let matched = count_matches(found, *min_count, *max_count);
                let report = collect.then(|| ConditionReport {
                    condition: "structure_near".to_owned(),
                    matched,
                    description: if is_zh() {
                        format!(
                            "{} 中 [{}] 距 {} ({anchor_x}, {anchor_z}) 不超过 {} 格；{}",
                            dimension,
                            join_names(targets.iter().map(|target| target.name.as_str())),
                            anchor.label(),
                            radius,
                            count_description(found, lower_bound, *min_count, *max_count)
                        )
                    } else {
                        format!(
                            "[{}] in {} within {} blocks of {} ({anchor_x}, {anchor_z}); {}",
                            join_names(targets.iter().map(|target| target.name.as_str())),
                            dimension,
                            radius,
                            anchor.label(),
                            count_description(found, lower_bound, *min_count, *max_count)
                        )
                    },
                    observed_count: Some(found),
                    count_is_lower_bound: lower_bound,
                    hits,
                    children: Vec::new(),
                });
                Ok(ConditionOutcome { matched, report })
            }
            CompiledCondition::StructurePieceNear {
                parent,
                selectors,
                anchor,
                radius,
                min_count,
                max_count,
            } => {
                let (anchor_x, anchor_z) = self.resolve_anchor(*anchor)?;
                let limit = scan_limit(*min_count, *max_count)?;
                let jigsaw = parent.name == "village" && !self.native.version.legacy_village;
                let cached = self.village_scan.take_if(|entry| {
                    collect
                        && jigsaw
                        && entry.anchor == (anchor_x, anchor_z)
                        && entry.radius == *radius
                        && entry.limit == limit
                        && entry.selectors == *selectors
                });
                let scan = if let Some(entry) = cached {
                    entry.result
                } else {
                    self.native.find_structure_pieces(
                        parent.id,
                        selectors,
                        anchor_x,
                        anchor_z,
                        *radius,
                        limit,
                        collect || jigsaw,
                    )?
                };
                let matched = count_matches(scan.found, *min_count, *max_count);
                if !collect && matched && jigsaw {
                    self.village_scan = Some(VillageScan {
                        selectors: selectors.clone(),
                        anchor: (anchor_x, anchor_z),
                        radius: *radius,
                        limit,
                        result: scan,
                    });
                    return Ok(ConditionOutcome {
                        matched,
                        report: None,
                    });
                }
                let report = collect.then(|| ConditionReport {
                    condition: "structure_piece_near".to_owned(),
                    matched,
                    description: if is_zh() {
                        format!(
                            "{} 中 {} 的子结构 [{}]；父结构起点距 {} ({anchor_x}, {anchor_z}) 不超过 {} 格；{}",
                            parent.dimension,
                            parent.name,
                            join_names(selectors.iter().map(String::as_str)),
                            anchor.label(),
                            radius,
                            count_description(
                                scan.found,
                                scan.limit_reached,
                                *min_count,
                                *max_count
                            )
                        )
                    } else {
                        format!(
                            "pieces [{}] of {} in {} with parent origin within {} blocks of {} ({anchor_x}, {anchor_z}); {}",
                            join_names(selectors.iter().map(String::as_str)),
                            parent.name,
                            parent.dimension,
                            radius,
                            anchor.label(),
                            count_description(
                                scan.found,
                                scan.limit_reached,
                                *min_count,
                                *max_count
                            )
                        )
                    },
                    observed_count: Some(scan.found),
                    count_is_lower_bound: scan.limit_reached,
                    hits: scan
                        .hits
                        .iter()
                        .map(|hit| HitReport {
                            name: hit.name.clone(),
                            dimension: parent.dimension,
                            position: hit.position,
                            parent_position: Some(hit.parent_position),
                            eye_count: hit.eye_mask.map(|mask| mask.count_ones() as u8),
                            eye_mask: hit.eye_mask,
                            distance: horizontal_distance(
                                hit.parent_position.x,
                                hit.parent_position.z,
                                anchor_x,
                                anchor_z,
                            ),
                        })
                        .collect(),
                    children: Vec::new(),
                });
                Ok(ConditionOutcome { matched, report })
            }
            CompiledCondition::StrongholdEyes {
                anchor,
                min_eyes,
                max_eyes,
            } => {
                let (anchor_x, anchor_z) = self.resolve_anchor(*anchor)?;
                let hit = self.stronghold_portal(anchor_x, anchor_z)?;
                let eye_mask = hit.eye_mask.ok_or_else(|| {
                    anyhow!(
                        "{}",
                        tr(
                            "nearest stronghold portal room did not return an eye mask",
                            "最近要塞传送门房没有返回眼框掩码",
                        )
                    )
                })?;
                let eye_count = eye_mask.count_ones() as u8;
                let matched = eye_count >= *min_eyes && eye_count <= *max_eyes;
                let report = collect.then(|| ConditionReport {
                    condition: "stronghold_eyes".to_owned(),
                    matched,
                    description: if is_zh() {
                        format!(
                            "末影之眼从 {} ({anchor_x}, {anchor_z}) 定位的最近要塞传送门已有 {eye_count}/12 颗眼；要求 {min_eyes}..={max_eyes} 颗",
                            anchor.label()
                        )
                    } else {
                        format!(
                            "nearest stronghold portal from {} ({anchor_x}, {anchor_z}) has {eye_count}/12 preset eyes; expected {min_eyes}..={max_eyes}",
                            anchor.label()
                        )
                    },
                    observed_count: Some(u64::from(eye_count)),
                    count_is_lower_bound: false,
                    hits: vec![HitReport {
                        name: hit.name,
                        dimension: Dimension::Overworld,
                        position: hit.position,
                        parent_position: Some(hit.parent_position),
                        eye_count: Some(eye_count),
                        eye_mask: Some(eye_mask),
                        distance: horizontal_distance(
                            hit.parent_position.x,
                            hit.parent_position.z,
                            anchor_x,
                            anchor_z,
                        ),
                    }],
                    children: Vec::new(),
                });
                Ok(ConditionOutcome { matched, report })
            }
            CompiledCondition::All(children) => {
                let mut matched = true;
                let mut reports = Vec::new();
                for child in children {
                    let outcome = self.evaluate(child, collect)?;
                    matched &= outcome.matched;
                    if let Some(report) = outcome.report {
                        reports.push(report);
                    }
                    if !collect && !matched {
                        break;
                    }
                }
                let report = collect.then(|| ConditionReport {
                    condition: "all".to_owned(),
                    matched,
                    description: if is_zh() {
                        format!("全部 {} 个条件均需满足", children.len())
                    } else {
                        format!("all {} conditions must match", children.len())
                    },
                    observed_count: None,
                    count_is_lower_bound: false,
                    hits: Vec::new(),
                    children: reports,
                });
                Ok(ConditionOutcome { matched, report })
            }
            CompiledCondition::Any(children) => {
                let mut matched = false;
                let mut reports = Vec::new();
                for child in children {
                    let outcome = self.evaluate(child, collect)?;
                    matched |= outcome.matched;
                    if let Some(report) = outcome.report {
                        reports.push(report);
                    }
                    if !collect && matched {
                        break;
                    }
                }
                let report = collect.then(|| ConditionReport {
                    condition: "any".to_owned(),
                    matched,
                    description: if is_zh() {
                        format!("{} 个条件中至少满足一个", children.len())
                    } else {
                        format!("at least one of {} conditions must match", children.len())
                    },
                    observed_count: None,
                    count_is_lower_bound: false,
                    hits: Vec::new(),
                    children: reports,
                });
                Ok(ConditionOutcome { matched, report })
            }
            CompiledCondition::Not(child) => {
                let outcome = self.evaluate(child, collect)?;
                let matched = !outcome.matched;
                let report = collect.then(|| ConditionReport {
                    condition: "not".to_owned(),
                    matched,
                    description: tr("child condition must not match", "子条件必须不成立")
                        .to_owned(),
                    observed_count: None,
                    count_is_lower_bound: false,
                    hits: Vec::new(),
                    children: outcome.report.into_iter().collect(),
                });
                Ok(ConditionOutcome { matched, report })
            }
        }
    }

    fn spawn(&mut self) -> Result<&SpawnInfo> {
        if self.spawn.is_none() {
            self.spawn = Some(self.native.spawn()?);
        }
        self.spawn.as_ref().ok_or_else(|| {
            anyhow!(
                "{}",
                tr(
                    "internal error: spawn cache is empty",
                    "内部错误：出生点缓存为空"
                )
            )
        })
    }

    fn stronghold_portal(&mut self, anchor_x: i32, anchor_z: i32) -> Result<NativePieceHit> {
        if let Some((_, _, hit)) = self
            .stronghold_portals
            .iter()
            .find(|(x, z, _)| *x == anchor_x && *z == anchor_z)
        {
            return Ok(hit.clone());
        }
        let hit = self.native.nearest_stronghold_portal(anchor_x, anchor_z)?;
        self.stronghold_portals
            .push((anchor_x, anchor_z, hit.clone()));
        Ok(hit)
    }

    fn first_end_gateway_exit(&mut self) -> Result<Position> {
        if let Some(position) = self.end_gateway {
            return Ok(position);
        }
        let position = self.native.first_end_gateway_exit()?;
        self.end_gateway = Some(position);
        Ok(position)
    }

    fn resolve_anchor(&mut self, anchor: Anchor) -> Result<(i32, i32)> {
        match anchor {
            Anchor::Origin => Ok((0, 0)),
            Anchor::Coordinates { x, z } => Ok((x, z)),
            Anchor::Spawn | Anchor::NetherSpawn => {
                let pos = self.native.spawn_anchor(None)?;
                if matches!(anchor, Anchor::NetherSpawn) {
                    Ok((project_to_nether(pos.x), project_to_nether(pos.z)))
                } else {
                    Ok((pos.x, pos.z))
                }
            }
            Anchor::EndGateway => {
                let exit = self.first_end_gateway_exit()?;
                Ok((exit.x, exit.z))
            }
        }
    }
}

fn scan_limit(minimum: u64, maximum: Option<u64>) -> Result<u64> {
    if let Some(maximum) = maximum {
        maximum.checked_add(1).ok_or_else(|| {
            anyhow!(
                "{}",
                tr(
                    "max_count is too large to compute stop threshold",
                    "max_count 太大，无法计算停止阈值",
                )
            )
        })
    } else {
        Ok(minimum.max(1))
    }
}

fn count_matches(found: u64, minimum: u64, maximum: Option<u64>) -> bool {
    found >= minimum && maximum.is_none_or(|maximum| found <= maximum)
}

fn count_description(found: u64, lower_bound: bool, minimum: u64, maximum: Option<u64>) -> String {
    if is_zh() {
        let observed = if lower_bound {
            format!("至少找到 {found} 个")
        } else {
            format!("找到 {found} 个")
        };
        match maximum {
            Some(maximum) => format!("{observed}，要求 {minimum}..={maximum} 个"),
            None => format!("{observed}，要求至少 {minimum} 个"),
        }
    } else {
        let observed = if lower_bound {
            format!("found at least {found}")
        } else {
            format!("found {found}")
        };
        match maximum {
            Some(maximum) => format!("{observed}, expected {minimum}..={maximum}"),
            None => format!("{observed}, expected at least {minimum}"),
        }
    }
}

fn biome_hit(
    version: native::Version,
    dimension: Dimension,
    hit: &NativeHit,
    anchor_x: i32,
    anchor_z: i32,
) -> HitReport {
    HitReport {
        name: native::biome_name(version, hit.id).unwrap_or_else(|| format!("biome_{}", hit.id)),
        dimension,
        position: hit.position,
        parent_position: None,
        eye_count: None,
        eye_mask: None,
        distance: horizontal_distance(hit.position.x, hit.position.z, anchor_x, anchor_z),
    }
}

fn horizontal_distance(x: i32, z: i32, anchor_x: i32, anchor_z: i32) -> f64 {
    let dx = i64::from(x) - i64::from(anchor_x);
    let dz = i64::from(z) - i64::from(anchor_z);
    ((dx * dx + dz * dz) as f64).sqrt()
}

fn join_names<'a>(names: impl Iterator<Item = &'a str>) -> String {
    names.collect::<Vec<_>>().join(", ")
}

pub fn default_thread_count() -> usize {
    std::thread::available_parallelism()
        .map(usize::from)
        .unwrap_or(1)
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::sync::Arc;

    use super::{
        AcceleratorKind, CandidateJob, FULL_SEED_SPACE, GpuBuffers, PreparedCandidate, SearchMode,
        SearchSettings, SpawnPreparation, count_matches, scan_limit,
    };
    use crate::domain::Position;

    #[test]
    fn gpu_candidates_require_the_requested_spawn_precision() {
        let mut candidate = PreparedCandidate {
            grid_slot: 0,
            index: 0,
            seed: -1,
            estimated_spawn: Some(Position {
                x: 24,
                y: None,
                z: -40,
            }),
            spawn: None,
        };
        let estimated = candidate
            .gpu_candidate(SpawnPreparation::Estimate)
            .expect("估计出生点应可用于粗筛");
        assert_eq!((estimated.spawn_x, estimated.spawn_z), (24, -40));
        assert!(candidate.gpu_candidate(SpawnPreparation::Exact).is_err());

        candidate.spawn = Some(Position {
            x: 16,
            y: None,
            z: -32,
        });
        let exact = candidate
            .gpu_candidate(SpawnPreparation::Exact)
            .expect("完整出生点应可用于精筛");
        assert_eq!((exact.spawn_x, exact.spawn_z), (16, -32));
        let fixed = candidate
            .gpu_candidate(SpawnPreparation::None)
            .expect("固定锚点不需要出生点");
        assert_eq!((fixed.spawn_x, fixed.spawn_z), (0, 0));
    }

    #[test]
    fn compaction_keeps_gpu_masks_attached_to_their_candidates() {
        let mut candidates = (0_u128..12)
            .map(|index| PreparedCandidate {
                grid_slot: index as usize,
                index,
                seed: index as i64,
                estimated_spawn: None,
                spawn: None,
            })
            .collect::<Vec<_>>();
        let mut buffers = GpuBuffers {
            mask: vec![0, 1, 0, 1, 1, 0, 0, 1, 0, 0, 1, 0],
            ..Default::default()
        };
        buffers.retain(&mut candidates);
        assert_eq!(
            candidates
                .iter()
                .map(|candidate| candidate.index)
                .collect::<Vec<_>>(),
            [1, 3, 4, 7, 10]
        );
        buffers.mask = vec![1, 0, 0, 1, 0];
        buffers.retain(&mut candidates);
        assert_eq!(
            candidates.iter().map(|c| c.index).collect::<Vec<_>>(),
            [1, 7]
        );
        buffers.mask = vec![0; candidates.len()];
        buffers.retain(&mut candidates);
        assert!(candidates.is_empty());
    }

    #[test]
    fn selective_eyes_and_cached_village_hits_preserve_reports() {
        use crate::config::{CompiledFilter, conditions_from_flags};
        use crate::native::{NativeContext, Version};

        let version = Version::resolve("26.2").unwrap();
        let specs = conditions_from_flags(
            &[],
            &[],
            &["ruined_portal:256".into()],
            &["village:blacksmith:512".into()],
            &["3..12".into()],
        )
        .unwrap();
        let mut filter = CompiledFilter::compile(version, specs).unwrap();
        let original = filter.clone();
        super::plan_validation(&mut filter);
        let mut native = NativeContext::new(version).unwrap();
        // Include a hit from the archived random window and both signs of seed.
        for seed in [-36_645_041_905_160_235, 0, 1, -2] {
            let expected = super::evaluate_seed(seed, &original).unwrap();
            native.set_seed(seed);
            let mut evaluation = super::Evaluation::new(&mut native);
            let matched = evaluation
                .evaluate(&filter.search_root, false)
                .unwrap()
                .matched;
            assert_eq!(matched, expected.matched);
            if matched {
                assert!(evaluation.village_scan.is_some());
            }
            let report = evaluation.report(seed, &filter).unwrap();
            assert_eq!(
                serde_json::to_vec(&report).unwrap(),
                serde_json::to_vec(&expected).unwrap()
            );
            assert!(evaluation.village_scan.is_none());
        }
    }

    #[test]
    fn mixed_anchors_match_unfiltered_reports_across_legacy_batches() {
        use crate::config::CompiledFilter;
        use crate::native::Version;

        for name in ["1.7.10", "1.8.9", "1.12.2", "1.16.5"] {
            let version = Version::resolve(name).unwrap();
            let specs = serde_json::from_str(
                r#"[
                {"type":"structure_near","any_of":["village"],"radius":768},
                {"type":"structure_near","any_of":["village"],"anchor":"origin","radius":1024},
                {"type":"all","conditions":[
                    {"type":"structure_near","any_of":["fortress"],"radius":384},
                    {"type":"structure_near","any_of":["fortress"],"radius":192,
                     "anchor":{"x":-128,"z":96}}
                ]}
            ]"#,
            )
            .unwrap();
            let filter = Arc::new(CompiledFilter::compile(version, specs).unwrap());
            let expected = (-32..32)
                .map(|seed| super::evaluate_seed(seed, &filter).unwrap())
                .filter(|report| report.matched)
                .collect::<Vec<_>>();
            assert!(!expected.is_empty() && expected.len() < 64);
            for accelerator in [AcceleratorKind::Cpu, AcceleratorKind::Auto] {
                let mut settings = SearchSettings {
                    mode: SearchMode::Sequential {
                        start: -32,
                        end: 32,
                    },
                    results: 64,
                    threads: 3,
                    batch_size: 11,
                    accelerator,
                    gpu_device: None,
                    gpu_memory_limit_mb: None,
                    probe_duration: None,
                    progress: false,
                };
                let mut backend = settings.prepare(&filter).unwrap();
                let gpu = backend.is_gpu();
                let result = super::search(Arc::clone(&filter), &settings, &mut backend).unwrap();
                assert_eq!(result.checked, 64);
                assert_eq!(
                    serde_json::to_vec(&result.reports).unwrap(),
                    serde_json::to_vec(&expected).unwrap(),
                    "{name} {accelerator:?}"
                );
                if gpu {
                    assert_eq!(result.gpu_pre_spawn_candidates, 64);
                    assert!((1..64).contains(&result.gpu_pre_spawn_survivors));
                    assert_eq!(result.gpu_coarse_candidates > 0, name == "1.16.5");
                    assert_eq!(result.gpu_outer_coarse_candidates, 0);
                }
            }
        }
    }

    #[test]
    fn only_required_spawn_biomes_can_prune_a_climate_scan() {
        use crate::config::CompiledFilter;
        use crate::native::Version;

        let specs = serde_json::from_str(
            r#"[
            {"type":"any","conditions":[{"type":"spawn_biome","any_of":["plains"]}]},
            {"type":"not","condition":{"type":"spawn_biome","any_of":["desert"]}}
        ]"#,
        )
        .unwrap();
        let filter = CompiledFilter::compile(Version::default(), specs).unwrap();
        assert_eq!(
            super::required_spawn_biomes(&filter).unwrap()[0].name,
            "plains"
        );
    }

    #[test]
    fn ordered_partial_batches_preserve_spawn_climate_and_end_witnesses() {
        use crate::config::{CompiledFilter, conditions_from_flags};
        use crate::native::Version;

        let climate = conditions_from_flags(
            &["plains,forest".into()],
            &["overworld:plains:256:64".into()],
            &[],
            &[],
            &[],
        )
        .unwrap();
        let cities = conditions_from_flags(
            &[],
            &[],
            &["end_city:512".into(), "end_city:768".into()],
            &[],
            &[],
        )
        .unwrap();
        let villages = conditions_from_flags(&[], &[], &["village:384".into()], &[], &[]).unwrap();
        for (specs, fused) in [(climate, false), (cities, false), (villages, true)] {
            let filter = Arc::new(CompiledFilter::compile(Version::default(), specs).unwrap());
            let expected = (-12..12)
                .map(|seed| super::evaluate_seed(seed, &filter).unwrap())
                .filter(|report| report.matched)
                .collect::<Vec<_>>();
            assert!(expected.len() > 3 && expected.len() < 24);
            for accelerator in [AcceleratorKind::Cpu, AcceleratorKind::Auto] {
                for results in [3, 24] {
                    let mut settings = SearchSettings {
                        mode: SearchMode::Sequential {
                            start: -12,
                            end: 12,
                        },
                        results,
                        threads: 4,
                        batch_size: 7,
                        accelerator,
                        gpu_device: None,
                        gpu_memory_limit_mb: None,
                        probe_duration: None,
                        progress: false,
                    };
                    let mut backend = settings.prepare(&filter).unwrap();
                    assert_eq!(
                        backend.refine_during_validation(),
                        backend.is_gpu() && fused
                    );
                    let outcome =
                        super::search(Arc::clone(&filter), &settings, &mut backend).unwrap();
                    assert_eq!(
                        serde_json::to_vec(&outcome.reports).unwrap(),
                        serde_json::to_vec(&expected[..results.min(expected.len())]).unwrap()
                    );
                    if results == 24 {
                        assert_eq!(outcome.checked, 24);
                    }
                }
            }
        }
    }

    #[test]
    fn count_bounds_support_absence_filters() {
        assert!(count_matches(0, 0, Some(0)));
        assert!(!count_matches(1, 0, Some(0)));
        assert!(count_matches(2, 1, Some(3)));
        assert_eq!(scan_limit(0, Some(0)).expect("阈值"), 1);
    }

    #[test]
    fn search_range_accepts_one_past_i64_max_as_end() {
        let settings = SearchSettings {
            mode: SearchMode::Sequential {
                start: i64::MAX as i128,
                end: i64::MAX as i128 + 1,
            },
            results: 1,
            threads: 1,
            batch_size: 1,
            accelerator: AcceleratorKind::Cpu,
            gpu_device: None,
            gpu_memory_limit_mb: None,
            probe_duration: None,
            progress: false,
        };
        settings.validate().expect("范围应有效");
    }

    #[test]
    fn random_mode_accepts_the_complete_seed_space() {
        let settings = SearchSettings {
            mode: SearchMode::Random {
                random_seed: 42,
                max_attempts: FULL_SEED_SPACE,
            },
            results: 1,
            threads: 1,
            batch_size: 1,
            accelerator: AcceleratorKind::Cpu,
            gpu_device: None,
            gpu_memory_limit_mb: None,
            probe_duration: None,
            progress: false,
        };
        settings.validate().expect("完整 64 位随机空间应有效");
        settings
            .mode
            .seed_at(FULL_SEED_SPACE - 1)
            .expect("最后一个随机索引应可映射");
    }

    #[test]
    fn random_permutation_is_reproducible_and_has_no_sample_duplicates() {
        let mode = SearchMode::Random {
            random_seed: 20_260_725,
            max_attempts: FULL_SEED_SPACE,
        };
        let repeated = SearchMode::Random {
            random_seed: 20_260_725,
            max_attempts: FULL_SEED_SPACE,
        };
        let another = SearchMode::Random {
            random_seed: 20_260_726,
            max_attempts: FULL_SEED_SPACE,
        };
        let mut unique = HashSet::with_capacity(65_536);
        for index in 0..65_536 {
            let seed = mode.seed_at(index).expect("随机索引应可映射");
            assert_eq!(seed, repeated.seed_at(index).expect("相同键应可复现"));
            assert!(unique.insert(seed), "随机全排列的样本中不应出现重复");
        }
        assert_ne!(
            mode.seed_at(0).expect("索引应可映射"),
            another.seed_at(0).expect("索引应可映射")
        );
    }

    #[test]
    fn dynamic_jobs_assign_every_candidate_exactly_once() {
        let candidates = (0..10_000_u128)
            .map(|index| PreparedCandidate {
                grid_slot: index as usize,
                index,
                seed: index as i64,
                estimated_spawn: None,
                spawn: None,
            })
            .collect::<Vec<_>>();
        let candidate_job = Arc::new(CandidateJob::new(candidates, 12));
        let assigned = std::thread::scope(|scope| {
            let handles = (0..12)
                .map(|_| {
                    let job = Arc::clone(&candidate_job);
                    scope.spawn(move || {
                        let mut indexes = Vec::new();
                        while let Some(chunk) = job.take_chunk() {
                            indexes.extend(chunk.iter().map(|candidate| candidate.index));
                        }
                        indexes
                    })
                })
                .collect::<Vec<_>>();
            handles
                .into_iter()
                .flat_map(|handle| handle.join().expect("出生点工作线程不应崩溃"))
                .collect::<Vec<_>>()
        });
        let mut assigned = assigned;
        assigned.sort_unstable();
        assert_eq!(assigned, (0..10_000_u128).collect::<Vec<_>>());
    }

    #[test]
    fn smith_feedback_moves_only_validation_slots_in_nested_groups() {
        use super::{Observations, ValidationFeedback};
        use crate::config::CompiledFilter;
        use crate::native::{NativeContext, Version};
        let specs = serde_json::from_str(
            r#"[
            {"type":"not","condition":{"type":"any","conditions":[
                {"type":"all","conditions":[
                    {"type":"biome_near","anchor":"origin","any_of":["forest"],"radius":16},
                    {"type":"biome_near","anchor":"origin","any_of":["plains"],"radius":32}
                ]}
            ]}}
        ]"#,
        )
        .unwrap();
        let filter = CompiledFilter::compile(Version::default(), specs).unwrap();
        let mut feedback = ValidationFeedback::new(&filter.search_root, false);
        let original = Arc::clone(&feedback.order);
        let sample = |cost, rejects| Observations {
            evals: 100,
            rejects,
            samples: 1,
            elapsed_ns: cost,
            ..Default::default()
        };
        // A more expensive check wins by rejecting many more candidates.
        feedback.stats[0].merge(sample(100, 1));
        feedback.stats[1].merge(sample(500, 90));
        feedback.finish_batch();
        let first_slot = |order: &super::ValidationOrder| {
            order.children[0].children[0].children[0].children[0].slot
        };
        assert_eq!(first_slot(&original), 0);
        assert_eq!(first_slot(&feedback.order), 1);
        let mut native = NativeContext::new(filter.version).unwrap();
        let mut stats = vec![Observations::default(); 2];
        for seed in -8..8 {
            let expected = super::evaluate_seed(seed, &filter).unwrap();
            native.set_seed(seed);
            let mut eval = super::Evaluation::new(&mut native);
            eval.keep_scan_hits = true;
            let matched = feedback
                .order
                .matches(&filter.search_root, &mut eval, &mut stats)
                .unwrap();
            assert_eq!(matched, expected.matched);
            assert_eq!(
                serde_json::to_vec(&eval.report(seed, &filter).unwrap()).unwrap(),
                serde_json::to_vec(&expected).unwrap()
            );
        }
        assert_eq!(stats[1].evals, 16);
        assert_eq!(stats[0].evals, 16 - stats[1].rejects);
    }

    #[test]
    fn one_seed_batches_preserve_each_workers_sampling_interval() {
        use super::{Observations, SAMPLE_INTERVAL};
        let mut local = [Observations::default()];
        let mut total = Observations::default();
        for i in 0..(SAMPLE_INTERVAL * 3 + 1) {
            let timer = local[0].sampling().then(std::time::Instant::now);
            local[0].record(i % 2 == 0, timer);
            total.merge(Observations::drain(&mut local)[0]);
        }
        assert_eq!(total.samples, 4);
        assert_eq!(total.rejects, total.evals / 2);
    }

    #[test]
    fn feedback_preserves_parent_and_eye_short_circuits() {
        use super::{Observations, ValidationFeedback};
        use crate::config::{CompiledCondition::*, CompiledFilter, conditions_from_flags};
        let specs = conditions_from_flags(
            &[],
            &[],
            &["end_city:512".into()],
            &["village:blacksmith:384".into()],
            &["3..12".into()],
        )
        .unwrap();
        let mut filter = CompiledFilter::compile(crate::native::Version::default(), specs).unwrap();
        super::plan_validation(&mut filter);
        let All(children) = &filter.search_root else {
            panic!()
        };
        let mut feedback = ValidationFeedback::new(&filter.search_root, false);
        for (i, stat) in feedback.stats.iter_mut().enumerate() {
            *stat = Observations {
                evals: 100,
                rejects: 1 + i as u64,
                samples: 1,
                elapsed_ns: 10,
                ..Default::default()
            };
        }
        feedback.finish_batch();
        let ordered: Vec<_> = feedback
            .order
            .children
            .iter()
            .map(|step| &children[step.index])
            .collect();
        assert!(matches!(ordered.as_slice(), [
            StructureNear {targets,..}, StructureNear {anchor: crate::config::Anchor::EndGateway,..},
            StrongholdEyes {..}, StructurePieceNear {..}
        ] if targets[0].name == "village"));
    }

    #[test]
    fn nested_disjunction_is_conservative_against_unplanned_exact_reports() {
        use crate::config::CompiledFilter;
        use crate::native::Version;
        let specs = serde_json::from_str(r#"[
          {"type":"any","conditions":[
            {"type":"all","conditions":[
              {"type":"structure_near","any_of":["ruined_portal"],"radius":384},
              {"type":"structure_near","any_of":["fortress"],"radius":220},
              {"type":"spawn_biome","any_of":["plains"]}]},
            {"type":"all","conditions":[
              {"type":"spawn_biome","any_of":["forest"]},
              {"type":"structure_near","any_of":["fortress"],"radius":260},
              {"type":"not","condition":{"type":"structure_near","any_of":["ruined_portal"],"radius":512,"min_count":0,"max_count":0}}
            ]}
          ]}
        ]"#).unwrap();
        let filter = Arc::new(CompiledFilter::compile(Version::default(), specs).unwrap());
        let expected: Vec<_> = (-48..48)
            .map(|seed| super::evaluate_seed(seed, &filter).unwrap())
            .filter(|r| r.matched)
            .collect();
        assert!(!expected.is_empty() && expected.len() < 96);
        for accelerator in [AcceleratorKind::Cpu, AcceleratorKind::Auto] {
            let mut settings = SearchSettings {
                mode: SearchMode::Sequential {
                    start: -48,
                    end: 48,
                },
                results: 96,
                threads: 4,
                batch_size: 7,
                accelerator,
                gpu_device: None,
                gpu_memory_limit_mb: None,
                probe_duration: None,
                progress: false,
            };
            let mut backend = settings.prepare(&filter).unwrap();
            let actual = super::search(Arc::clone(&filter), &settings, &mut backend).unwrap();
            assert_eq!(actual.checked, 96);
            assert_eq!(
                serde_json::to_vec(&actual.reports).unwrap(),
                serde_json::to_vec(&expected).unwrap()
            );
        }
    }
}
