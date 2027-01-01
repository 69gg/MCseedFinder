#ifndef MCSEED_BRIDGE_H
#define MCSEED_BRIDGE_H

#include <stddef.h>
#include <stdint.h>

#include "gpu/abi.h"
#include "version.h"

#ifdef __cplusplus
extern "C" {
#endif

typedef struct McSeedContext McSeedContext;

typedef struct McSeedHit {
    int32_t x;
    int32_t y;
    int32_t z;
    int32_t id;
} McSeedHit;

typedef struct McSeedPieceHit {
    int32_t x;
    int32_t y;
    int32_t z;
    int32_t parent_x;
    int32_t parent_z;
    int32_t eye_mask;
    const char *name;
} McSeedPieceHit;

McSeedContext *mcseed_context_create(void);
McSeedContext *mcseed_context_create_for_version(int32_t version_id);
void mcseed_context_destroy(McSeedContext *context);
/** Start a new sampling epoch, even when reusing the same seed. Exact
 * Overworld columns, structure starts, ring positions and witnesses are
 * worker-local. Version-specific climate filters survive seed changes. */
void mcseed_context_set_seed(McSeedContext *context, uint64_t seed);
/** Restore the exact horizontal spawn previously computed for this seed. */
void mcseed_context_set_spawn_anchor(McSeedContext *context, int32_t x, int32_t z);

/** A null biome_id requests only X/Z, deferring height and biome until needed.
 * A legacy estimate retains its layer map and RNG until the seed changes.
 * Ocean variants are resolved on demand before reading a coastal kernel. */
int32_t mcseed_spawn(
    McSeedContext *context,
    McSeedHit *spawn,
    int32_t *biome_id
);
/** Refine a caller-provided estimate (1.13+, independent of locateBiome RNG). */
int32_t mcseed_spawn_from_estimate(
    McSeedContext *context,
    int32_t estimate_x,
    int32_t estimate_z,
    McSeedHit *spawn,
    int32_t *biome_id
);

/** Shared CPU/device profile, with version-specific inclusive integer targets. */
int32_t mcseed_spawn_search_config(int32_t version_id, McSeedGpuSpawnConfig *config);
/** Fast spawn estimate used by the conservative two-stage GPU prefilter. */
int32_t mcseed_estimated_spawn(McSeedContext *context, McSeedHit *spawn);
/** Slow reference path used to verify optimized spawn estimation. */
int32_t mcseed_estimated_spawn_reference(McSeedContext *context, McSeedHit *spawn);
/** Cubiomes reference paths for differential tests. */
int32_t mcseed_spawn_reference(McSeedContext *ctx, McSeedHit *spawn, int32_t *biome);
int32_t mcseed_gateway_reference(McSeedContext *ctx, McSeedHit *exit);
/** Return the unoptimized viability of the city in a placement region. */
int32_t mcseed_end_city_reference(McSeedContext *ctx, int32_t rx, int32_t rz, McSeedHit *hit);
/** Number of precise biome locations in the last uncached nearest search. */
int32_t mcseed_stronghold_locates(const McSeedContext *ctx);
/** Return 1 and the strict estimate-to-final horizontal bound when available. */
int32_t mcseed_spawn_refinement_radius(int32_t version_id, uint32_t *radius);
/** Return 1 and a strict origin-to-final-spawn horizontal bound when available. */
int32_t mcseed_spawn_origin_radius(int32_t version_id, uint32_t *radius);

/** Return the linked outer-island exit of the first post-dragon End gateway. */
int32_t mcseed_first_end_gateway_exit(
    McSeedContext *context,
    McSeedHit *exit
);
/** Return 1 and the strict nominal-to-exact GPU gateway anchor bound. */
int32_t mcseed_end_gateway_gpu_margin(int32_t version_id, uint32_t *radius);

int32_t mcseed_biome_count(int32_t version_id);
const char *mcseed_biome_name_at(int32_t version_id, int32_t index);
int32_t mcseed_biome_id_at(int32_t version_id, int32_t index);
int32_t mcseed_biome_dimension_at(int32_t version_id, int32_t index);
int32_t mcseed_biome_id_from_name(int32_t version_id, const char *name);
const char *mcseed_biome_name_from_id(int32_t version_id, int32_t id);

int32_t mcseed_structure_count(int32_t version_id);
const char *mcseed_structure_name_at(int32_t version_id, int32_t index);
int32_t mcseed_structure_id_at(int32_t version_id, int32_t index);
int32_t mcseed_structure_dimension_at(int32_t version_id, int32_t index);
int32_t mcseed_structure_accuracy_at(int32_t version_id, int32_t index);
int32_t mcseed_structure_id_from_name(int32_t version_id, const char *name);
/** Return 1 when the structure has a conservative GPU placement prefilter. */
int32_t mcseed_structure_gpu_config(
    int32_t version_id,
    int32_t structure_id,
    McSeedGpuStructureConfig *config
);

int32_t mcseed_piece_count(int32_t version_id);
const char *mcseed_piece_name_at(int32_t version_id, int32_t index);
int32_t mcseed_piece_structure_id_at(int32_t version_id, int32_t index);
int32_t mcseed_piece_accuracy_at(int32_t version_id, int32_t index);
int32_t mcseed_piece_is_group_at(int32_t version_id, int32_t index);
int32_t mcseed_piece_selector_valid(int32_t version_id, int32_t structure_id, const char *name);

/**
 * Count intersecting quart cells, capped at limit. Witnesses are always
 * returned in Y/Z/X scan order, independent of the internal tile order.
 * Both Y endpoints are inclusive. Modern cave pruning bounds the whole
 * interval in quart coordinates and verifies surviving cells exactly.
 * Overlapping scans can share shifted X/Z, completed climate axes and the
 * terrain spline. Each scan applies its own grid, depth and target tests.
 * A null hits pointer requests the count and limit flag only.
 */
int32_t mcseed_find_biomes(
    McSeedContext *context,
    int32_t dimension,
    const int32_t *biome_ids,
    size_t biome_count,
    int32_t anchor_x,
    int32_t anchor_z,
    uint32_t radius,
    int32_t y_min,
    int32_t y_max,
    uint64_t limit,
    McSeedHit *hits,
    size_t hit_capacity,
    uint64_t *found,
    int32_t *limit_reached
);

/* Optional shifted cave grid for the same seed, target, disk and quart
 * heights. A null grid requests the ordinary CPU traversal. */
int32_t mcseed_find_biomes_masked(
    McSeedContext *context,
    int32_t dimension,
    const int32_t *biome_ids,
    size_t biome_count,
    int32_t anchor_x,
    int32_t anchor_z,
    uint32_t radius,
    int32_t y_min,
    int32_t y_max,
    uint64_t limit,
    McSeedHit *hits,
    size_t hit_capacity,
    uint64_t *found,
    int32_t *limit_reached,
    const uint32_t *grid_words,
    size_t word_count
);

int32_t mcseed_find_structure(
    McSeedContext *context,
    int32_t structure_id,
    int32_t anchor_x,
    int32_t anchor_z,
    uint32_t radius,
    uint64_t limit,
    McSeedHit *hits,
    size_t hit_capacity,
    uint64_t *found,
    int32_t *limit_reached
);

/**
 * Count matching pieces in structures whose start position lies within radius.
 * Selectors are validated with mcseed_piece_selector_valid before the scan.
 * A placement matching several selectors contributes once. A limited scan
 * preserves the prefix of the complete layout, including legacy validity.
 */
int32_t mcseed_find_structure_pieces(
    McSeedContext *context,
    int32_t structure_id,
    const char *const *selectors,
    size_t selector_count,
    int32_t anchor_x,
    int32_t anchor_z,
    uint32_t radius,
    uint64_t limit,
    McSeedPieceHit *hits,
    size_t hit_capacity,
    uint64_t *found,
    int32_t *limit_reached
);

/**
 * Find the stronghold selected by Eye of Ender locate logic from an anchor.
 * The returned portal-room hit includes a 12-bit End Portal eye mask.
 */
int32_t mcseed_nearest_stronghold_portal(
    McSeedContext *context,
    int32_t anchor_x,
    int32_t anchor_z,
    McSeedPieceHit *hit
);

#ifdef __cplusplus
}
#endif

#endif
