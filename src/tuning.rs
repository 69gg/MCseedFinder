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
    // When even one batch would exceed twice the target time, measure a
    // partial final batch. Keep the requested tuning parameter intact.
    let capacity = (rate * duration.as_secs_f64() * 2.0).ceil() as usize;
    let count = if settings.batch_size > capacity {
        capacity.max(1) as u64
    } else {
        u32::MAX.into()
    };
    probe(filter, settings, accelerator, count, duration)
}

fn batch_limit(gpu: bool) -> usize {
    if gpu { 65_536 } else { 16_384 }
}

fn batch_sizes(gpu: bool, rate: f64, current: usize) -> Vec<usize> {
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
        // Compare room for roughly half a batch of Perlin states against
        // the full user/device allowance. Never increase an explicit cap.
        let half = (bytes / 2).div_ceil(1 << 20).max(1) as u32;
        let small = limit.map_or(half, |mb| half.min(mb.get() / 2));
        if let Some(mb) = NonZeroU32::new(small) {
            limits.push(Some(mb));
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
    let available = default_thread_count();
    // Tiny warmup batches disproportionately measure thread creation and
    // kernel launch latency. Calibrate with sustained work on the warm device.
    let mut best = settings.clone();
    best.threads = available;
    let capacity = (warmup_rate * TRIAL.as_secs_f64()).ceil() as usize;
    best.batch_size = best.batch_size.min(capacity.clamp(1, batch_limit(gpu)));
    let rate = throughput(&measure(filter, &best, &mut warmup, TRIAL, warmup_rate)?);
    drop(warmup);

    let mut best_rate = rate;
    let mut trials = 1;
    let mut try_config = |mut candidate: SearchSettings, best: &mut SearchSettings| -> Result<()> {
        if started.elapsed() >= TUNING_BUDGET {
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

    for batch_size in batch_sizes(gpu, rate, settings.batch_size) {
        for gpu_memory_limit_mb in budgets(
            stride.map(|bytes| bytes * batch_size),
            settings.gpu_memory_limit_mb,
        ) {
            let candidate = SearchSettings {
                threads: available,
                batch_size,
                gpu_memory_limit_mb,
                ..settings.clone()
            };
            try_config(candidate, &mut best)?;
        }
    }
    let mut threads = vec![
        available.div_ceil(2),
        available * 3 / 4,
        settings.threads.min(available),
    ];
    threads.sort_unstable();
    threads.dedup();
    for threads in threads.into_iter().filter(|&n| n > 0 && n < available) {
        try_config(
            SearchSettings {
                threads,
                ..best.clone()
            },
            &mut best,
        )?;
    }
    *settings = best;
    let accelerator = settings.prepare(filter)?;
    output::write_tuning(settings, trials, best_rate);
    Ok(accelerator)
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(budgets(Some(16 << 20), None), [None, NonZeroU32::new(8)]);
        for rate in [0.1, 1e9] {
            let sizes = batch_sizes(true, rate, usize::MAX);
            assert!(sizes.len() >= 2);
            assert!(sizes.iter().all(|n| (1..=65_536).contains(n)));
        }
    }
}
