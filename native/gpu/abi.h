#ifndef MCSEED_GPU_ABI_H
#define MCSEED_GPU_ABI_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

enum {
    MCSEED_GPU_PLACEMENT_UNSUPPORTED = 0,
    MCSEED_GPU_PLACEMENT_FEATURE = 1,
    MCSEED_GPU_PLACEMENT_LARGE = 2,
    MCSEED_GPU_PLACEMENT_OUTPOST = 3,
    MCSEED_GPU_PLACEMENT_TREASURE = 4,
    MCSEED_GPU_PLACEMENT_FORTRESS = 5,
    MCSEED_GPU_PLACEMENT_BASTION = 6,
    MCSEED_GPU_PLACEMENT_STRONGHOLD = 7,
    MCSEED_GPU_PLACEMENT_FORTRESS_115 = 8,
    MCSEED_GPU_PLACEMENT_FORTRESS_116 = 9,
    MCSEED_GPU_PLACEMENT_BASTION_116 = 10,
};

enum {
    MCSEED_GPU_PLACEMENT_END_DISTANCE = 1,
};

/* End city GPU surface profile in McSeedGpuStructureConfig.reserved.
 * Zero keeps the placement-only reference and coarse envelopes. */
enum {
    MCSEED_GPU_END_LEGACY = 1,
    MCSEED_GPU_END_PRE_117 = 2,
    MCSEED_GPU_END_MODERN = 3,
    MCSEED_GPU_END_118 = 4,
};

enum {
    MCSEED_END_GATEWAY_COUNT = 20,
    MCSEED_END_GATEWAY_RING_RADIUS = 96,
    MCSEED_END_GATEWAY_LINK_DISTANCE = 1024,
};

enum {
    MCSEED_GPU_SPAWN_UNSUPPORTED = 0,
    MCSEED_GPU_SPAWN_MULTI_NOISE_ORIGIN_BIAS = 1,
    MCSEED_GPU_SPAWN_MULTI_NOISE_QUARTIC = 2,
};

enum {
    MCSEED_GPU_SPAWN_NOISE_COUNT = 6,
    MCSEED_GPU_SPAWN_TARGET_COUNT = 7,
    MCSEED_GPU_SPAWN_MAX_PERLINS = 48,
    MCSEED_GPU_SPAWN_MAX_OFFSETS = 1024,
};

enum {
    MCSEED_GPU_ANCHOR_ORIGIN = 0,
    MCSEED_GPU_ANCHOR_SPAWN = 1,
    MCSEED_GPU_ANCHOR_NETHER_SPAWN = 2,
    MCSEED_GPU_ANCHOR_COORDINATES = 3,
    MCSEED_GPU_ANCHOR_END_GATEWAY = 4,
    /* Climate at a possible final spawn, before surface refinement. */
    MCSEED_GPU_ANCHOR_SPAWN_BIOME = 5,
};

typedef struct McSeedGpuStructureConfig {
    int32_t kind;
    /*
     * Random-spread kinds use salt/region_size/chunk_range normally.
     * STRONGHOLD uses count/distance/spread in the same three fields and
     * stores its conservative per-axis block margin in reserved.
     */
    int32_t salt;
    int32_t region_size;
    int32_t chunk_range;
    int32_t flags;
    int32_t reserved;
} McSeedGpuStructureConfig;

typedef struct McSeedGpuPredicate {
    uint32_t config_offset;
    uint32_t config_count;
    uint32_t radius;
    int32_t anchor_kind;
    int32_t anchor_x; /* For END_GATEWAY, margin already added to radius. */
    int32_t anchor_z;
    uint64_t minimum;
} McSeedGpuPredicate;

typedef struct McSeedGpuPairPredicate {
    uint32_t left_config_offset;
    uint32_t left_config_count;
    uint32_t right_config_offset;
    uint32_t right_config_count;
    uint32_t left_radius;
    uint32_t right_radius;
    uint32_t anchor_radius;
    /* Low 5 bits: 0 keeps one dimension; 3 projects left coordinates / 8.
     * High bits select grouped evaluation and the candidate-relative anchor. */
    uint32_t left_coordinate_shift;
} McSeedGpuPairPredicate;

typedef struct McSeedGpuCandidate {
    uint64_t seed;
    int32_t spawn_x;
    int32_t spawn_z;
} McSeedGpuCandidate;

/* Horizontal axes in spawn noise order after shift: T, H, C, E, W.
 * INT32_MIN/MAX denote open ends of nearest-leaf regions. */
enum { MCSEED_GPU_BIOME_AXES = MCSEED_GPU_SPAWN_NOISE_COUNT - 1 };
/* At coordinate u the fade-weighted mean squared corner distance is
 * u^2 + (1-2u)*fade(u) <= u*(1-u) <= 1/4. Gradient norm sqrt(2)
 * gives |Perlin| <= sqrt(2*3/4) by Cauchy-Schwarz. Round upwards. */
#define MCSEED_GPU_CLIMATE_BOUND 1.225
typedef struct McSeedGpuBiomeBounds {
    int32_t min_p[MCSEED_GPU_BIOME_AXES];
    int32_t max_p[MCSEED_GPU_BIOME_AXES];
} McSeedGpuBiomeBounds;

enum {
    MCSEED_GPU_CAVE_LEAVES = 8,
    MCSEED_GPU_CAVE_STEP = 4,
    MCSEED_GPU_CAVE_WORDS = 2048,
};

/* All upper bounds include their last integer. A singleton [p,p) has
 * max = p-1, so its distance is max(p-v, v-p+1), even at v = p. */
typedef struct McSeedGpuCaveLeaf {
    McSeedGpuBiomeBounds horizontal;
    int32_t depth_min;
    int32_t depth_max;
} McSeedGpuCaveLeaf;

typedef struct McSeedGpuCaveConfig {
    McSeedGpuBiomeBounds surface;
    McSeedGpuCaveLeaf leaves[MCSEED_GPU_CAVE_LEAVES];
    int32_t rounding[MCSEED_GPU_BIOME_AXES];
    int32_t qy_min;
    int32_t qy_max;
    int32_t exclusive_max;
    uint32_t count; /* zero selects the horizontal filter */
    int32_t version_id;
    int32_t biome_id; /* reuse a grid only for this exact single target */
    /* Shifted grid rows padded to 32 bits, then the first possible
     * unshifted group in the last word. Zero disables grid transfer. */
    uint32_t mask_words;
} McSeedGpuCaveConfig;

typedef struct McSeedGpuBiomePredicate {
    McSeedGpuBiomeBounds bounds;
    uint32_t radius;
    int32_t anchor_kind;
    int32_t anchor_x;
    int32_t anchor_z;
    McSeedGpuCaveConfig cave;
} McSeedGpuBiomePredicate;

/* Cubiomes terrain upload format. Flatten its pointer graph once per
 * device context. No generator pointers cross the device boundary. */
typedef struct McSeedGpuSplineKnot {
    float location, slope, value;
    int32_t child;
} McSeedGpuSplineKnot;

typedef struct McSeedGpuSpline {
    McSeedGpuSplineKnot knots[12];
    int32_t count;
} McSeedGpuSpline;

typedef struct McSeedGpuTerrain {
    McSeedGpuSpline nodes[42];
} McSeedGpuTerrain;

int32_t mcseed_gpu_cave_terrain(int32_t version_id, McSeedGpuTerrain *out);

typedef struct McSeedGpuSpawnNoise {
    uint32_t octave_a_offset;
    uint32_t octave_a_count;
    uint32_t octave_b_offset;
    uint32_t octave_b_count;
    double amplitude;
} McSeedGpuSpawnNoise;

typedef struct McSeedGpuSpawnPerlin {
    uint64_t parameter_seed_xor_lo;
    uint64_t parameter_seed_xor_hi;
    uint64_t octave_seed_xor_lo;
    uint64_t octave_seed_xor_hi;
    double amplitude;
    double lacunarity;
    uint32_t half;
    uint32_t reserved;
} McSeedGpuSpawnPerlin;

/**
 * Version-profiled description of the modern overworld spawn estimator.
 * Keeping the data outside the kernel lets future compatible profiles reuse
 * the implementation without matching on a version string in the CLI.
 */
typedef struct McSeedGpuSpawnConfig {
    uint32_t algorithm;
    uint32_t noise_count;
    uint32_t perlin_count;
    uint32_t outer_radius;
    uint32_t outer_step;
    uint32_t inner_radius;
    uint32_t inner_step;
    /* Maximum horizontal displacement caused by final chunk-centre rounding. */
    uint32_t output_rounding_radius;
    /* Distance multiplier, or squared origin divisor for quartic bias. */
    uint64_t fitness_scale;
    McSeedGpuSpawnNoise noises[MCSEED_GPU_SPAWN_NOISE_COUNT];
    McSeedGpuSpawnPerlin perlins[MCSEED_GPU_SPAWN_MAX_PERLINS];
    int64_t targets[MCSEED_GPU_SPAWN_TARGET_COUNT][2];
} McSeedGpuSpawnConfig;

#ifdef __cplusplus
static_assert(sizeof(McSeedGpuBiomePredicate) == 528, "GPU biome predicate ABI changed");
static_assert(offsetof(McSeedGpuBiomePredicate, cave) == 56, "GPU cave offset changed");
static_assert(sizeof(McSeedGpuStructureConfig) == 24, "GPU config ABI changed");
static_assert(sizeof(McSeedGpuPredicate) == 32, "GPU predicate ABI changed");
static_assert(sizeof(McSeedGpuPairPredicate) == 32, "GPU pair predicate ABI changed");
static_assert(sizeof(McSeedGpuCandidate) == 16, "GPU candidate ABI changed");
static_assert(sizeof(McSeedGpuSpawnNoise) == 24, "GPU spawn noise ABI changed");
static_assert(sizeof(McSeedGpuSpawnPerlin) == 56, "GPU spawn Perlin ABI changed");
static_assert(sizeof(McSeedGpuSpawnConfig) == 2984, "GPU spawn config ABI changed");
#else
_Static_assert(sizeof(McSeedGpuBiomePredicate) == 528, "GPU biome predicate ABI changed");
_Static_assert(offsetof(McSeedGpuBiomePredicate, cave) == 56, "GPU cave offset changed");
_Static_assert(sizeof(McSeedGpuStructureConfig) == 24, "GPU config ABI changed");
_Static_assert(sizeof(McSeedGpuPredicate) == 32, "GPU predicate ABI changed");
_Static_assert(sizeof(McSeedGpuPairPredicate) == 32, "GPU pair predicate ABI changed");
_Static_assert(sizeof(McSeedGpuCandidate) == 16, "GPU candidate ABI changed");
_Static_assert(sizeof(McSeedGpuSpawnNoise) == 24, "GPU spawn noise ABI changed");
_Static_assert(sizeof(McSeedGpuSpawnPerlin) == 56, "GPU spawn Perlin ABI changed");
_Static_assert(sizeof(McSeedGpuSpawnConfig) == 2984, "GPU spawn config ABI changed");
#endif

/** Return 1 and fill config when the selected version supports GPU spawn estimation. */
int32_t mcseed_gpu_spawn_config(int32_t version_id, McSeedGpuSpawnConfig *config);

/** Return 1 only for a nonempty target with at least one selective axis. */
int32_t mcseed_gpu_biome_bounds(int32_t version_id, const int32_t *biome_ids,
    size_t biome_count, McSeedGpuBiomeBounds *out);

/** Prepare leaf bounds for a positive Overworld radius query. Mixed
 * surface/cave targets fall back to the conservative horizontal bounds. */
int32_t mcseed_gpu_biome_config(int32_t version_id, const int32_t *biome_ids,
    size_t biome_count, int32_t y_min, int32_t y_max, uint32_t radius, McSeedGpuBiomePredicate *out);

/** Shared allocation budget during setup. Each plan debits its fixed tables.
 * The host then reserves staging space for all plans before enabling caching. */
typedef struct McSeedGpuBudget {
    size_t remaining;
    size_t batch_stride;
    size_t cache_stride;
} McSeedGpuBudget;

/** CPU implementation of the exact same conservative placement prefilter. */
void mcseed_gpu_reference_filter(
    const McSeedGpuCandidate *candidates,
    size_t candidate_count,
    const McSeedGpuStructureConfig *configs,
    size_t config_count,
    const McSeedGpuPredicate *predicates,
    size_t predicate_count,
    uint8_t *matches
);

/** CPU implementation of the pre-spawn pairwise necessary-condition filter. */
void mcseed_gpu_reference_pair_filter(
    const McSeedGpuCandidate *candidates,
    size_t candidate_count,
    const McSeedGpuStructureConfig *configs,
    size_t config_count,
    const McSeedGpuPairPredicate *predicates,
    size_t predicate_count,
    uint8_t *matches
);

#ifdef __cplusplus
}
#endif

#endif
