# Multi-Version Support and Performance Optimizations

English | [简体中文](OPTIMIZATIONS.zh-CN.md) | [Back to README](../README.md)

MCSeed Finder checks inexpensive necessary conditions first. A filter rejects a candidate only when it cannot match even after allowing for uncertainty. The CPU verifies survivors with the selected generator. Parallel workers merge results in traversal order, and reports preserve the declared condition groups and field order.

## Versions and world generation

The 15 Minecraft Java releases registered in `native/version.c` are `26.4.1` (default), `26.4`, `26.3`, `26.2`, `1.21.11`, `1.21.4`, `1.21.1`, `1.20.6`, `1.20.1`, `1.19.4`, `1.18.2`, `1.16.5`, `1.12.2`, `1.8.9` and `1.7.10`. The CLI option `--mc-version` overrides the top-level JSON field `version`. Run `mcseed-finder list versions --json` to inspect height limits, stronghold parameters, gateway availability and GPU capabilities.

| Release | Generation and filtering rules |
|---|---|
| 26.2 | The biome tree includes `sulfur_caves`. |
| 26.3 | Adds `dappled_forest` and `abandoned_camp`. Distant End terrain no longer has void rings from squared-distance overflow. End city checks use the updated terrain. |
| 26.4 | Adds `ice_caves`. Climate tree intervals and spawn climate targets use exclusive upper bounds. Queries still include both `y_min` and `y_max`. |
| 26.4.1 | Shares the `MC_26_4` generator with 26.4. Reports and Jigsaw lookups retain the selected release name. |

From 26.3 onward, biome lookup uses `sampleNoiseStack` to accumulate octave pairs in single precision. Spawn estimation keeps double-precision noise sampling. GPU climate bounds allow for coordinate shifts, single-precision accumulation and quantization. The CPU checks boundary samples in the selected version's order and precision.

Overworld Y ranges from −64 to 319 from 1.18.2 onward and from 0 to 255 in earlier releases. Both 1.7.10 and 1.8.9 have three strongholds and use the origin as the default End anchor. Other registered releases have 128 strongholds and use the first gateway's outer-island exit. GPU spawn scoring uses a quartic distance penalty from 1.18.2 through 1.21.1 and a quadratic penalty from 1.21.4 onward.

## Planning and online feedback

`find` keeps the original condition tree for reports and builds a separate validation plan. It collects necessary checks from `all`, combines alternatives in `any` only when a check covers every branch, and pushes `not` inward using De Morgan’s laws. For example, negating a count range of 0 to 2 requires at least 3 matches. A requirement for three village pieces implies only one village start because all three may belong to the same village. Where no safe bound exists, the CPU evaluates the full condition without that prefilter.

Each worker counts evaluations and rejections locally and times one evaluation in 128 per eligible condition. The CPU merges observations after each batch. Once there are enough observations, it applies Smith’s rule within reorderable groups of `all`, trying the lowest **mean sampled time / smoothed rejection rate** first. Fixed-anchor and parent checks retain their required precedence. The first failure ends the conjunction.

The GPU ranks independent stages by measured time per rejection and periodically retests low-yield stages. Skipping a redundant filter can send more candidates to the CPU. Exact validation still determines the same matches. `--progress` shows order changes and pauses without requiring warmup or tuning.

## Cross-dimension filters and legacy spawn

- **Evaluation order.** `src/config.rs` and `src/engine.rs` set the initial order of checks inside `all` by anchor dependencies, dimension, structure cost and scan area. Required placements around the origin, fixed coordinates and the gateway exit envelope can run before spawn. Workers initialize each dimension on demand.
- **Cross-dimension pairs.** One Overworld and one Nether structure can trigger a shared-spawn check. The planner uses scan area and placement density to choose pairs. It projects coordinates with floor division by eight and rejects seeds where no possible spawn satisfies both radii.
- **Exclusive Nether starts.** The three oldest releases use classic fortress placement. In 1.16.5 the same region RNG selects a fortress with probability 2/5 and a bastion with probability 3/5. On modern shared grids the two structures cannot use the same start. For example, a required bastion within 160 blocks and fortress within 192 blocks of the same projection require at least two distinct starts in the larger disk. The planner combines required counts only on matching grids with nested radii. Alternatives in one `any_of` remain alternatives.
- **Deferred legacy refinement.** In 1.16.5 the final spawn lies within 742 blocks of the origin and 380 blocks of the estimate. The corresponding Nether bounds are 95 and 50 blocks. Short-range Nether checks can rule out starts before generating the Overworld biome map. The CPU checks the estimate envelope before the spiral search, reusing the map and estimate in one context. In 1.12.2, 1.8.9 and 1.7.10 the random walk continues from the RNG state left by `locateBiome`.

## Climate and cave grids

`native/bridge.c` extracts temperature, humidity, continentalness, erosion, weirdness and depth ranges from the selected biome tree. The scan checks selective axes first. After each Perlin octave it bounds the remaining contribution using a noise amplitude bound of 1.225. Sampling can stop when the remaining octaves cannot bring the partial sum into range.

Adjacent cells reuse low-frequency samples. The bounds include bilinear interpolation error, omitted octaves and rounding. For ordinary biomes, four corners beyond the same side of an interval even with these margins can exclude a cell. For underground targets such as sulfur and ice caves, the CPU bounds depth using terrain splines and the requested Y range. It checks the endpoints and the point where the nearest surface plane changes. A cell can be skipped only if the target cannot beat or tie a surface biome at any possible height. Each column reuses horizontal noise across Y. The legacy Overworld, Nether and End use tiled `genBiomes` calls with reusable caches.

Each worker’s `McSeedContext` caches exact climate columns, cave grid vertices, structure start checks and modern stronghold locations. Every `set_seed` advances a 64-bit epoch, invalidating seed-specific entries even if the seed value repeats. The context also reuses `ClimateFilter` plans by target set and grid mode. A cached first hit additionally requires the same epoch, anchor, radius and height interval.

For cave-only queries the GPU bounds each target leaf’s depth advantage over surface biomes across `[y_min, y_max]` using terrain offset splines. A matching single-target scan can pass a coarse mask and an excluded prefix to the CPU. The [GPU guide](GPU.md#cave-grids-and-sample-reuse) explains the fallback and how the fused kernel shares Perlin tables, coordinate shifts and vertices.

## Villages, strongholds and gateways

- **Modern villages.** The 12 releases from 1.16.5 through 26.4.1 load versioned Jigsaw metadata from `native/generated/`. The extractor reads `id` and `properties` from 26.3 onward and the older `Name` and `Properties` fields. Generation preserves early Fastutil shuffle draws, connector priorities from 1.20.6 and world-height clipping from 1.21.1. It caches terrain columns and template expansion heights, skips repeated failed placements and still consumes the original shuffle draws. Layout searches can stop once the required count is met.
- **Legacy villages.** `native/legacy_village.c` reuses biome buffers and known start biomes. It preserves road and building queues, collision checks, the 112-block limit and the requirement for more than two non-road pieces.
- **Nearest stronghold.** From 1.19.4 onward the search orders candidates by approximate distance and skips candidates whose lower bound rules them out. Location scans reuse shifted coordinates by row. The double-precision path shares gradients and vertical interpolation when a row fits in one lattice cell. From 26.3 onward it preserves single-precision accumulation order. Both paths preserve random selection order.
- **End gateways.** The search follows a ray to a usable chunk and scans a 33×33 area for the highest terrain. It reuses island noise and carries the resulting exit into the report.

## CUDA and ROCm pipeline

The [GPU guide](GPU.md) details the version rules and bounds. Both backends share the following optimizations.

- **Biome filters.** From 1.18.2 onward, the GPU can filter selective Overworld `biome_near` conditions. The spawn kernel also reuses Perlin tables in shared memory to test one required `spawn_biome` over a grid covering possible surface positions. The CPU verifies the biome after refinement. Area scans can run alongside multiple placement predicates.
- **End city foundation bounds.** The GPU uses rotation and version-specific offsets to bound all four foundation heights from a shared 3×3 grid of density columns. It rejects a start if any corner cannot reach height 60. The CPU verifies terrain, structures and End ships for survivors.
- **Noise and scheduling.** Kernels specialize Perlin sampling at Y=0 and use `warpSize` for reductions. CUDA uses `--fmad=false` and HIP uses `-ffp-contract=off`. Dual streams, double buffering and reusable pinned memory overlap GPU work on the next batch with CPU refinement and validation of the previous one. Workers claim shards dynamically and results retain traversal order. Use `CUDAARCHS` or `AMDGPU_TARGETS` for multi-architecture builds.

## Warmup and tuning

`find` disables warmup and automatic tuning by default. Use `--warmup` or `--warmup-seeds N` to warm up before timing. `--gpu-memory-limit-mb N` sets one VRAM budget across stages. The planner reserves necessary buffers first and caches spawn noise states with the remaining space. The inner pass recomputes uncached states.

`--auto-tune` warms up and probes thread counts, batch sizes and memory budgets before starting the original search window. `scripts/autotune.py` accepts custom candidate ranges and exports JSON and a recommended command. Add `--run` to execute it immediately.

## Benchmarks

[examples/](../examples/) contains 31 presets. `cargo test --offline --test presets_check` runs the CLI for each and checks the JSONL version and match status. Run the following commands from the repository root.

```bash
python3 scripts/benchmark.py --backend cpu --suite latest --tag baseline
python3 scripts/benchmark.py --backend cpu --suite all --tag local
```

`core` (default) covers eight cross-version cases. `isolated` covers ten individual workloads. `mixed` covers six cases including reversed condition order and combinations of two to five conditions. `latest` covers the five cases below. `all` runs 29 distinct cases.

| latest case | Fixed seed count | Conditions |
|---|---:|---|
| `26.4.1_cross_dim_spawn_nether_end` | 32768 | Village blacksmith, bastion, fortress, End city with ship |
| `26.4.1_ice_caves` | 512 | Ice caves within 512 blocks at Y=−16 |
| `26.4_ice_caves_abandoned_camp` | 1024 | Ice caves and abandoned camp |
| `26.3_dappled_forest_abandoned_camp` | 1024 | Dappled forest and abandoned camp |
| `26.2_sulfur_caves` | 512 | Sulfur caves within 512 blocks at Y=−16 |

The script passes the release prefix of each case as `--mc-version`. Each run uses the same random key and excludes warmup from the fixed window. The order test alternates the two condition orders for three rounds, checks the ordered matches in every round and reports median elapsed time. Use `--backend cuda` or `--backend rocm` for GPU builds and inspect `actual_backend`, `checked`, `found` and `ordered_seeds_sha256`. JSON, Markdown and mixed configs go to the Git-ignored `docs/benchmarks/` by default. Use `--out-dir` to choose another directory.
