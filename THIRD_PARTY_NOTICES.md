# Third-party notices

English | [简体中文](THIRD_PARTY_NOTICES.zh-CN.md) | [Back to README](README.md)

## Cubiomes

- Project: `xpple/cubiomes`, an actively maintained fork of `Cubitect/cubiomes`
- Source: <https://github.com/xpple/cubiomes>
- Vendored commit: `beb97a3ccd6e88dfaffd1362b681975eec0dc7cd`
- Commit date: 2026-12-31
- Local path: `vendor/cubiomes/`
- License: MIT; the original license text is preserved at `vendor/cubiomes/LICENSE`

The snapshot supplies the climate trees for 26.2 (sulfur caves), 26.3 (dappled forest) and 26.4 (ice caves). Releases 26.4 and 26.4.1 share a generator. MCSeed Finder uses upstream Nether fossil placement and biome validation. Abandoned camps use random spread and a biome check at the rotated tent center. Camp pieces are omitted because upstream only estimates their positions.

[Local patches](vendor/cubiomes/UPSTREAM.md) correct the 26.2 tree indices and sulfur cave limits, reproduce 26.3+ float biome sampling, preserve the End gateway ray and fallback behavior, and adapt the library for ISO C11 and MSVC. CPU and GPU spawn estimates use the same double-precision ranking. GPU climate filters allow for the difference between double samples and float biome evaluation.

The upstream snapshot also carries an MIT-licensed loot helper by ScriptLine under `vendor/cubiomes/loot/`; its license is preserved as `LICENSE_loot_library.h.txt`. That directory embeds MIT-licensed cJSON by Dave Gamble and contributors, with the full notice preserved at the top of `loot/cjson/cJSON.c` and `cJSON.h`. MCSeed Finder does not compile or call the loot helper, but keeps the complete upstream source snapshot and notices intact.

## Minecraft village metadata

`tools/extract_jigsaw.py` derives the twelve `native/generated/village_*.inc` files from the corresponding Minecraft Java Edition client JARs. The 1.18.2 and 1.16.5 pool registries also use official server JARs. The 1.16.5 extraction requires official server mappings. It reads both the original `Name` / `Properties` palette keys and the `id` / `properties` keys used since 26.3. Each file records SHA-256 hashes of its inputs.

The metadata includes resource identifiers, weights, projections, template dimensions and Jigsaw connector properties. It excludes block palettes, blocks, entities, loot tables, full structure templates, class files, decompiled source code and mappings. The three legacy village layouts use procedural generation in `native/legacy_village.c`.

Minecraft is a trademark of Mojang Studios. This project is not an official Mojang or Microsoft project. Neither Minecraft JARs, game source code, nor `sources/` are used as build, test, or runtime inputs, nor are they packaged with the crate.
