#include "bridge.h"

#include "jigsaw.h"
#include "legacy_village.h"

#include "biomes.h"
#include "features/end_city.h"
#include "features/fortress.h"
#include "features/stronghold.h"
#include "finders.h"
#include "terrainnoise.h"
#include "util.h"
#include "tables/btree18.h"
#include "tables/btree192.h"
#include "tables/btree19.h"
#include "tables/btree20.h"
#include "tables/btree21wd.h"
#include "tables/btree215.h"
#include "tables/btree262.h"
#include "tables/btree263.h"
#include "tables/btree264.h"

#include <limits.h>
#include <math.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

enum {
    MCSEED_PIECE_BUFFER_CAPACITY = 1024,
    MCSEED_JIGSAW_BUFFER_CAPACITY = MCJIGSAW_PIECE_CAPACITY,
    MCSEED_TERRAIN_COLUMN_CACHE_SIZE = 1024,
    MCSEED_ORIGINAL_COLUMN_SLOTS = 256,
    TERRAIN_BOTTOM = -64, SEA_LEVEL = 63,
    TERRAIN_LOW = (SEA_LEVEL - TERRAIN_BOTTOM) / 8,
};

enum {
    MCSEED_ID_OUTPOST = 1,
    MCSEED_ID_JUNGLE_PYRAMID = 4,
    MCSEED_ID_DESERT_PYRAMID = 5,
    MCSEED_ID_IGLOO = 6,
    MCSEED_ID_SHIPWRECK = 7,
    MCSEED_ID_SWAMP_HUT = 8,
    MCSEED_ID_STRONGHOLD = 9,
    MCSEED_ID_FORTRESS = 12,
    MCSEED_ID_END_CITY = 14,
    MCSEED_ID_TREASURE = 15,
    MCSEED_ID_BASTION = 16,
    MCSEED_ID_VILLAGE = 17,
    MCSEED_ID_RUINED_PORTAL = 18,
    MCSEED_ID_RUINED_PORTAL_NETHER = 22,
};

enum {
    MCSEED_PIECE_EXACT = 0,
    MCSEED_PIECE_APPROXIMATE_TERRAIN = 1,
    MCSEED_PIECE_PARTIAL = 2,
};

typedef struct McSeedStructureInfo {
    int32_t id;
    int32_t cubiomes_type;
    int32_t dimension;
    int32_t accuracy;
    const char *name;
} McSeedStructureInfo;

typedef struct McSeedPieceInfo {
    int32_t structure_id;
    int32_t accuracy;
    int32_t is_group;
    const char *name;
} McSeedPieceInfo;

typedef struct McSeedTerrainColumn {
    int32_t cell_x;
    int32_t cell_z;
    uint32_t epoch;
    int top;
    uint64_t sampled;
    double depth, factor, jagged;
    double values[49];
} McSeedTerrainColumn;

/*
 * Canonical names follow Minecraft's built-in structure resource locations.
 * Entries that share one structure set (villages, ocean ruins, etc.) are
 * intentionally exposed as one searchable family.
 */
static const McSeedStructureInfo STRUCTURES[] = {
    { 1, Outpost,          DIM_OVERWORLD, 0, "pillager_outpost" },
    { 2, Mineshaft,        DIM_OVERWORLD, 0, "mineshaft" },
    { 3, Mansion,          DIM_OVERWORLD, 1, "mansion" },
    { 4, Jungle_Pyramid,   DIM_OVERWORLD, 1, "jungle_pyramid" },
    { 5, Desert_Pyramid,   DIM_OVERWORLD, 1, "desert_pyramid" },
    { 6, Igloo,            DIM_OVERWORLD, 0, "igloo" },
    { 7, Shipwreck,        DIM_OVERWORLD, 0, "shipwreck" },
    { 8, Swamp_Hut,        DIM_OVERWORLD, 0, "swamp_hut" },
    { 9, Stronghold,       DIM_OVERWORLD, 0, "stronghold" },
    {10, Monument,         DIM_OVERWORLD, 0, "monument" },
    {11, Ocean_Ruin,       DIM_OVERWORLD, 0, "ocean_ruin" },
    {12, Fortress,         DIM_NETHER,    0, "fortress" },
    {13, Nether_Fossil,    DIM_NETHER,    2, "nether_fossil" },
    {14, End_City,         DIM_END,       0, "end_city" },
    {15, Treasure,         DIM_OVERWORLD, 0, "buried_treasure" },
    {16, Bastion,          DIM_NETHER,    0, "bastion_remnant" },
    {17, Village,          DIM_OVERWORLD, 0, "village" },
    {18, Ruined_Portal,    DIM_OVERWORLD, 2, "ruined_portal" },
    {19, Ancient_City,     DIM_OVERWORLD, 0, "ancient_city" },
    {20, Trail_Ruins,      DIM_OVERWORLD, 0, "trail_ruins" },
    {21, Trial_Chambers,   DIM_OVERWORLD, 0, "trial_chambers" },
    {22, Ruined_Portal_N,  DIM_NETHER,    2, "ruined_portal_nether" },
    {23, Abandoned_Camp,   DIM_OVERWORLD, 0, "abandoned_camp" },
};

#define MCSEED_PIECE(structure, accuracy, group, piece_name) \
    {structure, accuracy, group, piece_name}

static const McSeedPieceInfo JIGSAW_GROUPS[] = {
    /* Village groups. Exact village template names come from generated data. */
    MCSEED_PIECE(MCSEED_ID_VILLAGE, MCSEED_PIECE_APPROXIMATE_TERRAIN, 1, "blacksmith"),
    MCSEED_PIECE(MCSEED_ID_VILLAGE, MCSEED_PIECE_APPROXIMATE_TERRAIN, 1, "smith"),
    MCSEED_PIECE(MCSEED_ID_VILLAGE, MCSEED_PIECE_APPROXIMATE_TERRAIN, 1, "house"),
    MCSEED_PIECE(MCSEED_ID_VILLAGE, MCSEED_PIECE_APPROXIMATE_TERRAIN, 1, "profession_house"),
    MCSEED_PIECE(MCSEED_ID_VILLAGE, MCSEED_PIECE_APPROXIMATE_TERRAIN, 1, "residential"),
    MCSEED_PIECE(MCSEED_ID_VILLAGE, MCSEED_PIECE_APPROXIMATE_TERRAIN, 1, "armorer"),
    MCSEED_PIECE(MCSEED_ID_VILLAGE, MCSEED_PIECE_APPROXIMATE_TERRAIN, 1, "weaponsmith"),
    MCSEED_PIECE(MCSEED_ID_VILLAGE, MCSEED_PIECE_APPROXIMATE_TERRAIN, 1, "toolsmith"),
    MCSEED_PIECE(MCSEED_ID_VILLAGE, MCSEED_PIECE_APPROXIMATE_TERRAIN, 1, "butcher"),
    MCSEED_PIECE(MCSEED_ID_VILLAGE, MCSEED_PIECE_APPROXIMATE_TERRAIN, 1, "cartographer"),
    MCSEED_PIECE(MCSEED_ID_VILLAGE, MCSEED_PIECE_APPROXIMATE_TERRAIN, 1, "fisher"),
    MCSEED_PIECE(MCSEED_ID_VILLAGE, MCSEED_PIECE_APPROXIMATE_TERRAIN, 1, "fisherman"),
    MCSEED_PIECE(MCSEED_ID_VILLAGE, MCSEED_PIECE_APPROXIMATE_TERRAIN, 1, "fletcher"),
    MCSEED_PIECE(MCSEED_ID_VILLAGE, MCSEED_PIECE_APPROXIMATE_TERRAIN, 1, "library"),
    MCSEED_PIECE(MCSEED_ID_VILLAGE, MCSEED_PIECE_APPROXIMATE_TERRAIN, 1, "librarian"),
    MCSEED_PIECE(MCSEED_ID_VILLAGE, MCSEED_PIECE_APPROXIMATE_TERRAIN, 1, "mason"),
    MCSEED_PIECE(MCSEED_ID_VILLAGE, MCSEED_PIECE_APPROXIMATE_TERRAIN, 1, "shepherd"),
    MCSEED_PIECE(MCSEED_ID_VILLAGE, MCSEED_PIECE_APPROXIMATE_TERRAIN, 1, "tannery"),
    MCSEED_PIECE(MCSEED_ID_VILLAGE, MCSEED_PIECE_APPROXIMATE_TERRAIN, 1, "leatherworker"),
    MCSEED_PIECE(MCSEED_ID_VILLAGE, MCSEED_PIECE_APPROXIMATE_TERRAIN, 1, "temple"),
    MCSEED_PIECE(MCSEED_ID_VILLAGE, MCSEED_PIECE_APPROXIMATE_TERRAIN, 1, "cleric"),
    MCSEED_PIECE(MCSEED_ID_VILLAGE, MCSEED_PIECE_APPROXIMATE_TERRAIN, 1, "farm"),
    MCSEED_PIECE(MCSEED_ID_VILLAGE, MCSEED_PIECE_APPROXIMATE_TERRAIN, 1, "farmer"),
    MCSEED_PIECE(MCSEED_ID_VILLAGE, MCSEED_PIECE_APPROXIMATE_TERRAIN, 1, "animal_pen"),
    MCSEED_PIECE(MCSEED_ID_VILLAGE, MCSEED_PIECE_APPROXIMATE_TERRAIN, 1, "stable"),
    MCSEED_PIECE(MCSEED_ID_VILLAGE, MCSEED_PIECE_APPROXIMATE_TERRAIN, 1, "small_house"),
    MCSEED_PIECE(MCSEED_ID_VILLAGE, MCSEED_PIECE_APPROXIMATE_TERRAIN, 1, "medium_house"),
    MCSEED_PIECE(MCSEED_ID_VILLAGE, MCSEED_PIECE_APPROXIMATE_TERRAIN, 1, "large_house"),
    MCSEED_PIECE(MCSEED_ID_VILLAGE, MCSEED_PIECE_APPROXIMATE_TERRAIN, 1, "meeting_point"),
    MCSEED_PIECE(MCSEED_ID_VILLAGE, MCSEED_PIECE_APPROXIMATE_TERRAIN, 1, "town_center"),
    MCSEED_PIECE(MCSEED_ID_VILLAGE, MCSEED_PIECE_APPROXIMATE_TERRAIN, 1, "street"),
    MCSEED_PIECE(MCSEED_ID_VILLAGE, MCSEED_PIECE_APPROXIMATE_TERRAIN, 1, "terminator"),
    MCSEED_PIECE(MCSEED_ID_VILLAGE, MCSEED_PIECE_APPROXIMATE_TERRAIN, 1, "decor"),
    MCSEED_PIECE(MCSEED_ID_VILLAGE, MCSEED_PIECE_APPROXIMATE_TERRAIN, 1, "feature"),
    MCSEED_PIECE(MCSEED_ID_VILLAGE, MCSEED_PIECE_APPROXIMATE_TERRAIN, 1, "zombie"),
};

static const McSeedPieceInfo STATIC_PIECES[] = {
    MCSEED_PIECE(MCSEED_ID_DESERT_PYRAMID, MCSEED_PIECE_EXACT, 0, "desert_pyramid/main"),
    MCSEED_PIECE(MCSEED_ID_IGLOO, MCSEED_PIECE_EXACT, 0, "igloo/top"),
    MCSEED_PIECE(MCSEED_ID_IGLOO, MCSEED_PIECE_EXACT, 0, "igloo/middle"),
    MCSEED_PIECE(MCSEED_ID_IGLOO, MCSEED_PIECE_EXACT, 0, "igloo/bottom"),
    MCSEED_PIECE(MCSEED_ID_JUNGLE_PYRAMID, MCSEED_PIECE_EXACT, 0, "jungle_pyramid/main"),
    MCSEED_PIECE(MCSEED_ID_OUTPOST, MCSEED_PIECE_PARTIAL, 0, "pillager_outpost/watchtower"),
    MCSEED_PIECE(MCSEED_ID_SWAMP_HUT, MCSEED_PIECE_EXACT, 0, "swamp_hut/main"),
    MCSEED_PIECE(MCSEED_ID_TREASURE, MCSEED_PIECE_EXACT, 0, "buried_treasure/chest"),

    MCSEED_PIECE(MCSEED_ID_SHIPWRECK, MCSEED_PIECE_EXACT, 1, "full"),
    MCSEED_PIECE(MCSEED_ID_SHIPWRECK, MCSEED_PIECE_EXACT, 1, "front_half"),
    MCSEED_PIECE(MCSEED_ID_SHIPWRECK, MCSEED_PIECE_EXACT, 1, "back_half"),
    MCSEED_PIECE(MCSEED_ID_SHIPWRECK, MCSEED_PIECE_EXACT, 1, "mast"),
    MCSEED_PIECE(MCSEED_ID_SHIPWRECK, MCSEED_PIECE_EXACT, 1, "degraded"),
    MCSEED_PIECE(MCSEED_ID_SHIPWRECK, MCSEED_PIECE_EXACT, 1, "intact"),
    MCSEED_PIECE(MCSEED_ID_SHIPWRECK, MCSEED_PIECE_EXACT, 0, "shipwreck/with_mast"),
    MCSEED_PIECE(MCSEED_ID_SHIPWRECK, MCSEED_PIECE_EXACT, 0, "shipwreck/upsidedown_full"),
    MCSEED_PIECE(MCSEED_ID_SHIPWRECK, MCSEED_PIECE_EXACT, 0, "shipwreck/upsidedown_fronthalf"),
    MCSEED_PIECE(MCSEED_ID_SHIPWRECK, MCSEED_PIECE_EXACT, 0, "shipwreck/upsidedown_backhalf"),
    MCSEED_PIECE(MCSEED_ID_SHIPWRECK, MCSEED_PIECE_EXACT, 0, "shipwreck/sideways_full"),
    MCSEED_PIECE(MCSEED_ID_SHIPWRECK, MCSEED_PIECE_EXACT, 0, "shipwreck/sideways_fronthalf"),
    MCSEED_PIECE(MCSEED_ID_SHIPWRECK, MCSEED_PIECE_EXACT, 0, "shipwreck/sideways_backhalf"),
    MCSEED_PIECE(MCSEED_ID_SHIPWRECK, MCSEED_PIECE_EXACT, 0, "shipwreck/rightsideup_full"),
    MCSEED_PIECE(MCSEED_ID_SHIPWRECK, MCSEED_PIECE_EXACT, 0, "shipwreck/rightsideup_fronthalf"),
    MCSEED_PIECE(MCSEED_ID_SHIPWRECK, MCSEED_PIECE_EXACT, 0, "shipwreck/rightsideup_backhalf"),
    MCSEED_PIECE(MCSEED_ID_SHIPWRECK, MCSEED_PIECE_EXACT, 0, "shipwreck/with_mast_degraded"),
    MCSEED_PIECE(MCSEED_ID_SHIPWRECK, MCSEED_PIECE_EXACT, 0, "shipwreck/upsidedown_full_degraded"),
    MCSEED_PIECE(MCSEED_ID_SHIPWRECK, MCSEED_PIECE_EXACT, 0, "shipwreck/upsidedown_fronthalf_degraded"),
    MCSEED_PIECE(MCSEED_ID_SHIPWRECK, MCSEED_PIECE_EXACT, 0, "shipwreck/upsidedown_backhalf_degraded"),
    MCSEED_PIECE(MCSEED_ID_SHIPWRECK, MCSEED_PIECE_EXACT, 0, "shipwreck/sideways_full_degraded"),
    MCSEED_PIECE(MCSEED_ID_SHIPWRECK, MCSEED_PIECE_EXACT, 0, "shipwreck/sideways_fronthalf_degraded"),
    MCSEED_PIECE(MCSEED_ID_SHIPWRECK, MCSEED_PIECE_EXACT, 0, "shipwreck/sideways_backhalf_degraded"),
    MCSEED_PIECE(MCSEED_ID_SHIPWRECK, MCSEED_PIECE_EXACT, 0, "shipwreck/rightsideup_full_degraded"),
    MCSEED_PIECE(MCSEED_ID_SHIPWRECK, MCSEED_PIECE_EXACT, 0, "shipwreck/rightsideup_fronthalf_degraded"),
    MCSEED_PIECE(MCSEED_ID_SHIPWRECK, MCSEED_PIECE_EXACT, 0, "shipwreck/rightsideup_backhalf_degraded"),

    MCSEED_PIECE(MCSEED_ID_FORTRESS, MCSEED_PIECE_EXACT, 1, "blaze_spawner"),
    MCSEED_PIECE(MCSEED_ID_FORTRESS, MCSEED_PIECE_EXACT, 1, "nether_wart_room"),
    MCSEED_PIECE(MCSEED_ID_FORTRESS, MCSEED_PIECE_EXACT, 0, "fortress/start"),
    MCSEED_PIECE(MCSEED_ID_FORTRESS, MCSEED_PIECE_EXACT, 0, "fortress/bridge_straight"),
    MCSEED_PIECE(MCSEED_ID_FORTRESS, MCSEED_PIECE_EXACT, 0, "fortress/bridge_crossing"),
    MCSEED_PIECE(MCSEED_ID_FORTRESS, MCSEED_PIECE_EXACT, 0, "fortress/bridge_fortified_crossing"),
    MCSEED_PIECE(MCSEED_ID_FORTRESS, MCSEED_PIECE_EXACT, 0, "fortress/bridge_stairs"),
    MCSEED_PIECE(MCSEED_ID_FORTRESS, MCSEED_PIECE_EXACT, 0, "fortress/blaze_spawner"),
    MCSEED_PIECE(MCSEED_ID_FORTRESS, MCSEED_PIECE_EXACT, 0, "fortress/corridor_entrance"),
    MCSEED_PIECE(MCSEED_ID_FORTRESS, MCSEED_PIECE_EXACT, 0, "fortress/corridor_straight"),
    MCSEED_PIECE(MCSEED_ID_FORTRESS, MCSEED_PIECE_EXACT, 0, "fortress/corridor_crossing"),
    MCSEED_PIECE(MCSEED_ID_FORTRESS, MCSEED_PIECE_EXACT, 0, "fortress/corridor_turn_right"),
    MCSEED_PIECE(MCSEED_ID_FORTRESS, MCSEED_PIECE_EXACT, 0, "fortress/corridor_turn_left"),
    MCSEED_PIECE(MCSEED_ID_FORTRESS, MCSEED_PIECE_EXACT, 0, "fortress/corridor_stairs"),
    MCSEED_PIECE(MCSEED_ID_FORTRESS, MCSEED_PIECE_EXACT, 0, "fortress/corridor_t_crossing"),
    MCSEED_PIECE(MCSEED_ID_FORTRESS, MCSEED_PIECE_EXACT, 0, "fortress/nether_wart_room"),
    MCSEED_PIECE(MCSEED_ID_FORTRESS, MCSEED_PIECE_EXACT, 0, "fortress/end"),

    MCSEED_PIECE(MCSEED_ID_BASTION, MCSEED_PIECE_PARTIAL, 0, "bastion/units/walls/wall_base"),
    MCSEED_PIECE(MCSEED_ID_BASTION, MCSEED_PIECE_PARTIAL, 0, "bastion/hoglin_stable/ramparts/ramparts_3"),
    MCSEED_PIECE(MCSEED_ID_BASTION, MCSEED_PIECE_PARTIAL, 0, "bastion/treasure/ramparts/mid_wall_main"),
    MCSEED_PIECE(MCSEED_ID_BASTION, MCSEED_PIECE_PARTIAL, 0, "bastion/bridge/starting_pieces/entrance"),

    MCSEED_PIECE(MCSEED_ID_END_CITY, MCSEED_PIECE_EXACT, 1, "ship"),
    MCSEED_PIECE(MCSEED_ID_END_CITY, MCSEED_PIECE_EXACT, 0, "end_city/base_floor"),
    MCSEED_PIECE(MCSEED_ID_END_CITY, MCSEED_PIECE_EXACT, 0, "end_city/base_roof"),
    MCSEED_PIECE(MCSEED_ID_END_CITY, MCSEED_PIECE_EXACT, 0, "end_city/bridge_end"),
    MCSEED_PIECE(MCSEED_ID_END_CITY, MCSEED_PIECE_EXACT, 0, "end_city/bridge_gentle_stairs"),
    MCSEED_PIECE(MCSEED_ID_END_CITY, MCSEED_PIECE_EXACT, 0, "end_city/bridge_piece"),
    MCSEED_PIECE(MCSEED_ID_END_CITY, MCSEED_PIECE_EXACT, 0, "end_city/bridge_steep_stairs"),
    MCSEED_PIECE(MCSEED_ID_END_CITY, MCSEED_PIECE_EXACT, 0, "end_city/fat_tower_base"),
    MCSEED_PIECE(MCSEED_ID_END_CITY, MCSEED_PIECE_EXACT, 0, "end_city/fat_tower_middle"),
    MCSEED_PIECE(MCSEED_ID_END_CITY, MCSEED_PIECE_EXACT, 0, "end_city/fat_tower_top"),
    MCSEED_PIECE(MCSEED_ID_END_CITY, MCSEED_PIECE_EXACT, 0, "end_city/second_floor_1"),
    MCSEED_PIECE(MCSEED_ID_END_CITY, MCSEED_PIECE_EXACT, 0, "end_city/second_floor_2"),
    MCSEED_PIECE(MCSEED_ID_END_CITY, MCSEED_PIECE_EXACT, 0, "end_city/second_roof"),
    MCSEED_PIECE(MCSEED_ID_END_CITY, MCSEED_PIECE_EXACT, 0, "end_city/ship"),
    MCSEED_PIECE(MCSEED_ID_END_CITY, MCSEED_PIECE_EXACT, 0, "end_city/third_floor_1"),
    MCSEED_PIECE(MCSEED_ID_END_CITY, MCSEED_PIECE_EXACT, 0, "end_city/third_floor_2"),
    MCSEED_PIECE(MCSEED_ID_END_CITY, MCSEED_PIECE_EXACT, 0, "end_city/third_roof"),
    MCSEED_PIECE(MCSEED_ID_END_CITY, MCSEED_PIECE_EXACT, 0, "end_city/tower_base"),
    MCSEED_PIECE(MCSEED_ID_END_CITY, MCSEED_PIECE_EXACT, 0, "end_city/tower_floor"),
    MCSEED_PIECE(MCSEED_ID_END_CITY, MCSEED_PIECE_EXACT, 0, "end_city/tower_piece"),
    MCSEED_PIECE(MCSEED_ID_END_CITY, MCSEED_PIECE_EXACT, 0, "end_city/tower_top"),

    MCSEED_PIECE(MCSEED_ID_STRONGHOLD, MCSEED_PIECE_EXACT, 1, "portal_room"),
    MCSEED_PIECE(MCSEED_ID_STRONGHOLD, MCSEED_PIECE_EXACT, 1, "library"),
    MCSEED_PIECE(MCSEED_ID_STRONGHOLD, MCSEED_PIECE_EXACT, 0, "stronghold/straight"),
    MCSEED_PIECE(MCSEED_ID_STRONGHOLD, MCSEED_PIECE_EXACT, 0, "stronghold/prison_hall"),
    MCSEED_PIECE(MCSEED_ID_STRONGHOLD, MCSEED_PIECE_EXACT, 0, "stronghold/left_turn"),
    MCSEED_PIECE(MCSEED_ID_STRONGHOLD, MCSEED_PIECE_EXACT, 0, "stronghold/right_turn"),
    MCSEED_PIECE(MCSEED_ID_STRONGHOLD, MCSEED_PIECE_EXACT, 0, "stronghold/room_crossing"),
    MCSEED_PIECE(MCSEED_ID_STRONGHOLD, MCSEED_PIECE_EXACT, 0, "stronghold/straight_stairs_down"),
    MCSEED_PIECE(MCSEED_ID_STRONGHOLD, MCSEED_PIECE_EXACT, 0, "stronghold/stairs_down"),
    MCSEED_PIECE(MCSEED_ID_STRONGHOLD, MCSEED_PIECE_EXACT, 0, "stronghold/five_crossing"),
    MCSEED_PIECE(MCSEED_ID_STRONGHOLD, MCSEED_PIECE_EXACT, 0, "stronghold/chest_corridor"),
    MCSEED_PIECE(MCSEED_ID_STRONGHOLD, MCSEED_PIECE_EXACT, 0, "stronghold/library"),
    MCSEED_PIECE(MCSEED_ID_STRONGHOLD, MCSEED_PIECE_EXACT, 0, "stronghold/portal_room"),
    MCSEED_PIECE(MCSEED_ID_STRONGHOLD, MCSEED_PIECE_EXACT, 0, "stronghold/filler_corridor"),

    MCSEED_PIECE(MCSEED_ID_RUINED_PORTAL, MCSEED_PIECE_EXACT, 1, "normal"),
    MCSEED_PIECE(MCSEED_ID_RUINED_PORTAL, MCSEED_PIECE_EXACT, 1, "giant"),
    MCSEED_PIECE(MCSEED_ID_RUINED_PORTAL, MCSEED_PIECE_EXACT, 0, "ruined_portal/portal_1"),
    MCSEED_PIECE(MCSEED_ID_RUINED_PORTAL, MCSEED_PIECE_EXACT, 0, "ruined_portal/portal_2"),
    MCSEED_PIECE(MCSEED_ID_RUINED_PORTAL, MCSEED_PIECE_EXACT, 0, "ruined_portal/portal_3"),
    MCSEED_PIECE(MCSEED_ID_RUINED_PORTAL, MCSEED_PIECE_EXACT, 0, "ruined_portal/portal_4"),
    MCSEED_PIECE(MCSEED_ID_RUINED_PORTAL, MCSEED_PIECE_EXACT, 0, "ruined_portal/portal_5"),
    MCSEED_PIECE(MCSEED_ID_RUINED_PORTAL, MCSEED_PIECE_EXACT, 0, "ruined_portal/portal_6"),
    MCSEED_PIECE(MCSEED_ID_RUINED_PORTAL, MCSEED_PIECE_EXACT, 0, "ruined_portal/portal_7"),
    MCSEED_PIECE(MCSEED_ID_RUINED_PORTAL, MCSEED_PIECE_EXACT, 0, "ruined_portal/portal_8"),
    MCSEED_PIECE(MCSEED_ID_RUINED_PORTAL, MCSEED_PIECE_EXACT, 0, "ruined_portal/portal_9"),
    MCSEED_PIECE(MCSEED_ID_RUINED_PORTAL, MCSEED_PIECE_EXACT, 0, "ruined_portal/portal_10"),
    MCSEED_PIECE(MCSEED_ID_RUINED_PORTAL, MCSEED_PIECE_EXACT, 0, "ruined_portal/giant_portal_1"),
    MCSEED_PIECE(MCSEED_ID_RUINED_PORTAL, MCSEED_PIECE_EXACT, 0, "ruined_portal/giant_portal_2"),
    MCSEED_PIECE(MCSEED_ID_RUINED_PORTAL, MCSEED_PIECE_EXACT, 0, "ruined_portal/giant_portal_3"),
    MCSEED_PIECE(MCSEED_ID_RUINED_PORTAL_NETHER, MCSEED_PIECE_EXACT, 1, "normal"),
    MCSEED_PIECE(MCSEED_ID_RUINED_PORTAL_NETHER, MCSEED_PIECE_EXACT, 1, "giant"),
    MCSEED_PIECE(MCSEED_ID_RUINED_PORTAL_NETHER, MCSEED_PIECE_EXACT, 0, "ruined_portal/portal_1"),
    MCSEED_PIECE(MCSEED_ID_RUINED_PORTAL_NETHER, MCSEED_PIECE_EXACT, 0, "ruined_portal/portal_2"),
    MCSEED_PIECE(MCSEED_ID_RUINED_PORTAL_NETHER, MCSEED_PIECE_EXACT, 0, "ruined_portal/portal_3"),
    MCSEED_PIECE(MCSEED_ID_RUINED_PORTAL_NETHER, MCSEED_PIECE_EXACT, 0, "ruined_portal/portal_4"),
    MCSEED_PIECE(MCSEED_ID_RUINED_PORTAL_NETHER, MCSEED_PIECE_EXACT, 0, "ruined_portal/portal_5"),
    MCSEED_PIECE(MCSEED_ID_RUINED_PORTAL_NETHER, MCSEED_PIECE_EXACT, 0, "ruined_portal/portal_6"),
    MCSEED_PIECE(MCSEED_ID_RUINED_PORTAL_NETHER, MCSEED_PIECE_EXACT, 0, "ruined_portal/portal_7"),
    MCSEED_PIECE(MCSEED_ID_RUINED_PORTAL_NETHER, MCSEED_PIECE_EXACT, 0, "ruined_portal/portal_8"),
    MCSEED_PIECE(MCSEED_ID_RUINED_PORTAL_NETHER, MCSEED_PIECE_EXACT, 0, "ruined_portal/portal_9"),
    MCSEED_PIECE(MCSEED_ID_RUINED_PORTAL_NETHER, MCSEED_PIECE_EXACT, 0, "ruined_portal/portal_10"),
    MCSEED_PIECE(MCSEED_ID_RUINED_PORTAL_NETHER, MCSEED_PIECE_EXACT, 0, "ruined_portal/giant_portal_1"),
    MCSEED_PIECE(MCSEED_ID_RUINED_PORTAL_NETHER, MCSEED_PIECE_EXACT, 0, "ruined_portal/giant_portal_2"),
    MCSEED_PIECE(MCSEED_ID_RUINED_PORTAL_NETHER, MCSEED_PIECE_EXACT, 0, "ruined_portal/giant_portal_3"),
};

/* Legacy IDs describe individual buildings, not Jigsaw template paths.
 * Keep the advertised aliases and their membership in one table. */
#define LV_BIT(kind) (1u << LV_##kind)
enum {
    LV_RESIDENTIAL = LV_BIT(HOUSE_SMALL) | LV_BIT(HOUSE_LARGE) | LV_BIT(WOOD_HUT),
    LV_PROFESSION = LV_BIT(BLACKSMITH) | LV_BIT(BUTCHER) | LV_BIT(LIBRARY) | LV_BIT(CHURCH),
    LV_FARMS = LV_BIT(FIELD_SMALL) | LV_BIT(FIELD_LARGE),
};
#define LEGACY_VILLAGE_GROUPS(X) \
    X("blacksmith", LV_BIT(BLACKSMITH)) \
    X("smith", LV_BIT(BLACKSMITH)) \
    X("house", LV_RESIDENTIAL | LV_PROFESSION) \
    X("residential", LV_RESIDENTIAL) \
    X("profession_house", LV_PROFESSION) \
    X("small_house", LV_BIT(HOUSE_SMALL)) \
    X("large_house", LV_BIT(HOUSE_LARGE)) \
    X("wood_hut", LV_BIT(WOOD_HUT)) \
    X("library", LV_BIT(LIBRARY)) \
    X("librarian", LV_BIT(LIBRARY)) \
    X("church", LV_BIT(CHURCH)) \
    X("temple", LV_BIT(CHURCH)) \
    X("cleric", LV_BIT(CHURCH)) \
    X("butcher", LV_BIT(BUTCHER)) \
    X("farm", LV_FARMS) \
    X("farmer", LV_FARMS) \
    X("well", LV_BIT(WELL)) \
    X("road", LV_BIT(ROAD)) \
    X("street", LV_BIT(ROAD)) \
    X("lamp", LV_BIT(LAMP)) \
    X("zombie", LV_ZOMBIE)

#define LEGACY_PIECE(kind, name) \
    [LV_##kind] = MCSEED_PIECE(MCSEED_ID_VILLAGE, MCSEED_PIECE_EXACT, 0, "village/" name)
#define LEGACY_GROUP(name, mask) MCSEED_PIECE(MCSEED_ID_VILLAGE, MCSEED_PIECE_EXACT, 1, name),
static const McSeedPieceInfo LEGACY_VILLAGE_SELECTORS[] = {
    LEGACY_PIECE(HOUSE_SMALL, "house_small"),
    LEGACY_PIECE(CHURCH, "church"),
    LEGACY_PIECE(LIBRARY, "library"),
    LEGACY_PIECE(WOOD_HUT, "wood_hut"),
    LEGACY_PIECE(BUTCHER, "butcher"),
    LEGACY_PIECE(FIELD_LARGE, "field_large"),
    LEGACY_PIECE(FIELD_SMALL, "field_small"),
    LEGACY_PIECE(BLACKSMITH, "blacksmith"),
    LEGACY_PIECE(HOUSE_LARGE, "house_large"),
    LEGACY_PIECE(WELL, "well"),
    LEGACY_PIECE(ROAD, "road"),
    LEGACY_PIECE(LAMP, "lamp"),
    LEGACY_VILLAGE_GROUPS(LEGACY_GROUP)
};
#define LEGACY_GROUP_MASK(name, mask) mask,
static const uint16_t LEGACY_GROUP_MASKS[] = {LEGACY_VILLAGE_GROUPS(LEGACY_GROUP_MASK)};
#undef LEGACY_GROUP_MASK
#undef LEGACY_GROUP
#undef LEGACY_PIECE
#undef LEGACY_VILLAGE_GROUPS
#undef LV_BIT
#undef MCSEED_PIECE

typedef struct VillageQuery {
    const char *const *selectors;
    size_t count;
    uint64_t remaining;
    uint16_t legacy_mask;
} VillageQuery;

/* Village providers supply their own selectors and fill the context's
 * village_buffer. The bridge owns filtering, limits and hit reporting. */
typedef struct McSeedVillageProvider {
    const McSeedPieceInfo *selectors;
    size_t selector_count;
    const McJigsawData *jigsaw;
    int32_t (*generate)(McSeedContext *context, Pos parent, int biome, VillageQuery *query);
} McSeedVillageProvider;

enum {
    LAYER_SPAWN_SEARCH = 256, LAYER_SPAWN_DELTA = 16 * 16 + 3 * 4,
    SPAWN_MAP_SIDE = LAYER_SPAWN_SEARCH * 2 / 4 + 1,
};

typedef struct ClimateBox {
    int lo[NP_MAX], hi[NP_MAX];
} ClimateBox;

enum { CLIMATE_OCTAVES = sizeof(((BiomeNoise *)0)->oct) / sizeof(PerlinNoise) / 2 };

typedef struct ClimateFilter {
    double suffix[NP_MAX][CLIMATE_OCTAVES];
    uint8_t bounded[NP_MAX];
    ClimateBox target, surface;
    int order[NP_MAX - 1];
    int special;
    int exclusive_max;
    int noise_stack;
    int grid_axes, step, pad;
    int64_t depth_slack;
    int last_credit;
    DoublePerlinNoise coarse[NP_MAX];
    double error[NP_MAX];
} ClimateFilter;

/* A worker owns one version and a stable bn.oct array. The bounds, octave
 * counts and amplitudes in a filter do not change when applySeed reshuffles
 * the tables. Only samples and witnesses belong to a particular seed. */
enum {
    FILTER_SLOTS = 16, START_SLOTS = 128,
    COLUMN_SIDE = 64, COLUMN_SLOTS = COLUMN_SIDE * COLUMN_SIDE,
    VERTEX_STRIDE = COLUMN_SIDE + 1,
};
_Static_assert(!(COLUMN_SLOTS & (COLUMN_SLOTS - 1)) && !(START_SLOTS & (START_SLOTS - 1)),
    "direct-mapped sample counts must be powers of two");

typedef struct ClimatePlan {
    ClimateFilter filter;
    uint8_t targets[256];
    int grid, valid;
    uint64_t epoch;
    int x, z, y_min, y_max;
    uint32_t radius;
    McSeedHit first;
} ClimatePlan;

typedef struct ClimateSample {
    uint64_t epoch;
    int x, z;
    double px, pz;
    float values[NP_MAX]; /* NP_DEPTH holds the raw spline, never a Y-specific depth. */
    unsigned ready;
} ClimateSample;

/* Cave grid vertices use unshifted, truncated double octave stacks. Keep
 * them separate from the full-resolution, shifted biome samples. */
typedef struct CaveVertex {
    uint64_t epoch;
    int x, z;
    double values[NP_MAX];
    unsigned ready;
} CaveVertex;

typedef struct StartSample {
    uint64_t epoch;
    Pos position;
    int type, biome;
} StartSample;

typedef struct StrongholdSample {
    uint64_t epoch;
    Pos position;
} StrongholdSample;

typedef struct ScanHistory {
    uint64_t epoch;
    int repeated;
} ScanHistory;

typedef struct LocateClimate {
    BiomeTree tree;
    ClimateBox surface;
    unsigned other[NP_MAX];
    int count;
    uint8_t valid[256];
} LocateClimate;

/* Reuse the version profile that drives the device search. Generate the
 * same two rings of offsets as findFittest once per worker. */
typedef struct SpawnSearch {
    McSeedGpuSpawnConfig profile;
    Pos points[2][MCSEED_GPU_SPAWN_MAX_OFFSETS];
    int count[2];
} SpawnSearch;

int32_t mcseed_spawn_search_config(int32_t version_id, McSeedGpuSpawnConfig *config)
{
    int32_t status = mcseed_gpu_spawn_config(version_id, config);
    if (status != 1)
        return status;
    /* SpawnTargetPoint uses Climate.Parameter.distance, whose maximum is
     * exclusive from 26.4. Both estimators accept inclusive integer bounds.
     * Depth is absent from the spawn targets and stays a zero-cost slot. */
    if (mcseed_version_at(version_id)->mc >= MC_26_4) {
        for (int i = 0; i < MCSEED_GPU_SPAWN_TARGET_COUNT; ++i)
            if (i != NP_DEPTH)
                --config->targets[i][1];
    }
    return 1;
}

static SpawnSearch *create_spawn_search(int version)
{
    SpawnSearch *s = calloc(1, sizeof(*s));
    if (!s || mcseed_spawn_search_config(version, &s->profile) != 1) {
        free(s);
        return NULL;
    }
    for (int pass = 0; pass < 2; ++pass) {
        float step = pass ? s->profile.inner_step : s->profile.outer_step;
        float limit = pass ? s->profile.inner_radius : s->profile.outer_radius;
        for (float r = step; r <= limit; r += step) {
            for (float angle = 0; angle <= 2 * acos(-1.0); angle += step/r) {
                if (s->count[pass] == MCSEED_GPU_SPAWN_MAX_OFFSETS) {
                    free(s);
                    return NULL;
                }
                s->points[pass][s->count[pass]++] = (Pos){
                    (int)(sin(angle)*r), (int)(cos(angle)*r)
                };
            }
        }
    }
    return s;
}

struct McSeedContext {
    LocateClimate locate;
    int stronghold_locates;
    McSeedVillageProvider village;
    int32_t version_id;
    const McSeedVersion *version;
    Generator overworld;
    Generator nether;
    Generator end;
    uint64_t seed;
    uint8_t setup_mask;
    uint8_t ready_mask;
    uint8_t spawn_anchor_ready;
    uint8_t spawn_ready;
    uint8_t estimated_spawn_ready;
    uint8_t end_gateway_ready;
    uint8_t end_surface_ready;
    SurfaceNoise end_surface;
    SurfaceNoise spawn_surface;
    ClimateFilter frozen;
    uint8_t frozen_ready;
    uint8_t spawn_surface_ready;
    uint8_t spawn_height_ready;
    int spawn_height_biome;
    McSeedBiomeCache biomes;
    int *spawn_map;
    uint8_t pending_ocean_mix;
    Range spawn_area, ocean_area;
    int ocean_map[16*16];
    Pos spawn;
    Pos estimated_spawn;
    Pos end_gateway;
    Pos portal_anchor;
    Pos stronghold_parent;
    int stronghold_pieces;
    McSeedPieceHit portal;
    uint64_t estimated_spawn_rng;
    int32_t spawn_y;
    int32_t spawn_biome;
    Piece *piece_buffer;
    McJigsawPiece *village_buffer;
    McJigsawWorkspace *jigsaw_workspace;
    SpawnSearch *spawn_search_workspace;
    TerrainNoise terrain;
    McSeedTerrainColumn terrain_columns[MCSEED_TERRAIN_COLUMN_CACHE_SIZE];
    uint32_t terrain_epoch;
    uint8_t terrain_setup;
    uint8_t terrain_ready;
    uint64_t epoch;
    ScanHistory scans, caves;
    unsigned plan_count, next_plan;
    ClimatePlan plans[FILTER_SLOTS];
    ClimateSample columns[COLUMN_SLOTS];
    CaveVertex vertices[COLUMN_SLOTS];
    StartSample starts[START_SLOTS];
    StrongholdSample strongholds[MCSEED_MAX_STRONGHOLDS];
};

static const size_t STRUCTURE_COUNT = sizeof(STRUCTURES) / sizeof(STRUCTURES[0]);
static const size_t STATIC_PIECE_COUNT = sizeof(STATIC_PIECES) / sizeof(STATIC_PIECES[0]);

static int64_t floor_div_i64(int64_t value, int64_t divisor)
{
    int64_t quotient = value / divisor;
    int64_t remainder = value % divisor;
    if (remainder < 0)
        quotient--;
    return quotient;
}

static int32_t clamp_i64_to_i32(int64_t value)
{
    if (value < INT32_MIN)
        return INT32_MIN;
    if (value > INT32_MAX)
        return INT32_MAX;
    return (int32_t)value;
}

static int64_t clamp_i64(int64_t value, int64_t minimum, int64_t maximum)
{
    if (value < minimum)
        return minimum;
    if (value > maximum)
        return maximum;
    return value;
}

static int within_radius(
    int32_t x,
    int32_t z,
    int32_t anchor_x,
    int32_t anchor_z,
    uint32_t radius
)
{
    int64_t dx = (int64_t)x - anchor_x;
    int64_t dz = (int64_t)z - anchor_z;
    uint64_t absolute_dx = dx < 0 ? (uint64_t)(-dx) : (uint64_t)dx;
    uint64_t absolute_dz = dz < 0 ? (uint64_t)(-dz) : (uint64_t)dz;
    uint64_t radius_squared = (uint64_t)radius * radius;
    uint64_t dx_squared;
    uint64_t dz_squared;
    if (absolute_dx > radius || absolute_dz > radius)
        return 0;
    dx_squared = absolute_dx * absolute_dx;
    dz_squared = absolute_dz * absolute_dz;
    return dz_squared <= radius_squared - dx_squared;
}

static Generator *generator_for_dimension(McSeedContext *context, int32_t dimension)
{
    uint8_t mask;
    Generator *generator;
    if (!context)
        return NULL;

    switch (dimension) {
    case DIM_OVERWORLD:
        mask = 1;
        generator = &context->overworld;
        break;
    case DIM_NETHER:
        mask = 2;
        generator = &context->nether;
        break;
    case DIM_END:
        mask = 4;
        generator = &context->end;
        break;
    default:
        return NULL;
    }

    if (!(context->ready_mask & mask)) {
        if (!(context->setup_mask & mask)) {
            setupGenerator(generator, context->version->mc, 0);
            context->setup_mask |= mask;
        }
        applySeed(generator, dimension, context->seed);
        context->ready_mask |= mask;
    }
    return generator;
}

static int structure_available(const McSeedVersion *version, const McSeedStructureInfo *info)
{
    StructureConfig config;
    if (!version)
        return 0;
    switch (info->cubiomes_type) {
    case Stronghold:
    case Mineshaft:
        return 1;
    default:
        return getStructureConfig(info->cubiomes_type, version->mc, &config);
    }
}

static int32_t generate_jigsaw_village(McSeedContext *context, Pos parent, int biome, VillageQuery *query);
static int32_t generate_legacy_village(McSeedContext *context, Pos parent, int biome, VillageQuery *query);

static McSeedVillageProvider village_provider(const McSeedVersion *version)
{
    McSeedVillageProvider provider = {0};
    if (!version)
        return provider;
    if (version->legacy_village) {
        provider.selectors = LEGACY_VILLAGE_SELECTORS;
        provider.selector_count = sizeof(LEGACY_VILLAGE_SELECTORS) / sizeof(*provider.selectors);
        if (version->mc < MC_1_10)
            provider.selector_count--; /* No zombie villages before 1.10. */
        provider.generate = generate_legacy_village;
        return provider;
    }
    provider.jigsaw = mcjigsaw_village_data(version->name);
    if (provider.jigsaw) {
        provider.selectors = JIGSAW_GROUPS;
        provider.selector_count = sizeof(JIGSAW_GROUPS) / sizeof(*JIGSAW_GROUPS);
        provider.generate = generate_jigsaw_village;
    }
    return provider;
}

static const McSeedStructureInfo *structure_by_id(const McSeedVersion *version, int32_t id)
{
    size_t index;
    for (index = 0; index < STRUCTURE_COUNT; index++) {
        if (STRUCTURES[index].id == id && structure_available(version, &STRUCTURES[index]))
            return &STRUCTURES[index];
    }
    return NULL;
}

static const char *without_namespace(const char *name)
{
    static const char prefix[] = "minecraft:";
    if (name && strncmp(name, prefix, sizeof(prefix) - 1) == 0)
        return name + sizeof(prefix) - 1;
    return name;
}

static int name_is(const char *name, const char *canonical)
{
    name = without_namespace(name);
    return name && strcmp(name, canonical) == 0;
}

McSeedContext *mcseed_context_create(void)
{
    return mcseed_context_create_for_version(mcseed_default_version_id());
}

McSeedContext *mcseed_context_create_for_version(int32_t version_id)
{
    const McSeedVersion *version = mcseed_version_at(version_id);
    if (!version)
        return NULL;
    McSeedContext *context = (McSeedContext *)calloc(1, sizeof(*context));
    if (!context)
        return NULL;
    context->version_id = version_id;
    context->version = version;
    context->epoch = 1;
    context->piece_buffer = (Piece *)calloc(
        MCSEED_PIECE_BUFFER_CAPACITY,
        sizeof(*context->piece_buffer)
    );
    context->village = village_provider(version);
    if (context->village.generate)
        context->village_buffer = calloc(
            MCSEED_JIGSAW_BUFFER_CAPACITY, sizeof(*context->village_buffer)
        );
    if (context->village.jigsaw) {
        context->jigsaw_workspace = mcjigsaw_workspace_create();
        if (version->mc >= MC_1_18) {
            setupTerrainNoise(&context->terrain, version->mc, 0);
            context->terrain_setup = 1;
        }
    }
    if (version->mc >= MC_1_18)
        context->spawn_search_workspace = create_spawn_search(version_id);
    else {
        setupGenerator(&context->overworld, version->mc, 0);
        context->setup_mask |= 1;
        size_t n = getMinLayerCacheSize(context->overworld.ls.entry_4,
            SPAWN_MAP_SIDE, SPAWN_MAP_SIDE);
        context->spawn_map = calloc(n, sizeof(*context->spawn_map));
    }
    if (!context->piece_buffer ||
        (version->mc <= MC_1_17 && !context->spawn_map) ||
        (context->village.generate && !context->village_buffer) ||
        (context->village.jigsaw && !context->jigsaw_workspace) ||
        (version->mc >= MC_1_18 && !context->spawn_search_workspace)) {
        mcseed_context_destroy(context);
        return NULL;
    }
    return context;
}

void mcseed_context_destroy(McSeedContext *context)
{
    if (!context)
        return;
    free(context->spawn_map);
    free(context->biomes.data);
    free(context->piece_buffer);
    free(context->village_buffer);
    mcjigsaw_workspace_destroy(context->jigsaw_workspace);
    free(context->spawn_search_workspace);
    free(context);
}

void mcseed_context_set_seed(McSeedContext *context, uint64_t seed)
{
    if (!context)
        return;
    context->seed = seed;
    if (++context->epoch == 0) {
        /* Only on counter wrap. The ordinary seed change touches no slots. */
        context->epoch = 1;
        context->scans.epoch = context->caves.epoch = 0;
        for (int i = 0; i < FILTER_SLOTS; ++i) context->plans[i].epoch = 0;
        for (int i = 0; i < COLUMN_SLOTS; ++i) {
            context->columns[i].epoch = 0;
            context->vertices[i].epoch = 0;
        }
        for (int i = 0; i < START_SLOTS; ++i) context->starts[i].epoch = 0;
        for (int i = 0; i < MCSEED_MAX_STRONGHOLDS; ++i) context->strongholds[i].epoch = 0;
    }
    context->ready_mask = 0;
    context->spawn_anchor_ready = 0;
    context->spawn_ready = 0;
    context->estimated_spawn_ready = 0;
    context->end_gateway_ready = 0;
    context->end_surface_ready = 0;
    context->portal.name = NULL;
    context->stronghold_pieces = 0;
    context->stronghold_locates = 0;
    context->terrain_ready = 0;
    context->spawn_surface_ready = 0;
    context->spawn_height_ready = 0;
    context->spawn_area.sx = 0;
    context->ocean_area.sx = 0;
}

/* Cubiomes indexedLerp uses two signed coordinates per gradient. A table
 * avoids eight unpredictable switches. Keep the original interpolation
 * order and the precomputed middle coordinate for the y=0 climate plane. */
static inline double gradient(int hash, double x, double y, double z)
{
    static const double g[16][3] = {
        { 1, 1, 0}, {-1, 1, 0}, { 1,-1, 0}, {-1,-1, 0},
        { 1, 0, 1}, {-1, 0, 1}, { 1, 0,-1}, {-1, 0,-1},
        { 0, 1, 1}, { 0,-1, 1}, { 0, 1,-1}, { 0,-1,-1},
        { 1, 1, 0}, { 0,-1, 1}, {-1, 1, 0}, { 0,-1,-1},
    };
    const double *v = g[hash & 15];
    return v[0]*x + v[1]*y + v[2]*z;
}

static inline double fade(double x)
{
    return x*x*x * (x * (x*6.0-15.0) + 10.0);
}

typedef struct PerlinCell {
    uint8_t aa, ab, ba, bb;
} PerlinCell;

static inline PerlinCell perlin_cell(const uint8_t *d, uint8_t hx, uint8_t hy, uint8_t hz)
{
    uint8_t a = d[hx] + hy, b = d[hx+1] + hy;
    return (PerlinCell){d[a] + hz, d[a+1] + hz, d[b] + hz, d[b+1] + hz};
}

static inline ATTR(always_inline) double interpolate_cell(const uint8_t *d, PerlinCell cell,
    double x, double y, double z, double ty)
{
    return lerp3(fade(x), ty, fade(z),
        gradient(d[cell.aa], x,y,z), gradient(d[cell.ba], x-1,y,z),
        gradient(d[cell.ab], x,y-1,z), gradient(d[cell.bb], x-1,y-1,z),
        gradient(d[cell.aa+1], x,y,z-1), gradient(d[cell.ba+1], x-1,y,z-1),
        gradient(d[cell.ab+1], x,y-1,z-1), gradient(d[cell.bb+1], x-1,y-1,z-1));
}

static inline double perlin(const PerlinNoise *p, double x, double y, double z,
    double yamp, double ymax, double yshift)
{
    x += p->a;
    z += p->c;
    double ix = floor(x), iz = floor(z);
    x -= ix;
    z -= iz;
    double ty = p->t2;
    uint8_t hx = (int64_t)ix, hz = (int64_t)iz, hy = p->h2;
    if (y == 0) {
        y = p->d2;
    } else {
        y += p->b;
        double iy = floor(y);
        y -= iy;
        hy = (int64_t)iy;
        ty = fade(y);
    }
    if (yamp)
        y -= floor((ymax >= 0 && ymax < y ? ymax : y) / yamp + yshift) * yamp;
    return interpolate_cell(p->d, perlin_cell(p->d, hx, hy, hz), x, y, z, ty);
}

static const double perlin_ratio = 337.0 / 331.0;

static inline double climate_octave(const PerlinNoise *p, double x, double z)
{
    return p->amplitude * perlin(p, x*p->lacunarity, 0, z*p->lacunarity, 0, 0, 0);
}

static inline double climate_plane(const DoublePerlinNoise *noise, double x, double z)
{
    double a = 0, b = 0;
    for (int i = 0; i < noise->octA.octcnt; ++i)
        a += climate_octave(noise->octA.octaves+i, x, z);
    for (int i = 0; i < noise->octB.octcnt; ++i)
        b += climate_octave(noise->octB.octaves+i, x*perlin_ratio, z*perlin_ratio);
    return (a + b) * noise->amplitude;
}

static inline double climate_shift_z(const DoublePerlinNoise *noise, double z, double x)
{
    double a = 0, b = 0;
    for (int i = 0; i < noise->octA.octcnt; ++i) {
        const PerlinNoise *p = noise->octA.octaves+i;
        a += p->amplitude * perlin(p, z*p->lacunarity, x*p->lacunarity, 0, 0, 0, 0);
    }
    for (int i = 0; i < noise->octB.octcnt; ++i) {
        const PerlinNoise *p = noise->octB.octaves+i;
        b += p->amplitude * perlin(p, z*perlin_ratio*p->lacunarity,
            x*perlin_ratio*p->lacunarity, 0, 0, 0, 0);
    }
    return (a + b) * noise->amplitude;
}

/* GPU spawn estimates intentionally share the double search above. All
 * biome queries, including spawn refinement, use the release's NoiseStack. */
static inline double biome_plane(const BiomeNoise *bn, int k, double x, double z)
{
    const DoublePerlinNoise *p = &bn->climate[k];
    return bn->mc >= MC_26_3 ? sampleNoiseStack(p, x, 0, z) : climate_plane(p, x, z);
}

static inline double biome_shift_z(const BiomeNoise *bn, double z, double x)
{
    const DoublePerlinNoise *p = &bn->climate[NP_SHIFT];
    return bn->mc >= MC_26_3 ? sampleNoiseStack(p, z, x, 0) : climate_shift_z(p, z, x);
}

/* Exact overworld quarts only. Coarse grid vertices and the double-only
 * spawn estimator must never populate these NoiseStack samples. */
static inline ClimateSample *climate_sample(McSeedContext *ctx, const BiomeNoise *bn, int x, int z)
{
    /* Match the row stride to the cache width. Odd strides keep
     * power-of-two steps from cycling through only a few slots. */
    unsigned slot = ((unsigned)x + (COLUMN_SIDE - 1u) * (unsigned)z) & (COLUMN_SLOTS - 1);
    ClimateSample *s = &ctx->columns[slot];
    if (s->epoch != ctx->epoch || s->x != x || s->z != z) {
        s->epoch = ctx->epoch;
        s->x = x;
        s->z = z;
        s->ready = 0;
        s->px = x + biome_plane(bn, NP_SHIFT, x, z)*4.0;
        s->pz = z + biome_shift_z(bn, z, x)*4.0;
    }
    return s;
}

static inline float sample_axis(ClimateSample *s, const BiomeNoise *bn, int k)
{
    if (!(s->ready & (1u << k))) {
        s->values[k] = (float)biome_plane(bn, k, s->px, s->pz);
        s->ready |= 1u << k;
    }
    return s->values[k];
}

static inline void spline_params(const float values[NP_MAX], float params[4])
{
    float w = values[NP_WEIRDNESS];
    params[0] = values[NP_CONTINENTALNESS];
    params[1] = values[NP_EROSION];
    params[2] = -(fabsf(fabsf(w) - 0.6666667F) - 0.33333334F) * 3.0F;
    params[3] = w;
}

static inline float climate_spline(const BiomeNoise *bn, const float values[NP_MAX])
{
    float params[4];
    spline_params(values, params);
    return getSpline(bn->sp, params);
}

static inline float sample_spline(ClimateSample *s, const BiomeNoise *bn)
{
    if (!(s->ready & (1u << NP_DEPTH))) {
        s->values[NP_DEPTH] = climate_spline(bn, s->values);
        s->ready |= 1u << NP_DEPTH;
    }
    return s->values[NP_DEPTH];
}

static int sampled_biome(McSeedContext *ctx, const BiomeNoise *bn, int x, int y, int z, float *height)
{
    ClimateSample *s = climate_sample(ctx, bn, x, z);
    int64_t np[NP_MAX];
    for (int k = 0; k < NP_MAX; ++k)
        if (k != NP_DEPTH)
            np[k] = (int64_t)(10000.0F * sample_axis(s, bn, k));
    float d = (float)(1.0 - (y*4)/128.0 - 83.0/160.0 + (sample_spline(s, bn) + 0.015F));
    np[NP_DEPTH] = (int64_t)(10000.0F * d);
    if (height)
        *height = (float)(np[NP_DEPTH] / 76.0);
    return climateToBiome(bn->mc, (const uint64_t *)np, NULL);
}

/* Keep the entire 1:4 locate window in the layer workspace. On a walk
 * outside it, amortize layer generation over the next few nearby steps. */
static int cached_layer_biome(const McSeedContext *ctx, int x, int z)
{
    Range a = ctx->spawn_area;
    int64_t dx = (int64_t)x - a.x, dz = (int64_t)z - a.z;
    if (dx < 0 || dz < 0 || dx >= a.sx || dz >= a.sz)
        return none;
    return ctx->spawn_map[dz*a.sx + dx];
}

/* The biome, hills and river chains share the deep-ocean layer. Its first
 * request normally covers both others. Only reuse exact subrectangles. */
static int spawn_ocean_map(const Layer *layer, int *out, int x, int z, int w, int h)
{
    McSeedContext *ctx = layer->data;
    Range a = ctx->ocean_area;
    int dx = x-a.x, dz = z-a.z;
    if (dx >= 0 && dz >= 0 && dx+w <= a.sx && dz+h <= a.sz) {
        for (int j = 0; j < h; ++j)
            memcpy(out+j*w, ctx->ocean_map+(dz+j)*a.sx+dx, w*sizeof(int));
        return 0;
    }
    int err = mapDeepOcean(layer, out, x, z, w, h);
    if (!err && w*h <= (int)(sizeof(ctx->ocean_map)/sizeof(int))) {
        ctx->ocean_area = (Range){256, x, z, w, h, 0, 1};
        memcpy(ctx->ocean_map, out, w*h*sizeof(int));
    }
    return err;
}

/* River IDs are reduced only after all zooms. Do that once per parent
 * cell, then compare five consecutive streams without data-dependent
 * branches. A separate destination row lets the compiler vectorize
 * the comparisons despite the overlap between input and output maps. */
static int spawn_rivers(const Layer *layer, int *out, int x, int z, int w, int h)
{
    enum { MAX_WIDTH = SPAWN_MAP_SIDE + 2 }; /* mapSmooth's one-cell border */
    if (w > MAX_WIDTH)
        return mapRiver(layer, out, x, z, w, h);
    int stride = w+2;
    int err = layer->p->getMap(layer->p, out, x-1, z-1, stride, h+2);
    if (err)
        return err;
    for (int i = 0; i < stride*(h+2); ++i)
        out[i] = out[i] >= 2 ? 2 + (out[i] & 1) : out[i];
    for (int j = 0; j < h; ++j) {
        const int *row = out + (j+1)*stride + 1;
        int result[MAX_WIDTH];
        for (int i = 0; i < w; ++i) {
            int same = (row[i] == row[i-1]) & (row[i] == row[i+1]) &
                (row[i] == row[i-stride]) & (row[i] == row[i+stride]);
            result[i] = same ? -1 : river;
        }
        memcpy(out + j*w, result, w*sizeof(int));
    }
    return 0;
}

static void generate_spawn_map(McSeedContext *ctx, Range r, int locating)
{
    Generator *g = &ctx->overworld;
    Layer *ocean = &g->ls.layers[L_DEEP_OCEAN_256];
    Layer original = *ocean;
    ocean->getMap = spawn_ocean_map;
    ocean->data = ctx;
    Layer *rivers = &g->ls.layers[L_RIVER_4];
    mapfunc_t *original_rivers = rivers->getMap;
    rivers->getMap = spawn_rivers;
    /* Ocean temperatures only replace ocean IDs. None are eligible
     * for the spawn lottery. Resolve them if a later kernel needs one. */
    ctx->pending_ocean_mix = locating && g->mc >= MC_1_13;
    const Layer *entry = ctx->pending_ocean_mix ? &g->ls.layers[L_RIVER_MIX_4] : g->ls.entry_4;
    genArea(entry, ctx->spawn_map, r.x, r.z, r.sx, r.sz);
    rivers->getMap = original_rivers;
    *ocean = original;
    ctx->spawn_area = r;
}

static Pos estimate_layer_spawn(McSeedContext *ctx, const Generator *g)
{
    const uint64_t valid = (1ULL << forest) | (1ULL << plains) | (1ULL << taiga) |
        (1ULL << taiga_hills) | (1ULL << wooded_hills) | (1ULL << jungle) | (1ULL << jungle_hills);
    int start = -LAYER_SPAWN_SEARCH / 4;
    Range r = {4, start, start, SPAWN_MAP_SIDE, SPAWN_MAP_SIDE, 63, 1};
    generate_spawn_map(ctx, r, 1);
    uint64_t rng;
    setSeed(&rng, g->seed);
    int selected = -1, n = 0;
    for (int i = 0; i < r.sx*r.sz; ++i) {
        unsigned id = ctx->spawn_map[i];
        if (id >= 64 || !(valid & (1ULL << id)))
            continue;
        /* Through 1.12 only replacements advance the reservoir count.
         * In 1.13+ the first match consumes no draw and is NOT counted
         * by locateBiome's passes output (a lone match falls back). */
        if (!n || !nextInt(&rng, n+1)) {
            selected = i;
            ++n;
        } else if (g->mc >= MC_1_13) {
            ++n;
        }
    }
    ctx->estimated_spawn_rng = rng;
    if (n <= (g->mc >= MC_1_13))
        return g->mc >= MC_1_9 ? (Pos){8, 8} : (Pos){0, 0};
    return (Pos){(r.x + selected%r.sx)*4, (r.z + selected/r.sx)*4};
}

static const int *spawn_kernel(McSeedContext *ctx, int x, int z)
{
    Range a = ctx->spawn_area;
    int dx = x-a.x, dz = z-a.z;
    int refill = dx < 2 || dz < 2 || dx+2 >= a.sx || dz+2 >= a.sz;
    if (!refill && ctx->pending_ocean_mix) {
        for (int j = dz-2; !refill && j <= dz+2; ++j)
            for (int i = dx-2; i <= dx+2; ++i)
                if (isOceanic(ctx->spawn_map[j*a.sx+i])) {
                    refill = 1;
                    break;
                }
    }
    if (refill) {
        enum { SIDE = 32 };
        a = (Range){4, x-SIDE/2, z-SIDE/2, SIDE, SIDE, 0, 1};
        generate_spawn_map(ctx, a, 0);
        dx = dz = SIDE/2;
    }
    return ctx->spawn_map + dz*a.sx + dx;
}

/* The block biome uses Voronoi, not necessarily the height kernel's
 * centre. Supply the exact parent window without regenerating the layers. */
static int spawn_block_biome(McSeedContext *ctx, const Generator *g)
{
    int x = ctx->spawn.x, z = ctx->spawn.z;
    if (g->mc >= MC_1_18) {
        int qx, qy, qz;
        voronoiAccess3D(g->sha, x, ctx->spawn_y, z, &qx, &qy, &qz);
        return sampled_biome(ctx, &g->bn, qx, qy, qz, NULL);
    }
    Range r = getVoronoiSrcRange((Range){1, x, z, 1, 1, 0, 1});
    const int *src = spawn_kernel(ctx, r.x, r.z);
    int out[3*3+1];
    for (int j = 0; j < r.sz; ++j)
        memcpy(out + j*r.sx, src + j*ctx->spawn_area.sx, r.sx*sizeof(int));
    Layer voronoi = *g->ls.entry_1;
    voronoi.p = NULL;
    return voronoi.getMap(&voronoi, out, x, z, 1, 1) ? none : out[0];
}

static const SurfaceNoise *spawn_surface_noise(McSeedContext *ctx)
{
    if (!ctx->spawn_surface_ready) {
        /* mapApproxHeight needs octdepth and both limits plus octmain.
         * octsurf is unused, but its shuffled permutations can consume
         * extra nextInt draws. A fixed skip would change rare seeds. */
        initSurfaceNoise(&ctx->spawn_surface, DIM_OVERWORLD, ctx->seed, ctx->version->mc);
        ctx->spawn_surface_ready = 1;
    }
    return &ctx->spawn_surface;
}

static double surface_octaves(const OctaveNoise *oct, double x, double yscale, double z, int y)
{
    double sum = 0, weight = 1;
    for (int i = 0; i < oct->octcnt; ++i) {
        double dy = y * yscale;
        sum += perlin(&oct->octaves[i], x, dy, z, yscale, dy, 0) * weight;
        x *= 0.5;
        z *= 0.5;
        yscale *= 0.5;
        weight *= 2;
    }
    return sum;
}

/* Evaluate the blend first. A clamped blend has only one contributing
 * limit. Each octave sum keeps sampleSurfaceNoise's accumulation order. */
static double layer_surface(const SurfaceNoise *sn, int x, int y, int z)
{
    double sx = 684.412 * sn->xzScale, sy = 684.412 * sn->yScale;
    double step = sx / sn->xzFactor;
    double t = 0.5 + 0.05 * surface_octaves(&sn->octmain, x*step, sy/sn->yFactor, z*step, y);
    double a = t >= 1 ? 0 : surface_octaves(&sn->octmin, x*sx, sy, z*sx, y) / 512;
    double b = t <= 0 ? 0 : surface_octaves(&sn->octmax, x*sx, sy, z*sx, y) / 512;
    return clampedLerp(t, a, b);
}

/* If levels 7, 8 and 9 are negative, the search starts with hi=8
 * and can only finish at or below level 7 (56 blocks). Test the two
 * blend limits from their largest octave down. Even after Y clamping
 * each gradient dot is <=2 and the remaining weights sum to less than
 * the current weight. Leave a rounding margin and fall back on doubt. */
static int below_grass(const SurfaceNoise *sn, int x, int z, double scale, double depth)
{
    double sx = 684.412 * sn->xzScale, sy = 684.412 * sn->yScale;
    for (int k = 7; k <= 9; ++k) {
        double fall = scale * (1 - 2*k/32.0 + (17./64)/40 - 0.46875 + depth);
        if (fall >= 0)
            return 0;
        double lo = fall, hi = fall;
        /* Bound the yet unsampled part of each 16-octave limit,
         * spending at most six octaves before the exact fallback. */
        double bound = 2.001 * (1 << sn->octmin.octcnt) / 512.0;
        int i = sn->octmin.octcnt;
        while (lo >= -bound || hi >= -bound) {
            if (i <= sn->octmin.octcnt-6 || i == 0 || lo > bound || hi > bound)
                return 0;
            --i;
            bound *= 0.5;
            double weight = (1 << i) / 512.0;
            double step = sy / (1 << i);
            double px = x*sx / (1 << i), pz = z*sx / (1 << i);
            lo += weight * perlin(sn->octmin.octaves+i, px, k*step, pz, step, k*step, 0);
            hi += weight * perlin(sn->octmax.octaves+i, px, k*step, pz, step, k*step, 0);
        }
    }
    return 1;
}

/* Single-column mapApproxHeight. Keep the float kernel, double reductions
 * and search order. Consecutive probes often share a height sample. */
static float layer_height(McSeedContext *ctx, const int *center, int x, int z, int grass)
{
    const SurfaceNoise *sn = spawn_surface_noise(ctx);
    double wt = 0, ws = 0, wd = 0, d0 = 0;
    getBiomeDepthAndScale(*center, &d0, NULL, NULL);
    for (int j = -2; j <= 2; ++j) {
        for (int i = -2; i <= 2; ++i) {
            double d = 0, s = 0;
            getBiomeDepthAndScale(center[j*ctx->spawn_area.sx+i], &d, &s, NULL);
            float weight = cubiomes_biome_kernel[(j+2)*5+i+2] / (d+2);
            if (d > d0)
                weight *= 0.5;
            wt += weight;
            ws += s * weight;
            wd += d * weight;
        }
    }
    double scale = 96 / ((ws/wt)*0.9 + 0.1);
    double depth = ((wd/wt)*4 - 1) / 8 * 17 / 64;
    if (grass > 56 && below_grass(sn, x, z, scale, depth))
        return 0;
    double off = sampleOctaveAmp(&sn->octdepth, x*200, 10, z*200, 1, 0, 1);
    off *= 65535./8000;
    if (off < 0) off *= -0.3;
    off = off*3 - 2;
    if (off > 1) off = 1;
    off *= 17./64;
    off *= off < 0 ? 1./28 : 1./40;

    int test = 8, lo = 0, hi = 32;
    double low = 0, high = 0;
    double samples[33];
    uint64_t seen = 0;
    do {
        for (int k = test; k <= test+1; ++k) {
            if (seen & (1ULL << k))
                continue;
            seen |= 1ULL << k;
            double fall = scale * (1 - 2*k/32.0 + off - 0.46875 + depth);
            double v = layer_surface(sn, x, k, z) + (fall > 0 ? 4*fall : fall);
            samples[k] = v;
            if (v >= 0 && k > lo) {
                lo = k;
                low = v;
            }
            if (v < 0 && k < hi) {
                hi = k;
                high = v;
            }
        }
        if (hi-lo <= 1)
            break;
        double dy = samples[test] / (samples[test] - samples[test+1]);
        dy = dy <= 0 ? floor(dy) : ceil(dy);
        if (dy <= lo-test) test = lo+1;
        else if (dy >= hi-test) test = hi-1;
        else test += (int)dy;
    } while (1);
    return (float)(8 * (low / (low-high) + lo));
}

static void save_spawn_height(McSeedContext *ctx, float height, int id)
{
    int y = (int)lroundf(height);
    if (ctx->version->mc < MC_1_18)
        y = (int)clamp_i64(y, ctx->version->y_min, ctx->version->y_max);
    ctx->spawn_y = y;
    ctx->spawn_height_biome = id;
    ctx->spawn_height_ready = 1;
}

static int layer_spawn_cell(McSeedContext *ctx, int x, int z)
{
    const int *center = spawn_kernel(ctx, x, z);
    int grass = 0;
    getBiomeDepthAndScale(*center, NULL, NULL, &grass);
    if (grass <= 0)
        return 0;
    float y = layer_height(ctx, center, x, z, grass);
    if (y < grass)
        return 0;
    save_spawn_height(ctx, y, *center);
    return 1;
}

static int modern_spawn_cell(McSeedContext *ctx, const BiomeNoise *bn, int x, int z,
    float *height, int *biome);

/* Same walk, spiral and X-major order as getSpawn. Retain the
 * winning height for the report. Modern mapApproxHeight uses only depth. */
static Pos refine_spawn(McSeedContext *ctx, Generator *g)
{
    Pos p = ctx->estimated_spawn;
    if (g->mc < MC_1_13) {
        uint64_t rng = ctx->estimated_spawn_rng;
        for (int i = 0; i < 1000; ++i) {
            if (layer_spawn_cell(ctx, p.x >> 2, p.z >> 2))
                break;
            p.x += nextInt(&rng, 64);
            p.x -= nextInt(&rng, 64);
            p.z += nextInt(&rng, 64);
            p.z -= nextInt(&rng, 64);
        }
        return p;
    }
    int modern = g->mc >= MC_1_18;
    int dx = 0, dz = 0, u = 0, v = -1;
    p.x &= ~15;
    p.z &= ~15;
    for (int k = 0; k < (modern ? 121 : 1024); ++k) {
        if (modern || (dx > -16 && dz > -16)) {
            int x = p.x + dx * 16, z = p.z + dz * 16;
            for (int i = 0; i < 4; ++i) {
                for (int j = 0; j < 4; ++j) {
                    int qx = (x >> 2)+i, qz = (z >> 2)+j;
                    if (modern) {
                        float y;
                        int id;
                        if (!modern_spawn_cell(ctx, &g->bn, qx, qz, &y, &id))
                            continue;
                        save_spawn_height(ctx, y, id);
                    } else if (!layer_spawn_cell(ctx, qx, qz)) {
                        continue;
                    }
                    return (Pos){x + i*4, z + j*4};
                }
            }
        }
        if (dx == dz || (dx < 0 && dx == -dz) || (dx > 0 && dx == 1 - dz)) {
            int old = u;
            u = -v;
            v = old;
        }
        dx += u;
        dz += v;
    }
    return (Pos){p.x + 8, p.z + 8};
}

static uint64_t spawn_penalty(int64_t v, const int64_t interval[2])
{
    int64_t d = v - clamp_i64(v, interval[0], interval[1]);
    return d*d;
}

static uint64_t spawn_fitness(const McSeedGpuSpawnConfig *profile, const BiomeNoise *bn,
    int x, int z, uint64_t best)
{
    uint64_t distance = (int64_t)x*x + (int64_t)z*z;
    uint64_t scale = profile->fitness_scale;
    if (profile->algorithm == MCSEED_GPU_SPAWN_MULTI_NOISE_QUARTIC) {
        double d = (double)distance / scale;
        distance = (uint64_t)(d*d * 1e8);
        scale = 1;
    }
    if (distance >= best)
        return distance;
    x >>= 2;
    z >>= 2;
    double px = x + climate_plane(&bn->climate[NP_SHIFT], x, z)*4;
    double pz = z + climate_shift_z(&bn->climate[NP_SHIFT], z, x)*4;
    static const int axes[] = {NP_WEIRDNESS, NP_CONTINENTALNESS, NP_EROSION,
                               NP_TEMPERATURE, NP_HUMIDITY};
    for (int i = 0; i < NP_MAX-1; ++i) {
        int k = axes[i];
        float value = (float)climate_plane(&bn->climate[k], px, pz);
        int64_t v = (int64_t)(10000.0F * value);
        uint64_t penalty = spawn_penalty(v, profile->targets[k]);
        if (k == NP_WEIRDNESS) {
            uint64_t alt = spawn_penalty(v, profile->targets[NP_MAX]);
            if (alt < penalty)
                penalty = alt;
        }
        distance += scale * penalty;
        if (distance >= best)
            break;
    }
    return distance;
}

static Pos estimate_modern_spawn(const SpawnSearch *search, const BiomeNoise *bn)
{
    Pos pos = {0, 0};
    uint64_t best = spawn_fitness(&search->profile, bn, 0, 0, UINT64_MAX);
    for (int pass = 0; pass < 2 && best; ++pass) {
        Pos origin = pos;
        for (int i = 0; i < search->count[pass]; ++i) {
            Pos offset = search->points[pass][i];
            int x = origin.x + offset.x, z = origin.z + offset.z;
            uint64_t d = spawn_fitness(&search->profile, bn, x, z, best);
            if (d < best) {
                pos = (Pos){x,z};
                best = d;
                if (!best) break;
            }
        }
    }
    return (Pos){(pos.x & ~15)+8, (pos.z & ~15)+8};
}

static void prepare_estimated_spawn(
    McSeedContext *context,
    Generator *generator
)
{
    if (context->estimated_spawn_ready)
        return;
    if (generator->mc <= MC_1_17)
        context->estimated_spawn = estimate_layer_spawn(context, generator);
    else
        context->estimated_spawn = estimate_modern_spawn(context->spawn_search_workspace,
            &generator->bn);
    context->estimated_spawn_ready = 1;
}

void mcseed_context_set_spawn_anchor(McSeedContext *context, int32_t x, int32_t z)
{
    if (!context)
        return;
    context->spawn_height_ready = 0;
    context->spawn = (Pos){x, z};
    context->spawn_anchor_ready = 1;
    context->spawn_ready = 0;
}

int32_t mcseed_spawn(McSeedContext *context, McSeedHit *spawn, int32_t *biome_id)
{
    Generator *generator;
    if (!context || !spawn)
        return -1;
    if (context->spawn_anchor_ready && !biome_id) {
        *spawn = (McSeedHit){context->spawn.x, INT32_MIN, context->spawn.z, 0};
        return 0;
    }
    generator = generator_for_dimension(context, DIM_OVERWORLD);
    if (!generator)
        return -2;

    if (!context->spawn_anchor_ready) {
        prepare_estimated_spawn(context, generator);
        context->spawn = refine_spawn(context, generator);
        context->spawn_anchor_ready = 1;
    }
    if (biome_id && !context->spawn_ready) {
        int biome;
        if (!context->spawn_height_ready) {
            float height = 64.0f;
            int id = none;
            int x = context->spawn.x >> 2, z = context->spawn.z >> 2;
            if (generator->mc <= MC_1_17) {
                const int *center = spawn_kernel(context, x, z);
                id = *center;
                height = layer_height(context, center, x, z, 0);
            } else {
                id = sampled_biome(context, &generator->bn, x, 0, z, &height);
            }
            save_spawn_height(context, height, id);
        }
        biome = spawn_block_biome(context, generator);
        if (biome == none)
            biome = context->spawn_height_biome;
        context->spawn_biome = biome;
        context->spawn_ready = 1;
    }

    spawn->x = context->spawn.x;
    spawn->y = biome_id ? context->spawn_y : INT32_MIN;
    spawn->z = context->spawn.z;
    spawn->id = 0;
    if (biome_id)
        *biome_id = context->spawn_biome;
    return 0;
}

int32_t mcseed_spawn_from_estimate(
    McSeedContext *context,
    int32_t estimate_x,
    int32_t estimate_z,
    McSeedHit *spawn,
    int32_t *biome_id
)
{
    if (!context || !spawn)
        return -1;
    /* Only the pre-1.13 random walk needs the RNG left by locateBiome. */
    if (context->version->mc < MC_1_13)
        return -2;
    context->spawn_height_ready = 0;
    context->estimated_spawn.x = estimate_x;
    context->estimated_spawn.z = estimate_z;
    context->estimated_spawn_rng = 0;
    context->estimated_spawn_ready = 1;
    context->spawn_anchor_ready = 0;
    context->spawn_ready = 0;
    return mcseed_spawn(context, spawn, biome_id);
}

int32_t mcseed_estimated_spawn(McSeedContext *context, McSeedHit *spawn)
{
    Generator *generator;
    if (!context || !spawn)
        return -1;
    generator = generator_for_dimension(context, DIM_OVERWORLD);
    if (!generator)
        return -2;
    prepare_estimated_spawn(context, generator);
    spawn->x = context->estimated_spawn.x;
    spawn->y = INT32_MIN;
    spawn->z = context->estimated_spawn.z;
    spawn->id = 0;
    return 0;
}

int32_t mcseed_estimated_spawn_reference(McSeedContext *context, McSeedHit *spawn)
{
    Generator *generator;
    Pos position;
    if (!context || !spawn)
        return -1;
    generator = generator_for_dimension(context, DIM_OVERWORLD);
    if (!generator)
        return -2;
    position = estimateSpawn(generator, NULL);
    spawn->x = position.x;
    spawn->y = INT32_MIN;
    spawn->z = position.z;
    spawn->id = 0;
    return 0;
}

static uint32_t horizontal_radius(uint32_t axis_bound)
{
    uint32_t squared_bound = 2 * axis_bound * axis_bound;
    uint32_t radius = 0;
    while (radius * radius < squared_bound)
        radius++;
    return radius;
}

/* 1.13-1.17 locateBiome samples multiples of four. Aligning down to a
 * chunk loses at most 12 blocks. getSpawn then adds [-15,16]
 * chunks and [0,12] blocks, so each delta is in [-252,268]. Both the
 * fallback estimate (8,8) and fallback chunk centre obey these bounds. */
int32_t mcseed_spawn_refinement_radius(int32_t version_id, uint32_t *radius)
{
    const McSeedVersion *version = mcseed_version_at(version_id);
    if (!version || !radius)
        return -1;
    if (version->mc < MC_1_13)
        return 0;

    /*
     * Modern getSpawn scans offsets j,k in [-5,5]. Relative to the estimated
     * chunk centre, a sampled block coordinate is j*16 - 8 + {0,4,8,12}, so
     * the maximum absolute offset on either axis is 5*16+8 = 88 blocks.
     */
    *radius = horizontal_radius(version->mc <= MC_1_17 ? LAYER_SPAWN_DELTA : 5 * 16 + 8);
    return 1;
}

int32_t mcseed_spawn_origin_radius(int32_t version_id, uint32_t *radius)
{
    const McSeedVersion *version = mcseed_version_at(version_id);
    uint32_t refinement_radius;
    McSeedGpuSpawnConfig config;
    int32_t status;
    if (!version || !radius)
        return -1;
    if (version->mc >= MC_1_13 && version->mc <= MC_1_17) {
        *radius = horizontal_radius(LAYER_SPAWN_SEARCH + LAYER_SPAWN_DELTA);
        return 1;
    }
    if (mcseed_spawn_search_config(version_id, &config) != 1)
        return 0;
    uint32_t estimate_radius = config.outer_radius + config.inner_radius +
        config.output_rounding_radius;
    status = mcseed_spawn_refinement_radius(version_id, &refinement_radius);
    if (status != 1)
        return status;
    if ((uint32_t)estimate_radius > UINT32_MAX - refinement_radius)
        return -2;
    *radius = (uint32_t)estimate_radius + refinement_radius;
    return 1;
}

static const SurfaceNoise *end_surface_noise(McSeedContext *context)
{
    if (!context->end_surface_ready) {
        initSurfaceNoise(&context->end_surface, DIM_END, context->seed, context->version->mc);
        context->end_surface_ready = 1;
    }
    return &context->end_surface;
}

/* getEndHeightNoise scans a 25x25 simplex window for each 8-block
 * column. Scan their union once, scattering only the rare island centres
 * to the columns whose original windows contain them. Division by two
 * is truncation towards zero, including for negative odd coordinates. */
enum { GATEWAY_SIDE = 33, END_GRID = (GATEWAY_SIDE-1)/8 + 2, END_TOP = 18 };

typedef struct EndGrid {
    double depth[END_GRID][END_GRID];
    double density[END_GRID][END_GRID][END_TOP+1];
    int x, z, side;
} EndGrid;

static void end_depths(EndGrid *grid, const EndNoise *en, int x, int z, int side)
{
    enum { R = 12 };
    int64_t height[END_GRID][END_GRID];
    grid->x = x;
    grid->z = z;
    grid->side = side;
    for (int j = 0; j < side; ++j)
        for (int i = 0; i < side; ++i)
            height[j][i] = 64 * ((int64_t)(x+i)*(x+i) + (int64_t)(z+j)*(z+j));

    for (int rz = z/2-R; rz <= (z+side-1)/2+R; ++rz) {
        for (int rx = x/2-R; rx <= (x+side-1)/2+R; ++rx) {
            if ((int64_t)rx*rx + (int64_t)rz*rz <= 4096 ||
                sampleSimplex2D(&en->perlin, rx, rz) >= -0.9f)
                continue;
            int v = (uint64_t)(fabsf((float)rx)*3439.0f + fabsf((float)rz)*147.0f) % 13 + 9;
            for (int j = 0; j < side; ++j) {
                if (abs(rz - (z+j)/2) > R) continue;
                int dz = z+j - 2*rz;
                for (int i = 0; i < side; ++i) {
                    if (abs(rx - (x+i)/2) > R) continue;
                    int dx = x+i - 2*rx;
                    int d = (dx*dx+dz*dz)*v*v;
                    if (d < height[j][i])
                        height[j][i] = d;
                }
            }
        }
    }
    for (int j = 0; j < side; ++j) {
        for (int i = 0; i < side; ++i) {
            float h = 100 - sqrtf((float)height[j][i]);
            grid->depth[j][i] = (h < -100 ? -100 : h > 80 ? 80 : h) - 8.0f;
        }
    }
}

/* As in sampleSurfaceNoiseBetween, the two limit sums run from the
 * largest contribution down. Keep its exact stopping rules, including
 * the clamped pivot used by the gateway ray's occupancy probe. */
static double end_surface(const SurfaceNoise *sn, int x, int k, int z, double lo, double hi)
{
    double sx = 684.412 * sn->xzScale, sy = 684.412 * sn->yScale;
    double yshift = sn->perlinMode == PERLIN_1_17 ? (double)1.0e-7f : 0.0;
    double a = 0, b = 0, t = 0.5;
    double scale = 1./32768, amp = 64;
    for (int i = 15; i >= 0; --i, scale *= 2, amp *= 0.5) {
        double dx = x*sx*scale, dz = z*sx*scale, step = sy*scale, dy = k*step;
        a += perlin(sn->octmin.octaves+i, dx, dy, dz, step, dy, yshift) * amp;
        b += perlin(sn->octmax.octaves+i, dx, dy, dz, step, dy, yshift) * amp;
        if (a-amp > hi && b-amp > hi) return hi;
        if (a+amp < lo && b+amp < lo) return lo;
    }
    sx /= sn->xzFactor;
    sy /= sn->yFactor;
    scale = 1./128;
    amp = 0.05*128;
    for (int i = 7; i >= 0; --i, scale *= 2, amp *= 0.5) {
        double step = sy*scale, dy = k*step;
        t += perlin(sn->octmain.octaves+i, x*sx*scale, dy, z*sx*scale, step, dy, yshift) * amp;
        if (t-amp > 1) return b;
        if (t+amp < 0) return a;
    }
    return clampedLerp(t, a, b);
}

static inline double end_drop(int k, double noise)
{
    double upper = k <= 14 ? 1 : (78-k)/64.0;
    double lower = k >= 8 ? 1 : (k-1)/7.0;
    return lerp(lower, -30, lerp(upper, -3000, noise));
}

/* sampleNoiseColumnEnd, one horizontal slice. */
static int end_slice(EndGrid *grid, const SurfaceNoise *sn, int k)
{
    int positive = 0;
    for (int j = 0; j < grid->side; ++j) {
        for (int i = 0; i < grid->side; ++i) {
            double noise = end_surface(sn, grid->x+i, k, grid->z+j, -128, 128);
            double d = end_drop(k, noise + grid->depth[j][i]);
            grid->density[j][i][k] = d;
            positive |= d > 0;
        }
    }
    return positive;
}

static int end_height(const EndGrid *grid, int x, int z, int lo, int hi)
{
    int i = (x >> 3) - grid->x, j = (z >> 3) - grid->z;
    return getSurfaceHeight(grid->density[j][i]+lo, grid->density[j+1][i]+lo,
        grid->density[j][i+1]+lo, grid->density[j+1][i+1]+lo,
        lo, hi, 4, (x & 7)/8.0, (z & 7)/8.0);
}

/* A city needs all four rotated foundation corners at Y >= 60.
 * Leave the overflow rings (NaN columns) to the original implementation. */
static int city_terrain(const Generator *g, const SurfaceNoise *sn, Pos p)
{
    int cx = p.x >> 4, cz = p.z >> 4;
    int x = cx*16+7, z = cz*16+7;
    int64_t ax = abs(2*cx)+2, az = abs(2*cz)+2;
    if (g->mc > MC_1_13 && g->mc < MC_26_3 && ax*ax + az*az > INT_MAX)
        return isViableEndCityTerrain(g, sn, p.x, p.z);
    uint64_t rng;
    int legacy = g->mc <= MC_1_12;
    if (legacy) {
        setSeed(&rng, (int32_t)(cx + cz*10387313U));
        ++z; /* ChunkPrimer reads the preceding Y in the next Z column. */
    } else if (g->mc <= MC_1_18)
        setSeed(&rng, cx + cz*10387313ULL);
    else
        rng = chunkGenerateRnd(g->seed, cx, cz);
    int rotation = nextInt(&rng, 4);
    int dx = rotation == 1 || rotation == 2 ? -5 : 5, dz = rotation >= 2 ? -5 : 5;
    EndGrid grid;
    end_depths(&grid, &g->en, 2*cx, 2*cz, 3);
    int lo = 15 - legacy;
    for (int k = lo; k <= END_TOP; ++k)
        end_slice(&grid, sn, k);
    for (int i = 0; i < 2; ++i)
        for (int j = 0; j < 2; ++j)
            if (end_height(&grid, x+i*dx, z+j*dz, lo, END_TOP) + legacy < 60)
                return 0;
    return 1;
}

static int empty_after_interpolation(EndGrid *grid, const SurfaceNoise *sn)
{
    for (int y = 2; y <= END_TOP; ++y)
        end_slice(grid, sn, y);
    for (int dz = 0; dz < 16; ++dz)
        for (int dx = 0; dx < 16; ++dx)
            if (end_height(grid, grid->x*8+dx, grid->z*8+dz, 2, END_TOP))
                return 0;
    return 1;
}

/* Use the same occupancy probes as isEndChunkEmpty. Negative probes
 * in the four inner columns need not be repeated in the boundary pass.
 * Defer the exact interpolation to the ambiguous positive cases. */
static int gateway_empty(const EndNoise *en, const SurfaceNoise *sn, uint64_t seed, Pos c)
{
    int x = 16*c.x, z = 16*c.z;
    for (int j = -1; j <= 1; ++j) {
        for (int i = -1; i <= 1; ++i) {
            EndIsland islands[2];
            int n = getEndIslands(islands, en->mc, seed, c.x+i, c.z+j);
            while (n-- > 0) {
                const EndIsland *is = islands+n;
                if (is->x + is->r <= x || is->z + is->r <= z ||
                    is->x - is->r > x+15 || is->z - is->r > z+15)
                    continue;
                int id;
                mapEndBiome(en, &id, is->x >> 4, is->z >> 4, 1, 1);
                if (id == small_end_islands)
                    return 0;
            }
        }
    }
    EndGrid grid;
    end_depths(&grid, en, 2*c.x, 2*c.z, 3);
    static const double pivot[] = {
        0, 0, 180, 75, 40, 22.5, 12, 5, 0, 0, 0, 0, 0, 0, 0,
        1000./21, 3000./31, 9000./61
    };
    for (int pass = 0; pass < 2; ++pass) {
        for (int i = 0; i < 2+pass; ++i) {
            for (int j = 0; j < 2+pass; ++j) {
                double d = grid.depth[j][i];
                for (int k = pass ? 2 : 8; k < (pass ? END_TOP : 15); ++k) {
                    if (pass && i < 2 && j < 2 && k >= 8 && k <= 14)
                        continue;
                    double p = pivot[k] - d;
                    double v = d + end_surface(sn, grid.x+i, k, grid.z+j, p-0.001, p+0.001);
                    if (end_drop(k, v) > 0)
                        return pass ? empty_after_interpolation(&grid, sn) : 0;
                }
            }
        }
    }
    return 1;
}

static int gateway_chunk(const EndNoise *en, const SurfaceNoise *sn, uint64_t seed,
    Pos src, Pos *chunk)
{
    double inv = 1.0 / sqrt(src.x*src.x + src.z*src.z);
    double dx = src.x*inv, dz = src.z*inv;
    double x = dx*1024, z = dz*1024;
    *chunk = (Pos){(int)floor(x) >> 4, (int)floor(z) >> 4};
    int forward = gateway_empty(en, sn, seed, *chunk);
    dx *= forward ? 16 : -16;
    dz *= forward ? 16 : -16;
    for (int i = 0; i < 16; ++i) {
        x += dx;
        z += dz;
        Pos p = {(int)floor(x) >> 4, (int)floor(z) >> 4};
        if (p.x == chunk->x && p.z == chunk->z)
            continue;
        int empty = gateway_empty(en, sn, seed, p);
        if (forward || !empty)
            *chunk = p;
        if (empty != forward)
            return 1;
    }
    return !forward;
}

static Pos gateway_exit(const EndNoise *en, const SurfaceNoise *sn, uint64_t seed, Pos src)
{
    Pos chunk;
    /* Older versions and the artificial fallback island have different
     * destination rules. Delegate those cases to Cubiomes. */
    if (en->mc <= MC_1_16 || !gateway_chunk(en, sn, seed, src, &chunk))
        return getLinkedGatewayPos(en, sn, seed, src);

    enum { SIDE = GATEWAY_SIDE };
    int x = chunk.x * 16 - 1, z = chunk.z * 16 - 1;
    float islands[SIDE*SIDE] = {0};
    mapEndIslandHeight(islands, en, seed, x, z, SIDE, SIDE, 1);
    int high = 0;
    Pos best = {x, z};
    for (int i = 0; i < SIDE; ++i) {
        for (int j = 0; j < SIDE; ++j) {
            if (islands[j*SIDE+i] > high) {
                high = (int)islands[j*SIDE+i];
                best = (Pos){x+i, z+j};
            }
        }
    }

    EndGrid grid;
    end_depths(&grid, en, x >> 3, z >> 3, END_GRID);
    int above = end_slice(&grid, sn, END_TOP);
    for (int k = END_TOP-1; k >= 2 && k*4+3 >= high; --k) {
        int below = end_slice(&grid, sn, k);
        /* Trilinear interpolation is a convex combination. A slab
         * with no positive vertex cannot contain a solid block. */
        if (below || above) {
            for (int i = 0; i < SIDE; ++i) {
                for (int j = 0; j < SIDE; ++j) {
                    int h = end_height(&grid, x+i, z+j, k, k+1);
                    if (h > high || (h == high && (x+i < best.x ||
                            (x+i == best.x && z+j < best.z)))) {
                        high = h;
                        best = (Pos){x+i, z+j};
                    }
                }
            }
        }
        above = below;
    }
    return best;
}

int32_t mcseed_first_end_gateway_exit(
    McSeedContext *context,
    McSeedHit *exit
)
{
    Generator *generator;
    if (!context || !exit || !context->version->end_gateway)
        return -1;
    generator = generator_for_dimension(context, DIM_END);
    if (!generator)
        return -2;

    if (!context->end_gateway_ready) {
        Pos gateways[MCSEED_END_GATEWAY_COUNT];
        getFixedEndGateways(
            context->version->mc,
            context->seed,
            gateways
        );
        context->end_gateway = gateway_exit(
            &generator->en,
            end_surface_noise(context),
            context->seed,
            gateways[0]
        );
        context->end_gateway_ready = 1;
    }

    exit->x = context->end_gateway.x;
    exit->y = INT32_MIN;
    exit->z = context->end_gateway.z;
    exit->id = 0;
    return 0;
}

int32_t mcseed_end_gateway_gpu_margin(int32_t version_id, uint32_t *radius)
{
    const McSeedVersion *version = mcseed_version_at(version_id);
    if (!version || !radius)
        return -1;
    if (!version->gpu_end_gateway)
        return 0;
    *radius = MCSEED_END_GATEWAY_GPU_MARGIN;
    return 1;
}

const char *mcseed_biome_name_from_id(int32_t version_id, int32_t id)
{
    const McSeedVersion *version = mcseed_version_at(version_id);
    if (!version || !biomeExists(version->mc, id))
        return NULL;
    return biome2str(version->mc, id);
}

int32_t mcseed_biome_count(int32_t version_id)
{
    int32_t count = 0;
    for (int32_t id = 0; id <= UINT8_MAX; id++) {
        if (mcseed_biome_name_from_id(version_id, id))
            count++;
    }
    return count;
}

int32_t mcseed_biome_id_at(int32_t version_id, int32_t index)
{
    if (index < 0)
        return none;
    for (int32_t id = 0; id <= UINT8_MAX; id++) {
        if (mcseed_biome_name_from_id(version_id, id) && index-- == 0)
            return id;
    }
    return none;
}

const char *mcseed_biome_name_at(int32_t version_id, int32_t index)
{
    return mcseed_biome_name_from_id(version_id, mcseed_biome_id_at(version_id, index));
}

int32_t mcseed_biome_dimension_at(int32_t version_id, int32_t index)
{
    int32_t id = mcseed_biome_id_at(version_id, index);
    return id == none ? DIM_UNDEF : getDimension(id);
}

int32_t mcseed_biome_id_from_name(int32_t version_id, const char *name)
{
    name = without_namespace(name);
    if (!name)
        return none;
    for (int32_t id = 0; id <= UINT8_MAX; id++) {
        const char *candidate = mcseed_biome_name_from_id(version_id, id);
        if (candidate && strcmp(name, candidate) == 0)
            return id;
    }
    return none;
}

int32_t mcseed_structure_count(int32_t version_id)
{
    const McSeedVersion *version = mcseed_version_at(version_id);
    int32_t count = 0;
    for (size_t i = 0; i < STRUCTURE_COUNT; i++)
        count += structure_available(version, &STRUCTURES[i]);
    return count;
}

static const McSeedStructureInfo *structure_at(int32_t version_id, int32_t index)
{
    const McSeedVersion *version = mcseed_version_at(version_id);
    if (index < 0)
        return NULL;
    for (size_t i = 0; i < STRUCTURE_COUNT; i++) {
        if (structure_available(version, &STRUCTURES[i]) && index-- == 0)
            return &STRUCTURES[i];
    }
    return NULL;
}

const char *mcseed_structure_name_at(int32_t version_id, int32_t index)
{
    const McSeedStructureInfo *info = structure_at(version_id, index);
    return info ? info->name : NULL;
}

int32_t mcseed_structure_id_at(int32_t version_id, int32_t index)
{
    const McSeedStructureInfo *info = structure_at(version_id, index);
    return info ? info->id : -1;
}

int32_t mcseed_structure_dimension_at(int32_t version_id, int32_t index)
{
    const McSeedStructureInfo *info = structure_at(version_id, index);
    return info ? info->dimension : DIM_UNDEF;
}

int32_t mcseed_structure_accuracy_at(int32_t version_id, int32_t index)
{
    const McSeedStructureInfo *info = structure_at(version_id, index);
    return info ? info->accuracy : -1;
}

int32_t mcseed_structure_id_from_name(int32_t version_id, const char *name)
{
    static const struct { const char *alias; const char *canonical; } aliases[] = {
        {"outpost", "pillager_outpost"},
        {"woodland_mansion", "mansion"},
        {"jungle_temple", "jungle_pyramid"},
        {"ocean_monument", "monument"},
        {"bastion", "bastion_remnant"},
        {"treasure", "buried_treasure"},
        {"ruined_portal_n", "ruined_portal_nether"},
    };
    const McSeedVersion *version = mcseed_version_at(version_id);
    name = without_namespace(name);
    if (!name)
        return -1;
    for (size_t i = 0; i < sizeof(aliases) / sizeof(*aliases); i++) {
        if (strcmp(name, aliases[i].alias) == 0) {
            name = aliases[i].canonical;
            break;
        }
    }
    for (size_t i = 0; i < STRUCTURE_COUNT; i++) {
        if (strcmp(name, STRUCTURES[i].name) == 0 &&
            structure_available(version, &STRUCTURES[i]))
            return STRUCTURES[i].id;
    }
    return -1;
}

int32_t mcseed_structure_gpu_config(
    int32_t version_id,
    int32_t structure_id,
    McSeedGpuStructureConfig *output
)
{
    const McSeedVersion *version = mcseed_version_at(version_id);
    const McSeedStructureInfo *info = structure_by_id(version, structure_id);
    StructureConfig config;
    int32_t kind;
    int32_t flags = 0;
    if (!version || !output)
        return -1;
    memset(output, 0, sizeof(*output));
    if (!info)
        return 0;

    if (info->cubiomes_type == Stronghold) {
        if (!version->gpu_stronghold)
            return 0;
        output->kind = MCSEED_GPU_PLACEMENT_STRONGHOLD;
        output->salt = version->stronghold_count;
        output->region_size = version->stronghold_distance;
        output->chunk_range = version->stronghold_spread;
        output->reserved = MCSEED_STRONGHOLD_LOCATE_MARGIN +
            MCSEED_STRONGHOLD_GPU_MATH_MARGIN;
        return 1;
    } else {
        if (!getStructureConfig(
                info->cubiomes_type,
                version->mc,
                &config
            ))
            return 0;
        switch (info->cubiomes_type) {
        case Monument:
        case Mansion:
            kind = MCSEED_GPU_PLACEMENT_LARGE;
            break;
        case End_City:
            kind = MCSEED_GPU_PLACEMENT_LARGE;
            flags |= MCSEED_GPU_PLACEMENT_END_DISTANCE;
            break;
        case Outpost:
            kind = MCSEED_GPU_PLACEMENT_OUTPOST;
            break;
        case Treasure:
            kind = MCSEED_GPU_PLACEMENT_TREASURE;
            break;
        case Fortress:
            if (version->mc <= MC_1_15)
                kind = MCSEED_GPU_PLACEMENT_FORTRESS_115;
            else if (version->mc <= MC_1_17)
                kind = MCSEED_GPU_PLACEMENT_FORTRESS_116;
            else
                kind = MCSEED_GPU_PLACEMENT_FORTRESS;
            break;
        case Bastion:
            kind = version->mc <= MC_1_17
                ? MCSEED_GPU_PLACEMENT_BASTION_116 : MCSEED_GPU_PLACEMENT_BASTION;
            break;
        case Desert_Pyramid:
        case Jungle_Pyramid:
        case Swamp_Hut:
        case Igloo:
        case Village:
        case Ocean_Ruin:
        case Shipwreck:
        case Ruined_Portal:
        case Ruined_Portal_N:
        case Ancient_City:
        case Trail_Ruins:
        case Trial_Chambers:
        case Abandoned_Camp:
        case Nether_Fossil:
            kind = MCSEED_GPU_PLACEMENT_FEATURE;
            break;
        case Mineshaft:
        default:
            return 0;
        }
    }

    output->kind = kind;
    output->salt = config.salt;
    output->region_size = config.regionSize;
    output->chunk_range = config.chunkRange;
    output->flags = flags;
    return 1;
}

/* A negative index counts all entries. For a lookup stop at the requested
 * entry, preserving the stable order of static selectors followed by templates. */
static int32_t enumerate_pieces(
    const McSeedVersion *version, int32_t index, McSeedPieceInfo *result
)
{
    const McSeedVillageProvider village = village_provider(version);
    const McJigsawData *data = village.jigsaw;
    int32_t count = (int32_t)village.selector_count;
    if (index >= 0 && index < count) {
        *result = village.selectors[index];
        return count;
    }
    int32_t previous_parent = -1;
    int available = 0;
    for (size_t i = 0; i < STATIC_PIECE_COUNT; i++) {
        const McSeedPieceInfo *piece = &STATIC_PIECES[i];
        if (piece->structure_id != previous_parent) {
            previous_parent = piece->structure_id;
            available = structure_by_id(version, previous_parent) != NULL;
        }
        if (available && count++ == index) {
            *result = *piece;
            return count;
        }
    }
    if (data) {
        for (size_t i = 0; i < data->element_count; i++) {
            const McJigsawElementData *element = &data->elements[i];
            if (element->kind == MCJIGSAW_ELEMENT_EMPTY)
                continue;
            if (count++ == index) {
                *result = (McSeedPieceInfo){
                    MCSEED_ID_VILLAGE, MCSEED_PIECE_APPROXIMATE_TERRAIN, 0, element->name
                };
                return count;
            }
        }
    }
    return count;
}

int32_t mcseed_piece_count(int32_t version_id)
{
    return enumerate_pieces(mcseed_version_at(version_id), -1, NULL);
}

static McSeedPieceInfo piece_at(int32_t version_id, int32_t index)
{
    McSeedPieceInfo piece = {-1, -1, -1, NULL};
    if (index >= 0)
        enumerate_pieces(mcseed_version_at(version_id), index, &piece);
    return piece;
}

const char *mcseed_piece_name_at(int32_t version_id, int32_t index)
{
    return piece_at(version_id, index).name;
}

int32_t mcseed_piece_structure_id_at(int32_t version_id, int32_t index)
{
    return piece_at(version_id, index).structure_id;
}

int32_t mcseed_piece_accuracy_at(int32_t version_id, int32_t index)
{
    return piece_at(version_id, index).accuracy;
}

int32_t mcseed_piece_is_group_at(int32_t version_id, int32_t index)
{
    return piece_at(version_id, index).is_group;
}

int32_t mcseed_piece_selector_valid(int32_t version_id, int32_t structure_id, const char *name)
{
    const McSeedVersion *version = mcseed_version_at(version_id);
    const McSeedVillageProvider village = village_provider(version);
    const McJigsawData *data = village.jigsaw;
    name = without_namespace(name);
    if (!name || !structure_by_id(version, structure_id))
        return 0;
    const int is_village = structure_id == MCSEED_ID_VILLAGE;
    const McSeedPieceInfo *pieces = is_village ? village.selectors : STATIC_PIECES;
    size_t count = is_village ? village.selector_count : STATIC_PIECE_COUNT;
    for (size_t i = 0; i < count; i++) {
        if (pieces[i].structure_id == structure_id && strcmp(pieces[i].name, name) == 0)
            return 1;
    }
    if (is_village && data) {
        for (size_t i = 0; i < data->element_count; i++) {
            if (data->elements[i].kind != MCJIGSAW_ELEMENT_EMPTY &&
                strcmp(data->elements[i].name, name) == 0)
                return 1;
        }
    }
    return 0;
}

/* climateToBiome's table selector is private to biomenoise.c. The leaf
 * format and version boundaries below follow that function. */
#define TREE(name) (BiomeTree){name##_steps, &name##_param[0][0], name##_nodes, \
    name##_order, sizeof(name##_nodes) / sizeof(uint64_t), mc}
static BiomeTree climate_tree(int mc)
{
    if (mc >= MC_26_4) return TREE(btree264);
    if (mc >= MC_26_3) return TREE(btree263);
    if (mc >= MC_26_2) return TREE(btree262);
    if (mc >= MC_1_21_5) return TREE(btree215);
    if (mc >= MC_1_21_4) return TREE(btree21wd);
    if (mc >= MC_1_20_6) return TREE(btree20);
    if (mc >= MC_1_19_4) return TREE(btree19);
    if (mc >= MC_1_19_2) return TREE(btree192);
    return TREE(btree18);
}
#undef TREE

enum { GRID_STEP = 8, BIOME_TILE = 256 + GRID_STEP, FLAT_TILE = 64, GRID_PAD = 2,
       CAVE_STEP = GRID_STEP / 2, GRID_SIDE = (BIOME_TILE + 2 * GRID_PAD * GRID_STEP) / CAVE_STEP + 1 };

static void extend_box(ClimateBox *box, const BiomeTree *tree, uint64_t node)
{
    for (int k = 0; k < NP_MAX; k++, node >>= 8) {
        const int32_t *p = tree->param + 2 * (node & 255);
        if (p[0] < box->lo[k]) box->lo[k] = p[0];
        /* From 26.4 the upper endpoint is excluded. Keep the raw depth
         * planes for the singleton distance rule in surface_distance. */
        int hi = p[1] - (tree->mc >= MC_26_4 && k != NP_DEPTH);
        if (hi > box->hi[k]) box->hi[k] = hi;
    }
}

/* For a coordinate u in [0,1] the squared distance to a corner, averaged
 * with fade weights, is u*u + (1-2*u)*fade(u) <= u*(1-u) <= 1/4.
 * (fade(u) <= u below 1/2 and the reverse above.) With gradient norm
 * sqrt(2), Cauchy-Schwarz bounds the trilinear sum by sqrt(3/2).
 * Round up for double arithmetic. This applies only without Y clamping. */
static const double climate_bound = 1.225;

static void prepare_suffix(ClimateFilter *f, const DoublePerlinNoise *p, int k)
{
    int n = p->octA.octcnt;
    if (n != p->octB.octcnt || n > CLIMATE_OCTAVES)
        return;
    double rest = 0;
    for (int i = n-1; i >= 0; --i) {
        f->suffix[k][i] = rest;
        rest += climate_bound * fabs(p->amplitude) *
            (fabs(p->octA.octaves[i].amplitude) + fabs(p->octB.octaves[i].amplitude));
    }
    f->bounded[k] = 1;
}

/* Interleave A and B but never regroup the sums. Two fixed-point units
 * cover float conversion, multiplication, truncation and double rounding
 * for every supported climate profile. Preserve both closed endpoints. */
static inline int bounded_climate(const ClimateFilter *f, const DoublePerlinNoise *p,
    int k, double x, double z, int noise_stack, double slack, double *value)
{
    double a = 0, b = 0;
    double lo = (f->target.lo[k] - slack) / 10000;
    double hi = (f->target.hi[k] + slack) / 10000;
    if (noise_stack) {
        float sum = 0;
        for (int i = 0; i < p->octA.octcnt; ++i) {
            sum = sampleNoiseStackPair(p, i, sum, x, 0, z);
            if (sum + f->suffix[k][i] < lo) return -1;
            if (sum - f->suffix[k][i] > hi) return 1;
        }
        *value = sum;
        return 0;
    }
    for (int i = 0; i < p->octA.octcnt; ++i) {
        a += climate_octave(p->octA.octaves+i, x, z);
        b += climate_octave(p->octB.octaves+i, x*perlin_ratio, z*perlin_ratio);
        double v = (a+b) * p->amplitude;
        if (v + f->suffix[k][i] < lo) return -1;
        if (v - f->suffix[k][i] > hi) return 1;
    }
    *value = (a+b) * p->amplitude;
    return 0;
}

/* For every horizontal coordinate in the surface box there is a leaf
 * at each of its two depth planes (exhaustively checked in the tests).
 * Projection onto this box therefore supplies a real competitor. At the
 * same depth a surface target cannot win outside its horizontal intervals,
 * except beyond a shared outer edge. Cave leaves need a distance test. */
static int prepare_climate_filter(ClimateFilter *f, const BiomeNoise *bn,
    const uint8_t targets[256])
{
    BiomeTree tree = climate_tree(bn->mc);
    f->exclusive_max = bn->mc >= MC_26_4;
    f->noise_stack = bn->mc >= MC_26_3;
    for (int k = 0; k < NP_MAX; ++k) {
        f->surface.lo[k] = f->target.lo[k] = INT_MAX;
        f->surface.hi[k] = f->target.hi[k] = INT_MIN;
    }
    for (unsigned i = 0; i < tree.len; ++i) {
        uint64_t node = tree.nodes[i];
        if ((node >> 56) != 255)
            continue;
        const int32_t *d = tree.param + 2 * ((node >> (8 * NP_DEPTH)) & 255);
        int plane = d[0] == d[1] && (d[0] == 0 || d[0] == 10000);
        if (plane)
            extend_box(&f->surface, &tree, node);
        if (targets[(node >> 48) & 255]) {
            extend_box(&f->target, &tree, node);
            if (!plane)
                f->special = 1;
        }
    }
    if (f->target.lo[0] > f->target.hi[0])
        return 0;

    /* Between the planes the maximum depth advantage is half their
     * separation, squared. Outside them a contained interval cannot
     * gain at all. Deep dark extends past the second plane, so its
     * advantage needs the actual depth range. */
    int64_t half = (f->surface.hi[NP_DEPTH] - f->surface.lo[NP_DEPTH]) / 2;
    f->depth_slack = half * half;
    f->step = f->special ? CAVE_STEP : GRID_STEP;

    double costs[NP_MAX];
    int n = 0;
    for (int k = 0; k < NP_MAX; ++k) {
        if (k == NP_DEPTH)
            continue;
        int left = f->target.lo[k] > f->surface.lo[k];
        int right = f->target.hi[k] < f->surface.hi[k];
        if (!f->special) {
            if (!left) f->target.lo[k] = INT_MIN;
            if (!right) f->target.hi[k] = INT_MAX;
        }
        /* Narrow, inexpensive parameters first. Unconstrained axes still
         * supply their exact float values for the final biome lookup. */
        int width = (f->target.hi[k] < f->surface.hi[k] ? f->target.hi[k] : f->surface.hi[k])
                  - (f->target.lo[k] > f->surface.lo[k] ? f->target.lo[k] : f->surface.lo[k]);
        /* A cave grid needs all three spline inputs. Any other axis
         * can be omitted only when its distance difference is zero. */
        int grid = f->special ? (k != NP_TEMPERATURE && k != NP_HUMIDITY) ||
            f->target.lo[k] != f->surface.lo[k] || f->target.hi[k] != f->surface.hi[k]
            : left || right;
        costs[k] = grid ? width * bn->climate[k].octA.octcnt : INFINITY;
        if (grid) {
            if (!f->special)
                prepare_suffix(f, &bn->climate[k], k);
            f->grid_axes++;
        }
        int j = n++;
        while (j && costs[f->order[j-1]] > costs[k]) {
            f->order[j] = f->order[j-1];
            --j;
        }
        f->order[j] = k;
    }
    /* Never reject a partial sum before the last axis that can reduce it. */
    if (f->special) {
        for (int i = 0; i < n; ++i) {
            int k = f->order[i];
            if (f->target.lo[k] < f->surface.lo[k] || f->target.hi[k] > f->surface.hi[k])
                f->last_credit = i;
        }
    }
    return 1;
}

static int64_t axis_distance(int64_t v, const ClimateBox *box, int k)
{
    int64_t d = v - clamp_i64(v, box->lo[k], box->hi[k]);
    return d*d;
}

/* A singleton [p,p) in 26.4 has distance v-p+1 for v >= p,
 * and p-v otherwise. This also applies at the two surface planes. */
static int64_t surface_distance(const ClimateBox *surface, int64_t depth, int exclusive_max)
{
    int64_t a = depth - surface->lo[NP_DEPTH];
    int64_t b = depth - surface->hi[NP_DEPTH];
    a += exclusive_max && a >= 0;
    b += exclusive_max && b >= 0;
    return a*a < b*b ? a*a : b*b;
}

static int cave_possible(const ClimateFilter *f, int64_t depth, int64_t excess)
{
    /* The closed depth envelope underestimates the target distance. */
    return excess + axis_distance(depth, &f->target, NP_DEPTH) <=
        surface_distance(&f->surface, depth, f->exclusive_max);
}

/* Bound an entire square of shifted coordinates using bilinear interpolation.
 * With two axes averaged, each opposing face has |value| <=
 * sqrt(2*u*u + 1) at distance u (same argument as climate_bound).
 * Their difference is <= 1 + sqrt(3) by convexity. The quintic fade
 * has |f'| <= 1.875 and |f''| < 6, face slopes are <= 1. Thus each
 * pure second derivative is <= 6*(1+sqrt(3)) + 2*2*1.875 < 24, even
 * across lattice faces (C2). Bilinear error <= 2*24*h*h/8. Replace higher
 * octaves by their absolute bounds when tighter. */
static double octave_error(OctaveNoise *oct, double step)
{
    double error = 0;
    int count = oct->octcnt;
    for (int i = 0; i < count; ++i) {
        const PerlinNoise *p = &oct->octaves[i];
        double h = step * p->lacunarity;
        double e = 6 * h * h;
        if (e >= climate_bound || i >= oct->octcnt) {
            if (i < oct->octcnt) oct->octcnt = i;
            e = climate_bound;
        }
        error += e * fabs(p->amplitude);
    }
    return error;
}

static void prepare_grid(ClimateFilter *f, const BiomeNoise *bn)
{
    DoublePerlinNoise shift = bn->climate[NP_SHIFT];
    double max_shift = 4 * fabs(shift.amplitude) *
        (octave_error(&shift.octA, INFINITY) + octave_error(&shift.octB, INFINITY));
    if (max_shift + 0.01 >= GRID_PAD * GRID_STEP) {
        f->grid_axes = 0;
        return;
    }
    f->pad = (int)ceil((max_shift + 0.01)/f->step);
    for (int i = 0; i < f->grid_axes; ++i) {
        int k = f->order[i];
        DoublePerlinNoise *p = &f->coarse[k];
        *p = bn->climate[k];
        /* The coarse grid interpolates double noise at the actual shifted
         * coordinate. Include the NoiseStack rounding of the entire sum. */
        double slack = 2;
        if (f->noise_stack) {
            for (int n = 0; n < p->octA.octcnt; ++n)
                slack += 10000 * MCSEED_STACK_ROUNDING * fabs(p->amplitude) *
                    (fabs(p->octA.octaves[n].amplitude) + fabs(p->octB.octaves[n].amplitude));
        }
        f->error[k] = slack + 10000 * fabs(p->amplitude) *
            (octave_error(&p->octA, f->step) + octave_error(&p->octB, f->step*perlin_ratio));
    }
}

static ClimatePlan *climate_plan(McSeedContext *ctx, const BiomeNoise *bn,
    const uint8_t targets[256], int grid)
{
    for (unsigned i = 0; i < ctx->plan_count; ++i) {
        ClimatePlan *p = &ctx->plans[i];
        if (p->grid == grid && !memcmp(p->targets, targets, sizeof(p->targets)))
            return p;
    }
    ClimatePlan *p = &ctx->plans[ctx->next_plan];
    ctx->next_plan = (ctx->next_plan + 1) % FILTER_SLOTS;
    if (ctx->plan_count < FILTER_SLOTS)
        ++ctx->plan_count;
    p->epoch = 0;
    p->grid = grid;
    memcpy(p->targets, targets, sizeof(p->targets));
    memset(&p->filter, 0, sizeof(p->filter));
    p->valid = prepare_climate_filter(&p->filter, bn, targets);
    if (p->valid && grid)
        prepare_grid(&p->filter, bn);
    else
        p->filter.grid_axes = 0;
    return p;
}

typedef struct ClimateRange {
    double lo, hi;
} ClimateRange;

static void include_range(ClimateRange *range, double lo, double hi)
{
    if (lo < range->lo) range->lo = lo;
    if (hi > range->hi) range->hi = hi;
}

/* getSpline is cubic Hermite interpolation. The endpoint weights are
 * 1-s and s, where s=t*t*(3-2*t) increases on [0,1]. The two derivative
 * terms have magnitudes <= 4/27 times slope*span. Only ridge splines
 * have nonzero slopes. Bound each intersected segment, including the
 * linear extrapolations at both ends. The offset tree has <=4 levels,
 * |values|<16, |slope*span|<4 on the supported noise domain. Allow 1e-4
 * per level for the float operations and conversion of spline inputs. */
static ClimateRange spline_range(const Spline *sp, const ClimateRange params[4])
{
    if (sp->len == 1) {
        double v = ((const FixSpline *)sp)->val;
        return (ClimateRange){v, v};
    }
    ClimateRange x = params[sp->typ], bounds = {INFINITY, -INFINITY};
    int i = 0;
    while (i + 1 < sp->len && sp->loc[i+1] < x.lo)
        ++i;
    ClimateRange a = spline_range(sp->val[i], params);
    if (x.lo <= sp->loc[i] || i + 1 == sp->len) {
        double l = (x.lo - sp->loc[i]) * sp->der[i];
        double h = (x.hi - sp->loc[i]) * sp->der[i];
        include_range(&bounds, a.lo + fmin(0, fmin(l,h)), a.hi + fmax(0, fmax(l,h)));
    }
    while (i + 1 < sp->len && x.hi >= sp->loc[i]) {
        ClimateRange b = spline_range(sp->val[i+1], params);
        double span = (double)sp->loc[i+1] - sp->loc[i];
        double m = span * (fabs(sp->der[i]) + fabs(sp->der[i+1])) * (4.0/27.0);
        double l = fmax(0, (x.lo - sp->loc[i]) / span);
        double h = fmin(1, (x.hi - sp->loc[i]) / span);
        l = l*l*(3-2*l);
        h = h*h*(3-2*h);
        include_range(&bounds, lerp(a.lo < b.lo ? l : h, a.lo, b.lo) - m,
            lerp(a.hi < b.hi ? h : l, a.hi, b.hi) + m);
        a = b;
        ++i;
    }
    if (x.hi > sp->loc[i]) {
        double d = sp->der[i] * (x.hi - sp->loc[i]);
        include_range(&bounds, a.lo + fmin(d,0), a.hi + fmax(d,0));
    }
    return (ClimateRange){bounds.lo - 0.0001, bounds.hi + 0.0001};
}

/* A squared distance difference has its minimum at an endpoint or
 * where the two distances vanish. Include negative differences when
 * the cave extends beyond the surface (ice/sulfur weirdness). */
static int64_t minimum_excess(const ClimateFilter *f, int k, int lo, int hi)
{
    int64_t a = axis_distance(lo, &f->target, k) - axis_distance(lo, &f->surface, k);
    int64_t b = axis_distance(hi, &f->target, k) - axis_distance(hi, &f->surface, k);
    if (lo <= f->target.hi[k] && hi >= f->target.lo[k] && a > 0 && b > 0)
        return 0;
    return a < b ? a : b;
}

static double ridge(double w)
{
    return -(fabs(fabs(w) - 0.6666667) - 0.33333334) * 3;
}

/* Neighbours share corners. Delay the next octave stack until a cell
 * actually needs that axis, including when the cross-scan cache is off. */
static inline double cave_axis(CaveVertex *v, const ClimateFilter *f, int k)
{
    if (!(v->ready & (1u << k))) {
        v->values[k] = 10000 * climate_plane(&f->coarse[k], v->x, v->z);
        v->ready |= 1u << k;
    }
    return v->values[k];
}

/* Bound all shifted points in this cell and all requested quart heights.
 * A depth advantage can peak only at an endpoint or at the switch of
 * nearest surface plane. Keep ties, including 26.4's half-open planes. */
static int possible_cave_cell(const ClimateFilter *f, const Spline *sp, Range r,
    CaveVertex *a, CaveVertex *b, CaveVertex *c, CaveVertex *d)
{
    int64_t excess = 0;
    ClimateRange params[4] = {0};
    for (int j = 0; j < f->grid_axes; ++j) {
        int k = f->order[j];
        double x0 = cave_axis(a, f, k), x1 = cave_axis(b, f, k);
        double x2 = cave_axis(c, f, k), x3 = cave_axis(d, f, k);
        double lo = fmin(fmin(x0, x1), fmin(x2, x3)) - f->error[k];
        double hi = fmax(fmax(x0, x1), fmax(x2, x3)) + f->error[k];
        excess += minimum_excess(f, k, (int)floor(lo), (int)ceil(hi));
        if (j >= f->last_credit && f->target.hi[NP_DEPTH] <= f->surface.hi[NP_DEPTH] &&
            excess > f->depth_slack)
            return 0;
        if (k == NP_CONTINENTALNESS || k == NP_EROSION || k == NP_WEIRDNESS) {
            int p = k == NP_CONTINENTALNESS ? SP_CONTINENTALNESS :
                k == NP_EROSION ? SP_EROSION : SP_WEIRDNESS;
            params[p] = (ClimateRange){lo/10000, hi/10000};
        }
    }
    ClimateRange w = params[SP_WEIRDNESS];
    double u = ridge(w.lo), v = ridge(w.hi);
    ClimateRange peaks = {fmin(u,v), fmax(u,v)};
    if (w.lo <= 0 && w.hi >= 0)
        include_range(&peaks, ridge(0), ridge(0));
    if ((w.lo <= 0.6666667 && w.hi >= 0.6666667) || (w.lo <= -0.6666667 && w.hi >= -0.6666667))
        peaks.hi = 1.000001;
    params[SP_RIDGES] = (ClimateRange){peaks.lo - 0.00001, peaks.hi + 0.00001};
    ClimateRange offsets = spline_range(sp, params);
    double bias = 1 - 83.0/160 + 0.015;
    int lo = (int)floor(10000 * (bias - (r.y+r.sy-1)/32.0 + offsets.lo)) - 2;
    int hi = (int)ceil(10000 * (bias - r.y/32.0 + offsets.hi)) + 2;
    int mid = (f->surface.lo[NP_DEPTH] + f->surface.hi[NP_DEPTH]) / 2;
    return cave_possible(f, lo, excess) || cave_possible(f, hi, excess) ||
        (lo <= mid && hi >= mid - f->exclusive_max && excess <= f->depth_slack);
}

typedef struct ClimateGrid {
    int x, z;
    uint8_t possible[GRID_SIDE][GRID_SIDE];
    uint8_t shifted[GRID_SIDE][GRID_SIDE];
} ClimateGrid;

/* A device grid starts at the full query's padded origin. Tiles are
 * multiples of the cave step, so overlapping edges reuse the same bits. */
typedef struct CaveGridView {
    const uint32_t *words;
    int x, z, stride, cols;
    uint32_t first;
} CaveGridView;

_Static_assert((int)CAVE_STEP == (int)MCSEED_GPU_CAVE_STEP && BIOME_TILE % CAVE_STEP == 0,
    "GPU and native cave grids must align");

/* A common outside half-space at all four corners excludes a grid cell.
 * Dilate the surviving cells by the maximum horizontal shift. */
static int climate_grid(McSeedContext *cache, const ClimateFilter *f, const Spline *sp,
    Range r, ClimateGrid *grid, int anchor_x, int anchor_z, uint32_t radius, const CaveGridView *device)
{
    grid->x = r.x - f->pad*f->step;
    grid->z = r.z - f->pad*f->step;
    uint16_t prev[GRID_SIDE] = {0};
    int w = (r.sx + f->step-1)/f->step + 2*f->pad;
    int h = (r.sz + f->step-1)/f->step + 2*f->pad;
    /* A corner can influence at most one grid step plus the maximum
     * horizontal shift in each direction. Include all four blocks in
     * the outermost quart before intersecting with the search circle. */
    int reach = 4 * (f->pad+1) * f->step;
    CaveVertex local[2][GRID_SIDE];
    CaveVertex *corners[2][GRID_SIDE];
    _Static_assert(2 * VERTEX_STRIDE <= COLUMN_SLOTS, "two distinct vertex rows");
    int any = 0;
    for (int j = 0; j <= h; ++j) {
        uint16_t left = 0, diagonal = 0;
        for (int i = 0; i <= w; ++i) {
            int candidate;
            if (device->words) {
                if (!i || !j) continue;
                int row = (r.z-device->z)/CAVE_STEP+j-1;
                int col = (r.x-device->x)/CAVE_STEP+i-1;
                candidate = (device->words[row*device->stride+col/32] >> (col%32)) & 1;
            } else {
                int x = grid->x + i*f->step;
                int z = grid->z + j*f->step;
                int64_t bx = (int64_t)x*4, bz = (int64_t)z*4;
                int nx = clamp_i64_to_i32(clamp_i64(anchor_x, bx-reach, bx+reach+3));
                int nz = clamp_i64_to_i32(clamp_i64(anchor_z, bz-reach, bz+reach+3));
                if (!within_radius(nx, nz, anchor_x, anchor_z, radius)) {
                    diagonal = prev[i];
                    prev[i] = left = UINT16_MAX;
                    continue;
                }
                uint16_t outside = 0;
                if (f->special) {
                    /* Keep both live rows distinct. A wider tile uses local
                     * storage for the tail that would alias the next row. */
                    CaveVertex *v = &local[j&1][i];
                    if (cache && i < VERTEX_STRIDE) {
                        unsigned slot = ((unsigned)x/CAVE_STEP + VERTEX_STRIDE * ((unsigned)z/CAVE_STEP))
                            & (COLUMN_SLOTS - 1);
                        v = &cache->vertices[slot];
                        if (v->epoch != cache->epoch || v->x != x || v->z != z) {
                            v->epoch = cache->epoch;
                            v->ready = 0;
                        }
                    } else {
                        v->ready = 0;
                    }
                    v->x = x;
                    v->z = z;
                    corners[j&1][i] = v;
                } else {
                    for (int a = 0; a < f->grid_axes; ++a) {
                        int k = f->order[a];
                        double value;
                        const DoublePerlinNoise *p = &f->coarse[k];
                        int n = p->octA.octcnt;
                        if (f->bounded[k] && n > 0 && n == p->octB.octcnt) {
                            /* Omitted octaves already occur in the suffix. */
                            double slack = f->error[k] - 10000*f->suffix[k][n-1];
                            int side = bounded_climate(f, p, k, x, z, 0, slack, &value);
                            if (side < 0) outside |= 1u << (2*a);
                            if (side > 0) outside |= 2u << (2*a);
                        } else {
                            value = 10000 * climate_plane(p, x, z);
                            if (value + f->error[k] < f->target.lo[k]) outside |= 1u << (2*a);
                            if (value - f->error[k] > f->target.hi[k]) outside |= 2u << (2*a);
                        }
                    }
                }
                candidate = i && j && left != UINT16_MAX && diagonal != UINT16_MAX &&
                    prev[i] != UINT16_MAX && !(outside & left & diagonal & prev[i]);
                diagonal = prev[i];
                prev[i] = left = outside;
                if (candidate && f->special)
                    candidate = possible_cave_cell(f, sp, r, corners[j&1][i], corners[j&1][i-1],
                        corners[1-(j&1)][i], corners[1-(j&1)][i-1]);
            }
            if (candidate) {
                any = 1;
                grid->shifted[j-1][i-1] = 1;
                int i0 = i > 2*f->pad ? i - 1 - 2*f->pad : 0;
                int j0 = j > 2*f->pad ? j - 1 - 2*f->pad : 0;
                for (int b = j0; b < j; ++b)
                    memset(&grid->possible[b][i0], 1, i-i0);
            }
        }
    }
    if (device->words) {
        /* Every unshifted group preceding first was ruled out at every
         * height. A later group can still contain an earlier witness. */
        for (int j = 0; j < h-2*f->pad; ++j) {
            int row = (r.z-device->z)/CAVE_STEP+j;
            int skip = (int)device->first - row*device->cols - (r.x-device->x)/CAVE_STEP;
            if (skip > 0)
                memset(grid->possible[j], 0, skip < w ? skip : w);
        }
    }
    return any;
}

/* A dry cell only needs depth. A submerged one must be one of the three
 * frozen biomes accepted by getSpawn. Reuse the same proof
 * and quantization as the radius query before doing a nearest-leaf lookup. */
static int modern_spawn_cell(McSeedContext *ctx, const BiomeNoise *bn, int x, int z,
    float *height, int *biome)
{
    ClimateSample *s = climate_sample(ctx, bn, x, z);
    int64_t np[NP_MAX];
    static const int axes[] = {NP_CONTINENTALNESS, NP_EROSION, NP_WEIRDNESS,
                               NP_TEMPERATURE, NP_HUMIDITY};
    for (int i = 0; i < NP_MAX-1; ++i) {
        int k = axes[i];
        np[k] = (int64_t)(10000.0F * sample_axis(s, bn, k));
        if (k == NP_WEIRDNESS) {
            float d = (float)(1.0 - 83.0/160.0 + (sample_spline(s, bn) + 0.015F));
            np[NP_DEPTH] = (int64_t)(10000.0F*d);
            *height = (float)(np[NP_DEPTH] / 76.0);
            if (*height > 63) {
                *biome = none; /* block biome is resolved only for a report */
                return 1;
            }
            if (!ctx->frozen_ready) {
                uint8_t frozen[256] = {[frozen_ocean]=1, [deep_frozen_ocean]=1, [frozen_river]=1};
                prepare_climate_filter(&ctx->frozen, bn, frozen);
                ctx->frozen_ready = 1;
            }
        }
        if (k == NP_TEMPERATURE && !ctx->frozen.special &&
            (np[k] < ctx->frozen.target.lo[k] || np[k] > ctx->frozen.target.hi[k]))
            return 0;
    }
    *biome = climateToBiome(bn->mc, (const uint64_t *)np, NULL);
    return *biome == frozen_ocean || *biome == deep_frozen_ocean || *biome == frozen_river;
}

/* Preserve sampleBiomeNoise's float rounding, including the unquantized
 * spline inputs. Only depth varies along the vertical axis. */
static int climate_column(McSeedContext *cache, const ClimateFilter *f, const ClimateGrid *grid,
    const BiomeNoise *bn, int x, int z,
    int64_t np[NP_MAX], double *offset, int64_t *excess)
{
    ClimateSample *s = cache ? climate_sample(cache, bn, x, z) : NULL;
    double px = s ? s->px : x + biome_plane(bn, NP_SHIFT, x, z)*4.0;
    double pz = s ? s->pz : z + biome_shift_z(bn, z, x)*4.0;
    if (f->grid_axes) {
        int i = (int)((px-grid->x)/f->step), j = (int)((pz-grid->z)/f->step);
        if (!grid->shifted[j][i])
            return 0;
    }
    float local[NP_MAX];
    float *values = s ? s->values : local;
    unsigned ready = s ? s->ready : 0;
    for (int i = 0; i < NP_MAX-1; ++i) {
        int k = f->order[i];
        if (!(ready & (1u << k))) {
            double v;
            if (f->bounded[k]) {
                if (bounded_climate(f, &bn->climate[k], k, px, pz, f->noise_stack, 2, &v))
                    return 0; /* A truncated sum is not a reusable sample. */
            } else {
                v = biome_plane(bn, k, px, pz);
            }
            values[k] = (float)v;
            if (s) s->ready |= 1u << k;
        }
        np[k] = (int64_t)(10000.0F * values[k]);
        if (f->special) {
            *excess += axis_distance(np[k], &f->target, k) - axis_distance(np[k], &f->surface, k);
            if (i >= f->last_credit && f->target.hi[NP_DEPTH] <= f->surface.hi[NP_DEPTH] &&
                *excess > f->depth_slack)
                return 0;
        } else if (np[k] < f->target.lo[k] || np[k] > f->target.hi[k]) {
            return 0;
        }
    }
    *offset = (s ? sample_spline(s, bn) : climate_spline(bn, values)) + 0.015F;
    return 1;
}

/* Keep the smallest (qy,qz,qx) witnesses, even when a tile or a column
 * is visited out of order. Use quart coordinates until the final copy so
 * clamping to INT32_MAX/MIN cannot change the ordering. */
static int earlier(McSeedHit a, McSeedHit b)
{
    if (a.y != b.y) return a.y < b.y;
    if (a.z != b.z) return a.z < b.z;
    return a.x < b.x;
}

static void insert_witness(McSeedHit *hits, size_t capacity, uint64_t total, McSeedHit hit)
{
    size_t i = total < capacity ? (size_t)total : capacity;
    if (!i || earlier(hits[i-1], hit)) {
        if (i < capacity) hits[i] = hit;
        return;
    }
    if (i == capacity)
        --i;
    while (i && earlier(hit, hits[i-1])) {
        hits[i] = hits[i-1];
        --i;
    }
    hits[i] = hit;
}

static int32_t near_cell(int32_t anchor, int q)
{
    int64_t start = (int64_t)q * 4;
    return clamp_i64_to_i32(clamp_i64(anchor, start, start+3));
}

static int *flat_biomes(McSeedContext *ctx, Generator *g, Range r)
{
    int *map = mcseed_biome_buffer(&ctx->biomes, g, r);
    if (!map)
        return NULL;
    if (g->dim == DIM_NETHER && g->mc >= MC_1_16_1) {
        /* genNetherScaled floods neighbours using an estimated gradient.
         * Use the exact primitive instead. It ignores Y at scale 4. */
        for (int j = 0; j < r.sz; ++j)
            for (int i = 0; i < r.sx; ++i)
                map[j*r.sx+i] = getNetherBiome(&g->nn, r.x+i, r.y, r.z+j, NULL);
    } else if (genBiomes(g, map, r)) {
        return NULL;
    }
    return map;
}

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
)
{
    return mcseed_find_biomes_masked(context, dimension, biome_ids, biome_count,
        anchor_x, anchor_z, radius, y_min, y_max, limit, hits, hit_capacity,
        found, limit_reached, NULL, 0);
}

/* No query plan crosses the ABI. Prime the first scan and remember whether
 * a worker sees repeated scans in a seed. Single scans then skip probes. */
static McSeedContext *scan_cache(McSeedContext *ctx, ScanHistory *history)
{
    if (history->epoch == ctx->epoch)
        history->repeated = 1;
    int enable = !history->epoch || history->repeated;
    history->epoch = ctx->epoch;
    return enable ? ctx : NULL;
}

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
)
{
    Generator *generator;
    int64_t qx_min, qx_max, qy_min, qy_max, qz_min, qz_max;
    uint64_t total = 0;
    if (!context || !biome_ids || biome_count == 0 || !found || !limit_reached)
        return -1;
    if (y_min > y_max || (dimension == DIM_OVERWORLD &&
        (y_min < context->version->y_min || y_max > context->version->y_max)))
        return -2;
    *found = 0;
    *limit_reached = 0;
    if (limit == 0)
        return 0;
    generator = generator_for_dimension(context, dimension);
    if (!generator)
        return -3;

    qx_min = floor_div_i64((int64_t)anchor_x - radius, 4);
    qx_max = floor_div_i64((int64_t)anchor_x + radius, 4);
    qz_min = floor_div_i64((int64_t)anchor_z - radius, 4);
    qz_max = floor_div_i64((int64_t)anchor_z + radius, 4);
    qy_min = floor_div_i64(y_min, 4);
    qy_max = floor_div_i64(y_max, 4);

    uint8_t targets[256] = {0};
    for (size_t i = 0; i < biome_count; ++i)
        if ((unsigned)biome_ids[i] < sizeof(targets))
            targets[biome_ids[i]] = 1;
    /* A single cell needs neither a table traversal nor a tile. */
    if (qx_min == qx_max && qz_min == qz_max && qy_min == qy_max) {
        int id = getBiomeAt(generator, 4, (int)qx_min, (int)qy_min, (int)qz_min);
        if ((unsigned)id < sizeof(targets) && targets[id]) {
            *found = 1;
            *limit_reached = limit == 1;
            if (hits && hit_capacity)
                *hits = (McSeedHit){anchor_x, (int)clamp_i64(qy_min*4+2, y_min, y_max), anchor_z, id};
        }
        return 0;
    }
    int modern = dimension == DIM_OVERWORLD && generator->mc >= MC_1_18;
    ClimatePlan *plan = NULL;
    McSeedContext *cache = NULL;
    if (modern) {
        plan = climate_plan(context, &generator->bn, targets, qx_max - qx_min >= GRID_STEP);
        if (!plan->valid)
            return 0;
        /* The Rust reporter retains only one scan. Repeated one-hit queries
         * can recover their first ordered witness without rewalking the disk. */
        if (limit == 1 && plan->epoch == context->epoch &&
            plan->x == anchor_x && plan->z == anchor_z && plan->radius == radius &&
            plan->y_min == y_min && plan->y_max == y_max) {
            if (hits && hit_capacity) *hits = plan->first;
            *found = 1;
            *limit_reached = 1;
            return 0;
        }
        cache = scan_cache(context, &context->scans);
    }
    static const ClimateFilter flat_filter = {0};
    const ClimateFilter *filter = plan ? &plan->filter : &flat_filter;
    size_t capacity = !hits ? 0 : hit_capacity > limit ? (size_t)limit : hit_capacity;
    CaveGridView device = {0};
    if (grid_words && word_count <= MCSEED_GPU_CAVE_WORDS && filter->special && filter->grid_axes) {
        size_t width = (size_t)(qx_max-qx_min)/CAVE_STEP + 1 + 2*filter->pad;
        size_t height = (size_t)(qz_max-qz_min)/CAVE_STEP + 1 + 2*filter->pad;
        size_t stride = (width+31)/32;
        if (word_count > stride*height && grid_words[word_count-1] < width*height)
            device = (CaveGridView){grid_words, (int)qx_min, (int)qz_min, (int)stride,
                (int)width - 2*filter->pad, grid_words[word_count-1]};
    }
    McSeedContext *vertices = NULL;
    if (!device.words && filter->special && filter->grid_axes)
        vertices = scan_cache(context, &context->caves);
    int tile = modern ? BIOME_TILE : FLAT_TILE;
    for (int64_t z = qz_min; z <= qz_max; z += tile) {
        for (int64_t x = qx_min; x <= qx_max; x += tile) {
            Range r = {4, (int)x, (int)z, (int)clamp_i64(qx_max-x+1, 1, tile),
                (int)clamp_i64(qz_max-z+1, 1, tile), (int)qy_min, 1};
            if (!within_radius(clamp_i64_to_i32(clamp_i64(anchor_x, x*4, (x+r.sx)*4-1)),
                    clamp_i64_to_i32(clamp_i64(anchor_z, z*4, (z+r.sz)*4-1)),
                    anchor_x, anchor_z, radius))
                continue;
            McSeedHit first = {r.x, r.y, r.z, 0};
            if (total == limit && (!capacity || !earlier(first, hits[capacity-1])))
                goto done;
            ClimateGrid grid = {0};
            if (filter->special)
                r.sy = (int)(qy_max - qy_min + 1);
            if (filter->grid_axes && !climate_grid(vertices, filter, generator->bn.sp, r, &grid,
                    anchor_x, anchor_z, radius, &device))
                continue;
            int *flat = modern ? NULL : flat_biomes(context, generator, r);
            if (!modern && !flat)
                return -4;
            for (int j = 0; j < r.sz; ++j) {
                int qz = r.z + j;
                int nz = near_cell(anchor_z, qz);
                for (int i = 0; i < r.sx; ++i) {
                    if (filter->grid_axes && !grid.possible[j/filter->step][i/filter->step]) {
                        i += filter->step - 1 - i%filter->step;
                        continue;
                    }
                    int qx = r.x + i;
                    int id = flat ? flat[j*r.sx+i] : none;
                    if (flat && ((unsigned)id >= sizeof(targets) || !targets[id]))
                        continue;
                    if (!within_radius(near_cell(anchor_x, qx), nz, anchor_x, anchor_z, radius))
                        continue;
                    McSeedHit hit = {qx, r.y, qz, id};
                    if (total == limit && !earlier(hit, hits[capacity-1]))
                        break;
                    if (flat && !capacity) {
                        uint64_t layers = (uint64_t)(qy_max - qy_min + 1);
                        total += layers < limit - total ? layers : limit - total;
                        if (total == limit)
                            goto done;
                        continue;
                    }
                    int64_t np[NP_MAX];
                    double offset = 0;
                    int64_t excess = 0;
                    if (modern && !climate_column(cache, filter, &grid, &generator->bn, qx, qz,
                            np, &offset, &excess))
                        continue;
                    for (int qy = r.y; qy <= qy_max; ++qy) {
                        hit.y = qy;
                        if (total == limit && !earlier(hit, hits[capacity-1]))
                            break;
                        if (modern) {
                            float d = (float)(1.0 - (qy*4)/128.0 - 83.0/160.0 + offset);
                            np[NP_DEPTH] = (int64_t)(10000.0F*d);
                            if (filter->special && !cave_possible(filter, np[NP_DEPTH], excess))
                                continue;
                            hit.id = climateToBiome(generator->mc, (const uint64_t *)np, NULL);
                            if (!targets[hit.id])
                                continue;
                        }
                        if (capacity)
                            insert_witness(hits, capacity, total, hit);
                        if (total < limit)
                            ++total;
                        if (total == limit && !capacity)
                            goto done;
                    }
                }
            }
        }
    }
done:
    for (size_t i = 0; i < capacity && i < total; ++i) {
        hits[i].x = near_cell(anchor_x, hits[i].x);
        hits[i].z = near_cell(anchor_z, hits[i].z);
        hits[i].y = (int)clamp_i64((int64_t)hits[i].y * 4 + 2, y_min, y_max);
    }
    if (plan && limit == 1 && total && capacity) {
        plan->epoch = context->epoch;
        plan->x = anchor_x;
        plan->z = anchor_z;
        plan->radius = radius;
        plan->y_min = y_min;
        plan->y_max = y_max;
        plan->first = hits[0];
    }
    *limit_reached = total == limit;
    *found = total;
    return 0;
}

static int store_structure_hit(
    int32_t structure_id,
    Pos position,
    McSeedHit *hits,
    size_t hit_capacity,
    uint64_t total
)
{
    if (total < hit_capacity && hits) {
        hits[total].x = position.x;
        hits[total].y = INT32_MIN;
        hits[total].z = position.z;
        hits[total].id = structure_id;
    }
    return 1;
}

static uint64_t stronghold_distance_bound_squared(
    Pos position,
    int32_t anchor_x,
    int32_t anchor_z,
    int upper_bound,
    uint64_t margin
);

/* nextStronghold samples (4 + 6*ring +/- 1.25) * distance chunks.
 * Rounding, the chunk centre and the biome adjustment move either axis
 * by at most 8 + 8 + margin. Use the L1 bound and keep all ties. */
static int beyond_stronghold_ring(const McSeedVersion *version, const StrongholdIter *it,
    int ax, int az, uint64_t best)
{
    if (it->ringidx != 0 || version->mc < MC_1_9 || best == UINT64_MAX)
        return 0;
    double inner = (4.0 + 6.0 * it->ringnum - 1.25) * version->stronghold_distance * 16;
    return inner - 2 * (16 + MCSEED_STRONGHOLD_LOCATE_MARGIN) >
        hypot(ax, az) + sqrt((double)best) + 1;
}

static Pos stronghold_position(McSeedContext *ctx, const BiomeNoise *bn, int index,
    Pos approx, uint64_t rng);

static int next_in_radius(McSeedContext *ctx, Generator *g, StrongholdIter *it,
    int ax, int az, uint32_t radius)
{
    uint64_t bound = (uint64_t)radius * radius;
    while (it->index < ctx->version->stronghold_count &&
           !beyond_stronghold_ring(ctx->version, it, ax, az, bound)) {
        /* Before 1.19.3 locateBiome advances the ring RNG itself. */
        int skip = ctx->version->mc > MC_1_19_2 &&
            stronghold_distance_bound_squared(it->nextapprox, ax, az, 0,
                MCSEED_STRONGHOLD_LOCATE_MARGIN) > bound;
        if (ctx->version->mc > MC_1_19_2) {
            Pos approx = it->nextapprox;
            uint64_t state = it->rnds;
            int index = it->index;
            if (nextStronghold(it, NULL) <= 0)
                break;
            if (skip)
                continue;
            uint64_t rng;
            setSeed(&rng, nextLong(&state));
            it->pos = stronghold_position(ctx, &g->bn, index, approx, rng);
        } else if (nextStronghold(it, g) <= 0) {
            break;
        }
        if (within_radius(it->pos.x, it->pos.z, ax, az, radius))
            return 1;
    }
    return 0;
}

static int32_t find_strongholds(
    McSeedContext *context,
    const McSeedStructureInfo *info,
    int32_t anchor_x,
    int32_t anchor_z,
    uint32_t radius,
    uint64_t limit,
    McSeedHit *hits,
    size_t hit_capacity,
    uint64_t *found,
    int32_t *limit_reached
)
{
    Generator *generator = generator_for_dimension(context, DIM_OVERWORLD);
    StrongholdIter iterator;
    uint64_t total = 0;
    if (!generator)
        return -3;
    initFirstStronghold(&iterator, context->version->mc, context->seed);
    while (next_in_radius(context, generator, &iterator, anchor_x, anchor_z, radius)) {
        store_structure_hit(info->id, iterator.pos, hits, hit_capacity, total);
        total++;
        if (total >= limit) {
            *found = total;
            *limit_reached = 1;
            return 0;
        }
    }
    *found = total;
    return 0;
}

static int structure_start_biome(McSeedContext *ctx, int type, Generator *generator, Pos position)
{
    if (type == Village && generator->mc >= MC_1_18) {
        /* Match isViableStructurePos style order. Several variants can
         * have the same quart centre for a seed. Sample each only once. */
        static const int styles[] = {plains, desert, savanna, taiga, snowy_tundra};
        Pos centers[sizeof(styles)/sizeof(*styles)];
        int ids[sizeof(styles)/sizeof(*styles)];
        for (size_t i = 0; i < sizeof(styles)/sizeof(*styles); ++i) {
            StructureVariant v;
            getVariant(&v, Village, generator->mc, generator->seed, position.x, position.z, styles[i]);
            int x = (int)(((int64_t)(position.x >> 4)*32 + 2*v.x + v.sx - 1) / 2 >> 2);
            int z = (int)(((int64_t)(position.z >> 4)*32 + 2*v.z + v.sz - 1) / 2 >> 2);
            size_t j = 0;
            while (j < i && (centers[j].x != x || centers[j].z != z))
                ++j;
            centers[i] = (Pos){x, z};
            ids[i] = j < i ? ids[j] :
                sampled_biome(ctx, &generator->bn, x, 319 >> 2, z, NULL);
            if (ids[i] == styles[i] || (styles[i] == plains && ids[i] == meadow))
                return styles[i];
        }
        return 0;
    }
    if (type == Village && generator->mc <= MC_1_12) {
        /* The spawn window is L_RIVER_MIX_4 up to 1.12. Later versions
         * use the ocean mix, which is not the village start layer. */
        int id = cached_layer_biome(ctx, (position.x >> 2)+2, (position.z >> 2)+2);
        if (id != none && !isViableFeatureBiome(generator->mc, Village, id))
            return 0;
        if (id != none && generator->mc < MC_1_10)
            return id;
    }
    if (type == Village && generator->mc < MC_1_10) {
        /* MapGenVillage checks radius zero at chunk offset (8,8) in the
         * generation layer. Cubiomes also tests the well at (2,2) as a
         * shortcut for layout viability. We check the actual layout instead. */
        int biome = getBiomeAt(generator, 4, (position.x >> 2) + 2, 0, (position.z >> 2) + 2);
        return isViableFeatureBiome(generator->mc, Village, biome) ? biome : 0;
    }
    return isViableStructurePos(type, generator, position.x, position.z, 0);
}

static int viable_start(McSeedContext *context, const McSeedStructureInfo *info,
    Generator *generator, Pos position)
{
    int type = info->cubiomes_type;
    StartSample *entry = NULL;
    if (info->dimension == DIM_OVERWORLD && generator->mc >= MC_1_18) {
        unsigned slot = ((unsigned)(position.x >> 4) + 7u * (unsigned)(position.z >> 4)
            + (unsigned)type) & (START_SLOTS - 1);
        entry = &context->starts[slot];
        if (entry->epoch == context->epoch && entry->type == type &&
            entry->position.x == position.x && entry->position.z == position.z)
            return entry->biome;
    }
    int biome = structure_start_biome(context, type, generator, position);
    if (biome && info->dimension == DIM_OVERWORLD &&
        !isViableStructureTerrain(type, generator, position.x, position.z))
        biome = 0;
    if (entry)
        *entry = (StartSample){context->epoch, position, type, biome};
    if (!biome)
        return 0;
    if (info->cubiomes_type == End_City &&
        !city_terrain(generator, end_surface_noise(context), position))
        return 0;
    return biome;
}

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
)
{
    const McSeedStructureInfo *info = structure_by_id(context ? context->version : NULL, structure_id);
    StructureConfig config;
    Generator *generator;
    int64_t region_span, rx_min, rx_max, rz_min, rz_max, rx, rz;
    uint64_t total = 0;
    if (!context || !info || !found || !limit_reached)
        return -1;
    *found = 0;
    *limit_reached = 0;
    if (limit == 0)
        return 0;
    if (info->cubiomes_type == Stronghold)
        return find_strongholds(
            context, info, anchor_x, anchor_z, radius, limit,
            hits, hit_capacity, found, limit_reached
        );
    if (!getStructureConfig(info->cubiomes_type, context->version->mc, &config))
        return -2;
    region_span = (int64_t)config.regionSize * 16;
    rx_min = floor_div_i64((int64_t)anchor_x - radius, region_span) - 1;
    rx_max = floor_div_i64((int64_t)anchor_x + radius, region_span) + 1;
    rz_min = floor_div_i64((int64_t)anchor_z - radius, region_span) - 1;
    rz_max = floor_div_i64((int64_t)anchor_z + radius, region_span) + 1;

    for (rz = rz_min; rz <= rz_max; rz++) {
        for (rx = rx_min; rx <= rx_max; rx++) {
            Pos position;
            if (rx < INT32_MIN || rx > INT32_MAX || rz < INT32_MIN || rz > INT32_MAX)
                continue;
            if (!getStructurePos(
                    info->cubiomes_type,
                    context->version->mc,
                    context->seed,
                    (int32_t)rx,
                    (int32_t)rz,
                    &position
                ))
                continue;
            if (!within_radius(position.x, position.z, anchor_x, anchor_z, radius))
                continue;
            generator = generator_for_dimension(context, info->dimension);
            if (!generator)
                return -3;
            int biome = viable_start(context, info, generator, position);
            if (!biome)
                continue;
            if (info->id == MCSEED_ID_VILLAGE && context->version->legacy_village) {
                /* MapGenVillage.Start needs more than two non-road pieces. */
                int count = context->village.generate(context, position, biome, NULL);
                if (count < 0)
                    return -4;
                if (!count)
                    continue;
            }
            store_structure_hit(info->id, position, hits, hit_capacity, total);
            total++;
            if (total >= limit) {
                *found = total;
                *limit_reached = 1;
                return 0;
            }
        }
    }

    *found = total;
    return 0;
}

static const char *const FORTRESS_PIECE_NAMES[FORTRESS_PIECE_COUNT] = {
    "fortress/start",
    "fortress/bridge_straight",
    "fortress/bridge_crossing",
    "fortress/bridge_fortified_crossing",
    "fortress/bridge_stairs",
    "fortress/blaze_spawner",
    "fortress/corridor_entrance",
    "fortress/corridor_straight",
    "fortress/corridor_crossing",
    "fortress/corridor_turn_right",
    "fortress/corridor_turn_left",
    "fortress/corridor_stairs",
    "fortress/corridor_t_crossing",
    "fortress/nether_wart_room",
    "fortress/end",
};

static const char *const END_CITY_PIECE_NAMES[TOWER_TOP + 1] = {
    "end_city/base_floor",
    "end_city/base_roof",
    "end_city/bridge_end",
    "end_city/bridge_gentle_stairs",
    "end_city/bridge_piece",
    "end_city/bridge_steep_stairs",
    "end_city/fat_tower_base",
    "end_city/fat_tower_middle",
    "end_city/fat_tower_top",
    "end_city/second_floor_1",
    "end_city/second_floor_2",
    "end_city/second_roof",
    "end_city/ship",
    "end_city/third_floor_1",
    "end_city/third_floor_2",
    "end_city/third_roof",
    "end_city/tower_base",
    "end_city/tower_floor",
    "end_city/tower_piece",
    "end_city/tower_top",
};

static const char *const STRONGHOLD_PIECE_NAMES[SH_PIECE_COUNT] = {
    "stronghold/straight",
    "stronghold/prison_hall",
    "stronghold/left_turn",
    "stronghold/right_turn",
    "stronghold/room_crossing",
    "stronghold/straight_stairs_down",
    "stronghold/stairs_down",
    "stronghold/five_crossing",
    "stronghold/chest_corridor",
    "stronghold/library",
    "stronghold/portal_room",
    "stronghold/filler_corridor",
};

static const char *const NORMAL_PORTAL_NAMES[10] = {
    "ruined_portal/portal_1",
    "ruined_portal/portal_2",
    "ruined_portal/portal_3",
    "ruined_portal/portal_4",
    "ruined_portal/portal_5",
    "ruined_portal/portal_6",
    "ruined_portal/portal_7",
    "ruined_portal/portal_8",
    "ruined_portal/portal_9",
    "ruined_portal/portal_10",
};

static const char *const GIANT_PORTAL_NAMES[3] = {
    "ruined_portal/giant_portal_1",
    "ruined_portal/giant_portal_2",
    "ruined_portal/giant_portal_3",
};

static uint32_t terrain_column_hash(int32_t cell_x, int32_t cell_z)
{
    uint32_t x = (uint32_t)cell_x;
    uint32_t z = (uint32_t)cell_z;
    x ^= x >> 16;
    x *= UINT32_C(0x7feb352d);
    x ^= x >> 15;
    z ^= z >> 16;
    z *= UINT32_C(0x846ca68b);
    z ^= z >> 16;
    return x ^ z;
}

/* Cubiomes' blended noise is a convex combination of two 16-octave
 * sums with weights 2^i / 65536. Each Perlin gradient uses two offsets
 * of magnitude <= 1, even after Y smearing. Bound the unvisited terms
 * from above, trying the largest first. Never interpolate these bounds. */
static int possibly_solid(BlendedNoise *bn, int x, int y, int z, double gradient)
{
    if (gradient >= 0)
        return 1;
    if (gradient < -2.001)
        return 0;
    double lo = 0, hi = 0;
    double scale = 1.0 / 32768.0;
    for (int i = 15; i >= 10; --i, scale *= 2) {
        double sx = maintainPrecision(x * bn->xzMultiplier * scale);
        double sy = maintainPrecision(y * bn->yMultiplier * scale);
        double sz = maintainPrecision(z * bn->xzMultiplier * scale);
        double amp = bn->smearedYScale * scale;
        double weight = 1.0 / (scale * 65536.0);
        lo += samplePerlin117(&bn->octmin.octaves[i], sx, sy, sz, amp, sy) * weight;
        hi += samplePerlin117(&bn->octmax.octaves[i], sx, sy, sz, amp, sy) * weight;
        double upper = gradient + fmax(lo, hi);
        if (upper < -2.001 * weight)
            return 0;
        if (upper > 2.001 * weight)
            return 1;
    }
    return 1;
}

static McSeedTerrainColumn *terrain_noise_column(McSeedContext *ctx, int cx, int cz)
{
    /* Adjacent corners always have different slots. Epochs avoid clearing
     * hundreds of KB when the worker moves on to the next seed. */
    unsigned slot = ((unsigned)cx + 31u * (unsigned)cz) & (MCSEED_TERRAIN_COLUMN_CACHE_SIZE - 1);
    McSeedTerrainColumn *col = &ctx->terrain_columns[slot];
    if (col->epoch == ctx->terrain_epoch && col->cell_x == cx && col->cell_z == cz)
        return col;
    col->epoch = ctx->terrain_epoch;
    col->cell_x = cx;
    col->cell_z = cz;
    col->sampled = 0;

    TerrainNoise *tn = &ctx->terrain;
    float np[4];
    ClimateSample *s = climate_sample(ctx, &tn->g.bn, cx, cz);
    sample_axis(s, &tn->g.bn, NP_CONTINENTALNESS);
    sample_axis(s, &tn->g.bn, NP_EROSION);
    sample_axis(s, &tn->g.bn, NP_WEIRDNESS);
    spline_params(s->values, np);
    col->depth = sample_spline(s, &tn->g.bn) - 0.50375f;
    col->factor = getSpline(tn->factorSpline, np);
    col->jagged = getSpline(tn->jaggednessSpline, np);
    if (col->jagged != 0) {
        double jagged = sampleDoublePerlin(&tn->noises[OTP_JAGGED], cx*6000.0, 0, cz*6000.0);
        col->jagged *= jagged >= 0 ? jagged : jagged / 2;
    }

    /* slideOverworld is negative from Y=256. Below it, a negative
     * sloped_cheese uses min(sloped_cheese, 5*entrances), and the
     * subsequent slide, postprocess and noodle cannot make it positive. */
    for (col->top = (256 - TERRAIN_BOTTOM) / 8 - 1; col->top >= TERRAIN_LOW; --col->top) {
        int y = TERRAIN_BOTTOM + 8 * col->top;
        double d = col->depth + clampedMap(y, TERRAIN_BOTTOM, 320, 1.5, -1.5);
        double gradient = (d + col->jagged) * col->factor;
        if (possibly_solid(&tn->base3dNoise, cx * 4, y, cz * 4, gradient))
            break;
    }
    return col;
}

static double terrain_density(TerrainNoise *tn, McSeedTerrainColumn *col, int i)
{
    uint64_t bit = UINT64_C(1) << i;
    if (!(col->sampled & bit)) {
        int x = col->cell_x * 4, y = TERRAIN_BOTTOM + i*8, z = col->cell_z * 4;
        double roughness = sampleSpaghettiRoughness(tn, x, y, z);
        double entrances = sampleEntrances(tn, x, y, z, roughness);
        double cheese = sampleSlopedCheese(tn, x, y, z, col->depth, col->factor, col->jagged);
        col->values[i] = sampleFinalDensity(tn, x, y, z, roughness, entrances, cheese);
        col->sampled |= bit;
    }
    return col->values[i];
}

static int32_t village_surface_height(void *opaque, int32_t x, int32_t z)
{
    McSeedContext *ctx = opaque;
    if (!ctx || !ctx->terrain_setup)
        return 64;
    if (!ctx->terrain_ready) {
        initTerrainNoise(&ctx->terrain, ctx->seed, DIM_OVERWORLD);
        if (++ctx->terrain_epoch == 0) {
            memset(ctx->terrain_columns, 0, sizeof(ctx->terrain_columns));
            ctx->terrain_epoch++;
        }
        ctx->terrain_ready = 1;
    }
    int cx = (int)floor_div_i64(x, 4), cz = (int)floor_div_i64(z, 4);
    double dx = (x & 3) / 4.0, dz = (z & 3) / 4.0;
    McSeedTerrainColumn *cols[4];
    unsigned slots[4];
    int top = TERRAIN_LOW - 1;
    /* The original bridge kept four pointers into a 256-slot map. In
     * case of aliasing the last corner won. Preserve that observable
     * layout even though the new cache itself cannot alias neighbours. */
    for (int i = 0; i < 4; ++i)
        slots[i] = terrain_column_hash(cx + (i >> 1), cz + (i & 1)) &
            (MCSEED_ORIGINAL_COLUMN_SLOTS - 1);
    /* At a lattice boundary lerp(0,a,b) is exactly a. Resolve the
     * original slot aliases first, including zero-weight corners. */
    int active = (dx != 0 ? 2 : 0) | (dz != 0 ? 1 : 0);
    for (int i = 0; i < 4; ++i) {
        if ((i & active) != i) {
            cols[i] = cols[i & active];
            continue;
        }
        int last = i;
        for (int j = i + 1; j < 4; ++j)
            if (slots[i] == slots[j])
                last = j;
        cols[i] = terrain_noise_column(ctx, cx + (last >> 1), cz + (last & 1));
        if (cols[i]->top > top)
            top = cols[i]->top;
    }
    for (int i = top; i >= TERRAIN_LOW; --i) {
        double bottom[4], above[4];
        for (int j = 0; j < 4; ++j) {
            bottom[j] = terrain_density(&ctx->terrain, cols[j], i);
            above[j] = terrain_density(&ctx->terrain, cols[j], i+1);
        }
        for (int k = 7; k >= 0; --k) {
            if (lerp3(dx, k / 8.0, dz, bottom[0], bottom[2], above[0], above[2],
                    bottom[1], bottom[3], above[1], above[3]) > 0) {
                int h = TERRAIN_BOTTOM + i*8 + k + 1;
                return h < SEA_LEVEL ? SEA_LEVEL : h;
            }
        }
    }
    return SEA_LEVEL;
}

static int contains_text(const char *value, const char *needle)
{
    return value && needle && strstr(value, needle) != NULL;
}

static int village_profession_piece(const char *name)
{
    return contains_text(name, "armorer") ||
           contains_text(name, "weaponsmith") ||
           contains_text(name, "weapon_smith") ||
           contains_text(name, "tool_smith") ||
           contains_text(name, "toolsmith") ||
           contains_text(name, "butcher") ||
           contains_text(name, "cartographer") ||
           contains_text(name, "fisher") ||
           contains_text(name, "fletcher") ||
           contains_text(name, "library") ||
           contains_text(name, "mason") ||
           contains_text(name, "shepherd") ||
           contains_text(name, "tannery") ||
           contains_text(name, "temple");
}

static int village_piece_group_matches(
    const char *selector,
    const char *piece_name
)
{
    int is_house = contains_text(piece_name, "/houses/");
    if (name_is(selector, "blacksmith") || name_is(selector, "smith"))
        return contains_text(piece_name, "armorer") ||
               contains_text(piece_name, "weaponsmith") ||
               contains_text(piece_name, "weapon_smith") ||
               contains_text(piece_name, "tool_smith") ||
               contains_text(piece_name, "toolsmith");
    if (name_is(selector, "house"))
        return is_house;
    if (name_is(selector, "profession_house"))
        return is_house && village_profession_piece(piece_name);
    if (name_is(selector, "residential"))
        return is_house && (contains_text(piece_name, "small_house") ||
                            contains_text(piece_name, "medium_house") ||
                            contains_text(piece_name, "big_house") ||
                            contains_text(piece_name, "large_house"));
    if (name_is(selector, "armorer"))
        return contains_text(piece_name, "armorer");
    if (name_is(selector, "weaponsmith"))
        return contains_text(piece_name, "weaponsmith") ||
               contains_text(piece_name, "weapon_smith");
    if (name_is(selector, "toolsmith"))
        return contains_text(piece_name, "tool_smith") || contains_text(piece_name, "toolsmith");
    if (name_is(selector, "butcher"))
        return contains_text(piece_name, "butcher");
    if (name_is(selector, "cartographer"))
        return contains_text(piece_name, "cartographer");
    if (name_is(selector, "fisher") || name_is(selector, "fisherman"))
        return contains_text(piece_name, "fisher");
    if (name_is(selector, "fletcher"))
        return contains_text(piece_name, "fletcher");
    if (name_is(selector, "library") || name_is(selector, "librarian"))
        return contains_text(piece_name, "library");
    if (name_is(selector, "mason"))
        return contains_text(piece_name, "mason");
    if (name_is(selector, "shepherd"))
        return contains_text(piece_name, "shepherd");
    if (name_is(selector, "tannery") || name_is(selector, "leatherworker"))
        return contains_text(piece_name, "tannery");
    if (name_is(selector, "temple") || name_is(selector, "cleric"))
        return contains_text(piece_name, "temple");
    if (name_is(selector, "farm") || name_is(selector, "farmer"))
        return is_house && contains_text(piece_name, "farm");
    if (name_is(selector, "animal_pen"))
        return contains_text(piece_name, "animal_pen");
    if (name_is(selector, "stable"))
        return contains_text(piece_name, "stable");
    if (name_is(selector, "small_house"))
        return contains_text(piece_name, "small_house");
    if (name_is(selector, "medium_house"))
        return contains_text(piece_name, "medium_house");
    if (name_is(selector, "large_house"))
        return contains_text(piece_name, "large_house") || contains_text(piece_name, "big_house");
    if (name_is(selector, "meeting_point"))
        return contains_text(piece_name, "meeting_point") || contains_text(piece_name, "fountain");
    if (name_is(selector, "town_center"))
        return contains_text(piece_name, "/town_centers/");
    if (name_is(selector, "street"))
        return contains_text(piece_name, "/streets/");
    if (name_is(selector, "terminator"))
        return contains_text(piece_name, "/terminators/");
    if (name_is(selector, "decor"))
        return contains_text(piece_name, "_lamp_") ||
               contains_text(piece_name, "_decoration_") ||
               contains_text(piece_name, "/decor/") ||
               contains_text(piece_name, "feature/");
    if (name_is(selector, "feature"))
        return strncmp(piece_name, "feature/", 8) == 0;
    if (name_is(selector, "zombie"))
        return contains_text(piece_name, "/zombie/");
    return 0;
}

static int piece_selector_matches(
    int32_t structure_id,
    const char *selector,
    const char *piece_name
)
{
    selector = without_namespace(selector);
    if (!selector || !piece_name)
        return 0;
    if (strcmp(selector, piece_name) == 0)
        return 1;
    if (structure_id == MCSEED_ID_VILLAGE)
        return village_piece_group_matches(selector, piece_name);
    if (structure_id == MCSEED_ID_SHIPWRECK) {
        if (name_is(selector, "full"))
            return contains_text(piece_name, "_full") ||
                   contains_text(piece_name, "with_mast");
        if (name_is(selector, "front_half"))
            return contains_text(piece_name, "fronthalf");
        if (name_is(selector, "back_half"))
            return contains_text(piece_name, "backhalf");
        if (name_is(selector, "mast"))
            return contains_text(piece_name, "with_mast");
        if (name_is(selector, "degraded"))
            return contains_text(piece_name, "_degraded");
        if (name_is(selector, "intact"))
            return !contains_text(piece_name, "_degraded");
    }
    if (structure_id == MCSEED_ID_FORTRESS) {
        if (name_is(selector, "blaze_spawner"))
            return strcmp(piece_name, "fortress/blaze_spawner") == 0;
        if (name_is(selector, "nether_wart_room"))
            return strcmp(piece_name, "fortress/nether_wart_room") == 0;
    }
    if (structure_id == MCSEED_ID_END_CITY && name_is(selector, "ship"))
        return strcmp(piece_name, "end_city/ship") == 0;
    if (structure_id == MCSEED_ID_STRONGHOLD) {
        if (name_is(selector, "portal_room"))
            return strcmp(piece_name, "stronghold/portal_room") == 0;
        if (name_is(selector, "library"))
            return strcmp(piece_name, "stronghold/library") == 0;
    }
    if (structure_id == MCSEED_ID_RUINED_PORTAL ||
        structure_id == MCSEED_ID_RUINED_PORTAL_NETHER) {
        if (name_is(selector, "normal"))
            return contains_text(piece_name, "/portal_");
        if (name_is(selector, "giant"))
            return contains_text(piece_name, "/giant_portal_");
    }
    return 0;
}

static int any_selector_matches(
    int32_t structure_id,
    const char *const *selectors,
    size_t selector_count,
    const char *piece_name
)
{
    size_t index;
    for (index = 0; index < selector_count; index++) {
        if (piece_selector_matches(structure_id, selectors[index], piece_name))
            return 1;
    }
    return 0;
}

static const char *canonical_piece_name(
    const McSeedStructureInfo *info,
    const Piece *piece,
    const StructureVariant *variant
)
{
    if (!info || !piece)
        return NULL;
    switch (info->cubiomes_type) {
    case Desert_Pyramid:
        return "desert_pyramid/main";
    case Jungle_Pyramid:
        return "jungle_pyramid/main";
    case Swamp_Hut:
        return "swamp_hut/main";
    case Fortress:
        return piece->type >= 0 && piece->type < FORTRESS_PIECE_COUNT
            ? FORTRESS_PIECE_NAMES[(int)piece->type]
            : NULL;
    case End_City:
        return piece->type >= 0 && piece->type <= TOWER_TOP
            ? END_CITY_PIECE_NAMES[(int)piece->type]
            : NULL;
    case Stronghold:
        return piece->type >= 0 && piece->type < SH_PIECE_COUNT
            ? STRONGHOLD_PIECE_NAMES[(int)piece->type]
            : NULL;
    case Treasure:
        return "buried_treasure/chest";
    case Ruined_Portal:
    case Ruined_Portal_N:
        if (!variant || variant->start == 0)
            return NULL;
        if (variant->giant)
            return variant->start <= 3 ? GIANT_PORTAL_NAMES[variant->start - 1] : NULL;
        return variant->start <= 10 ? NORMAL_PORTAL_NAMES[variant->start - 1] : NULL;
    default:
        return piece->name;
    }
}

static int village_style_from_biome(int biome)
{
    switch (biome) {
    case plains:
    case meadow:
        return MCJIGSAW_STYLE_PLAINS;
    case desert:
        return MCJIGSAW_STYLE_DESERT;
    case savanna:
        return MCJIGSAW_STYLE_SAVANNA;
    case snowy_tundra:
        return MCJIGSAW_STYLE_SNOWY;
    case taiga:
        return MCJIGSAW_STYLE_TAIGA;
    default:
        return -1;
    }
}

static int store_piece_hit(
    McSeedPieceHit *hits,
    size_t hit_capacity,
    uint64_t total,
    const char *name,
    int32_t x,
    int32_t y,
    int32_t z,
    Pos parent,
    int32_t eye_mask
)
{
    if (total < hit_capacity && hits) {
        hits[total].x = x;
        hits[total].y = y;
        hits[total].z = z;
        hits[total].parent_x = parent.x;
        hits[total].parent_z = parent.z;
        hits[total].eye_mask = eye_mask;
        hits[total].name = name;
    }
    return 1;
}

static uint16_t legacy_village_selector_mask(
    const McSeedVillageProvider *provider, const char *const *selectors, size_t count
)
{
    uint16_t mask = 0;
    for (size_t i = 0; i < count; i++) {
        const char *name = without_namespace(selectors[i]);
        for (size_t j = 0; j < provider->selector_count; j++) {
            if (strcmp(name, provider->selectors[j].name) == 0) {
                mask |= j < LV_PIECE_COUNT ? 1u << j : LEGACY_GROUP_MASKS[j - LV_PIECE_COUNT];
                break;
            }
        }
    }
    return mask;
}

static int32_t generate_legacy_village(McSeedContext *context, Pos parent, int biome, VillageQuery *query)
{
    _Static_assert(MCSEED_PIECE_BUFFER_CAPACITY >= MCSEED_JIGSAW_BUFFER_CAPACITY,
                   "legacy village scratch buffer too small");
    StructureVariant variant;
    context->stronghold_pieces = 0; /* shares piece_buffer */
    Layer *ocean = &context->overworld.ls.layers[L_DEEP_OCEAN_256];
    Layer saved = *ocean;
    ocean->getMap = spawn_ocean_map;
    ocean->data = context;
    int count = mcseed_scan_legacy_village(
        &context->overworld, parent, context->piece_buffer,
        MCSEED_JIGSAW_BUFFER_CAPACITY, &variant, &context->biomes,
        biome, query ? query->legacy_mask : 0, query ? query->remaining : 0
    );
    *ocean = saved;
    if (!query)
        return count;
    for (int i = 0; i < count; i++) {
        const Piece *p = &context->piece_buffer[i];
        context->village_buffer[i] = (McJigsawPiece){
            .name = LEGACY_VILLAGE_SELECTORS[(int)p->type].name,
            .x = p->pos.x, .y = p->pos.y, .z = p->pos.z,
            .box = {p->bb0.x, p->bb0.y, p->bb0.z, p->bb1.x, p->bb1.y, p->bb1.z},
            /* Legacy elements carry selector bits instead of a template index. */
            .element = (1u << p->type) | (variant.abandoned ? LV_ZOMBIE : 0),
            .rotation = p->rot, .depth = p->depth,
        };
    }
    return count;
}

static int village_limit_reached(void *opaque, const McJigsawPiece *piece)
{
    VillageQuery *query = opaque;
    return any_selector_matches(MCSEED_ID_VILLAGE, query->selectors, query->count, piece->name)
        && --query->remaining == 0;
}

static int32_t generate_jigsaw_village(McSeedContext *context, Pos parent, int biome, VillageQuery *query)
{
    int style = village_style_from_biome(biome);
    if (style < 0)
        return -1;
    return mcjigsaw_generate_until(
        context->jigsaw_workspace,
        context->village.jigsaw,
        context->seed,
        parent.x,
        parent.z,
        style,
        village_surface_height,
        context,
        context->village_buffer,
        MCSEED_JIGSAW_BUFFER_CAPACITY,
        query && query->remaining < MCSEED_JIGSAW_BUFFER_CAPACITY ? village_limit_reached : NULL,
        query
    );
}

static int generate_structure_pieces(
    McSeedContext *context, int type, Pos parent, StructureVariant *variant
)
{
    const int mc = context->version->mc;
    StructureSaltConfig salt = {0};
    if (type == Stronghold && context->stronghold_pieces > 0 &&
        context->stronghold_parent.x == parent.x && context->stronghold_parent.z == parent.z)
        return context->stronghold_pieces;
    /* Before 1.13 there is no decorator salt. Cubiomes writes the 1.13
     * fallback even when the salt lookup returns false. Use the same
     * unsalted population RNG for proximity scans and nearest portals. */
    if (mc >= MC_1_13 && type != Swamp_Hut) {
        int supported = getStructureSaltConfig(type, mc, variant->biome, &salt);
        if (!supported && type == Stronghold)
            return -1;
    }
    memset(context->piece_buffer, 0,
        MCSEED_PIECE_BUFFER_CAPACITY * sizeof(*context->piece_buffer));
    int count = getStructurePieces(
        context->piece_buffer, MCSEED_PIECE_BUFFER_CAPACITY, type, salt, variant,
        mc, context->seed, parent.x, parent.z
    );
    context->stronghold_pieces = type == Stronghold ? count : 0;
    context->stronghold_parent = parent;
    return count;
}

static int evaluate_piece_candidate(
    McSeedContext *context,
    Generator *generator,
    const McSeedStructureInfo *info,
    Pos parent,
    int viable_biome,
    const char *const *selectors,
    size_t selector_count,
    uint64_t limit,
    McSeedPieceHit *hits,
    size_t hit_capacity,
    uint64_t *total
)
{
    size_t index;
    if (info->id == MCSEED_ID_VILLAGE) {
        if (!context->village.generate)
            return -1;
        uint16_t legacy_mask = context->version->legacy_village
            ? legacy_village_selector_mask(&context->village, selectors, selector_count) : 0;
        VillageQuery query = {selectors, selector_count, limit - *total, legacy_mask};
        int32_t count = context->village.generate(context, parent, viable_biome, &query);
        if (count < 0)
            return -2;
        for (index = 0; index < (size_t)count; index++) {
            const McJigsawPiece *piece = &context->village_buffer[index];
            if (legacy_mask ? !(piece->element & legacy_mask) :
                !any_selector_matches(info->id, selectors, selector_count, piece->name))
                continue;
            store_piece_hit(
                hits,
                hit_capacity,
                *total,
                piece->name,
                piece->x,
                piece->y,
                piece->z,
                parent,
                -1
            );
            (*total)++;
            if (*total >= limit)
                return 1;
        }
        return 0;
    }

    {
        StructureVariant variant;
        int variant_biome = viable_biome;
        int count;
        if (info->cubiomes_type == Stronghold) {
            /* The stronghold salt and piece generator do not use biomes. */
            variant_biome = none;
        } else if (info->dimension == DIM_OVERWORLD) {
            variant_biome = getBiomeAt(
                generator,
                4,
                (parent.x >> 2) + 2,
                context->version->y_max >> 2,
                (parent.z >> 2) + 2
            );
        } else if (info->dimension == DIM_NETHER) {
            variant_biome = getBiomeAt(
                generator,
                4,
                (parent.x >> 2) + 2,
                33 >> 2,
                (parent.z >> 2) + 2
            );
        }
        memset(&variant, 0, sizeof(variant));
        getVariant(
            &variant,
            info->cubiomes_type,
            context->version->mc,
            context->seed,
            parent.x,
            parent.z,
            variant_biome
        );
        count = generate_structure_pieces(context, info->cubiomes_type, parent, &variant);
        if (count < 0)
            return -3;
        for (index = 0; index < (size_t)count; index++) {
            const Piece *piece = &context->piece_buffer[index];
            const char *name = canonical_piece_name(info, piece, &variant);
            int32_t piece_x = piece->pos.x;
            int32_t piece_z = piece->pos.z;
            int32_t eye_mask = -1;
            if (!name || !any_selector_matches(info->id, selectors, selector_count, name))
                continue;
            if (info->cubiomes_type == Bastion) {
                piece_x = parent.x;
                piece_z = parent.z;
            }
            if (info->cubiomes_type == Stronghold &&
                piece->type == SH_PORTAL_ROOM) {
                eye_mask = piece->additionalData & 0x0fff;
            }
            store_piece_hit(
                hits,
                hit_capacity,
                *total,
                name,
                piece_x,
                INT32_MIN,
                piece_z,
                parent,
                eye_mask
            );
            (*total)++;
            if (*total >= limit)
                return 1;
        }
    }
    return 0;
}

enum { STRONGHOLD_RADIUS = 112 };

static uint64_t stronghold_locate_distance_squared(
    Pos position,
    int32_t anchor_x,
    int32_t anchor_z
)
{
    int64_t center_x = floor_div_i64(position.x, 16) * 16 + 8;
    int64_t center_z = floor_div_i64(position.z, 16) * 16 + 8;
    int64_t dx = center_x - anchor_x;
    int64_t dz = center_z - anchor_z;
    return (uint64_t)(dx * dx) + (uint64_t)(dz * dz);
}

static uint64_t stronghold_distance_bound_squared(
    Pos position,
    int32_t anchor_x,
    int32_t anchor_z,
    int upper_bound,
    uint64_t margin
)
{
    int64_t center_x = floor_div_i64(position.x, 16) * 16 + 8;
    int64_t center_z = floor_div_i64(position.z, 16) * 16 + 8;
    int64_t dx = center_x - anchor_x;
    int64_t dz = center_z - anchor_z;
    uint64_t absolute_dx = dx < 0 ? (uint64_t)(-dx) : (uint64_t)dx;
    uint64_t absolute_dz = dz < 0 ? (uint64_t)(-dz) : (uint64_t)dz;
    /* nextapprox is centred at +8. Rounding the +/-112 search square
     * to chunk centres preserves both endpoints. Structure radius scans
     * use staircase +4 instead, so retain their larger margin. */
    uint64_t bounded_dx;
    uint64_t bounded_dz;
    if (upper_bound) {
        bounded_dx = absolute_dx + margin;
        bounded_dz = absolute_dz + margin;
    } else {
        bounded_dx = absolute_dx > margin ? absolute_dx - margin : 0;
        bounded_dz = absolute_dz > margin ? absolute_dz - margin : 0;
    }
    return bounded_dx * bounded_dx + bounded_dz * bounded_dz;
}

/* finders.c exposes this predicate but does not declare it in finders.h. */
extern int isStrongholdBiome(int mc, int id);

static int64_t leaf_distance(const BiomeTree *tree, unsigned leaf, const int64_t np[NP_MAX])
{
    uint64_t node = tree->nodes[leaf];
    int64_t distance = 0;
    for (int k = 0; k < NP_MAX; ++k, node >>= 8) {
        const int32_t *p = tree->param + 2*(node & 255);
        int64_t above = np[k] - p[1] + (tree->mc >= MC_26_4);
        int64_t d = above > 0 ? above : np[k] < p[0] ? p[0] - np[k] : 0;
        distance += d*d;
    }
    return distance;
}

/* locateBiome passes the previous leaf as a tie winner (MC-241546).
 * If its distance equals the global minimum it cannot be replaced.
 * The two surface planes cover their entire horizontal box. The only
 * other possible winners are the non-plane leaves enumerated below. */
static int locate_biome_id(const LocateClimate *c, int mc, const int64_t np[NP_MAX], uint64_t *dat)
{
    if (*dat && c->count >= 0) {
        int64_t best = surface_distance(&c->surface, np[NP_DEPTH], mc >= MC_26_4);
        for (int k = 0; k < NP_MAX; ++k)
            if (k != NP_DEPTH)
                best += axis_distance(np[k], &c->surface, k);
        unsigned winner = 0;
        for (int i = 0; i < c->count; ++i) {
            int64_t d = leaf_distance(&c->tree, c->other[i], np);
            if (d < best) {
                best = d;
                winner = c->other[i];
            } else if (d == best) {
                winner = 0;
            }
        }
        if (leaf_distance(&c->tree, *dat, np) == best)
            winner = *dat;
        if (winner) {
            *dat = winner;
            return (c->tree.nodes[winner] >> 48) & 255;
        }
    }
    return climateToBiome(mc, (const uint64_t *)np, dat);
}

static void prepare_locate(LocateClimate *c, int mc)
{
    if (c->tree.nodes)
        return;
    c->tree = climate_tree(mc);
    for (int k = 0; k < NP_MAX; ++k) {
        c->surface.lo[k] = INT_MAX;
        c->surface.hi[k] = INT_MIN;
    }
    for (unsigned i = 0; i < c->tree.len; ++i) {
        uint64_t node = c->tree.nodes[i];
        if ((node >> 56) != 255)
            continue;
        const int32_t *p = c->tree.param + 2*((node >> (8*NP_DEPTH)) & 255);
        if (p[0] == p[1] && (p[0] == 0 || p[0] == 10000)) {
            extend_box(&c->surface, &c->tree, node);
        } else if (c->count < (int)(sizeof(c->other)/sizeof(*c->other))) {
            c->other[c->count++] = i;
        } else {
            c->count = -1; // unknown table, always use climateToBiome
            break;
        }
    }
    for (int id = 0; id < 256; ++id)
        c->valid[id] = isStrongholdBiome(mc, id);
}

typedef struct StrongholdCandidate {
    Pos approx;
    int index;
    uint64_t rng, distance, lower, remaining_min;
} StrongholdCandidate;

enum { LOCATE_RADIUS = STRONGHOLD_RADIUS / 4, LOCATE_SIDE = 2 * LOCATE_RADIUS + 1 };

typedef struct LocateRow {
    double x[LOCATE_SIDE], z[LOCATE_SIDE];
    double xmin, xmax, zmin, zmax;
} LocateRow;

/* Most low-frequency octaves put the complete shifted row in one
 * lattice cell. The eight gradients and the Y interpolation are then
 * constant. Keep lerp3 and the original octave accumulation order. */
static void locate_octave(const PerlinNoise *p, const LocateRow *row, double *__restrict out)
{
    double f = p->lacunarity;
    double ix = floor(row->xmin*f + p->a), iz = floor(row->zmin*f + p->c);
    const int same = row->xmax*f + p->a < ix+1 && row->zmax*f + p->c < iz+1;
    /* At eight quarts per lattice cell or less the shifts break runs
     * too often to amortize searching for their endpoints. */
    if (!same && f >= 1.0/8) {
        for (int i = 0; i < LOCATE_SIDE; ++i)
            out[i] += climate_octave(p, row->x[i], row->z[i]);
        return;
    }
    /* Shifted coordinates need not be monotone. End each contiguous
     * run at its first exit, including an exit through the lower edge. */
    int start = 0;
    do {
        int end = LOCATE_SIDE;
        if (!same) {
            ix = floor(row->x[start]*f + p->a);
            iz = floor(row->z[start]*f + p->c);
            for (int j = start+1; j < LOCATE_SIDE; ++j) {
                double x = row->x[j]*f + p->a, z = row->z[j]*f + p->c;
                if (x < ix || x >= ix+1 || z < iz || z >= iz+1) {
                    end = j;
                    break;
                }
            }
        }
        PerlinCell cell = perlin_cell(p->d, (int64_t)ix, p->h2, (int64_t)iz);
        for (int i = start; i < end; ++i) {
            double x = (row->x[i]*f + p->a) - ix, z = (row->z[i]*f + p->c) - iz;
            out[i] += p->amplitude * interpolate_cell(p->d, cell, x, p->d2, z, p->t2);
        }
        start = end;
    } while (start < LOCATE_SIDE);
}

static void locate_row(const BiomeNoise *bn, int x, int z, float values[NP_MAX][LOCATE_SIDE])
{
    LocateRow a, b;
    a.xmin = a.zmin = INFINITY;
    a.xmax = a.zmax = -INFINITY;
    for (int i = 0; i < LOCATE_SIDE; ++i) {
        a.x[i] = x+i + biome_plane(bn, NP_SHIFT, x+i, z)*4;
        a.z[i] = z + biome_shift_z(bn, z, x+i)*4;
        b.x[i] = a.x[i] * perlin_ratio;
        b.z[i] = a.z[i] * perlin_ratio;
        if (a.x[i] < a.xmin) a.xmin = a.x[i];
        if (a.x[i] > a.xmax) a.xmax = a.x[i];
        if (a.z[i] < a.zmin) a.zmin = a.z[i];
        if (a.z[i] > a.zmax) a.zmax = a.z[i];
    }
    b.xmin = a.xmin * perlin_ratio;
    b.xmax = a.xmax * perlin_ratio;
    b.zmin = a.zmin * perlin_ratio;
    b.zmax = a.zmax * perlin_ratio;
    for (int k = 0; k < NP_MAX; ++k) {
        if (k == NP_DEPTH) continue;
        const DoublePerlinNoise *p = &bn->climate[k];
        if (bn->mc >= MC_26_3) {
            for (int i = 0; i < LOCATE_SIDE; ++i)
                values[k][i] = (float)sampleNoiseStack(p, a.x[i], 0, a.z[i]);
            continue;
        }
        double left[LOCATE_SIDE] = {0}, right[LOCATE_SIDE] = {0};
        for (int i = 0; i < p->octA.octcnt; ++i)
            locate_octave(p->octA.octaves+i, &a, left);
        for (int i = 0; i < p->octB.octcnt; ++i)
            locate_octave(p->octB.octaves+i, &b, right);
        for (int i = 0; i < LOCATE_SIDE; ++i)
            values[k][i] = (float)((left[i] + right[i])*p->amplitude);
    }
}

/* Specialize locateBiome for y=0. Preserve the complete Z/X walk, the
 * float-to-integer conversions, and every reservoir draw, even on ties. */
static Pos locate_stronghold(const LocateClimate *c, const BiomeNoise *bn, Pos approx, uint64_t rng)
{
    Pos p = approx;
    uint64_t dat = 0;
    int found = 0;
    int x0 = (approx.x >> 2) - LOCATE_RADIUS;
    int z0 = (approx.z >> 2) - LOCATE_RADIUS;
    for (int j = 0; j < LOCATE_SIDE; ++j) {
        float row[NP_MAX][LOCATE_SIDE];
        locate_row(bn, x0, z0+j, row);
        for (int i = 0; i < LOCATE_SIDE; ++i) {
            int x = x0+i, z = z0+j;
            float values[NP_MAX];
            int64_t np[NP_MAX];
            for (int k = 0; k < NP_MAX; ++k) {
                if (k == NP_DEPTH) continue;
                values[k] = row[k][i];
                np[k] = (int64_t)(10000.0F * values[k]);
            }
            float depth = (float)(1.0 - 83.0/160.0 + (climate_spline(bn, values) + 0.015F));
            np[NP_DEPTH] = (int64_t)(10000.0F * depth);
            int id = locate_biome_id(c, bn->mc, np, &dat);
            if (c->valid[id]) {
                if (!found || nextInt(&rng, found+1) == 0)
                    p = (Pos){x*4, z*4};
                ++found;
            }
        }
    }
    return (Pos){(p.x & ~15)+4, (p.z & ~15)+4};
}

/* From 1.19.3 the ring index fixes both the centre and the independent
 * reservoir RNG. Cache the whole walk, keeping probes out of locate_row. */
static Pos stronghold_position(McSeedContext *ctx, const BiomeNoise *bn, int index,
    Pos approx, uint64_t rng)
{
    StrongholdSample *s = &ctx->strongholds[index];
    if (s->epoch != ctx->epoch) {
        prepare_locate(&ctx->locate, bn->mc);
        s->position = locate_stronghold(&ctx->locate, bn, approx, rng);
        s->epoch = ctx->epoch;
    }
    return s->position;
}

static int nearest_stronghold_position(
    McSeedContext *context,
    Generator *generator,
    int32_t anchor_x,
    int32_t anchor_z,
    Pos *nearest
)
{
    const McSeedVersion *v = context->version;
    StrongholdIter it;
    StrongholdCandidate candidates[MCSEED_MAX_STRONGHOLDS];
    uint64_t best = UINT64_MAX;
    int best_index = INT_MAX, count = 0;
    context->stronghold_locates = 0;
    initFirstStronghold(&it, v->mc, context->seed);
    while (it.index < v->stronghold_count &&
           !beyond_stronghold_ring(v, &it, anchor_x, anchor_z, best)) {
        if (v->mc <= MC_1_19_2) {
            if (nextStronghold(&it, generator) <= 0)
                break;
            ++context->stronghold_locates;
            uint64_t d = stronghold_locate_distance_squared(it.pos, anchor_x, anchor_z);
            if (d < best) {
                *nearest = it.pos;
                best = d;
                best_index = it.index;
            }
            continue;
        }
        Pos p = it.nextapprox;
        uint64_t lower = stronghold_distance_bound_squared(p, anchor_x, anchor_z, 0, STRONGHOLD_RADIUS);
        if (lower <= best) {
            uint64_t upper = stronghold_distance_bound_squared(p, anchor_x, anchor_z, 1, STRONGHOLD_RADIUS);
            if (upper < best)
                best = upper;
            uint64_t distance = stronghold_locate_distance_squared(p, anchor_x, anchor_z);
            uint64_t state = it.rnds, rng;
            setSeed(&rng, nextLong(&state));
            int j = count++;
            while (j && candidates[j-1].distance > distance) {
                candidates[j] = candidates[j-1];
                --j;
            }
            candidates[j] = (StrongholdCandidate){p, it.index, rng, distance, lower, lower};
        }
        if (nextStronghold(&it, NULL) <= 0)
            break;
    }
    if (!count)
        return best_index != INT_MAX;

    /* The 112-block displacement is per axis, not radial. A diagonal
     * candidate can move farther than 128 blocks. The suffix minimum of
     * box distances is monotone even when individual lower bounds are not. */
    for (int i = count-2; i >= 0; --i)
        if (candidates[i+1].remaining_min < candidates[i].remaining_min)
            candidates[i].remaining_min = candidates[i+1].remaining_min;
    for (int i = 0; i < count; ++i) {
        const StrongholdCandidate *c = candidates+i;
        if (c->remaining_min > best)
            break;
        if (c->lower > best || (c->lower == best && c->index >= best_index))
            continue;
        if (context->strongholds[c->index].epoch != context->epoch)
            ++context->stronghold_locates;
        Pos p = stronghold_position(context, &generator->bn, c->index, c->approx, c->rng);
        uint64_t d = stronghold_locate_distance_squared(p, anchor_x, anchor_z);
        if (d < best || (d == best && c->index < best_index)) {
            *nearest = p;
            best = d;
            best_index = c->index;
        }
    }
    return best_index != INT_MAX;
}

int32_t mcseed_stronghold_locates(const McSeedContext *ctx)
{
    return ctx ? ctx->stronghold_locates : -1;
}

int32_t mcseed_nearest_stronghold_portal(
    McSeedContext *context,
    int32_t anchor_x,
    int32_t anchor_z,
    McSeedPieceHit *hit
)
{
    Generator *generator;
    StructureVariant variant = {.biome = none};
    Pos nearest;
    int count;
    int index;
    if (!context || !hit)
        return -1;
    if (context->portal.name && context->portal_anchor.x == anchor_x &&
        context->portal_anchor.z == anchor_z) {
        *hit = context->portal;
        return 0;
    }
    memset(hit, 0, sizeof(*hit));
    hit->y = INT32_MIN;
    hit->eye_mask = -1;
    generator = generator_for_dimension(context, DIM_OVERWORLD);
    if (!generator)
        return -2;
    if (!nearest_stronghold_position(
            context,
            generator,
            anchor_x,
            anchor_z,
            &nearest)) {
        return -3;
    }
    if (context->portal.name && context->portal.parent_x == nearest.x &&
        context->portal.parent_z == nearest.z) {
        context->portal_anchor = (Pos){anchor_x, anchor_z};
        *hit = context->portal;
        return 0;
    }
    count = generate_structure_pieces(context, Stronghold, nearest, &variant);
    if (count < 0)
        return -5;
    for (index = 0; index < count; index++) {
        const Piece *piece = &context->piece_buffer[index];
        if (piece->type != SH_PORTAL_ROOM)
            continue;
        hit->x = piece->pos.x;
        hit->z = piece->pos.z;
        hit->parent_x = nearest.x;
        hit->parent_z = nearest.z;
        hit->eye_mask = piece->additionalData & 0x0fff;
        hit->name = "stronghold/portal_room";
        context->portal_anchor = (Pos){anchor_x, anchor_z};
        context->portal = *hit;
        return 0;
    }
    return -6;
}

static int32_t find_stronghold_pieces(
    McSeedContext *context,
    const McSeedStructureInfo *info,
    Generator *generator,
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
)
{
    StrongholdIter iterator;
    uint64_t total = 0;
    initFirstStronghold(&iterator, context->version->mc, context->seed);
    while (next_in_radius(context, generator, &iterator, anchor_x, anchor_z, radius)) {
        int status = evaluate_piece_candidate(
            context,
            generator,
            info,
            iterator.pos,
            none,
            selectors,
            selector_count,
            limit,
            hits,
            hit_capacity,
            &total
        );
        if (status < 0)
            return status - 10;
        if (status > 0) {
            *found = total;
            *limit_reached = 1;
            return 0;
        }
    }
    *found = total;
    return 0;
}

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
)
{
    const McSeedStructureInfo *info = structure_by_id(context ? context->version : NULL, structure_id);
    StructureConfig config;
    Generator *generator;
    int64_t region_span;
    int64_t rx_min;
    int64_t rx_max;
    int64_t rz_min;
    int64_t rz_max;
    int64_t rx;
    int64_t rz;
    uint64_t total = 0;
    size_t selector_index;
    if (!context || !info || !selectors || selector_count == 0 ||
        !found || !limit_reached)
        return -1;
    *found = 0;
    *limit_reached = 0;
    if (limit == 0)
        return 0;
    for (selector_index = 0; selector_index < selector_count; selector_index++) {
        if (!mcseed_piece_selector_valid(context->version_id, structure_id, selectors[selector_index]))
            return -2;
    }
    if (info->cubiomes_type == Stronghold) {
        generator = generator_for_dimension(context, info->dimension);
        if (!generator)
            return -3;
        return find_stronghold_pieces(
            context,
            info,
            generator,
            selectors,
            selector_count,
            anchor_x,
            anchor_z,
            radius,
            limit,
            hits,
            hit_capacity,
            found,
            limit_reached
        );
    }
    if (!getStructureConfig(info->cubiomes_type, context->version->mc, &config))
        return -4;

    region_span = (int64_t)config.regionSize * 16;
    rx_min = floor_div_i64((int64_t)anchor_x - radius, region_span) - 1;
    rx_max = floor_div_i64((int64_t)anchor_x + radius, region_span) + 1;
    rz_min = floor_div_i64((int64_t)anchor_z - radius, region_span) - 1;
    rz_max = floor_div_i64((int64_t)anchor_z + radius, region_span) + 1;
    for (rz = rz_min; rz <= rz_max; rz++) {
        for (rx = rx_min; rx <= rx_max; rx++) {
            Pos position;
            int viable;
            int status;
            if (rx < INT32_MIN || rx > INT32_MAX ||
                rz < INT32_MIN || rz > INT32_MAX)
                continue;
            if (!getStructurePos(
                    info->cubiomes_type,
                    context->version->mc,
                    context->seed,
                    (int32_t)rx,
                    (int32_t)rz,
                    &position))
                continue;
            if (!within_radius(position.x, position.z, anchor_x, anchor_z, radius))
                continue;
            generator = generator_for_dimension(context, info->dimension);
            if (!generator)
                return -3;
            if (info->id == MCSEED_ID_VILLAGE && context->version->legacy_village) {
                /* Pass a known start biome or defer its layer lookup until
                 * after the layout's initial weight draw. */
                viable = cached_layer_biome(context, (position.x >> 2)+2, (position.z >> 2)+2);
            } else {
                viable = viable_start(context, info, generator, position);
            }
            if (!viable)
                continue;
            status = evaluate_piece_candidate(
                context,
                generator,
                info,
                position,
                viable,
                selectors,
                selector_count,
                limit,
                hits,
                hit_capacity,
                &total
            );
            if (status < 0)
                return status - 20;
            if (status > 0) {
                *found = total;
                *limit_reached = 1;
                return 0;
            }
        }
    }
    *found = total;
    return 0;
}

/* Differential oracles deliberately bypass the optimized walks and caches. */
int32_t mcseed_spawn_reference(McSeedContext *ctx, McSeedHit *spawn, int32_t *biome)
{
    Generator *g = generator_for_dimension(ctx, DIM_OVERWORLD);
    if (!g || !spawn || !biome)
        return -1;
    Pos p = getSpawn(g);
    SurfaceNoise sn;
    initSurfaceNoise(&sn, DIM_OVERWORLD, g->seed, g->mc);
    float height;
    int id;
    if (mapApproxHeight(&height, &id, g, &sn, p.x >> 2, p.z >> 2, 1, 1))
        return -2;
    int y = (int)lroundf(height);
    if (g->mc <= MC_1_17)
        y = (int)clamp_i64(y, ctx->version->y_min, ctx->version->y_max);
    *spawn = (McSeedHit){p.x, y, p.z, 0};
    *biome = getBiomeAt(g, 1, p.x, y, p.z);
    if (*biome == none)
        *biome = id;
    return 0;
}

int32_t mcseed_gateway_reference(McSeedContext *ctx, McSeedHit *exit)
{
    Generator *g = generator_for_dimension(ctx, DIM_END);
    if (!g || !exit || !ctx->version->end_gateway)
        return -1;
    Pos gateways[MCSEED_END_GATEWAY_COUNT];
    getFixedEndGateways(g->mc, g->seed, gateways);
    SurfaceNoise sn;
    initSurfaceNoise(&sn, DIM_END, g->seed, g->mc);
    Pos p = getLinkedGatewayPos(&g->en, &sn, g->seed, gateways[0]);
    *exit = (McSeedHit){p.x, INT32_MIN, p.z, 0};
    return 0;
}

int32_t mcseed_end_city_reference(McSeedContext *ctx, int32_t rx, int32_t rz, McSeedHit *hit)
{
    Generator *g = generator_for_dimension(ctx, DIM_END);
    Pos p;
    if (!g || !hit || !ctx->version->end_gateway)
        return -1;
    if (!getStructurePos(End_City, g->mc, g->seed, rx, rz, &p))
        return -1;
    *hit = (McSeedHit){p.x, INT32_MIN, p.z, MCSEED_ID_END_CITY};
    return isViableStructurePos(End_City, g, p.x, p.z, 0) &&
        isViableEndCityTerrain(g, end_surface_noise(ctx), p.x, p.z);
}
