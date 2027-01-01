#include "legacy_village.h"

#include <limits.h>
#include <stdlib.h>

/* Checked against the Mojang server classes (MapGenVillage / village pieces):
 * 1.7.10 avn / avp, 1.8.9 aqv / aqw, 1.12.2 bca / bcb. These are the
 * default world's size=0 weights and inclusive limits, in Java draw order. */
static const struct {
    int weight, minimum, maximum;
    Pos3 size;
} houses[] = {
    [LV_HOUSE_SMALL] = { 4, 2, 4, { 5,  6,  5}}, /* House4Garden */
    [LV_CHURCH]      = {20, 0, 1, { 5, 12,  9}},
    [LV_LIBRARY]     = {20, 0, 2, { 9,  9,  6}}, /* House1 */
    [LV_WOOD_HUT]    = { 3, 2, 5, { 4,  6,  5}},
    [LV_BUTCHER]     = {15, 0, 2, { 9,  7, 11}}, /* Hall */
    [LV_FIELD_LARGE] = { 3, 1, 4, {13,  4,  9}}, /* Field1 */
    [LV_FIELD_SMALL] = { 3, 2, 4, { 7,  4,  9}}, /* Field2 */
    [LV_BLACKSMITH]  = {15, 0, 1, {10,  6,  7}}, /* House2 */
    [LV_HOUSE_LARGE] = { 8, 0, 3, { 9,  7, 12}}, /* House3 */
};

enum {
    HOUSE_TYPES = sizeof(houses) / sizeof(houses[0]),
    MAX_DISTANCE = 112,
    ROAD_UNIT = 7,
    MAX_ROAD_LENGTH = 5 * ROAD_UNIT,
    BIOME_PADDING = 4,
    /* Include the longest road, biome padding and center rounding at x/z < 0. */
    BIOME_RADIUS = MAX_DISTANCE + MAX_ROAD_LENGTH + BIOME_PADDING + 1,
};

/* Cubiomes orientBox order, also EnumFacing.Plane.HORIZONTAL from 1.8. */
enum { NORTH, EAST, SOUTH, WEST };

typedef struct Pending {
    Piece *first, *last;
    int count;
} Pending;

typedef struct VillageStart {
    int mc;
    uint64_t rng;
    int remaining[HOUSE_TYPES], total_weight, active_types, previous;
    Piece *pieces;
    int count, capacity, overflow;
    Pending roads;
    int non_roads;
    uint16_t mask;
    uint64_t remaining_matches;
    int8_t viability[256];
    Range area;
    int *biomes;
} VillageStart;

static void init_weights(VillageStart *v)
{
    v->previous = -1;
    for (int i = 0; i < HOUSE_TYPES; i++) {
        int min = houses[i].minimum;
        v->remaining[i] = min + nextInt(&v->rng, houses[i].maximum - min + 1);
        if (v->remaining[i]) {
            v->total_weight += houses[i].weight;
            v->active_types++;
        }
    }
}

/* Java List.remove(index) preserves the order of all other pending pieces. */
static Piece *take_random(Pending *queue, uint64_t *rng)
{
    int index = nextInt(rng, queue->count);
    Piece *prev = NULL, *piece = queue->first;
    while (index-- > 0) {
        prev = piece;
        piece = piece->next;
    }
    if (prev)
        prev->next = piece->next;
    else
        queue->first = piece->next;
    if (piece == queue->last)
        queue->last = prev;
    queue->count--;
    piece->next = NULL;
    return piece;
}

static int within_bounds(const VillageStart *v, Pos3 pos)
{
    Pos3 start = v->pieces[0].bb0;
    return abs(pos.x - start.x) <= MAX_DISTANCE && abs(pos.z - start.z) <= MAX_DISTANCE;
}

static int span(const Piece *piece)
{
    int dx = piece->bb1.x - piece->bb0.x;
    int dz = piece->bb1.z - piece->bb0.z;
    return (dx > dz ? dx : dz) + 1;
}

/* Both avp and aqw check a square in the 1:4 generation layer for EVERY
 * building and road. The old allowed list already includes savanna (ID 35).
 * bcb drops these checks entirely. Only the village start needs a valid biome. */
static int viable_box(VillageStart *v, const Piece *piece)
{
    if (!v->biomes)
        return 1;
    int radius = (span(piece) - 1) / 2 + BIOME_PADDING;
    /* Java division truncates the center toward zero, then >> 2 floors. */
    int x = (int)(((int64_t)piece->bb0.x + piece->bb1.x) / 2);
    int z = (int)(((int64_t)piece->bb0.z + piece->bb1.z) / 2);
    int x0 = floordiv(x - radius, 4) - v->area.x;
    int z0 = floordiv(z - radius, 4) - v->area.z;
    int x1 = floordiv(x + radius, 4) - v->area.x;
    int z1 = floordiv(z + radius, 4) - v->area.z;
    for (int j = z0; j <= z1; j++) {
        for (int i = x0; i <= x1; i++) {
            int id = v->biomes[j * v->area.sx + i];
            if ((unsigned)id >= sizeof(v->viability))
                return 0;
            if (!v->viability[id])
                v->viability[id] = isViableFeatureBiome(v->mc, Village, id) ? 1 : -1;
            if (v->viability[id] < 0)
                return 0;
        }
    }
    return 1;
}

static Piece *enqueue(VillageStart *v, Piece piece, Pending *queue)
{
    if (!viable_box(v, &piece))
        return NULL;
    if (v->count >= v->capacity) {
        v->overflow = 1;
        return NULL;
    }
    Piece *added = &v->pieces[v->count++];
    *added = piece;
    added->pos = added->bb0;
    if (v->remaining_matches && (v->mask & (1u << piece.type)))
        v->remaining_matches--;
    if (!queue) {
        v->non_roads++;
        return added;
    }
    if (queue->last)
        queue->last->next = added;
    else
        queue->first = added;
    queue->last = added;
    queue->count++;
    return added;
}

static int fits(const VillageStart *v, Piece *piece, Pos3 pos, Pos3 size)
{
    orientBox(pos, (Pos3){0}, size, piece->rot, &piece->bb0, &piece->bb1);
    /* Recently placed neighbours are most likely to collide. */
    for (int i = v->count - 1; i >= 0; --i) {
        const Piece *other = &v->pieces[i];
        if (hasIntersection(piece->bb0, piece->bb1, other->bb0, other->bb1))
            return 0;
    }
    return 1;
}

/* Constructor draws happen before the pre-1.10 biome veto. Choices made
 * later by addComponentParts (loot, crop ages, etc.) use a different RNG. */
static void draw_house_details(VillageStart *v, int type)
{
    switch (type) {
    case LV_HOUSE_SMALL:
        next(&v->rng, 1); /* terrace */
        break;
    case LV_WOOD_HUT:
        next(&v->rng, 1);
        nextInt(&v->rng, 3);
        break;
    case LV_FIELD_LARGE:
    case LV_FIELD_SMALL:
        for (int i = 0; i < (type == LV_FIELD_LARGE ? 4 : 2); i++)
            nextInt(&v->rng, v->mc < MC_1_10 ? 5 : 10);
        break;
    }
}

static Piece *add_building(VillageStart *v, Pos3 pos, int facing, int depth)
{
    if (depth > 50 || !within_bounds(v, pos) || !v->total_weight)
        return NULL;
    Piece piece = {.rot = facing, .depth = depth + 1};
    unsigned rejected = 0;
    for (int attempt = 0; attempt < 5; attempt++) {
        int draw = nextInt(&v->rng, v->total_weight);
        for (int i = 0; i < HOUSE_TYPES; i++) {
            if (!v->remaining[i] || (draw -= houses[i].weight) >= 0)
                continue;
            /* A repeat restarts the draw. A collision tries the following
             * entries in the same list, without drawing a new weight. */
            if (v->previous == i && v->active_types > 1)
                break;
            if (rejected & (1u << i))
                continue;
            if (!fits(v, &piece, pos, houses[i].size)) {
                rejected |= 1u << i;
                continue;
            }
            piece.type = i;
            draw_house_details(v, i);
            v->previous = i;
            if (--v->remaining[i] == 0) {
                v->total_weight -= houses[i].weight;
                v->active_types--;
            }
            return enqueue(v, piece, NULL);
        }
    }
    piece.type = LV_LAMP;
    if (fits(v, &piece, pos, (Pos3){3, 4, 2}))
        return enqueue(v, piece, NULL);
    return NULL;
}

static void add_road(VillageStart *v, Pos3 pos, int facing, int depth)
{
    if (depth > 3 || !within_bounds(v, pos))
        return;
    /* Path passes on its component type unchanged, unlike buildings. */
    Piece road = {.type = LV_ROAD, .rot = facing, .depth = depth};
    int length = ROAD_UNIT * (3 + nextInt(&v->rng, 3));
    for (; length >= ROAD_UNIT; length -= ROAD_UNIT) {
        if (!fits(v, &road, pos, (Pos3){3, 3, length}))
            continue;
        if (road.bb0.y > 10)
            enqueue(v, road, &v->roads);
        return; /* Only collisions shorten a road, never the biome check. */
    }
}

static void build_road(VillageStart *v, const Piece *road)
{
    Pos3 lo = road->bb0, hi = road->bb1;
    int along_z = road->rot == NORTH || road->rot == SOUTH;
    int length = span(road);
    int built = 0;
    /* Both sides are scanned from the minimum coordinate, even west/north. */
    for (int side = 0; side < 2; side++) {
        int facing = along_z ? (side ? EAST : WEST) : (side ? SOUTH : NORTH);
        for (int i = nextInt(&v->rng, 5); i < length - 8; i += 2 + nextInt(&v->rng, 5)) {
            Pos3 pos = along_z
                ? (Pos3){side ? hi.x + 1 : lo.x - 1, lo.y, lo.z + i}
                : (Pos3){lo.x + i, lo.y, side ? hi.z + 1 : lo.z - 1};
            Piece *added = add_building(v, pos, facing, road->depth);
            if (v->non_roads > 2 && !v->remaining_matches)
                return;
            if (added) {
                i += span(added);
                built = 1;
            }
        }
    }
    if (!built)
        return;
    if (along_z) {
        int z = road->rot == NORTH ? lo.z : hi.z - 2;
        if (nextInt(&v->rng, 3))
            add_road(v, (Pos3){lo.x - 1, lo.y, z}, WEST, road->depth);
        if (nextInt(&v->rng, 3))
            add_road(v, (Pos3){hi.x + 1, lo.y, z}, EAST, road->depth);
    } else {
        int x = road->rot == WEST ? lo.x : hi.x - 2;
        if (nextInt(&v->rng, 3))
            add_road(v, (Pos3){x, lo.y, lo.z - 1}, NORTH, road->depth);
        if (nextInt(&v->rng, 3))
            add_road(v, (Pos3){x, lo.y, hi.z + 1}, SOUTH, road->depth);
    }
}

static int well_style(const Generator *g, Pos3 well)
{
    /* The block at +2 determines materials independently of the +8 start. */
    int biome = getBiomeAt(g, 1, well.x, 0, well.z);
    if (g->mc < MC_1_10)
        return biome == desert || biome == desert_hills ? desert : plains;
    int category = getCategory(g->mc, biome);
    return category == desert || category == savanna || category == taiga ? category : plains;
}

int *mcseed_biome_buffer(McSeedBiomeCache *cache, const Generator *g, Range area)
{
    size_t n = getMinCacheSize(g, area.scale, area.sx, area.sy, area.sz);
    if (!n || n > SIZE_MAX / sizeof(int))
        return NULL;
    if (n > cache->capacity) {
        int *data = realloc(cache->data, n * sizeof(int));
        if (!data)
            return NULL;
        cache->data = data;
        cache->capacity = n;
    }
    return cache->data;
}

static int generate(
    const Generator *g, Pos parent, Piece *pieces, int capacity, StructureVariant *variant,
    McSeedBiomeCache *cache, int start_biome, uint16_t mask, uint64_t limit, int need_style
)
{
    const int margin = BIOME_RADIUS + 2;
    if (!g || !pieces || !variant || capacity < 1 ||
        parent.x < INT_MIN + margin || parent.x > INT_MAX - margin ||
        parent.z < INT_MIN + margin || parent.z > INT_MAX - margin)
        return -1;
    VillageStart v = {.mc = g->mc, .pieces = pieces, .capacity = capacity};

    /* MapGenBase (aqx / any / azb) draws k,l then seeds with
     * chunkX*k ^ chunkZ*l ^ worldSeed. MapGenStructure (ave / aqq / bbu)
     * consumes one unbounded nextInt before testing the start chunk. */
    v.rng = chunkGenerateRnd(g->seed, floordiv(parent.x, 16), floordiv(parent.z, 16));
    next(&v.rng, 32);
    init_weights(&v);

    Pos3 well = {parent.x + 2, 64, parent.z + 2};
    int facing = nextInt(&v.rng, 4);
    if (g->mc == MC_1_7_10)
        facing = (facing + 2) % 4; /* 1.7 used south, west, north, east. */
    *variant = (StructureVariant){.rotation = facing, .biome = need_style ? well_style(g, well) : none};
    if (g->mc >= MC_1_10) {
        /* Start chooses abandonment after the well orientation, before roads. */
        variant->abandoned = nextInt(&v.rng, 50) == 0;
    }
    /* The initial weight draw is the only source of ordinary houses.
     * An absent type cannot appear later, even in an otherwise valid start. */
    if (mask && !(variant->abandoned && (mask & LV_ZOMBIE))) {
        unsigned possible = (1u << LV_WELL) | (1u << LV_ROAD) | (1u << LV_LAMP);
        for (int i = 0; i < HOUSE_TYPES; ++i)
            if (v.remaining[i])
                possible |= 1u << i;
        if (!(possible & mask))
            return 0;
    }
    if (!need_style) {
        /* Through 1.12 the village start tests the river-mix quart at
         * chunk offset (8,8). A viable ID comes from shore via zoom and
         * smooth: neither these layers nor the river mix can create a
         * new village biome. The earlier shore veto is thus redundant. */
        if (start_biome == none)
            start_biome = getBiomeAt(g, 4, (parent.x >> 2)+2, 0, (parent.z >> 2)+2);
        if (!isViableFeatureBiome(g->mc, Village, start_biome))
            return 0;
    }
    if (g->mc < MC_1_10) {
        /* Sample the generation layer once, shared by all viability checks. */
        int x0 = floordiv(well.x - BIOME_RADIUS, 4);
        int z0 = floordiv(well.z - BIOME_RADIUS, 4);
        v.area = (Range){4, x0, z0, floordiv(well.x + BIOME_RADIUS, 4) - x0 + 1,
                        floordiv(well.z + BIOME_RADIUS, 4) - z0 + 1, 0, 1};
        v.biomes = mcseed_biome_buffer(cache, g, v.area);
        if (!v.biomes || genBiomes(g, v.biomes, v.area))
            return -2;
    }

    v.mask = variant->abandoned && (mask & LV_ZOMBIE) ? UINT16_MAX : mask;
    v.remaining_matches = limit;
    if (limit && (v.mask & (1u << LV_WELL)))
        v.remaining_matches--;
    v.non_roads = 1;
    pieces[v.count++] = (Piece){
        .type = LV_WELL, .pos = well, .rot = facing,
        .bb0 = well, .bb1 = {well.x + 5, 78, well.z + 5},
    };
    Pos3 end = pieces[0].bb1;
    int y = end.y - 4;
    add_road(&v, (Pos3){well.x - 1, y, well.z + 1}, WEST, 0);
    add_road(&v, (Pos3){end.x + 1, y, well.z + 1}, EAST, 0);
    add_road(&v, (Pos3){well.x + 1, y, well.z - 1}, NORTH, 0);
    add_road(&v, (Pos3){well.x + 1, y, end.z + 1}, SOUTH, 0);

    /* Roads always have priority. Buildings are terminal, so removing
     * them after the final road cannot affect the layout or validity. */
    while (!v.overflow && v.roads.count && (v.non_roads <= 2 || v.remaining_matches)) {
        Piece *road = take_random(&v.roads, &v.rng);
        build_road(&v, road);
    }
    if (v.overflow)
        return -4;
    return v.non_roads > 2 ? v.count : 0;
}

int mcseed_scan_legacy_village(
    const Generator *g, Pos parent, Piece *pieces, int capacity, StructureVariant *variant,
    McSeedBiomeCache *cache, int start_biome, uint16_t mask, uint64_t limit
)
{
    return generate(g, parent, pieces, capacity, variant, cache, start_biome, mask, limit, 0);
}

int mcseed_generate_legacy_village(
    const Generator *g, Pos parent, Piece *pieces, int capacity, StructureVariant *variant
)
{
    McSeedBiomeCache cache = {0};
    int count = generate(g, parent, pieces, capacity, variant, &cache, none, 0, UINT64_MAX, 1);
    free(cache.data);
    return count;
}
