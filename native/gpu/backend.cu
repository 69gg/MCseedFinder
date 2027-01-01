#include "abi.h"

#include <stddef.h>
#include <stdint.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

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

enum {
    MCSEED_GPU_FILTER_THREADS = 256,
    MCSEED_GPU_PLAN_CACHE_BYTES = 4096,
    // Two launches only amortize their cost on sizable PCIe transfers.
    MCSEED_GPU_MIN_TRANSFER_BYTES = 64 * 1024,
};

typedef struct McSeedGpuContext {
    int32_t device;
    McSeedGpuStream stream;
    McSeedGpuStream transfer_stream;
    McSeedGpuCandidate *pinned_candidates;
    McSeedGpuCandidate *pinned_estimates;
    uint32_t *pinned_indices;
    uint8_t *pinned_matches;
    McSeedGpuStructureConfig *configs;
    McSeedGpuPredicate *predicates;
    McSeedGpuPairPredicate *pair_predicates;
    McSeedGpuBiomePlan *biomes;
    size_t biome_count;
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
    uint8_t *matches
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
    if (index >= candidate_count)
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
        for (size_t i = 0; i < biome_count; ++i) {
            const auto plan = mcseed_gpu_biome_plan(biomes[i], *spawn_config);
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
    const size_t host_stride = sizeof(*new_candidates) + sizeof(*new_matches) +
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
            mcseed_gpu_malloc((void **)&new_matches, capacity * sizeof(*new_matches)),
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
        context->pinned_matches = next;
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
    while (capacity) {
        if (mcseed_gpu_malloc((void **)&states, capacity * bytes_per_seed) == MCSEED_GPU_SUCCESS) {
            context->spawn_states = states;
            context->spawn_state_capacity = capacity;
            return;
        }
        (void)mcseed_gpu_get_last_error();
        capacity /= 2;
    }
}

static void mcseed_gpu_launch_filter(
    const McSeedGpuContext *plan, McSeedGpuStream stream,
    McSeedGpuCandidate *candidates, size_t count, uint8_t *matches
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
        plan->pair_predicates, plan->pair_predicate_count, matches
    );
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
    uint8_t *matches, size_t offset, size_t count, uint32_t stage,
    char *error, size_t error_capacity
)
{
    auto *device = context->candidates + offset;
    auto *mask = context->matches + offset;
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

    if (output) {
        const uint32_t blocks = (uint32_t)count;
        const size_t cached = context->spawn_state_generation_count;
        if (stage == MCSEED_GPU_SPAWN_STAGE_OUTER) {
            mcseed_gpu_estimate_spawn_outer_kernel<<<
                blocks, MCSEED_GPU_SPAWN_OUTER_THREADS, 0, stream
            >>>(
                device, count, context->spawn_config, context->outer_spawn_offsets,
                context->outer_spawn_offset_count, context->spawn_states, cached, offset
            );
        } else {
            mcseed_gpu_estimate_spawn_kernel<<<
                blocks, MCSEED_GPU_SPAWN_BLOCK_THREADS, 0, stream
            >>>(
                device, count, context->spawn_config, context->outer_spawn_offsets,
                context->outer_spawn_offset_count, context->inner_spawn_offsets,
                context->inner_spawn_offset_count, stage, slots, context->spawn_states, cached
            );
        }
        if (!mcseed_gpu_check(mcseed_gpu_get_last_error(), error, error_capacity,
                "launch GPU spawn estimation kernel"))
            return 0;
    }
    if (plan) {
        bool placement = plan->predicate_count || plan->pair_predicate_count;
        if (placement)
            mcseed_gpu_launch_filter(plan, stream, device, count, mask);
        for (size_t i = 0; i < plan->biome_count; ++i) {
            mcseed_gpu_biome_kernel<<<(unsigned)count, MCSEED_BIOME_THREADS, 0, stream>>>(
                device, plan->spawn_config, plan->biomes + i, placement || i != 0, mask
            );
            if (!mcseed_gpu_check(mcseed_gpu_get_last_error(), error, error_capacity,
                    "launch GPU biome filter kernel"))
                return 0;
        }
        if (!mcseed_gpu_check(mcseed_gpu_get_last_error(), error, error_capacity,
                "launch GPU prefilter kernel") ||
            !mcseed_gpu_check(mcseed_gpu_copy(
                matches + offset, mask, count, MCSEED_GPU_COPY_DEVICE_TO_HOST, stream
            ), error, error_capacity, "download GPU prefilter results"))
            return 0;
    }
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
    size_t error_capacity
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

    if (stage == MCSEED_GPU_SPAWN_STAGE_OUTER) {
        mcseed_gpu_try_reserve_spawn_states(context, candidate_count);
        // Kernels recompute uncached slots using the original outer anchor.
        context->spawn_state_generation_count = context->spawn_state_capacity < candidate_count
            ? context->spawn_state_capacity : candidate_count;
    }
    if (!context->spawn_state_generation_count)
        state_indices = NULL;

    const bool pinned = context->pinned_candidates != NULL;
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
            if (state_indices)
                memcpy(context->pinned_indices + offset, state_indices + offset, count * sizeof(*state_indices));
        }
        ok = mcseed_gpu_enqueue(
            context, plan, lane ? context->transfer_stream : primary,
            pinned ? context->pinned_candidates : candidates,
            pinned && state_indices ? context->pinned_indices : state_indices,
            pinned && estimates ? context->pinned_estimates : estimates,
            pinned && matches ? context->pinned_matches : matches,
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
        return -5;
    }
    if (pinned && matches)
        memcpy(matches, context->pinned_matches, candidate_count);
    if (pinned && estimates)
        memcpy(estimates, context->pinned_estimates, bytes);
    return 0;
}

extern "C" int32_t mcseed_gpu_filter(
    McSeedGpuContext *context, const McSeedGpuCandidate *candidates,
    size_t candidate_count, uint8_t *matches, char *error, size_t error_capacity
)
{
    return mcseed_gpu_run_batch(
        context, candidates, NULL, candidate_count, NULL, MCSEED_GPU_SPAWN_STAGE_FULL,
        context, matches, error, error_capacity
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
