#include "abi.h"
#include "../version.h"

#include <math.h>
#include <string.h>
#include "biomenoise.h"
#include "tables/btree18.h"
#include "tables/btree192.h"
#include "tables/btree19.h"
#include "tables/btree20.h"
#include "tables/btree21wd.h"
#include "tables/btree215.h"
#include "tables/btree262.h"
#include "tables/btree263.h"
#include "tables/btree264.h"

/* Keep the generator cutovers identical to climateToBiome, including the
 * 1.20.1 registry entry which uses the 1.20.6 generator. */
#define TREE(name) (BiomeTree){name##_steps, &name##_param[0][0], name##_nodes, \
    name##_order, sizeof(name##_nodes) / sizeof(uint64_t), mc}
static BiomeTree biome_tree(int mc)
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

static double amplitude_sum(const McSeedGpuSpawnConfig *config, int index)
{
    const McSeedGpuSpawnNoise *noise = config->noises + index;
    double sum = 0;
    for (unsigned i = 0; i < noise->octave_a_count + noise->octave_b_count; ++i)
        sum += fabs(config->perlins[noise->octave_a_offset + i].amplitude);
    return fabs(noise->amplitude) * sum;
}

/* Device samples are double. Bound the change of each input coordinate
 * from the float shift, then the noise at that shifted position. A Perlin
 * derivative is bounded by 1 + max(fade') * 4 = 8.5 per axis. Include
 * both axes, both octave stacks and the final quantization. */
static int rounding_margin(const McSeedGpuSpawnConfig *config, int index, int mc)
{
    if (mc < MC_26_3)
        return 2;
    double shift = 4 * MCSEED_STACK_ROUNDING * amplitude_sum(config, 0);
    const McSeedGpuSpawnNoise *noise = config->noises + index;
    double error = 0;
    for (unsigned i = 0; i < noise->octave_a_count + noise->octave_b_count; ++i) {
        const McSeedGpuSpawnPerlin *p = config->perlins + noise->octave_a_offset + i;
        double frequency = p->lacunarity * (p->half ? 337.0 / 331.0 : 1);
        error += fabs(p->amplitude) * (MCSEED_STACK_ROUNDING + 2 * 8.5 * shift * frequency);
    }
    return 2 + (int)ceil(10000 * fabs(noise->amplitude) * error);
}

static double square(double x)
{
    return x * x;
}

/* At both depth planes the surface leaves cover the whole horizontal box
 * (tests/cpu_optimizations.rs). Projecting onto it gives a real competitor.
 * An underground leaf can beat it outside its own box. Bound its advantage
 * in squared distance, then spend that allowance on each axis separately. */
static double depth_advantage(const int32_t *d, int y_min, int exclusive)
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
    return fmax(square(5000), square(top - 10000 + exclusive) - square(fmax(0, top - d[1])));
}

/* The fourth level is a ridge spline nested inside another ridge spline.
 * Reject unfamiliar layouts instead of truncating a branch on the GPU. */
static int export_spline(const SplineStack *stack, const Spline *sp, int level,
    McSeedGpuTerrain *out)
{
    static const int types[] = {SP_CONTINENTALNESS, SP_EROSION, SP_RIDGES, SP_RIDGES};
    if (level >= (int)(sizeof(types)/sizeof(*types)) || sp->typ != types[level] ||
        sp->len < 2 || sp->len > (int)(sizeof(out->nodes[0].knots)/sizeof(McSeedGpuSplineKnot)))
        return 0;
    McSeedGpuSpline *dst = &out->nodes[sp - stack->stack];
    dst->count = sp->len;
    for (int i = 0; i < sp->len; ++i) {
        if ((i && sp->loc[i] <= sp->loc[i-1]) || (level < 2 && sp->der[i] != 0))
            return 0;
        McSeedGpuSplineKnot *k = &dst->knots[i];
        k->location = sp->loc[i];
        k->slope = sp->der[i];
        const Spline *child = sp->val[i];
        if (child->len == 1) {
            k->child = -1;
            k->value = ((const FixSpline *)child)->val;
        } else {
            if (!export_spline(stack, child, level+1, out))
                return 0;
            k->child = (int32_t)(child - stack->stack);
        }
    }
    return 1;
}

int32_t mcseed_gpu_cave_terrain(int32_t version_id, McSeedGpuTerrain *out)
{
    const McSeedVersion *version = mcseed_version_at(version_id);
    if (!out || !version || version->mc < MC_1_18 || version->mc > MC_26_4)
        return 0;
    BiomeNoise bn;
    initBiomeNoise(&bn, version->mc);
    memset(out, 0, sizeof(*out));
    return bn.sp == bn.ss.stack && bn.ss.len <= (int)(sizeof(out->nodes)/sizeof(*out->nodes))
        && export_spline(&bn.ss, bn.sp, 0, out);
}

static int32_t biome_bounds(int32_t version_id, const int32_t *biome_ids,
    size_t biome_count, McSeedGpuBiomeBounds *out, McSeedGpuCaveConfig *cave, uint32_t radius)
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
    int exclusive = tree.mc >= MC_26_4;
    int rounding[MCSEED_GPU_BIOME_AXES];
    McSeedGpuBiomeBounds surface;
    for (int j = 0; j < MCSEED_GPU_BIOME_AXES; ++j) {
        rounding[j] = rounding_margin(&config, 1+j, tree.mc);
        surface.min_p[j] = out->min_p[j] = INT32_MAX;
        surface.max_p[j] = out->max_p[j] = INT32_MIN;
    }
    unsigned count = 0;
    int caves_only = cave != NULL;
    for (unsigned i = 0; i < tree.len; ++i) {
        uint64_t node = tree.nodes[i];
        if (node >> 56 != 255 || !surface_plane(interval(&tree, node, NP_DEPTH)))
            continue;
        for (int j = 0; j < MCSEED_GPU_BIOME_AXES; ++j) {
            const int32_t *p = interval(&tree, node, axes[j]);
            if (p[0] < surface.min_p[j]) surface.min_p[j] = p[0];
            if (p[1] - exclusive > surface.max_p[j]) surface.max_p[j] = p[1] - exclusive;
        }
    }
    for (unsigned i = 0; i < tree.len; ++i) {
        uint64_t node = tree.nodes[i];
        if (node >> 56 != 255 || !targets[(node >> 48) & 255])
            continue;
        const int32_t *depth = interval(&tree, node, NP_DEPTH);
        double slack = depth_advantage(depth, version->y_min, exclusive);
        if (!isfinite(slack))
            return 0;
        if (surface_plane(depth) || count == MCSEED_GPU_CAVE_LEAVES)
            caves_only = 0;
        if (caves_only) {
            McSeedGpuCaveLeaf *leaf = cave->leaves + count++;
            leaf->depth_min = depth[0];
            leaf->depth_max = depth[1] - exclusive;
            for (int j = 0; j < MCSEED_GPU_BIOME_AXES; ++j) {
                const int32_t *p = interval(&tree, node, axes[j]);
                leaf->horizontal.min_p[j] = p[0];
                leaf->horizontal.max_p[j] = p[1] - exclusive;
                if (p[0] > p[1] - exclusive)
                    caves_only = 0;
            }
        }
        double credit[MCSEED_GPU_BIOME_AXES] = {0};
        for (int j = 0; j < MCSEED_GPU_BIOME_AXES; ++j) {
            const int32_t *p = interval(&tree, node, axes[j]);
            int upper = p[1] - exclusive;
            if (p[0] >= surface.min_p[j] && upper <= surface.max_p[j])
                continue;
            /* Sulfur and ice caves protrude at opposite ends of weirdness. The difference of
             * squared distances is largest at an extreme noise value. */
            double m = ceil(10000 * MCSEED_GPU_CLIMATE_BOUND * amplitude_sum(&config, 1+j)) + 2;
            credit[j] = fmax(0, fmax(
                square(m + surface.min_p[j]) - square(m + p[0]),
                square(m - surface.max_p[j]) - square(m - upper)));
            slack += credit[j];
        }
        for (int j = 0; j < MCSEED_GPU_BIOME_AXES; ++j) {
            const int32_t *p = interval(&tree, node, axes[j]);
            int32_t margin = (int32_t)ceil(sqrt(slack - credit[j]));
            /* At a shared outer edge the nearest leaf can win arbitrarily
             * far away. Keep equality and include the device error. */
            int32_t lo = p[0] - margin <= surface.min_p[j] ? INT32_MIN : p[0] - margin - rounding[j];
            int32_t upper = p[1] - exclusive + margin;
            int32_t hi = upper >= surface.max_p[j] ? INT32_MAX : upper + rounding[j];
            if (lo < out->min_p[j]) out->min_p[j] = lo;
            if (hi > out->max_p[j]) out->max_p[j] = hi;
        }
    }
    if (out->min_p[0] > out->max_p[0])
        return 0;
    if (caves_only && count) {
        McSeedGpuTerrain terrain;
        if (mcseed_gpu_cave_terrain(version_id, &terrain)) {
            cave->count = count;
            cave->version_id = version_id;
            cave->biome_id = biome_count == 1 ? biome_ids[0] : -1;
            cave->surface = surface;
            cave->exclusive_max = exclusive;
            memcpy(cave->rounding, rounding, sizeof(rounding));
            /* Both block and quart origins may be unaligned. A group
             * plus its horizontal padding must fit in a 32-bit window. */
            double shift = 4 * MCSEED_GPU_CLIMATE_BOUND * amplitude_sum(&config, 0);
            unsigned pad = (unsigned)ceil((shift + 0.01) / MCSEED_GPU_CAVE_STEP);
            uint64_t side = ((radius + UINT64_C(1))/2) / MCSEED_GPU_CAVE_STEP + 1 + 2*pad;
            uint64_t words = side * ((side+31)/32) + 1;
            if (biome_count == 1 && 2*pad < 31 && words <= MCSEED_GPU_CAVE_WORDS)
                cave->mask_words = (uint32_t)words;
            return 1;
        }
    }
    for (int j = 0; j < MCSEED_GPU_BIOME_AXES; ++j)
        if (out->min_p[j] != INT32_MIN || out->max_p[j] != INT32_MAX)
            return 1;
    return 0;
}

int32_t mcseed_gpu_biome_bounds(int32_t version_id, const int32_t *biome_ids,
    size_t biome_count, McSeedGpuBiomeBounds *out)
{
    return biome_bounds(version_id, biome_ids, biome_count, out, NULL, 0);
}

int32_t mcseed_gpu_biome_config(int32_t version_id, const int32_t *biome_ids,
    size_t biome_count, int32_t y_min, int32_t y_max, uint32_t radius, McSeedGpuBiomePredicate *out)
{
    const McSeedVersion *version = mcseed_version_at(version_id);
    if (!out || !version || y_min < version->y_min || y_max > version->y_max || y_min > y_max)
        return 0;
    memset(out, 0, sizeof(*out));
    out->cave.qy_min = (int32_t)floor(y_min / 4.0);
    out->cave.qy_max = (int32_t)floor(y_max / 4.0);
    out->radius = radius;
    return biome_bounds(version_id, biome_ids, biome_count, &out->bounds, &out->cave, radius);
}
