use std::num::NonZeroU32;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;

use crate::accelerator::SearchAccelerator;
use crate::config::CompiledFilter;
use crate::engine::{SearchMode, SearchOutcome, SearchSettings, default_thread_count, search};
use crate::output;

const TRIAL: Duration = Duration::from_millis(150);
const TUNING_BUDGET: Duration = Duration::from_secs(3);
const GPU_BATCHES: [usize; 6] = [4096, 8192, 16384, 32768, 65536, 131072];
const GPU_BUDGETS_MB: [u32; 4] = [128, 512, 1024, 2048];

// Use the opposite end of the sequential space, or the preceding indices of
// the random permutation. Even a full-domain search owns a separate cursor.
fn window(mode: SearchMode, count: u64) -> SearchMode {
    match mode {
        SearchMode::Sequential { start, .. } => {
            let first = i128::from(i64::MIN);
            let last = i128::from(i64::MAX) + 1;
            let len = i128::from(count);
            let start = if start >= first + len {
                first
            } else {
                last - len
            };
            SearchMode::Sequential {
                start,
                end: start + len,
            }
        }
        SearchMode::Random { random_seed, .. } => SearchMode::Random {
            random_seed: random_seed.wrapping_sub(count),
            max_attempts: count.into(),
        },
    }
}

fn probe(
    filter: &Arc<CompiledFilter>,
    settings: &SearchSettings,
    accelerator: &mut SearchAccelerator,
    count: u64,
    duration: Duration,
) -> Result<SearchOutcome> {
    let probe = SearchSettings {
        mode: window(settings.mode, count),
        results: 10_000_000,
        progress: false,
        probe_duration: Some(duration),
        ..settings.clone()
    };
    search(Arc::clone(filter), &probe, accelerator)
}

fn throughput(outcome: &SearchOutcome) -> f64 {
    outcome.checked as f64 / outcome.elapsed.as_secs_f64().max(1e-9)
}

pub fn warmup(
    filter: &Arc<CompiledFilter>,
    settings: &SearchSettings,
    accelerator: &mut SearchAccelerator,
    seeds: Option<NonZeroU32>,
) -> Result<f64> {
    let count = seeds.map_or_else(
        || settings.threads.saturating_mul(8).clamp(32, 512) as u64,
        |n| n.get().into(),
    );
    let mut warmup = settings.clone();
    let duration = if seeds.is_some() {
        Duration::MAX
    } else {
        warmup.batch_size = warmup.batch_size.min(settings.threads);
        TRIAL
    };
    let outcome = probe(filter, &warmup, accelerator, count, duration)?;
    output::write_warmup(&outcome);
    Ok(throughput(&outcome))
}

pub fn measure(
    filter: &Arc<CompiledFilter>,
    settings: &SearchSettings,
    accelerator: &mut SearchAccelerator,
    duration: Duration,
    rate: f64,
) -> Result<SearchOutcome> {
    // Only CPU trials may use a partial batch. An estimate based on a tiny
    // warmup can be orders of magnitude below sustained GPU throughput.
    let capacity = (rate * duration.as_secs_f64() * 2.0).ceil() as usize;
    let count = if accelerator.is_gpu() {
        (u32::MAX as u64).max((settings.batch_size as u64).saturating_mul(2))
    } else if settings.batch_size > capacity {
        capacity.max(1) as u64
    } else {
        u32::MAX.into()
    };
    probe(filter, settings, accelerator, count, duration)
}

fn batch_limit(gpu: bool) -> usize {
    if gpu {
        GPU_BATCHES[GPU_BATCHES.len() - 1]
    } else {
        16_384
    }
}

fn batch_sizes(gpu: bool, rate: f64, current: usize) -> Vec<usize> {
    if gpu {
        let mut sizes = GPU_BATCHES.to_vec();
        if current < batch_limit(true) && !sizes.contains(&current) {
            sizes.push(current);
        }
        return sizes;
    }
    let largest = ((rate * TRIAL.as_secs_f64() / 2.0) as usize)
        .clamp(2, batch_limit(gpu))
        .next_power_of_two();
    let mut sizes = vec![
        largest.div_ceil(4),
        largest.div_ceil(2),
        largest,
        current.min(largest.saturating_mul(2)).min(batch_limit(gpu)),
    ];
    sizes.sort_unstable();
    sizes.dedup();
    sizes
}

fn budgets(cache_bytes: Option<usize>, limit: Option<NonZeroU32>) -> Vec<Option<NonZeroU32>> {
    let mut limits = vec![limit];
    if let Some(bytes) = cache_bytes {
        // Once the entire cache fits, larger caps allocate the same buffers.
        // Keep the original allowance (including None) as that trial.
        for mb in GPU_BUDGETS_MB {
            if limit.is_none_or(|cap| mb < cap.get()) && ((mb as usize) << 20) <= bytes {
                limits.push(NonZeroU32::new(mb));
            }
        }
    }
    limits
}

pub fn tune(
    filter: &Arc<CompiledFilter>,
    settings: &mut SearchSettings,
    mut warmup: SearchAccelerator,
    warmup_rate: f64,
) -> Result<SearchAccelerator> {
    let started = Instant::now();
    let stride = warmup.gpu_cache_stride();
    let gpu = warmup.is_gpu();
    let adaptive = warmup.has_independent_stages();
    let available = default_thread_count();
    // Tiny warmup batches disproportionately measure thread creation and
    // kernel launch latency. Calibrate with sustained work on the warm device.
    let mut best = settings.clone();
    best.threads = available;
    let capacity = if gpu {
        settings
            .mode
            .candidate_count()
            .min(batch_limit(true) as u128) as usize
    } else {
        (warmup_rate * TRIAL.as_secs_f64()).ceil() as usize
    };
    best.batch_size = best.batch_size.min(capacity.clamp(1, batch_limit(gpu)));
    let rate = throughput(&measure(filter, &best, &mut warmup, TRIAL, warmup_rate)?);
    drop(warmup);

    let mut best_rate = rate;
    let mut trials = 1;
    let mut try_config = |mut candidate: SearchSettings, best: &mut SearchSettings| -> Result<()> {
        if !gpu && started.elapsed() >= TUNING_BUDGET {
            return Ok(());
        }
        let mut accelerator = match candidate.prepare(filter) {
            Ok(accelerator) => accelerator,
            // A reduced budget might not even fit this filter's tables.
            Err(_) if candidate.gpu_memory_limit_mb != settings.gpu_memory_limit_mb => {
                return Ok(());
            }
            Err(error) => return Err(error),
        };
        if accelerator.is_gpu() != gpu
            || (candidate.threads == best.threads
                && candidate.batch_size == best.batch_size
                && candidate.gpu_memory_limit_mb == best.gpu_memory_limit_mb)
        {
            return Ok(());
        }
        let outcome = measure(filter, &candidate, &mut accelerator, TRIAL, rate)?;
        trials += 1;
        let speed = throughput(&outcome);
        if speed > best_rate {
            best_rate = speed;
            *best = candidate;
        }
        Ok(())
    };

    let mut threads = vec![
        available,
        available.div_ceil(2),
        available * 3 / 4,
        settings.threads.min(available),
    ];
    threads.sort_unstable();
    threads.dedup();
    let mut sizes = batch_sizes(gpu, rate, best.batch_size);
    if adaptive {
        // Also try a window small enough for several feedback updates in
        // one trial. The formal search starts with fresh statistics.
        let feedback_batch = ((rate * TRIAL.as_secs_f64() / 4.0) as usize)
            .clamp(available, available.max(GPU_BATCHES[0]))
            .min(capacity);
        if !sizes.contains(&feedback_batch) {
            sizes.insert(0, feedback_batch);
        }
    }
    for threads in threads.into_iter().rev().filter(|&n| n > 0) {
        if !gpu && threads != available {
            try_config(
                SearchSettings {
                    threads,
                    ..best.clone()
                },
                &mut best,
            )?;
            continue;
        }
        for &batch_size in &sizes {
            if gpu && batch_size > capacity {
                continue;
            }
            for gpu_memory_limit_mb in budgets(
                stride.map(|bytes| bytes.saturating_mul(batch_size)),
                settings.gpu_memory_limit_mb,
            ) {
                let candidate = SearchSettings {
                    threads,
                    batch_size,
                    gpu_memory_limit_mb,
                    ..settings.clone()
                };
                try_config(candidate, &mut best)?;
            }
        }
    }
    *settings = best;
    let accelerator = settings.prepare(filter)?;
    output::write_tuning(settings, trials, best_rate);
    Ok(accelerator)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{accelerator::AcceleratorKind, native::Version};

    #[test]
    fn probes_ignore_the_template_result_limit_and_keep_the_formal_settings() {
        let filter = Arc::new(CompiledFilter::compile(Version::default(), vec![]).unwrap());
        let mut settings = SearchSettings {
            mode: SearchMode::Sequential { start: 0, end: 10 },
            results: 5,
            threads: 1,
            batch_size: 8,
            accelerator: AcceleratorKind::Cpu,
            gpu_device: None,
            gpu_memory_limit_mb: None,
            progress: false,
            probe_duration: None,
        };
        let mut cpu = settings.prepare(&filter).unwrap();
        let outcome = probe(&filter, &settings, &mut cpu, 32, Duration::MAX).unwrap();
        assert_eq!(outcome.checked, 32);
        assert_eq!(outcome.requested_results, 10_000_000);
        assert!(outcome.reports.is_empty());
        assert_eq!(settings.results, 5);
        assert_eq!(settings.mode.candidate_count(), 10);
    }

    #[test]
    fn probe_windows_do_not_advance_the_formal_traversal() {
        for start in [i128::from(i64::MIN), 0, i128::from(i64::MAX)] {
            let mode = SearchMode::Sequential {
                start,
                end: start + 1,
            };
            let SearchMode::Sequential { start: first, end } = window(mode, 100) else {
                panic!()
            };
            assert!(first > start || end <= start);
            assert_eq!(end - first, 100);
        }
        let mode = SearchMode::Random {
            random_seed: 3,
            max_attempts: 20,
        };
        let SearchMode::Random {
            random_seed,
            max_attempts,
        } = window(mode, 10)
        else {
            panic!()
        };
        assert_eq!(random_seed.wrapping_add(10), 3);
        assert_eq!(max_attempts, 10);
    }

    #[test]
    fn candidates_respect_memory_and_batch_bounds() {
        for cap in [1, 2, 32, u32::MAX] {
            let limit = NonZeroU32::new(cap);
            let candidates = budgets(Some(16 << 20), limit);
            assert!(candidates.contains(&limit));
            assert!(
                candidates
                    .iter()
                    .all(|mb| mb.is_some_and(|n| n.get() <= cap))
            );
            assert_eq!(budgets(None, limit), [limit]);
        }
        assert_eq!(budgets(Some(16 << 20), None), [None]);
        let limits = budgets(Some(4096 << 20), None);
        assert!(limits.contains(&None));
        for mb in GPU_BUDGETS_MB {
            assert!(limits.contains(&NonZeroU32::new(mb)));
        }
        assert_eq!(
            budgets(Some(4096 << 20), NonZeroU32::new(256)),
            [NonZeroU32::new(256), NonZeroU32::new(128)]
        );
        for rate in [0.1, 1e9] {
            let sizes = batch_sizes(true, rate, usize::MAX);
            assert_eq!(sizes, GPU_BATCHES);
        }
    }
}
