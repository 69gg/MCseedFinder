#ifndef MCSEED_GPU_BIOME_H
#define MCSEED_GPU_BIOME_H

#include "spawn.h"

enum {
    MCSEED_BIOME_THREADS = 256,
    MCSEED_BIOME_SIDE = 16, /* one 16x16 quart square per block iteration */
    MCSEED_GRID_STEP = 8,
    MCSEED_GRID_SIDE = 32,
    MCSEED_GRID_PAD = 2,
    MCSEED_TILE_SIDE = (MCSEED_GRID_SIDE - 1 - 2 * MCSEED_GRID_PAD)
        * MCSEED_GRID_STEP / MCSEED_BIOME_SIDE,
    MCSEED_TILE_QUARTS = MCSEED_TILE_SIDE * MCSEED_BIOME_SIDE,
};

struct McSeedGpuBiomeAxis {
    unsigned noise;
    double lo, hi;
    double grid_error;
    unsigned grid_octaves;
};

struct McSeedGpuBiomePlan {
    McSeedGpuBiomePredicate predicate;
    McSeedGpuBiomeAxis axes[MCSEED_GPU_BIOME_AXES];
    unsigned axis_count;
    uint64_t perlin_mask;
    double remaining[MCSEED_GPU_SPAWN_MAX_PERLINS];
    bool grid;
};

static McSeedGpuBiomePlan mcseed_gpu_biome_plan(
    const McSeedGpuBiomePredicate &predicate, const McSeedGpuSpawnConfig &config
)
{
    McSeedGpuBiomePlan plan = {};
    plan.predicate = predicate;
    double costs[MCSEED_GPU_BIOME_AXES];
    for (unsigned k = 0; k < config.noise_count; ++k) {
        const auto &noise = config.noises[k];
        if (k && predicate.bounds.min_p[k-1] == INT32_MIN &&
                 predicate.bounds.max_p[k-1] == INT32_MAX)
            continue;
        double bound = 0;
        double error = 0;
        unsigned grid_octaves = 0;
        // Pair A and B octaves of equal frequency before testing the tail.
        for (unsigned i = noise.octave_a_count; i-- > 0;) {
            unsigned a = noise.octave_a_offset + i;
            unsigned b = noise.octave_b_offset + i;
            plan.perlin_mask |= (1ULL << a) | (1ULL << b);
            plan.remaining[b] = bound;
            bound += MCSEED_GPU_CLIMATE_BOUND * fabs(config.perlins[b].amplitude);
            plan.remaining[a] = bound;
            bound += MCSEED_GPU_CLIMATE_BOUND * fabs(config.perlins[a].amplitude);

            // Averaging along two axes gives a face bound sqrt(2*u*u+1)
            // at distance u. Opposite faces differ by at most 1+sqrt(3).
            // Pure second derivatives <= 6*(1+sqrt(3))+4*1.875 < 24,
            // hence bilinear error <= 2*24*h*h/8.
            double h = MCSEED_GRID_STEP * config.perlins[a].lacunarity;
            double h2 = h * (337.0 / 331.0);
            if (6*h2*h2 < MCSEED_GPU_CLIMATE_BOUND) {
                if (!grid_octaves) grid_octaves = i + 1;
                error += 6 * (h*h * fabs(config.perlins[a].amplitude)
                            + h2*h2 * fabs(config.perlins[b].amplitude));
            }
        }
        if (!k) {
            plan.grid = bound * noise.amplitude * 4 + 0.01 < MCSEED_GRID_PAD * MCSEED_GRID_STEP;
            continue;
        }
        const double scale = 10000 * noise.amplitude;
        const double lo = predicate.bounds.min_p[k-1] / scale;
        const double hi = predicate.bounds.max_p[k-1] / scale;
        double cost = (fmin(hi, bound) - fmax(lo, -bound)) * noise.octave_a_count;
        unsigned j = plan.axis_count++;
        while (j && costs[j-1] > cost) {
            costs[j] = costs[j-1];
            plan.axes[j] = plan.axes[j-1];
            --j;
        }
        costs[j] = cost;
        plan.axes[j] = {k, lo, hi, error, grid_octaves};
    }
    return plan;
}

// Return different bits for the two outside half-spaces. The exported
// bounds include rounding of both the float sample and 10000.0F * sample.
template<bool Grid>
MCSEED_GPU_DEVICE_INLINE unsigned mcseed_gpu_biome_outside(
    const McSeedGpuBiomePlan *plan, const McSeedGpuBiomeAxis &axis,
    const McSeedGpuSpawnConfig *config, const McSeedGpuPerlinNoise *perlins,
    double x, double z
)
{
    const auto &noise = config->noises[axis.noise];
    const double bx = x * (337.0 / 331.0), bz = z * (337.0 / 331.0);
    const unsigned count = Grid ? axis.grid_octaves : noise.octave_a_count;
    // Preserve Cubiomes' two independent summation orders.
    double a = 0, b = 0;
    for (unsigned i = 0; i < count; ++i) {
        for (unsigned half = 0; half < 2; ++half) {
            const unsigned slot = (half ? noise.octave_b_offset : noise.octave_a_offset) + i;
            const auto &p = perlins[slot];
            double sample = p.amplitude * mcseed_gpu_sample_perlin_y0(
                &p, (half ? bx : x) * p.lacunarity, (half ? bz : z) * p.lacunarity
            );
            if (half) b += sample;
            else a += sample;
            const double value = a + b;
            // The suffix already covers every omitted high frequency,
            // including at the last interpolated octave.
            const double slack = plan->remaining[slot] + (Grid ? axis.grid_error : 0);
            if (value + slack < axis.lo) return 1;
            if (value - slack > axis.hi) return 2;
        }
    }
    return 0;
}

// The estimator already has all the octave tables in shared memory.
// Bound the full shifted domain with one grid. A rejection requires the
// entire grid to lie outside the same face, even with interpolation error.
struct McSeedGpuSpawnClimate {
    static constexpr unsigned threads = MCSEED_GPU_SPAWN_BLOCK_THREADS / 2;
    const McSeedGpuBiomePlan *plan;
    uint8_t *mask;

    MCSEED_GPU_DEVICE_INLINE void operator()(const McSeedGpuSpawnConfig *config,
        const McSeedGpuPerlinNoise *perlins, int x, int z) const
    {
        constexpr int width = 11;
        static_assert(width*width <= threads && MCSEED_GPU_SPAWN_MAX_PERLINS <= threads,
            "each grid vertex and Perlin needs a lane");
        constexpr int reach = (width/2-MCSEED_GRID_PAD)*MCSEED_GRID_STEP;
        // voronoiAccess3D chooses floor((block-2)/4) or its successor.
        // Relative to a chunk centre allow one extra quart on either side.
        bool keep = true;
        if (perlins && plan->grid && plan->predicate.radius <= 4*(reach-1)) {
            const int lane = threadIdx.x;
            int qx = (x >> 2) + (lane%width-width/2)*MCSEED_GRID_STEP;
            int qz = (z >> 2) + (lane/width-width/2)*MCSEED_GRID_STEP;
            for (unsigned i = 0; i < plan->axis_count; ++i) {
                unsigned side = lane < width*width ? mcseed_gpu_biome_outside<true>(
                    plan, plan->axes[i], config, perlins, qx, qz) : 3;
                if (__syncthreads_and(side & 1) || __syncthreads_and(side & 2)) {
                    keep = false;
                    break;
                }
            }
        }
        if (!threadIdx.x) mask[blockIdx.x] = (uint8_t)keep;
    }
};

struct McSeedGpuNoClimate {
    static constexpr unsigned threads = MCSEED_GPU_SPAWN_BLOCK_THREADS;
    MCSEED_GPU_DEVICE_INLINE void operator()(const McSeedGpuSpawnConfig *,
        const McSeedGpuPerlinNoise *, int, int) const {}
};

struct McSeedGpuBiomeScratch {
    McSeedGpuPerlinNoise perlins[MCSEED_GPU_SPAWN_MAX_PERLINS];
    uint16_t outside[MCSEED_GRID_SIDE * MCSEED_GRID_SIDE];
    unsigned rows[MCSEED_TILE_SIDE];
};

static_assert(sizeof(McSeedGpuBiomeScratch) <= 48 * 1024, "biome shared memory limit");
static_assert(MCSEED_BIOME_SIDE * MCSEED_BIOME_SIDE == MCSEED_BIOME_THREADS, "quart block");

// Bound the shifted domain first. A grid cell is excluded only when all
// four vertices lie beyond the same face even with interpolation error.
// Dilate the remaining cells by the maximum possible shift on both axes.
MCSEED_GPU_DEVICE_INLINE void mcseed_gpu_biome_grid(
    const McSeedGpuBiomePlan *plan, const McSeedGpuSpawnConfig *config,
    McSeedGpuBiomeScratch &s, int x, int z
)
{
    constexpr int side = MCSEED_GRID_SIDE;
    constexpr int pad = MCSEED_GRID_PAD;
    constexpr int span = MCSEED_BIOME_SIDE / MCSEED_GRID_STEP;
    if (threadIdx.x < MCSEED_TILE_SIDE)
        s.rows[threadIdx.x] = 0;
    for (int i = threadIdx.x; i < side*side; i += MCSEED_BIOME_THREADS) {
        int qx = x + (i % side - pad) * MCSEED_GRID_STEP;
        int qz = z + (i / side - pad) * MCSEED_GRID_STEP;
        unsigned outside = 0;
        for (unsigned j = 0; j < plan->axis_count; ++j) {
            outside |= mcseed_gpu_biome_outside<true>(
                plan, plan->axes[j], config, s.perlins, qx, qz
            ) << (2*j);
        }
        s.outside[i] = (uint16_t)outside;
    }
    __syncthreads();
    for (int i = threadIdx.x; i < side*(side-1); i += MCSEED_BIOME_THREADS) {
        int col = i % side, row = i / side;
        if (col == side-1 || (s.outside[i] & s.outside[i+1] &
                s.outside[i+side] & s.outside[i+side+1]))
            continue;
        int first = col > 2*pad ? (col - 2*pad) / span : 0;
        unsigned mask = (2U << (col / span)) - (1U << first);
        for (int r = row > 2*pad ? (row - 2*pad) / span : 0;
             r <= row / span && r < MCSEED_TILE_SIDE; ++r)
            atomicOr(&s.rows[r], mask);
    }
    __syncthreads();
}

MCSEED_GPU_DEVICE_INLINE bool mcseed_gpu_biome_cell(
    const McSeedGpuBiomePlan *plan, const McSeedGpuSpawnConfig *config,
    const McSeedGpuBiomeScratch &s, int x, int z, bool grid, int tx, int tz
)
{
    McSeedGpuSpawnSample shifted;
    mcseed_gpu_sample_spawn_shift(config, s.perlins, x, z, &shifted);
    if (grid) {
        // The dilated block mask used the worst possible shift. Now the
        // exact shifted cell is known and its four corner tests are cached.
        constexpr int pad = MCSEED_GRID_PAD * MCSEED_GRID_STEP;
        const int col = (int)((shifted.shifted_x - (tx - pad)) / MCSEED_GRID_STEP);
        const int row = (int)((shifted.shifted_z - (tz - pad)) / MCSEED_GRID_STEP);
        const int i = row * MCSEED_GRID_SIDE + col;
        if (s.outside[i] & s.outside[i+1] &
            s.outside[i+MCSEED_GRID_SIDE] & s.outside[i+MCSEED_GRID_SIDE+1])
            return false;
    }
    for (unsigned j = 0; j < plan->axis_count; ++j)
        if (mcseed_gpu_biome_outside<false>(
                plan, plan->axes[j], config, s.perlins, shifted.shifted_x, shifted.shifted_z))
            return false;
    return true;
}

MCSEED_GPU_DEVICE_INLINE int64_t mcseed_gpu_quart_distance(int q, int anchor)
{
    const int delta = q * 4 - anchor;
    return delta > 0 ? delta : delta < -3 ? -delta - 3 : 0;
}

#if defined(MCSEED_GPU_CUDA)
__global__ static __launch_bounds__(MCSEED_BIOME_THREADS, 2)
#else
__global__ static __launch_bounds__(MCSEED_BIOME_THREADS)
#endif
void mcseed_gpu_biome_kernel(
    const McSeedGpuCandidate *candidates, const McSeedGpuSpawnConfig *config,
    const McSeedGpuBiomePlan *plan, bool intersect, uint8_t *matches
)
{
    __shared__ McSeedGpuBiomeScratch s;
    const unsigned index = blockIdx.x, lane = threadIdx.x;
    if (intersect && !matches[index])
        return;
    const auto &candidate = candidates[index];
    if (lane < config->perlin_count && ((plan->perlin_mask >> lane) & 1))
        mcseed_gpu_initialize_perlin(&s.perlins[lane], &config->perlins[lane], candidate.seed);
    __syncthreads();
    const auto &p = plan->predicate;
    const int x = p.anchor_kind == MCSEED_GPU_ANCHOR_SPAWN ? candidate.spawn_x : p.anchor_x;
    const int z = p.anchor_kind == MCSEED_GPU_ANCHOR_SPAWN ? candidate.spawn_z : p.anchor_z;
    const int radius = (int)p.radius;
    const int xmax = (x + radius) >> 2, zmax = (z + radius) >> 2;
    for (int tz = (z - radius) >> 2; tz <= zmax; tz += MCSEED_TILE_QUARTS) {
        for (int tx = (x - radius) >> 2; tx <= xmax; tx += MCSEED_TILE_QUARTS) {
            bool grid = plan->grid && radius >= MCSEED_TILE_QUARTS / 2;
            if (grid)
                mcseed_gpu_biome_grid(plan, config, s, tx, tz);
            for (int row = 0; row < MCSEED_TILE_SIDE; ++row) {
                if (tz + row * MCSEED_BIOME_SIDE > zmax) break;
                const int qz = tz + row * MCSEED_BIOME_SIDE + (int)lane / MCSEED_BIOME_SIDE;
                unsigned mask = grid ? s.rows[row] : ~0U;
                for (int col = 0; col < MCSEED_TILE_SIDE && mask; ++col, mask >>= 1) {
                    if (tx + col * MCSEED_BIOME_SIDE > xmax) break;
                    if (!(mask & 1)) continue;
                    const int qx = tx + col * MCSEED_BIOME_SIDE + (int)lane % MCSEED_BIOME_SIDE;
                    int64_t dx = mcseed_gpu_quart_distance(qx, x);
                    int64_t dz = mcseed_gpu_quart_distance(qz, z);
                    bool hit = dx*dx + dz*dz <= (int64_t)radius * radius &&
                        mcseed_gpu_biome_cell(plan, config, s, qx, qz, grid, tx, tz);
                    if (__syncthreads_or(hit)) {
                        if (!lane) matches[index] = 1;
                        return;
                    }
                }
            }
            __syncthreads();
        }
    }
    if (!lane) matches[index] = 0;
}

#endif
