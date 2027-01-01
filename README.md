# MCSeed Finder

English | [简体中文](README.zh-CN.md) | [Online Config Builder](https://www.pylindex.top/MCseedFinder/)

One command-line binary supports 15 Minecraft Java Edition releases. The default is **26.4.1**. It filters seeds by spawn biome, nearby biomes, structures across all three dimensions, and specific pieces inside structures—such as village blacksmiths and house variants, shipwreck types, buried treasure chests, preset Eyes of Ender in the nearest stronghold portal, or End ships. Searches use multiple CPU cores by default. CUDA acceleration supports Linux x86_64 and Windows x86_64 (MSVC). ROCm/HIP supports Linux x86_64.

Use the [Online Config Builder](https://www.pylindex.top/MCseedFinder/) (or open `web/index.html` locally offline) to edit templates, combine conditions visually in English or Chinese, and export JSON configs or CLI commands.

The world generation core lives alongside the project under `vendor/cubiomes/` and is compiled statically at build time. Building, running, and testing never read `sources/`, Minecraft JARs, game installation directories, or any other Git-ignored inputs.

## Prebuilt binaries

Download an archive from [GitHub Releases](https://github.com/69gg/MCseedFinder/releases) and verify it against `SHA256SUMS.txt`. CPU packages cover Linux x86_64 and aarch64, macOS on Apple Silicon, and Windows x86_64. Choose the `-cuda` or `-rocm` suffix for GPU acceleration. Extract the archive and run `./mcseed-finder --help` or `.\mcseed-finder.exe --help` in PowerShell. To tune a prebuilt binary, pass its path to `scripts/autotune.py` with `--binary`.

The Release workflow builds all seven packages on manual runs. Only pushing a tag that matches the Cargo version (for example, `v1.0.0`) publishes a GitHub Release after all builds pass.

## Building

Requires a Rust toolchain and a C11-compatible C compiler:

```bash
cargo build --release
./target/release/mcseed-finder --help
```

The first build fetches generic Rust dependencies from crates.io. The Minecraft world generation implementation is already included in the repository and does not download game files at build or runtime.

The default build has no GPU SDK dependencies. Choose at most one GPU feature.

```bash
# NVIDIA on Linux or Windows (MSVC), x86_64, with CUDA Toolkit (nvcc)
cargo build --release --features cuda

# AMD on Linux x86_64 with ROCm HIP SDK (hipcc)
cargo build --release --features rocm
```

Set `MCSEED_CUDA_CUDART=static` or `shared` to override the Windows (static) or Linux (shared) default. Both CUDA release packages link the runtime statically and require a compatible NVIDIA driver. Use `CUDAARCHS="75;80;86;89;90+PTX"` to include PTX for newer GPUs.

GPU builds keep the full CPU search path. The default `--accelerator auto` enables the compiled backend when safe offloaded predicates exist and a device is available, or explains why and falls back to CPU. See the [GPU Acceleration Guide](docs/GPU.md) for compiler discovery and tuning and [Multi-Version Support and Performance Optimizations](docs/OPTIMIZATIONS.md) for implementation details.

## Language Switching

CLI help text, progress logs, condition descriptions, and error messages default to English and can be switched to Simplified Chinese at any time:

```bash
# Via global CLI flag (works before or after subcommands, including --help)
mcseed-finder --lang zh --help
mcseed-finder check 0 --spawn-biome forest --lang zh

# Via environment variable (`--lang` takes precedence over `MCSEED_LANG`)
MCSEED_LANG=zh mcseed-finder find --random --count 5 --structure-near village:512
```

Accepted values are `en` (default) and `zh`.

## Choosing a Minecraft version

Supported releases are `26.4.1` (default), `26.4`, `26.3`, `26.2`, `1.21.11`, `1.21.4`, `1.21.1`, `1.20.6`, `1.20.1`, `1.19.4`, `1.18.2`, `1.16.5`, `1.12.2`, `1.8.9`, `1.7.10`.

```bash
mcseed-finder list versions --json
mcseed-finder --mc-version 1.7.10 list structures
mcseed-finder check 0 --mc-version 1.12.2 --stronghold-eyes 0..12 --format jsonl
mcseed-finder find --mc-version 1.20.1 --structure-near village:512 --count 3
```

The global `--mc-version` option works before or after `find`, `check`, or `list`. It takes precedence over the top-level JSON field `"version": "1.20.1"`. Omitting both selects `26.4.1`. The `-V` and `--version` flags print the program version. JSONL reports retain the selected release name, including `1.20.1`, which shares Cubiomes' `MC_1_20_6` generator with `1.20.6`.

`list versions --json` returns one object per release with `name`, `default`, Overworld `y_min` and `y_max`, stronghold count, distance and spread, `end_gateway`, `gpu_spawn`, `gpu_stronghold` and `gpu_end_gateway`. The GPU flags describe algorithm support. Backend availability also depends on the build and hardware.

| Minecraft | Overworld Y (inclusive) | Strongholds | Default End anchor |
|---|---|---:|---|
| 1.18.2 through 26.4.1 | -64 to 319 | 128 | `end_gateway` |
| 1.12.2 and 1.16.5 | 0 to 255 | 128 | `end_gateway` |
| 1.7.10 and 1.8.9 | 0 to 255 | 3 | `origin` |

`biome_near` defaults to Y=64 in every dimension. The Nether accepts 0 through 127 and the End accepts 0 through 255. Releases without gateways reject both `end_gateway` and `end_gateway_exit`.

`list biomes`, `list structures` and `list pieces` use the selected registry. All 15 releases support village starts and pieces. Run `mcseed-finder --mc-version 1.8.9 list pieces --structure village --json` to see the groups and exact names for that release. The CLI rejects names missing from the selected catalog.

### Changes in 26.x

| First supported release | Overworld additions | Generation rules |
|---|---|---|
| 26.2 | `sulfur_caves` | Uses the 26.2 climate tree. |
| 26.3 | `dappled_forest` and `abandoned_camp` | Biome climate sampling accumulates noise in single precision. Spawn estimation keeps double precision. The distant End void rings caused by integer overflow disappear. |
| 26.4 | `ice_caves` | Climate parameter ranges use exclusive upper bounds. The Y range in a query still includes both endpoints. |
| 26.4.1 | Same catalog as 26.4 | Shares the `MC_26_4` generator with 26.4. Reports and village metadata retain the selected release name. |

## Common Commands

List names accepted by the program:

```bash
mcseed-finder list biomes
mcseed-finder list structures
mcseed-finder list structures --json
mcseed-finder list pieces --structure village
mcseed-finder list pieces --structure shipwreck --json
```

Check a single seed:

```bash
mcseed-finder check 0 --spawn-biome plains,forest
```

Check whether a village within 1024 blocks of spawn contains a blacksmith. In modern villages, the `blacksmith` group includes armorer, weaponsmith, and toolsmith houses:

```bash
mcseed-finder check 0 --piece-near village:blacksmith:1024
mcseed-finder --mc-version 1.8.9 check 0 --piece-near village:village/blacksmith:1024
```

Search for any house, a specific template, a full shipwreck, or a buried treasure chest:

```bash
mcseed-finder find --piece-near village:house:1024 --count 5
mcseed-finder find --piece-near village:village/plains/houses/plains_library_1:1024
mcseed-finder find --piece-near shipwreck:full:4096
mcseed-finder find --piece-near buried_treasure:buried_treasure/chest:4096
```

Query the nearest stronghold located by throwing an Eye of Ender from spawn. `0..12` queries and reports without filtering; specify an exact count or narrower range to filter:

```bash
mcseed-finder check 0 --stronghold-eyes 0..12
mcseed-finder find --random --count 5 --stronghold-eyes 3..12
```

Find seeds spawning in `plains` or `forest`, with a village within 1024 blocks of spawn and a Nether fortress or bastion remnant within 512 blocks of the Nether spawn projection:

```bash
mcseed-finder find \
  --start 0 \
  --end 1000000 \
  --count 5 \
  --spawn-biome plains,forest \
  --structure-near village:1024 \
  --structure-near fortress,bastion_remnant:512 \
  --progress
```

Search the full 64-bit seed space in random order until 10 matches are found:

```bash
mcseed-finder find \
  --random \
  --count 10 \
  --spawn-biome plains,forest \
  --structure-near village:1024 \
  --progress
```

By default, the program uses all available logical CPUs reported by the OS. You can also specify the thread count explicitly and reproduce a search with its randomization key:

```bash
mcseed-finder find \
  --config examples/random_search.json \
  --threads 12 \
  --progress
```

GPU builds accept `auto`, `cuda`, or `rocm` (`hip` is an alias for `rocm`); multi-GPU machines can select a device index:

```bash
mcseed-finder find \
  --random \
  --count 5 \
  --accelerator rocm \
  --gpu-device 0 \
  --structure-near ruined_portal:256 \
  --piece-near village:blacksmith:512 \
  --progress
```

All 15 releases support GPU fortress placement, plus bastion placement wherever bastions exist. Required origin, coordinate and End gateway placements run before spawn. For 1.16.5 the GPU checks the 742-block origin envelope and the CPU checks the 380-block estimate envelope before refining spawn. Earlier releases keep the original random walk.

From 1.18.2 onward the GPU can estimate spawn in two passes and filter required Overworld biome conditions. From 1.19.4 onward it can also screen approximate stronghold positions. The CPU refines spawn and verifies the surviving candidates.

Search nearby biomes:

```bash
# Overworld: mushroom_fields within 2000 blocks of spawn at Y=64
mcseed-finder find --biome-near overworld:mushroom_fields:2000:64

# Nether: warped_forest or crimson_forest within 512 blocks of Nether spawn projection at Y=32..96
mcseed-finder find --biome-near nether:warped_forest,crimson_forest:512:32..96

# Sulfur caves added in 26.2
mcseed-finder check 0 --mc-version 26.2 --biome-near overworld:sulfur_caves:1024:-64..64

# 26.3 forest and camp, both measured from spawn
mcseed-finder find --mc-version 26.3 --structure-near abandoned_camp:384 \
  --biome-near overworld:dappled_forest:512:64 --count 3

# Ice caves at Y=-16 in the default release
mcseed-finder find --biome-near overworld:ice_caves:512:-16 --count 3

# End: end_city within 500 blocks of the first post-dragon End gateway outer-island exit
mcseed-finder find --structure-near end_city:500
```

CLI filter rules:

- `--spawn-biome BIOME[,BIOME]`: comma-separated entries mean "any of".
- `--biome-near DIMENSION:BIOME[,BIOME]:RADIUS[:Y|Y_MIN..Y_MAX]`.
- `--structure-near STRUCTURE[,STRUCTURE]:RADIUS`: the structure determines its dimension; Overworld defaults to spawn, Nether defaults to `floor(spawn / 8)`, and the End uses the first gateway exit where available, otherwise the origin.
- `--piece-near STRUCTURE:PIECE[,PIECE]:RADIUS`: comma-separated entries mean "any piece"; `--substructure-near` is an alias. Radius is measured against the parent structure origin, and hits report both the piece coordinates and parent origin.
- `--stronghold-eyes EYES|MIN..MAX`: selects the nearest stronghold to the anchor following vanilla Eye of Ender rules and filters on preset eyes in the portal frame; `--end-portal-eyes` is an alias.
- Repeatable CLI flags combine with logical AND.
- Sequential mode uses the half-open interval `[start, end)`; each batch merges results in traversal order so different thread counts return the same lowest matching seeds.
- `find --random` uses a pseudorandom full permutation over the signed 64-bit seed space without repeats. When `--random-seed` is omitted, a key is generated and printed immediately to stderr; reusing the same key and conditions reproduces the exact result order.
- Passing `--random` on the command line overrides `start`/`end` in a JSON config file, making it easy to reuse filter configs written for sequential search. A JSON config that sets `"random": true` itself must not also contain `start`/`end`.
- `--count N` sets the target number of matches. In random mode, omitting `--max-attempts` continues until `--count` matches are found (or theoretically all $2^{64}$ seeds are exhausted); press Ctrl+C at any time to stop.
- `--threads N` controls parallelism and defaults to `available_parallelism`. Worker threads and their worldgen contexts are reused throughout the search; in GPU mode, `--threads` mainly affects surface spawn refinement and final verification of coarse survivors, with dynamic sharding allowing idle cores to pick up long-tail chunks.
- `--batch-size` controls GPU batching, progress refresh, and stop-check granularity (default `4096`). Larger batches can increase memory use and stop latency. Compare batch sizes with a fixed `--random-seed` and `--max-attempts`, or use `--auto-tune`.
- `--accelerator auto|cpu|cuda|rocm` selects the search backend. `auto` is the default; explicitly selecting `cuda` or `rocm` fails loudly if the backend was not compiled, no device is available, or no predicates can be safely offloaded.
- `--gpu-device INDEX` selects the GPU device (default `0`); it cannot be combined with `--accelerator cpu`. The active version declares GPU spawn capability via `native/version.c`, so unsupported future profiles safely fall back to CPU without hardcoding version strings in Rust.
- `--format jsonl` produces newline-delimited JSON for downstream tools. `check` on mismatch and `find` with zero matches exit with code `1`; argument or runtime errors exit with code `2`.

## Warmup and automatic tuning

`find` enables `--auto-tune` by default, warming up first and selecting threads, batch size, and GPU memory budget by measured filter throughput. Pass `--auto-tune=false` (or set `"auto_tune": false` in JSON) for short searches or fixed-parameter runs; standalone `--warmup` stays off when `--auto-tune` is disabled.

```bash
mcseed-finder find --auto-tune=false --warmup-seeds 64 --spawn-biome forest --end 1000
mcseed-finder find --gpu-memory-limit-mb 256 --config examples/cross_dim_26_4_1_speedrun.json
python3 scripts/autotune.py --backend cpu --spawn-biome plains --end 1000 --run
python3 scripts/autotune.py --backend rocm --config examples/cross_dim_26_2_speedrun.json \
  --threads-range 2:4 --batch-sizes 2048,8192 --gpu-memory-limits-mb 64,256 \
  --warmup-seeds 64 --probe-seconds 0.5 --out-json docs/benchmarks/tune.json
```

| find option | JSON search key | Behavior |
|---|---|---|
| `--warmup` | `warmup` | Warm up on a separate window when `--auto-tune=false`. Use `--warmup=false` to disable configured warmup. |
| `--warmup-seeds N` | `warmup_seeds` | Set the warmup count and enable warmup unless explicitly disabled. |
| `--auto-tune` | `auto_tune` | On by default. Always warms up and can replace manual thread and batch settings. Disable with `--auto-tune=false`. |
| `--gpu-memory-limit-mb N` | `gpu_memory_limit_mb` | Limit allocations across all GPU stages in MiB. Omit for available device memory. |

CLI values take precedence. Switches accept booleans and both counts accept integers from 1 through 4294967295. The tuner uses up to the available parallelism and sizes batches from the warmup rate, up to 16384 on CPU or 65536 on GPU. Trials target 150 ms each. After three seconds the tuner stops starting trials and lets in-flight batches finish. Warmup and winning settings go to stderr. The timed search starts from the original range or random key with fresh counters and results.

The standalone script uses the Python standard library. It builds a release binary by default or accepts a matching build via `--binary PATH`. Each trial warms up in process. The script compares batch sizes and memory budgets first, then varies threads for the winning pair. Use a comma list or inclusive `MIN:MAX[:STEP]` for `--threads-range`. The configured or CLI memory cap bounds the candidate list. The script prints a throughput ranking, a reusable command and a JSON `search` fragment. The default report path is `docs/benchmarks/autotune_<backend>.json`. With `--run` it executes the winner and sends tuning output to stderr.

## JSON Configuration

Use JSON for complex condition trees. CLI filter flags are appended to `conditions` from the config file:

```bash
mcseed-finder find --config examples/village_and_nether.json
mcseed-finder check 0 --config examples/village_and_nether.json --format jsonl
mcseed-finder find --config examples/random_search.json
mcseed-finder find --config examples/village_blacksmith.json
mcseed-finder find --config examples/stronghold_eyes.json
```

Pass a linked path to `find --config` from the repository root. The three camp presets request three matches in up to 10,000 attempts. The other presets in this table request five in up to one million. Each uses a fixed random key. All conditions in a row must hold. Radii are in blocks from spawn, its Nether projection, or the first End gateway's outer-island exit. A camp and a biome can lie in different directions from spawn.

```bash
mcseed-finder find --config examples/cross_dim_26_4_1_speedrun.json
mcseed-finder check 6862136637629353575 --config examples/cross_dim_26_4_1_speedrun.json --format jsonl
mcseed-finder find --config examples/ice_caves_camp_26_4_1.json --max-attempts 64
```

| Release and preset | Overworld | Nether | End |
| --- | --- | --- | --- |
| [26.4.1 speedrun](examples/cross_dim_26_4_1_speedrun.json) | Village blacksmith 384 | Bastion 160, fortress 192 | End city with ship 512 |
| [26.4.1 ice cave expedition](examples/ice_caves_camp_26_4_1.json) | Abandoned camp 256, ice caves 512 (Y=−32…0) | — | — |
| [26.4 ice cave survey](examples/ice_caves_camp_26_4.json) | Abandoned camp 384, ice caves 512 (Y=−16) | — | — |
| [26.3 forest camp](examples/dappled_forest_camp_26_3.json) | Abandoned camp 384, dappled forest 512 (Y=64) | — | — |
| [26.2 speedrun](examples/cross_dim_26_2_speedrun.json) | Village blacksmith 384 | Bastion 160, fortress 192 | End city with ship 512 |
| [26.2 nearest stronghold](examples/spawn_blacksmith_stronghold_26_2.json) | Village blacksmith 512, ruined portal 256, at least 3 eyes in the nearest stronghold | — | — |
| [1.21.1 trials](examples/cross_dim_1_21_1_all_in_one.json) | Village and trial chambers within 384 each | Bastion 160 | End city 512 |
| [1.20.1 survival](examples/cross_dim_1_20_1_survival.json) | Village blacksmith 512, cherry grove 1024 (Y=64) | Bastion 192 | End city 512 |
| [1.16.5 FSG](examples/speedrun_1_16_5_fsg.json) | Village and ruined portal within 256 each | Bastion 128, fortress 160 | End city 512 |
| [1.12.2 classic cross-dimension](examples/legacy_1_12_2_blacksmith_end.json) | Legacy village blacksmith 384 | Fortress 256 | End city 512 |
| [1.7.10 classic start](examples/legacy_1_7_10_classic.json) | Legacy village blacksmith and desert pyramid within 512 each | Fortress 256 | — |

Basic format:

```json
{
  "version": "26.4.1",
  "search": {
    "start": 0,
    "end": 1000000,
    "results": 5,
    "threads": 8,
    "batch_size": 4096,
    "accelerator": "auto"
  },
  "conditions": [
    {
      "type": "spawn_biome",
      "any_of": ["plains", "forest"]
    },
    {
      "type": "structure_near",
      "any_of": ["village"],
      "radius": 1024,
      "min_count": 1
    },
    {
      "type": "structure_piece_near",
      "structure": "village",
      "any_of": ["blacksmith"],
      "anchor": "spawn",
      "radius": 1024,
      "min_count": 1
    },
    {
      "type": "stronghold_eyes",
      "anchor": "spawn",
      "min_eyes": 3,
      "max_eyes": 12
    },
    {
      "type": "biome_near",
      "dimension": "overworld",
      "any_of": ["mushroom_fields"],
      "anchor": "spawn",
      "radius": 2000,
      "y": 64
    }
  ]
}
```

`search.accelerator` accepts `auto`, `cpu`, `cuda`, `rocm` (plus alias `hip`), and `search.gpu_device` is an optional non-negative device index. CLI flags override JSON values.

Random mode can also be configured in JSON (cannot be combined with `start`/`end` inside JSON):

```json
{
  "search": {
    "random": true,
    "random_seed": 20260725,
    "max_attempts": 100000000,
    "results": 5,
    "threads": 12,
    "batch_size": 4096
  }
}
```

Supported conditions:

- `spawn_biome`: field `any_of`.
- `biome_near`: fields `dimension`, `any_of`, `radius`, optional `anchor`, `y` or `y_min`/`y_max`, `min_count`, `max_count`.
- `structure_near`: fields `any_of`, `radius`, optional `dimension`, `anchor`, `min_count`, `max_count`.
- `structure_piece_near` (alias `substructure_near`): fields `structure`, `any_of`, `radius`, optional `anchor`, `min_count`, `max_count`. Counts matching piece instances rather than parent structures.
- `stronghold_eyes`: optional `anchor`, `eyes`, `min_eyes`, `max_eyes`. `eyes` specifies an exact count and cannot be combined with range fields; defaults to `0..=12` anchored at `spawn`.
- `all` / `any`: field `conditions`, arbitrarily nestable.
- `not`: field `condition`.

`anchor` can be `origin`, `spawn`, `nether_spawn`, `end_gateway`, or custom coordinates such as `{"x": 1200, "z": -300}`. `end_gateway` refers to the outer-island exit linked to the first main-island End gateway created after the first Ender Dragon kill (alias `end_gateway_exit`). End conditions use this anchor where available and default to `origin` otherwise. Explicit `origin` always selects `(0, 0)`. Use `min_count: 0, max_count: 0` to express "must not appear within radius". Config parsing uses strict field validation (`deny_unknown_fields`), so typos fail immediately.

### Combining conditions

Write nested `all`, `any` and `not` conditions in the order you want to read them in the report. No preset or manual cost ordering is required. `find` derives conservative necessary conditions and builds a sequence of GPU and CPU filters. For example, if every alternative requires a village, the planner can check for a village start before generating any layouts.

During the search, the CPU shares climate samples, structure starts and stronghold locations across conditions for the same seed. It adjusts the order of checks within `all` using measured cost and rejection rate. The GPU can reorder independent stages and periodically retry stages it paused for low yield. Use `--progress` to see order changes and pauses. This feedback runs even with `--warmup=false` and `--auto-tune=false`. Matches, traversal order and the declared order of report fields stay the same.

For cave searches, specify `y` for one height or `y_min` and `y_max` for an inclusive interval. The GPU uses these bounds to rule out impossible cells. For eligible single-biome queries the CPU reuses the coarse grid and skips the prefix already ruled out by the GPU. See the [GPU guide](docs/GPU.md#cave-grids-and-sample-reuse) for limits.

## Scope & Accuracy

`list structures` lists 23 structure families in 26.4.1, including `abandoned_camp`, `village`, `desert_pyramid`, `igloo`, `jungle_pyramid`, `swamp_hut`, `pillager_outpost`, `ancient_city`, `monument`, `mansion`, `buried_treasure`, `mineshaft`, `ruined_portal`, `ruined_portal_nether`, `shipwreck`, `ocean_ruin`, `fortress`, `bastion_remnant`, `nether_fossil`, `end_city`, `stronghold`, `trail_ruins`, and `trial_chambers` (with separate Overworld and Nether names for ruined portals).

- Biome scans iterate Minecraft's 4×4×4 noise biome cells; circular radii use horizontal block distance. Multi-Y ranges inspect every intersecting biome cell.
- Spawn lookup uses climate fitness from 1.18 onward and a biome search with the original RNG state on earlier releases. After surface refinement, the spawn biome is sampled at block resolution at the computed approximate surface Y so underground cave biomes are not mistaken for surface spawn. Because full block chunks are not generated, rare seeds may differ slightly in final surface block position.
- Most structures run random placement, biome checks, and implemented terrain availability checks. Desert pyramids, jungle temples, and woodland mansions use approximate surface height checks; ruined portals and Nether fossils may still fail in-game due to full chunk terrain. `list structures` shows the accuracy tier per entry.
- Both `structure_near` and `structure_piece_near` measure village distance to the start chunk origin. A piece filter counts each matching component once, even if several selectors match it. The report includes its own coordinates and `parent_position`.
- `stronghold_eyes` checks 3 strongholds before 1.9 and 128 thereafter. It selects the nearest by chunk-center distance and uses Cubiomes for portal-room generation. For 1.12.2 and earlier the bridge uses an unsalted population seed. Treat these legacy eye counts as estimates. In JSON output, `eye_count` is `0..12` and `eye_mask` is the 12-bit frame mask representing initial world generation before player interaction.
- `end_gateway` reproduces the seed-determined order of all 20 main-island End gateways, picks the first one created after the initial dragon kill, and walks End island/surface noise to find its linked outer-island gateway coordinates—including the vanilla temporary-island fallback if all 16 ray steps find no usable chunk. Distance comparisons use the outer-island gateway's horizontal coordinates; the remaining 19 gateways from dragon respawns do not participate in this anchor.
- Searches target the default world type; Large Biomes, datapack-altered worldgen, and custom dimensions are not supported.

### Village pieces

All 12 Jigsaw releases use versioned template pools, dimensions and connectors for plains, desert, savanna, snowy and taiga villages. The generator follows the Java random sequence for rotation, placement, collisions and fallback pools. The table counts exact names separately from the 35 groups.

| Release | Template and feature names | Layout rules |
|---|---:|---|
| 1.16.5 | 490 | Fastutil pool shuffle consumes a final draw for a one-item range. The surface callback returns Y=64. |
| 1.18.2 | 490 | Same shuffle, with its own connectors and a terrain-noise surface estimate. |
| 1.19.4, 1.20.1 | 491 | Adds `village/desert/camel_spawn`. Pool shuffle omits the final draw. Connectors use shuffled order and pieces use a FIFO queue. |
| 1.20.6 | 491 | Uses updated camel connectors, selection priority and placement priority. Seed 53 places the camel at X=−392, compared with −391 in 1.20.1. |
| 1.21.1, 1.21.4, 1.21.11, 26.2 | 491 | Retains priorities and clips placement space to the dimension's height limits. |
| 26.3, 26.4, 26.4.1 | 491 | Keeps height clipping and priorities. The Jigsaw extractor reads palette fields `id` and `properties` alongside the older `Name` and `Properties` schema. |

`WORLD_SURFACE_WG` is approximate in all 12 Jigsaw releases. Surface height can affect Y and subsequent branches. For example, `village/plains/houses/plains_weaponsmith_1` selects one exact template. The following groups cover multiple templates or provide aliases.

| Jigsaw category | Groups |
|---|---|
| Buildings | `house`, `profession_house`, `residential`, `small_house`, `medium_house`, `large_house` |
| Smiths | `blacksmith` / `smith` covers `armorer`, `weaponsmith` and `toolsmith` |
| Other professions | `butcher`, `cartographer`, `fisher` / `fisherman`, `fletcher`, `library` / `librarian`, `mason`, `shepherd`, `tannery` / `leatherworker`, `temple` / `cleric`, `farm` / `farmer` |
| Other pieces | `animal_pen`, `stable`, `meeting_point`, `town_center`, `street`, `terminator`, `decor`, `feature`, `zombie` |

**Legacy villages** in 1.7.10, 1.8.9 and 1.12.2 use `StructureVillagePieces`. Both parent and piece searches require more than two non-road components, including the starting well. In 1.7.10 and 1.8.9, the generator checks the 1:4 biome layer at chunk offset (8, 8) and checks each road and building footprint. The well's block biome at (2, 2) selects materials. In 1.12.2 the start can also be in taiga and roads and buildings can cross biome boundaries.

The 12 exact names below report the minimum corner of each bounding box. Types and horizontal positions are exact. Y precedes terrain adjustment. The three releases share 20 groups. In 1.12.2, `zombie` also matches every component of an abandoned village.

| Exact legacy names | Groups |
|---|---|
| `village/blacksmith`, `village/butcher`, `village/library`, `village/church` | `blacksmith` / `smith`, `butcher`, `library` / `librarian`, `church` / `temple` / `cleric`. Together these form `profession_house`. |
| `village/house_small`, `village/house_large`, `village/wood_hut` | `small_house`, `large_house`, `wood_hut` form `residential`. The `house` group combines both building rows. |
| `village/field_small`, `village/field_large` | `farm` / `farmer` |
| `village/well`, `village/road`, `village/lamp` | `well`, `road` / `street`, `lamp` |

### Other structure pieces

These examples use 26.4.1. Run `list pieces --structure STRUCTURE` for the selected release.

- Shipwrecks: `full`, `front`, `back`, `with_mast`, `intact`, `damaged` groups and all 20 template variants; buried treasure supports `buried_treasure/chest`.
- Nether fortresses, strongholds, and End cities: all piece types provided natively, plus common groups such as `blaze_spawner`, `nether_wart_room`, `portal_room`, `library`, and `ship`.
- Igloos, desert pyramids, jungle temples, swamp huts, and known Overworld/Nether ruined portal templates are queryable.
- Pillager outposts currently expose only the watchtower, and bastion remnants expose the 4 natively implemented core pieces; both are marked `partial` in `list pieces`. Abandoned camps, mineshafts, woodland mansions, ocean monuments, ocean ruins, ancient cities, trail ruins, trial chambers, and Nether fossils currently support parent-structure search only.

### GPU prefiltering

The GPU can screen 20 random-region families in 26.2 and 21 from 26.3 onward, including `abandoned_camp`. It also checks approximate stronghold rings. Mineshafts stay on the CPU. The planner uses required positive structures, parent placements for piece searches, and compatible `spawn_biome` and `biome_near` climate bounds. The CPU verifies the full expression, including exclusions.

For spawn-dependent structures, the GPU starts with a bound around the origin, then narrows the search around the outer and inner estimates. It checks whether the same spawn can satisfy both Overworld and Nether radii. For End cities it screens possible gateway exits and the four foundation heights. The CPU verifies the terrain, actual gateway exit and pieces. See [GPU acceleration](docs/GPU.md) for the bounds and version rules.

For long-term playthrough seeds, save witness coordinates with `check` and do one final confirmation in the selected vanilla release.

## Testing

Run `python3 scripts/benchmark.py --suite latest --backend cpu --tag local` to build in release mode and test five 26.x cases. Use `rocm` or `cuda` for a GPU build. The default suite is `core` (8 cases). `--suite all` also runs `isolated` (10), `mixed` (6) and `latest` (5), for 29 distinct cases. Each command pins `--mc-version` to the case name, including all 26.2 cases. See the [benchmark table](docs/OPTIMIZATIONS.md#benchmarks) for fixed windows and outputs.

Each timed run warms up in the same process on one eighth of its window size, bounded to 1–64 seeds. Use `--warmup-seeds N` for a fixed count or `--no-warmup` to disable it. JSON records the switch, default cap or override and the actual `warmup_seeds` and `warmup_s` per run. Search timings exclude warmup and `wall_s` subtracts the warmup time.

```bash
cargo test --offline
cargo clippy --all-targets --offline -- -D warnings
python3 -m unittest tests/test_autotune.py tests/test_benchmark.py
sh scripts/test-native-sanitizer.sh

# Additional GPU variant verification when the corresponding SDK is installed
cargo test --offline --features cuda
cargo test --offline --features rocm
```

`scripts/test-native-sanitizer.sh` requires Clang and checks both the C worldgen bridge and shared GPU placement reference under AddressSanitizer and UndefinedBehaviorSanitizer (with LeakSanitizer enabled by default; set `MCSEED_ASAN_DETECT_LEAKS=0` if running under `ptrace` where LSan cannot attach). Tests cover strict config validation, name registries, deterministic village blacksmith/house layouts, shipwreck and buried treasure pieces, first End gateway outer-island exits, nearest stronghold portal eye masks, stronghold pruning parity against full scans, 26.x biome boundaries, new biomes and distant End terrain, CPU/GPU staged spawn parity, conservative outer-anchor colocation filtering, pipeline mask ordering, gap-free/duplicate-free dynamic sharding, all structure families, pair colocation prefiltering, negative-coordinate Nether projection, parallel search ordering, full-space random permutation, cross-thread/cross-batch consistency, GPU conservativeness and device kernel parity, CLI JSON output, and known seed regression values.

## Extending Minecraft Versions

Register a release in `VERSIONS` in `native/version.c`. The first entry supplies the default. `mcseed_version_id_from_name` and `mcseed_version_at` provide the runtime ID and profile. Use `mcseed_context_create_for_version` for one immutable release per worker. Persist the public release name. Verify Cubiomes and GPU parity before enabling any new estimator.

For modern villages, add the generated include and register its `McJigsawData` in `mcjigsaw_village_data` in `native/jigsaw.c`. The lookup uses the exact dataset name. For villages up to 1.13, register separate selectors and a generator in `village_provider` in `native/bridge.c`. The generator fills `village_buffer` and returns a piece count. The bridge handles parent scans, matching and reporting.

Regenerate all 12 village datasets together with JDK 17 or newer. Place trusted official client JARs in `VERSION/.artifacts/client.jar` under the source root. For 1.16.5 and 1.18.2 the extractor also runs `server.jar` from the same directory. For 1.16.5 it also reads `server_mappings.txt`.

```bash
python3 tools/extract_jigsaw.py \
  --sources /path/to/sources \
  --version 26.4.1 26.4 26.3 26.2 1.21.11 1.21.4 1.21.1 1.20.6 1.20.1 1.19.4 1.18.2 1.16.5 \
  --output native/generated
```

Include tables in descending release order so older releases can reuse identical arrays from newer ones. Builds, tests and searches only need the checked-in metadata.

## Third-Party Code

The world generation core is based on an active MIT-licensed fork of Cubiomes. Pinned upstream origin, commit, and license notices are documented in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) and `vendor/cubiomes/LICENSE`.
