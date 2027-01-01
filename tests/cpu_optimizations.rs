//! 直接链接项目构建的原生库，逐版本、逐种子比较完整结果和限量结果。
use std::ffi::{CStr, c_char, c_void};
use std::ptr::NonNull;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
struct Hit {
    x: i32,
    y: i32,
    z: i32,
    id: i32,
}

#[derive(Clone, Copy, Debug, Default)]
#[repr(C)]
struct Piece {
    x: i32,
    y: i32,
    z: i32,
    parent_x: i32,
    parent_z: i32,
    eyes: i32,
    name: *const c_char,
}

impl Piece {
    fn fields(&self) -> ([i32; 6], &CStr) {
        assert!(!self.name.is_null());
        // 原生库只返回静态资源名。
        (
            [
                self.x,
                self.y,
                self.z,
                self.parent_x,
                self.parent_z,
                self.eyes,
            ],
            unsafe { CStr::from_ptr(self.name) },
        )
    }
}

type Raw = *mut c_void;
#[link(name = "mcseed_worldgen", kind = "static")]
unsafe extern "C" {
    fn mcseed_version_count() -> i32;
    fn mcseed_version_id_from_name(name: *const c_char) -> i32;
    fn mcseed_context_create_for_version(version: i32) -> Raw;
    fn mcseed_context_destroy(ctx: Raw);
    fn mcseed_context_set_seed(ctx: Raw, seed: u64);
    fn mcseed_spawn(ctx: Raw, hit: *mut Hit, biome: *mut i32) -> i32;
    fn mcseed_spawn_reference(ctx: Raw, hit: *mut Hit, biome: *mut i32) -> i32;
    fn mcseed_estimated_spawn(ctx: Raw, hit: *mut Hit) -> i32;
    fn mcseed_estimated_spawn_reference(ctx: Raw, hit: *mut Hit) -> i32;
    fn mcseed_first_end_gateway_exit(ctx: Raw, hit: *mut Hit) -> i32;
    fn mcseed_gateway_reference(ctx: Raw, hit: *mut Hit) -> i32;
    fn mcseed_end_city_reference(ctx: Raw, rx: i32, rz: i32, hit: *mut Hit) -> i32;
    fn mcseed_stronghold_locates(ctx: Raw) -> i32;
    fn mcseed_structure_id_from_name(version: i32, name: *const c_char) -> i32;
    fn mcseed_biome_id_from_name(version: i32, name: *const c_char) -> i32;
    fn mcseed_find_biomes(
        ctx: Raw,
        dimension: i32,
        ids: *const i32,
        len: usize,
        x: i32,
        z: i32,
        radius: u32,
        low: i32,
        high: i32,
        limit: u64,
        hits: *mut Hit,
        capacity: usize,
        count: *mut u64,
        stopped: *mut i32,
    ) -> i32;
    fn mcseed_find_structure(
        ctx: Raw,
        id: i32,
        x: i32,
        z: i32,
        radius: u32,
        limit: u64,
        hits: *mut Hit,
        capacity: usize,
        count: *mut u64,
        stopped: *mut i32,
    ) -> i32;
    fn mcseed_find_structure_pieces(
        ctx: Raw,
        id: i32,
        selectors: *const *const c_char,
        len: usize,
        x: i32,
        z: i32,
        radius: u32,
        limit: u64,
        hits: *mut Piece,
        capacity: usize,
        count: *mut u64,
        stopped: *mut i32,
    ) -> i32;
    fn mcseed_nearest_stronghold_portal(ctx: Raw, x: i32, z: i32, hit: *mut Piece) -> i32;
}

struct Context(NonNull<c_void>);
impl Drop for Context {
    fn drop(&mut self) {
        unsafe { mcseed_context_destroy(self.0.as_ptr()) };
    }
}

fn cases(mut check: impl FnMut(Raw, i32, u64)) {
    let versions = unsafe { mcseed_version_count() };
    assert_eq!(versions, 15);
    for version in 0..versions {
        let ctx =
            Context(NonNull::new(unsafe { mcseed_context_create_for_version(version) }).unwrap());
        for seed in [0, u64::MAX] {
            let raw = ctx.0.as_ptr();
            unsafe { mcseed_context_set_seed(raw, seed) };
            check(raw, version, seed);
        }
    }
}

#[derive(Clone, Copy)]
struct Area {
    dim: i32,
    x: i32,
    z: i32,
    radius: u32,
    low: i32,
    high: i32,
}

fn scan(ctx: Raw, a: Area, ids: &[i32], limit: u64, out: &mut [Hit]) -> u64 {
    let mut count = 0;
    let mut stopped = 0;
    let status = unsafe {
        mcseed_find_biomes(
            ctx,
            a.dim,
            ids.as_ptr(),
            ids.len(),
            a.x,
            a.z,
            a.radius,
            a.low,
            a.high,
            limit,
            out.as_mut_ptr(),
            out.len(),
            &mut count,
            &mut stopped,
        )
    };
    assert_eq!(status, 0);
    assert_eq!(stopped != 0, limit > 0 && count == limit);
    count
}

// 单格路径直接调用 Cubiomes getBiomeAt。参考循环沿原来的 Y/Z/X 顺序访问。
fn reference(ctx: Raw, a: Area) -> Vec<Hit> {
    let mut hits = Vec::new();
    let ids: Vec<_> = (0..256).collect();
    let r = a.radius as i32;
    for qy in a.low >> 2..=a.high >> 2 {
        for qz in (a.z - r) >> 2..=(a.z + r) >> 2 {
            for qx in (a.x - r) >> 2..=(a.x + r) >> 2 {
                let x = a.x.clamp(qx * 4, qx * 4 + 3);
                let z = a.z.clamp(qz * 4, qz * 4 + 3);
                if (x - a.x).pow(2) + (z - a.z).pow(2) > r * r {
                    continue;
                }
                let y = (qy * 4 + 2).clamp(a.low, a.high);
                let mut point = [Hit::default()];
                assert_eq!(
                    scan(
                        ctx,
                        Area {
                            x,
                            z,
                            low: y,
                            high: y,
                            radius: 0,
                            ..a
                        },
                        &ids,
                        1,
                        &mut point
                    ),
                    1
                );
                hits.push(point[0]);
            }
        }
    }
    hits
}

fn compare_area(ctx: Raw, a: Area, selectors: &[Vec<i32>]) {
    let points = reference(ctx, a);
    for ids in selectors.iter().cloned().chain([
        vec![points[0].id],
        vec![points[0].id, points[points.len() / 2].id],
    ]) {
        let expected: Vec<_> = points
            .iter()
            .filter(|p| ids.contains(&p.id))
            .copied()
            .collect();
        assert_eq!(scan(ctx, a, &ids, u64::MAX, &mut []), expected.len() as u64);
        for limit in [0, 1, 9, u64::MAX] {
            let mut out = [Hit::default(); 8];
            let count = scan(ctx, a, &ids, limit, &mut out);
            assert_eq!(count, limit.min(expected.len() as u64), "{ids:?}");
            let kept = out.len().min(count as usize);
            assert_eq!(out[..kept], expected[..kept], "{ids:?}");
        }
    }
}

#[test]
fn biome_columns_match_get_biome_at() {
    cases(|ctx, version, seed| {
        let area = Area {
            dim: 0,
            x: if seed == 0 { -67 } else { 1337 },
            z: -1087,
            radius: 21,
            low: 59,
            high: 69,
        };
        let ids = [
            c"mushroom_fields",
            c"cherry_grove",
            c"pale_garden",
            c"deep_dark",
            c"sulfur_caves",
            c"dappled_forest",
            c"ice_caves",
        ]
        .map(|name| unsafe { mcseed_biome_id_from_name(version, name.as_ptr()) });
        let selectors: Vec<_> = ids
            .iter()
            .filter(|&&id| id >= 0)
            .map(|&id| vec![id])
            .collect();
        compare_area(ctx, area, &selectors);
        compare_area(ctx, Area { dim: 1, ..area }, &[]);
        compare_area(ctx, Area { dim: -1, ..area }, &[]);
        if ids[1] >= 0 {
            compare_area(
                ctx,
                Area {
                    low: -64,
                    high: 319,
                    radius: 5,
                    ..area
                },
                &[ids.into_iter().filter(|&id| id >= 0).collect()],
            );
        }
    });
}

#[test]
fn shared_columns_and_filters_match_cold_quarts_across_seed_changes() {
    version_cases(&MODERN[..4], |ctx, version, _| {
        let cave = unsafe { mcseed_biome_id_from_name(version, c"sulfur_caves".as_ptr()) };
        let forest = unsafe { mcseed_biome_id_from_name(version, c"forest".as_ptr()) };
        let lush = unsafe { mcseed_biome_id_from_name(version, c"lush_caves".as_ptr()) };
        let base = Area {
            dim: 0,
            x: -62,
            z: -238,
            radius: 31,
            low: -17,
            high: -9,
        };
        for seed in [20, 20, u64::MAX, 0, 20] {
            unsafe { mcseed_context_set_seed(ctx, seed) };
            let mut spawn = Hit::default();
            let mut biome = -1;
            assert_eq!(unsafe { mcseed_spawn(ctx, &mut spawn, &mut biome) }, 0);
            let selectors = [vec![cave], vec![lush], vec![forest, cave]];
            // 同一目标集切换网格路径，交错地表和洞穴，并让直映射槽发生冲突。
            for (x, z, radius, low, high) in [
                (base.x, base.z, base.radius, base.low, base.high),
                (base.x, base.z, 7, 64, 68),
                (base.x + 252, base.z - 4, 31, -16, -12),
                (spawn.x, spawn.z, 17, 63, 65),
                (base.x, base.z, base.radius, base.low, base.high),
            ] {
                compare_area(
                    ctx,
                    Area {
                        x,
                        z,
                        radius,
                        low,
                        high,
                        ..base
                    },
                    &selectors,
                );
            }
        }
    });
}

#[test]
fn wide_cave_rows_keep_their_corners_across_the_cache_stride() {
    version_cases(&[c"26.2", c"26.4.1"], |ctx, version, index| {
        // The padded grid exceeds one cache row. Compare both the first
        // walk and a warm walk against single-quart Cubiomes lookups.
        let (seed, name, x, z) = [
            (20, c"sulfur_caves", -62, -238),
            (6, c"ice_caves", -1258, 902),
        ][index];
        let id = unsafe { mcseed_biome_id_from_name(version, name.as_ptr()) };
        unsafe { mcseed_context_set_seed(ctx, seed) };
        let area = Area {
            dim: 0,
            x,
            z,
            radius: 512,
            low: -14,
            high: -14,
        };
        let expected: Vec<_> = reference(ctx, area)
            .into_iter()
            .filter(|h| h.id == id)
            .collect();
        assert!(!expected.is_empty());
        for _ in 0..2 {
            let mut hits = vec![Hit::default(); expected.len()];
            assert_eq!(
                scan(ctx, area, &[id], u64::MAX, &mut hits),
                expected.len() as u64
            );
            assert_eq!(hits, expected);
        }
    });
}

#[test]
fn overlapping_disks_survive_plan_eviction_and_seed_changes() {
    version_cases(&[c"26.2", c"26.4.1"], |ctx, version, _| {
        let forest = unsafe { mcseed_biome_id_from_name(version, c"forest".as_ptr()) };
        let mut selectors: Vec<_> = (0..20).map(|id| vec![forest, id]).collect();
        selectors.push(selectors[0].clone());
        for seed in [0, u64::MAX, 0] {
            unsafe { mcseed_context_set_seed(ctx, seed) };
            compare_area(
                ctx,
                Area {
                    dim: 0,
                    x: -127,
                    z: 129,
                    radius: 65,
                    low: 64,
                    high: 64,
                },
                &selectors,
            );
        }
    });
}

#[test]
fn new_forest_and_cave_filters_keep_exact_witnesses() {
    let versions = [c"26.4.1", c"26.4", c"26.3"];
    version_cases(&versions, |ctx, version, index| {
        let ice_cave_cases = [
            (1, c"ice_caves", -414, -16, -2046),
            // 26.4 的两处单精度边界样本，来自 xpple/cubiomes#59。
            (20, c"sulfur_caves", -62, -14, -238),
            (6, c"ice_caves", -1258, -14, 902),
        ];
        for (seed, name, x, y, z) in [
            (1, c"dappled_forest", 402, 64, -1374),
            (0, c"sulfur_caves", -1374, -16, -2046),
        ]
        .into_iter()
        .chain(
            ice_cave_cases
                .into_iter()
                .filter(|_| versions[index] != c"26.3"),
        ) {
            unsafe { mcseed_context_set_seed(ctx, seed) };
            let id = unsafe { mcseed_biome_id_from_name(version, name.as_ptr()) };
            let point = Area {
                dim: 0,
                x,
                z,
                radius: 0,
                low: y,
                high: y,
            };
            assert_eq!(scan(ctx, point, &[id], 1, &mut []), 1, "{name:?} {seed}");
            compare_area(
                ctx,
                Area {
                    radius: 37,
                    low: y - 8,
                    high: y + 8,
                    ..point
                },
                &[vec![id]],
            );
        }
    });
}

#[test]
fn cave_grids_match_quart_scans_at_fixed_and_multiple_heights() {
    version_cases(&MODERN[..4], |ctx, version, index| {
        let caves: Vec<_> = [
            c"ice_caves",
            c"sulfur_caves",
            c"deep_dark",
            c"dripstone_caves",
            c"lush_caves",
        ]
        .into_iter()
        .map(|name| unsafe { mcseed_biome_id_from_name(version, name.as_ptr()) })
        .filter(|&id| id >= 0)
        .collect();
        let mut selectors: Vec<_> = caves.iter().map(|&id| vec![id]).collect();
        selectors.push(caves.clone());
        let plains = unsafe { mcseed_biome_id_from_name(version, c"plains".as_ptr()) };
        selectors.push(vec![plains, caves[0]]);
        // 覆盖深度极值、负数取整、地表与洞穴并选，以及两种端点规则。
        for (i, (low, high)) in [(-64, -64), (-16, -16), (-17, -9), (0, 0), (319, 319)]
            .into_iter()
            .enumerate()
        {
            let seed = sample_seed(5 * index + i);
            unsafe { mcseed_context_set_seed(ctx, seed) };
            let area = Area {
                dim: 0,
                x: (seed as i32) % 30_000_000,
                z: ((seed >> 32) as i32) % 30_000_000,
                radius: 47,
                low,
                high,
            };
            compare_area(ctx, area, &selectors);
        }
    });
}

#[test]
fn rare_biomes_and_tile_boundaries_keep_the_first_witness() {
    let version = unsafe { mcseed_version_id_from_name(c"26.2".as_ptr()) };
    let ctx = Context(NonNull::new(unsafe { mcseed_context_create_for_version(version) }).unwrap());
    let raw = ctx.0.as_ptr();
    for (seed, name, x, y, z) in [
        (
            -1720121469026572750_i64,
            c"mushroom_fields",
            -1129,
            64,
            -1041,
        ),
        (18, c"cherry_grove", -64, 64, 196),
        (8, c"pale_garden", -41, 64, -41),
        (0, c"sulfur_caves", -189, 0, -349),
        (2, c"deep_dark", -369, -52, -385),
        (2, c"lush_caves", 456, 0, -149),
    ] {
        unsafe { mcseed_context_set_seed(raw, seed as u64) };
        let id = unsafe { mcseed_biome_id_from_name(version, name.as_ptr()) };
        let area = Area {
            dim: 0,
            x,
            z,
            radius: 23,
            low: y - 6,
            high: y + 7,
        };
        assert_eq!(scan(raw, area, &[id], 1, &mut []), 1, "{name:?}");
        compare_area(raw, area, &[vec![id]]);
    }
    // 阶段一归档窗口中的命中。首个见证位于圆周，扫描跨过多个瓦片。
    unsafe { mcseed_context_set_seed(raw, (-1720121469026572750_i64) as u64) };
    let id = unsafe { mcseed_biome_id_from_name(version, c"mushroom_fields".as_ptr()) };
    let mut first = [Hit::default()];
    let area = Area {
        dim: 0,
        x: 0,
        z: 0,
        radius: 1536,
        low: 64,
        high: 64,
    };
    assert_eq!(scan(raw, area, &[id], 1, &mut first), 1);
    assert_eq!(
        first[0],
        Hit {
            x: -1129,
            y: 64,
            z: -1041,
            id
        }
    );
    // 末地和下界也需要在跨瓦片时保留 Y/Z/X 顺序。
    for dim in [-1, 1] {
        let area = Area {
            dim,
            x: -1113,
            z: 527,
            radius: 135,
            low: 60,
            high: 64,
        };
        compare_area(raw, area, &[]);
    }
}

fn pieces(
    ctx: Raw,
    version: i32,
    at: (i32, i32),
    radius: u32,
    limit: u64,
    village: bool,
) -> Vec<Piece> {
    let (name, selectors) = if village {
        (c"village", vec![c"blacksmith".as_ptr(), c"house".as_ptr()])
    } else {
        (c"stronghold", vec![c"portal_room".as_ptr()])
    };
    let id = unsafe { mcseed_structure_id_from_name(version, name.as_ptr()) };
    let mut out = vec![Piece::default(); 512];
    let mut count = 0;
    let mut stopped = 0;
    let status = unsafe {
        mcseed_find_structure_pieces(
            ctx,
            id,
            selectors.as_ptr(),
            selectors.len(),
            at.0,
            at.1,
            radius,
            limit,
            out.as_mut_ptr(),
            out.len(),
            &mut count,
            &mut stopped,
        )
    };
    assert_eq!(status, 0);
    assert_eq!(count == limit, stopped != 0);
    assert!(count <= out.len() as u64);
    out.truncate(count as usize);
    out
}

#[test]
fn jigsaw_and_legacy_prefixes_match_full_layout() {
    cases(|ctx, version, seed| {
        let mut spawn = Hit::default();
        assert_eq!(
            unsafe { mcseed_spawn(ctx, &mut spawn, std::ptr::null_mut()) },
            0
        );
        let at = (spawn.x, spawn.z);
        let full = pieces(ctx, version, at, 1024, u64::MAX, true);
        if seed == 0 {
            assert!(!full.is_empty());
        }
        for n in [1, 3, full.len() as u64 + 1] {
            let prefix = pieces(ctx, version, at, 1024, n, true);
            assert_eq!(prefix.len(), full.len().min(n as usize));
            for (a, b) in prefix.iter().zip(&full) {
                assert_eq!(a.fields(), b.fields(), "version={version} seed={seed}");
            }
        }
    });
}

#[test]
fn legacy_piece_scans_match_with_and_without_the_spawn_map() {
    version_cases(&[c"1.7.10", c"1.8.9", c"1.12.2"], |ctx, version, index| {
        for i in 0..24 {
            let seed = sample_seed(3 * i + index);
            let mut spawn = Hit::default();
            unsafe {
                mcseed_context_set_seed(ctx, seed);
                assert_eq!(mcseed_spawn(ctx, &mut spawn, std::ptr::null_mut()), 0);
            }
            let at = (spawn.x, spawn.z);
            let cached = pieces(ctx, version, at, 512, u64::MAX, true);
            unsafe { mcseed_context_set_seed(ctx, seed) };
            let fresh = pieces(ctx, version, at, 512, u64::MAX, true);
            assert_eq!(cached.len(), fresh.len(), "version={version} seed={seed}");
            for (a, b) in cached.iter().zip(&fresh) {
                assert_eq!(a.fields(), b.fields(), "version={version} seed={seed}");
            }
        }
    });
}

fn structures(ctx: Raw, version: i32, name: &CStr, at: (i32, i32), radius: u32) -> Vec<Hit> {
    let id = unsafe { mcseed_structure_id_from_name(version, name.as_ptr()) };
    let mut out = vec![Hit::default(); 128];
    let mut count = 0;
    let mut stopped = 0;
    assert_eq!(
        unsafe {
            mcseed_find_structure(
                ctx,
                id,
                at.0,
                at.1,
                radius,
                u64::MAX,
                out.as_mut_ptr(),
                out.len(),
                &mut count,
                &mut stopped,
            )
        },
        0
    );
    assert_eq!(stopped, 0);
    assert!(count <= out.len() as u64);
    out.truncate(count as usize);
    out
}

fn strongholds(ctx: Raw, version: i32, at: (i32, i32), radius: u32) -> Vec<Hit> {
    structures(ctx, version, c"stronghold", at, radius)
}

#[test]
fn overlapping_structure_scans_match_cold_starts_after_collisions() {
    version_cases(&[c"26.2", c"26.4.1"], |ctx, version, _| {
        let names = [c"village", c"trial_chambers", c"ruined_portal"];
        for seed in [0, u64::MAX] {
            let cold = names.map(|name| {
                unsafe { mcseed_context_set_seed(ctx, seed) };
                structures(ctx, version, name, (-127, 129), 1536)
            });
            for name in names {
                structures(ctx, version, name, (-128, 128), 1792);
            }
            for (name, expected) in names.into_iter().zip(cold) {
                assert_eq!(structures(ctx, version, name, (-127, 129), 1536), expected);
            }
        }
    });
}

#[test]
fn nearest_portal_and_radius_match_unpruned_rings() {
    cases(|ctx, version, seed| {
        // 7000 覆盖完整的前两环，30000 覆盖全部 128 座要塞。
        let far = seed == 0 && version == 0;
        let all = strongholds(ctx, version, (0, 0), if far { 30000 } else { 7000 });
        assert!(if far {
            all.len() == 128
        } else {
            matches!(all.len(), 3 | 9)
        });
        let at = if far {
            (-15233, 9321)
        } else if seed == 0 {
            (0, 0)
        } else {
            (951, -401)
        };
        let nearest = all
            .iter()
            .min_by_key(|p| (p.x + 4 - at.0).pow(2) + (p.z + 4 - at.1).pow(2))
            .unwrap();
        let expected = pieces(ctx, version, (nearest.x, nearest.z), 0, 1, false);
        assert_eq!(expected.len(), 1);
        let mut got = Piece::default();
        assert_eq!(
            unsafe { mcseed_nearest_stronghold_portal(ctx, at.0, at.1, &mut got) },
            0
        );
        assert_eq!(
            got.fields(),
            expected[0].fields(),
            "version={version} seed={seed}"
        );
        let radius = 1700;
        let inside: Vec<_> = all
            .into_iter()
            .filter(|p| (p.x - at.0).pow(2) + (p.z - at.1).pow(2) <= radius * radius)
            .collect();
        assert_eq!(strongholds(ctx, version, at, radius as u32), inside);
    });
}

// 将每张表的五个水平轴按所有端点切分成小区间。每个区间组合必须
// 在两个深度平面上各有一个完整覆盖它的叶子，边界由闭区间共同覆盖。
#[test]
fn surface_planes_cover_every_horizontal_interval() {
    fn paint(edges: &[Vec<i32>], bounds: &[(i32, i32)], cells: &mut [bool]) {
        let Some((axis, rest)) = edges.split_first() else {
            cells[0] = true;
            return;
        };
        let (min, max) = bounds[0];
        let stride = cells.len() / (axis.len() - 1);
        let start = axis.binary_search(&min).unwrap();
        let end = axis.binary_search(&max).unwrap();
        for i in start..end {
            paint(rest, &bounds[1..], &mut cells[i * stride..(i + 1) * stride]);
        }
    }
    for table in ["18", "192", "19", "20", "21wd", "215", "262", "263", "264"] {
        let path = format!(
            "{}/vendor/cubiomes/tables/btree{table}.h",
            env!("CARGO_MANIFEST_DIR")
        );
        let text = std::fs::read_to_string(path).unwrap();
        let text = text
            .lines()
            .map(|line| line.split("//").next().unwrap())
            .collect::<String>();
        let (_, body) = text.split_once("_param[][2]").unwrap();
        let (params, nodes) = body.split_once("};").unwrap();
        let numbers: Vec<i32> = params
            .split(|ch: char| !ch.is_ascii_digit() && ch != '-')
            .filter_map(|n| n.parse().ok())
            .collect();
        let mut leaves = Vec::new();
        for token in nodes.split("0x").skip(1) {
            let node = u64::from_str_radix(&token[..16], 16).unwrap();
            if node >> 56 != 255 {
                continue;
            }
            let param = |axis: usize| {
                let i = 2 * ((node >> (8 * axis)) & 255) as usize;
                (numbers[i], numbers[i + 1])
            };
            let (lo, hi) = param(4);
            if lo == hi && matches!(lo, 0 | 10000) {
                leaves.push((lo, [0, 1, 2, 3, 5].map(param)));
            }
        }
        let mut edges: [Vec<i32>; 5] = std::array::from_fn(|_| Vec::new());
        for (_, bounds) in &leaves {
            for (axis, &(lo, hi)) in edges.iter_mut().zip(bounds) {
                if table == "264" {
                    assert!(lo < hi, "26.4 的水平区间不含右端点");
                }
                axis.extend([lo, hi]);
            }
        }
        for axis in &mut edges {
            axis.sort();
            axis.dedup();
            assert!(axis.len() > 1);
        }
        for plane in [0, 10000] {
            let mut cells = vec![false; edges.iter().map(|e| e.len() - 1).product()];
            for (d, bounds) in &leaves {
                if *d == plane {
                    paint(&edges, bounds, &mut cells);
                }
            }
            assert!(cells.iter().all(|v| *v), "btree{table} depth={plane}");
        }
    }
}

fn version_cases(versions: &[&CStr], test: impl Fn(Raw, i32, usize) + Sync) {
    std::thread::scope(|scope| {
        for (index, &name) in versions.iter().enumerate() {
            let test = &test;
            scope.spawn(move || {
                let version = unsafe { mcseed_version_id_from_name(name.as_ptr()) };
                let ctx = Context(
                    NonNull::new(unsafe { mcseed_context_create_for_version(version) }).unwrap(),
                );
                test(ctx.0.as_ptr(), version, index);
            });
        }
    });
}

fn sample_seed(index: usize) -> u64 {
    (index as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15)
}

const MODERN: &[&CStr] = &[
    c"26.4.1", c"26.4", c"26.3", c"26.2", c"1.21.11", c"1.21.4", c"1.21.1", c"1.20.6", c"1.20.1",
    c"1.19.4", c"1.18.2",
];

fn check_spawn(ctx: Raw, version: i32, seed: u64) {
    let (mut expected, mut got) = (Hit::default(), Hit::default());
    let (mut expected_id, mut id) = (-1, -1);
    unsafe {
        mcseed_context_set_seed(ctx, seed);
        assert_eq!(mcseed_estimated_spawn_reference(ctx, &mut expected), 0);
        assert_eq!(mcseed_estimated_spawn(ctx, &mut got), 0);
        assert_eq!(got, expected, "estimate version={version} seed={seed}");
        assert_eq!(
            mcseed_spawn_reference(ctx, &mut expected, &mut expected_id),
            0
        );
        assert_eq!(mcseed_spawn(ctx, &mut got, std::ptr::null_mut()), 0);
        assert_eq!(
            (got.x, got.z),
            (expected.x, expected.z),
            "version={version} seed={seed}"
        );
        assert_eq!(mcseed_spawn(ctx, &mut got, &mut id), 0);
    }
    assert_eq!(
        (got, id),
        (expected, expected_id),
        "version={version} seed={seed}"
    );
}

#[test]
fn ten_thousand_legacy_spawns_match_cubiomes() {
    let versions = [c"1.16.5", c"1.12.2", c"1.8.9", c"1.7.10"];
    version_cases(&versions, |ctx, version, index| {
        for i in (index..10_000).step_by(versions.len()) {
            check_spawn(ctx, version, sample_seed(i));
        }
    });
}

#[test]
fn modern_spawns_match_cubiomes() {
    version_cases(MODERN, |ctx, version, index| {
        for i in 0..32 {
            check_spawn(ctx, version, sample_seed(i * MODERN.len() + index));
        }
    });
}

#[test]
fn gateway_exits_match_linked_gateway_pos() {
    let mut versions = MODERN.to_vec();
    versions.extend([c"1.16.5", c"1.12.2"]);
    version_cases(&versions, |ctx, version, index| {
        for i in 0..64 {
            let seed = sample_seed(i * versions.len() + index);
            let (mut expected, mut got) = (Hit::default(), Hit::default());
            unsafe {
                mcseed_context_set_seed(ctx, seed);
                assert_eq!(mcseed_gateway_reference(ctx, &mut expected), 0);
                assert_eq!(mcseed_first_end_gateway_exit(ctx, &mut got), 0);
            }
            assert_eq!(got, expected, "version={version} seed={seed}");
        }
    });
}

#[test]
fn far_end_city_is_available_after_the_overflow_rings_disappear() {
    version_cases(
        &[c"26.2", c"26.3", c"26.4", c"26.4.1"],
        |ctx, version, index| {
            let (mut city, mut got) = (Hit::default(), Hit::default());
            let (mut count, mut stopped) = (0, 0);
            unsafe {
                mcseed_context_set_seed(ctx, 0);
                let expected = mcseed_end_city_reference(ctx, 1200, 2, &mut city);
                assert_eq!(expected, i32::from(index > 0), "version={version}");
                assert_eq!((city.x, city.z), (384096, 656));
                assert_eq!(
                    mcseed_find_structure(
                        ctx,
                        city.id,
                        city.x,
                        city.z,
                        0,
                        1,
                        &mut got,
                        1,
                        &mut count,
                        &mut stopped
                    ),
                    0
                );
                assert_eq!(count, expected as u64);
                if count != 0 {
                    assert_eq!(city, got);
                }
            }
        },
    );
}

#[test]
fn city_foundations_match_all_four_cubiomes_corners() {
    let mut versions = MODERN.to_vec();
    versions.extend([c"1.16.5", c"1.12.2"]);
    version_cases(&versions, |ctx, version, index| {
        let mut viable = 0;
        for i in 0..256 {
            let seed = sample_seed(i * versions.len() + index);
            let rx = if i & 1 == 0 { 8 } else { -8 };
            let rz = if i & 2 == 0 { 11 } else { -11 };
            let mut city = Hit::default();
            let mut got = Hit::default();
            let mut count = 0;
            let mut stopped = 0;
            unsafe {
                mcseed_context_set_seed(ctx, seed);
                let expected = mcseed_end_city_reference(ctx, rx, rz, &mut city);
                assert!(matches!(expected, 0 | 1));
                assert_eq!(
                    mcseed_find_structure(
                        ctx,
                        city.id,
                        city.x,
                        city.z,
                        0,
                        1,
                        &mut got,
                        1,
                        &mut count,
                        &mut stopped
                    ),
                    0
                );
                assert_eq!(count, expected as u64, "version={version} seed={seed}");
                assert_eq!(stopped, expected);
                if count != 0 {
                    assert_eq!(city, got);
                    viable += 1;
                }
            }
        }
        assert!(viable > 0 && viable < 256);
    });
}

#[test]
fn octave_bounds_keep_all_witnesses_across_ten_thousand_seeds() {
    version_cases(MODERN, |ctx, version, index| {
        let mushroom = unsafe { mcseed_biome_id_from_name(version, c"mushroom_fields".as_ptr()) };
        let cherry = unsafe { mcseed_biome_id_from_name(version, c"cherry_grove".as_ptr()) };
        for i in (index..10_000).step_by(MODERN.len()) {
            let seed = sample_seed(i);
            unsafe { mcseed_context_set_seed(ctx, seed) };
            let y = (seed % 384) as i32 - 64;
            let area = Area {
                dim: 0,
                x: (seed as i32) % 30_000_000,
                z: ((seed >> 32) as i32) % 30_000_000,
                radius: if i % 31 == 0 { 33 } else { 5 },
                low: y,
                high: y,
            };
            let points = reference(ctx, area);
            // 每颗种子都加入一个确定命中的群系，防止只验证空集。
            for id in [mushroom, cherry, points[points.len() / 2].id] {
                if id < 0 {
                    continue;
                }
                let expected: Vec<_> = points.iter().copied().filter(|p| p.id == id).collect();
                let mut got = vec![Hit::default(); points.len()];
                let n = scan(ctx, area, &[id], u64::MAX, &mut got);
                assert_eq!(
                    &got[..n as usize],
                    expected.as_slice(),
                    "version={version} seed={seed} id={id}"
                );
            }
        }
    });
}

#[test]
fn sorted_candidates_match_all_128_strongholds_including_ties() {
    // 1.18.2 和更早的版本共享环 RNG，由原来的逐版本测试覆盖。
    version_cases(&MODERN[..MODERN.len() - 1], |ctx, version, index| {
        for i in 0..2 {
            let seed = sample_seed(1 + index + i * MODERN.len());
            unsafe { mcseed_context_set_seed(ctx, seed) };
            let all = strongholds(ctx, version, (0, 0), 30_000);
            assert_eq!(all.len(), 128);
            let mut warm = Piece::default();
            assert_eq!(
                unsafe { mcseed_nearest_stronghold_portal(ctx, 0, 0, &mut warm) },
                0
            );
            assert_eq!(unsafe { mcseed_stronghold_locates(ctx) }, 0);
            let mid = ((all[0].x + all[1].x) / 2 + 4, (all[0].z + all[1].z) / 2 + 4);
            for (x, z) in [
                (0, 0),
                (521, -377),
                mid,
                (-15_233, 9321),
                (21345, 3031),
                (i32::MIN, i32::MAX),
            ] {
                // 重设相同种子也必须让全部要塞位置失效，逐次检验冷启动剪枝。
                unsafe { mcseed_context_set_seed(ctx, seed) };
                let nearest = all
                    .iter()
                    .min_by_key(|p| {
                        (i128::from(p.x) + 4 - i128::from(x)).pow(2)
                            + (i128::from(p.z) + 4 - i128::from(z)).pow(2)
                    })
                    .unwrap();
                let mut got = Piece::default();
                assert_eq!(
                    unsafe { mcseed_nearest_stronghold_portal(ctx, x, z, &mut got) },
                    0
                );
                assert_eq!(
                    (got.parent_x, got.parent_z),
                    (nearest.x, nearest.z),
                    "version={version} seed={seed} anchor=({x},{z})"
                );
                let calls = unsafe { mcseed_stronghold_locates(ctx) };
                assert!((1..=128).contains(&calls));
                if (x, z) == (0, 0) {
                    assert!(calls <= 3);
                }
            }
        }
    });
}
