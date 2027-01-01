#ifndef MCSEED_LEGACY_VILLAGE_H
#define MCSEED_LEGACY_VILLAGE_H

#include "finders.h"

/* The first nine entries follow StructureVillagePieces' weight list order. */
enum McLegacyVillagePiece {
    LV_HOUSE_SMALL,
    LV_CHURCH,
    LV_LIBRARY,
    LV_WOOD_HUT,
    LV_BUTCHER,
    LV_FIELD_LARGE,
    LV_FIELD_SMALL,
    LV_BLACKSMITH,
    LV_HOUSE_LARGE,
    LV_WELL,
    LV_ROAD,
    LV_LAMP,
    LV_PIECE_COUNT,
    LV_ZOMBIE = 1u << LV_PIECE_COUNT,
};

typedef struct McSeedBiomeCache {
    int *data;
    size_t capacity;
} McSeedBiomeCache;

int *mcseed_biome_buffer(McSeedBiomeCache *cache, const Generator *g, Range area);

/* A zero mask and zero limit request start validity only. With a nonzero
 * mask the scan may discard layouts that cannot contain any matching type.
 * Pass the cached 1:4 biome at chunk offset (8,8), or none to sample it
 * after the weight draw. The caller owns the reusable biome buffer. */
int mcseed_scan_legacy_village(
    const Generator *generator, Pos parent, Piece *pieces, int capacity,
    StructureVariant *variant, McSeedBiomeCache *cache, int start_biome, uint16_t mask, uint64_t limit
);

/**
 * Generate MapGenVillage.Start for a viable chunk origin in a seeded Overworld.
 * Piece.pos is the minimum corner of the original, inclusive bounding box.
 * X/Z and type are exact. Y precedes the terrain adjustment during decoration.
 * Returns zero for invalid starts and a negative value on error or overflow.
 */
int mcseed_generate_legacy_village(
    const Generator *generator, Pos parent,
    Piece *pieces, int capacity, StructureVariant *variant
);

#endif
