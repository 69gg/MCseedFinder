#include "abi.h"
#include "../version.h"

#include <math.h>
#include "biomenoise.h"
#include "tables/btree18.h"
#include "tables/btree192.h"
#include "tables/btree19.h"
#include "tables/btree20.h"
#include "tables/btree21wd.h"
#include "tables/btree215.h"
#include "tables/btree262.h"

/* Keep the generator cutovers identical to climateToBiome, including the
 * 1.20.1 registry entry which uses the 1.20.6 generator. */
#define TREE(name) (BiomeTree){name##_steps, &name##_param[0][0], name##_nodes, \
    name##_order, sizeof(name##_nodes) / sizeof(uint64_t)}
static BiomeTree biome_tree(int mc)
{
    if (mc >= MC_26_2) return TREE(btree262);
    if (mc >= MC_1_21_5) return TREE(btree215);
    if (mc >= MC_1_21_4) return TREE(btree21wd);
    if (mc >= MC_1_20_6) return TREE(btree20);
    if (mc >= MC_1_19_4) return TREE(btree19);
    if (mc >= MC_1_19_2) return TREE(btree192);
    return TREE(btree18);
}
#undef TREE

static const int axes[] = {
    NP_TEMPERATURE, NP_HUMIDITY, NP_CONTINENTALNESS, NP_EROSION, NP_WEIRDNESS
};

static const int32_t *interval(const BiomeTree *tree, uint64_t node, int axis)
{
    return tree->param + 2 * ((node >> (8 * axis)) & 255);
}

static int surface_plane(const int32_t *depth)
{
    return depth[0] == depth[1] && (depth[0] == 0 || depth[0] == 10000);
}

/* Include float conversion and integer quantization in the absolute bound. */
static double noise_limit(const McSeedGpuSpawnConfig *config, int axis)
{
    const McSeedGpuSpawnNoise *noise = config->noises + 1 + axis;
    double sum = 0;
    for (unsigned i = 0; i < noise->octave_a_count + noise->octave_b_count; ++i)
        sum += fabs(config->perlins[noise->octave_a_offset + i].amplitude);
    return ceil(10000 * MCSEED_GPU_CLIMATE_BOUND * fabs(noise->amplitude) * sum) + 2;
}

static double square(double x)
{
    return x * x;
}

/* At both depth planes the surface leaves cover the whole horizontal box
 * (tests/cpu_optimizations.rs). Projecting onto it gives a real competitor.
 * An underground leaf can beat it outside its own box. Bound its advantage
 * in squared distance, then spend that allowance on each axis separately. */
static double depth_advantage(const int32_t *d, int y_min)
{
    if (surface_plane(d))
        return 0;
    if (d[0] < 0)
        return INFINITY;
    if (d[1] <= 10000)
        return square(5000);
    /* Deep dark extends past the upper plane. Above it the advantage
     * increases monotonically. In initBiomeNoise the continentalness and
     * erosion splines have zero tangents. The ridge splines have values
     * <= 1.5, nonnegative left slopes and peaksAndValleys <= 1.000001.
     * Their cubic control points (v +/- slope * span / 3) stay below
     * 1.9. Allow 2 including the 0.015 offset and float rounding. */
    double top = ceil(10000 * (1 - floor(y_min / 4.0) / 32 - 83.0 / 160 + 2)) + 2;
    return fmax(square(5000), square(top - 10000) - square(fmax(0, top - d[1])));
}

int32_t mcseed_gpu_biome_bounds(int32_t version_id, const int32_t *biome_ids,
    size_t biome_count, McSeedGpuBiomeBounds *out)
{
    const McSeedVersion *version = mcseed_version_at(version_id);
    McSeedGpuSpawnConfig config;
    if (!version || version->mc < MC_1_18 || !out || !biome_ids || !biome_count ||
        mcseed_gpu_spawn_config(version_id, &config) != 1)
        return 0;
    uint8_t targets[256] = {0};
    for (size_t i = 0; i < biome_count; ++i) {
        if ((unsigned)biome_ids[i] >= sizeof(targets))
            return 0;
        targets[biome_ids[i]] = 1;
    }
    BiomeTree tree = biome_tree(version->mc);
    McSeedGpuBiomeBounds surface;
    for (int j = 0; j < MCSEED_GPU_BIOME_AXES; ++j) {
        surface.min_p[j] = out->min_p[j] = INT32_MAX;
        surface.max_p[j] = out->max_p[j] = INT32_MIN;
    }
    for (unsigned i = 0; i < tree.len; ++i) {
        uint64_t node = tree.nodes[i];
        if (node >> 56 != 255 || !surface_plane(interval(&tree, node, NP_DEPTH)))
            continue;
        for (int j = 0; j < MCSEED_GPU_BIOME_AXES; ++j) {
            const int32_t *p = interval(&tree, node, axes[j]);
            if (p[0] < surface.min_p[j]) surface.min_p[j] = p[0];
            if (p[1] > surface.max_p[j]) surface.max_p[j] = p[1];
        }
    }
    for (unsigned i = 0; i < tree.len; ++i) {
        uint64_t node = tree.nodes[i];
        if (node >> 56 != 255 || !targets[(node >> 48) & 255])
            continue;
        double slack = depth_advantage(interval(&tree, node, NP_DEPTH), version->y_min);
        if (!isfinite(slack))
            return 0;
        double credit[MCSEED_GPU_BIOME_AXES] = {0};
        for (int j = 0; j < MCSEED_GPU_BIOME_AXES; ++j) {
            const int32_t *p = interval(&tree, node, axes[j]);
            if (p[0] >= surface.min_p[j] && p[1] <= surface.max_p[j])
                continue;
            /* Sulfur caves protrude in weirdness. The difference of
             * squared distances is largest at an extreme noise value. */
            double m = noise_limit(&config, j);
            credit[j] = fmax(0, fmax(
                square(m + surface.min_p[j]) - square(m + p[0]),
                square(m - surface.max_p[j]) - square(m - p[1])));
            slack += credit[j];
        }
        for (int j = 0; j < MCSEED_GPU_BIOME_AXES; ++j) {
            const int32_t *p = interval(&tree, node, axes[j]);
            int32_t margin = (int32_t)ceil(sqrt(slack - credit[j]));
            /* At a shared outer edge the nearest leaf can win arbitrarily
             * far away. Keep equality, plus two quantization units. */
            int32_t lo = p[0] - margin <= surface.min_p[j] ? INT32_MIN : p[0] - margin - 2;
            int32_t hi = p[1] + margin >= surface.max_p[j] ? INT32_MAX : p[1] + margin + 2;
            if (lo < out->min_p[j]) out->min_p[j] = lo;
            if (hi > out->max_p[j]) out->max_p[j] = hi;
        }
    }
    if (out->min_p[0] > out->max_p[0])
        return 0;
    for (int j = 0; j < MCSEED_GPU_BIOME_AXES; ++j)
        if (out->min_p[j] != INT32_MIN || out->max_p[j] != INT32_MAX)
            return 1;
    return 0;
}
