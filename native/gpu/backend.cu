#include "abi.h"

#include <stddef.h>
#include <stdint.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <algorithm>

#if defined(MCSEED_GPU_HIP) && defined(MCSEED_GPU_CUDA)
#error "MCSEED_GPU_HIP and MCSEED_GPU_CUDA are mutually exclusive"
#elif defined(MCSEED_GPU_HIP)
#include <hip/hip_runtime.h>
typedef hipError_t McSeedGpuError;
typedef hipStream_t McSeedGpuStream;
#define MCSEED_GPU_SUCCESS hipSuccess
#define mcseed_gpu_get_device_count hipGetDeviceCount
#define mcseed_gpu_get_device_properties hipGetDeviceProperties
#define mcseed_gpu_set_device hipSetDevice
#define mcseed_gpu_mem_info hipMemGetInfo
#define mcseed_gpu_malloc hipMalloc
#define mcseed_gpu_free hipFree
#define mcseed_gpu_host_alloc hipHostMalloc
#define mcseed_gpu_host_free hipHostFree
#define mcseed_gpu_memcpy_async hipMemcpyAsync
#define mcseed_gpu_memcpy hipMemcpy
#define mcseed_gpu_stream_create hipStreamCreate
#define mcseed_gpu_stream_destroy hipStreamDestroy
#define mcseed_gpu_stream_synchronize hipStreamSynchronize
#define mcseed_gpu_get_last_error hipGetLastError
#define mcseed_gpu_error_string hipGetErrorString
#define MCSEED_GPU_COPY_HOST_TO_DEVICE hipMemcpyHostToDevice
#define MCSEED_GPU_COPY_DEVICE_TO_HOST hipMemcpyDeviceToHost
#define MCSEED_GPU_BACKEND_NAME "rocm"
#elif defined(MCSEED_GPU_CUDA)
#include <cuda_runtime.h>
typedef cudaError_t McSeedGpuError;
typedef cudaStream_t McSeedGpuStream;
#define MCSEED_GPU_SUCCESS cudaSuccess
#define mcseed_gpu_get_device_count cudaGetDeviceCount
#define mcseed_gpu_get_device_properties cudaGetDeviceProperties
#define mcseed_gpu_set_device cudaSetDevice
#define mcseed_gpu_mem_info cudaMemGetInfo
#define mcseed_gpu_malloc cudaMalloc
#define mcseed_gpu_free cudaFree
#define mcseed_gpu_host_alloc cudaHostAlloc
#define mcseed_gpu_host_free cudaFreeHost
#define mcseed_gpu_memcpy_async cudaMemcpyAsync
#define mcseed_gpu_memcpy cudaMemcpy
#define mcseed_gpu_stream_create cudaStreamCreate
#define mcseed_gpu_stream_destroy cudaStreamDestroy
#define mcseed_gpu_stream_synchronize cudaStreamSynchronize
#define mcseed_gpu_get_last_error cudaGetLastError
#define mcseed_gpu_error_string cudaGetErrorString
#define MCSEED_GPU_COPY_HOST_TO_DEVICE cudaMemcpyHostToDevice
#define MCSEED_GPU_COPY_DEVICE_TO_HOST cudaMemcpyDeviceToHost
#define MCSEED_GPU_BACKEND_NAME "cuda"
#else
#error "Define exactly one of MCSEED_GPU_HIP or MCSEED_GPU_CUDA"
#endif

#include "placement.h"
#include "spawn.h"
#include "biome.h"

// Each octave normally consumes six Java draws for its offsets and 256
// for the shuffle. Initialize all 40 in parallel. If nextInt rejects even
// once, subsequent starting states may be wrong: keep the entire seed.
MCSEED_GPU_DEVICE_INLINE bool mcseed_gpu_end_noise(
    McSeedGpuPerlinNoise &p, uint64_t seed, unsigned offset
)
{
    uint64_t rng = mcseed_gpu_java_skip(mcseed_gpu_java_set_seed(seed), offset);
    p.x_offset = 256 * mcseed_gpu_java_next_double(&rng);
    p.y_fraction = 256 * mcseed_gpu_java_next_double(&rng);
    p.z_offset = 256 * mcseed_gpu_java_next_double(&rng);
    auto *d = p.permutation;
    for (int i = 0; i < 256; ++i) d[i] = (uint8_t)i;
    for (int i = 0; i < 255; ++i) {
        int n = 256-i;
        unsigned bits = mcseed_gpu_java_next(&rng, 31);
        unsigned v = bits % n;
        if ((n & (n-1)) == 0) v = (unsigned)(((uint64_t)bits*n) >> 31);
        else if (bits-v+n-1 > INT32_MAX) return false;
        uint8_t tmp = d[i];
        d[i] = d[i+v];
        d[i+v] = tmp;
    }
    d[256] = d[0];
    return true;
}

MCSEED_GPU_DEVICE_INLINE double mcseed_gpu_end_sample(
    const McSeedGpuPerlinNoise &p, double x, double z, int k, double step, double shift
)
{
    double dy = k*step;
    double y = dy + p.y_fraction;
    double section = floor(y);
    y -= section;
    double smooth = y*y*y * (y*(y*6-15)+10);
    y -= floor(fmin(dy, y)/step + shift)*step;
    return mcseed_gpu_perlin_lattice(&p, x, y, z, (uint8_t)(int)section, smooth);
}

// Bound end_surface at a density vertex. After eight limit octaves each
// remaining geometric sum weighs < 0.5. Both gradient components have
// magnitude <= 1. Include the CPU's possible -128 early return as well.
MCSEED_GPU_DEVICE_INLINE double mcseed_gpu_end_upper(
    const McSeedGpuPerlinNoise *p, int x, int k, int z, double shift
)
{
    const double sx = 684.412 * 2, sy = 684.412;
    double a = 0, b = 0, t = 0.5;
    double scale = 1./32768, amp = 64;
    for (int i = 15; i >= 8; --i, scale *= 2, amp *= 0.5) {
        double dx = x*sx*scale, dz = z*sx*scale, step = sy*scale;
        a += mcseed_gpu_end_sample(p[i], dx, dz, k, step, shift)*amp;
        b += mcseed_gpu_end_sample(p[16+i], dx, dz, k, step, shift)*amp;
        if (a-amp > 128 && b-amp > 128) return 128;
        if (a+amp < -128 && b+amp < -128) return -128;
    }
    scale = 1./128;
    amp = 0.05*128;
    for (int i = 7; i >= 0; --i, scale *= 2, amp *= 0.5) {
        t += mcseed_gpu_end_sample(p[32+i], x*(sx/80)*scale, z*(sx/80)*scale,
            k, sy/160*scale, shift)*amp;
        if (t-amp > 1 || t+amp < 0) break;
    }
    return fmax(-128., mcseed_gpu_lerp(fmin(1., fmax(0., t)), a, b) + 1.001);
}

enum { MCSEED_END_THREADS = 256, MCSEED_END_LANES = 64, MCSEED_END_TILE = MCSEED_END_THREADS / MCSEED_END_LANES };

struct McSeedEndCity {
    unsigned distance[9];
    double density[5][9];
};

// One block per retained seed. Each group cooperates on the 3x3 density
// columns of one city. Positive density at Y >= 60 requires a positive
// endpoint of a vertical interpolation at each of the four foundations.
__global__ static __launch_bounds__(MCSEED_END_THREADS)
void mcseed_gpu_end_kernel(const McSeedGpuCandidate *candidates, McSeedGpuPredicate predicate,
    McSeedGpuStructureConfig config, uint8_t *matches)
{
    __shared__ McSeedGpuPerlinNoise noise[41];
    __shared__ McSeedGpuPosition cities[MCSEED_END_THREADS];
    __shared__ McSeedEndCity tile[MCSEED_END_TILE];
    __shared__ unsigned count, found;
    const unsigned index = blockIdx.x, thread = threadIdx.x;
    if (!matches[index]) return;
    const auto &candidate = candidates[index];
    int ax, az;
    mcseed_gpu_resolve_anchor(&candidate, &predicate, &ax, &az);
    const auto xs = mcseed_gpu_region_range(&config, ax, predicate.radius);
    const auto zs = mcseed_gpu_region_range(&config, az, predicate.radius);
    int width = xs.last-xs.first+1, height = zs.last-zs.first+1;
    if ((int64_t)width*height > MCSEED_END_THREADS) return;
    if (!thread) count = found = 0;
    __syncthreads();
    bool uncertain = false;
    if (thread < (unsigned)(width*height)) {
        McSeedGpuPosition p = mcseed_gpu_large_position(&config, candidate.seed,
            xs.first+(int)thread%width, zs.first+(int)thread/width);
        int cx = p.x >> 4, cz = p.z >> 4;
        // Beyond the safe 32-bit radius leave overflow rings (removed in
        // 26.3) to the selected CPU generator. The central island is the_end.
        int64_t x = 2LL*abs(cx)+2, z = 2LL*abs(cz)+2;
        if (x*x+z*z > INT32_MAX) uncertain = true;
        else if (cx*cx+cz*cz > 4096 && mcseed_gpu_within_radius(p, ax, az, predicate.radius)
            && (predicate.anchor_kind != MCSEED_GPU_ANCHOR_END_GATEWAY ||
                mcseed_gpu_gateway_reachable(p, ax, az, predicate.radius-predicate.anchor_x)))
            cities[atomicAdd(&count, 1u)] = {cx, cz};
    }
    if (__syncthreads_or(uncertain)) return;
    if (!count) {
        if (!thread) matches[index] = 0;
        return;
    }
    // setEndSeed advances an independent Java stream by 17292 draws.
    if (thread <= 40)
        uncertain = !mcseed_gpu_end_noise(noise[thread], candidate.seed,
            thread == 40 ? 17292 : thread*262);
    if (__syncthreads_or(uncertain)) return;
    const unsigned lane = thread % MCSEED_END_LANES;
    const unsigned group = thread / MCSEED_END_LANES;
    auto &city = tile[group];
    const bool legacy = config.reserved == MCSEED_GPU_END_LEGACY;
    const bool shifted = config.reserved == MCSEED_GPU_END_MODERN || config.reserved == MCSEED_GPU_END_118;
    const double shift = shifted ? (double)1.e-7f : 0;
    for (unsigned start = 0; start < count; start += MCSEED_END_TILE) {
        const bool active = start+group < count;
        const auto c = active ? cities[start+group] : McSeedGpuPosition{0,0};
        if (lane < 9) city.distance[lane] = UINT32_MAX;
        __syncthreads();
        // A viable biome needs a centre with weighted distance <= 100.
        // Its slope is at most 21, so all nine columns have distance <=
        // 100+21*sqrt(2). Any closer centre has slope >= 9, hence lies
        // within +/-8 chunks of a column. Negative coordinates use the
        // same 2*c+1 half-chunk centre as mapEndBiome.
        for (int i = lane; active && i < 18*18; i += MCSEED_END_LANES) {
            int dx = i%18-8, dz = i/18-8;
            int x = c.x+dx, z = c.z+dz;
            if (x*x+z*z <= 4096 || !mcseed_gpu_end_island(noise[40].permutation, x, z)) continue;
            int slope = (uint64_t)(fabsf((float)x)*3439.f + fabsf((float)z)*147.f) % 13 + 9;
            for (int j = 0; j < 9; ++j) {
                int u = 2*dx-j%3, v = 2*dz-j/3;
                atomicMin(&city.distance[j], (unsigned)((u*u+v*v)*slope*slope));
            }
        }
        __syncthreads();
        bool viable = active && city.distance[4] <= 10000;
        if (viable && lane < 9*(4+legacy)) {
            int j = lane%9, k = 15-legacy+lane/9;
            double depth = fminf(80.f, 100.f-sqrtf((float)city.distance[j]))-8.f;
            double value = depth + mcseed_gpu_end_upper(noise, 2*c.x+j%3, k, 2*c.z+j/3, shift);
            city.density[k-14][j] = mcseed_gpu_lerp(k <= 14 ? 1. : (78-k)/64., -3000., value);
        }
        __syncthreads();
        if (viable && lane < 4) {
            uint64_t local = (uint64_t)c.x + (uint64_t)c.z*10387313;
            uint64_t rng = config.reserved == MCSEED_GPU_END_MODERN
                ? mcseed_gpu_chunk_random(candidate.seed, c.x, c.z)
                : mcseed_gpu_java_set_seed(legacy ? (uint64_t)(int32_t)local : local);
            int rot = mcseed_gpu_java_next_int(&rng, 4);
            int x = 7 + ((lane & 1) ? (rot == 1 || rot == 2 ? -5 : 5) : 0);
            int z = 7 + legacy + ((lane & 2) ? (rot >= 2 ? -5 : 5) : 0);
            bool high = false;
            double below = 0;
            for (int k = 1-legacy; k <= 4; ++k) {
                const double *s = city.density[k] + (z/8)*3 + x/8;
                double lo = mcseed_gpu_lerp((x&7)/8., s[0], s[1]);
                double hi = mcseed_gpu_lerp((x&7)/8., s[3], s[4]);
                double value = mcseed_gpu_lerp((z&7)/8., lo, hi);
                // ChunkPrimer checks Y=59 in the next Z column through 1.12.
                if (k == 0) below = value;
                else {
                    high |= value >= -0.001;
                    if (legacy && k == 1) high |= mcseed_gpu_lerp(0.75, below, value) >= -0.001;
                }
            }
            if (!high) atomicExch(&city.distance[4], UINT32_MAX);
        }
        __syncthreads();
        if (viable && !lane && city.distance[4] <= 10000) atomicAdd(&found, 1u);
        __syncthreads();
        if (found >= predicate.minimum) return;
    }
    if (!thread) matches[index] = 0;
}

enum {
    MCSEED_GPU_FILTER_THREADS = 256,
    MCSEED_GPU_PLAN_CACHE_BYTES = 4096,
    // Two launches only amortize their cost on sizable PCIe transfers.
    MCSEED_GPU_MIN_TRANSFER_BYTES = 64 * 1024,
};

struct McSeedGpuTableSlot {
    uint64_t seed;
    uint32_t slot;
};

typedef struct McSeedGpuContext {
    int32_t device;
    McSeedGpuStream stream;
    McSeedGpuStream transfer_stream;
    McSeedGpuCandidate *pinned_candidates;
    McSeedGpuCandidate *pinned_estimates;
    uint32_t *pinned_indices;
    uint32_t *pinned_grids;
    uint8_t *pinned_matches;
    McSeedGpuStructureConfig *configs;
    McSeedGpuStructureConfig end_config;
    McSeedGpuPredicate end_predicate;
    McSeedGpuPredicate *predicates;
    McSeedGpuPairPredicate *pair_predicates;
    McSeedGpuBiomePlan *biomes;
    McSeedGpuTerrain *terrain;
    uint64_t biome_perlins;
    size_t grid_words, grid_index;
    size_t biome_count;
    unsigned surface_tiles;
    bool spawn_climate;
    McSeedGpuSpawnConfig *spawn_config;
    McSeedGpuSpawnOffset *outer_spawn_offsets;
    McSeedGpuSpawnOffset *inner_spawn_offsets;
    McSeedGpuCandidate *candidates;
    uint8_t *matches;
    uint32_t *spawn_state_indices;
    McSeedGpuPerlinNoise *spawn_states;
    size_t config_count;
    size_t predicate_count;
    size_t pair_predicate_count;
    uint32_t outer_spawn_offset_count;
    uint32_t inner_spawn_offset_count;
    size_t cache_stride;
    size_t batch_limit;
    size_t cache_bytes;
    size_t candidate_capacity;
    size_t spawn_state_capacity;
    size_t spawn_state_generation_count;
    // Surface refinement compacts and reorders candidates. The sorted
    // host index maps the surviving seeds back to their device tables.
    McSeedGpuTableSlot *table_index;
    McSeedGpuPerlinNoise *tables;
    size_t table_count;
    size_t table_stride;
} McSeedGpuContext;

static void mcseed_gpu_write_error(
    char *error,
    size_t error_capacity,
    const char *operation,
    McSeedGpuError status
)
{
    if (!error || error_capacity == 0)
        return;
    snprintf(
        error,
        error_capacity,
        "%s: %s",
        operation,
        mcseed_gpu_error_string(status)
    );
}

static int mcseed_gpu_check(
    McSeedGpuError status,
    char *error,
    size_t error_capacity,
    const char *operation
)
{
    if (status == MCSEED_GPU_SUCCESS)
        return 1;
    mcseed_gpu_write_error(error, error_capacity, operation, status);
    return 0;
}

__global__ static __launch_bounds__(MCSEED_GPU_FILTER_THREADS)
void mcseed_gpu_prefilter_kernel(
    const McSeedGpuCandidate *candidates,
    size_t candidate_count,
    const McSeedGpuStructureConfig *configs,
    size_t cached_config_count,
    const McSeedGpuPredicate *predicates,
    size_t predicate_count,
    const McSeedGpuPairPredicate *pair_predicates,
    size_t pair_predicate_count,
    uint8_t *matches, bool intersect
)
{
    // The ABI sizes are multiples of eight, including the config table.
    extern __shared__ uint64_t plan_storage[];
    if (cached_config_count) {
        auto *local_configs = (McSeedGpuStructureConfig *)plan_storage;
        auto *local_predicates = (McSeedGpuPredicate *)(local_configs + cached_config_count);
        auto *local_pairs = (McSeedGpuPairPredicate *)(local_predicates + predicate_count);
        for (size_t i = threadIdx.x; i < cached_config_count; i += blockDim.x)
            local_configs[i] = configs[i];
        for (size_t i = threadIdx.x; i < predicate_count; i += blockDim.x)
            local_predicates[i] = predicates[i];
        for (size_t i = threadIdx.x; i < pair_predicate_count; i += blockDim.x)
            local_pairs[i] = pair_predicates[i];
        __syncthreads();
        configs = local_configs;
        predicates = local_predicates;
        pair_predicates = local_pairs;
    }
    size_t index = (size_t)blockIdx.x * blockDim.x + threadIdx.x;
    if (index >= candidate_count || (intersect && !matches[index]))
        return;
    int matched = predicate_count == 0 || mcseed_gpu_candidate_matches(
        &candidates[index], configs, predicates, predicate_count
    );
    if (matched && pair_predicate_count != 0)
        matched = mcseed_gpu_candidate_matches_pairs(
            &candidates[index], configs, pair_predicates, pair_predicate_count
        );
    matches[index] = (uint8_t)matched;
}

extern "C" const char *mcseed_gpu_backend_name(void)
{
    return MCSEED_GPU_BACKEND_NAME;
}

extern "C" int32_t mcseed_gpu_device_count(
    int32_t *count,
    char *error,
    size_t error_capacity
)
{
    int devices = 0;
    if (!count)
        return -1;
    if (!mcseed_gpu_check(
            mcseed_gpu_get_device_count(&devices),
            error,
            error_capacity,
            "query GPU device count"
        ))
        return -2;
    *count = devices;
    return 0;
}

extern "C" int32_t mcseed_gpu_device_name(
    int32_t device,
    char *name,
    size_t name_capacity,
    char *error,
    size_t error_capacity
)
{
#if defined(MCSEED_GPU_HIP)
    hipDeviceProp_t properties;
#else
    cudaDeviceProp properties;
#endif
    if (!name || name_capacity == 0)
        return -1;
    if (!mcseed_gpu_check(
            mcseed_gpu_get_device_properties(&properties, device),
            error,
            error_capacity,
            "query GPU device properties"
        ))
        return -2;
    snprintf(name, name_capacity, "%s", properties.name);
    return 0;
}

static void mcseed_gpu_context_cleanup(McSeedGpuContext *context)
{
    if (!context)
        return;
    (void)mcseed_gpu_set_device(context->device);
    if (context->stream)
        (void)mcseed_gpu_stream_synchronize(context->stream);
    if (context->transfer_stream) {
        (void)mcseed_gpu_stream_synchronize(context->transfer_stream);
        (void)mcseed_gpu_stream_destroy(context->transfer_stream);
    }
    if (context->pinned_candidates)
        (void)mcseed_gpu_host_free(context->pinned_candidates);
    if (context->candidates)
        (void)mcseed_gpu_free(context->candidates);
    if (context->matches)
        (void)mcseed_gpu_free(context->matches);
    if (context->spawn_state_indices)
        (void)mcseed_gpu_free(context->spawn_state_indices);
    if (context->spawn_states)
        (void)mcseed_gpu_free(context->spawn_states);
    if (context->configs)
        (void)mcseed_gpu_free(context->configs);
    if (context->predicates)
        (void)mcseed_gpu_free(context->predicates);
    if (context->pair_predicates)
        (void)mcseed_gpu_free(context->pair_predicates);
    free(context->table_index);
    if (context->terrain)
        (void)mcseed_gpu_free(context->terrain);
    if (context->biomes)
        (void)mcseed_gpu_free(context->biomes);
    if (context->spawn_config)
        (void)mcseed_gpu_free(context->spawn_config);
    if (context->outer_spawn_offsets)
        (void)mcseed_gpu_free(context->outer_spawn_offsets);
    if (context->inner_spawn_offsets)
        (void)mcseed_gpu_free(context->inner_spawn_offsets);
    if (context->stream)
        (void)mcseed_gpu_stream_destroy(context->stream);
    free(context);
}

static uint32_t mcseed_gpu_build_spawn_offsets(
    McSeedGpuSpawnOffset *offsets,
    uint32_t capacity,
    uint32_t maximum_radius,
    uint32_t step
)
{
    const double full_turn = 3.14159265358979323846 * 2.0;
    float radius;
    float angle = 0.0F;
    uint32_t count = 0;
    if (!offsets || step == 0)
        return 0;
    radius = (float)step;
    while (radius <= (float)maximum_radius) {
        if (count == capacity)
            return 0;
        offsets[count].x = (int32_t)(sin((double)angle) * radius);
        offsets[count].z = (int32_t)(cos((double)angle) * radius);
        count++;
        angle += (float)step / radius;
        if ((double)angle > full_turn) {
            angle = 0.0F;
            radius += (float)step;
        }
    }
    return count;
}

static int mcseed_gpu_charge(
    McSeedGpuBudget *budget, size_t count, size_t stride, char *error, size_t error_capacity
)
{
    if (count > budget->remaining / stride) {
        if (error && error_capacity)
            snprintf(error, error_capacity, "GPU memory budget too small for filter plan");
        return 0;
    }
    budget->remaining -= count * stride;
    return 1;
}

static int mcseed_gpu_prepare_spawn_estimator(
    McSeedGpuContext *context,
    const McSeedGpuSpawnConfig *spawn_config,
    McSeedGpuBudget *budget,
    char *error,
    size_t error_capacity
)
{
    McSeedGpuSpawnOffset outer_offsets[MCSEED_GPU_SPAWN_MAX_OFFSETS];
    McSeedGpuSpawnOffset inner_offsets[MCSEED_GPU_SPAWN_MAX_OFFSETS];
    uint32_t outer_count;
    uint32_t inner_count;
    if (!spawn_config)
        return 1;
    if ((spawn_config->algorithm != MCSEED_GPU_SPAWN_MULTI_NOISE_ORIGIN_BIAS &&
         spawn_config->algorithm != MCSEED_GPU_SPAWN_MULTI_NOISE_QUARTIC) ||
        spawn_config->noise_count != MCSEED_GPU_SPAWN_NOISE_COUNT ||
        spawn_config->perlin_count == 0 ||
        spawn_config->perlin_count > MCSEED_GPU_SPAWN_MAX_PERLINS ||
        spawn_config->fitness_scale == 0) {
        if (error && error_capacity)
            snprintf(error, error_capacity, "GPU spawn configuration is invalid or unsupported");
        return 0;
    }
    outer_count = mcseed_gpu_build_spawn_offsets(
        outer_offsets,
        MCSEED_GPU_SPAWN_MAX_OFFSETS,
        spawn_config->outer_radius,
        spawn_config->outer_step
    );
    inner_count = mcseed_gpu_build_spawn_offsets(
        inner_offsets,
        MCSEED_GPU_SPAWN_MAX_OFFSETS,
        spawn_config->inner_radius,
        spawn_config->inner_step
    );
    if (outer_count == 0 || inner_count == 0) {
        if (error && error_capacity)
            snprintf(error, error_capacity, "GPU spawn search offset configuration is invalid");
        return 0;
    }
    if (!mcseed_gpu_charge(budget, 1, sizeof(*spawn_config), error, error_capacity) ||
        !mcseed_gpu_charge(budget, outer_count + inner_count, sizeof(*outer_offsets),
                           error, error_capacity))
        return 0;
    if (!mcseed_gpu_check(
            mcseed_gpu_malloc((void **)&context->spawn_config, sizeof(*spawn_config)),
            error,
            error_capacity,
            "allocate GPU spawn configuration"
        ) ||
        !mcseed_gpu_check(
            mcseed_gpu_malloc(
                (void **)&context->outer_spawn_offsets,
                outer_count * sizeof(*outer_offsets)
            ),
            error,
            error_capacity,
            "allocate GPU outer spawn offsets"
        ) ||
        !mcseed_gpu_check(
            mcseed_gpu_malloc(
                (void **)&context->inner_spawn_offsets,
                inner_count * sizeof(*inner_offsets)
            ),
            error,
            error_capacity,
            "allocate GPU inner spawn offsets"
        ) ||
        !mcseed_gpu_check(
            mcseed_gpu_memcpy(
                context->spawn_config,
                spawn_config,
                sizeof(*spawn_config),
                MCSEED_GPU_COPY_HOST_TO_DEVICE
            ),
            error,
            error_capacity,
            "upload GPU spawn configuration"
        ) ||
        !mcseed_gpu_check(
            mcseed_gpu_memcpy(
                context->outer_spawn_offsets,
                outer_offsets,
                outer_count * sizeof(*outer_offsets),
                MCSEED_GPU_COPY_HOST_TO_DEVICE
            ),
            error,
            error_capacity,
            "upload GPU outer spawn offsets"
        ) ||
        !mcseed_gpu_check(
            mcseed_gpu_memcpy(
                context->inner_spawn_offsets,
                inner_offsets,
                inner_count * sizeof(*inner_offsets),
                MCSEED_GPU_COPY_HOST_TO_DEVICE
            ),
            error,
            error_capacity,
            "upload GPU inner spawn offsets"
        ))
        return 0;
    context->outer_spawn_offset_count = outer_count;
    context->inner_spawn_offset_count = inner_count;
    context->cache_stride = spawn_config->perlin_count * sizeof(McSeedGpuPerlinNoise)
        + sizeof(McSeedGpuSpawnWinner);
    budget->cache_stride = context->cache_stride;
    return 1;
}

extern "C" McSeedGpuContext *mcseed_gpu_context_create(
    int32_t device,
    const McSeedGpuStructureConfig *configs,
    size_t config_count,
    const McSeedGpuPredicate *predicates,
    size_t predicate_count,
    const McSeedGpuPairPredicate *pair_predicates,
    size_t pair_predicate_count,
    const McSeedGpuSpawnConfig *spawn_config,
    const McSeedGpuBiomePredicate *biomes,
    size_t biome_count,
    McSeedGpuBudget *budget,
    char *error,
    size_t error_capacity
)
{
    McSeedGpuContext *context;
    if ((!config_count && (predicate_count || pair_predicate_count)) ||
        (config_count && !configs) ||
        (biome_count && (!biomes || !spawn_config)) ||
        (!predicates && predicate_count != 0) ||
        (!pair_predicates && pair_predicate_count != 0) ||
        (predicate_count == 0 && pair_predicate_count == 0 && !biome_count)) {
        if (error && error_capacity)
            snprintf(error, error_capacity, "GPU prefilter plan cannot be empty");
        return NULL;
    }
    if (!mcseed_gpu_charge(budget, config_count, sizeof(*configs), error, error_capacity) ||
        !mcseed_gpu_charge(budget, biome_count, sizeof(McSeedGpuBiomePlan), error, error_capacity) ||
        !mcseed_gpu_charge(budget, predicate_count, sizeof(*predicates), error, error_capacity) ||
        !mcseed_gpu_charge(budget, pair_predicate_count, sizeof(*pair_predicates), error, error_capacity))
        return NULL;
    budget->batch_stride += sizeof(McSeedGpuCandidate) + sizeof(uint8_t)
        + (spawn_config ? sizeof(uint32_t) : 0);
    context = (McSeedGpuContext *)calloc(1, sizeof(*context));
    if (!context) {
        if (error && error_capacity)
            snprintf(error, error_capacity, "failed to allocate GPU context");
        return NULL;
    }
    context->batch_limit = SIZE_MAX;
    context->cache_bytes = SIZE_MAX;
    context->device = device;
    context->config_count = config_count;
    context->predicate_count = predicate_count;
    context->pair_predicate_count = pair_predicate_count;
    context->biome_count = biome_count;
    context->spawn_climate = biome_count &&
        biomes[0].anchor_kind == MCSEED_GPU_ANCHOR_SPAWN_BIOME;
    for (size_t i = 0; i < predicate_count; ++i) {
        const auto &p = predicates[i];
        if (p.config_count != 1 || p.config_offset >= config_count) continue;
        const auto &cfg = configs[p.config_offset];
        if ((cfg.flags & MCSEED_GPU_PLACEMENT_END_DISTANCE) && cfg.reserved) {
            context->end_config = cfg;
            context->end_predicate = p;
            break;
        }
    }

    if (!mcseed_gpu_check(
            mcseed_gpu_set_device(device), error, error_capacity, "select GPU device"
        ) ||
        !mcseed_gpu_check(
            mcseed_gpu_stream_create(&context->stream),
            error,
            error_capacity,
            "create GPU stream"
        ) ||
        !mcseed_gpu_check(
            mcseed_gpu_stream_create(&context->transfer_stream),
            error,
            error_capacity,
            "create GPU transfer stream"
        )) {
        mcseed_gpu_context_cleanup(context);
        return NULL;
    }
    if (config_count && (!mcseed_gpu_check(
            mcseed_gpu_malloc((void **)&context->configs, config_count * sizeof(*configs)),
            error,
            error_capacity,
            "allocate GPU structure configs"
        ) ||
        !mcseed_gpu_check(
            mcseed_gpu_memcpy_async(
                context->configs,
                configs,
                config_count * sizeof(*configs),
                MCSEED_GPU_COPY_HOST_TO_DEVICE,
                context->stream
            ),
            error,
            error_capacity,
            "upload GPU structure configs"
        ))) {
        mcseed_gpu_context_cleanup(context);
        return NULL;
    }
    if (predicate_count != 0 &&
        (!mcseed_gpu_check(
            mcseed_gpu_malloc(
                (void **)&context->predicates,
                predicate_count * sizeof(*predicates)
            ),
            error,
            error_capacity,
            "allocate GPU predicates"
        ) ||
        !mcseed_gpu_check(
            mcseed_gpu_memcpy_async(
                context->predicates,
                predicates,
                predicate_count * sizeof(*predicates),
                MCSEED_GPU_COPY_HOST_TO_DEVICE,
                context->stream
            ),
            error,
            error_capacity,
            "upload GPU predicates"
        ))) {
        mcseed_gpu_context_cleanup(context);
        return NULL;
    }
    if (pair_predicate_count != 0 &&
        (!mcseed_gpu_check(
            mcseed_gpu_malloc(
                (void **)&context->pair_predicates,
                pair_predicate_count * sizeof(*pair_predicates)
            ),
            error,
            error_capacity,
            "allocate GPU pair predicates"
        ) ||
        !mcseed_gpu_check(
            mcseed_gpu_memcpy_async(
                context->pair_predicates,
                pair_predicates,
                pair_predicate_count * sizeof(*pair_predicates),
                MCSEED_GPU_COPY_HOST_TO_DEVICE,
                context->stream
            ),
            error,
            error_capacity,
            "upload GPU pair predicates"
        ))) {
        mcseed_gpu_context_cleanup(context);
        return NULL;
    }
    if (!mcseed_gpu_prepare_spawn_estimator(
            context, spawn_config, budget, error, error_capacity
        )) {
        mcseed_gpu_context_cleanup(context);
        return NULL;
    }
    if (biome_count) {
        if (!mcseed_gpu_check(mcseed_gpu_malloc((void **)&context->biomes,
                biome_count * sizeof(*context->biomes)), error, error_capacity,
                "allocate GPU biome predicates")) {
            mcseed_gpu_context_cleanup(context);
            return NULL;
        }
        // A prefetched outer batch may run before the current final mask.
        // Charge both regions to the same optional cache budget.
        if (biome_count > 1) {
            context->table_stride = spawn_config->perlin_count * sizeof(McSeedGpuPerlinNoise);
            context->cache_stride += context->table_stride;
            budget->cache_stride = context->cache_stride;
        }
        for (size_t i = 0; i < biome_count; ++i) {
            if (!context->grid_words && biomes[i].cave.mask_words) {
                context->grid_words = biomes[i].cave.mask_words;
                context->grid_index = i;
                budget->batch_stride += context->grid_words * sizeof(uint32_t);
            }
            if (biomes[i].cave.count && !context->terrain) {
                McSeedGpuTerrain terrain;
                if (!mcseed_gpu_cave_terrain(biomes[i].cave.version_id, &terrain) ||
                    !mcseed_gpu_charge(budget, 1, sizeof(terrain), error, error_capacity) ||
                    !mcseed_gpu_check(mcseed_gpu_malloc((void **)&context->terrain, sizeof(terrain)),
                        error, error_capacity, "allocate GPU terrain spline") ||
                    !mcseed_gpu_check(mcseed_gpu_memcpy(context->terrain, &terrain, sizeof(terrain),
                        MCSEED_GPU_COPY_HOST_TO_DEVICE), error, error_capacity, "upload GPU terrain spline")) {
                    mcseed_gpu_context_cleanup(context);
                    return NULL;
                }
            }
            if (biome_count == 1 && !biomes[i].cave.count) {
                unsigned side = std::min<unsigned>(MCSEED_BIOME_THREADS,
                    biomes[i].radius / (2 * MCSEED_TILE_QUARTS) + 1);
                context->surface_tiles = side * side;
            }
            auto plan = mcseed_gpu_biome_plan(biomes[i], *spawn_config);
            if (i >= context->spawn_climate)
                context->biome_perlins |= plan.perlin_mask;
            if (i && biomes[i].cave.count && biomes[i-1].cave.count) {
                const auto &a = biomes[i-1], &b = biomes[i];
                plan.reuse_vertices = a.anchor_kind == b.anchor_kind && a.anchor_x == b.anchor_x &&
                    a.anchor_z == b.anchor_z && a.radius == b.radius;
            }
            if (!mcseed_gpu_check(mcseed_gpu_memcpy(context->biomes + i, &plan, sizeof(plan),
                    MCSEED_GPU_COPY_HOST_TO_DEVICE), error, error_capacity,
                    "upload GPU biome predicates")) {
                mcseed_gpu_context_cleanup(context);
                return NULL;
            }
        }
    }
    if (!mcseed_gpu_check(
            mcseed_gpu_stream_synchronize(context->stream),
            error,
            error_capacity,
            "synchronize GPU condition setup"
        )) {
        mcseed_gpu_context_cleanup(context);
        return NULL;
    }
    return context;
}

extern "C" void mcseed_gpu_context_destroy(McSeedGpuContext *context)
{
    mcseed_gpu_context_cleanup(context);
}

// Called after uploading every plan, before the first batch. Only the primary
// context owns a spawn cache. All contexts may grow their staging buffers.
extern "C" size_t mcseed_gpu_configure_memory(
    McSeedGpuContext **contexts, size_t count, McSeedGpuBudget budget, size_t requested
)
{
    size_t available, total;
    if (mcseed_gpu_mem_info(&available, &total) == MCSEED_GPU_SUCCESS) {
        if (available < budget.remaining)
            budget.remaining = available;
    } else {
        (void)mcseed_gpu_get_last_error();
    }
    const size_t limit = budget.remaining / budget.batch_stride;
    const size_t batch = requested < limit ? requested : limit;
    for (size_t i = 0; i < count; ++i) {
        contexts[i]->batch_limit = batch;
        if (contexts[i]->cache_stride)
            contexts[i]->cache_bytes = budget.remaining - batch * budget.batch_stride;
    }
    return batch;
}

static int mcseed_gpu_reserve_candidates(
    McSeedGpuContext *context,
    size_t candidate_count,
    char *error,
    size_t error_capacity
)
{
    size_t capacity;
    McSeedGpuCandidate *new_candidates = NULL;
    uint8_t *new_matches = NULL;
    uint32_t *new_state_indices = NULL;
    if (candidate_count <= context->candidate_capacity)
        return 1;
    if (candidate_count > context->batch_limit) {
        if (error && error_capacity)
            snprintf(error, error_capacity, "GPU batch exceeds memory budget");
        return 0;
    }
    capacity = context->candidate_capacity ? context->candidate_capacity : 4096;
    while (capacity < candidate_count) {
        if (capacity > SIZE_MAX / 2) {
            if (error && error_capacity)
                snprintf(error, error_capacity, "GPU candidate batch size overflow");
            return 0;
        }
        capacity *= 2;
    }
    if (capacity > context->batch_limit)
        capacity = context->batch_limit;
    const size_t result_stride = sizeof(*new_matches) + context->grid_words * sizeof(uint32_t);
    const size_t host_stride = sizeof(*new_candidates) + result_stride +
        (context->spawn_config ? sizeof(*new_candidates) + sizeof(*new_state_indices) : 0);
    if (capacity > SIZE_MAX / host_stride)
        return 0;
    // Streams were drained by the previous call. Release before growth to
    // avoid temporarily charging both the old and new buffers.
    if (context->candidates)
        (void)mcseed_gpu_free(context->candidates);
    if (context->matches)
        (void)mcseed_gpu_free(context->matches);
    if (context->spawn_state_indices)
        (void)mcseed_gpu_free(context->spawn_state_indices);
    context->candidates = NULL;
    context->matches = NULL;
    context->spawn_state_indices = NULL;
    context->candidate_capacity = 0;
    if (!mcseed_gpu_check(
            mcseed_gpu_malloc((void **)&new_candidates, capacity * sizeof(*new_candidates)),
            error,
            error_capacity,
            "allocate GPU candidate buffer"
        ))
        return 0;
    if (!mcseed_gpu_check(
            mcseed_gpu_malloc((void **)&new_matches, capacity * result_stride),
            error,
            error_capacity,
            "allocate GPU result buffer"
        )) {
        (void)mcseed_gpu_free(new_candidates);
        return 0;
    }
    if (context->spawn_config && !mcseed_gpu_check(
            mcseed_gpu_malloc(
                (void **)&new_state_indices,
                capacity * sizeof(*new_state_indices)
            ),
            error,
            error_capacity,
            "allocate GPU spawn state index buffer"
        )) {
        (void)mcseed_gpu_free(new_candidates);
        (void)mcseed_gpu_free(new_matches);
        return 0;
    }
    // All DMA lanes share one allocation but use disjoint slices. A pinning
    // failure leaves the caller's pageable buffers valid until both streams drain.
    if (context->pinned_candidates)
        (void)mcseed_gpu_host_free(context->pinned_candidates);
    context->pinned_candidates = NULL;
    context->pinned_estimates = NULL;
    context->pinned_indices = NULL;
    context->pinned_grids = NULL;
    context->pinned_matches = NULL;
    void *host = NULL;
    if (mcseed_gpu_host_alloc(&host, capacity * host_stride, 0) == MCSEED_GPU_SUCCESS) {
        context->pinned_candidates = (McSeedGpuCandidate *)host;
        uint8_t *next = (uint8_t *)(context->pinned_candidates + capacity);
        if (context->spawn_config) {
            context->pinned_estimates = (McSeedGpuCandidate *)next;
            context->pinned_indices = (uint32_t *)(context->pinned_estimates + capacity);
            next = (uint8_t *)(context->pinned_indices + capacity);
        }
        context->pinned_grids = (uint32_t *)next;
        context->pinned_matches = next + capacity * context->grid_words * sizeof(uint32_t);
    } else {
        (void)mcseed_gpu_get_last_error();
    }
    context->candidates = new_candidates;
    context->matches = new_matches;
    context->spawn_state_indices = new_state_indices;
    context->candidate_capacity = capacity;
    return 1;
}

static void mcseed_gpu_try_reserve_spawn_states(
    McSeedGpuContext *context,
    size_t candidate_count
)
{
    McSeedGpuPerlinNoise *states = NULL;
    const size_t bytes_per_seed = context->cache_stride;
    if (!bytes_per_seed || candidate_count <= context->spawn_state_capacity)
        return;
    // A permutation set is much larger than the input. Tiny tail batches
    // should not require the minimum staging allocation's worth of states.
    size_t capacity = 1;
    while (capacity < candidate_count)
        capacity *= 2;
    const size_t limit = context->cache_bytes / bytes_per_seed;
    if (capacity > limit)
        capacity = limit;
    if (capacity <= context->spawn_state_capacity)
        return;
    if (context->spawn_states)
        (void)mcseed_gpu_free(context->spawn_states);
    context->spawn_states = NULL;
    context->spawn_state_capacity = 0;
    context->spawn_state_generation_count = 0;
    context->table_count = 0;
    context->tables = nullptr;
    free(context->table_index);
    context->table_index = nullptr;
    while (capacity) {
        if (mcseed_gpu_malloc((void **)&states, capacity * bytes_per_seed) == MCSEED_GPU_SUCCESS) {
            context->spawn_states = states;
            context->spawn_state_capacity = capacity;
            if (context->table_stride) {
                context->table_index = (McSeedGpuTableSlot *)malloc(capacity * sizeof(McSeedGpuTableSlot));
                if (context->table_index)
                    context->tables = (McSeedGpuPerlinNoise *)((uint8_t *)states +
                        capacity * (bytes_per_seed - context->table_stride));
            }
            return;
        }
        (void)mcseed_gpu_get_last_error();
        capacity /= 2;
    }
}

static void mcseed_gpu_launch_filter(
    const McSeedGpuContext *plan, McSeedGpuStream stream,
    McSeedGpuCandidate *candidates, size_t count, uint8_t *matches, bool intersect
)
{
    const size_t bytes = plan->config_count * sizeof(*plan->configs)
        + plan->predicate_count * sizeof(*plan->predicates)
        + plan->pair_predicate_count * sizeof(*plan->pair_predicates);
    const size_t shared = bytes <= MCSEED_GPU_PLAN_CACHE_BYTES ? bytes : 0;
    const uint32_t threads = MCSEED_GPU_FILTER_THREADS;
    const uint32_t blocks = (uint32_t)((count + threads - 1) / threads);
    mcseed_gpu_prefilter_kernel<<<blocks, threads, shared, stream>>>(
        candidates, count, plan->configs, shared ? plan->config_count : 0,
        plan->predicates, plan->predicate_count,
        plan->pair_predicates, plan->pair_predicate_count, matches, intersect
    );
    if (plan->end_config.reserved && count <= INT32_MAX)
        mcseed_gpu_end_kernel<<<(unsigned)count, MCSEED_END_THREADS, 0, stream>>>(
            candidates, plan->end_predicate, plan->end_config, matches);
}

// Pageable fallback uses the default stream for both copies and kernels.
static McSeedGpuError mcseed_gpu_copy(
    void *dst, const void *src, size_t bytes,
    decltype(MCSEED_GPU_COPY_HOST_TO_DEVICE) kind, McSeedGpuStream stream
)
{
    return stream ? mcseed_gpu_memcpy_async(dst, src, bytes, kind, stream)
                  : mcseed_gpu_memcpy(dst, src, bytes, kind);
}

// Both hipcc and nvcc support triple-chevron launches. The optional filter
// reads the estimator's output on the same stream before any host round trip.
static int mcseed_gpu_enqueue(
    McSeedGpuContext *context, const McSeedGpuContext *plan, McSeedGpuStream stream,
    const McSeedGpuCandidate *input, const uint32_t *indices, McSeedGpuCandidate *output,
    uint8_t *matches, uint32_t *grids, size_t offset, size_t count, uint32_t stage,
    char *error, size_t error_capacity
)
{
    auto *device = context->candidates + offset;
    // The aligned grid slab and the byte mask share a single allocation.
    const size_t grid_bytes = context->candidate_capacity * context->grid_words * sizeof(uint32_t);
    auto *mask = context->matches + grid_bytes + offset;
    auto *grid = grids ? (uint32_t *)context->matches + offset * context->grid_words : nullptr;
    auto *slots = indices ? context->spawn_state_indices + offset : NULL;
    if (!mcseed_gpu_check(mcseed_gpu_copy(
            device, input + offset, count * sizeof(*device),
            MCSEED_GPU_COPY_HOST_TO_DEVICE, stream
        ), error, error_capacity, "upload GPU candidate seeds"))
        return 0;
    if (indices && !mcseed_gpu_check(mcseed_gpu_copy(
            slots, indices + offset, count * sizeof(*slots),
            MCSEED_GPU_COPY_HOST_TO_DEVICE, stream
        ), error, error_capacity, "upload GPU spawn state indices"))
        return 0;

    const bool climate = output && matches && context->spawn_climate &&
        stage != MCSEED_GPU_SPAWN_STAGE_OUTER;
    if (output) {
        const uint32_t blocks = (uint32_t)count;
        const size_t cached = context->spawn_state_generation_count;
        if (stage == MCSEED_GPU_SPAWN_STAGE_OUTER) {
            mcseed_gpu_estimate_spawn_outer_kernel<<<
                blocks, MCSEED_GPU_SPAWN_OUTER_THREADS, 0, stream
            >>>(
                device, count, context->spawn_config, context->outer_spawn_offsets,
                context->outer_spawn_offset_count, context->spawn_states, cached, offset,
                context->tables != nullptr
            );
        } else {
            auto estimate = [&](auto filter) {
                mcseed_gpu_estimate_spawn_kernel<<<blocks, decltype(filter)::threads, 0, stream>>>(
                    device, count, context->spawn_config, context->outer_spawn_offsets,
                    context->outer_spawn_offset_count, context->inner_spawn_offsets,
                    context->inner_spawn_offset_count, stage, slots, context->spawn_states, cached,
                    context->tables, context->spawn_state_capacity, offset, filter
                );
            };
            if (climate) estimate(McSeedGpuSpawnClimate{context->biomes, mask});
            else estimate(McSeedGpuNoClimate{});
        }
        if (!mcseed_gpu_check(mcseed_gpu_get_last_error(), error, error_capacity,
                "launch GPU spawn estimation kernel"))
            return 0;
    }
    if (plan) {
        bool placement = plan->predicate_count || plan->pair_predicate_count;
        if (placement)
            mcseed_gpu_launch_filter(plan, stream, device, count, mask, climate);
        const size_t first = plan->spawn_climate;
        const size_t remaining = plan->biome_count - first;
        if (remaining) {
            using Kind = McSeedGpuBiomes;
            // Small standalone surface scans can share the unused mask
            // tail between independent tiles. A split transfer
            // or an intersecting launch must keep the original byte layout.
            unsigned parts = 1;
            const size_t space = std::min<size_t>(MCSEED_BIOME_THREADS, context->candidate_capacity);
            if (plan->surface_tiles > 1 && !placement && !climate && !offset &&
                count * sizeof(*device) < MCSEED_GPU_MIN_TRANSFER_BYTES && count <= space / 2)
                parts = std::min(plan->surface_tiles, (unsigned)(space / count));
            auto scan = [&](auto kind) {
                mcseed_gpu_biome_kernel<decltype(kind)::value>
                    <<<dim3((unsigned)count, parts), MCSEED_BIOME_THREADS, 0, stream>>>(
                        device, plan->spawn_config, plan->biomes + first, remaining,
                        plan->biome_perlins, plan->terrain, placement || climate, mask,
                        grid, grid ? plan->grid_index - first : 0, plan->grid_words,
                        slots && !output && plan == context ? context->tables : nullptr, slots);
            };
            if (remaining > 1)
                scan(std::integral_constant<Kind, Kind::Multiple>{});
            else if (plan->terrain)
                scan(std::integral_constant<Kind, Kind::Cave>{});
            else
                scan(std::integral_constant<Kind, Kind::Surface>{});
            if (!mcseed_gpu_check(mcseed_gpu_get_last_error(), error, error_capacity,
                    "launch GPU biome filter kernel"))
                return 0;
            if (parts > 1)
                mcseed_gpu_merge_tiles<<<1, MCSEED_BIOME_THREADS, 0, stream>>>(mask, (unsigned)count, parts);
        }
    }
    if (plan || climate) {
        if (!mcseed_gpu_check(mcseed_gpu_get_last_error(), error, error_capacity,
                "launch GPU prefilter kernel") ||
            !mcseed_gpu_check(mcseed_gpu_copy(
                matches + offset, mask, count, MCSEED_GPU_COPY_DEVICE_TO_HOST, stream
            ), error, error_capacity, "download GPU prefilter results"))
            return 0;
    }
    if (grid && !mcseed_gpu_check(mcseed_gpu_copy(
            grids + offset * context->grid_words, grid, count * context->grid_words * sizeof(*grid),
            MCSEED_GPU_COPY_DEVICE_TO_HOST, stream
        ), error, error_capacity, "download GPU cave grids"))
        return 0;
    return !output || mcseed_gpu_check(mcseed_gpu_copy(
        output + offset, device, count * sizeof(*device),
        MCSEED_GPU_COPY_DEVICE_TO_HOST, stream
    ), error, error_capacity, "download GPU spawn estimation results");
}

static int32_t mcseed_gpu_run_batch(
    McSeedGpuContext *context,
    const McSeedGpuCandidate *candidates,
    const uint32_t *state_indices,
    size_t candidate_count,
    McSeedGpuCandidate *estimates,
    uint32_t stage,
    const McSeedGpuContext *plan,
    uint8_t *matches,
    char *error,
    size_t error_capacity,
    uint32_t *grids = nullptr
)
{
    if (!context || (plan && context->device != plan->device))
        return -1;
    if (stage == MCSEED_GPU_SPAWN_STAGE_OUTER)
        context->spawn_state_generation_count = 0;
    if (candidate_count == 0)
        return 0;
    if (!candidates || (plan && !matches) || (!plan && !estimates))
        return -1;
    if (estimates && !context->spawn_config) {
        if (error && error_capacity)
            snprintf(error, error_capacity, "GPU spawn estimation is not enabled for this context");
        return -2;
    }
    if (candidate_count > (estimates || (plan && plan->biome_count) ? (size_t)INT32_MAX :
            (size_t)INT32_MAX * MCSEED_GPU_FILTER_THREADS)) {
        if (error && error_capacity)
            snprintf(error, error_capacity, "GPU batch candidate count is too large");
        return -3;
    }
    if (!mcseed_gpu_check(
            mcseed_gpu_set_device(context->device), error, error_capacity, "select GPU device"
        ) || !mcseed_gpu_reserve_candidates(context, candidate_count, error, error_capacity))
        return -4;

    if (stage == MCSEED_GPU_SPAWN_STAGE_OUTER ||
        (estimates && context->table_stride && stage == MCSEED_GPU_SPAWN_STAGE_FULL))
        mcseed_gpu_try_reserve_spawn_states(context, candidate_count);
    if (stage == MCSEED_GPU_SPAWN_STAGE_OUTER) {
        // Kernels recompute uncached slots using the original outer anchor.
        context->spawn_state_generation_count = context->spawn_state_capacity < candidate_count
            ? context->spawn_state_capacity : candidate_count;
    }
    if (!context->spawn_state_generation_count)
        state_indices = NULL;

    const bool pinned = context->pinned_candidates != NULL;
    if (!estimates && pinned && plan == context && context->table_count) {
        const auto *begin = context->table_index;
        const auto *end = begin + context->table_count;
        for (size_t i = 0; i < candidate_count; ++i) {
            const uint64_t seed = candidates[i].seed;
            auto *it = std::lower_bound(begin, end, seed,
                [](const McSeedGpuTableSlot &a, uint64_t b) { return a.seed < b; });
            context->pinned_indices[i] = it != end && it->seed == seed ? it->slot : UINT32_MAX;
        }
        state_indices = context->pinned_indices;
    }
    const size_t bytes = candidate_count * sizeof(*candidates);
    const McSeedGpuStream primary = pinned ? context->stream : NULL;
    const bool split = pinned && bytes >= 2 * MCSEED_GPU_MIN_TRANSFER_BYTES;
    const size_t first = split ? (candidate_count + 1) / 2 : candidate_count;
    bool ok = true;
    for (unsigned lane = 0; lane < (split ? 2u : 1u); lane++) {
        const size_t offset = lane ? first : 0;
        const size_t count = lane ? candidate_count - first : first;
        if (pinned) {
            memcpy(context->pinned_candidates + offset, candidates + offset, count * sizeof(*candidates));
            if (state_indices && state_indices != context->pinned_indices)
                memcpy(context->pinned_indices + offset, state_indices + offset, count * sizeof(*state_indices));
        }
        ok = mcseed_gpu_enqueue(
            context, plan, lane ? context->transfer_stream : primary,
            pinned ? context->pinned_candidates : candidates,
            pinned && state_indices ? context->pinned_indices : state_indices,
            pinned && estimates ? context->pinned_estimates : estimates,
            pinned && matches ? context->pinned_matches : matches,
            pinned && grids ? context->pinned_grids : grids,
            offset, count, stage, error, error_capacity
        );
        if (!ok)
            break;
    }
    // Drain even a partially submitted batch before releasing Rust borrows
    // or overwriting staging memory. Preserve the first failure.
    const auto status = mcseed_gpu_stream_synchronize(primary);
    const auto other = split ? mcseed_gpu_stream_synchronize(context->transfer_stream)
                             : MCSEED_GPU_SUCCESS;
    if (!ok || !mcseed_gpu_check(status, error, error_capacity, "synchronize GPU batch") ||
        !mcseed_gpu_check(other, error, error_capacity, "synchronize GPU transfer")) {
        context->spawn_state_generation_count = 0;
        context->table_count = 0;
        return -5;
    }
    if (estimates && stage != MCSEED_GPU_SPAWN_STAGE_OUTER && context->tables) {
        context->table_count = (std::min)(candidate_count, context->spawn_state_capacity);
        for (size_t i = 0; i < context->table_count; ++i)
            context->table_index[i] = {candidates[i].seed, (uint32_t)i};
        std::sort(context->table_index, context->table_index + context->table_count,
            [](const McSeedGpuTableSlot &a, const McSeedGpuTableSlot &b) { return a.seed < b.seed; });
    }
    if (pinned && matches)
        memcpy(matches, context->pinned_matches, candidate_count);
    if (pinned && grids)
        memcpy(grids, context->pinned_grids, candidate_count * context->grid_words * sizeof(*grids));
    if (pinned && estimates)
        memcpy(estimates, context->pinned_estimates, bytes);
    return 0;
}

extern "C" int32_t mcseed_gpu_filter(
    McSeedGpuContext *context, const McSeedGpuCandidate *candidates,
    size_t candidate_count, uint8_t *matches, uint32_t *grids, size_t grid_words,
    char *error, size_t error_capacity
)
{
    if (grids && (!context || !context->grid_words || grid_words / context->grid_words < candidate_count))
        return -1;
    return mcseed_gpu_run_batch(
        context, candidates, NULL, candidate_count, NULL, MCSEED_GPU_SPAWN_STAGE_FULL,
        context, matches, error, error_capacity, grids
    );
}

extern "C" int32_t mcseed_gpu_spawn_filter(
    McSeedGpuContext *context, const McSeedGpuContext *plan,
    McSeedGpuCandidate *candidates, const uint32_t *state_indices,
    size_t candidate_count, uint8_t *matches, char *error, size_t error_capacity
)
{
    if (!plan || (!candidates && candidate_count))
        return -1;
    // The primary context owns the climate grid. With no outer placement
    // envelope both spawn searches and its grid run in a single launch.
    if (plan == context && context->spawn_climate && !state_indices)
        return mcseed_gpu_run_batch(context, candidates, NULL, candidate_count, candidates,
            MCSEED_GPU_SPAWN_STAGE_FULL, NULL, matches, error, error_capacity);
    return mcseed_gpu_run_batch(
        context, candidates, state_indices, candidate_count, candidates,
        state_indices ? MCSEED_GPU_SPAWN_STAGE_INNER : MCSEED_GPU_SPAWN_STAGE_OUTER,
        plan, matches, error, error_capacity
    );
}

extern "C" int32_t mcseed_gpu_estimate_spawns(
    McSeedGpuContext *context,
    const McSeedGpuCandidate *candidates,
    size_t candidate_count,
    McSeedGpuCandidate *estimates,
    char *error,
    size_t error_capacity
)
{
    return mcseed_gpu_run_batch(
        context,
        candidates,
        NULL,
        candidate_count,
        estimates,
        MCSEED_GPU_SPAWN_STAGE_FULL,
        NULL,
        NULL,
        error,
        error_capacity
    );
}

extern "C" int32_t mcseed_gpu_estimate_spawn_outer(
    McSeedGpuContext *context,
    const McSeedGpuCandidate *candidates,
    size_t candidate_count,
    McSeedGpuCandidate *estimates,
    char *error,
    size_t error_capacity
)
{
    return mcseed_gpu_run_batch(
        context,
        candidates,
        NULL,
        candidate_count,
        estimates,
        MCSEED_GPU_SPAWN_STAGE_OUTER,
        NULL,
        NULL,
        error,
        error_capacity
    );
}

extern "C" int32_t mcseed_gpu_refine_cached_spawn_estimates(
    McSeedGpuContext *context,
    const McSeedGpuCandidate *candidates,
    const uint32_t *state_indices,
    size_t candidate_count,
    McSeedGpuCandidate *estimates,
    char *error,
    size_t error_capacity
)
{
    if (!state_indices && candidate_count)
        return -1;
    return mcseed_gpu_run_batch(
        context,
        candidates,
        state_indices,
        candidate_count,
        estimates,
        MCSEED_GPU_SPAWN_STAGE_INNER,
        NULL,
        NULL,
        error,
        error_capacity
    );
}
