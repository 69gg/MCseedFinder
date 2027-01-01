#ifndef MCSEED_GPU_BIOME_H
#define MCSEED_GPU_BIOME_H

#include "spawn.h"
#include <type_traits>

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
    bool reuse_vertices;
    int cave_error[MCSEED_GPU_BIOME_AXES];
    int cave_pad;
    bool stage_cave;
};

static McSeedGpuBiomePlan mcseed_gpu_biome_plan(
    const McSeedGpuBiomePredicate &predicate, const McSeedGpuSpawnConfig &config
)
{
    McSeedGpuBiomePlan plan = {};
    plan.predicate = predicate;
    double costs[MCSEED_GPU_BIOME_AXES];
    const bool cave = predicate.cave.count != 0;
    const int step = cave ? (int)MCSEED_GPU_CAVE_STEP : (int)MCSEED_GRID_STEP;
    for (unsigned k = 0; k < config.noise_count; ++k) {
        const auto &noise = config.noises[k];
        if (!cave && k && predicate.bounds.min_p[k-1] == INT32_MIN &&
                 predicate.bounds.max_p[k-1] == INT32_MAX)
            continue;
        // C, E and W always feed the terrain spline. T and H may
        // cancel identically against the surface for every target.
        if (cave && (k == 1 || k == 2)) {
            const auto &c = predicate.cave;
            bool needed = false;
            for (unsigned i = 0; i < c.count; ++i) {
                const auto &t = c.leaves[i].horizontal;
                needed |= t.min_p[k-1] != c.surface.min_p[k-1] ||
                          t.max_p[k-1] != c.surface.max_p[k-1];
            }
            if (!needed) continue;
        }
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
            double h = step * config.perlins[a].lacunarity;
            double h2 = h * (337.0 / 331.0);
            if (6*h2*h2 < MCSEED_GPU_CLIMATE_BOUND) {
                if (!grid_octaves) grid_octaves = i + 1;
                error += 6 * (h*h * fabs(config.perlins[a].amplitude)
                            + h2*h2 * fabs(config.perlins[b].amplitude));
            }
        }
        if (!k) {
            plan.cave_pad = (int)ceil((bound * noise.amplitude * 4 + 0.01) / step);
            plan.grid = bound * noise.amplitude * 4 + 0.01 < MCSEED_GRID_PAD * MCSEED_GRID_STEP;
            continue;
        }
        const double scale = 10000 * noise.amplitude;
        if (cave) {
            double tail = grid_octaves ? plan.remaining[noise.octave_b_offset+grid_octaves-1] : bound;
            // Include vertex truncation, omitted octaves and the 26.3+
            // NoiseStack rounding allowance at shifted coordinates.
            plan.cave_error[k-1] = predicate.cave.rounding[k-1] + 1 +
                (int)ceil((error+tail)*scale);
        }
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
    // C and E are expensive and feed the depth spline. If the leaf
    // lies inside the surface on both axes, neither can reduce excess.
    const auto &c = predicate.cave;
    const auto &leaf = c.leaves[0];
    plan.stage_cave = c.count == 1 && leaf.depth_min >= 0 && leaf.depth_max < 10000;
    for (int k = 2; k <= 3 && plan.stage_cave; ++k)
        plan.stage_cave = leaf.horizontal.min_p[k] >= c.surface.min_p[k] &&
                          leaf.horizontal.max_p[k] <= c.surface.max_p[k];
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

struct McSeedGpuSurfaceGrid {
    uint16_t outside[MCSEED_GRID_SIDE * MCSEED_GRID_SIDE];
    unsigned rows[MCSEED_TILE_SIDE];
};

static_assert(MCSEED_BIOME_SIDE * MCSEED_BIOME_SIDE == MCSEED_BIOME_THREADS, "quart block");

// Bound the shifted domain first. A grid cell is excluded only when all
// four vertices lie beyond the same face even with interpolation error.
// Dilate the remaining cells by the maximum possible shift on both axes.
MCSEED_GPU_DEVICE_INLINE void mcseed_gpu_biome_grid(
    const McSeedGpuBiomePlan *plan, const McSeedGpuSpawnConfig *config,
    const McSeedGpuPerlinNoise *perlins, McSeedGpuSurfaceGrid &s, int x, int z, int ax, int az, int radius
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
        // A vertex contributes to four adjacent cells. Expand their
        // union by the maximum shift and include all four blocks per quart.
        constexpr int reach = (pad + 1) * MCSEED_GRID_STEP * 4;
        int dx = max(0, max(qx * 4 - ax, ax - qx * 4 - 3) - reach);
        int dz = max(0, max(qz * 4 - az, az - qz * 4 - 3) - reach);
        if ((int64_t)dx * dx + (int64_t)dz * dz > (int64_t)radius * radius) {
            s.outside[i] = UINT16_MAX;
            continue;
        }
        unsigned outside = 0;
        for (unsigned j = 0; j < plan->axis_count; ++j) {
            outside |= mcseed_gpu_biome_outside<true>(
                plan, plan->axes[j], config, perlins, qx, qz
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

// The first occupied square of aligned disks often has the same quarts.
// Each lane owns its own entry, including across early exits. Never reuse
// a classification: all bounds and shifted grid tests remain plan-specific.
struct McSeedGpuShift {
    int x, z;
    double px, pz;
};

MCSEED_GPU_DEVICE_INLINE bool mcseed_gpu_biome_cell(
    const McSeedGpuBiomePlan *plan, const McSeedGpuSpawnConfig *config,
    const McSeedGpuPerlinNoise *perlins, const McSeedGpuSurfaceGrid &s, int x, int z,
    bool grid, int tx, int tz, McSeedGpuShift *saved
)
{
    McSeedGpuSpawnSample shifted;
    if (saved && saved->x == x && saved->z == z) {
        shifted.shifted_x = saved->px;
        shifted.shifted_z = saved->pz;
    } else {
        mcseed_gpu_sample_spawn_shift(config, perlins, x, z, &shifted);
        if (saved && saved->x == INT32_MIN)
            *saved = {x, z, shifted.shifted_x, shifted.shifted_z};
    }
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
                plan, plan->axes[j], config, perlins, shifted.shifted_x, shifted.shifted_z))
            return false;
    return true;
}

MCSEED_GPU_DEVICE_INLINE int64_t mcseed_gpu_quart_distance(int q, int anchor)
{
    const int delta = q * 4 - anchor;
    return delta > 0 ? delta : delta < -3 ? -delta - 3 : 0;
}

MCSEED_GPU_DEVICE_INLINE bool mcseed_gpu_surface_matches(
    const McSeedGpuCandidate &candidate, const McSeedGpuSpawnConfig *config,
    const McSeedGpuBiomePlan *plan, const McSeedGpuPerlinNoise *perlins,
    McSeedGpuSurfaceGrid &s, McSeedGpuShift *saved)
{
    const unsigned lane = threadIdx.x;
    const auto &p = plan->predicate;
    const int x = p.anchor_kind == MCSEED_GPU_ANCHOR_SPAWN ? candidate.spawn_x : p.anchor_x;
    const int z = p.anchor_kind == MCSEED_GPU_ANCHOR_SPAWN ? candidate.spawn_z : p.anchor_z;
    const int radius = (int)p.radius;
    const int xmax = (x + radius) >> 2, zmax = (z + radius) >> 2;
    const int xmin = (x - radius) >> 2, zmin = (z - radius) >> 2;
    const int cols = (xmax - xmin) / MCSEED_TILE_QUARTS + 1;
    const bool grid = plan->grid && radius >= MCSEED_TILE_QUARTS / 2;
    // Stripe tiles across blocks without forming a potentially overflowing
    // rows * cols. Carry the next column into the following tile row.
    int tile = blockIdx.y;
    for (int tz = zmin; tz <= zmax; tz += MCSEED_TILE_QUARTS) {
        for (; tile < cols; tile += (int)gridDim.y) {
            const int tx = xmin + tile * MCSEED_TILE_QUARTS;
            constexpr int span = MCSEED_TILE_QUARTS * 4;
            int dx = max(0, max(tx * 4 - x, x - tx * 4 - span + 1));
            int dz = max(0, max(tz * 4 - z, z - tz * 4 - span + 1));
            if ((int64_t)dx * dx + (int64_t)dz * dz > (int64_t)radius * radius) continue;
            if (grid)
                mcseed_gpu_biome_grid(plan, config, perlins, s, tx, tz, x, z, radius);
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
                        mcseed_gpu_biome_cell(plan, config, perlins, s, qx, qz, grid, tx, tz, saved);
                    if (__syncthreads_or(hit)) return true;
                }
            }
            __syncthreads();
        }
        tile -= cols;
    }
    return false;
}

// The same Hermite bounds as native/bridge.c, with tighter derivative
// weights on short subintervals. Only the two ridge levels have slopes.
struct McSeedGpuRange {
    float lo, hi;
};

MCSEED_GPU_DEVICE_INLINE float mcseed_gpu_hermite_weight(float t) { return t * (1 - t) * (1 - t); }

MCSEED_GPU_DEVICE_INLINE McSeedGpuRange mcseed_gpu_tangent(float lo, float hi, float slope)
{
    // t*(1-t)^2 has its sole interior maximum at 1/3.
    float a = mcseed_gpu_hermite_weight(lo);
    float b = mcseed_gpu_hermite_weight(hi);
    float l = fminf(a, b) * slope;
    float h = (lo <= 1.f / 3 && hi >= 1.f / 3 ? 4.f / 27 : fmaxf(a, b)) * slope;
    return {fminf(l, h), fmaxf(l, h)};
}

template <int Level>
MCSEED_GPU_DEVICE_INLINE McSeedGpuRange mcseed_gpu_spline_range(const McSeedGpuTerrain *terrain,
                                                                int node, McSeedGpuRange c,
                                                                McSeedGpuRange e, McSeedGpuRange ridge)
{
    const auto &sp = terrain->nodes[node];
    const auto x = Level == 0 ? c : Level == 1 ? e : ridge;
    int i = 0;
    while (i + 1 < sp.count && sp.knots[i + 1].location < x.lo) ++i;
    // Fixed depth, statically expanded. The exporter checks the shape.
    auto child = [&](const McSeedGpuSplineKnot &k) -> McSeedGpuRange {
        if constexpr (Level < 3) {
            if (k.child >= 0) return mcseed_gpu_spline_range<Level + 1>(terrain, k.child, c, e, ridge);
        }
        return {k.value, k.value};
    };
    auto a = child(sp.knots[i]);
    McSeedGpuRange result = {INFINITY, -INFINITY};
    if (x.lo <= sp.knots[i].location || i + 1 == sp.count) {
        float l = (x.lo - sp.knots[i].location) * sp.knots[i].slope;
        float h = (x.hi - sp.knots[i].location) * sp.knots[i].slope;
        result = {a.lo + fminf(l, h), a.hi + fmaxf(l, h)};
    }
    for (; i + 1 < sp.count && x.hi >= sp.knots[i].location; ++i) {
        const auto &left = sp.knots[i], &right = sp.knots[i + 1];
        auto b = child(right);
        float span = right.location - left.location;
        float l = fmaxf(0, (x.lo - left.location) / span);
        float h = fminf(1, (x.hi - left.location) / span);
        McSeedGpuRange term = {};
        if constexpr (Level >= 2) {
            auto p = mcseed_gpu_tangent(l, h, span * left.slope);
            auto q = mcseed_gpu_tangent(1 - h, 1 - l, -span * right.slope);
            term = {p.lo + q.lo, p.hi + q.hi};
        }
        l = l * l * (3 - 2 * l);
        h = h * h * (3 - 2 * h);
        result.lo = fminf(result.lo, a.lo + (a.lo < b.lo ? l : h) * (b.lo - a.lo) + term.lo);
        result.hi = fmaxf(result.hi, a.hi + (a.hi < b.hi ? h : l) * (b.hi - a.hi) + term.hi);
        a = b;
    }
    if (x.hi > sp.knots[i].location) {
        float d = (x.hi - sp.knots[i].location) * sp.knots[i].slope;
        result.lo = fminf(result.lo, a.lo + fminf(d, 0));
        result.hi = fmaxf(result.hi, a.hi + fmaxf(d, 0));
    }
    // As in spline_range, |value| < 16, |slope*span| < 4.
    return {result.lo - 0.0001f, result.hi + 0.0001f};
}

MCSEED_GPU_DEVICE_INLINE int64_t mcseed_gpu_dist2(int v, int lo, int hi)
{
    int d = v < lo ? lo - v : v > hi ? v - hi : 0;
    return (int64_t)d * d;
}

MCSEED_GPU_DEVICE_INLINE int64_t mcseed_gpu_excess(int lo, int hi, int t0, int t1, int b0, int b1)
{
    int64_t a = mcseed_gpu_dist2(lo, t0, t1) - mcseed_gpu_dist2(lo, b0, b1);
    int64_t b = mcseed_gpu_dist2(hi, t0, t1) - mcseed_gpu_dist2(hi, b0, b1);
    // Include the zero plateau, but never discard a negative endpoint
    // (ice and sulfur protrude beyond opposite ends of weirdness).
    if (lo <= t1 && hi >= t0 && a > 0 && b > 0) return 0;
    return a < b ? a : b;
}

MCSEED_GPU_DEVICE_INLINE int64_t mcseed_gpu_depth_credit(int d, const McSeedGpuCaveLeaf &leaf,
                                                         int exclusive)
{
    int64_t a = mcseed_gpu_dist2(d, 0, -exclusive);
    int64_t b = mcseed_gpu_dist2(d, 10000, 10000 - exclusive);
    return (a < b ? a : b) - mcseed_gpu_dist2(d, leaf.depth_min, leaf.depth_max);
}

struct McSeedGpuClimateRange {
    int lo, hi;
};

MCSEED_GPU_DEVICE_INLINE bool
mcseed_gpu_cave_possible(const McSeedGpuCaveConfig &cave, const McSeedGpuTerrain *terrain,
                         const McSeedGpuClimateRange (&p)[MCSEED_GPU_BIOME_AXES])
{
    const auto &surface = cave.surface;
    int d0 = 0, d1 = 0;
    bool have_depth = false;
    for (unsigned n = 0; n < cave.count; ++n) {
        const auto &leaf = cave.leaves[n];
        int64_t excess = 0;
#pragma unroll
        for (int k = 0; k < MCSEED_GPU_BIOME_AXES; ++k)
            excess += mcseed_gpu_excess(p[k].lo, p[k].hi, leaf.horizontal.min_p[k],
                                        leaf.horizontal.max_p[k], surface.min_p[k], surface.max_p[k]);
        if (leaf.depth_min >= 0 && leaf.depth_max < 10000 && excess > 5000 * 5000) continue;
        if (!have_depth) {
            // Fold the two absolute values in peaksAndValleys. Both
            // reversals (0 and +/-2/3) may be inside the cell.
            float w0 = p[4].lo / 10000.f, w1 = p[4].hi / 10000.f;
            float l = fmaxf(0, fmaxf(w0, -w1)) - 0.6666667f;
            float h = fmaxf(-w0, w1) - 0.6666667f;
            McSeedGpuRange ridge = {1 - 3 * fmaxf(-l, h) - 0.00001f,
                                    1 - 3 * fmaxf(0, fmaxf(l, -h)) + 0.00001f};
            auto offset = mcseed_gpu_spline_range<0>(terrain, 0, {p[2].lo / 10000.f, p[2].hi / 10000.f},
                                                     {p[3].lo / 10000.f, p[3].hi / 10000.f}, ridge);
            constexpr float bias = 1 - 83.f / 160 + 0.015f;
            d0 = (int)floorf(10000 * (bias - cave.qy_max / 32.f + offset.lo)) - 2;
            d1 = (int)ceilf(10000 * (bias - cave.qy_min / 32.f + offset.hi)) + 2;
            have_depth = true;
        }
        // On each side of the nearest-plane switch the difference is
        // convex or linear. At 26.4's half-open planes test both integers.
        int ex = cave.exclusive_max;
        if (excess <= mcseed_gpu_depth_credit(d0, leaf, ex) ||
            excess <= mcseed_gpu_depth_credit(d1, leaf, ex) ||
            (d0 <= 5000 && d1 >= 5000 && excess <= mcseed_gpu_depth_credit(5000, leaf, ex)) ||
            (ex && d0 <= 4999 && d1 >= 4999 && excess <= mcseed_gpu_depth_credit(4999, leaf, ex)))
            return true;
    }
    return false;
}

enum {
    // One lane per vertex and per cell with that upper-left corner.
    MCSEED_CAVE_SIDE = MCSEED_BIOME_SIDE,
    MCSEED_CAVE_SPAN = MCSEED_CAVE_SIDE - 1,
    MCSEED_CAVE_STEP = MCSEED_GPU_CAVE_STEP,
};

// The mask lives in shifted coordinates. Each bit covers one grid square;
// a row occupies a whole number of words, independent of anchor alignment.
union McSeedGpuGrid {
    McSeedGpuSurfaceGrid surface;
    struct {
        int vertices[MCSEED_GPU_BIOME_AXES][MCSEED_BIOME_THREADS];
        uint8_t live[MCSEED_BIOME_THREADS];
    } tile;
    unsigned shifted[MCSEED_GPU_CAVE_WORDS];
};

MCSEED_GPU_DEVICE_INLINE bool mcseed_gpu_cave_matches(
    const McSeedGpuCandidate &candidate, const McSeedGpuSpawnConfig *config,
    const McSeedGpuBiomePlan *plan, const McSeedGpuTerrain *terrain,
    const McSeedGpuPerlinNoise *perlins, McSeedGpuGrid &s, uint32_t *grid,
    const McSeedGpuBiomePlan *previous, bool preserve)
{
    const unsigned lane = threadIdx.x;
    const auto &p = plan->predicate;
    const auto &cave = p.cave;
    const int radius = (int)p.radius;
    const int x = p.anchor_kind == MCSEED_GPU_ANCHOR_SPAWN ? candidate.spawn_x : p.anchor_x;
    const int z = p.anchor_kind == MCSEED_GPU_ANCHOR_SPAWN ? candidate.spawn_z : p.anchor_z;
    const int pad = plan->cave_pad;
    const int x0 = ((x - radius) >> 2) - pad * MCSEED_CAVE_STEP;
    const int z0 = ((z - radius) >> 2) - pad * MCSEED_CAVE_STEP;
    const int width = (((x + radius) >> 2) - x0) / MCSEED_CAVE_STEP + 1 + pad;
    const int height = (((z + radius) >> 2) - z0) / MCSEED_CAVE_STEP + 1 + pad;
    // For a single tile, aligned cave queries can reuse the previous
    // vertices. A different axis set only needs the missing noise planes.
    const bool small = width <= MCSEED_CAVE_SPAN && height <= MCSEED_CAVE_SPAN;
    if (!small) previous = nullptr;
    const bool retain = small && preserve;
    const bool staged = plan->stage_cave && !retain;
    const int reach = pad * MCSEED_CAVE_STEP * 4;
    const int stride = (width + 31) / 32;
    constexpr int side = MCSEED_CAVE_SIDE;
    const int u = lane % side, v = lane / side;
    bool any = false;
    for (int tz = 0; tz < height; tz += MCSEED_CAVE_SPAN) {
        for (int tx = 0; tx < width; tx += MCSEED_CAVE_SPAN) {
            const int col = tx + u, row = tz + v;
            const int qx = x0 + col * MCSEED_CAVE_STEP;
            const int qz = z0 + row * MCSEED_CAVE_STEP;
            int dx = qx * 4 - x, dz = qz * 4 - z;
            dx = max(0, max(dx, -dx - MCSEED_CAVE_STEP * 4 + 1) - reach);
            dz = max(0, max(dz, -dz - MCSEED_CAVE_STEP * 4 + 1) - reach);
            bool cell = col < width && row < height && u < side-1 && v < side-1 &&
                (int64_t)dx * dx + (int64_t)dz * dz <= (int64_t)radius * radius;
            auto sample = [&](bool deferred) {
                for (unsigned j = 0; j < plan->axis_count; ++j) {
                    const auto &axis = plan->axes[j];
                    if ((staged && (axis.noise == 3 || axis.noise == 4)) != deferred) continue;
                    if (previous && previous->cave_error[axis.noise - 1]) continue;
                    auto noise = config->noises[axis.noise];
                    noise.octave_a_count = noise.octave_b_count = axis.grid_octaves;
                    s.tile.vertices[axis.noise - 1][lane] = (int)(10000 *
                        mcseed_gpu_sample_double_perlin<true>(&noise, perlins, qx, 0, qz));
                }
            };
            auto range = [&](int k) -> McSeedGpuClimateRange {
                if (k < 2 && !plan->cave_error[k]) return {};
                const int *a = s.tile.vertices[k] + lane;
                const int slack = plan->cave_error[k];
                return {min(min(a[0], a[1]), min(a[side], a[side+1])) - slack,
                        max(max(a[0], a[1]), max(a[side], a[side+1])) + slack};
            };
            if (col <= width && row <= height) sample(false);
            __syncthreads();
            if (staged) {
                if (cell) {
                    const auto &t = cave.leaves[0].horizontal;
                    const auto &b = cave.surface;
                    int64_t excess = 0;
#pragma unroll
                    for (int k = 0; k < MCSEED_GPU_BIOME_AXES; ++k) {
                        if (k == 2 || k == 3) continue;
                        auto r = range(k);
                        excess += mcseed_gpu_excess(r.lo, r.hi, t.min_p[k], t.max_p[k],
                                                    b.min_p[k], b.max_p[k]);
                    }
                    cell = excess <= 5000 * 5000;
                }
                s.tile.live[lane] = cell;
                if (!__syncthreads_or(cell)) continue;
                // Every surviving cell needs all four corners. Reuse a
                // vertex if any of its four incident cells is live.
                const auto *live = s.tile.live + lane;
                if (cell || (u && live[-1]) || (v && live[-side]) || (u && v && live[-side-1]))
                    sample(true);
                __syncthreads();
            }
            if (cell) {
                McSeedGpuClimateRange ranges[MCSEED_GPU_BIOME_AXES];
#pragma unroll
                for (int k = 0; k < MCSEED_GPU_BIOME_AXES; ++k)
                    ranges[k] = range(k);
                if (mcseed_gpu_cave_possible(cave, terrain, ranges)) {
                    any = true;
                    if (grid) atomicOr(grid + row * stride + col / 32, 1u << (col % 32));
                }
            }
            if (grid) __syncthreads();
            else if (__syncthreads_or(any)) return true;
        }
    }
    if (!__syncthreads_or(any)) return false;

    // Reuse the vertex storage and Perlin tables to resolve shifted
    // quarts. Reserve one word for the first possible unshifted group.
    const int cols = width - 2 * pad, rows = height - 2 * pad;
    // A small grid has at most one word per row. Read it directly if
    // the next plan will consume the unmodified shared vertices.
    if (!retain)
        for (unsigned i = lane; i + 1 < cave.mask_words; i += MCSEED_BIOME_THREADS)
            s.shifted[i] = grid[i];
    const unsigned *shifted = retain ? grid : s.shifted;
    if (!lane) grid[cave.mask_words - 1] = UINT32_MAX;
    __syncthreads();
    constexpr int area = MCSEED_CAVE_STEP * MCSEED_CAVE_STEP;
    constexpr int groups = MCSEED_BIOME_THREADS / area;
    auto possible = [&](int col, int row) -> bool {
        int qx = x0 + (pad + col) * MCSEED_CAVE_STEP + lane % MCSEED_CAVE_STEP;
        int qz = z0 + (pad + row) * MCSEED_CAVE_STEP + (lane % area) / MCSEED_CAVE_STEP;
        int64_t dx = mcseed_gpu_quart_distance(qx, x), dz = mcseed_gpu_quart_distance(qz, z);
        if (dx * dx + dz * dz > (int64_t)radius * radius) return false;
        McSeedGpuSpawnSample point;
        mcseed_gpu_sample_spawn_shift(config, perlins, qx, qz, &point);
        int cx = (int)((point.shifted_x - x0) / MCSEED_CAVE_STEP);
        int cz = (int)((point.shifted_z - z0) / MCSEED_CAVE_STEP);
        if (!(shifted[cz * stride + cx / 32] & (1u << (cx % 32)))) return false;
        McSeedGpuClimateRange ranges[MCSEED_GPU_BIOME_AXES];
#pragma unroll
        for (int k = 0; k < MCSEED_GPU_BIOME_AXES; ++k) {
            if (k < 2 && !plan->cave_error[k]) {
                ranges[k] = {};
                continue;
            }
            int v = (int)(10000 * mcseed_gpu_sample_double_perlin<true>(&config->noises[k + 1],
                                                                        perlins, point.shifted_x, 0,
                                                                        point.shifted_z));
            int margin = cave.rounding[k] + 1;
            ranges[k] = {v - margin, v + margin};
        }
        return mcseed_gpu_cave_possible(cave, terrain, ranges);
    };
    // Groups are visited in row-major order. The shifted grid still
    // covers the entire disk, including untested groups after this prefix.
    for (int start = 0; start < cols * rows; start += groups) {
        int group = start + lane / area;
        int col = group % cols, row = group / cols;
        bool hit = false;
        if (row < rows) {
            unsigned allowed = 0;
            for (int j = row; j <= row + 2 * pad; ++j) {
                const auto *r = shifted + j * stride;
                allowed |= r[col / 32] >> (col % 32);
                if ((col % 32) + 2 * pad >= 32) allowed |= r[col / 32 + 1] << (32 - col % 32);
            }
            if (allowed & ((2u << (2 * pad)) - 1)) {
                hit = possible(col, row);
                if (hit) atomicMin(grid + cave.mask_words - 1, (unsigned)group);
            }
        }
        if (__syncthreads_or(hit)) return true;
    }
    return false;
}


// A single-predicate specialization keeps its original register and shared
// memory budget. Mixed plans overlay the grids, never the permutation tables.
enum class McSeedGpuBiomes { Surface, Cave, Multiple };

template<McSeedGpuBiomes Kind>
#if defined(MCSEED_GPU_CUDA)
__global__ static __launch_bounds__(MCSEED_BIOME_THREADS, 2)
#else
__global__ static __launch_bounds__(MCSEED_BIOME_THREADS)
#endif
void mcseed_gpu_biome_kernel(
    const McSeedGpuCandidate *candidates, const McSeedGpuSpawnConfig *config,
    const McSeedGpuBiomePlan *plans, size_t count, uint64_t perlin_mask,
    const McSeedGpuTerrain *terrain, bool intersect, uint8_t *matches,
    uint32_t *grids, size_t grid_index, size_t grid_words,
    const McSeedGpuPerlinNoise *tables, const uint32_t *slots)
{
    constexpr bool multiple = Kind == McSeedGpuBiomes::Multiple;
    using Scratch = std::conditional_t<Kind == McSeedGpuBiomes::Surface,
        McSeedGpuSurfaceGrid, McSeedGpuGrid>;
    __shared__ Scratch scratch;
    __shared__ McSeedGpuPerlinNoise perlins[MCSEED_GPU_SPAWN_MAX_PERLINS];
    static_assert(sizeof(scratch) + sizeof(perlins) <= 48 * 1024, "biome shared memory limit");
    const unsigned index = blockIdx.x, lane = threadIdx.x;
    uint32_t *grid = grids ? grids + (size_t)index * grid_words : nullptr;
    if constexpr (Kind != McSeedGpuBiomes::Surface) {
        if (grid)
            for (size_t i = lane; i < grid_words; i += MCSEED_BIOME_THREADS)
                grid[i] = 0;
    }
    if (intersect && !matches[index]) return;
    const auto &candidate = candidates[index];
    if (tables && slots[index] != UINT32_MAX) {
        mcseed_gpu_copy_perlins(perlins, tables + (size_t)slots[index] * config->perlin_count,
            config->perlin_count);
    } else if (lane < config->perlin_count && ((perlin_mask >> lane) & 1)) {
        mcseed_gpu_initialize_perlin(&perlins[lane], &config->perlins[lane], candidate.seed);
    }
    __syncthreads();
    McSeedGpuShift saved = {INT32_MIN, INT32_MIN, 0, 0};
    bool keep = true;
    for (size_t i = 0; i < (multiple ? count : 1); ++i) {
        const auto *plan = plans + i;
        if constexpr (Kind == McSeedGpuBiomes::Surface) {
            keep = mcseed_gpu_surface_matches(candidate, config, plan, perlins, scratch, nullptr);
        } else if (multiple && !plan->predicate.cave.count) {
            keep = mcseed_gpu_surface_matches(candidate, config, plan, perlins, scratch.surface, &saved);
        } else {
            keep = mcseed_gpu_cave_matches(candidate, config, plan, terrain, perlins, scratch,
                i == grid_index ? grid : nullptr,
                multiple && i && plan->reuse_vertices ? plan - 1 : nullptr,
                multiple && i+1 < count && plan[1].reuse_vertices);
        }
        // Both match functions return a block-wide vote. No lane can
        // start overwriting a grid until the last reader has finished.
        if (!keep) break;
    }
    if (!lane) matches[blockIdx.y * gridDim.x + index] = (uint8_t)keep;
}

__global__ static void mcseed_gpu_merge_tiles(uint8_t *mask, unsigned count, unsigned parts)
{
    const unsigned i = blockIdx.x * blockDim.x + threadIdx.x;
    if (i >= count) return;
    uint8_t hit = mask[i];
    for (unsigned part = 1; part < parts; ++part)
        hit |= mask[part * count + i];
    mask[i] = hit;
}

#endif
