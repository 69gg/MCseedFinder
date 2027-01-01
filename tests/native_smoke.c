#include "bridge.h"
#include "finders.h"
#include "gpu/placement.h"
#include "jigsaw.h"
#include "tables/btree262.h"
#include "tables/btree263.h"
#include "tables/btree264.h"
#include "version.h"

#include <assert.h>
#include <limits.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>

static int32_t flat_surface_height(void *context, int32_t x, int32_t z)
{
    (void)context;
    (void)x;
    (void)z;
    return 64;
}

typedef struct PlacementCase {
    const char *name;
    int32_t cubiomes_type;
} PlacementCase;

static void assert_tree_indices(const uint64_t *nodes, size_t node_count, size_t parameter_count,
    const uint32_t *steps, size_t step_count, int order)
{
    assert(parameter_count <= UINT8_MAX);
    assert(steps[step_count - 1] == 0);
    for (size_t i = 1; i < step_count; ++i)
        assert(steps[i-1] == steps[i] * order + 1);
    for (size_t node_index = 0; node_index < node_count; node_index++) {
        uint64_t node = nodes[node_index];
        int dimension;
        for (dimension = 0; dimension < 6; dimension++) {
            uint8_t parameter_index = (uint8_t)(node >> (dimension * 8));
            assert(parameter_index < parameter_count);
        }
        if ((node >> 56) != UINT8_MAX)
            assert((node >> 48) < node_count);
    }
}

static void assert_climate_witnesses(int32_t version_id)
{
    /* First seven rows reproduce the float-sensitive samples from
     * xpple/cubiomes#59. The last two also exercise the 26.3 tree. */
    static const struct {
        int mc, seed, x, y, z;
        int32_t biome;
    } samples[] = {
        {MC_26_4, 5, -1594, 258, 1682, plains},
        {MC_26_4, 16, 618, 258, -182, old_growth_birch_forest},
        {MC_26_4, 17, -474, 258, 498, forest},
        {MC_26_4, 8, -202, 258, 366, river},
        {MC_26_4, 9, -18, 258, 1346, stony_shore},
        {MC_26_4, 20, -62, -14, -238, sulfur_caves},
        {MC_26_4, 6, -1258, -14, 902, ice_caves},
        {MC_26_3, 1, 402, 64, -1374, dappled_forest},
        {MC_26_3, 0, -1374, -16, -2046, sulfur_caves},
    };
    static const int axes[] = {
        NP_TEMPERATURE, NP_HUMIDITY, NP_CONTINENTALNESS, NP_EROSION, NP_WEIRDNESS
    };
    McSeedContext *ctx = mcseed_context_create_for_version(version_id);
    assert(ctx);
    Generator g;
    setupGenerator(&g, mcseed_version_at(version_id)->mc, 0);
    for (size_t i = 0; i < sizeof(samples) / sizeof(*samples); ++i) {
        if (g.mc < samples[i].mc)
            continue;
        const int x = samples[i].x, y = samples[i].y, z = samples[i].z;
        const int32_t biome = samples[i].biome;
        applySeed(&g, DIM_OVERWORLD, samples[i].seed);
        if (samples[i].mc == MC_26_4)
            assert(getBiomeAt(&g, 1, x, y, z) == biome);
        assert(getBiomeAt(&g, 4, x >> 2, y >> 2, z >> 2) == biome);
        /* Exercise a full grid and a partial edge tile under ASan. */
        mcseed_context_set_seed(ctx, samples[i].seed);
        uint64_t found;
        int32_t limited;
        McSeedHit first;
        assert(mcseed_find_biomes(ctx, DIM_OVERWORLD, &biome, 1, x, z,
            537, y, y, 1, &first, 1, &found, &limited) == 0);
        assert(found == 1 && limited && first.id == biome && first.y == y);
        assert(getBiomeAt(&g, 4, first.x >> 2, y >> 2, first.z >> 2) == biome);
        if (biome == ice_caves || biome == sulfur_caves) {
            McSeedGpuBiomePredicate p;
            assert(mcseed_gpu_biome_config(version_id, &biome, 1, y, y, 537, &p));
            assert(p.cave.count == 1 && p.cave.biome_id == biome);
            assert(p.cave.mask_words > 1 && p.cave.mask_words <= MCSEED_GPU_CAVE_WORDS);
            uint32_t grid[MCSEED_GPU_CAVE_WORDS];
            memset(grid, 0xff, sizeof(grid));
            grid[p.cave.mask_words-1] = 0; /* retain the whole padded disk */
            McSeedHit actual;
            /* Force a fresh masked walk, not a replay of the first hit. */
            mcseed_context_set_seed(ctx, samples[i].seed);
            assert(mcseed_find_biomes_masked(ctx, DIM_OVERWORLD, &biome, 1, x, z,
                537, y, y, 1, &actual, 1, &found, &limited, grid, p.cave.mask_words) == 0);
            assert(found == 1 && limited && actual.x == first.x && actual.z == first.z);
            assert(actual.y == first.y && actual.id == first.id);
            assert(!mcseed_gpu_biome_config(version_id, &biome, 1, y, y-1, 537, &p));
        }
        McSeedGpuBiomeBounds bounds;
        int active = mcseed_gpu_biome_bounds(version_id, &biome, 1, &bounds);
        if (biome == sulfur_caves || biome == ice_caves || biome == dappled_forest)
            assert(active);
        if (active) {
            int64_t np[NP_MAX];
            sampleBiomeNoise(&g.bn, np, x >> 2, y >> 2, z >> 2, NULL,
                SAMPLE_SPAWN_ESTIMATE | SAMPLE_NO_BIOME);
            for (int j = 0; j < MCSEED_GPU_BIOME_AXES; ++j)
                assert(bounds.min_p[j] <= np[axes[j]] && np[axes[j]] <= bounds.max_p[j]);
        }
    }
    mcseed_context_destroy(ctx);
}

static void assert_gpu_placements_match_cubiomes(int32_t version_id)
{
    const McSeedVersion *version = mcseed_version_at(version_id);
    static const PlacementCase CASES[] = {
        {"pillager_outpost", Outpost},
        {"mansion", Mansion},
        {"jungle_pyramid", Jungle_Pyramid},
        {"desert_pyramid", Desert_Pyramid},
        {"igloo", Igloo},
        {"shipwreck", Shipwreck},
        {"swamp_hut", Swamp_Hut},
        {"monument", Monument},
        {"ocean_ruin", Ocean_Ruin},
        {"fortress", Fortress},
        {"nether_fossil", Nether_Fossil},
        {"end_city", End_City},
        {"buried_treasure", Treasure},
        {"bastion_remnant", Bastion},
        {"village", Village},
        {"ruined_portal", Ruined_Portal},
        {"ancient_city", Ancient_City},
        {"trail_ruins", Trail_Ruins},
        {"trial_chambers", Trial_Chambers},
        {"abandoned_camp", Abandoned_Camp},
        {"ruined_portal_nether", Ruined_Portal_N},
    };
    static const uint64_t SEEDS[] = {
        UINT64_C(0),
        UINT64_MAX,
        UINT64_C(1),
        UINT64_C(8),
        UINT64_C(282),
        UINT64_C(0x8000000000000000),
        UINT64_C(0x0123456789abcdef),
        UINT64_C(0xfedcba9876543210),
        UINT64_C(0x9e3779b97f4a7c15),
        UINT64_C(0x5deece66d),
        /* At (0,0) these force nextInt rejection on getRegPos X, Z, type
         * and on the legacy fortress chance after setAttemptSeed. */
        UINT64_C(142379957675169),
        UINT64_C(147115024414088),
        UINT64_C(142758844556303),
        UINT64_C(147115054498320),
    };
    size_t case_index;
    size_t accelerated_count = 0;
    int32_t registry_index;
    for (registry_index = 0; registry_index < mcseed_structure_count(version_id); registry_index++) {
        McSeedGpuStructureConfig config;
        int32_t structure_id = mcseed_structure_id_at(version_id, registry_index);
        assert(structure_id >= 0);
        if (mcseed_structure_gpu_config(version_id, structure_id, &config) == 1 &&
            config.kind != MCSEED_GPU_PLACEMENT_STRONGHOLD)
            accelerated_count++;
    }
    size_t tested_count = 0;

    for (case_index = 0; case_index < sizeof(CASES) / sizeof(CASES[0]); case_index++) {
        const PlacementCase *placement_case = &CASES[case_index];
        McSeedGpuStructureConfig gpu_config;
        int32_t structure_id = mcseed_structure_id_from_name(version_id, placement_case->name);
        int saw_valid = 0;
        int saw_invalid = 0;
        size_t seed_index;
        if (structure_id < 0)
            continue;
        assert(mcseed_structure_gpu_config(version_id, structure_id, &gpu_config) == 1);
        if (placement_case->cubiomes_type == Abandoned_Camp) {
            assert(gpu_config.kind == MCSEED_GPU_PLACEMENT_FEATURE);
            assert(gpu_config.salt == 91231127 && gpu_config.region_size == 37);
            assert(gpu_config.chunk_range == 29);
        }
        tested_count++;
        for (seed_index = 0; seed_index < sizeof(SEEDS) / sizeof(SEEDS[0]); seed_index++) {
            int32_t region_z;
            for (region_z = -8; region_z <= 8; region_z++) {
                int32_t region_x;
                for (region_x = -8; region_x <= 8; region_x++) {
                    McSeedGpuPosition gpu_position;
                    Pos cubiomes_position;
                    int gpu_valid = mcseed_gpu_position_for_region(
                        &gpu_config,
                        SEEDS[seed_index],
                        region_x,
                        region_z,
                        &gpu_position
                    );
                    int cubiomes_valid = getStructurePos(
                        placement_case->cubiomes_type,
                        version->mc,
                        SEEDS[seed_index],
                        region_x,
                        region_z,
                        &cubiomes_position
                    );
                    assert(gpu_valid == cubiomes_valid);
                    assert(gpu_position.x == cubiomes_position.x);
                    assert(gpu_position.z == cubiomes_position.z);
                    if (gpu_valid) {
                        saw_valid = 1;
                    } else {
                        saw_invalid = 1;
                    }
                }
            }
        }
        assert(saw_valid);
        if (gpu_config.kind == MCSEED_GPU_PLACEMENT_OUTPOST ||
            gpu_config.kind == MCSEED_GPU_PLACEMENT_TREASURE ||
            placement_case->cubiomes_type == Bastion ||
            (placement_case->cubiomes_type == Fortress && version->mc <= MC_1_17) ||
            (gpu_config.flags & MCSEED_GPU_PLACEMENT_END_DISTANCE) != 0)
            assert(saw_invalid);
    }
    assert(tested_count == accelerated_count);
}

static void assert_fossil_and_camp_biomes(Generator *g)
{
    for (int seed = 0; seed < 3; seed++) {
        applySeed(g, DIM_NETHER, seed);
        for (int z = -5; z <= 5; ++z) {
            for (int x = -5; x <= 5; ++x) {
                Pos p;
                assert(getStructurePos(Nether_Fossil, g->mc, seed, x, z, &p));
                assert(p.x == x * 32 && p.z == z * 32);
                /* Reproduce the original MCSeed Finder adapter. */
                int biome = getBiomeAt(g, 4, x * 8 + 2, 33 >> 2, z * 8 + 2);
                assert(isViableStructurePos(Nether_Fossil, g, p.x, p.z, 0) ==
                       (biome == soul_sand_valley));
            }
        }
        if (g->mc < MC_26_3)
            continue;
        applySeed(g, DIM_OVERWORLD, seed);
        for (int z = -5; z <= 5; ++z) {
            for (int x = -5; x <= 5; ++x) {
                Pos p;
                StructureVariant sv;
                assert(getStructurePos(Abandoned_Camp, g->mc, seed, x, z, &p));
                assert(getVariant(&sv, Abandoned_Camp, g->mc, seed, p.x, p.z, -1));
                /* Rotate the far corner of the starting tent around its origin. */
                int width = sv.start == 3 || sv.start == 8 ? 6 : 8;
                int dx = width - 1, dz = 7;
                for (int turn = 0; turn < sv.rotation; ++turn) {
                    int t = dx;
                    dx = -dz;
                    dz = t;
                }
                int biome = getBiomeAt(g, 4, (2*p.x + dx) / 2 >> 2, 320 >> 2, (2*p.z + dz) / 2 >> 2);
                assert(isViableStructurePos(Abandoned_Camp, g, p.x, p.z, 0) ==
                       isViableFeatureBiome(g->mc, Abandoned_Camp, biome));
            }
        }
    }
}

static void assert_first_end_gateway_anchor_is_conservative(int32_t version_id)
{
    const McSeedVersion *version = mcseed_version_at(version_id);
    static const uint64_t SEEDS[] = {
        UINT64_C(0),
        UINT64_MAX,
        UINT64_C(1),
        UINT64_C(8),
        UINT64_C(282),
        UINT64_C(0x8000000000000000),
        UINT64_C(0x0123456789abcdef),
        UINT64_C(0xfedcba9876543210),
    };
    McSeedContext *context = mcseed_context_create_for_version(version_id);
    Generator generator;
    uint32_t margin = 0;
    size_t seed_index;
    assert(context != NULL);
    assert(mcseed_end_gateway_gpu_margin(version_id, &margin) == 1);
    assert(margin == MCSEED_END_GATEWAY_GPU_MARGIN);
    setupGenerator(&generator, version->mc, 0);

    for (seed_index = 0; seed_index < sizeof(SEEDS) / sizeof(SEEDS[0]); seed_index++) {
        Pos gateways[MCSEED_END_GATEWAY_COUNT];
        SurfaceNoise surface_noise;
        McSeedGpuPosition nominal;
        McSeedHit actual;
        Pos expected;
        int64_t dx;
        int64_t dz;

        applySeed(&generator, DIM_END, SEEDS[seed_index]);
        initSurfaceNoise(&surface_noise, DIM_END, SEEDS[seed_index], version->mc);
        getFixedEndGateways(version->mc, SEEDS[seed_index], gateways);
        expected = getLinkedGatewayPos(
            &generator.en,
            &surface_noise,
            SEEDS[seed_index],
            gateways[0]
        );

        mcseed_context_set_seed(context, SEEDS[seed_index]);
        assert(mcseed_first_end_gateway_exit(context, &actual) == 0);
        assert(actual.x == expected.x && actual.z == expected.z);
        nominal = mcseed_gpu_first_end_gateway_nominal(SEEDS[seed_index]);
        dx = (int64_t)actual.x - nominal.x;
        dz = (int64_t)actual.z - nominal.z;
        assert(dx * dx + dz * dz <= (int64_t)margin * margin);
    }

    mcseed_context_destroy(context);
}

static void assert_end_gateway_ray_and_empty_island_regressions(void)
{
    static const struct {
        uint64_t seed;
        Pos source;
        Pos chunk;
        Pos tentative;
        Pos linked;
        int final_chunk_empty;
    } CASES[] = {
        {UINT64_C(8), {29, 91}, {24, 76}, {389, 1220}, {392, 1225}, 0},
        {UINT64_C(282), {56, 77}, {47, 64}, {753, 1035}, {749, 1032}, 1},
    };
    size_t case_index;
    for (case_index = 0; case_index < sizeof(CASES) / sizeof(CASES[0]); case_index++) {
        const uint64_t seed = CASES[case_index].seed;
        EndNoise end_noise;
        SurfaceNoise surface_noise;
        Pos gateways[MCSEED_END_GATEWAY_COUNT];
        Pos tentative;
        Pos chunk;
        Pos linked;
        setEndSeed(&end_noise, MC_26_2, seed);
        initSurfaceNoise(&surface_noise, DIM_END, seed, MC_26_2);
        getFixedEndGateways(MC_26_2, seed, gateways);
        assert(gateways[0].x == CASES[case_index].source.x);
        assert(gateways[0].z == CASES[case_index].source.z);
        chunk = getLinkedGatewayChunk(
            &end_noise,
            &surface_noise,
            seed,
            gateways[0],
            &tentative
        );
        assert(chunk.x == CASES[case_index].chunk.x);
        assert(chunk.z == CASES[case_index].chunk.z);
        assert(tentative.x == CASES[case_index].tentative.x);
        assert(tentative.z == CASES[case_index].tentative.z);
        assert(isEndChunkEmpty(
            &end_noise,
            &surface_noise,
            seed,
            chunk.x,
            chunk.z
        ) == CASES[case_index].final_chunk_empty);
        linked = getLinkedGatewayPos(
            &end_noise,
            &surface_noise,
            seed,
            gateways[0]
        );
        assert(linked.x == CASES[case_index].linked.x);
        assert(linked.z == CASES[case_index].linked.z);
    }
}

static int test_within_radius(
    int32_t x,
    int32_t z,
    int32_t anchor_x,
    int32_t anchor_z,
    uint32_t radius
)
{
    int64_t dx = (int64_t)x - anchor_x;
    int64_t dz = (int64_t)z - anchor_z;
    uint64_t absolute_x = dx < 0 ? (uint64_t)(-dx) : (uint64_t)dx;
    uint64_t absolute_z = dz < 0 ? (uint64_t)(-dz) : (uint64_t)dz;
    uint64_t radius_squared = (uint64_t)radius * radius;
    if (absolute_x > radius || absolute_z > radius)
        return 0;
    return absolute_z * absolute_z <= radius_squared - absolute_x * absolute_x;
}

static uint64_t brute_force_strongholds(
    uint64_t seed,
    int32_t anchor_x,
    int32_t anchor_z,
    uint32_t radius,
    McSeedHit *hits
)
{
    Generator generator;
    StrongholdIter iterator;
    uint64_t found = 0;
    int index;
    const int mc = mcseed_version_at(mcseed_default_version_id())->mc;
    setupGenerator(&generator, mc, 0);
    applySeed(&generator, DIM_OVERWORLD, seed);
    initFirstStronghold(&iterator, mc, seed);
    for (index = 0; index < MCSEED_MAX_STRONGHOLDS; index++) {
        if (nextStronghold(&iterator, &generator) <= 0)
            break;
        if (!test_within_radius(
                iterator.pos.x,
                iterator.pos.z,
                anchor_x,
                anchor_z,
                radius
            ))
            continue;
        hits[found].x = iterator.pos.x;
        hits[found].z = iterator.pos.z;
        found++;
    }
    return found;
}

static void assert_pruned_stronghold_scan_matches_brute_force(int32_t stronghold_id)
{
    static const struct {
        int64_t seed;
        int32_t anchor_x;
        int32_t anchor_z;
        uint32_t radius;
    } CASES[] = {
        {0, 0, 0, 500},
        {0, -32, 0, 2000},
        {1, 2000, 0, 500},
        {-1, -1800, 800, 750},
        {INT64_C(0x0123456789abcdef), 0, 0, 3000},
        {-INT64_C(0x0123456789abcdef), 4800, -1600, 900},
    };
    McSeedContext *context = mcseed_context_create();
    size_t case_index;
    assert(context != NULL);
    for (case_index = 0; case_index < sizeof(CASES) / sizeof(CASES[0]); case_index++) {
        McSeedHit expected[MCSEED_MAX_STRONGHOLDS] = {{0}};
        McSeedHit actual[MCSEED_MAX_STRONGHOLDS] = {{0}};
        uint64_t expected_count = brute_force_strongholds(
            (uint64_t)CASES[case_index].seed,
            CASES[case_index].anchor_x,
            CASES[case_index].anchor_z,
            CASES[case_index].radius,
            expected
        );
        uint64_t actual_count = 0;
        int32_t limit_reached = 0;
        uint64_t hit_index;
        mcseed_context_set_seed(context, CASES[case_index].seed);
        assert(mcseed_find_structure(
            context,
            stronghold_id,
            CASES[case_index].anchor_x,
            CASES[case_index].anchor_z,
            CASES[case_index].radius,
            UINT64_MAX,
            actual,
            MCSEED_MAX_STRONGHOLDS,
            &actual_count,
            &limit_reached
        ) == 0);
        assert(limit_reached == 0);
        assert(actual_count == expected_count);
        for (hit_index = 0; hit_index < expected_count; hit_index++) {
            assert(actual[hit_index].x == expected[hit_index].x);
            assert(actual[hit_index].z == expected[hit_index].z);
        }
    }
    mcseed_context_destroy(context);
}

static void assert_village_centers_match_cubiomes_variant(const McSeedVersion *version)
{
    static const int BIOMES[MCJIGSAW_STYLE_COUNT] = {
        plains,
        desert,
        savanna,
        snowy_tundra,
        taiga,
    };
    const McJigsawData *data = mcjigsaw_village_data(version->name);
    McJigsawWorkspace *workspace = mcjigsaw_workspace_create();
    McJigsawPiece pieces[MCJIGSAW_PIECE_CAPACITY];
    int style;
    int sample;
    assert(data != NULL);
    assert(!strcmp(data->version, version->name));
    assert(data->connector_count == 1904 && data->element_count == 492);
    assert(data->pool_count == 63 && data->pool_entry_count == 649);
    /* The official snowy shepherd connector spelling changed in 26.4. */
    size_t i = 0;
    while (i < data->element_count && strcmp(data->elements[i].name,
            "village/snowy/houses/snowy_shepherds_house_1"))
        ++i;
    assert(i < data->element_count);
    const McJigsawConnectorData *door = data->connectors + data->elements[i].connector_offset;
    assert(!strcmp(door->name, version->mc >= MC_26_4 ? "building_entrance" : "buidling_entrance"));
    assert(workspace != NULL);

    for (style = 0; style < MCJIGSAW_STYLE_COUNT; style++) {
        for (sample = 0; sample < 8; sample++) {
            uint64_t seed = UINT64_C(0x9e3779b97f4a7c15) * (uint64_t)(sample + 1) +
                (uint64_t)style;
            int32_t x = (sample - 4) * 16;
            int32_t z = (style * 7 - sample * 3) * 16;
            StructureVariant variant;
            int32_t count;
            assert(getVariant(
                &variant,
                Village,
                version->mc,
                seed,
                x,
                z,
                BIOMES[style]
            ));
            count = mcjigsaw_generate(
                workspace,
                data,
                seed,
                x,
                z,
                style,
                flat_surface_height,
                NULL,
                pieces,
                MCJIGSAW_PIECE_CAPACITY
            );
            assert(count > 0);
            assert(pieces[0].rotation == variant.rotation);
            assert(pieces[0].box.min_x == x + variant.x);
            assert(pieces[0].box.min_z == z + variant.z);
            assert(pieces[0].box.max_x - pieces[0].box.min_x + 1 == variant.sx);
            assert(pieces[0].box.max_y - pieces[0].box.min_y + 1 == variant.sy);
            assert(pieces[0].box.max_z - pieces[0].box.min_z + 1 == variant.sz);
            assert((strstr(pieces[0].name, "/zombie/") != NULL) == variant.abandoned);
        }
    }
    mcjigsaw_workspace_destroy(workspace);
}

static void assert_village_provider(McSeedContext *context, int32_t version_id)
{
    const McSeedVersion *version = mcseed_version_at(version_id);
    const int32_t village = mcseed_structure_id_from_name(version_id, "village");
    const int jigsaw = version->mc >= MC_1_14;
    const char *selector = "blacksmith";
    McSeedHit parent, spawn;
    McSeedPieceHit smith, exact;
    uint64_t found;
    int32_t limited, biome;

    assert(village > 0);
    assert((mcjigsaw_village_data(version->name) != NULL) == jigsaw);
    assert(mcseed_piece_selector_valid(version_id, village, selector));
    assert(mcseed_piece_selector_valid(version_id, village, "village/blacksmith") == !jigsaw);
    assert(mcseed_piece_selector_valid(version_id, village,
        "village/plains/houses/plains_weaponsmith_1") == jigsaw);
    assert(!mcseed_piece_selector_valid(version_id, village, "village/missing"));

    mcseed_context_set_seed(context, 0);
    assert(mcseed_spawn(context, &spawn, &biome) == 0);
    assert(mcseed_find_structure_pieces(context, village, &selector, 1,
        spawn.x, spawn.z, 1024, 1, &smith, 1, &found, &limited) == 0);
    assert(found == 1 && limited);
    assert((strcmp(smith.name, "village/blacksmith") == 0) == !jigsaw);
    assert(mcseed_find_structure(context, village, smith.parent_x, smith.parent_z,
        0, UINT64_MAX, &parent, 1, &found, &limited) == 0);
    assert(found == 1 && !limited && parent.x == smith.parent_x && parent.z == smith.parent_z);
    assert(mcseed_find_structure_pieces(context, village, &smith.name, 1,
        parent.x, parent.z, 0, 1, &exact, 1, &found, &limited) == 0);
    assert(found == 1 && exact.x == smith.x && exact.y == smith.y && exact.z == smith.z);

    if (version->mc < MC_1_10) {
        selector = "well";
        mcseed_context_set_seed(context, 115);
        assert(mcseed_find_structure_pieces(context, village, &selector, 1,
            -320, -512, 0, UINT64_MAX, &exact, 1, &found, &limited) == 0);
        assert(found == 1 && exact.x == -318 && exact.z == -510);
        mcseed_context_set_seed(context, 24);
        assert(mcseed_find_structure(context, village, -144, 144,
            0, UINT64_MAX, NULL, 0, &found, &limited) == 0);
        assert(found == 0);
    } else if (!jigsaw) {
        selector = "zombie";
        mcseed_context_set_seed(context, 42);
        assert(mcseed_find_structure_pieces(context, village, &selector, 1,
            688, -336, 0, UINT64_MAX, NULL, 0, &found, &limited) == 0);
        assert(found == 29 && !limited);
    }
}

static void assert_layer_spawn_bounds(McSeedContext *context, int32_t version_id)
{
    uint32_t refinement, origin;
    assert(mcseed_spawn_refinement_radius(version_id, &refinement) == 1 && refinement == 380);
    assert(mcseed_spawn_origin_radius(version_id, &origin) == 1 && origin == 742);
    for (uint64_t i = 0; i < 1024; i++) {
        McSeedHit estimate, spawn, supplied;
        int32_t biome, supplied_biome;
        uint64_t seed = i * UINT64_C(0x9e3779b97f4a7c15);
        mcseed_context_set_seed(context, seed);
        assert(mcseed_estimated_spawn(context, &estimate) == 0);
        assert(mcseed_spawn(context, &spawn, &biome) == 0);
        McSeedGpuPosition p = {spawn.x, spawn.z};
        assert(mcseed_gpu_within_radius(p, estimate.x, estimate.z, refinement));
        assert(mcseed_gpu_within_radius(p, 0, 0, origin));
        mcseed_context_set_seed(context, seed);
        assert(mcseed_spawn_from_estimate(context, estimate.x, estimate.z,
            &supplied, &supplied_biome) == 0);
        assert(supplied.x == spawn.x && supplied.z == spawn.z &&
            supplied.y == spawn.y && supplied_biome == biome);
    }
}

static void assert_version_worldgen(int32_t version_id)
{
    const McSeedVersion *version = mcseed_version_at(version_id);
    McSeedContext *context = mcseed_context_create_for_version(version_id);
    McSeedGpuSpawnConfig spawn_config;
    McSeedGpuStructureConfig config;
    McSeedHit spawn, hit;
    McSeedPieceHit portal, room;
    Generator generator;
    int32_t biome, limited;
    uint64_t found;
    uint32_t radius;
    const char *selector = "portal_room";
    const int32_t stronghold = mcseed_structure_id_from_name(version_id, "stronghold");

    assert(context && version && stronghold > 0);
    assert(mcseed_version_id_from_name(version->name) == version_id);
    assert(mcseed_spawn_search_config(version_id, &spawn_config) == (version->mc >= MC_1_18));
    assert(spawn_config.algorithm == (uint32_t)version->gpu_spawn_algorithm);
    assert(mcseed_spawn_refinement_radius(version_id, &radius) == (version->mc >= MC_1_13));
    assert(mcseed_spawn_origin_radius(version_id, &radius) == (version->mc >= MC_1_13));
    assert(mcseed_structure_gpu_config(version_id, stronghold, &config) == version->gpu_stronghold);
    assert(mcseed_end_gateway_gpu_margin(version_id, &radius) == version->gpu_end_gateway);
    assert((mcseed_structure_id_from_name(version_id, "nether_fossil") > 0) ==
           (version->mc >= MC_1_16_1));
    assert((mcseed_structure_id_from_name(version_id, "minecraft:ocean_monument") > 0) ==
           (version->mc >= MC_1_8));
    if (version->mc >= MC_26_2) {
        assert_climate_witnesses(version_id);
        assert_village_centers_match_cubiomes_variant(version);
        const int *limits = getBiomeParaLimits(version->mc, sulfur_caves);
        assert(limits && limits[4] == -1900 && limits[5] == 5500);
        assert(limits[6] == 4500 && limits[11] == -8500);
    }
    assert_village_provider(context, version_id);
    setupGenerator(&generator, version->mc, 0);
    if (generator.mc >= MC_1_16_1)
        assert_fossil_and_camp_biomes(&generator);
    for (int seed = -1; seed <= 1; seed++) {
        mcseed_context_set_seed(context, seed);
        applySeed(&generator, DIM_OVERWORLD, seed);
        Pos estimate = estimateSpawn(&generator, NULL);
        assert(mcseed_estimated_spawn(context, &hit) == 0);
        assert(hit.x == estimate.x && hit.z == estimate.z);
        Pos expected = getSpawn(&generator);
        assert(mcseed_spawn(context, &spawn, &biome) == 0);
        assert(spawn.x == expected.x && spawn.z == expected.z);
        assert(spawn.y >= version->y_min && spawn.y <= version->y_max);
        assert(biome == getBiomeAt(&generator, 1, spawn.x, spawn.y, spawn.z));
        assert(mcseed_biome_name_from_id(version_id, biome));
        int target = getBiomeAt(&generator, 4, spawn.x >> 2, spawn.y >> 2, spawn.z >> 2);
        assert(mcseed_find_biomes(context, DIM_OVERWORLD, &target, 1, spawn.x, spawn.z,
            0, spawn.y, spawn.y, 1, &hit, 1, &found, &limited) == 0);
        assert(found == 1 && hit.id == target && hit.y == spawn.y);
    }
    if (!version->end_gateway)
        assert(mcseed_first_end_gateway_exit(context, &hit) < 0);
    if (version->mc < MC_1_13)
        assert(mcseed_spawn_from_estimate(context, 0, 0, &spawn, &biome) < 0);
    else if (version->mc <= MC_1_17)
        assert_layer_spawn_bounds(context, version_id);

    mcseed_context_set_seed(context, 0);
    assert(mcseed_nearest_stronghold_portal(context, 0, 0, &portal) == 0);
    assert(portal.eye_mask >= 0 && portal.eye_mask <= 0xfff);
    if (version->mc > MC_1_19_2) {
        /* Compare the shared ring positions with an independent Cubiomes
         * walk, including the indices warmed by the nearest-portal query. */
        StrongholdIter it;
        /* Exercise every ring on the last double-octave generator.
         * Shifted runs can cross cell edges in either direction. */
        McSeedHit ring[MCSEED_MAX_STRONGHOLDS];
        int count = version->mc == MC_26_2 ? version->stronghold_count : 3;
        applySeed(&generator, DIM_OVERWORLD, 0);
        initFirstStronghold(&it, version->mc, 0);
        assert(mcseed_find_structure(context, stronghold, 0, 0, 30000, count,
            ring, count, &found, &limited) == 0);
        assert(found == (uint64_t)count && limited);
        for (int i = 0; i < count; ++i) {
            assert(nextStronghold(&it, &generator) > 0);
            assert(ring[i].x == it.pos.x && ring[i].z == it.pos.z);
        }
    }
    assert(mcseed_find_structure_pieces(context, stronghold, &selector, 1,
        portal.parent_x, portal.parent_z, 0, 1, &room, 1, &found, &limited) == 0);
    assert(found == 1 && room.eye_mask == portal.eye_mask);
    assert(room.x == portal.x && room.z == portal.z);
    if (version->mc < MC_1_18) {
        assert(mcseed_find_structure(context, stronghold, 0, 0, 30000, UINT64_MAX,
            NULL, 0, &found, &limited) == 0);
        assert(found == (uint64_t)version->stronghold_count);
        static const char *const families[] = {"fortress", "village", "desert_pyramid", "mineshaft"};
        for (size_t i = 0; i < sizeof(families) / sizeof(*families); i++) {
            int id = mcseed_structure_id_from_name(version_id, families[i]);
            assert(id > 0);
            assert(mcseed_find_structure(context, id, 0, 0, 8192, 1,
                &hit, 1, &found, &limited) == 0);
            assert(found == 1 && hit.id == id);
        }
    }
    mcseed_context_destroy(context);
}

int main(void)
{
    const int32_t version_id = mcseed_default_version_id();
    McSeedContext *context;
    McSeedContext *direct_spawn_context;
    McSeedHit spawn;
    McSeedHit hits[8];
    McSeedPieceHit piece_hits[8];
    int32_t biome_id;
    int32_t forest_id;
    int32_t village_id;
    int32_t shipwreck_id;
    int32_t stronghold_id;
    int32_t treasure_id;
    int32_t fossil_id;
    int32_t limit_reached;
    uint64_t found;
    uint32_t spawn_refinement_radius;
    uint32_t spawn_origin_radius;

#define CHECK_TREE(tree) assert_tree_indices(tree##_nodes, \
    sizeof(tree##_nodes) / sizeof(*tree##_nodes), sizeof(tree##_param) / sizeof(*tree##_param), \
    tree##_steps, sizeof(tree##_steps) / sizeof(*tree##_steps), tree##_order)
    CHECK_TREE(btree262);
    CHECK_TREE(btree263);
    CHECK_TREE(btree264);
#undef CHECK_TREE
    assert(mcseed_version_count() == 15);
    assert(strcmp(mcseed_version_at(version_id)->name, "26.4.1") == 0);
    int32_t early = mcseed_version_id_from_name("1.20.1");
    int32_t late = mcseed_version_id_from_name("1.20.6");
    assert(early != late);
    assert(mcseed_version_at(early)->mc == MC_1_20_6);
    assert(mcseed_version_at(late)->mc == MC_1_20_6);
    assert(!mcjigsaw_village_data("unknown"));
    assert(mcseed_context_create_for_version(-1) == NULL);
    assert(mcseed_version_at(mcseed_version_count()) == NULL);
    assert(mcseed_version_id_from_name("missing") < 0);
    for (int32_t id = 0; id < mcseed_version_count(); id++) {
        assert_version_worldgen(id);
        assert_gpu_placements_match_cubiomes(id);
        if (mcseed_version_at(id)->end_gateway)
            assert_first_end_gateway_anchor_is_conservative(id);
    }
    assert_end_gateway_ray_and_empty_island_regressions();
    assert(mcseed_biome_count(version_id) > 50);
    assert(mcseed_structure_count(version_id) == 23);
    assert(mcseed_piece_count(version_id) > 500);
    assert(mcseed_biome_id_from_name(version_id, "sulfur_caves") >= 0);
    forest_id = mcseed_biome_id_from_name(version_id, "forest");
    village_id = mcseed_structure_id_from_name(version_id, "village");
    shipwreck_id = mcseed_structure_id_from_name(version_id, "shipwreck");
    stronghold_id = mcseed_structure_id_from_name(version_id, "stronghold");
    treasure_id = mcseed_structure_id_from_name(version_id, "buried_treasure");
    fossil_id = mcseed_structure_id_from_name(version_id, "nether_fossil");
    assert(forest_id >= 0);
    assert(village_id >= 0);
    assert(shipwreck_id >= 0);
    assert(stronghold_id >= 0);
    assert(treasure_id >= 0);
    assert(fossil_id >= 0);
    assert_pruned_stronghold_scan_matches_brute_force(stronghold_id);
    assert(mcseed_piece_selector_valid(version_id, village_id, "blacksmith"));
    assert(mcseed_piece_selector_valid(version_id, village_id, "village/plains/houses/plains_weaponsmith_1"));
    assert(mcseed_piece_selector_valid(version_id, shipwreck_id, "full"));
    assert(mcseed_piece_selector_valid(version_id, treasure_id, "buried_treasure/chest"));

    context = mcseed_context_create();
    assert(context != NULL);
    mcseed_context_set_seed(context, 0);

    {
        McSeedHit estimated;
        McSeedHit reference_estimated;
        McSeedHit direct_spawn;
        McSeedHit supplied_spawn;
        int32_t direct_biome_id;
        int32_t supplied_biome_id;
        int64_t dx;
        int64_t dz;
        assert(mcseed_estimated_spawn_reference(context, &reference_estimated) == 0);
        assert(mcseed_estimated_spawn(context, &estimated) == 0);
        assert(estimated.x == reference_estimated.x &&
            estimated.z == reference_estimated.z);
        assert(mcseed_spawn_refinement_radius(version_id, &spawn_refinement_radius) == 1);
        assert(spawn_refinement_radius == 125);
        assert(mcseed_spawn_origin_radius(version_id, &spawn_origin_radius) == 1);
        assert(spawn_origin_radius == 2697);
        assert(mcseed_spawn(context, &spawn, &biome_id) == 0);
        dx = (int64_t)spawn.x - estimated.x;
        dz = (int64_t)spawn.z - estimated.z;
        assert(dx * dx + dz * dz <=
            (int64_t)spawn_refinement_radius * spawn_refinement_radius);

        direct_spawn_context = mcseed_context_create();
        assert(direct_spawn_context != NULL);
        mcseed_context_set_seed(direct_spawn_context, 0);
        assert(mcseed_spawn(
            direct_spawn_context,
            &direct_spawn,
            &direct_biome_id
        ) == 0);
        assert(direct_spawn.x == spawn.x && direct_spawn.y == spawn.y &&
            direct_spawn.z == spawn.z && direct_biome_id == biome_id);
        mcseed_context_set_seed(direct_spawn_context, 0);
        assert(mcseed_spawn_from_estimate(
            direct_spawn_context,
            estimated.x,
            estimated.z,
            &supplied_spawn,
            &supplied_biome_id
        ) == 0);
        assert(supplied_spawn.x == spawn.x && supplied_spawn.y == spawn.y &&
            supplied_spawn.z == spawn.z && supplied_biome_id == biome_id);
        mcseed_context_destroy(direct_spawn_context);
    }

    assert(spawn.x == -32 && spawn.y == 65 && spawn.z == 0);
    assert(biome_id == forest_id);

    {
        McSeedGpuStructureConfig config;
        McSeedGpuPredicate predicate = {0, 1, 1024, MCSEED_GPU_ANCHOR_SPAWN, 0, 0, 1};
        McSeedGpuCandidate candidate = {0, spawn.x, spawn.z};
        uint8_t placement_match = 0;
        assert(mcseed_structure_gpu_config(version_id, village_id, &config) == 1);
        mcseed_gpu_reference_filter(
            &candidate, 1, &config, 1, &predicate, 1, &placement_match
        );
        assert(placement_match == 1);

        {
            McSeedGpuPairPredicate pair = {0, 1, 0, 1, 1024, 1024, 2697, 0};
            placement_match = 0;
            mcseed_gpu_reference_pair_filter(
                &candidate, 1, &config, 1, &pair, 1, &placement_match
            );
            assert(placement_match == 1);
        }
    }

    assert(mcseed_find_biomes(
        context, 0, &forest_id, 1, spawn.x, spawn.z, 64, 64, 64,
        1, hits, 8, &found, &limit_reached
    ) == 0);
    assert(found == 1 && limit_reached == 1);

    assert(mcseed_find_structure(
        context, village_id, spawn.x, spawn.z, 1024,
        1, hits, 8, &found, &limit_reached
    ) == 0);
    assert(found == 1);
    assert(hits[0].x == 272 && hits[0].z == 944);

    {
        McSeedPieceHit portal;
        assert(mcseed_nearest_stronghold_portal(
            context, spawn.x, spawn.z, &portal
        ) == 0);
        assert(strcmp(portal.name, "stronghold/portal_room") == 0);
        assert(portal.parent_x == -204 && portal.parent_z == -1692);
        assert(portal.x == -196 && portal.y == INT32_MIN && portal.z == -1728);
        assert(portal.eye_mask == 0);
    }

    {
        const char *selectors[] = {"blacksmith"};
        assert(mcseed_find_structure_pieces(
            context, village_id, selectors, 1, spawn.x, spawn.z, 1024,
            1, piece_hits, 8, &found, &limit_reached
        ) == 0);
        assert(found == 1 && limit_reached == 1);
        assert(strcmp(piece_hits[0].name, "village/plains/houses/plains_weaponsmith_1") == 0);
        assert(piece_hits[0].parent_x == 272 && piece_hits[0].parent_z == 944);
        assert(piece_hits[0].x == 267 && piece_hits[0].y == 71 && piece_hits[0].z == 960);
    }
    {
        const char *selectors[] = {"house"};
        assert(mcseed_find_structure_pieces(
            context, village_id, selectors, 1, spawn.x, spawn.z, 1024,
            100, piece_hits, 8, &found, &limit_reached
        ) == 0);
        assert(found == 32 && limit_reached == 0);
        assert(strcmp(piece_hits[0].name, "village/plains/houses/plains_cartographer_1") == 0);
    }
    {
        const char *selectors[] = {"town_center"};
        assert(mcseed_find_structure_pieces(
            context, village_id, selectors, 1, spawn.x, spawn.z, 1024,
            10, piece_hits, 8, &found, &limit_reached
        ) == 0);
        assert(found == 2 && limit_reached == 0);
        assert(strcmp(piece_hits[0].name, "village/plains/town_centers/plains_meeting_point_3") == 0);
    }
    {
        const char *selectors[] = {"full"};
        assert(mcseed_find_structure_pieces(
            context, shipwreck_id, selectors, 1, spawn.x, spawn.z, 4096,
            1, piece_hits, 8, &found, &limit_reached
        ) == 0);
        assert(found == 1 && limit_reached == 1);
        assert(strcmp(piece_hits[0].name, "shipwreck/rightsideup_full_degraded") == 0);
        assert(piece_hits[0].x == -2160 && piece_hits[0].y == INT32_MIN && piece_hits[0].z == -3376);
    }
    {
        const char *selectors[] = {"shipwreck/upsidedown_backhalf_degraded"};
        assert(mcseed_find_structure_pieces(
            context, shipwreck_id, selectors, 1, spawn.x, spawn.z, 4096,
            1, piece_hits, 8, &found, &limit_reached
        ) == 0);
        assert(found == 1 && limit_reached == 1);
        assert(strcmp(piece_hits[0].name, "shipwreck/upsidedown_backhalf_degraded") == 0);
        assert(piece_hits[0].parent_x == -1360 && piece_hits[0].parent_z == -3328);
        assert(piece_hits[0].x == -1352 && piece_hits[0].z == -3298);
    }
    {
        const char *selectors[] = {"buried_treasure/chest"};
        assert(mcseed_find_structure_pieces(
            context, treasure_id, selectors, 1, spawn.x, spawn.z, 4096,
            1, piece_hits, 8, &found, &limit_reached
        ) == 0);
        assert(found == 1 && limit_reached == 1);
        assert(strcmp(piece_hits[0].name, "buried_treasure/chest") == 0);
        assert(piece_hits[0].x == -1383 && piece_hits[0].z == -3415);
    }

    assert(mcseed_find_structure(
        context, fossil_id, -4, 0, 512,
        1, hits, 8, &found, &limit_reached
    ) == 0);
    assert(found == 1);
    assert(hits[0].x == -32 && hits[0].z == -480);

    mcseed_context_destroy(context);
    puts("native ASan/UBSan smoke test passed");
    return 0;
}
