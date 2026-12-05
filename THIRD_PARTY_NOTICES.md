# Third-party notices

English | [简体中文](THIRD_PARTY_NOTICES.zh-CN.md) | [Back to README](README.md)

## Cubiomes

- Project: `xpple/cubiomes`, an actively maintained fork of `Cubitect/cubiomes`
- Source: <https://github.com/xpple/cubiomes>
- Vendored commit: `cf7123b3e4c9c0036e008f925cfdfab991ab7f72`
- Commit date: 2026-07-23
- Local path: `vendor/cubiomes/`
- License: MIT; the original license text is preserved at `vendor/cubiomes/LICENSE`

The vendored revision contains the Minecraft 26.2 biome parameter tree and the `sulfur_caves` biome. MCSeed Finder adds a small C ABI bridge and the missing Nether fossil structure-family placement/biome check in `native/bridge.c`. Local patches replace signed left shifts of negative stronghold chunk coordinates with equivalent 64-bit multiplication, and synchronize the End gateway helper with 26.2's full 16-step ray loops and empty-route island fallback.

The upstream snapshot also carries an MIT-licensed loot helper by ScriptLine under `vendor/cubiomes/loot/`; its license is preserved as `LICENSE_loot_library.h.txt`. That directory embeds MIT-licensed cJSON by Dave Gamble and contributors, with the full notice preserved at the top of `loot/cjson/cJSON.c` and `cJSON.h`. MCSeed Finder does not compile or call the loot helper, but keeps the complete upstream source snapshot and notices intact.

## Minecraft village metadata

`native/generated/village_26_2.inc` is compact world-generation metadata derived by `tools/extract_jigsaw.py` from a legally obtained Minecraft Java Edition 26.2 client JAR. It records only vanilla village template pool resource identifiers, weights, projections, template bounding dimensions, and Jigsaw connector properties; it does not contain block palettes, blocks, entities, loot tables, full structure templates, class files, decompiled source code, or mappings. The generated file records the SHA-256 of the input JAR for reproducibility and auditing.

Minecraft is a trademark of Mojang Studios. This project is not an official Mojang or Microsoft project. Neither Minecraft JARs, game source code, nor `sources/` are used as build, test, or runtime inputs, nor are they packaged with the crate.
