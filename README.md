# MCSeed Finder

English | [简体中文](README.zh-CN.md)

A pure command-line seed finder currently targeting Minecraft Java Edition **26.2**. It filters seeds by spawn biome, nearby biomes, structures across all three dimensions, and specific pieces inside structures—such as village blacksmiths and house variants, shipwreck types, buried treasure chests, preset Eyes of Ender in the nearest stronghold portal, or End ships. Searches use multithreaded CPU by default and optionally accelerate on Linux x86_64 with CUDA or ROCm/HIP.

The world generation core lives alongside the project under `vendor/cubiomes/` and is compiled statically at build time. Building, running, and testing never read `sources/`, Minecraft JARs, game installation directories, or any other Git-ignored inputs.

## Building

Requires a Rust toolchain and a C11-compatible C compiler:

```bash
cargo build --release
./target/release/mcseed-finder --help
```

The first build fetches generic Rust dependencies from crates.io. The Minecraft world generation implementation is already included in the repository and does not download game files at build or runtime.

The default build has no GPU SDK dependencies. On Linux x86_64, you can build a GPU variant for your platform; the two features are mutually exclusive:

```bash
# NVIDIA: requires CUDA Toolkit (nvcc)
cargo build --release --features cuda

# AMD: requires ROCm HIP SDK (hipcc)
cargo build --release --features rocm
```

The build script looks up `nvcc`/`hipcc` from `PATH`, and also honors `NVCC` or `HIPCC`. GPU builds keep the full CPU search path; the default `--accelerator auto` enables the compiled backend when safe offloaded predicates exist and a device is available, or explains why and falls back to CPU. See the [GPU Acceleration Guide](docs/GPU.md) for full build requirements, pipeline details, and tuning advice.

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

The GPU first runs a spawn-free colocation prefilter on shared-spawn structure predicates, then executes exact spawn estimation in batches: each seed is processed by a 256-thread workgroup with climate noise octaves and two-stage candidate coordinates computed in parallel on the device. Spawn-anchored predicates are then coarse-filtered with strictly expanded radii; modern concentric-ring strongholds also compute 128 approximate positions and safe error envelopes on the GPU. The CPU runs surface spawn refinement only for coarse survivors while the GPU processes the next batch, followed by exact-radius GPU prefiltering. Multithreaded CPU workers still perform full verification for biome lookup, terrain, and Jigsaw pieces, so approximate positions or placement candidates are never reported directly as matches.

Search nearby biomes:

```bash
# Overworld: mushroom_fields within 2000 blocks of spawn at Y=64
mcseed-finder find --biome-near overworld:mushroom_fields:2000:64

# Nether: warped_forest or crimson_forest within 512 blocks of Nether spawn projection at Y=32..96
mcseed-finder find --biome-near nether:warped_forest,crimson_forest:512:32..96

# Sulfur caves added in 26.2
mcseed-finder check 0 --biome-near overworld:sulfur_caves:1024:-64..64

# End: end_city within 500 blocks of the first post-dragon End gateway outer-island exit
mcseed-finder find --structure-near end_city:500
```

CLI filter rules:

- `--spawn-biome BIOME[,BIOME]`: comma-separated entries mean "any of".
- `--biome-near DIMENSION:BIOME[,BIOME]:RADIUS[:Y|Y_MIN..Y_MAX]`.
- `--structure-near STRUCTURE[,STRUCTURE]:RADIUS`: the structure determines its dimension; Overworld defaults to spawn, Nether defaults to `floor(spawn / 8)`, and End defaults to the outer-island exit of the first gateway created after the first Ender Dragon kill.
- `--piece-near STRUCTURE:PIECE[,PIECE]:RADIUS`: comma-separated entries mean "any piece"; `--substructure-near` is an alias. Radius is measured against the parent structure origin, and hits report both the piece coordinates and parent origin.
- `--stronghold-eyes EYES|MIN..MAX`: selects the nearest stronghold to the anchor following vanilla Eye of Ender rules and filters on preset eyes in the portal frame; `--end-portal-eyes` is an alias.
- Repeatable CLI flags combine with logical AND.
- Sequential mode uses the half-open interval `[start, end)`; each batch merges results in traversal order so different thread counts return the same lowest matching seeds.
- `find --random` uses a pseudorandom full permutation over the signed 64-bit seed space without repeats. When `--random-seed` is omitted, a key is generated and printed immediately to stderr; reusing the same key and conditions reproduces the exact result order.
- Passing `--random` on the command line overrides `start`/`end` in a JSON config file, making it easy to reuse filter configs written for sequential search. A JSON config that sets `"random": true` itself must not also contain `start`/`end`.
- `--count N` sets the target number of matches. In random mode, omitting `--max-attempts` continues until `--count` matches are found (or theoretically all $2^{64}$ seeds are exhausted); press Ctrl+C at any time to stop.
- `--threads N` controls parallelism and defaults to `available_parallelism`. Worker threads and their worldgen contexts are reused throughout the search; in GPU mode, `--threads` mainly affects surface spawn refinement and final verification of coarse survivors, with dynamic sharding allowing idle cores to pick up long-tail chunks.
- `--batch-size` controls GPU batching, progress refresh, and stop-check granularity (default `4096`). The spawn pipeline caches noise states for outer candidates, so very large batches substantially increase VRAM usage without guaranteeing higher throughput; benchmark short fixed-seed runs at `10000`, `20000`, `40000`, etc. On a 10 GB RX 6750 GRE, heavy spawn-aware combinations peaked around `40000`, while `120000` was slightly slower with higher stop latency.
- `--accelerator auto|cpu|cuda|rocm` selects the search backend. `auto` is the default; explicitly selecting `cuda` or `rocm` fails loudly if the backend was not compiled, no device is available, or no predicates can be safely offloaded.
- `--gpu-device INDEX` selects the GPU device (default `0`); it cannot be combined with `--accelerator cpu`. The active version declares GPU spawn capability via `native/version.h`, so unsupported future profiles safely fall back to CPU without hardcoding version strings in Rust.
- `--format jsonl` produces newline-delimited JSON for downstream tools. `check` on mismatch and `find` with zero matches exit with code `1`; argument or runtime errors exit with code `2`.

## JSON Configuration

Use JSON for complex condition trees. CLI filter flags are appended to `conditions` from the config file:

```bash
mcseed-finder find --config examples/village_and_nether.json
mcseed-finder check 0 --config examples/village_and_nether.json --format jsonl
mcseed-finder find --config examples/random_search.json
mcseed-finder find --config examples/village_blacksmith.json
mcseed-finder find --config examples/stronghold_eyes.json
```

Basic format:

```json
{
  "version": "26.2",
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

`anchor` can be `origin`, `spawn`, `nether_spawn`, `end_gateway`, or custom coordinates such as `{"x": 1200, "z": -300}`. `end_gateway` refers to the outer-island exit linked to the first main-island End gateway created after the first Ender Dragon kill (alias `end_gateway_exit`). End conditions default to it when `anchor` is omitted; specify `origin` to anchor at `(0, 0)`. Use `min_count: 0, max_count: 0` to express "must not appear within radius". Config parsing uses strict field validation (`deny_unknown_fields`), so typos fail immediately.

## Scope & Accuracy

`list structures` lists all 22 built-in structure families of 26.2: `village`, `desert_pyramid`, `igloo`, `jungle_pyramid`, `swamp_hut`, `outpost`, `ancient_city`, `monument`, `mansion`, `buried_treasure`, `mineshaft`, `ruined_portal`, `ruined_portal_nether`, `shipwreck`, `ocean_ruin`, `fortress`, `bastion_remnant`, `nether_fossil`, `end_city`, `stronghold`, `trail_ruins`, and `trial_chambers` (with separate Overworld and Nether names for ruined portals).

- Biome scans iterate Minecraft's 4×4×4 noise biome cells; circular radii use horizontal block distance. Multi-Y ranges inspect every intersecting biome cell.
- Spawn lookup uses the 26.2 climate fitness search and approximate surface check; the spawn biome is sampled at block resolution at the computed approximate surface Y so underground cave biomes are not mistaken for surface spawn. Because full block chunks are not generated, rare seeds may differ slightly in final surface block position.
- Most structures run random placement, biome checks, and implemented terrain availability checks. Desert pyramids, jungle temples, and woodland mansions use approximate surface height checks; ruined portals and Nether fossils may still fail in-game due to full chunk terrain. `list structures` shows the accuracy tier per entry.
- Village pieces use template pool weights, bounding boxes, and Jigsaw connectors extracted from vanilla data for the target version, reproducing legacy RNG, connection priority, rotation, collision, fallback pools, and max depth. Horizontal layout and RNG sequences match 26.2; `WORLD_SURFACE_WG` uses the compiled terrain-noise approximation, so Y coordinates or downstream branches may differ in extreme terrain. `list pieces` reports this accuracy per entry.
- `stronghold_eyes` iterates the 128 concentric-ring strongholds in vanilla order, selects the nearest by chunk-center distance to the anchor, and reproduces portal-room chunk decoration RNG. In JSON output, `eye_count` is `0..12` and `eye_mask` is the 12-bit frame mask representing initial world generation before player interaction.
- `end_gateway` reproduces the seed-determined order of all 20 main-island End gateways, picks the first one created after the initial dragon kill, and walks End island/surface noise to find its linked outer-island gateway coordinates—including the vanilla temporary-island fallback if all 16 ray steps find no usable chunk. Distance comparisons use the outer-island gateway's horizontal coordinates; the remaining 19 gateways from dragon respawns do not participate in this anchor.
- Searches target the default world type; Large Biomes, datapack-altered worldgen, and custom dimensions are not supported.

Currently queryable structure pieces:

- Villages: `blacksmith`, `house`, `profession_house`, `residential`, all villager professions (accepting both profession and building names such as `librarian`/`library`, `cleric`/`temple`), farms, animal pens, stables, small/medium/large houses, meeting points, streets, decorations, zombie village groups, plus 491 exact template/feature names.
- Shipwrecks: `full`, `front`, `back`, `with_mast`, `intact`, `damaged` groups and all 20 template variants; buried treasure supports `buried_treasure/chest`.
- Nether fortresses, strongholds, and End cities: all piece types provided natively, plus common groups such as `blaze_spawner`, `nether_wart_room`, `portal_room`, `library`, and `ship`.
- Igloos, desert pyramids, jungle temples, swamp huts, and known Overworld/Nether ruined portal templates are queryable.
- Pillager outposts currently expose only the watchtower, and bastion remnants expose the 4 natively implemented core pieces; both are marked `partial` in `list pieces`. Mineshafts, woodland mansions, ocean monuments, ocean ruins, ancient cities, trail ruins, trial chambers, and Nether fossils currently support parent-structure search only.

You don't need to guess names: run `mcseed-finder list pieces --structure STRUCTURE` to see every supported group and exact piece name.

GPU prefiltering covers the 20 random-region placement structure families in the registry plus modern concentric-ring strongholds; mineshafts stay on the CPU. Queries requiring spawn use a staged pipeline: first a strict origin-envelope prefilter, then a 64-thread outer spawn kernel eliminating seeds via the 649/84-block version bounds and same-anchor cross-dimension geometry, and finally full inner spawn estimation only for survivors—never unsafely assuming spawn is `(0, 0)`. The stronghold GPU stage evaluates only vanilla approximate rings expanded by the biome-locate margin and device math slack, leaving exact locating to Cubiomes on the CPU. `end_gateway` anchors reproduce the seed-selected first gateway direction on the GPU and expand the radius by the version profile's strict error envelope, while the CPU still computes the true outer-island terrain exit. The planner automatically extracts required positive `structure_near` predicates, required parent structures for positive `structure_piece_near`, and colocation pairs sharing a spawn anchor. `any`, `not`, and upper-bound-only exclusions are never unsafely offloaded; non-offloadable predicates always remain on the exact CPU path.

For long-term playthrough seeds, save witness coordinates with `check` and do one final confirmation in vanilla 26.2.

## Testing

```bash
cargo test --offline
cargo clippy --all-targets --offline -- -D warnings
sh scripts/test-native-sanitizer.sh

# Additional GPU variant verification when the corresponding SDK is installed
cargo test --offline --features cuda
cargo test --offline --features rocm
```

`scripts/test-native-sanitizer.sh` requires Clang and checks both the C worldgen bridge and shared GPU placement reference under AddressSanitizer and UndefinedBehaviorSanitizer (with LeakSanitizer enabled by default; set `MCSEED_ASAN_DETECT_LEAKS=0` if running under `ptrace` where LSan cannot attach). Tests cover strict config validation, name registries, deterministic village blacksmith/house layouts, shipwreck and buried treasure pieces, first End gateway outer-island exits, nearest stronghold portal eye masks, stronghold pruning parity against full scans, 26.2 biome tree index bounds and new biomes, CPU/GPU staged spawn parity, conservative outer-anchor colocation filtering, pipeline mask ordering, gap-free/duplicate-free dynamic sharding, all structure families, pair colocation prefiltering, negative-coordinate Nether projection, parallel search ordering, full-space random permutation, cross-thread/cross-batch consistency, GPU conservativeness and device kernel parity, CLI JSON output, and known seed regression values.

## Extending Minecraft Versions

The active version profile is centralized in `native/version.h`; Rust's reported version, GPU spawn algorithm, and concentric-ring stronghold parameters all read from it. Village data lives per version under `native/generated/`, and the Jigsaw query interface takes a version tag. To add a version, validate the corresponding Cubiomes version, explicitly select a compatible GPU capability profile, and generate compact metadata from a legally obtained client JAR:

```bash
python3 tools/extract_jigsaw.py \
  --jar /path/to/client.jar \
  --version 26.2 \
  --output native/generated/village_26_2.inc
```

The generated file contains only pool weights, dimensions, and connectors; register it in `native/jigsaw.c` and commit it. Neither the extraction script nor any JAR is executed or read during build, test, or runtime.

## Third-Party Code

The world generation core is based on an active MIT-licensed fork of Cubiomes. Pinned upstream origin, commit, and license notices are documented in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) and `vendor/cubiomes/LICENSE`.
