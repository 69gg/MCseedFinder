# GPU Acceleration

English | [简体中文](GPU.zh-CN.md) | [Back to README](../README.md)

CUDA supports Linux x86_64 and Windows x86_64 (MSVC). ROCm/HIP supports Linux x86_64. CPU builds have no GPU runtime dependencies. Enable only one GPU feature per build.

## Prebuilt packages

Choose a `-cuda` or `-rocm` archive from [GitHub Releases](https://github.com/69gg/MCseedFinder/releases). Verify the download against `SHA256SUMS.txt`, extract it, then run `./mcseed-finder list versions --json` (PowerShell: `.\mcseed-finder.exe list versions --json`).

- Both CUDA packages use CUDA 12.6 with a statically linked runtime. You need a compatible NVIDIA driver. No CUDA Toolkit DLL or shared `libcudart.so` is required.
- The ROCm package links dynamically to ROCm 6.4.3. Install a compatible HIP runtime providing `libamdhip64.so.6`. The release targets `gfx1030;gfx1031;gfx1032;gfx1100;gfx1101;gfx1102;gfx1200;gfx1201`.

## Building

CUDA builds require the CUDA Toolkit and a compatible C++17 host compiler. On Windows use the `x86_64-pc-windows-msvc` Rust toolchain and Visual Studio C++ Build Tools with a Windows SDK. For CUDA 12.6, the release workflow selects the VS 2022 v14.44 toolset.

```bash
cargo build --release --features cuda
```

The build script checks `NVCC`, then `PATH`, then `CUDA_PATH/bin` for `nvcc` (`nvcc.exe` on Windows).

- `MCSEED_CUDA_CUDART=static|shared` controls runtime linkage. Local builds default to `static` on Windows and `shared` on Linux. With `shared`, the runtime DLL or shared library must be on the loader's search path.
- Without `CUDAARCHS`, nvcc targets the visible GPU (`native`). Set an explicit list for machines without a GPU. Use semicolons, commas or spaces. Both `89` and `sm_89` select native code. `90+PTX` or `sm_90+PTX` adds `compute_90` PTX alongside `sm_90` so a compatible driver can JIT-compile it on newer architectures such as Blackwell.

To reproduce the release architecture list in PowerShell, run these commands from an x64 Developer PowerShell.

```powershell
$env:CUDAARCHS = "75;80;86;89;90+PTX"
$env:MCSEED_CUDA_CUDART = "static"
cargo build --release --features cuda
```

On Linux use `CUDAARCHS="75;80;86;89;90+PTX" MCSEED_CUDA_CUDART=static cargo build --release --features cuda`.

ROCm builds require the ROCm HIP SDK and `hipcc`:

```bash
cargo build --release --features rocm
```

The build script locates the compiler via `HIPCC` then `PATH`, and discovers `libamdhip64` via `ROCM_PATH`, `HIP_PATH`, `hipconfig --path`, or the compiler directory. For example:

```bash
HIPCC=/opt/rocm/bin/hipcc cargo build --release --features rocm
```

Set `AMDGPU_TARGETS` to a list such as `"gfx1030;gfx1031"` to build for multiple AMD architectures.

## Usage

GPU builds use `auto` mode by default:

```bash
mcseed-finder find \
  --random \
  --count 10 \
  --accelerator auto \
  --structure-near village:256
```

`auto` mode enables the GPU only when all of the following hold:

- The binary was built with a CUDA or ROCm backend;
- A device is detected at runtime;
- The query contains at least one required structure placement or Overworld biome climate test that can be safely offloaded.

Otherwise it prints the reason to stderr and falls back to multithreaded CPU. To require a specific backend without silent fallback, pass `--accelerator cuda` or `--accelerator rocm`. `--gpu-device N` selects the device (default `0`).

The corresponding JSON fields live under `search`:

```json
{
  "search": {
    "accelerator": "rocm",
    "gpu_device": 0,
    "threads": 12,
    "batch_size": 4096
  }
}
```

`hip` is also accepted as an input alias for `rocm`.

## Version dispatch

`mcseed-finder list versions --json` reports algorithm capabilities for all 15 releases. The default is 26.4.1. The selected CPU generator performs final validation.

| Versions | Spawn estimator | Stronghold prefilter | Gateway prefilter |
|---|---|---|---|
| 1.21.4, 1.21.11, 26.2, 26.3, 26.4, 26.4.1 | GPU, squared distance bias | GPU | GPU |
| 1.19.4, 1.20.1, 1.20.6, 1.21.1 | GPU, quartic bias | GPU | GPU |
| 1.18.2 | GPU, quartic bias | CPU | GPU |
| 1.16.5 | CPU with GPU origin and estimate envelopes | CPU | GPU |
| 1.12.2 | CPU with random walk | CPU | GPU |
| 1.7.10, 1.8.9 | CPU | CPU | unavailable |

The 11 releases with GPU spawn estimation use six climate noises and two search passes. The version profile sets the target ranges. Let `d` be the squared climate penalty and `r² = x² + z²`. Through 1.21.1, the score is `d + floor((r² / 2500²)² × 10⁸)`. Later releases use `d × 2048² + r²`. The GPU applies the selected formula to both pruning bounds and final scores.

26.2 adds `sulfur_caves`. From 26.3 the registry includes `dappled_forest` and `abandoned_camp`. The End generator drops the overflow-induced void rings at long distances. Biome lookup accumulates climate noise in single precision, while spawn estimation retains double-precision sampling. The GPU climate filter widens its bounds for coordinate shifts, accumulation and quantization. From 26.4 the climate tree includes `ice_caves` and uses exclusive upper bounds. 26.4.1 shares that generator and retains its own release label.

All registered versions support GPU fortress placement. Through 1.15 the kernel reproduces the attempt seed, skips one draw, checks `nextInt(3) == 0` and draws `nextInt(8) + 4` for each axis. In 1.16.1 through 1.17, fortresses and bastions share the rejection-sampled `getRegPos` sequence. The next `nextInt(5)` selects a fortress below 2 and a bastion otherwise. Starting in 1.18, the CPU also checks biome competition. Overworld strongholds use a separate ring algorithm. Through 1.18.2 their biome searches consume the ring RNG and run sequentially on the CPU.

### Short-circuiting before spawn

The CPU and GPU first test required placements at the origin, fixed coordinates and the nominal End gateway with its conservative margin. Only survivors need spawn work. A GPU plan with exclusively independent anchors filters placements once.

- In 1.7.10, 1.8.9 and 1.12.2 the CPU continues the random walk with the RNG left by `locateBiome`. For purely spawn-dependent queries, it computes each seed's actual X/Z before the final GPU placement pass.
- In 1.16.5, Cubiomes uses its 1.13–1.17 search. Each axis of `locateBiome(0, 63, 0, 256)` lies in [−256, 256] on a four-block grid, including the fallback of 8. Chunk alignment subtracts at most 12, the spiral moves [−15, 16] chunks, and samples add 0, 4, 8 or 12. Refinement therefore shifts each axis by [−252, 268], including the chunk-centre fallback. Final coordinates have magnitude at most 524 per axis. The horizontal bounds are `ceil(√2 × 268) = 380` from the estimate and `ceil(√2 × 524) = 742` from the origin. Projecting with `ceil(r / 8) + 2` gives 50 and 95 in the Nether. The GPU tests origin envelopes and pairs, the CPU estimates spawn, the CPU checks the estimate envelope and refines survivors while its biome map is still cached. The version still reports `gpu_spawn: false`.
- With a proven envelope, one `spawn` structure and one `nether_spawn` structure suffice for a pair. The planner ranks potential shared Overworld placements by scan area and region density, projecting with floor division by eight. It skips dense optional pair scans while retaining individual tests and exact validation.

`find` compiles a separate order for short-circuiting conjunctions. It initially prioritizes inexpensive fixed anchors, small structure searches and cheap pieces. When the gateway search radius exceeds the exit margin, real terrain validation follows inexpensive starts and legacy village checks, ahead of Jigsaw villages and broad biome scans. Workers initialize dimensions on demand and defer spawn height and biome until a condition or report needs them. Reports retain the condition groups and preserve field declaration order.

### Village searches

All 15 releases support GPU placement filtering for village starts. A positive `structure_piece_near` condition such as `village:blacksmith:1024` requires a parent candidate within the radius. The CPU checks its biome and generates the layout. The [village catalog](../README.md#village-pieces) lists all groups and legacy names.

| Releases | CPU layout and selectors |
|---|---|
| 1.7.10, 1.8.9 | Legacy, 12 pieces and 20 groups. Check the start at offset (8, 8) and individual roads and buildings. The well at (2, 2) determines materials. |
| 1.12.2 | Legacy, 12 pieces and 21 groups including `zombie`. Roads and buildings may cross biome boundaries. |
| 1.16.5, 1.18.2 | Jigsaw, 490 names and 35 groups. Both use Fastutil pool shuffling. Surface sampling uses Y=64 in 1.16.5 and terrain noise in 1.18.2. |
| 1.19.4, 1.20.1 | Jigsaw, 491 names and 35 groups. Includes `village/desert/camel_spawn` and omits the final single-item shuffle draw. |
| 1.20.6 | Same counts, updated camel connectors and priority-based selection and placement. |
| 1.21.1, 1.21.4, 1.21.11, 26.2 | Same counts and priorities, with placement space clipped to dimension height. |
| 26.3, 26.4, 26.4.1 | 491 names and 35 groups. Jigsaw metadata extraction supports the new `id` and `properties` palette fields and the earlier `Name` and `Properties` fields. |

On all three legacy releases the CPU builds the layout even for `structure_near`. Both filters require more than two non-road components including the well. For seed 115 in 1.7.10 and 1.8.9, the start at (−320, −512) is valid despite the beach biome at the well. The GPU checks placement only, so the same CPU rule applies with either backend.

### Filters shared by CUDA and ROCm

- **Nether placement pairs.** A fortress and a bastion on the same grid cannot occupy one start. When both are required around `nether_spawn` and the fortress radius contains the bastion radius, the planner adds the strongest contained bastion minimum to the required number of candidate starts. Alternatives in one `any_of` do not add up.
- **Climate grids.** For a required Overworld `biome_near`, the kernel reuses low-frequency grid vertices across neighboring cells. Each partial octave sum includes bounds for the remaining octaves and interpolation error. A cell can be discarded when all four corners fall outside the same side of a target interval even with these margins. Multiple placement predicates can coexist with area scans.
- **Spawn biome.** The estimator can test one required `spawn_biome` with selective bounds using its existing Perlin tables. The grid covers the entire possible refinement area including horizontal noise shifts. The CPU checks the actual biome at the refined surface. Try `mcseed-finder find --spawn-biome plains,forest --count 3 --accelerator auto`.
- **End city foundations.** For eligible `end_city` starts, the kernel reuses a 3×3 grid of density columns to bound the height at four rotated corners. One corner unable to reach the required height of 60 rules out that start. The kernel accounts for the legacy column offset and leaves uncertain candidates to the CPU.

### Cave grids and sample reuse

For `ice_caves`, `sulfur_caves`, `dripstone_caves`, `deep_dark` and `lush_caves` where available, the GPU uses the inclusive interval `[y_min, y_max]` and terrain offset splines to bound the depth advantage of each target climate tree leaf over the nearest surface plane. A cell is excluded only if no target leaf can make up its horizontal climate distance penalty at any requested height. Ties and uncertain cases survive.

For a single target that fits the grid buffer, the GPU returns a coarse bitmask and the index of the first potentially matching group in row-major order. The CPU skips the excluded prefix and uses the mask for the rest of the disk. A batch carries at most one such grid per candidate. Multiple targets in one predicate or an oversized radius disable grid export for that predicate. The CPU builds its own grid as needed and verifies remaining columns exactly.

The native fused kernel can test multiple required area predicates in one launch. Each seed’s thread block initializes the required Perlin permutation tables once or reuses cached spawn tables within the VRAM budget. The first failed predicate ends the scan for that seed. Adjacent surface scans can reuse coordinate shifts (`shift`) at shared points. Consecutive single-tile cave scans with the same anchor and radius can share grid vertices. The current `find` scheduler submits area predicates as separate stages so it can reorder or pause them independently.

### CPU work around the GPU stages

The CPU checks required fixed anchors before refining legacy spawns. In 1.16.5 short-range Nether queries it can reject impossible starts before building the Overworld map. Where each constraint has a unique start, their allowed regions must share a possible Nether spawn projection. Multiple starts remain alternatives. Earlier random walks retain their original RNG state.

For underground biomes the CPU combines the requested Y range with terrain spline bounds. It skips an entire grid cell only if the target cannot compete with surface biomes at any requested height. Remaining columns reuse horizontal samples across Y. Village validation caches template expansion heights and avoids repeating failed geometry while preserving shuffle draws. Stronghold location reuses gradients within a lattice cell where the version permits it, preserving sample order and random selection.

## Correctness Model

A spawn-dependent structure search can use the stages below. The planner skips stages that do not apply to the query.

1. The CPU generates seeds in traversal order. The GPU first evaluates positive structure conditions and shared-spawn pair colocation using a strict origin envelope of the spawn algorithm; in the active profile, the Overworld bound is 2697 blocks and the Nether projection bound is 340 blocks. This stage does not evaluate spawn at all.
2. Spawn cannot simply be assumed to be `(0, 0)`: valid spawns can lie thousands of blocks from the origin. Stage 1 rejects a seed only when no legal spawn could possibly satisfy the conditions, so distant valid spawns are never dropped.
3. For surviving seeds, a dedicated 64-thread GPU kernel scans only the outer candidates of Mojang's spawn estimator. Each Perlin octave initializes independently, and candidates reduce by fitness and original traversal index; the inner stage reuses outer state when it fits in the VRAM budget.
4. Strict bounds from the outer winner to the final spawn come from the active version profile: 512-block inner radius, 12-block chunk-center rounding, and 125-block surface refinement, totaling 649 blocks (safely scaled to 84 blocks in the Nether). The GPU filters with expanded radii anchored at the outer winner and checks whether multiple Overworld structures and their `/8` Nether counterparts can coexist around the same spawn.
5. Only seeds passing outer joint geometry enter the 256-thread inner search. The inner kernel resumes from cached Perlin state and the outer winner, matching the CPU reference estimate per seed; it then runs a tighter coarse filter using the 125/18-block envelope.
6. For modern concentric-ring strongholds, the GPU reproduces the Java LCG, ring progression, and 128 approximate positions. Distance checks expand per axis by the biome-locate bound plus device trigonometric rounding slack; seeds are rejected only if they do not intersect the envelope, so approximate positions are never treated as true strongholds.
7. For `end_gateway` anchors, the GPU reproduces the first-shuffle main-island gateway direction and expands the predicate radius centered at the nominal 1024-block exit by the active profile's strict 320-block envelope. The envelope covers ray marching for non-empty chunks, chunk offsets, and the 33×33 highest-terrain scan; it only avoids false negatives while the CPU computes the true outer-island exit.
8. The CPU resumes surface spawn refinement from the saved exact estimate without re-running the estimator search. The GPU then runs an exact-radius spawn filter; fixed-coordinate and `end_gateway` predicates skip this spawn preparation.
9. The CPU verifies biomes, terrain, structure competition, Jigsaw or legacy village layouts, stronghold preset eyes and true End gateway exits. It reports only matching seeds and reuses computed spawns and gateway exits.

Spawn estimation preserves the active profile's candidate order and single-precision angle/radius stepping, computing strict lower bounds incrementally: distance from origin first, then offset, weirdness, and continentalness, sampling the remaining climate noises only when a candidate can still beat the current best. The inner search chunks up to 256 candidates per step so tighter thresholds propagate across blocks, skipping expensive double-precision evaluations without altering tie-breaking rules.

Noise seeds, octaves, amplitudes, search radii, and fitness rules come from the capability profile selected by `native/version.c`; the Rust scheduler never compares version strings. New versions enable GPU spawn estimation only after explicitly declaring a compatible profile, otherwise keeping the CPU path. HIP builds use `-ffp-contract=off` and CUDA builds use `--fmad=false` to prevent FMA from altering boundary rounding; device tests compare estimated coordinates seed-by-seed against the CPU.

Random-spread placement parameters come from `native/bridge.c`'s structure registry and Cubiomes version configuration; the bridge passes the selected stronghold ring parameters through the structure config. Shared gateway constants live in `native/gpu/abi.h` and the conservative margin in `native/version.h`. The CPU reference and CUDA/HIP kernels share `native/gpu/placement.h`. Native tests verify every whitelisted random-spread structure against Cubiomes per region, verify true gateway exits fall inside the GPU envelope per seed, compare pruned stronghold scans coordinate-by-coordinate against unpruned scans of 128 strongholds, and compare device kernel masks byte-for-byte against CPU reference masks when a GPU SDK/device is present.

Structure placement uses an explicit whitelist mapping; future structures with unverified placement semantics remain on the CPU rather than guessing compatibility.

The GPU filters 20 random-region families in 26.2 and 21 from 26.3 onward, including abandoned camps. It also filters concentric-ring strongholds. Mineshafts stay on the CPU. The CPU also handles the following checks.

- Biomes, full terrain, and spawn biome checks.
- Nearest stronghold and preset End portal eye counts.
- Final evaluation of Jigsaw, legacy village and other structure pieces.
- Full `any` and `not` semantics and upper count limits. The planner can still extract necessary checks that cover every alternative or follow from a negated limit.

Positive piece conditions safely offload the necessary parent-structure existence check while piece generation and verification remain on the CPU. If an "any of structures" condition contains a non-offloadable family, the whole condition stays on CPU rather than partially offloading to prevent false negatives.

## Performance

Check the reported retention at each stage. Selective placements or climate ranges can reduce CPU validation work. Wide searches may retain nearly every seed. `auto` selects an available backend based on supported predicates.

Within a query, prefilter, coarse, and exact stages sort predicates by scan area and estimated placement density so selective predicates short-circuit early. Stronghold rings advance RNG sequentially per seed and are placed after cheaper random-spread checks, parallelized across seeds by the GPU without entering inapplicable random-spread pair scans. Reordering only permutes required AND predicates and preserves semantics.

Before and after spawn preparation, `find` ranks independent filters within each queue by measured mean time per candidate divided by rejection rate. Spawn dependencies stay fixed. If a stage rejects at most 0.5% of inputs and costs more than the estimated CPU validation it saves for three consecutive batches, the scheduler skips 16 batches before retrying it. A stage exporting a reusable cave grid is exempt because it also reduces validation work for survivors.

Use `--progress` to inspect order changes and pauses. [CPU validation](OPTIMIZATIONS.md#planning-and-online-feedback) also adapts within `all`. Online feedback runs even when `--auto-tune=false` and `--warmup=false`; `--auto-tune` is enabled by default for `find`.

`--threads` controls parallelism for survivor spawn refinement and exact CPU validation in GPU mode and can generally stay at the system default. Work is split into more shards than threads and pulled dynamically so idle cores pick up remaining long-tail chunks.

`--gpu-memory-limit-mb N` or `search.gpu_memory_limit_mb` caps pipeline allocations in MiB (1048576 bytes each). The backend charges every plan's resident tables, terrain splines and spawn configuration, then shrinks the batch as needed to reserve candidates, masks, cave grids and indices across all stages. Remaining space holds a partial or full Perlin cache. The inner pass recomputes uncached slots. Driver context and pinned host memory are separate. Omitting the limit uses available device memory.

`--auto-tune` warms up, then compares the original budget with a smaller cache budget. Each trial releases its GPU contexts before the next one starts. The winner keeps the device and formal search window. To specify candidates, run `python3 scripts/autotune.py --backend rocm --structure-near village:128 --gpu-memory-limits-mb 16,64,256`. Use `--backend cuda` for CUDA.

`--batch-size` defaults to `4096`; larger batches feed more independent seeds to the GPU and amortize fixed overhead, at the cost of higher VRAM usage, coarser progress intervals, and higher stop latency after finding enough matches. The staged spawn pipeline tries to cache the active version's Perlin state per outer candidate (~14 KiB per candidate in the active profile), safely falling back to re-initialization for inner survivors if allocation fails. Compare batch sizes with a fixed `--random-seed` and `--max-attempts`.

Progress and completion summaries report timings for candidate prep, pre-spawn filter, outer spawn estimation, outer coarse filter, inner spawn refinement, estimate coarse filter, surface spawn refinement, final prefilter, and exact CPU validation, along with retention counts at each stage.

## Verification

Default CPU path:

```bash
cargo test --offline
cargo clippy --all-targets --offline -- -D warnings
```

When the corresponding GPU SDK is installed:

```bash
cargo test --offline --features cuda
cargo test --offline --features rocm
cargo clippy --all-targets --offline --features cuda -- -D warnings
cargo clippy --all-targets --offline --features rocm -- -D warnings
```

Run `python3 scripts/benchmark.py --suite latest --backend rocm` or substitute `cuda` for the five 26.x cases. Check `actual_backend` in the report. Pure biome cases use `auto` on GPU builds and can fall back to CPU. Compare `checked`, `found` and `ordered_seeds_sha256` with a CPU run of the same suite.

The CLI tests compare CPU and GPU results for village starts and blacksmiths across all 15 releases. Native tests compare 14 seeds × 17×17 regions per supported region placement. Native and Rust tests check both 1.16.5 bounds on 1,024 and 2,048 seeds respectively. Device tests compare placement masks for 4,096 seeds per supported structure across all releases, and check spawn estimates for 260 seeds per release with GPU spawn support, stronghold pruning and cross-batch parity. The optional test checks 10,004 seeds per release for 1.18.2, 26.2, 26.3, 26.4 and 26.4.1.

```bash
cargo test --release --features rocm \
  compiled_gpu_spawn_estimator_matches_cpu_for_ten_thousand_seeds \
  -- --ignored --nocapture
```
