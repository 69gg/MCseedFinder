use std::cmp::min;
use std::collections::hash_map::RandomState;
use std::hash::BuildHasher;
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use serde::Serialize;

use crate::accelerator::{AcceleratorInfo, AcceleratorKind, GpuPlan, SearchAccelerator};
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
    pub progress: bool,
}

impl SearchSettings {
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
    fn candidate_count(self) -> u128 {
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

#[derive(Debug, Clone, Copy)]
struct WorkItem {
    start: u128,
    end: u128,
    result_limit: usize,
}

struct PreparedCandidate {
    index: u128,
    seed: i64,
    estimated_spawn: Option<Position>,
    gpu_spawn_state: Option<u32>,
    spawn: Option<Position>,
}

struct PrepareJob {
    next: Mutex<u128>,
    end: u128,
    shard_size: u128,
    preparation: SpawnPreparation,
}

impl PrepareJob {
    fn new(
        start: u128,
        end: u128,
        worker_count: usize,
        preparation: SpawnPreparation,
    ) -> Result<Self> {
        let candidate_count = usize::try_from(end - start).context(tr(
            "GPU batch length exceeds usize",
            "GPU 批次长度超出 usize",
        ))?;
        let shard_count = worker_count
            .saturating_mul(DYNAMIC_SHARDS_PER_WORKER)
            .max(1);
        let shard_size = candidate_count.div_ceil(shard_count).max(1) as u128;
        Ok(Self {
            next: Mutex::new(start),
            end,
            shard_size,
            preparation,
        })
    }

    fn take_range(&self) -> Result<Option<(u128, u128)>> {
        let mut next = self.next.lock().map_err(|_| {
            anyhow!(
                "{}",
                tr(
                    "GPU prepare task queue lock poisoned",
                    "GPU 准备任务队列锁已损坏"
                )
            )
        })?;
        if *next >= self.end {
            return Ok(None);
        }
        let start = *next;
        let end = start.saturating_add(self.shard_size).min(self.end);
        *next = end;
        Ok(Some((start, end)))
    }
}

struct CandidateJob {
    candidates: Mutex<Vec<PreparedCandidate>>,
    shard_size: usize,
}

impl CandidateJob {
    fn new(candidates: Vec<PreparedCandidate>, worker_count: usize) -> Self {
        let shard_count = worker_count
            .saturating_mul(DYNAMIC_SHARDS_PER_WORKER)
            .max(1);
        let shard_size = candidates.len().div_ceil(shard_count).max(1);
        Self {
            candidates: Mutex::new(candidates),
            shard_size,
        }
    }

    fn take_chunk(&self) -> Result<Option<Vec<PreparedCandidate>>> {
        let mut candidates = self.candidates.lock().map_err(|_| {
            anyhow!(
                "{}",
                tr(
                    "GPU spawn task queue lock poisoned",
                    "GPU 出生点任务队列锁已损坏"
                )
            )
        })?;
        if candidates.is_empty() {
            return Ok(None);
        }
        let split_at = candidates.len().saturating_sub(self.shard_size);
        Ok(Some(candidates.split_off(split_at)))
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
    Search(WorkItem),
    Prepare(Arc<PrepareJob>),
    RefineSpawn(Arc<CandidateJob>),
    PrepareSpawn(Arc<CandidateJob>, SpawnPreparation),
    Evaluate {
        candidates: Vec<PreparedCandidate>,
        matches: Vec<u8>,
        result_limit: usize,
    },
}

struct IndexedReport {
    index: u128,
    report: SeedReport,
}

struct WorkResult {
    reports: Vec<IndexedReport>,
    checked: u128,
}

struct GpuSpawnPipelineBatch {
    end: u128,
    active_workers: usize,
    candidate_count: usize,
    refinement_candidates: Vec<PreparedCandidate>,
    rejected_chunks: Vec<Vec<PreparedCandidate>>,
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

pub fn search(
    filter: Arc<CompiledFilter>,
    settings: &SearchSettings,
    mut accelerator: SearchAccelerator,
) -> Result<SearchOutcome> {
    settings.validate()?;
    let started = Instant::now();
    let candidate_count = settings.mode.candidate_count();
    let cpu_prefilter = (!accelerator.is_gpu())
        .then(|| GpuPlan::compile(&filter))
        .transpose()?
        .filter(GpuPlan::has_pre_spawn_stage);
    let worker_count = min(
        settings.threads,
        usize::try_from(candidate_count).unwrap_or(settings.threads),
    );

    std::thread::scope(|scope| -> Result<SearchOutcome> {
        let mut task_senders = Vec::with_capacity(worker_count);
        let mut reply_receivers = Vec::with_capacity(worker_count);
        let mut handles = Vec::with_capacity(worker_count);

        for worker in 0..worker_count {
            let (task_sender, task_receiver) = mpsc::channel::<WorkerCommand>();
            let (reply_sender, reply_receiver) = mpsc::channel::<WorkerReply>();
            let filter = Arc::clone(&filter);
            let cpu_prefilter = cpu_prefilter.as_ref();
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
                    while let Ok(command) = task_receiver.recv() {
                        let reply = match command {
                            WorkerCommand::Search(work) => WorkerReply::Complete(
                                search_index_range(work, mode, &filter, cpu_prefilter, &mut native),
                            ),
                            WorkerCommand::Prepare(job) => {
                                WorkerReply::Prepared(prepare_shared_job(&job, mode, &mut native))
                            }
                            WorkerCommand::RefineSpawn(job) => {
                                WorkerReply::Prepared(refine_candidate_job(&job, &mut native))
                            }
                            WorkerCommand::PrepareSpawn(job, preparation) => WorkerReply::Prepared(
                                prepare_spawn_job(&job, preparation, &mut native),
                            ),
                            WorkerCommand::Evaluate {
                                candidates,
                                matches,
                                result_limit,
                            } => WorkerReply::Complete(evaluate_prepared_range(
                                candidates,
                                matches,
                                result_limit,
                                &filter,
                                &mut native,
                            )),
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

            if accelerator.is_gpu()
                && accelerator.needs_spawn()
                && accelerator.has_coarse_stage()
                && accelerator.has_gpu_spawn_estimator()
            {
                return search_gpu_spawn_pipeline(
                    settings,
                    &mut accelerator,
                    &task_senders,
                    &reply_receivers,
                    candidate_count,
                    worker_count,
                    started,
                );
            }

            let mut cursor = 0_u128;
            let mut checked = 0_u128;
            let mut reports = Vec::new();
            let mut gpu_candidates_checked = 0_u128;
            let mut gpu_survivors = 0_u128;
            let mut gpu_pre_spawn_candidates = 0_u128;
            let mut gpu_pre_spawn_survivors = 0_u128;
            let mut gpu_coarse_candidates = 0_u128;
            let mut gpu_coarse_survivors = 0_u128;
            let mut gpu_timings = GpuStageTimings::default();

            while cursor < candidate_count && reports.len() < settings.results {
                let batch_end = min(
                    cursor.saturating_add(settings.batch_size as u128),
                    candidate_count,
                );
                let batch_length = batch_end - cursor;
                let active_workers = min(worker_count, batch_length as usize);
                let remaining = settings.results - reports.len();

                if accelerator.is_gpu() {
                    let preparation_started = Instant::now();
                    let needs_spawn = accelerator.needs_spawn();
                    let coarse_stage = accelerator.has_coarse_stage();
                    let pre_spawn_stage = needs_spawn && accelerator.has_pre_spawn_stage();
                    let gpu_spawn_estimator =
                        needs_spawn && coarse_stage && accelerator.has_gpu_spawn_estimator();
                    let preparation = if pre_spawn_stage || gpu_spawn_estimator {
                        SpawnPreparation::None
                    } else if coarse_stage {
                        SpawnPreparation::Estimate
                    } else if needs_spawn {
                        SpawnPreparation::Exact
                    } else {
                        SpawnPreparation::None
                    };
                    let preparation_job = Arc::new(PrepareJob::new(
                        cursor,
                        batch_end,
                        active_workers,
                        preparation,
                    )?);
                    for (worker, sender) in task_senders.iter().take(active_workers).enumerate() {
                        sender
                            .send(WorkerCommand::Prepare(Arc::clone(&preparation_job)))
                            .with_context(|| {
                                if is_zh() {
                                    format!("无法向搜索工作线程 {} 派发 GPU 准备任务", worker + 1)
                                } else {
                                    format!(
                                        "failed to dispatch GPU prepare job to worker {}",
                                        worker + 1
                                    )
                                }
                            })?;
                    }

                    let mut prepared_chunks = Vec::with_capacity(active_workers);
                    for (worker, receiver) in
                        reply_receivers.iter().take(active_workers).enumerate()
                    {
                        let prepared = match receiver.recv().with_context(|| {
                            if is_zh() {
                                format!("搜索工作线程 {} 在准备 GPU 批次时意外断开", worker + 1)
                            } else {
                                format!(
                                    "search worker {} disconnected while preparing GPU batch",
                                    worker + 1
                                )
                            }
                        })? {
                            WorkerReply::Prepared(result) => result?,
                            WorkerReply::Ready(_) | WorkerReply::Complete(_) => {
                                bail!(
                                    "{}",
                                    tr(
                                        "search worker returned invalid GPU prepare message",
                                        "搜索工作线程返回了无效的 GPU 准备消息",
                                    )
                                )
                            }
                        };
                        prepared_chunks.push(prepared);
                    }
                    gpu_timings.candidate_preparation += preparation_started.elapsed();

                    let pre_spawn_filtered = if pre_spawn_stage {
                        let pre_spawn_started = Instant::now();
                        let pre_spawn_candidates = prepared_chunks
                            .iter()
                            .flatten()
                            .map(|candidate| candidate.gpu_candidate(SpawnPreparation::None))
                            .collect::<Result<Vec<_>>>()?;
                        let matches = accelerator.filter_pre_spawn(&pre_spawn_candidates)?;
                        if matches.len() != pre_spawn_candidates.len() {
                            bail!(
                                "{}",
                                tr(
                                    "GPU pre-spawn filter result count mismatches candidate count",
                                    "GPU 出生点前预筛结果数量与候选种子数量不一致",
                                )
                            );
                        }
                        gpu_pre_spawn_candidates = gpu_pre_spawn_candidates
                            .checked_add(matches.len() as u128)
                            .ok_or_else(|| {
                                anyhow!(
                                    "{}",
                                    tr(
                                        "GPU pre-spawn filter candidate count overflow",
                                        "GPU 出生点前预筛候选数溢出",
                                    )
                                )
                            })?;
                        gpu_pre_spawn_survivors = gpu_pre_spawn_survivors
                            .checked_add(matches.iter().map(|value| u128::from(*value)).sum())
                            .ok_or_else(|| {
                                anyhow!(
                                    "{}",
                                    tr(
                                        "GPU pre-spawn filter survivor count overflow",
                                        "GPU 出生点前预筛保留候选数溢出",
                                    )
                                )
                            })?;
                        gpu_timings.pre_spawn_filter += pre_spawn_started.elapsed();

                        let estimation_started = Instant::now();
                        let (survivors, rejected_chunks) = partition_candidates(
                            prepared_chunks,
                            &matches,
                            active_workers,
                            tr("GPU pre-spawn filter", "GPU 出生点前预筛"),
                        )?;
                        if gpu_spawn_estimator {
                            let mut survivors = survivors;
                            estimate_candidate_batch_on_gpu(&mut accelerator, &mut survivors)?;
                            prepared_chunks = distribute_candidates(survivors, active_workers);
                        } else {
                            let estimation_job =
                                Arc::new(CandidateJob::new(survivors, active_workers));
                            let precision = if coarse_stage {
                                SpawnPreparation::Estimate
                            } else {
                                // The legacy random walk must continue from locateBiome's RNG.
                                SpawnPreparation::Exact
                            };
                            for (worker, sender) in
                                task_senders.iter().take(active_workers).enumerate()
                            {
                                sender
                                    .send(WorkerCommand::PrepareSpawn(
                                        Arc::clone(&estimation_job),
                                        precision,
                                    ))
                                    .with_context(|| {
                                        if is_zh() {
                                            format!(
                                                "无法向搜索工作线程 {} 派发出生点估算任务",
                                                worker + 1
                                            )
                                        } else {
                                            format!(
                                                "failed to dispatch spawn estimation job to worker {}",
                                                worker + 1
                                            )
                                        }
                                    })?;
                            }
                            prepared_chunks = Vec::with_capacity(active_workers);
                            for (worker, receiver) in
                                reply_receivers.iter().take(active_workers).enumerate()
                            {
                                let prepared = match receiver.recv().with_context(|| {
                                    if is_zh() {
                                        format!(
                                            "搜索工作线程 {} 在估算出生点时意外断开",
                                            worker + 1
                                        )
                                    } else {
                                        format!(
                                            "search worker {} disconnected while estimating spawn",
                                            worker + 1
                                        )
                                    }
                                })? {
                                    WorkerReply::Prepared(result) => result?,
                                    WorkerReply::Ready(_) | WorkerReply::Complete(_) => {
                                        bail!(
                                            "{}",
                                            tr(
                                                "search worker returned invalid spawn estimation message",
                                                "搜索工作线程返回了无效的出生点估算消息",
                                            )
                                        )
                                    }
                                };
                                prepared_chunks.push(prepared);
                            }
                        }
                        merge_rejected_candidates(&mut prepared_chunks, rejected_chunks);
                        if coarse_stage {
                            gpu_timings.spawn_estimation += estimation_started.elapsed();
                        } else {
                            gpu_timings.spawn_refinement += estimation_started.elapsed();
                        }
                        true
                    } else {
                        if gpu_spawn_estimator {
                            let estimation_started = Instant::now();
                            let mut candidates =
                                prepared_chunks.into_iter().flatten().collect::<Vec<_>>();
                            estimate_candidate_batch_on_gpu(&mut accelerator, &mut candidates)?;
                            prepared_chunks = distribute_candidates(candidates, active_workers);
                            gpu_timings.spawn_estimation += estimation_started.elapsed();
                        }
                        false
                    };

                    let batch_candidate_count = prepared_chunks.iter().map(Vec::len).sum::<usize>();
                    let coarse_filtered = if coarse_stage {
                        let coarse_started = Instant::now();
                        let coarse_capacity = if pre_spawn_filtered {
                            prepared_chunks
                                .iter()
                                .flatten()
                                .filter(|candidate| candidate.estimated_spawn.is_some())
                                .count()
                        } else {
                            batch_candidate_count
                        };
                        let mut coarse_indexes = Vec::with_capacity(coarse_capacity);
                        let mut coarse_candidates = Vec::with_capacity(coarse_capacity);
                        for (index, candidate) in prepared_chunks.iter().flatten().enumerate() {
                            if pre_spawn_filtered && candidate.estimated_spawn.is_none() {
                                continue;
                            }
                            coarse_indexes.push(index);
                            coarse_candidates
                                .push(candidate.gpu_candidate(SpawnPreparation::Estimate)?);
                        }
                        let compact_matches = accelerator.filter_coarse(&coarse_candidates)?;
                        if compact_matches.len() != coarse_candidates.len() {
                            bail!(
                                "{}",
                                tr(
                                    "GPU coarse filter result count mismatches candidate count",
                                    "GPU 粗筛结果数量与候选种子数量不一致",
                                )
                            );
                        }
                        gpu_coarse_candidates = gpu_coarse_candidates
                            .checked_add(compact_matches.len() as u128)
                            .ok_or_else(|| {
                                anyhow!(
                                    "{}",
                                    tr(
                                        "GPU coarse filter candidate count overflow",
                                        "GPU 粗筛候选数溢出",
                                    )
                                )
                            })?;
                        gpu_coarse_survivors = gpu_coarse_survivors
                            .checked_add(
                                compact_matches.iter().map(|value| u128::from(*value)).sum(),
                            )
                            .ok_or_else(|| {
                                anyhow!(
                                    "{}",
                                    tr(
                                        "GPU coarse filter survivor count overflow",
                                        "GPU 粗筛保留候选数溢出",
                                    )
                                )
                            })?;
                        let mut coarse_matches = vec![0; batch_candidate_count];
                        for (index, placement_match) in
                            coarse_indexes.into_iter().zip(compact_matches)
                        {
                            coarse_matches[index] = placement_match;
                        }
                        gpu_timings.coarse_filter += coarse_started.elapsed();

                        let refinement_started = Instant::now();
                        let (survivors, rejected_chunks) = partition_candidates(
                            prepared_chunks,
                            &coarse_matches,
                            active_workers,
                            tr("GPU coarse filter", "GPU 粗筛"),
                        )?;
                        let refinement_job = Arc::new(CandidateJob::new(survivors, active_workers));
                        for (worker, sender) in task_senders.iter().take(active_workers).enumerate()
                        {
                            sender
                                .send(WorkerCommand::RefineSpawn(Arc::clone(&refinement_job)))
                                .with_context(|| {
                                    if is_zh() {
                                        format!(
                                            "无法向搜索工作线程 {} 派发出生点细化任务",
                                            worker + 1
                                        )
                                    } else {
                                        format!(
                                            "failed to dispatch spawn refinement job to worker {}",
                                            worker + 1
                                        )
                                    }
                                })?;
                        }

                        prepared_chunks = Vec::with_capacity(active_workers);
                        for (worker, receiver) in
                            reply_receivers.iter().take(active_workers).enumerate()
                        {
                            let prepared = match receiver.recv().with_context(|| {
                                if is_zh() {
                                    format!("搜索工作线程 {} 在细化出生点时意外断开", worker + 1)
                                } else {
                                    format!(
                                        "search worker {} disconnected while refining spawn",
                                        worker + 1
                                    )
                                }
                            })? {
                                WorkerReply::Prepared(result) => result?,
                                WorkerReply::Ready(_) | WorkerReply::Complete(_) => {
                                    bail!(
                                        "{}",
                                        tr(
                                            "search worker returned invalid spawn refinement message",
                                            "搜索工作线程返回了无效的出生点细化消息",
                                        )
                                    )
                                }
                            };
                            prepared_chunks.push(prepared);
                        }
                        merge_rejected_candidates(&mut prepared_chunks, rejected_chunks);
                        gpu_timings.spawn_refinement += refinement_started.elapsed();
                        true
                    } else {
                        false
                    };

                    for candidates in &mut prepared_chunks {
                        candidates.sort_unstable_by_key(|candidate| candidate.index);
                    }
                    let exact_started = Instant::now();
                    let matches = if coarse_filtered || pre_spawn_filtered {
                        filter_exact_survivors(
                            &mut accelerator,
                            &prepared_chunks,
                            batch_candidate_count,
                        )?
                    } else {
                        let gpu_candidates = prepared_chunks
                            .iter()
                            .flatten()
                            .map(|candidate| candidate.gpu_candidate(preparation))
                            .collect::<Result<Vec<_>>>()?;
                        let matches = if needs_spawn {
                            accelerator.filter(&gpu_candidates)?
                        } else {
                            // All predicates are independent, so this is also the final mask.
                            accelerator.filter_pre_spawn(&gpu_candidates)?
                        };
                        if matches.len() != gpu_candidates.len() {
                            bail!(
                                "{}",
                                tr(
                                    "GPU prefilter result count mismatches candidate count",
                                    "GPU 预筛选结果数量与候选种子数量不一致",
                                )
                            );
                        }
                        matches
                    };
                    if needs_spawn {
                        gpu_timings.exact_filter += exact_started.elapsed();
                    } else {
                        gpu_pre_spawn_candidates += matches.len() as u128;
                        gpu_pre_spawn_survivors +=
                            matches.iter().map(|value| u128::from(*value)).sum::<u128>();
                        gpu_timings.pre_spawn_filter += exact_started.elapsed();
                    }
                    gpu_candidates_checked = gpu_candidates_checked
                        .checked_add(batch_candidate_count as u128)
                        .ok_or_else(|| {
                            anyhow!(
                                "{}",
                                tr(
                                    "GPU checked candidate count overflow",
                                    "GPU 已检查候选数溢出"
                                )
                            )
                        })?;
                    gpu_survivors = gpu_survivors
                        .checked_add(matches.iter().map(|value| u128::from(*value)).sum())
                        .ok_or_else(|| {
                            anyhow!(
                                "{}",
                                tr(
                                    "GPU survivor candidate count overflow",
                                    "GPU 保留候选数溢出"
                                )
                            )
                        })?;

                    let mut match_offset = 0;
                    let validation_started = Instant::now();
                    for (worker, (sender, candidates)) in task_senders
                        .iter()
                        .zip(prepared_chunks)
                        .take(active_workers)
                        .enumerate()
                    {
                        let match_end = match_offset + candidates.len();
                        sender
                            .send(WorkerCommand::Evaluate {
                                candidates,
                                matches: matches[match_offset..match_end].to_vec(),
                                result_limit: remaining,
                            })
                            .with_context(|| {
                                if is_zh() {
                                    format!("无法向搜索工作线程 {} 派发精确复核任务", worker + 1)
                                } else {
                                    format!(
                                        "failed to dispatch exact validation job to worker {}",
                                        worker + 1
                                    )
                                }
                            })?;
                        match_offset = match_end;
                    }
                    let mut batch_reports = Vec::new();
                    for (worker, receiver) in
                        reply_receivers.iter().take(active_workers).enumerate()
                    {
                        let result = match receiver.recv().with_context(|| {
                            if is_zh() {
                                format!("搜索工作线程 {} 意外断开", worker + 1)
                            } else {
                                format!("search worker {} disconnected unexpectedly", worker + 1)
                            }
                        })? {
                            WorkerReply::Complete(result) => result?,
                            WorkerReply::Ready(_) | WorkerReply::Prepared(_) => {
                                bail!(
                                    "{}",
                                    tr(
                                        "search worker returned invalid completion message",
                                        "搜索工作线程返回了无效的完成消息",
                                    )
                                )
                            }
                        };
                        checked = checked.checked_add(result.checked).ok_or_else(|| {
                            anyhow!("{}", tr("checked seed count overflow", "已检查种子数溢出"))
                        })?;
                        batch_reports.extend(result.reports);
                    }
                    gpu_timings.cpu_validation += validation_started.elapsed();

                    batch_reports.sort_by_key(|report| report.index);
                    reports.extend(
                        batch_reports
                            .into_iter()
                            .take(remaining)
                            .map(|indexed| indexed.report),
                    );
                } else {
                    for (worker, sender) in task_senders.iter().take(active_workers).enumerate() {
                        let start = cursor + batch_length * worker as u128 / active_workers as u128;
                        let end =
                            cursor + batch_length * (worker + 1) as u128 / active_workers as u128;
                        sender
                            .send(WorkerCommand::Search(WorkItem {
                                start,
                                end,
                                result_limit: remaining,
                            }))
                            .with_context(|| {
                                if is_zh() {
                                    format!("无法向搜索工作线程 {} 派发任务", worker + 1)
                                } else {
                                    format!("failed to dispatch task to worker {}", worker + 1)
                                }
                            })?;
                    }

                    let mut batch_reports = Vec::new();
                    for (worker, receiver) in
                        reply_receivers.iter().take(active_workers).enumerate()
                    {
                        let result = match receiver.recv().with_context(|| {
                            if is_zh() {
                                format!("搜索工作线程 {} 意外断开", worker + 1)
                            } else {
                                format!("search worker {} disconnected unexpectedly", worker + 1)
                            }
                        })? {
                            WorkerReply::Complete(result) => result?,
                            WorkerReply::Ready(_) | WorkerReply::Prepared(_) => {
                                bail!(
                                    "{}",
                                    tr(
                                        "search worker returned invalid completion message",
                                        "搜索工作线程返回了无效的完成消息",
                                    )
                                )
                            }
                        };
                        checked = checked.checked_add(result.checked).ok_or_else(|| {
                            anyhow!("{}", tr("checked seed count overflow", "已检查种子数溢出"))
                        })?;
                        batch_reports.extend(result.reports);
                    }

                    batch_reports.sort_by_key(|report| report.index);
                    reports.extend(
                        batch_reports
                            .into_iter()
                            .take(remaining)
                            .map(|indexed| indexed.report),
                    );
                }
                cursor = batch_end;

                if settings.progress {
                    let rate = checked as f64 / started.elapsed().as_secs_f64().max(0.001);
                    if accelerator.is_gpu() {
                        if gpu_pre_spawn_candidates > 0 {
                            if is_zh() {
                                eprintln!(
                                    "已检查 {checked} 个种子，找到 {} 个，{rate:.0} seeds/s；GPU 出生点前 {gpu_pre_spawn_survivors}/{gpu_pre_spawn_candidates}，粗筛 {gpu_coarse_survivors}/{gpu_coarse_candidates}，最终保留 {gpu_survivors}/{gpu_candidates_checked}",
                                    reports.len()
                                );
                            } else {
                                eprintln!(
                                    "Checked {checked} seeds, found {} matches, {rate:.0} seeds/s; GPU pre-spawn {gpu_pre_spawn_survivors}/{gpu_pre_spawn_candidates}, coarse {gpu_coarse_survivors}/{gpu_coarse_candidates}, retained {gpu_survivors}/{gpu_candidates_checked}",
                                    reports.len()
                                );
                            }
                        } else if gpu_coarse_candidates > 0 {
                            if is_zh() {
                                eprintln!(
                                    "已检查 {checked} 个种子，找到 {} 个，{rate:.0} seeds/s；GPU 粗筛 {gpu_coarse_survivors}/{gpu_coarse_candidates}，最终保留 {gpu_survivors}/{gpu_candidates_checked}",
                                    reports.len()
                                );
                            } else {
                                eprintln!(
                                    "Checked {checked} seeds, found {} matches, {rate:.0} seeds/s; GPU coarse {gpu_coarse_survivors}/{gpu_coarse_candidates}, retained {gpu_survivors}/{gpu_candidates_checked}",
                                    reports.len()
                                );
                            }
                        } else if is_zh() {
                            eprintln!(
                                "已检查 {checked} 个种子，找到 {} 个，{rate:.0} seeds/s；GPU 保留 {gpu_survivors}/{gpu_candidates_checked}",
                                reports.len()
                            );
                        } else {
                            eprintln!(
                                "Checked {checked} seeds, found {} matches, {rate:.0} seeds/s; GPU retained {gpu_survivors}/{gpu_candidates_checked}",
                                reports.len()
                            );
                        }
                    } else if is_zh() {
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
                gpu_candidates: gpu_candidates_checked,
                gpu_survivors,
                gpu_pre_spawn_candidates,
                gpu_pre_spawn_survivors,
                gpu_outer_coarse_candidates: 0,
                gpu_outer_coarse_survivors: 0,
                gpu_coarse_candidates,
                gpu_coarse_survivors,
                gpu_timings: accelerator.is_gpu().then_some(gpu_timings),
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

// Rejected entries still count towards the window. Only survivors have a
// real anchor, so never test the others at (0, 0).
fn filter_exact_survivors(
    accelerator: &mut SearchAccelerator,
    prepared_chunks: &[Vec<PreparedCandidate>],
    candidate_count: usize,
) -> Result<Vec<u8>> {
    let survivor_count = prepared_chunks
        .iter()
        .flatten()
        .filter(|candidate| candidate.spawn.is_some())
        .count();
    let mut survivor_indexes = Vec::with_capacity(survivor_count);
    let mut exact_candidates = Vec::with_capacity(survivor_count);
    for (index, candidate) in prepared_chunks.iter().flatten().enumerate() {
        if candidate.spawn.is_some() {
            survivor_indexes.push(index);
            exact_candidates.push(candidate.gpu_candidate(SpawnPreparation::Exact)?);
        }
    }
    let exact_matches = accelerator.filter(&exact_candidates)?;
    if exact_matches.len() != exact_candidates.len() {
        bail!(
            "{}",
            tr(
                "GPU exact filter result count mismatches survivor count",
                "GPU 精筛结果数量与幸存者数量不一致",
            )
        );
    }
    let mut matches = vec![0; candidate_count];
    for (index, placement_match) in survivor_indexes.into_iter().zip(exact_matches) {
        matches[index] = placement_match;
    }

    Ok(matches)
}

fn prepare_gpu_spawn_pipeline_batch(
    start: u128,
    end: u128,
    mode: SearchMode,
    worker_count: usize,
    accelerator: &mut SearchAccelerator,
) -> Result<GpuSpawnPipelineBatch> {
    let active_workers = min(
        worker_count,
        usize::try_from(end - start).context(tr(
            "GPU pipeline batch length exceeds usize",
            "GPU 流水线批次长度超出 usize",
        ))?,
    );
    let candidate_count = usize::try_from(end - start).context(tr(
        "GPU pipeline batch length exceeds usize",
        "GPU 流水线批次长度超出 usize",
    ))?;
    let mut timings = GpuStageTimings::default();

    let preparation_started = Instant::now();
    let candidates = (start..end)
        .map(|index| {
            Ok(PreparedCandidate {
                index,
                seed: mode.seed_at(index)?,
                estimated_spawn: None,
                gpu_spawn_state: None,
                spawn: None,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    timings.candidate_preparation += preparation_started.elapsed();

    let mut pre_spawn_candidates = 0_u128;
    let mut pre_spawn_survivors = 0_u128;
    let (mut estimation_candidates, pre_spawn_rejected) = if accelerator.has_pre_spawn_stage() {
        let pre_spawn_started = Instant::now();
        let gpu_candidates = candidates
            .iter()
            .map(|candidate| candidate.gpu_candidate(SpawnPreparation::None))
            .collect::<Result<Vec<_>>>()?;
        let matches = accelerator.filter_pre_spawn(&gpu_candidates)?;
        if matches.len() != candidates.len() {
            bail!(
                "{}",
                tr(
                    "GPU pre-spawn filter result count mismatches candidate count",
                    "GPU 出生点前预筛结果数量与候选种子数量不一致",
                )
            );
        }
        pre_spawn_candidates = matches.len() as u128;
        pre_spawn_survivors = matches.iter().map(|value| u128::from(*value)).sum();
        let chunks = ordered_candidate_chunks(candidates, active_workers);
        let partitioned = partition_candidates(
            chunks,
            &matches,
            active_workers,
            tr("GPU pre-spawn filter", "GPU 出生点前预筛"),
        )?;
        timings.pre_spawn_filter += pre_spawn_started.elapsed();
        partitioned
    } else {
        (
            candidates,
            (0..active_workers).map(|_| Vec::new()).collect(),
        )
    };

    if !accelerator.has_outer_coarse_stage() {
        bail!(
            "{}",
            tr(
                "internal error: staged GPU spawn pipeline is missing outer coarse stage",
                "内部错误：GPU 分级出生点流水线缺少外层粗筛计划",
            )
        );
    }

    let outer_estimation_started = Instant::now();
    estimate_candidate_batch_outer_on_gpu(accelerator, &mut estimation_candidates)?;
    timings.spawn_outer_estimation += outer_estimation_started.elapsed();

    let outer_coarse_started = Instant::now();
    let outer_gpu_candidates = estimation_candidates
        .iter()
        .map(|candidate| candidate.gpu_candidate(SpawnPreparation::Estimate))
        .collect::<Result<Vec<_>>>()?;
    let outer_coarse_matches = accelerator.filter_outer_coarse(&outer_gpu_candidates)?;
    if outer_coarse_matches.len() != estimation_candidates.len() {
        bail!(
            "{}",
            tr(
                "GPU outer spawn coarse filter result count mismatches candidate count",
                "GPU 外层出生点粗筛结果数量与候选种子数量不一致",
            )
        );
    }
    let outer_coarse_candidates = outer_coarse_matches.len() as u128;
    let outer_coarse_survivors = outer_coarse_matches
        .iter()
        .map(|value| u128::from(*value))
        .sum();
    let outer_chunks = ordered_candidate_chunks(estimation_candidates, active_workers);
    let (mut detailed_estimation_candidates, outer_rejected) = partition_candidates(
        outer_chunks,
        &outer_coarse_matches,
        active_workers,
        tr("GPU outer spawn coarse filter", "GPU 外层出生点粗筛"),
    )?;
    timings.outer_coarse_filter += outer_coarse_started.elapsed();

    let estimation_started = Instant::now();
    refine_candidate_batch_on_gpu(accelerator, &mut detailed_estimation_candidates)?;
    timings.spawn_estimation += estimation_started.elapsed();

    let coarse_started = Instant::now();
    let coarse_gpu_candidates = detailed_estimation_candidates
        .iter()
        .map(|candidate| candidate.gpu_candidate(SpawnPreparation::Estimate))
        .collect::<Result<Vec<_>>>()?;
    let coarse_matches = accelerator.filter_coarse(&coarse_gpu_candidates)?;
    if coarse_matches.len() != detailed_estimation_candidates.len() {
        bail!(
            "{}",
            tr(
                "GPU coarse filter result count mismatches candidate count",
                "GPU 粗筛结果数量与候选种子数量不一致",
            )
        );
    }
    let coarse_candidates = coarse_matches.len() as u128;
    let coarse_survivors = coarse_matches.iter().map(|value| u128::from(*value)).sum();
    let estimated_chunks = ordered_candidate_chunks(detailed_estimation_candidates, active_workers);
    let (refinement_candidates, mut rejected_chunks) = partition_candidates(
        estimated_chunks,
        &coarse_matches,
        active_workers,
        tr("GPU coarse filter", "GPU 粗筛"),
    )?;
    merge_rejected_candidates(&mut rejected_chunks, outer_rejected);
    merge_rejected_candidates(&mut rejected_chunks, pre_spawn_rejected);
    timings.coarse_filter += coarse_started.elapsed();

    Ok(GpuSpawnPipelineBatch {
        end,
        active_workers,
        candidate_count,
        refinement_candidates,
        rejected_chunks,
        pre_spawn_candidates,
        pre_spawn_survivors,
        outer_coarse_candidates,
        outer_coarse_survivors,
        coarse_candidates,
        coarse_survivors,
        timings,
    })
}

#[allow(clippy::too_many_arguments)]
fn search_gpu_spawn_pipeline(
    settings: &SearchSettings,
    accelerator: &mut SearchAccelerator,
    task_senders: &[mpsc::Sender<WorkerCommand>],
    reply_receivers: &[mpsc::Receiver<WorkerReply>],
    candidate_count: u128,
    worker_count: usize,
    started: Instant,
) -> Result<SearchOutcome> {
    let first_end = min(settings.batch_size as u128, candidate_count);
    let mut current =
        prepare_gpu_spawn_pipeline_batch(0, first_end, settings.mode, worker_count, accelerator)?;
    let mut next_start = current.end;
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
        let refinement_job = Arc::new(CandidateJob::new(
            std::mem::take(&mut current.refinement_candidates),
            current.active_workers,
        ));
        for (worker, sender) in task_senders.iter().take(current.active_workers).enumerate() {
            sender
                .send(WorkerCommand::RefineSpawn(Arc::clone(&refinement_job)))
                .with_context(|| {
                    if is_zh() {
                        format!("无法向搜索工作线程 {} 派发出生点细化任务", worker + 1)
                    } else {
                        format!(
                            "failed to dispatch spawn refinement job to worker {}",
                            worker + 1
                        )
                    }
                })?;
        }

        let prefetched = if next_start < candidate_count {
            let next_end = min(
                next_start.saturating_add(settings.batch_size as u128),
                candidate_count,
            );
            Some(prepare_gpu_spawn_pipeline_batch(
                next_start,
                next_end,
                settings.mode,
                worker_count,
                accelerator,
            )?)
        } else {
            None
        };

        let refinement_wait_started = Instant::now();
        let mut prepared_chunks = Vec::with_capacity(current.active_workers);
        for (worker, receiver) in reply_receivers
            .iter()
            .take(current.active_workers)
            .enumerate()
        {
            let prepared = match receiver.recv().with_context(|| {
                if is_zh() {
                    format!("搜索工作线程 {} 在细化出生点时意外断开", worker + 1)
                } else {
                    format!(
                        "search worker {} disconnected while refining spawn",
                        worker + 1
                    )
                }
            })? {
                WorkerReply::Prepared(result) => result?,
                WorkerReply::Ready(_) | WorkerReply::Complete(_) => {
                    bail!(
                        "{}",
                        tr(
                            "search worker returned invalid spawn refinement message",
                            "搜索工作线程返回了无效的出生点细化消息",
                        )
                    )
                }
            };
            prepared_chunks.push(prepared);
        }
        current.timings.spawn_refinement += refinement_wait_started.elapsed();
        merge_rejected_candidates(&mut prepared_chunks, current.rejected_chunks);
        for candidates in &mut prepared_chunks {
            candidates.sort_unstable_by_key(|candidate| candidate.index);
        }

        let exact_started = Instant::now();
        let matches =
            filter_exact_survivors(accelerator, &prepared_chunks, current.candidate_count)?;
        current.timings.exact_filter += exact_started.elapsed();

        let remaining = settings.results - reports.len();
        let validation_started = Instant::now();
        let mut match_offset = 0;
        for (worker, (sender, candidates)) in task_senders
            .iter()
            .zip(prepared_chunks)
            .take(current.active_workers)
            .enumerate()
        {
            let match_end = match_offset + candidates.len();
            sender
                .send(WorkerCommand::Evaluate {
                    candidates,
                    matches: matches[match_offset..match_end].to_vec(),
                    result_limit: remaining,
                })
                .with_context(|| {
                    if is_zh() {
                        format!("无法向搜索工作线程 {} 派发精确复核任务", worker + 1)
                    } else {
                        format!(
                            "failed to dispatch exact validation job to worker {}",
                            worker + 1
                        )
                    }
                })?;
            match_offset = match_end;
        }
        let mut batch_reports = Vec::new();
        for (worker, receiver) in reply_receivers
            .iter()
            .take(current.active_workers)
            .enumerate()
        {
            let result = match receiver.recv().with_context(|| {
                if is_zh() {
                    format!("搜索工作线程 {} 意外断开", worker + 1)
                } else {
                    format!("search worker {} disconnected unexpectedly", worker + 1)
                }
            })? {
                WorkerReply::Complete(result) => result?,
                WorkerReply::Ready(_) | WorkerReply::Prepared(_) => {
                    bail!(
                        "{}",
                        tr(
                            "search worker returned invalid completion message",
                            "搜索工作线程返回了无效的完成消息",
                        )
                    )
                }
            };
            checked = checked.checked_add(result.checked).ok_or_else(|| {
                anyhow!("{}", tr("checked seed count overflow", "已检查种子数溢出"))
            })?;
            batch_reports.extend(result.reports);
        }
        current.timings.cpu_validation += validation_started.elapsed();

        batch_reports.sort_by_key(|report| report.index);
        reports.extend(
            batch_reports
                .into_iter()
                .take(remaining)
                .map(|indexed| indexed.report),
        );
        gpu_candidates_checked = gpu_candidates_checked
            .checked_add(current.candidate_count as u128)
            .ok_or_else(|| {
                anyhow!(
                    "{}",
                    tr(
                        "GPU checked candidate count overflow",
                        "GPU 已检查候选数溢出"
                    )
                )
            })?;
        gpu_survivors = gpu_survivors
            .checked_add(matches.iter().map(|value| u128::from(*value)).sum())
            .ok_or_else(|| {
                anyhow!(
                    "{}",
                    tr(
                        "GPU survivor candidate count overflow",
                        "GPU 保留候选数溢出"
                    )
                )
            })?;
        gpu_pre_spawn_candidates = gpu_pre_spawn_candidates
            .checked_add(current.pre_spawn_candidates)
            .ok_or_else(|| {
                anyhow!(
                    "{}",
                    tr(
                        "GPU pre-spawn filter candidate count overflow",
                        "GPU 出生点前预筛候选数溢出",
                    )
                )
            })?;
        gpu_pre_spawn_survivors = gpu_pre_spawn_survivors
            .checked_add(current.pre_spawn_survivors)
            .ok_or_else(|| {
                anyhow!(
                    "{}",
                    tr(
                        "GPU pre-spawn filter survivor count overflow",
                        "GPU 出生点前预筛保留候选数溢出",
                    )
                )
            })?;
        gpu_outer_coarse_candidates = gpu_outer_coarse_candidates
            .checked_add(current.outer_coarse_candidates)
            .ok_or_else(|| {
                anyhow!(
                    "{}",
                    tr(
                        "GPU outer spawn coarse filter candidate count overflow",
                        "GPU 外层出生点粗筛候选数溢出",
                    )
                )
            })?;
        gpu_outer_coarse_survivors = gpu_outer_coarse_survivors
            .checked_add(current.outer_coarse_survivors)
            .ok_or_else(|| {
                anyhow!(
                    "{}",
                    tr(
                        "GPU outer spawn coarse filter survivor count overflow",
                        "GPU 外层出生点粗筛保留候选数溢出",
                    )
                )
            })?;
        gpu_coarse_candidates = gpu_coarse_candidates
            .checked_add(current.coarse_candidates)
            .ok_or_else(|| {
                anyhow!(
                    "{}",
                    tr(
                        "GPU coarse filter candidate count overflow",
                        "GPU 粗筛候选数溢出"
                    )
                )
            })?;
        gpu_coarse_survivors = gpu_coarse_survivors
            .checked_add(current.coarse_survivors)
            .ok_or_else(|| {
                anyhow!(
                    "{}",
                    tr(
                        "GPU coarse filter survivor count overflow",
                        "GPU 粗筛保留候选数溢出",
                    )
                )
            })?;
        gpu_timings.accumulate(current.timings);
        if settings.progress {
            let rate = checked as f64 / started.elapsed().as_secs_f64().max(0.001);
            if gpu_pre_spawn_candidates > 0 {
                if is_zh() {
                    eprintln!(
                        "已检查 {checked} 个种子，找到 {} 个，{rate:.0} seeds/s；GPU 出生点前 {gpu_pre_spawn_survivors}/{gpu_pre_spawn_candidates}，外层粗筛 {gpu_outer_coarse_survivors}/{gpu_outer_coarse_candidates}，精估粗筛 {gpu_coarse_survivors}/{gpu_coarse_candidates}，最终保留 {gpu_survivors}/{gpu_candidates_checked}",
                        reports.len()
                    );
                } else {
                    eprintln!(
                        "Checked {checked} seeds, found {} matches, {rate:.0} seeds/s; GPU pre-spawn {gpu_pre_spawn_survivors}/{gpu_pre_spawn_candidates}, outer coarse {gpu_outer_coarse_survivors}/{gpu_outer_coarse_candidates}, coarse {gpu_coarse_survivors}/{gpu_coarse_candidates}, retained {gpu_survivors}/{gpu_candidates_checked}",
                        reports.len()
                    );
                }
            } else if is_zh() {
                eprintln!(
                    "已检查 {checked} 个种子，找到 {} 个，{rate:.0} seeds/s；GPU 外层粗筛 {gpu_outer_coarse_survivors}/{gpu_outer_coarse_candidates}，精估粗筛 {gpu_coarse_survivors}/{gpu_coarse_candidates}，最终保留 {gpu_survivors}/{gpu_candidates_checked}",
                    reports.len()
                );
            } else {
                eprintln!(
                    "Checked {checked} seeds, found {} matches, {rate:.0} seeds/s; GPU outer coarse {gpu_outer_coarse_survivors}/{gpu_outer_coarse_candidates}, coarse {gpu_coarse_survivors}/{gpu_coarse_candidates}, retained {gpu_survivors}/{gpu_candidates_checked}",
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
        next_start = next.end;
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
    work: WorkItem,
    mode: SearchMode,
    filter: &CompiledFilter,
    prefilter: Option<&GpuPlan>,
    native: &mut NativeContext,
) -> Result<WorkResult> {
    let mut reports = Vec::new();
    let mut checked = 0_u128;
    for index in work.start..work.end {
        let seed = mode.seed_at(index)?;
        checked += 1;
        if prefilter.is_some_and(|plan| !plan.cpu_pre_spawn_matches(seed)) {
            continue;
        }
        native.set_seed(seed);
        let mut evaluation = Evaluation::new(native);
        let matched = evaluation.evaluate(&filter.search_root, false)?.matched;
        if matched {
            reports.push(IndexedReport {
                index,
                report: evaluation.report(seed, filter)?,
            });
            if reports.len() >= work.result_limit {
                break;
            }
        }
    }
    Ok(WorkResult { reports, checked })
}

fn prepare_index_range(
    start: u128,
    end: u128,
    mode: SearchMode,
    preparation: SpawnPreparation,
    native: &mut NativeContext,
) -> Result<Vec<PreparedCandidate>> {
    let capacity = usize::try_from(end - start).context(tr(
        "GPU prepare batch length exceeds usize",
        "GPU 准备批次长度超出 usize",
    ))?;
    let mut candidates = Vec::with_capacity(capacity);
    for index in start..end {
        let seed = mode.seed_at(index)?;
        let (estimated_spawn, spawn) = match preparation {
            SpawnPreparation::None => (None, None),
            SpawnPreparation::Estimate => {
                native.set_seed(seed);
                (Some(native.estimated_spawn()?), None)
            }
            SpawnPreparation::Exact => {
                native.set_seed(seed);
                (None, Some(native.spawn_anchor(None)?))
            }
        };
        candidates.push(PreparedCandidate {
            index,
            seed,
            estimated_spawn,
            gpu_spawn_state: None,
            spawn,
        });
    }
    Ok(candidates)
}

fn prepare_shared_job(
    job: &PrepareJob,
    mode: SearchMode,
    native: &mut NativeContext,
) -> Result<Vec<PreparedCandidate>> {
    let mut prepared = Vec::new();
    while let Some((start, end)) = job.take_range()? {
        prepared.extend(prepare_index_range(
            start,
            end,
            mode,
            job.preparation,
            native,
        )?);
    }
    Ok(prepared)
}

fn refine_candidate_job(
    job: &CandidateJob,
    native: &mut NativeContext,
) -> Result<Vec<PreparedCandidate>> {
    let mut refined = Vec::new();
    while let Some(mut candidates) = job.take_chunk()? {
        for candidate in &mut candidates {
            native.set_seed(candidate.seed);
            let estimate = candidate.estimated_spawn.ok_or_else(|| {
                anyhow!(
                    "{}",
                    tr(
                        "GPU coarse filter survivor missing estimated spawn",
                        "GPU 粗筛幸存者缺少估算出生点",
                    )
                )
            })?;
            candidate.spawn = Some(native.spawn_anchor(Some(estimate))?);
        }
        refined.extend(candidates);
    }
    Ok(refined)
}

fn prepare_spawn_job(
    job: &CandidateJob,
    preparation: SpawnPreparation,
    native: &mut NativeContext,
) -> Result<Vec<PreparedCandidate>> {
    let mut estimated = Vec::new();
    while let Some(mut candidates) = job.take_chunk()? {
        for candidate in &mut candidates {
            native.set_seed(candidate.seed);
            match preparation {
                SpawnPreparation::Estimate => {
                    candidate.estimated_spawn = Some(native.estimated_spawn()?)
                }
                SpawnPreparation::Exact => candidate.spawn = Some(native.spawn_anchor(None)?),
                SpawnPreparation::None => unreachable!("spawn job requires an anchor"),
            }
        }
        estimated.extend(candidates);
    }
    Ok(estimated)
}

fn estimate_candidate_batch_on_gpu(
    accelerator: &mut SearchAccelerator,
    candidates: &mut [PreparedCandidate],
) -> Result<()> {
    let gpu_candidates = candidates
        .iter()
        .map(|candidate| candidate.gpu_candidate(SpawnPreparation::None))
        .collect::<Result<Vec<_>>>()?;
    let estimates = accelerator.estimate_spawns(&gpu_candidates)?;
    apply_gpu_spawn_estimates(
        candidates,
        estimates,
        tr("GPU spawn estimation", "GPU 出生点估算"),
    )
}

fn estimate_candidate_batch_outer_on_gpu(
    accelerator: &mut SearchAccelerator,
    candidates: &mut [PreparedCandidate],
) -> Result<()> {
    let gpu_candidates = candidates
        .iter()
        .map(|candidate| candidate.gpu_candidate(SpawnPreparation::None))
        .collect::<Result<Vec<_>>>()?;
    let estimates = accelerator.estimate_spawn_outer(&gpu_candidates)?;
    apply_gpu_spawn_estimates(
        candidates,
        estimates,
        tr("GPU outer spawn estimation", "GPU 外层出生点估算"),
    )?;
    for (index, candidate) in candidates.iter_mut().enumerate() {
        candidate.gpu_spawn_state = Some(u32::try_from(index).context(tr(
            "GPU outer spawn state index exceeds u32",
            "GPU 外层出生点状态索引超出 u32",
        ))?);
    }
    Ok(())
}

fn refine_candidate_batch_on_gpu(
    accelerator: &mut SearchAccelerator,
    candidates: &mut [PreparedCandidate],
) -> Result<()> {
    let gpu_candidates = candidates
        .iter()
        .map(|candidate| candidate.gpu_candidate(SpawnPreparation::Estimate))
        .collect::<Result<Vec<_>>>()?;
    let state_indices = candidates
        .iter()
        .map(|candidate| {
            candidate.gpu_spawn_state.ok_or_else(|| {
                anyhow!(
                    "{}",
                    tr(
                        "GPU inner spawn candidate missing cached state index",
                        "GPU 内层出生点候选缺少缓存状态索引",
                    )
                )
            })
        })
        .collect::<Result<Vec<_>>>()?;
    let estimates = accelerator.refine_spawn_estimates(&gpu_candidates, &state_indices)?;
    apply_gpu_spawn_estimates(
        candidates,
        estimates,
        tr("GPU inner spawn refinement", "GPU 内层出生点细化"),
    )
}

fn apply_gpu_spawn_estimates(
    candidates: &mut [PreparedCandidate],
    estimates: Vec<GpuCandidate>,
    stage: &str,
) -> Result<()> {
    if estimates.len() != candidates.len() {
        if is_zh() {
            bail!("{stage}结果数量与候选种子数量不一致");
        } else {
            bail!("{stage} result count mismatches candidate seed count");
        }
    }
    for (candidate, estimate) in candidates.iter_mut().zip(estimates) {
        if estimate.seed != candidate.seed as u64 {
            if is_zh() {
                bail!("{stage}结果与候选种子顺序不一致");
            } else {
                bail!("{stage} result order mismatches candidate seeds");
            }
        }
        candidate.estimated_spawn = Some(Position {
            x: estimate.spawn_x,
            y: None,
            z: estimate.spawn_z,
        });
    }
    Ok(())
}

fn distribute_candidates(
    candidates: Vec<PreparedCandidate>,
    worker_count: usize,
) -> Vec<Vec<PreparedCandidate>> {
    debug_assert!(worker_count > 0);
    let mut chunks = (0..worker_count).map(|_| Vec::new()).collect::<Vec<_>>();
    for (index, candidate) in candidates.into_iter().enumerate() {
        chunks[index % worker_count].push(candidate);
    }
    chunks
}

fn ordered_candidate_chunks(
    candidates: Vec<PreparedCandidate>,
    worker_count: usize,
) -> Vec<Vec<PreparedCandidate>> {
    debug_assert!(worker_count > 0);
    let mut chunks = (0..worker_count).map(|_| Vec::new()).collect::<Vec<_>>();
    chunks[0] = candidates;
    chunks
}

fn partition_candidates(
    chunks: Vec<Vec<PreparedCandidate>>,
    matches: &[u8],
    worker_count: usize,
    stage: &str,
) -> Result<(Vec<PreparedCandidate>, Vec<Vec<PreparedCandidate>>)> {
    let candidate_count = chunks.iter().map(Vec::len).sum::<usize>();
    if candidate_count != matches.len() {
        if is_zh() {
            bail!("{stage}批次的候选数与掩码长度不一致");
        } else {
            bail!("{stage} batch candidate count mismatches mask length");
        }
    }
    let mut survivors = Vec::with_capacity(matches.iter().filter(|value| **value == 1).count());
    let mut rejected = (0..worker_count).map(|_| Vec::new()).collect::<Vec<_>>();
    let mut rejected_index = 0;
    for (candidate, placement_match) in chunks.into_iter().flatten().zip(matches) {
        match placement_match {
            0 => {
                rejected[rejected_index % worker_count].push(candidate);
                rejected_index += 1;
            }
            1 => survivors.push(candidate),
            value => {
                if is_zh() {
                    bail!("{stage}返回了无效布尔值 {value}");
                } else {
                    bail!("{stage} returned invalid boolean value {value}");
                }
            }
        }
    }
    Ok((survivors, rejected))
}

fn merge_rejected_candidates(
    processed: &mut [Vec<PreparedCandidate>],
    mut rejected: Vec<Vec<PreparedCandidate>>,
) {
    debug_assert_eq!(processed.len(), rejected.len());
    for (processed, rejected) in processed.iter_mut().zip(&mut rejected) {
        processed.append(rejected);
    }
}

fn evaluate_prepared_range(
    candidates: Vec<PreparedCandidate>,
    matches: Vec<u8>,
    result_limit: usize,
    filter: &CompiledFilter,
    native: &mut NativeContext,
) -> Result<WorkResult> {
    if candidates.len() != matches.len() {
        bail!(
            "{}",
            tr(
                "GPU exact validation batch candidate count mismatches mask length",
                "GPU 精确复核批次的候选数与掩码长度不一致",
            )
        );
    }
    let mut reports = Vec::new();
    let mut checked = 0_u128;
    for (candidate, placement_match) in candidates.into_iter().zip(matches) {
        checked += 1;
        if placement_match == 0 {
            continue;
        }
        if placement_match != 1 {
            if is_zh() {
                bail!("GPU 预筛选返回了无效布尔值 {placement_match}");
            } else {
                bail!("GPU prefilter returned invalid boolean value {placement_match}");
            }
        }
        native.set_seed(candidate.seed);
        if let Some(anchor) = candidate.spawn {
            native.set_spawn_anchor(anchor);
        }
        let mut evaluation = Evaluation::new(native);
        let matched = evaluation.evaluate(&filter.search_root, false)?.matched;
        if matched {
            reports.push(IndexedReport {
                index: candidate.index,
                report: evaluation.report(candidate.seed, filter)?,
            });
            if reports.len() >= result_limit {
                break;
            }
        }
    }
    Ok(WorkResult { reports, checked })
}

impl<'a> Evaluation<'a> {
    fn new(native: &'a mut NativeContext) -> Self {
        Self {
            native,
            spawn: None,
            end_gateway: None,
            stronghold_portals: Vec::new(),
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
                let ids: Vec<i32> = targets.iter().map(|target| target.id).collect();
                let scan = self.native.find_biomes(
                    *dimension, &ids, anchor_x, anchor_z, *radius, *y_min, *y_max, limit, collect,
                )?;
                let matched = count_matches(scan.found, *min_count, *max_count);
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
                    let scan = self.native.find_structure(
                        target.id,
                        anchor_x,
                        anchor_z,
                        *radius,
                        limit - found,
                        collect,
                    )?;
                    found = found.checked_add(scan.found).ok_or_else(|| {
                        anyhow!("{}", tr("structure count overflow", "结构计数溢出"))
                    })?;
                    lower_bound |= scan.limit_reached;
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
                let scan = self.native.find_structure_pieces(
                    parent.id, selectors, anchor_x, anchor_z, *radius, limit, collect,
                )?;
                let matched = count_matches(scan.found, *min_count, *max_count);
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
        AcceleratorKind, CandidateJob, FULL_SEED_SPACE, PrepareJob, PreparedCandidate, SearchMode,
        SearchSettings, SpawnPreparation, count_matches, ordered_candidate_chunks,
        partition_candidates, scan_limit,
    };
    use crate::domain::Position;

    #[test]
    fn gpu_candidates_require_the_requested_spawn_precision() {
        let mut candidate = PreparedCandidate {
            index: 0,
            seed: -1,
            estimated_spawn: Some(Position {
                x: 24,
                y: None,
                z: -40,
            }),
            gpu_spawn_state: None,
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
    fn ordered_chunks_keep_gpu_masks_attached_to_their_candidates() {
        let candidates = (0_u128..12)
            .map(|index| PreparedCandidate {
                index,
                seed: index as i64,
                estimated_spawn: None,
                gpu_spawn_state: None,
                spawn: None,
            })
            .collect::<Vec<_>>();
        let matches = [0, 1, 0, 1, 1, 0, 0, 1, 0, 0, 1, 0];
        let chunks = ordered_candidate_chunks(candidates, 4);
        let (survivors, rejected) =
            partition_candidates(chunks, &matches, 4, "测试掩码").expect("掩码应可分区");
        assert_eq!(
            survivors
                .iter()
                .map(|candidate| candidate.index)
                .collect::<Vec<_>>(),
            [1, 3, 4, 7, 10]
        );
        let mut rejected_indexes = rejected
            .into_iter()
            .flatten()
            .map(|candidate| candidate.index)
            .collect::<Vec<_>>();
        rejected_indexes.sort_unstable();
        assert_eq!(rejected_indexes, [0, 2, 5, 6, 8, 9, 11]);
    }

    #[test]
    fn mixed_anchors_match_unfiltered_reports_across_legacy_batches() {
        use crate::accelerator::SearchAccelerator;
        use crate::config::CompiledFilter;
        use crate::native::Version;

        for name in ["1.7.10", "1.8.9", "1.12.2", "1.16.5"] {
            let version = Version::resolve(name).unwrap();
            let specs = serde_json::from_str(
                r#"[
                {"type":"structure_near","any_of":["village"],"radius":768},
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
                let settings = SearchSettings {
                    mode: SearchMode::Sequential {
                        start: -32,
                        end: 32,
                    },
                    results: 64,
                    threads: 3,
                    batch_size: 11,
                    accelerator,
                    gpu_device: None,
                    progress: false,
                };
                let backend = SearchAccelerator::prepare(accelerator, None, &filter).unwrap();
                let gpu = backend.is_gpu();
                let result = super::search(Arc::clone(&filter), &settings, backend).unwrap();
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
        let prepare_job = Arc::new(
            PrepareJob::new(17, 10_017, 12, SpawnPreparation::None).expect("准备任务应可创建"),
        );
        let ranges = std::thread::scope(|scope| {
            let handles = (0..12)
                .map(|_| {
                    let job = Arc::clone(&prepare_job);
                    scope.spawn(move || {
                        let mut ranges = Vec::new();
                        while let Some(range) = job.take_range().expect("应可领取准备分片")
                        {
                            ranges.push(range);
                        }
                        ranges
                    })
                })
                .collect::<Vec<_>>();
            handles
                .into_iter()
                .flat_map(|handle| handle.join().expect("准备工作线程不应崩溃"))
                .collect::<Vec<_>>()
        });
        let mut indexes = ranges
            .into_iter()
            .flat_map(|(start, end)| start..end)
            .collect::<Vec<_>>();
        indexes.sort_unstable();
        assert_eq!(indexes, (17..10_017).collect::<Vec<_>>());

        let candidates = (0..10_000_u128)
            .map(|index| PreparedCandidate {
                index,
                seed: index as i64,
                estimated_spawn: None,
                gpu_spawn_state: None,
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
                        while let Some(chunk) = job.take_chunk().expect("应可领取出生点分片")
                        {
                            indexes.extend(chunk.into_iter().map(|candidate| candidate.index));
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
}
