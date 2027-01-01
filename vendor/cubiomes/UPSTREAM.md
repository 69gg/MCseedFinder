# Vendored source

MCSeed Finder vendors [xpple/cubiomes at beb97a3c](https://github.com/xpple/cubiomes/commit/beb97a3ccd6e88dfaffd1362b681975eec0dc7cd) from 2026-12-31. The original MIT license is in `LICENSE`. Cargo compiles the library sources directly and excludes the upstream tests, loot library and `xradv.c` table generator. The build requires no game files or downloads. Older snapshot files such as `xrms.h` remain on disk. The library uses `xrms.c`.

## Local changes to preserve on upgrade

- Keep the corrected child indices at nodes 8533 and 8540 in `tables/btree262.h`. Check all new trees with the native smoke test. The [sulfur cave parameter limits](https://github.com/xpple/cubiomes/issues/49) follow the tree. Both search filters derive their boxes directly from the active tree.
- For [26.3+ biome sampling](https://github.com/xpple/cubiomes/issues/59), use double coordinates with float gradients, fade, interpolation, weights and interleaved octave accumulation. The CPU grid and the device use double samples with conservative margins. CPU and device spawn candidate ranking share the existing double calculation, search offsets and chunk centering. Final biome sampling uses the version-specific precision.
- From 26.4, Climate.Parameter.distance excludes the upper endpoint. The bridge translates the five spawn parameters and the alternative weirdness interval into inclusive integer bounds for both estimators. Depth has no spawn penalty. Seed 1443 exercises the change.
- Use the rotated footprint of the starting tent to sample abandoned camp biomes. The 18 pools have 6 by 8 tents at indices 3 and 8 and 8 by 8 tents elsewhere. Height varies by biome. The upstream camp loot offsets are estimates.
- Keep the 16-step End gateway rays, empty-route island fallback, wide End island slope calculation and signed stronghold coordinate multiplication. The CPU layer search shares the corrected legacy height kernel with `mapApproxHeight`.
- Use C11 constant initializers and fixed or dynamically allocated buffers in place of variable-length arrays. The MSVC x64 paths use bit-scan and population-count intrinsics. Define `CUBIOMES_XRADV_MAIN` to build the standalone table generator. The standalone sanitizer test supplies the new translation units required by its original source list.
