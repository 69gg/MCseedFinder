#ifndef MCSEED_GPU_PLACEMENT_H
#define MCSEED_GPU_PLACEMENT_H

#include "abi.h"

#include <limits.h>
#include <math.h>
#include <stdint.h>

#if defined(__CUDACC__) || defined(__HIPCC__)
#define MCSEED_GPU_INLINE __host__ __device__ __forceinline__
#else
#define MCSEED_GPU_INLINE static inline
#endif

typedef struct McSeedGpuPosition {
    int32_t x;
    int32_t z;
} McSeedGpuPosition;

MCSEED_GPU_INLINE int64_t mcseed_gpu_floor_div_i64(int64_t value, int64_t divisor)
{
    int64_t quotient = value / divisor;
    int64_t remainder = value % divisor;
    return quotient - (remainder < 0);
}

MCSEED_GPU_INLINE uint64_t mcseed_gpu_java_set_seed(uint64_t value)
{
    return (value ^ UINT64_C(0x5deece66d)) & ((UINT64_C(1) << 48) - 1);
}

MCSEED_GPU_INLINE int32_t mcseed_gpu_java_next(uint64_t *seed, int bits)
{
    *seed = (*seed * UINT64_C(0x5deece66d) + UINT64_C(0xb)) &
        ((UINT64_C(1) << 48) - 1);
    return (int32_t)(*seed >> (48 - bits));
}

MCSEED_GPU_INLINE int32_t mcseed_gpu_java_next_int(uint64_t *seed, int32_t bound)
{
    int32_t bits;
    int32_t value;
    int32_t mask = bound - 1;
    if ((mask & bound) == 0) {
        uint64_t product = (uint64_t)(uint32_t)bound *
            (uint64_t)(uint32_t)mcseed_gpu_java_next(seed, 31);
        return (int32_t)(product >> 31);
    }
    do {
        bits = mcseed_gpu_java_next(seed, 31);
        value = bits % bound;
    } while ((int32_t)((uint32_t)bits - (uint32_t)value + (uint32_t)mask) < 0);
    return value;
}

MCSEED_GPU_INLINE uint64_t mcseed_gpu_java_next_long(uint64_t *seed)
{
    uint64_t high = (uint64_t)(int64_t)mcseed_gpu_java_next(seed, 32);
    uint64_t low = (uint64_t)(int64_t)mcseed_gpu_java_next(seed, 32);
    return (high << 32) + low;
}

MCSEED_GPU_INLINE double mcseed_gpu_java_next_double(uint64_t *seed)
{
    uint64_t value = (uint64_t)(uint32_t)mcseed_gpu_java_next(seed, 26);
    value <<= 27;
    value += (uint64_t)(uint32_t)mcseed_gpu_java_next(seed, 27);
    return (double)(int64_t)value / (double)(UINT64_C(1) << 53);
}

MCSEED_GPU_INLINE McSeedGpuPosition mcseed_gpu_first_end_gateway_nominal(
    uint64_t world_seed
)
{
    const double pi = 3.14159265358979323846264338327950288;
    uint64_t random = mcseed_gpu_java_set_seed(world_seed);
    int32_t gateway = mcseed_gpu_java_next_int(
        &random,
        MCSEED_END_GATEWAY_COUNT
    );
    double angle = 2.0 * (-pi + (pi / MCSEED_END_GATEWAY_COUNT) * gateway);
    double source_x = floor(MCSEED_END_GATEWAY_RING_RADIUS * cos(angle));
    double source_z = floor(MCSEED_END_GATEWAY_RING_RADIUS * sin(angle));
    // Match getFixedEndGateways even when a device trig function rounds
    // the vanishing component on the other side of zero.
    if (gateway == 0 || gateway == 10) source_z = gateway == 0 ? 0 : -1;
    if (gateway == 5 || gateway == 15) source_x = gateway == 5 ? -1 : 0;
    double inverse_radius = 1.0 / sqrt(source_x * source_x + source_z * source_z);
    McSeedGpuPosition position;
    position.x = (int32_t)floor(
        source_x * inverse_radius * MCSEED_END_GATEWAY_LINK_DISTANCE
    );
    position.z = (int32_t)floor(
        source_z * inverse_radius * MCSEED_END_GATEWAY_LINK_DISTANCE
    );
    return position;
}

// The ray travels up to 16 chunks either way. Even the legacy fallback
// chooses a point in that chunk or on the ray, then scans +/-16 blocks.
// 32*sqrt(2) plus 1.25*sqrt(2) for flooring the nominal vector fits in 48.
MCSEED_GPU_INLINE int mcseed_gpu_gateway_reachable(
    McSeedGpuPosition p, int x, int z, uint32_t radius
)
{
    double t = ((double)p.x*x + (double)p.z*z) / (x*x + z*z);
    t = t < 0.75 ? 0.75 : t > 1.25 ? 1.25 : t;
    double dx = p.x - t*x, dz = p.z - t*z;
    double r = (double)radius + 48;
    return dx*dx + dz*dz <= r*r;
}

// Compose Java's affine map by squaring. All products wrap modulo 2^48.
MCSEED_GPU_INLINE uint64_t mcseed_gpu_java_skip(uint64_t state, unsigned n)
{
    uint64_t m = UINT64_C(0x5deece66d), a = 11;
    for (; n; n >>= 1) {
        if (n & 1) state = state*m + a;
        a *= m+1;
        m *= m;
    }
    return state & ((UINT64_C(1) << 48) - 1);
}

MCSEED_GPU_INLINE double mcseed_gpu_end_corner(
    const uint8_t *d, int i, int j, double x, double z
)
{
    double w = 0.5 - x*x - z*z;
    if (w <= 0) return 0;
    unsigned g = d[(i + d[j & 255]) & 255] % 12;
    double u = (g & 1) ? -x : x;
    double v = (g & 2) ? -z : z;
    double dot = g < 4 ? u + v : g < 8 ? u : (g & 1) ? -z : z;
    w *= w;
    return w*w*dot;
}

MCSEED_GPU_INLINE int mcseed_gpu_end_island(const uint8_t *d, int x, int z)
{
    const double skew = (sqrt(3.0)-1)*0.5, unskew = (3-sqrt(3.0))/6;
    double s = (x+z)*skew;
    int i = (int)floor(x+s), j = (int)floor(z+s);
    double t = (i+j)*unskew;
    double u = x-(i-t), v = z-(j-t);
    int a = u > v, b = !a;
    double value = mcseed_gpu_end_corner(d, i, j, u, v)
        + mcseed_gpu_end_corner(d, i+a, j+b, u-a+unskew, v-b+unskew)
        + mcseed_gpu_end_corner(d, i+1, j+1, u-1+2*unskew, v-1+2*unskew);
    return 70*value <= (double)-0.9f;
}

MCSEED_GPU_INLINE uint64_t mcseed_gpu_region_seed(
    const McSeedGpuStructureConfig *config, uint64_t world_seed,
    int32_t region_x, int32_t region_z
)
{
    return mcseed_gpu_java_set_seed(world_seed +
        (uint64_t)(int64_t)region_x * UINT64_C(341873128712) +
        (uint64_t)(int64_t)region_z * UINT64_C(132897987541) +
        (uint64_t)(int64_t)config->salt);
}

MCSEED_GPU_INLINE McSeedGpuPosition mcseed_gpu_feature_position(
    const McSeedGpuStructureConfig *config,
    uint64_t world_seed,
    int32_t region_x,
    int32_t region_z
)
{
    const uint64_t multiplier = UINT64_C(0x5deece66d);
    const uint64_t mask = (UINT64_C(1) << 48) - 1;
    uint64_t seed = mcseed_gpu_region_seed(config, world_seed, region_x, region_z);
    const uint32_t range = (uint32_t)config->chunk_range;
    uint32_t offset_x;
    uint32_t offset_z;
    McSeedGpuPosition position;

    seed = (seed * multiplier + UINT64_C(0xb)) & mask;
    if ((range & (range - 1)) != 0) {
        offset_x = (uint32_t)(seed >> 17) % range;
        seed = (seed * multiplier + UINT64_C(0xb)) & mask;
        offset_z = (uint32_t)(seed >> 17) % range;
    } else {
        offset_x = (range * (seed >> 17)) >> 31;
        seed = (seed * multiplier + UINT64_C(0xb)) & mask;
        offset_z = (range * (seed >> 17)) >> 31;
    }

    position.x = (int32_t)(((uint32_t)region_x * (uint32_t)config->region_size + offset_x) << 4);
    position.z = (int32_t)(((uint32_t)region_z * (uint32_t)config->region_size + offset_z) << 4);
    return position;
}

MCSEED_GPU_INLINE McSeedGpuPosition mcseed_gpu_large_position(
    const McSeedGpuStructureConfig *config,
    uint64_t world_seed,
    int32_t region_x,
    int32_t region_z
)
{
    const uint64_t multiplier = UINT64_C(0x5deece66d);
    const uint64_t mask = (UINT64_C(1) << 48) - 1;
    uint64_t seed = mcseed_gpu_region_seed(config, world_seed, region_x, region_z);
    const uint32_t range = (uint32_t)config->chunk_range;
    uint32_t offset_x;
    uint32_t offset_z;
    McSeedGpuPosition position;

    seed = (seed * multiplier + UINT64_C(0xb)) & mask;
    offset_x = (uint32_t)(seed >> 17) % range;
    seed = (seed * multiplier + UINT64_C(0xb)) & mask;
    offset_x += (uint32_t)(seed >> 17) % range;
    seed = (seed * multiplier + UINT64_C(0xb)) & mask;
    offset_z = (uint32_t)(seed >> 17) % range;
    seed = (seed * multiplier + UINT64_C(0xb)) & mask;
    offset_z += (uint32_t)(seed >> 17) % range;
    offset_x >>= 1;
    offset_z >>= 1;

    position.x = (int32_t)(((uint32_t)region_x * (uint32_t)config->region_size + offset_x) << 4);
    position.z = (int32_t)(((uint32_t)region_z * (uint32_t)config->region_size + offset_z) << 4);
    return position;
}

/* setAttemptSeed takes chunk coordinates, then mixes their region indices. */
MCSEED_GPU_INLINE uint64_t mcseed_gpu_attempt_seed(
    uint64_t world_seed, int32_t region_x, int32_t region_z
)
{
    world_seed ^= (uint64_t)(int64_t)region_x ^ ((uint64_t)(int64_t)region_z << 4);
    world_seed = mcseed_gpu_java_set_seed(world_seed);
    (void)mcseed_gpu_java_next(&world_seed, 31);
    return world_seed;
}

MCSEED_GPU_INLINE uint64_t mcseed_gpu_chunk_random(
    uint64_t world_seed, int32_t cx, int32_t cz
)
{
    uint64_t random = mcseed_gpu_java_set_seed(world_seed);
    uint64_t a = mcseed_gpu_java_next_long(&random);
    uint64_t b = mcseed_gpu_java_next_long(&random);
    uint64_t mixed = (a * (uint64_t)(int64_t)cx) ^ (b * (uint64_t)(int64_t)cz) ^ world_seed;
    return mcseed_gpu_java_set_seed(mixed);
}

MCSEED_GPU_INLINE int mcseed_gpu_bastion_selected(
    uint64_t world_seed, McSeedGpuPosition position
)
{
    uint64_t random = mcseed_gpu_chunk_random(world_seed, position.x >> 4, position.z >> 4);
    return mcseed_gpu_java_next_int(&random, 5) >= 2;
}

MCSEED_GPU_INLINE int mcseed_gpu_treasure_position(
    const McSeedGpuStructureConfig *config,
    uint64_t world_seed,
    int32_t region_x,
    int32_t region_z,
    McSeedGpuPosition *position
)
{
    uint64_t seed = mcseed_gpu_region_seed(config, world_seed, region_x, region_z);
    position->x = (int32_t)((int64_t)region_x * 16 + 9);
    position->z = (int32_t)((int64_t)region_z * 16 + 9);
    return mcseed_gpu_java_next(&seed, 24) <= 167772;
}

MCSEED_GPU_INLINE int mcseed_gpu_position_for_region(
    const McSeedGpuStructureConfig *config,
    uint64_t world_seed,
    int32_t region_x,
    int32_t region_z,
    McSeedGpuPosition *position
)
{
    switch (config->kind) {
    case MCSEED_GPU_PLACEMENT_FEATURE:
    case MCSEED_GPU_PLACEMENT_FORTRESS:
        *position = mcseed_gpu_feature_position(config, world_seed, region_x, region_z);
        return 1;
    case MCSEED_GPU_PLACEMENT_LARGE:
        *position = mcseed_gpu_large_position(config, world_seed, region_x, region_z);
        if ((config->flags & MCSEED_GPU_PLACEMENT_END_DISTANCE) != 0 &&
            position->x > -1008 && position->x < 1008 &&
            position->z > -1008 && position->z < 1008) {
            int64_t x = position->x;
            int64_t z = position->z;
            if (x * x + z * z < INT64_C(1008) * 1008)
                return 0;
        }
        return 1;
    case MCSEED_GPU_PLACEMENT_OUTPOST: {
        *position = mcseed_gpu_feature_position(config, world_seed, region_x, region_z);
        uint64_t random = mcseed_gpu_attempt_seed(world_seed, position->x >> 8, position->z >> 8);
        return mcseed_gpu_java_next_int(&random, 5) == 0;
    }
    case MCSEED_GPU_PLACEMENT_FORTRESS_115: {
        uint64_t random = mcseed_gpu_attempt_seed(world_seed, region_x, region_z);
        int valid = mcseed_gpu_java_next_int(&random, 3) == 0;
        int offset = (config->region_size - config->chunk_range) / 2;
        position->x = (int32_t)(((int64_t)region_x * config->region_size + offset +
            mcseed_gpu_java_next_int(&random, config->chunk_range)) * 16);
        position->z = (int32_t)(((int64_t)region_z * config->region_size + offset +
            mcseed_gpu_java_next_int(&random, config->chunk_range)) * 16);
        return valid;
    }
    case MCSEED_GPU_PLACEMENT_FORTRESS_116:
    case MCSEED_GPU_PLACEMENT_BASTION_116: {
        /* getRegPos uses rejection sampling and continues the same RNG for the type. */
        uint64_t random = mcseed_gpu_region_seed(config, world_seed, region_x, region_z);
        position->x = (int32_t)(((int64_t)region_x * config->region_size +
            mcseed_gpu_java_next_int(&random, config->chunk_range)) * 16);
        position->z = (int32_t)(((int64_t)region_z * config->region_size +
            mcseed_gpu_java_next_int(&random, config->chunk_range)) * 16);
        int fortress = mcseed_gpu_java_next_int(&random, 5) < 2;
        return fortress == (config->kind == MCSEED_GPU_PLACEMENT_FORTRESS_116);
    }
    case MCSEED_GPU_PLACEMENT_TREASURE:
        return mcseed_gpu_treasure_position(
            config, world_seed, region_x, region_z, position
        );
    case MCSEED_GPU_PLACEMENT_BASTION:
        *position = mcseed_gpu_feature_position(config, world_seed, region_x, region_z);
        return mcseed_gpu_bastion_selected(world_seed, *position);
    default:
        return 0;
    }
}

MCSEED_GPU_INLINE int mcseed_gpu_within_radius(
    McSeedGpuPosition position,
    int32_t anchor_x,
    int32_t anchor_z,
    uint32_t radius
)
{
    int64_t dx = (int64_t)position.x - anchor_x;
    int64_t dz = (int64_t)position.z - anchor_z;
    uint64_t absolute_x = dx < 0 ? (uint64_t)(-dx) : (uint64_t)dx;
    uint64_t absolute_z = dz < 0 ? (uint64_t)(-dz) : (uint64_t)dz;
    uint64_t radius_squared = (uint64_t)radius * radius;
    if (absolute_x > radius || absolute_z > radius)
        return 0;
    return absolute_z * absolute_z <= radius_squared - absolute_x * absolute_x;
}

MCSEED_GPU_INLINE int mcseed_gpu_within_radius_envelope(
    McSeedGpuPosition position,
    int32_t anchor_x,
    int32_t anchor_z,
    uint32_t radius,
    uint32_t per_axis_margin
)
{
    int64_t dx = (int64_t)position.x - anchor_x;
    int64_t dz = (int64_t)position.z - anchor_z;
    uint64_t absolute_x = dx < 0 ? (uint64_t)(-dx) : (uint64_t)dx;
    uint64_t absolute_z = dz < 0 ? (uint64_t)(-dz) : (uint64_t)dz;
    uint64_t bounded_x = absolute_x > per_axis_margin
        ? absolute_x - per_axis_margin
        : 0;
    uint64_t bounded_z = absolute_z > per_axis_margin
        ? absolute_z - per_axis_margin
        : 0;
    uint64_t radius_squared = (uint64_t)radius * radius;
    if (bounded_x > radius || bounded_z > radius)
        return 0;
    return bounded_z * bounded_z <= radius_squared - bounded_x * bounded_x;
}

MCSEED_GPU_INLINE uint64_t mcseed_gpu_stronghold_potential_count(
    const McSeedGpuStructureConfig *config,
    uint64_t world_seed,
    int32_t anchor_x,
    int32_t anchor_z,
    uint32_t radius,
    uint64_t limit
)
{
    const double pi = 3.14159265358979323846;
    uint64_t random;
    double angle;
    double distance;
    int32_t ring_number = 0;
    int32_t ring_index = 0;
    int32_t ring_size;
    int32_t index;
    uint64_t found = 0;

    if (config->salt <= 0 || config->region_size <= 0 ||
        config->chunk_range <= 0 || config->reserved < 0 || limit == 0)
        return 0;

    random = mcseed_gpu_java_set_seed(world_seed);
    angle = 2.0 * pi * mcseed_gpu_java_next_double(&random);
    distance = (4.0 * config->region_size) +
        (mcseed_gpu_java_next_double(&random) - 0.5) *
        config->region_size * 2.5;
    ring_size = config->chunk_range;
    double angle_step = 2.0 * pi / ring_size;
    // The Manhattan bound includes the square envelope, half-chunk
    // rounding, and the +4 block offset on each axis.
    const int64_t ax = anchor_x, az = anchor_z;
    const int64_t reach = (ax < 0 ? -ax : ax) + (az < 0 ? -az : az) +
        2 * ((int64_t)radius + config->reserved + 12);

    for (index = 0; index < config->salt; index++) {
        McSeedGpuPosition position;
        position.x = (int32_t)round(cos(angle) * distance) * 16 + 4;
        position.z = (int32_t)round(sin(angle) * distance) * 16 + 4;
        if (mcseed_gpu_within_radius_envelope(
                position,
                anchor_x,
                anchor_z,
                radius,
                (uint32_t)config->reserved
            )) {
            found++;
            if (found >= limit)
                return found;
        }

        (void)mcseed_gpu_java_next_long(&random);
        ring_index++;
        angle += angle_step;
        if (ring_index == ring_size) {
            ring_number++;
            // At least (4 + 6*ring - 1.25) * region_size chunks from zero.
            if ((44 + 96 * (int64_t)ring_number) * config->region_size > reach)
                break;
            ring_index = 0;
            ring_size += 2 * ring_size / (ring_number + 1);
            if (ring_size > config->salt - index)
                ring_size = config->salt - index;
            angle_step = 2.0 * pi / ring_size;
            angle += mcseed_gpu_java_next_double(&random) * pi * 2.0;
        }
        distance = (4.0 * config->region_size) +
            (6.0 * ring_number * config->region_size) +
            (mcseed_gpu_java_next_double(&random) - 0.5) *
            config->region_size * 2.5;
    }
    return found;
}

MCSEED_GPU_INLINE void mcseed_gpu_resolve_anchor(
    const McSeedGpuCandidate *candidate,
    const McSeedGpuPredicate *predicate,
    int32_t *anchor_x,
    int32_t *anchor_z
)
{
    switch (predicate->anchor_kind) {
    case MCSEED_GPU_ANCHOR_SPAWN:
        *anchor_x = candidate->spawn_x;
        *anchor_z = candidate->spawn_z;
        break;
    case MCSEED_GPU_ANCHOR_NETHER_SPAWN:
        *anchor_x = (int32_t)mcseed_gpu_floor_div_i64(candidate->spawn_x, 8);
        *anchor_z = (int32_t)mcseed_gpu_floor_div_i64(candidate->spawn_z, 8);
        break;
    case MCSEED_GPU_ANCHOR_COORDINATES:
        *anchor_x = predicate->anchor_x;
        *anchor_z = predicate->anchor_z;
        break;
    case MCSEED_GPU_ANCHOR_END_GATEWAY: {
        McSeedGpuPosition gateway = mcseed_gpu_first_end_gateway_nominal(
            candidate->seed
        );
        *anchor_x = gateway.x;
        *anchor_z = gateway.z;
        break;
    }
    default:
        *anchor_x = 0;
        *anchor_z = 0;
        break;
    }
}

typedef struct McSeedGpuRegionRange {
    int32_t first;
    int32_t last;
} McSeedGpuRegionRange;

/* A random-spread region owns [region*span, (region+1)*span).
 * The usual path needs only two 32-bit divisions. Retain the padded
 * window near wrapping Java block coordinates and for nonstandard configs. */
MCSEED_GPU_INLINE McSeedGpuRegionRange mcseed_gpu_region_range(
    const McSeedGpuStructureConfig *config, int32_t anchor, uint32_t radius
)
{
    const int64_t span = (int64_t)config->region_size * 16;
    const int64_t lower = (int64_t)anchor - radius;
    const int64_t upper = (int64_t)anchor + radius;
    McSeedGpuRegionRange range;
    if (config->chunk_range <= config->region_size &&
        lower >= INT32_MIN + 2 * span && upper <= INT32_MAX - 2 * span) {
        const int32_t lo = (int32_t)lower;
        const int32_t hi = (int32_t)upper;
        const int32_t width = (int32_t)span;
        range.first = lo / width - (lo % width < 0);
        range.last = hi / width - (hi % width < 0);
    } else {
        range.first = (int32_t)mcseed_gpu_floor_div_i64(lower, span) - 1;
        range.last = (int32_t)mcseed_gpu_floor_div_i64(upper, span) + 1;
    }
    return range;
}

MCSEED_GPU_INLINE int mcseed_gpu_predicate_matches(
    const McSeedGpuCandidate *candidate,
    const McSeedGpuStructureConfig *configs,
    const McSeedGpuPredicate *predicate
)
{
    int32_t anchor_x;
    int32_t anchor_z;
    uint64_t found = 0;
    uint32_t config_index;
    mcseed_gpu_resolve_anchor(candidate, predicate, &anchor_x, &anchor_z);

    for (config_index = 0; config_index < predicate->config_count; config_index++) {
        const McSeedGpuStructureConfig *config =
            &configs[predicate->config_offset + config_index];
        if (config->kind == MCSEED_GPU_PLACEMENT_STRONGHOLD) {
            found += mcseed_gpu_stronghold_potential_count(
                config,
                candidate->seed,
                anchor_x,
                anchor_z,
                predicate->radius,
                predicate->minimum - found
            );
            if (found >= predicate->minimum)
                return 1;
            continue;
        }
        const McSeedGpuRegionRange xs = mcseed_gpu_region_range(config, anchor_x, predicate->radius);
        const McSeedGpuRegionRange zs = mcseed_gpu_region_range(config, anchor_z, predicate->radius);
        for (int32_t region_z = zs.first; region_z <= zs.last; region_z++) {
            for (int32_t region_x = xs.first; region_x <= xs.last; region_x++) {
                McSeedGpuPosition position;
                if (!mcseed_gpu_position_for_region(
                        config,
                        candidate->seed,
                        (int32_t)region_x,
                        (int32_t)region_z,
                        &position
                    ))
                    continue;
                if (!mcseed_gpu_within_radius(
                        position, anchor_x, anchor_z, predicate->radius
                    ))
                    continue;
                if ((config->flags & MCSEED_GPU_PLACEMENT_END_DISTANCE) &&
                    predicate->anchor_kind == MCSEED_GPU_ANCHOR_END_GATEWAY &&
                    predicate->anchor_x > 0 && !mcseed_gpu_gateway_reachable(
                        position, anchor_x, anchor_z, predicate->radius - predicate->anchor_x))
                    continue;
                found++;
                if (found >= predicate->minimum)
                    return 1;
            }
        }
    }
    return 0;
}

#define MCSEED_GPU_PAIR_GROUPED UINT32_C(0x80000000)
#define MCSEED_GPU_PAIR_ANCHOR_SPAWN UINT32_C(0x40000000)
#define MCSEED_GPU_PAIR_ANCHOR_NETHER_SPAWN UINT32_C(0x20000000)
#define MCSEED_GPU_PAIR_SHIFT_MASK UINT32_C(31)

MCSEED_GPU_INLINE McSeedGpuPosition mcseed_gpu_pair_anchor(
    const McSeedGpuCandidate *candidate,
    const McSeedGpuPairPredicate *predicate
)
{
    McSeedGpuPosition anchor = {0, 0};
    if ((predicate->left_coordinate_shift &
            MCSEED_GPU_PAIR_ANCHOR_NETHER_SPAWN) != 0) {
        anchor.x = (int32_t)mcseed_gpu_floor_div_i64(candidate->spawn_x, 8);
        anchor.z = (int32_t)mcseed_gpu_floor_div_i64(candidate->spawn_z, 8);
    } else if ((predicate->left_coordinate_shift &
            MCSEED_GPU_PAIR_ANCHOR_SPAWN) != 0) {
        anchor.x = candidate->spawn_x;
        anchor.z = candidate->spawn_z;
    }
    return anchor;
}

MCSEED_GPU_INLINE int mcseed_gpu_pair_has_right_for_left(
    const McSeedGpuCandidate *candidate,
    const McSeedGpuStructureConfig *configs,
    const McSeedGpuPairPredicate *predicate,
    int32_t left_kind,
    McSeedGpuPosition left_position,
    McSeedGpuPosition anchor_position
)
{
    const uint32_t shift =
        predicate->left_coordinate_shift & MCSEED_GPU_PAIR_SHIFT_MASK;
    uint64_t scale;
    uint64_t projected_anchor_radius = predicate->anchor_radius;
    uint64_t projected_left_radius = predicate->left_radius;
    uint64_t right_envelope_u64;
    uint64_t pair_radius_u64;
    uint32_t right_envelope;
    uint32_t pair_radius;
    McSeedGpuPosition projected_left_position = left_position;
    McSeedGpuPosition projected_anchor_position = anchor_position;
    uint32_t right_config_index;

    if (shift > 30)
        return 1;
    scale = UINT64_C(1) << shift;
    if (shift != 0) {
        projected_anchor_radius = ((projected_anchor_radius + scale - 1) >> shift) + 2;
        projected_left_radius = ((projected_left_radius + scale - 1) >> shift) + 2;
        // Signed arithmetic shifts implement floor division on CUDA, HIP and x86.
        projected_left_position.x >>= shift;
        projected_left_position.z >>= shift;
        projected_anchor_position.x >>= shift;
        projected_anchor_position.z >>= shift;
    }
    right_envelope_u64 = projected_anchor_radius + predicate->right_radius;
    pair_radius_u64 = projected_left_radius + predicate->right_radius;
    if (right_envelope_u64 > UINT32_MAX || pair_radius_u64 > UINT32_MAX)
        return 1;
    right_envelope = (uint32_t)right_envelope_u64;
    pair_radius = (uint32_t)pair_radius_u64;

    for (right_config_index = 0;
         right_config_index < predicate->right_config_count;
         right_config_index++) {
        const McSeedGpuStructureConfig *right_config =
            &configs[predicate->right_config_offset + right_config_index];
        if (right_config->kind == MCSEED_GPU_PLACEMENT_STRONGHOLD)
            return 1;
        /* On the shared Nether grid a viable bastion excludes a fortress
         * at the same start. Check the actual alternatives of each pair. */
        const int exclusive = !shift &&
            ((left_kind == MCSEED_GPU_PLACEMENT_FORTRESS &&
              right_config->kind == MCSEED_GPU_PLACEMENT_BASTION) ||
             (left_kind == MCSEED_GPU_PLACEMENT_BASTION &&
              right_config->kind == MCSEED_GPU_PLACEMENT_FORTRESS));
        const McSeedGpuRegionRange xs = mcseed_gpu_region_range(
            right_config, projected_left_position.x, pair_radius
        );
        const McSeedGpuRegionRange zs = mcseed_gpu_region_range(
            right_config, projected_left_position.z, pair_radius
        );
        for (int32_t right_region_z = zs.first; right_region_z <= zs.last; right_region_z++) {
            for (int32_t right_region_x = xs.first; right_region_x <= xs.last; right_region_x++) {
                McSeedGpuPosition right_position;
                if (mcseed_gpu_position_for_region(
                        right_config,
                        candidate->seed,
                        (int32_t)right_region_x,
                        (int32_t)right_region_z,
                        &right_position
                    ) &&
                    (!exclusive || right_position.x != left_position.x ||
                        right_position.z != left_position.z) &&
                    mcseed_gpu_within_radius(
                        right_position,
                        projected_anchor_position.x,
                        projected_anchor_position.z,
                        right_envelope
                    ) &&
                    mcseed_gpu_within_radius(
                        right_position,
                        projected_left_position.x,
                        projected_left_position.z,
                        pair_radius
                    ))
                    return 1;
            }
        }
    }
    return 0;
}

MCSEED_GPU_INLINE int mcseed_gpu_pair_group_matches(
    const McSeedGpuCandidate *candidate,
    const McSeedGpuStructureConfig *configs,
    const McSeedGpuPairPredicate *predicates,
    size_t predicate_count
)
{
    const McSeedGpuPairPredicate *first = &predicates[0];
    uint64_t left_envelope_u64 = (uint64_t)first->anchor_radius +
        first->left_radius;
    uint32_t left_envelope;
    uint32_t left_config_index;
    McSeedGpuPosition anchor_position = mcseed_gpu_pair_anchor(candidate, first);

    if (predicate_count == 0 || left_envelope_u64 > UINT32_MAX)
        return 1;
    left_envelope = (uint32_t)left_envelope_u64;
    for (left_config_index = 0;
         left_config_index < first->left_config_count;
         left_config_index++) {
        if (configs[first->left_config_offset + left_config_index].kind ==
            MCSEED_GPU_PLACEMENT_STRONGHOLD)
            return 1;
    }

    for (left_config_index = 0;
         left_config_index < first->left_config_count;
         left_config_index++) {
        const McSeedGpuStructureConfig *left_config =
            &configs[first->left_config_offset + left_config_index];
        const McSeedGpuRegionRange xs = mcseed_gpu_region_range(
            left_config, anchor_position.x, left_envelope
        );
        const McSeedGpuRegionRange zs = mcseed_gpu_region_range(
            left_config, anchor_position.z, left_envelope
        );
        for (int32_t left_region_z = zs.first; left_region_z <= zs.last; left_region_z++) {
            for (int32_t left_region_x = xs.first; left_region_x <= xs.last; left_region_x++) {
                McSeedGpuPosition left_position;
                size_t predicate_index;
                int matched = 1;
                if (!mcseed_gpu_position_for_region(
                        left_config,
                        candidate->seed,
                        (int32_t)left_region_x,
                        (int32_t)left_region_z,
                        &left_position
                    ) ||
                    !mcseed_gpu_within_radius(
                        left_position,
                        anchor_position.x,
                        anchor_position.z,
                        left_envelope
                    ))
                    continue;

                for (predicate_index = 0;
                     predicate_index < predicate_count;
                     predicate_index++) {
                    const McSeedGpuPairPredicate *predicate =
                        &predicates[predicate_index];
                    if (!mcseed_gpu_pair_has_right_for_left(
                            candidate,
                            configs,
                            predicate,
                            left_config->kind,
                            left_position,
                            anchor_position
                        )) {
                        matched = 0;
                        break;
                    }
                }
                if (matched)
                    return 1;
            }
        }
    }
    return 0;
}

MCSEED_GPU_INLINE int mcseed_gpu_candidate_matches_pairs(
    const McSeedGpuCandidate *candidate,
    const McSeedGpuStructureConfig *configs,
    const McSeedGpuPairPredicate *predicates,
    size_t predicate_count
)
{
    size_t index = 0;
    while (index < predicate_count) {
        const McSeedGpuPairPredicate *first = &predicates[index];
        size_t end = index + 1;
        if (first->left_coordinate_shift & MCSEED_GPU_PAIR_GROUPED) {
            while (end < predicate_count &&
                   (predicates[end].left_coordinate_shift & MCSEED_GPU_PAIR_GROUPED)) {
                const McSeedGpuPairPredicate *next = &predicates[end];
                if (next->left_config_offset != first->left_config_offset ||
                    next->left_config_count != first->left_config_count ||
                    next->left_radius != first->left_radius ||
                    next->anchor_radius != first->anchor_radius)
                    break;
                end++;
            }
        }
        if (!mcseed_gpu_pair_group_matches(candidate, configs, first, end - index))
            return 0;
        index = end;
    }
    return 1;
}

MCSEED_GPU_INLINE int mcseed_gpu_candidate_matches(
    const McSeedGpuCandidate *candidate,
    const McSeedGpuStructureConfig *configs,
    const McSeedGpuPredicate *predicates,
    size_t predicate_count
)
{
    size_t index;
    for (index = 0; index < predicate_count; index++) {
        if (!mcseed_gpu_predicate_matches(candidate, configs, &predicates[index]))
            return 0;
    }
    return 1;
}

#undef MCSEED_GPU_INLINE
#undef MCSEED_GPU_PAIR_GROUPED
#undef MCSEED_GPU_PAIR_ANCHOR_SPAWN
#undef MCSEED_GPU_PAIR_ANCHOR_NETHER_SPAWN
#undef MCSEED_GPU_PAIR_SHIFT_MASK

#endif
