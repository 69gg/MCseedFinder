# Multi-Version Support and Performance Optimizations

English | [简体中文](OPTIMIZATIONS.zh-CN.md) | [Back to README](../README.md)

This document summarizes the multi-version runtime architecture, cross-dimension search optimizations, CPU hotspot improvements, portable GPU (CUDA / ROCm) kernel and pipeline upgrades, and the warmup / VRAM-budget / auto-tuning system added to MCSeed Finder. Every optimization obeys two strict invariants: **100% conservative correctness** (zero false negatives; identical seed sets and ordering) and **cross-hardware portability** (no single-GPU or single-CPU hardcoded magic constants).

---

## 1. Single-Binary Runtime Multi-Version Architecture

- **Unified Version Registry (`native/version.c` / `native/version.h`)**: One binary supports 12 mainstream Minecraft Java releases at runtime (`26.2`, `1.21.11`, `1.21.4`, `1.21.1`, `1.20.6`, `1.20.1`, `1.19.4`, `1.18.2`, `1.16.5`, `1.12.2`, `1.8.9`, `1.7.10`) via `--mc-version` or JSON `"version"` (defaulting to `26.2`).
- **Version-Aware Capabilities**: Automatically enforces Overworld Y bounds (`-64..=319` for `1.18+`, `0..=255` for `<=1.17`), version-specific biome and structure registries, stronghold counts (`128` rings for `1.9+`, `3` for `<=1.8.9`), End gateway availability (`1.9+`), and both modern GPU spawn fitness formulas (quartic origin bias for `1.18.2`–`1.21.1`, quadratic origin bias for `1.21.4`–`26.2`).
- **Village Substructures Across All 12 Releases**:
  - **9 Modern Releases (`1.16.5`–`26.2`)**: Checked-in deduplicated Jigsaw metadata under `native/generated/` (36 raw tables deduplicated to 11), with versioned behavior in `native/jigsaw.c` for `1.16.5`/`1.18.2` Fastutil pool shuffle RNG draws, `1.20.6+` connector priorities, and `1.21.1+` world-height clamping.
  - **3 Legacy Releases (`1.12.2`, `1.8.9`, `1.7.10`)**: Faithful implementation of Java `StructureVillagePieces` / `MapGenVillage.Start` in `native/legacy_village.c` (9 piece weights, dual queues, bounding-box collisions, 112-block radius limit, `> 2` non-road piece validity check, and per-version biome rules), verified 100% against Mojang server generators across 13,668 village starts / 243,272 pieces.

---

## 2. Cross-Dimension Search and Full-Version GPU Placement

- **All-Version Nether Fortress & Bastion GPU Kernels (`native/gpu/placement.h`)**: Added exact placement kernels for `1.16.1`–`1.17` (shared region 2/5 vs 3/5 split) and `<=1.15` (`1.12.2`/`1.8.9`/`1.7.10` legacy fortress LCG), bringing Nether GPU prefiltering to all 12 releases.
- **`1.16.5` Strict Spawn Origin Envelope**: Derived strict horizontal bounds for `1.13`–`1.17` (`380` blocks estimate-to-spawn, `742` blocks origin-to-spawn, `95` blocks Nether projection), enabling `1.16.5` pre-spawn GPU filtering that eliminates 90%+ of candidates before computing CPU spawns.
- **Spawn-Independent Pre-Spawn Short-Circuiting**: On every version (including `1.12.2`/`1.8.9`/`1.7.10`), GPU predicates anchored to `origin`, fixed coordinates, or `end_gateway` run ahead of spawn estimation/refinement so eliminated seeds skip Overworld generator setup entirely.
- **Overworld ↔ Nether Cross-Dimension Pair Filters**: Removed the 5-predicate minimum threshold so common 2–4 condition cross-dimension queries automatically apply density-ranked Overworld `/8` ↔ Nether colocation pairs before computing spawn.
- **CPU Cross-Dimension Reordering (`src/config.rs` / `src/engine.rs`)**: Automatically orders `All` evaluation by anchor independence, dimension cost, structure selectivity, and scan area while preserving report display order, lazily initializing dimensions, spawns, and End gateway exits only when needed.

---

## 3. Standalone CPU Hotspot Optimizations

- **Modern Biome Scanning (`native/bridge.c`)**:
  - Automatically computes strict 6D climate bounding boxes `(T, H, C, E, W, D)` directly from each version's Cubiomes BTree leaf table for any target biome set;
  - Reuses horizontal climate noise across `y_min..=y_max` per `(qx, qz)` column;
  - Short-circuits constrained dimensions first and applies **Perlin Octave Early-Out** using a mathematically conservative `1.225` 3D gradient bound table plus 2D region skipping.
- **Legacy / Nether / End Biome Scanning**: Uses tiled `genBiomes` generation with reusable context caches instead of per-cell `getBiomeAt`.
- **Spawn Computation Across All Versions**:
  - Eliminated duplicate `initSurfaceNoise` and `mapApproxHeight` calls between spawn refinement and `spawn_y` lookup;
  - Reuses biome caches inside `McSeedContext` (zero per-seed heap allocation in `1.7.10`–`1.16.5`) and defers surface noise initialization until needed.
- **Village Layout Optimization (`native/jigsaw.c` / `native/legacy_village.c`)**:
  - Added early exit in Jigsaw generation once required matching piece counts are reached, enlarged terrain height caches, and avoided unnecessary density work;
  - Reused biome buffers and streamlined bounding-box checks in legacy villages while preserving `non_roads > 2` validity.
- **Nearest Stronghold & End Gateway Optimization**:
  - Sorts `1.19.4+` concentric-ring strongholds by approximate distance and prunes remaining rings with strict lower bounds, cutting average biome-locate calls to ~1.28;
  - Reuses End island noise and streamlines gateway ray stepping and 33×33 height scans, cutting `getEndHeightNoise` overhead from 47.9% to 3.2%.

---

## 4. Portable GPU Kernels and Async Pipeline

- **1.18+ Overworld Biome Climate Prefilter on GPU (`native/gpu/biome.h` / `native/gpu/biome_config.c`)**:
  - Exports strict horizontal climate bounds from each version's Cubiomes BTree and runs octave-pruned climate screening on both CUDA and ROCm;
  - Allows pure biome queries (e.g. `mushroom_fields`, `cherry_grove`, `pale_garden`, `sulfur_caves`) to accelerate automatically under `--accelerator auto` with zero false negatives.
- **Portable Kernel Refinements (`native/gpu/spawn.h` / `native/gpu/placement.h`)**:
  - Preserves exact floating-point rounding (`--fmad=false` on CUDA, `-ffp-contract=off` on HIP) for bit-exact CPU parity;
  - Specialized branchless `y = 0` Perlin sampling, compact shared memory layouts (~15 KiB inner spawn, ~17 KiB biome filter, well within the universal 48 KiB limit, with 0 register spills on CUDA), and portable `warpSize` shuffle reductions (compatible with CUDA 32, RDNA 32, and CDNA 64).
- **Pinned-Memory Double-Buffered Overlap (`native/gpu/backend.cu` / `src/engine.rs`)**:
  - Reuses pinned host buffers (with automatic fallback) and dual streams, fusing spawn estimation with coarse filtering;
  - Overlaps GPU prefetching of batch `N+1` with multithreaded CPU refinement and exact validation of batch `N` using atomic dynamic sharding and reusable buffers.
- **Multi-Architecture Builds (`build.rs`)**: Keeps portable defaults while supporting multi-arch fat binaries via `CUDAARCHS` (e.g. `75;80;86;89`) and `AMDGPU_TARGETS` (e.g. `gfx1030;gfx1031`).

---

## 5. Warmup, VRAM Budget, and Auto-Tuning

All runtime tuning features are disabled by default to preserve existing behavior and can be enabled on demand:

- **Warmup**: `find --warmup` / `--warmup-seeds N` executes a short warmup pass before timed search work to eliminate driver init and clock ramp-up jitter.
- **GPU Memory Budget**: `--gpu-memory-limit-mb N` (JSON `search.gpu_memory_limit_mb`) bounds total VRAM across GPU stages, automatically scaling down batch size or falling back to uncached states rather than OOMing.
- **Built-in CLI Auto-Tune (off by default)**: `find --auto-tune` (JSON `search.auto_tune`) warms up, probes full double-buffered batches across `threads`, `batch_size`, and VRAM limits (including unlimited), selects the fastest configuration, and runs the exact search unchanged.
- **Standalone Auto-Tuner (`scripts/autotune.py`)**: Tunes any config or CLI filter on `cpu`, `rocm`, or `cuda`, prints ranked results, saves a JSON report, and emits ready-to-use CLI/JSON settings (with `--run` to launch immediately).

---

## 6. Presets and Multi-Suite Benchmarks

- **27 Ready-to-Use Presets (`examples/`)**: Covering `26.2`, `1.21.1`, `1.20.1`, `1.16.5`, `1.12.2`, `1.8.9`, and `1.7.10` across speedrun, cross-dimension, rare biome, underground, mansion/monument, ocean loot, high-eye stronghold, and End ship searches, all validated automatically by `tests/presets_check.rs`.
- **Multi-Suite Benchmark Runner (`scripts/benchmark.py`)**: Supports `--suite core` (8 cross-version core cases), `--suite isolated` (10 single-filter microbenchmarks), `--suite mixed` (cheap-first vs expensive-first ordering invariance and 2–5 condition cross-dimension scaling), and `--suite all` (24 cases), with default warmup and automatic bottleneck attribution. Local benchmark outputs under `docs/benchmarks/` are `.gitignore`d and never committed.

---

## 7. Cross-Platform Hardware Behavior Notes

Cross-platform measurements across desktop and cloud hardware highlight two practical factors that govern end-to-end throughput:

1. **CPU single-thread speed limits exact validation and legacy spawns**: Once GPU prefiltering removes most candidates, remaining biome verification, terrain height checks, Jigsaw/legacy village layout, and stronghold checks run on CPU threads; high-clock desktop cores can deliver ~2× higher end-to-end speed than lower-clock cloud vCPUs paired with a strong GPU.
2. **GPU FP64 throughput governs modern spawn and climate kernels**: Because 1.18+ climate Perlin noise uses `double` precision to match Java Edition bit-for-bit, GPUs with higher FP64 ratios finish pure climate kernels faster than FP64-limited inference accelerators.
3. **Workload-dependent batch sizing**: High-throughput prefilter workloads (such as `1.16.5` FSG) peak at larger batches (`65536`–`131072`), whereas CPU-heavier queries overlap best at medium batches (`4096`–`32768`). Use `--auto-tune` or `scripts/autotune.py` to match parameters automatically to your machine.
