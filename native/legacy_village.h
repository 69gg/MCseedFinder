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
};

/**
 * Generate MapGenVillage.Start for a viable chunk origin in a seeded Overworld.
 * Piece.pos is the minimum corner of the original, inclusive bounding box.
 * X/Z and type are exact. Y precedes the terrain adjustment during decoration.
 * Returns zero for invalid starts and a negative value on error or overflow.
 */
int mcseed_generate_legacy_village(
    const Generator *generator, Pos parent, int viable_biome,
    Piece *pieces, int capacity, StructureVariant *variant
);

#endif
