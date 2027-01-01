#ifndef MCSEED_GPU_SPAWN_H
#define MCSEED_GPU_SPAWN_H

#include "abi.h"

#include <math.h>
#include <stdint.h>
#include <string.h>

#if !defined(__CUDACC__) && !defined(__HIPCC__)
#error "GPU spawn estimation must be compiled by CUDA or HIP"
#endif

#define MCSEED_GPU_DEVICE_INLINE __device__ __forceinline__

enum {
    MCSEED_GPU_SPAWN_BLOCK_THREADS = 256,
    MCSEED_GPU_SPAWN_OUTER_THREADS = 64,
};

typedef struct McSeedGpuSpawnOffset {
    int32_t x;
    int32_t z;
} McSeedGpuSpawnOffset;

typedef struct McSeedGpuXoroshiro {
    uint64_t lo;
    uint64_t hi;
} McSeedGpuXoroshiro;

typedef struct McSeedGpuPerlinNoise {
    uint8_t permutation[257];
    uint8_t y_section;
    double x_offset;
    double z_offset;
    double amplitude;
    double lacunarity;
    double y_fraction;
    double y_smooth;
} McSeedGpuPerlinNoise;

// A stride of 78 rather than 80 words spreads parallel permutation
// initialization across 16 banks instead of two on 32-bank hardware.
static_assert(sizeof(McSeedGpuPerlinNoise) == 312, "GPU Perlin layout changed");
static_assert((int)MCSEED_GPU_SPAWN_MAX_PERLINS <= MCSEED_GPU_SPAWN_OUTER_THREADS,
    "each Perlin must have an initialization lane");

typedef struct McSeedGpuSpawnWinner {
    McSeedGpuCandidate candidate;
    uint64_t fitness;
} McSeedGpuSpawnWinner;

MCSEED_GPU_DEVICE_INLINE uint64_t mcseed_gpu_rotate_left_u64(
    uint64_t value,
    uint32_t bits
)
{
    return (value << bits) | (value >> (64 - bits));
}

MCSEED_GPU_DEVICE_INLINE void mcseed_gpu_xoroshiro_set_seed(
    McSeedGpuXoroshiro *random,
    uint64_t seed
)
{
    const uint64_t golden_ratio = UINT64_C(0x9e3779b97f4a7c15);
    const uint64_t silver_ratio = UINT64_C(0x6a09e667f3bcc909);
    const uint64_t mix_a = UINT64_C(0xbf58476d1ce4e5b9);
    const uint64_t mix_b = UINT64_C(0x94d049bb133111eb);
    uint64_t lo = seed ^ silver_ratio;
    uint64_t hi = lo + golden_ratio;
    lo = (lo ^ (lo >> 30)) * mix_a;
    hi = (hi ^ (hi >> 30)) * mix_a;
    lo = (lo ^ (lo >> 27)) * mix_b;
    hi = (hi ^ (hi >> 27)) * mix_b;
    random->lo = lo ^ (lo >> 31);
    random->hi = hi ^ (hi >> 31);
}

MCSEED_GPU_DEVICE_INLINE uint64_t mcseed_gpu_xoroshiro_next_long(
    McSeedGpuXoroshiro *random
)
{
    uint64_t lo = random->lo;
    uint64_t hi = random->hi;
    uint64_t result = mcseed_gpu_rotate_left_u64(lo + hi, 17) + lo;
    hi ^= lo;
    random->lo = mcseed_gpu_rotate_left_u64(lo, 49) ^ hi ^ (hi << 21);
    random->hi = mcseed_gpu_rotate_left_u64(hi, 28);
    return result;
}

MCSEED_GPU_DEVICE_INLINE uint32_t mcseed_gpu_xoroshiro_next_int(
    McSeedGpuXoroshiro *random,
    uint32_t bound
)
{
    uint64_t product =
        (mcseed_gpu_xoroshiro_next_long(random) & UINT64_C(0xffffffff)) * bound;
    if ((uint32_t)product < bound) {
        const uint32_t threshold = (uint32_t)(~bound + 1U) % bound;
        while ((uint32_t)product < threshold) {
            product =
                (mcseed_gpu_xoroshiro_next_long(random) & UINT64_C(0xffffffff)) * bound;
        }
    }
    return (uint32_t)(product >> 32);
}

MCSEED_GPU_DEVICE_INLINE double mcseed_gpu_xoroshiro_next_double(
    McSeedGpuXoroshiro *random
)
{
    return (mcseed_gpu_xoroshiro_next_long(random) >> 11) *
        1.1102230246251565E-16;
}

MCSEED_GPU_DEVICE_INLINE void mcseed_gpu_initialize_perlin(
    McSeedGpuPerlinNoise *noise,
    const McSeedGpuSpawnPerlin *specification,
    uint64_t world_seed
)
{
    McSeedGpuXoroshiro world_random;
    McSeedGpuXoroshiro parameter_random;
    McSeedGpuXoroshiro perlin_random;
    uint64_t world_lo;
    uint64_t world_hi;
    uint64_t perlin_lo;
    uint64_t perlin_hi;
    uint32_t index;

    mcseed_gpu_xoroshiro_set_seed(&world_random, world_seed);
    world_lo = mcseed_gpu_xoroshiro_next_long(&world_random);
    world_hi = mcseed_gpu_xoroshiro_next_long(&world_random);
    parameter_random.lo = world_lo ^ specification->parameter_seed_xor_lo;
    parameter_random.hi = world_hi ^ specification->parameter_seed_xor_hi;
    perlin_lo = mcseed_gpu_xoroshiro_next_long(&parameter_random);
    perlin_hi = mcseed_gpu_xoroshiro_next_long(&parameter_random);
    if (specification->half != 0) {
        perlin_lo = mcseed_gpu_xoroshiro_next_long(&parameter_random);
        perlin_hi = mcseed_gpu_xoroshiro_next_long(&parameter_random);
    }
    perlin_random.lo = perlin_lo ^ specification->octave_seed_xor_lo;
    perlin_random.hi = perlin_hi ^ specification->octave_seed_xor_hi;

    noise->x_offset = mcseed_gpu_xoroshiro_next_double(&perlin_random) * 256.0;
    const double y_offset = mcseed_gpu_xoroshiro_next_double(&perlin_random) * 256.0;
    noise->z_offset = mcseed_gpu_xoroshiro_next_double(&perlin_random) * 256.0;
    noise->amplitude = specification->amplitude;
    noise->lacunarity = specification->lacunarity;
    for (index = 0; index < 256; index++)
        noise->permutation[index] = (uint8_t)index;
    for (index = 0; index < 256; index++) {
        const uint32_t swap_index = index +
            mcseed_gpu_xoroshiro_next_int(&perlin_random, 256 - index);
        const uint8_t value = noise->permutation[index];
        noise->permutation[index] = noise->permutation[swap_index];
        noise->permutation[swap_index] = value;
    }
    noise->permutation[256] = noise->permutation[0];
    {
        const double section = floor(y_offset);
        const double fraction = y_offset - section;
        noise->y_section = (uint8_t)(int32_t)section;
        noise->y_fraction = fraction;
        noise->y_smooth = fraction * fraction * fraction *
            (fraction * (fraction * 6.0 - 15.0) + 10.0);
    }
}

MCSEED_GPU_DEVICE_INLINE double mcseed_gpu_gradient(
    uint8_t index,
    double x,
    double y,
    double z
)
{
    // The two repeated XY gradients are 12 -> 0 and 14 -> 1.
    const unsigned h = index & 15U;
    const unsigned g = (h & 13U) == 12U ? (h >> 1) & 1U : h;
    const double u = g < 8 ? x : y;
    const double v = g < 4 ? y : z;
    return ((g & 1U) ? -u : u) + ((g & 2U) ? -v : v);
}

MCSEED_GPU_DEVICE_INLINE double mcseed_gpu_lerp(
    double part,
    double from,
    double to
)
{
    return from + part * (to - from);
}

MCSEED_GPU_DEVICE_INLINE double mcseed_gpu_perlin_lattice(
    const McSeedGpuPerlinNoise *noise,
    double x, double y, double z, uint8_t y_section, double y_smooth
)
{
    uint8_t x_section;
    uint8_t z_section;
    double x_smooth;
    double z_smooth;
    const uint8_t *permutation = noise->permutation;
    uint8_t x0;
    uint8_t x1;
    uint8_t xy00;
    uint8_t xy01;
    uint8_t xy10;
    uint8_t xy11;
    double l1;
    double l2;
    double l3;
    double l4;
    double l5;
    double l6;
    double l7;
    double l8;

    x += noise->x_offset;
    z += noise->z_offset;
    {
        const double section = floor(x);
        x -= section;
        x_section = (uint8_t)(int32_t)section;
    }
    {
        const double section = floor(z);
        z -= section;
        z_section = (uint8_t)(int32_t)section;
    }
    x_smooth = x * x * x * (x * (x * 6.0 - 15.0) + 10.0);
    z_smooth = z * z * z * (z * (z * 6.0 - 15.0) + 10.0);

    x0 = permutation[x_section];
    x1 = permutation[(uint32_t)x_section + 1];
    x0 = (uint8_t)(x0 + y_section);
    x1 = (uint8_t)(x1 + y_section);
    xy00 = permutation[x0];
    xy01 = permutation[(uint32_t)x0 + 1];
    xy10 = permutation[x1];
    xy11 = permutation[(uint32_t)x1 + 1];
    xy00 = (uint8_t)(xy00 + z_section);
    xy01 = (uint8_t)(xy01 + z_section);
    xy10 = (uint8_t)(xy10 + z_section);
    xy11 = (uint8_t)(xy11 + z_section);

    l1 = mcseed_gpu_gradient(permutation[xy00], x, y, z);
    l5 = mcseed_gpu_gradient(permutation[(uint32_t)xy00 + 1], x, y, z - 1.0);
    l2 = mcseed_gpu_gradient(permutation[xy10], x - 1.0, y, z);
    l6 = mcseed_gpu_gradient(
        permutation[(uint32_t)xy10 + 1], x - 1.0, y, z - 1.0
    );
    l3 = mcseed_gpu_gradient(permutation[xy01], x, y - 1.0, z);
    l7 = mcseed_gpu_gradient(
        permutation[(uint32_t)xy01 + 1], x, y - 1.0, z - 1.0
    );
    l4 = mcseed_gpu_gradient(permutation[xy11], x - 1.0, y - 1.0, z);
    l8 = mcseed_gpu_gradient(
        permutation[(uint32_t)xy11 + 1], x - 1.0, y - 1.0, z - 1.0
    );
    l1 = mcseed_gpu_lerp(x_smooth, l1, l2);
    l3 = mcseed_gpu_lerp(x_smooth, l3, l4);
    l5 = mcseed_gpu_lerp(x_smooth, l5, l6);
    l7 = mcseed_gpu_lerp(x_smooth, l7, l8);
    l1 = mcseed_gpu_lerp(y_smooth, l1, l3);
    l5 = mcseed_gpu_lerp(y_smooth, l5, l7);
    return mcseed_gpu_lerp(z_smooth, l1, l5);
}

MCSEED_GPU_DEVICE_INLINE double mcseed_gpu_sample_perlin_y0(
    const McSeedGpuPerlinNoise *noise, double x, double z
)
{
    return mcseed_gpu_perlin_lattice(
        noise, x, noise->y_fraction, z, noise->y_section, noise->y_smooth
    );
}

MCSEED_GPU_DEVICE_INLINE double mcseed_gpu_sample_perlin(
    const McSeedGpuPerlinNoise *noise, double x, double y, double z
)
{
    // Only shift_z uses this path. The original offset in [0, 256)
    // is exactly representable as its integer section plus its fraction.
    const double offset = (double)noise->y_section + noise->y_fraction;
    const double section = floor(y + offset);
    y = y + offset - section;
    const double smooth = y * y * y * (y * (y * 6.0 - 15.0) + 10.0);
    return mcseed_gpu_perlin_lattice(noise, x, y, z, (uint8_t)(int32_t)section, smooth);
}

template<bool YZero>
MCSEED_GPU_DEVICE_INLINE double mcseed_gpu_sample_octaves(
    const McSeedGpuPerlinNoise *perlins,
    uint32_t offset,
    uint32_t count,
    double x,
    double y,
    double z
)
{
    double value = 0.0;
    uint32_t index;
    for (index = 0; index < count; index++) {
        const McSeedGpuPerlinNoise *perlin = &perlins[offset + index];
        const double lacunarity = perlin->lacunarity;
        const double sampled = YZero
            ? mcseed_gpu_sample_perlin_y0(perlin, x * lacunarity, z * lacunarity)
            : mcseed_gpu_sample_perlin(perlin, x * lacunarity, y * lacunarity, z * lacunarity);
        value += perlin->amplitude * sampled;
    }
    return value;
}

template<bool YZero>
MCSEED_GPU_DEVICE_INLINE double mcseed_gpu_sample_double_perlin(
    const McSeedGpuSpawnNoise *noise,
    const McSeedGpuPerlinNoise *perlins,
    double x,
    double y,
    double z
)
{
    const double second_scale = 337.0 / 331.0;
    double value = mcseed_gpu_sample_octaves<YZero>(
        perlins,
        noise->octave_a_offset,
        noise->octave_a_count,
        x,
        y,
        z
    );
    value += mcseed_gpu_sample_octaves<YZero>(
        perlins,
        noise->octave_b_offset,
        noise->octave_b_count,
        x * second_scale,
        y * second_scale,
        z * second_scale
    );
    return value * noise->amplitude;
}

MCSEED_GPU_DEVICE_INLINE uint64_t mcseed_gpu_spawn_parameter_distance(
    int64_t value,
    const int64_t range[2]
)
{
    if (value > range[1])
        return (uint64_t)(value - range[1]);
    if (value < range[0])
        return (uint64_t)(range[0] - value);
    return 0;
}

MCSEED_GPU_DEVICE_INLINE uint64_t mcseed_gpu_spawn_origin_bias(
    const McSeedGpuSpawnConfig *config,
    uint64_t distance,
    int32_t x,
    int32_t z
)
{
    const uint64_t x_squared = (uint64_t)((int64_t)x * x);
    const uint64_t z_squared = (uint64_t)((int64_t)z * z);
    if (config->algorithm == MCSEED_GPU_SPAWN_MULTI_NOISE_QUARTIC) {
        const double s = (double)(x_squared + z_squared) / (double)config->fitness_scale;
        return (uint64_t)(s * s * 1e8) + distance;
    }
    return distance * config->fitness_scale + x_squared + z_squared;
}

typedef struct McSeedGpuSpawnSample {
    double shifted_x;
    double shifted_z;
    int64_t continentalness;
    int64_t weirdness;
} McSeedGpuSpawnSample;

MCSEED_GPU_DEVICE_INLINE void mcseed_gpu_sample_spawn_shift(
    const McSeedGpuSpawnConfig *config,
    const McSeedGpuPerlinNoise *perlins,
    int32_t quart_x,
    int32_t quart_z,
    McSeedGpuSpawnSample *sample
)
{
    const McSeedGpuSpawnNoise *shift = &config->noises[0];
    sample->shifted_x = quart_x +
        mcseed_gpu_sample_double_perlin<true>(shift, perlins, quart_x, 0.0, quart_z) * 4.0;
    sample->shifted_z = quart_z +
        mcseed_gpu_sample_double_perlin<false>(shift, perlins, quart_z, quart_x, 0.0) * 4.0;
}

MCSEED_GPU_DEVICE_INLINE int64_t mcseed_gpu_scaled_spawn_noise(
    const McSeedGpuSpawnNoise *noise,
    const McSeedGpuPerlinNoise *perlins,
    double x,
    double z
)
{
    const float value = (float)mcseed_gpu_sample_double_perlin<true>(
        noise, perlins, x, 0.0, z
    );
    return (int64_t)(10000.0F * value);
}

MCSEED_GPU_DEVICE_INLINE uint64_t mcseed_gpu_spawn_weirdness_distance(
    const McSeedGpuSpawnConfig *config,
    int64_t weirdness
)
{
    uint64_t first = mcseed_gpu_spawn_parameter_distance(
        weirdness, config->targets[5]
    );
    uint64_t second = mcseed_gpu_spawn_parameter_distance(
        weirdness, config->targets[6]
    );
    first *= first;
    second *= second;
    return first < second ? first : second;
}

MCSEED_GPU_DEVICE_INLINE uint64_t mcseed_gpu_spawn_fitness(
    const McSeedGpuSpawnConfig *config,
    const McSeedGpuPerlinNoise *perlins,
    int32_t x,
    int32_t z,
    uint64_t threshold
)
{
    McSeedGpuSpawnSample sample;
    uint64_t lower_bound = mcseed_gpu_spawn_origin_bias(config, 0, x, z);
    uint64_t distance;
    uint64_t delta;
    if (lower_bound >= threshold)
        return UINT64_MAX;

    mcseed_gpu_sample_spawn_shift(config, perlins, x >> 2, z >> 2, &sample);
    sample.weirdness = mcseed_gpu_scaled_spawn_noise(
        &config->noises[5], perlins, sample.shifted_x, sample.shifted_z
    );
    distance = mcseed_gpu_spawn_weirdness_distance(config, sample.weirdness);
    lower_bound = mcseed_gpu_spawn_origin_bias(config, distance, x, z);
    if (lower_bound >= threshold)
        return UINT64_MAX;

    sample.continentalness = mcseed_gpu_scaled_spawn_noise(
        &config->noises[3], perlins, sample.shifted_x, sample.shifted_z
    );
    delta = mcseed_gpu_spawn_parameter_distance(
        sample.continentalness, config->targets[2]
    );
    distance += delta * delta;
    lower_bound = mcseed_gpu_spawn_origin_bias(config, distance, x, z);
    if (lower_bound >= threshold)
        return UINT64_MAX;
    // Both lower-bound contributions are already exact integer distances.
    for (uint32_t i = 0; i < 4; i++) {
        if (i == 2)
            continue;
        const int64_t value = mcseed_gpu_scaled_spawn_noise(
            &config->noises[i + 1], perlins, sample.shifted_x, sample.shifted_z
        );
        delta = mcseed_gpu_spawn_parameter_distance(value, config->targets[i]);
        distance += delta * delta;
    }
    delta = mcseed_gpu_spawn_parameter_distance(0, config->targets[4]);
    return mcseed_gpu_spawn_origin_bias(config, distance + delta * delta, x, z);
}

MCSEED_GPU_DEVICE_INLINE int mcseed_gpu_spawn_result_is_better(
    uint64_t candidate_fitness,
    uint32_t candidate_rank,
    uint64_t current_fitness,
    uint32_t current_rank
)
{
    return candidate_fitness < current_fitness ||
        (candidate_fitness == current_fitness && candidate_rank < current_rank);
}

struct McSeedGpuBest {
    unsigned long long fitness;
    uint32_t rank;
};

// All lanes participate, including lanes without an offset in a partial tile.
// Rank zero is the centre, and ties always keep the earliest CPU scan index.
MCSEED_GPU_DEVICE_INLINE McSeedGpuBest mcseed_gpu_warp_best(McSeedGpuBest best, unsigned stride)
{
    for (; stride; stride >>= 1) {
#if defined(MCSEED_GPU_CUDA)
        const auto fitness = __shfl_down_sync(0xffffffffu, best.fitness, stride);
        const auto rank = __shfl_down_sync(0xffffffffu, best.rank, stride);
#else
        const auto fitness = __shfl_down(best.fitness, stride);
        const auto rank = __shfl_down(best.rank, stride);
#endif
        if (mcseed_gpu_spawn_result_is_better(fitness, rank, best.fitness, best.rank))
            best = {fitness, rank};
    }
    return best;
}

MCSEED_GPU_DEVICE_INLINE McSeedGpuBest mcseed_gpu_search_spawn_offsets(
    const McSeedGpuSpawnConfig *config,
    const McSeedGpuPerlinNoise *perlins,
    const McSeedGpuSpawnOffset *offsets,
    uint32_t offset_count,
    int32_t origin_x,
    int32_t origin_z,
    uint64_t base_fitness
)
{
    // 32 is the minimum supported warp width, not the device's actual width.
    __shared__ McSeedGpuBest leaders[MCSEED_GPU_SPAWN_BLOCK_THREADS / 32];
    __shared__ McSeedGpuBest winner;
    const unsigned width = warpSize;
    const unsigned lane = threadIdx.x % width;
    const unsigned warp = threadIdx.x / width;
    const unsigned warps = blockDim.x / width;
    McSeedGpuBest best = {base_fitness, 0};
    for (uint32_t tile = 0; tile < offset_count && best.fitness != 0; tile += blockDim.x) {
        const uint32_t index = tile + threadIdx.x;
        if (index < offset_count) {
            const int32_t x = origin_x + offsets[index].x;
            const int32_t z = origin_z + offsets[index].z;
            const uint64_t fitness = mcseed_gpu_spawn_fitness(
                config, perlins, x, z, best.fitness
            );
            if (fitness < best.fitness)
                best = {fitness, index + 1};
        }
        best = mcseed_gpu_warp_best(best, width / 2);
        if (lane == 0)
            leaders[warp] = best;
        __syncthreads();
        if (warp == 0) {
            best = lane < warps ? leaders[lane] : McSeedGpuBest{UINT64_MAX, UINT32_MAX};
            best = mcseed_gpu_warp_best(best, warps / 2);
            if (lane == 0)
                winner = best;
        }
        __syncthreads();
        // Separate storage lets the next tile write leaders while slower
        // waves are still reading the previous winner.
        best = winner;
    }
    return best;
}

enum {
    MCSEED_GPU_SPAWN_STAGE_FULL = 0,
    MCSEED_GPU_SPAWN_STAGE_OUTER = 1,
    MCSEED_GPU_SPAWN_STAGE_INNER = 2,
};

MCSEED_GPU_DEVICE_INLINE void mcseed_gpu_copy_perlins(
    McSeedGpuPerlinNoise *dst, const McSeedGpuPerlinNoise *src, uint32_t count
)
{
    const size_t bytes = count * sizeof(*src);
    for (size_t i = threadIdx.x * sizeof(uint64_t); i < bytes; i += blockDim.x * sizeof(uint64_t))
        memcpy((uint8_t *)dst + i, (const uint8_t *)src + i, sizeof(uint64_t));
}

template<class SpawnFilter>
#if defined(MCSEED_GPU_CUDA)
// Budget registers for the actual block size of each specialization.
__global__ static __launch_bounds__(SpawnFilter::threads, 3)
#else
__global__ static __launch_bounds__(SpawnFilter::threads)
#endif
void mcseed_gpu_estimate_spawn_kernel(
    McSeedGpuCandidate *candidates,
    size_t candidate_count,
    const McSeedGpuSpawnConfig *config,
    const McSeedGpuSpawnOffset *outer_offsets,
    uint32_t outer_count,
    const McSeedGpuSpawnOffset *inner_offsets,
    uint32_t inner_count,
    uint32_t stage,
    const uint32_t *state_indices,
    McSeedGpuPerlinNoise *spawn_states,
    size_t spawn_state_count,
    McSeedGpuPerlinNoise *tables,
    size_t table_count,
    size_t state_offset,
    SpawnFilter filter
)
{
    __shared__ McSeedGpuPerlinNoise perlins[MCSEED_GPU_SPAWN_MAX_PERLINS];
    __shared__ uint64_t base_fitness;
    const size_t candidate_index = blockIdx.x;
    const uint32_t thread = threadIdx.x;
    if (candidate_index >= candidate_count)
        return;
    McSeedGpuCandidate *candidate = &candidates[candidate_index];
    const bool inner = stage == MCSEED_GPU_SPAWN_STAGE_INNER;
    int32_t x = inner ? candidate->spawn_x : 0;
    int32_t z = inner ? candidate->spawn_z : 0;
    const size_t slot = inner && state_indices ? state_indices[candidate_index] : spawn_state_count;
    const McSeedGpuSpawnWinner *cached = NULL;
    if (slot < spawn_state_count) {
        const auto *winners = (const McSeedGpuSpawnWinner *)(
            spawn_states + spawn_state_count * config->perlin_count
        );
        if (winners[slot].candidate.seed == candidate->seed &&
            winners[slot].candidate.spawn_x == x && winners[slot].candidate.spawn_z == z)
            cached = &winners[slot];
    }
    if (cached) {
        if (cached->fitness != 0 || tables)
            mcseed_gpu_copy_perlins(
                perlins, spawn_states + slot * config->perlin_count, config->perlin_count
            );
        if (thread == 0)
            base_fitness = cached->fitness;
    } else {
        if (thread < config->perlin_count)
            mcseed_gpu_initialize_perlin(
                &perlins[thread], &config->perlins[thread], candidate->seed
            );
        __syncthreads();
        if (thread == 0)
            base_fitness = mcseed_gpu_spawn_fitness(config, perlins, x, z, UINT64_MAX);
    }
    __syncthreads();

    uint64_t fitness = base_fitness;
    if (!inner) {
        const auto outer = mcseed_gpu_search_spawn_offsets(
            config, perlins, outer_offsets, outer_count, x, z, fitness
        );
        if (outer.rank != 0) {
            x = outer_offsets[outer.rank - 1].x;
            z = outer_offsets[outer.rank - 1].z;
        }
        fitness = outer.fitness;
    }
    const auto result = mcseed_gpu_search_spawn_offsets(
        config, perlins, inner_offsets, inner_count, x, z, fitness
    );
    if (result.rank != 0) {
        x += inner_offsets[result.rank - 1].x;
        z += inner_offsets[result.rank - 1].z;
    }
    x = (x & ~15) + 8;
    z = (z & ~15) + 8;
    // Only compound biome plans retain zero winners' tables. Final disks
    // are centred on the exact CPU anchor, which is not known here.
    filter(config, cached && !cached->fitness && !tables ? nullptr : perlins, x, z);
    const size_t dst = state_offset + candidate_index;
    if (tables && dst < table_count)
        mcseed_gpu_copy_perlins(tables + dst * config->perlin_count, perlins, config->perlin_count);
    if (thread == 0) {
        candidate->spawn_x = x;
        candidate->spawn_z = z;
    }
}

__global__ static __launch_bounds__(MCSEED_GPU_SPAWN_OUTER_THREADS)
void mcseed_gpu_estimate_spawn_outer_kernel(
    McSeedGpuCandidate *candidates,
    size_t candidate_count,
    const McSeedGpuSpawnConfig *config,
    const McSeedGpuSpawnOffset *outer_offsets,
    uint32_t outer_count,
    McSeedGpuPerlinNoise *spawn_states,
    size_t spawn_state_count,
    size_t state_offset,
    bool retain_tables
)
{
    __shared__ McSeedGpuPerlinNoise perlins[MCSEED_GPU_SPAWN_MAX_PERLINS];
    __shared__ uint64_t base_fitness;
    const size_t candidate_index = blockIdx.x;
    const uint32_t thread = threadIdx.x;
    if (candidate_index >= candidate_count)
        return;
    McSeedGpuCandidate *candidate = &candidates[candidate_index];
    if (thread < config->perlin_count)
        mcseed_gpu_initialize_perlin(
            &perlins[thread], &config->perlins[thread], candidate->seed
        );
    __syncthreads();
    if (thread == 0)
        base_fitness = mcseed_gpu_spawn_fitness(config, perlins, 0, 0, UINT64_MAX);
    __syncthreads();
    const auto best = mcseed_gpu_search_spawn_offsets(
        config, perlins, outer_offsets, outer_count, 0, 0, base_fitness
    );
    if (thread == 0) {
        candidate->spawn_x = best.rank ? outer_offsets[best.rank - 1].x : 0;
        candidate->spawn_z = best.rank ? outer_offsets[best.rank - 1].z : 0;
    }

    const size_t slot = state_offset + candidate_index;
    if (spawn_states && slot < spawn_state_count) {
        // Zero is globally optimal, but a later biome scan can still use the table.
        if (best.fitness != 0 || retain_tables)
            mcseed_gpu_copy_perlins(
                spawn_states + slot * config->perlin_count, perlins, config->perlin_count
            );
        if (thread == 0) {
            auto *winners = (McSeedGpuSpawnWinner *)(
                spawn_states + spawn_state_count * config->perlin_count
            );
            winners[slot] = {*candidate, best.fitness};
        }
    }
}

#endif
