#include "version.h"
#include "biomes.h"
#include "gpu/abi.h"

#include <string.h>

/* Only releases with an independent biome-locate RNG can skip individual
 * stronghold searches. Older iterators consume the ring RNG while locating. */
#define PROFILE(label, generator, spawn) { \
    .name = label, .mc = generator, \
    .y_min = generator >= MC_1_18 ? -64 : 0, \
    .y_max = generator >= MC_1_18 ? 319 : 255, \
    .stronghold_count = generator >= MC_1_9 ? MCSEED_MAX_STRONGHOLDS : 3, \
    .stronghold_distance = 32, .stronghold_spread = 3, \
    .end_gateway = generator >= MC_1_9, \
    .gpu_spawn_algorithm = spawn, \
    .gpu_stronghold = generator > MC_1_19_2, \
    .gpu_end_gateway = generator >= MC_1_9, \
    .legacy_village = generator <= MC_1_13, \
}

static const McSeedVersion VERSIONS[] = {
    PROFILE("26.4.1",  MC_26_4,    MCSEED_GPU_SPAWN_MULTI_NOISE_ORIGIN_BIAS),
    PROFILE("26.4",    MC_26_4,    MCSEED_GPU_SPAWN_MULTI_NOISE_ORIGIN_BIAS),
    PROFILE("26.3",    MC_26_3,    MCSEED_GPU_SPAWN_MULTI_NOISE_ORIGIN_BIAS),
    PROFILE("26.2",    MC_26_2,    MCSEED_GPU_SPAWN_MULTI_NOISE_ORIGIN_BIAS),
    PROFILE("1.21.11", MC_1_21_11, MCSEED_GPU_SPAWN_MULTI_NOISE_ORIGIN_BIAS),
    PROFILE("1.21.4",  MC_1_21_4,  MCSEED_GPU_SPAWN_MULTI_NOISE_ORIGIN_BIAS),
    PROFILE("1.21.1",  MC_1_21_1,  MCSEED_GPU_SPAWN_MULTI_NOISE_QUARTIC),
    PROFILE("1.20.6",  MC_1_20_6,  MCSEED_GPU_SPAWN_MULTI_NOISE_QUARTIC),
    PROFILE("1.20.1",  MC_1_20_6,  MCSEED_GPU_SPAWN_MULTI_NOISE_QUARTIC),
    PROFILE("1.19.4",  MC_1_19_4,  MCSEED_GPU_SPAWN_MULTI_NOISE_QUARTIC),
    PROFILE("1.18.2",  MC_1_18_2,  MCSEED_GPU_SPAWN_MULTI_NOISE_QUARTIC),
    PROFILE("1.16.5",  MC_1_16_5,  MCSEED_GPU_SPAWN_UNSUPPORTED),
    PROFILE("1.12.2",  MC_1_12_2,  MCSEED_GPU_SPAWN_UNSUPPORTED),
    PROFILE("1.8.9",   MC_1_8_9,   MCSEED_GPU_SPAWN_UNSUPPORTED),
    PROFILE("1.7.10",  MC_1_7_10,  MCSEED_GPU_SPAWN_UNSUPPORTED),
};
#undef PROFILE

int32_t mcseed_version_count(void)
{
    return (int32_t)(sizeof(VERSIONS) / sizeof(VERSIONS[0]));
}

int32_t mcseed_default_version_id(void)
{
    return 0;
}

const McSeedVersion *mcseed_version_at(int32_t version_id)
{
    return version_id >= 0 && version_id < mcseed_version_count()
        ? &VERSIONS[version_id] : NULL;
}

int32_t mcseed_version_id_from_name(const char *name)
{
    if (name) {
        for (int32_t id = 0; id < mcseed_version_count(); id++) {
            if (strcmp(VERSIONS[id].name, name) == 0)
                return id;
        }
    }
    return -1;
}
