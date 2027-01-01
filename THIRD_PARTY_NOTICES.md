# Third-party notices

English | [简体中文](THIRD_PARTY_NOTICES.zh-CN.md) | [Back to README](README.md)

## Cubiomes

- Project: `xpple/cubiomes`, an actively maintained fork of `Cubitect/cubiomes`
- Source: <https://github.com/xpple/cubiomes>
- Vendored commit: `cf7123b3e4c9c0036e008f925cfdfab991ab7f72`
- Commit date: 2026-07-23
- Local path: `vendor/cubiomes/`
- License: MIT; the original license text is preserved at `vendor/cubiomes/LICENSE`

The vendored revision contains the Minecraft 26.2 biome parameter tree and the `sulfur_caves` biome. MCSeed Finder adds a small C ABI bridge and the missing Nether fossil structure-family placement/biome check in `native/bridge.c`. Local patches replace signed left shifts of negative stronghold chunk coordinates with equivalent 64-bit multiplication, and synchronize the End gateway helper with 26.2's full 16-step ray loops and empty-route island fallback. On MSVC, the local patches use stack allocations for variable-length arrays, use the x64 population-count intrinsic, remove redundant non-scalar struct casts and void-return expressions in `features/stronghold.c`, and ensure static table initializers in `finders.c` and `terrainnoise.c` are standard C11 constant expressions.

The upstream snapshot also carries an MIT-licensed loot helper by ScriptLine under `vendor/cubiomes/loot/`; its license is preserved as `LICENSE_loot_library.h.txt`. That directory embeds MIT-licensed cJSON by Dave Gamble and contributors, with the full notice preserved at the top of `loot/cjson/cJSON.c` and `cJSON.h`. MCSeed Finder does not compile or call the loot helper, but keeps the complete upstream source snapshot and notices intact.

## Minecraft village metadata

`tools/extract_jigsaw.py` derives the nine `native/generated/village_*.inc` files from the corresponding Minecraft Java Edition client JARs. The 1.18.2 and 1.16.5 pool registries also use official server JARs. The 1.16.5 extraction requires official server mappings. Each file records SHA-256 hashes of its inputs.

The metadata includes resource identifiers, weights, projections, template dimensions and Jigsaw connector properties. It excludes block palettes, blocks, entities, loot tables, full structure templates, class files, decompiled source code and mappings. The three legacy village layouts use procedural generation in `native/legacy_village.c`.

Minecraft is a trademark of Mojang Studios. This project is not an official Mojang or Microsoft project. Neither Minecraft JARs, game source code, nor `sources/` are used as build, test, or runtime inputs, nor are they packaged with the crate.
