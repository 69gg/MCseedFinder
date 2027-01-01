#ifndef MCSEED_VERSION_H
#define MCSEED_VERSION_H

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* IDs index this binary's immutable registry. Persist the name, not the ID
 * or Cubiomes enum: separate releases may share the same generator. */
typedef struct McSeedVersion {
    const char *name;
    int32_t mc;
    int32_t y_min;
    int32_t y_max;
    int32_t stronghold_count;
    int32_t stronghold_distance;
    int32_t stronghold_spread;
    int32_t end_gateway;
    int32_t gpu_spawn_algorithm;
    int32_t gpu_stronghold;
    int32_t gpu_end_gateway;
    int32_t legacy_village;
} McSeedVersion;

int32_t mcseed_version_count(void);
int32_t mcseed_default_version_id(void);
const McSeedVersion *mcseed_version_at(int32_t version_id);
int32_t mcseed_version_id_from_name(const char *name);

/* Per unit of absolute amplitude, 26.3+ NoiseStack versus double.
 * The float fade polynomial on [0,1] has error below 5e-6 (including
 * the coordinate cast). Each of three lerps has endpoint difference
 * <= 4. Allow 1e-4 for these, the dots, weights and up to 18 additions. */
#define MCSEED_STACK_ROUNDING 0.0001

enum {
    MCSEED_MAX_STRONGHOLDS = 128,
    MCSEED_STRONGHOLD_LOCATE_MARGIN = 128,
    MCSEED_STRONGHOLD_GPU_MATH_MARGIN = 16,
    /* 16 ray steps, chunk corner, 33x33 scan and device rounding slack. */
    MCSEED_END_GATEWAY_GPU_MARGIN = 320,
};

#ifdef __cplusplus
}
#endif
#endif
