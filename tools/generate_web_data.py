#!/usr/bin/env python3
"""Generate compact, version-accurate catalog and template metadata for web/."""

from __future__ import annotations

import argparse
import glob
import json
import os
import subprocess
from pathlib import Path
from typing import Any

BIOME_ZH: dict[str, str] = {
    "badlands": "恶地",
    "badlands_plateau": "恶地高原",
    "bamboo_jungle": "竹林",
    "bamboo_jungle_hills": "竹林丘陵",
    "basalt_deltas": "玄武岩三角洲",
    "beach": "沙滩",
    "birch_forest": "桦木森林",
    "birch_forest_hills": "桦木森林丘陵",
    "cherry_grove": "樱花树林",
    "cold_ocean": "冷水海洋",
    "crimson_forest": "绯红森林",
    "dappled_forest": "斑驳森林",
    "dark_forest": "黑森林",
    "dark_forest_hills": "黑森林丘陵",
    "deep_cold_ocean": "冷水深海",
    "deep_dark": "深暗之域",
    "deep_frozen_ocean": "封冻深海",
    "deep_lukewarm_ocean": "温水深海",
    "deep_ocean": "深海",
    "deep_warm_ocean": "暖水深海",
    "desert": "沙漠",
    "desert_hills": "沙漠丘陵",
    "desert_lakes": "沙漠湖泊",
    "dripstone_caves": "溶洞",
    "end_barrens": "末地荒地",
    "end_highlands": "末地高地",
    "end_midlands": "末地内陆",
    "eroded_badlands": "风蚀恶地",
    "flower_forest": "繁花森林",
    "forest": "森林",
    "frozen_ocean": "冻洋",
    "frozen_peaks": "冰封山峰",
    "frozen_river": "冻河",
    "giant_spruce_taiga": "巨型云杉针叶林",
    "giant_spruce_taiga_hills": "巨型云杉针叶林丘陵",
    "giant_tree_taiga": "巨型针叶林",
    "giant_tree_taiga_hills": "巨型针叶林丘陵",
    "gravelly_mountains": "沙砾山地",
    "grove": "雪林",
    "ice_caves": "冰洞",
    "ice_spikes": "冰刺之地",
    "jagged_peaks": "尖峭山峰",
    "jungle": "丛林",
    "jungle_edge": "丛林边缘",
    "jungle_hills": "丛林丘陵",
    "lukewarm_ocean": "温水海洋",
    "lush_caves": "繁茂洞穴",
    "mangrove_swamp": "红树林沼泽",
    "meadow": "草甸",
    "modified_badlands_plateau": "恶地高原变种",
    "modified_gravelly_mountains": "沙砾山地变种",
    "modified_jungle": "丛林变种",
    "modified_jungle_edge": "丛林边缘变种",
    "modified_wooded_badlands_plateau": "繁茂恶地高原变种",
    "mountain_edge": "山地边缘",
    "mountains": "山地",
    "mushroom_field_shore": "蘑菇岛岸",
    "mushroom_fields": "蘑菇岛",
    "nether_wastes": "下界荒地",
    "ocean": "海洋",
    "old_growth_birch_forest": "原始桦木森林",
    "old_growth_pine_taiga": "原始松木针叶林",
    "old_growth_spruce_taiga": "原始云杉针叶林",
    "pale_garden": "苍白之园",
    "plains": "平原",
    "river": "河流",
    "savanna": "热带草原",
    "savanna_plateau": "热带高原",
    "shattered_savanna": "破碎热带草原",
    "shattered_savanna_plateau": "破碎热带高原",
    "small_end_islands": "末地小型岛屿",
    "snowy_beach": "积雪沙滩",
    "snowy_mountains": "积雪山地",
    "snowy_plains": "雪原",
    "snowy_slopes": "积雪山坡",
    "snowy_taiga": "积雪针叶林",
    "snowy_taiga_hills": "积雪针叶林丘陵",
    "snowy_taiga_mountains": "积雪针叶林山地",
    "snowy_tundra": "积雪冻原",
    "soul_sand_valley": "灵魂沙峡谷",
    "sparse_jungle": "稀疏丛林",
    "stone_shore": "石岸",
    "stony_peaks": "裸岩山峰",
    "stony_shore": "石岸",
    "sulfur_caves": "硫磺洞穴",
    "sunflower_plains": "向日葵平原",
    "swamp": "沼泽",
    "swamp_hills": "沼泽丘陵",
    "taiga": "针叶林",
    "taiga_hills": "针叶林丘陵",
    "taiga_mountains": "针叶林山地",
    "tall_birch_forest": "高大桦木森林",
    "tall_birch_hills": "高大桦木丘陵",
    "the_end": "末地",
    "the_void": "虚空",
    "warm_ocean": "暖水海洋",
    "warped_forest": "诡异森林",
    "windswept_forest": "风袭森林",
    "windswept_gravelly_hills": "风袭沙砾丘陵",
    "windswept_hills": "风袭丘陵",
    "windswept_savanna": "风袭热带草原",
    "wooded_badlands": "疏林恶地",
    "wooded_badlands_plateau": "繁茂恶地高原",
    "wooded_hills": "繁茂丘陵",
    "wooded_mountains": "繁茂山地",
}

STRUCTURE_ZH: dict[str, str] = {
    "abandoned_camp": "废弃营地",
    "ancient_city": "远古城市",
    "bastion_remnant": "堡垒遗迹",
    "buried_treasure": "埋藏的宝藏",
    "desert_pyramid": "沙漠神殿",
    "end_city": "末地城",
    "fortress": "下界要塞",
    "igloo": "雪屋",
    "jungle_pyramid": "丛林神庙",
    "mansion": "林地府邸",
    "mineshaft": "废弃矿井",
    "monument": "海底神殿",
    "nether_fossil": "下界化石",
    "ocean_ruin": "海底废墟",
    "pillager_outpost": "掠夺者前哨站",
    "ruined_portal": "废弃传送门（主世界）",
    "ruined_portal_nether": "废弃传送门（下界）",
    "shipwreck": "沉船",
    "stronghold": "要塞",
    "swamp_hut": "沼泽小屋",
    "trail_ruins": "古迹废墟",
    "trial_chambers": "试炼密室",
    "village": "村庄",
}

PIECE_GROUP_ZH: dict[str, str] = {
    "animal_pen": "畜栏",
    "armorer": "盔甲匠铺",
    "back_half": "后半船体",
    "blacksmith": "铁匠铺（全部）",
    "blaze_spawner": "烈焰人刷怪笼",
    "butcher": "屠夫屋",
    "cartographer": "制图师屋",
    "church": "教堂",
    "cleric": "牧师/教堂",
    "decor": "装饰部件",
    "degraded": "破损沉船",
    "farm": "农田",
    "farmer": "农夫/农田",
    "feature": "村庄特征",
    "fisher": "渔夫屋",
    "fisherman": "渔夫屋",
    "fletcher": "制箭师屋",
    "front_half": "前半船体",
    "full": "完整沉船",
    "giant": "巨型传送门",
    "house": "任意房屋",
    "intact": "完好沉船",
    "lamp": "路灯",
    "large_house": "大型房屋",
    "leatherworker": "皮匠屋",
    "librarian": "图书管理员屋",
    "library": "图书馆",
    "mason": "石匠屋",
    "mast": "带桅杆沉船",
    "medium_house": "中型房屋",
    "meeting_point": "集会中心",
    "nether_wart_room": "下界疣楼梯间",
    "normal": "普通传送门",
    "portal_room": "末地传送门房",
    "profession_house": "职业房屋",
    "residential": "民居",
    "road": "道路",
    "shepherd": "牧羊人屋",
    "ship": "末地船",
    "small_house": "小型房屋",
    "smith": "铁匠铺（全部）",
    "stable": "马厩",
    "street": "街道",
    "tannery": "制革坊",
    "temple": "神殿/教堂",
    "terminator": "道路尽头",
    "toolsmith": "工具匠铺",
    "town_center": "城镇中心",
    "weaponsmith": "武器匠铺",
    "well": "水井",
    "wood_hut": "木屋",
    "zombie": "僵尸村庄",
}

TEMPLATE_META: dict[str, dict[str, str]] = {
    "cross_dim_26_4_1_speedrun": {
        "zh": "26.4.1 跨维度速通",
        "en": "26.4.1 Cross-Dimension Speedrun",
        "desc_zh": "出生点附近铁匠铺，下界堡垒+要塞，末地折跃门带船末地城。",
        "desc_en": "Blacksmith near spawn, bastion & fortress in Nether, End city with ship near gateway.",
        "cat": "cross_dim",
    },
    "ice_caves_camp_26_4_1": {
        "zh": "26.4.1 冰洞与废弃营地",
        "en": "26.4.1 Ice Caves & Abandoned Camp",
        "desc_zh": "出生点 256 格废弃营地 + 512 格 Y=-32..0 冰洞。",
        "desc_en": "Abandoned camp within 256 and ice caves (Y=-32..0) within 512 of spawn.",
        "cat": "latest",
    },
    "ice_caves_camp_26_4": {
        "zh": "26.4 冰洞定高搜索",
        "en": "26.4 Ice Caves Fixed Height",
        "desc_zh": "出生点 384 格废弃营地 + 512 格 Y=-16 冰洞。",
        "desc_en": "Abandoned camp within 384 and ice caves at Y=-16 within 512.",
        "cat": "latest",
    },
    "dappled_forest_camp_26_3": {
        "zh": "26.3 斑驳森林与废弃营地",
        "en": "26.3 Dappled Forest & Camp",
        "desc_zh": "出生点附近废弃营地与斑驳森林。",
        "desc_en": "Abandoned camp and dappled forest near spawn.",
        "cat": "latest",
    },
    "cross_dim_26_2_speedrun": {
        "zh": "26.2 跨维度速通",
        "en": "26.2 Cross-Dimension Speedrun",
        "desc_zh": "26.2 铁匠铺 + 下界双结构 + 带船末地城。",
        "desc_en": "26.2 blacksmith, Nether bastion + fortress, and End city ship.",
        "cat": "cross_dim",
    },
    "spawn_blacksmith_stronghold_26_2": {
        "zh": "26.2 铁匠铺 + 传送门 + 多眼要塞",
        "en": "26.2 Blacksmith, Portal & 3+ Eyes",
        "desc_zh": "村庄铁匠铺、废弃传送门，且最近要塞至少 3 眼。",
        "desc_en": "Village blacksmith, ruined portal, and nearest stronghold with 3..12 eyes.",
        "cat": "speedrun",
    },
    "cross_dim_1_21_1_all_in_one": {
        "zh": "1.21.1 试炼全维度开局",
        "en": "1.21.1 Trial Chambers All-in-One",
        "desc_zh": "村庄 + 试炼密室 + 下界堡垒 + 末地城。",
        "desc_en": "Village, trial chambers, Nether bastion, and End city.",
        "cat": "cross_dim",
    },
    "cross_dim_1_20_1_survival": {
        "zh": "1.20.1 樱花跨维度生存",
        "en": "1.20.1 Cherry Grove Survival",
        "desc_zh": "铁匠铺 + 樱花树林 + 下界堡垒 + 末地城。",
        "desc_en": "Village blacksmith, cherry grove, bastion remnant, and End city.",
        "cat": "cross_dim",
    },
    "speedrun_1_16_5_fsg": {
        "zh": "1.16.5 FSG 速通开局",
        "en": "1.16.5 FSG Speedrun",
        "desc_zh": "紧凑开局：村庄、传送门、下界堡垒与要塞、末地城。",
        "desc_en": "Tight FSG setup across Overworld, Nether, and End.",
        "cat": "speedrun",
    },
    "legacy_1_12_2_blacksmith_end": {
        "zh": "1.12.2 经典跨维度",
        "en": "1.12.2 Classic Cross-Dimension",
        "desc_zh": "旧版村庄铁匠铺 + 下界要塞 + 末地城。",
        "desc_en": "Legacy blacksmith, Nether fortress, and End city.",
        "cat": "legacy",
    },
    "legacy_1_7_10_classic": {
        "zh": "1.7.10 经典生存开局",
        "en": "1.7.10 Classic Start",
        "desc_zh": "旧版村庄铁匠铺 + 沙漠神殿 + 下界要塞。",
        "desc_en": "Legacy blacksmith, desert pyramid, and Nether fortress.",
        "cat": "legacy",
    },
    "legacy_1_7_10_mushroom_spawn": {
        "zh": "1.7.10 蘑菇岛周边",
        "en": "1.7.10 Mushroom Island",
        "desc_zh": "出生点附近蘑菇岛与经典结构。",
        "desc_en": "Mushroom fields and classic structures near spawn.",
        "cat": "legacy",
    },
    "legacy_1_8_9_blacksmith_stronghold": {
        "zh": "1.8.9 铁匠铺与要塞",
        "en": "1.8.9 Blacksmith & Stronghold",
        "desc_zh": "1.8.9 旧版铁匠铺与最近要塞眼数筛选。",
        "desc_en": "1.8.9 legacy village blacksmith and stronghold filter.",
        "cat": "legacy",
    },
    "legacy_monument_mansion_1_12_2": {
        "zh": "1.12.2 海底神殿 + 林地府邸",
        "en": "1.12.2 Monument & Mansion",
        "desc_zh": "出生点附近同时拥有海底神殿与林地府邸。",
        "desc_en": "Ocean monument and woodland mansion near spawn.",
        "cat": "legacy",
    },
    "advanced": {
        "zh": "布尔逻辑嵌套示例（any / not）",
        "en": "Boolean Logic (any / not)",
        "desc_zh": "演示任一生物群系、结构集合与排除掠夺者前哨站。",
        "desc_en": "Combines nested any/not rules with biome and structure filters.",
        "cat": "general",
    },
    "deep_underground_26_2": {
        "zh": "26.2 深层地下探险",
        "en": "26.2 Deep Underground",
        "desc_zh": "远古城市 + 试炼密室 + 硫磺洞穴。",
        "desc_en": "Ancient city, trial chambers, and sulfur caves.",
        "cat": "biomes",
    },
    "end_double_city_ship_26_2": {
        "zh": "双末地船末地城",
        "en": "Double End City Ships",
        "desc_zh": "首个折跃门外岛出口 768 格内至少 2 艘末地船。",
        "desc_en": "At least 2 End ships within 768 blocks of the first End gateway.",
        "cat": "structures",
    },
    "high_eyes_stronghold_26_2": {
        "zh": "高眼数要塞（6-12 眼）",
        "en": "High-Eye Stronghold (6–12)",
        "desc_zh": "搜索最近要塞传送门自带 6 至 12 颗末影之眼。",
        "desc_en": "Nearest stronghold portal with 6 to 12 preset Eyes of Ender.",
        "cat": "speedrun",
    },
    "mansion_monument_26_2": {
        "zh": "林地府邸 + 海底神殿",
        "en": "Mansion & Ocean Monument",
        "desc_zh": "现代版本出生点附近同时出现林地府邸与海底神殿。",
        "desc_en": "Woodland mansion and ocean monument near spawn.",
        "cat": "structures",
    },
    "nether_bastion_fortress_1_16_5": {
        "zh": "1.16.5 下界双结构",
        "en": "1.16.5 Nether Bastion & Fortress",
        "desc_zh": "下界出生投影附近同时有堡垒遗迹与下界要塞。",
        "desc_en": "Bastion remnant and Nether fortress near Nether spawn.",
        "cat": "speedrun",
    },
    "ocean_loot_26_2": {
        "zh": "海洋探宝开局",
        "en": "Ocean Loot Start",
        "desc_zh": "沉船、埋藏宝藏与海洋结构组合。",
        "desc_en": "Shipwreck, buried treasure, and ocean structures near spawn.",
        "cat": "structures",
    },
    "quad_spawn_structures_26_2": {
        "zh": "出生点四结构聚合",
        "en": "Quad Spawn Structures",
        "desc_zh": "出生点周边同时聚合 4 种主世界结构。",
        "desc_en": "Four distinct Overworld structures clustered near spawn.",
        "cat": "structures",
    },
    "random_search": {
        "zh": "随机遍历基础模板",
        "en": "Random Search Starter",
        "desc_zh": "平原/森林出生 + 村庄 + 下界结构随机搜索。",
        "desc_en": "Random-order search with spawn biome, village, and Nether structure.",
        "cat": "general",
    },
    "rare_biomes_26_2": {
        "zh": "稀有生物群系聚合",
        "en": "Rare Biomes Cluster",
        "desc_zh": "樱花树林 + 苍白之园 + 蘑菇岛齐聚出生点周边。",
        "desc_en": "Cherry grove, pale garden, and mushroom fields near spawn.",
        "cat": "biomes",
    },
    "shipwreck_treasure_1_16_5": {
        "zh": "1.16.5 沉船 + 宝藏 + 铁匠铺",
        "en": "1.16.5 Shipwreck, Treasure & Blacksmith",
        "desc_zh": "出生点附近沉船、埋藏宝藏与村庄铁匠铺。",
        "desc_en": "Shipwreck, buried treasure, and village blacksmith near spawn.",
        "cat": "structures",
    },
    "stronghold_eyes": {
        "zh": "3 眼以上要塞",
        "en": "Stronghold 3+ Eyes",
        "desc_zh": "最近要塞传送门初始至少 3 颗末影之眼。",
        "desc_en": "Nearest stronghold portal with 3 to 12 preset eyes.",
        "cat": "speedrun",
    },
    "sulfur_caves": {
        "zh": "26.2 硫磺洞穴",
        "en": "26.2 Sulfur Caves",
        "desc_zh": "顺序搜索出生点 1024 格 Y=-64..32 硫磺洞穴。",
        "desc_en": "Sequential scan for sulfur caves within 1024 blocks (Y=-64..32).",
        "cat": "biomes",
    },
    "trail_ruins_survival_1_20_1": {
        "zh": "1.20.1 古迹废墟生存",
        "en": "1.20.1 Trail Ruins Survival",
        "desc_zh": "古迹废墟 + 樱花树林 + 村庄 + 下界要塞。",
        "desc_en": "Trail ruins, cherry grove, village, and Nether fortress.",
        "cat": "cross_dim",
    },
    "trial_blacksmith_1_21_1": {
        "zh": "1.21.1 试炼密室 + 铁匠铺",
        "en": "1.21.1 Trial Chambers & Blacksmith",
        "desc_zh": "铁匠铺 + 试炼密室 + 下界要塞。",
        "desc_en": "Village blacksmith, trial chambers, and Nether fortress.",
        "cat": "structures",
    },
    "village_and_nether": {
        "zh": "顺序搜索：村庄与下界",
        "en": "Sequential: Village & Nether",
        "desc_zh": "顺序遍历，平原/森林出生 + 村庄 + 下界结构。",
        "desc_en": "Sequential scan for plains/forest spawn, village, and Nether structure.",
        "cat": "general",
    },
    "village_blacksmith": {
        "zh": "村庄铁匠铺（基础）",
        "en": "Village Blacksmith (Basic)",
        "desc_zh": "出生点 1024 格内含铁匠铺的村庄。",
        "desc_en": "Village with a blacksmith within 1024 blocks of spawn.",
        "cat": "general",
    },
}


def run_json(binary: str, args: list[str]) -> Any:
    raw = subprocess.check_output([binary, *args], text=True)
    return json.loads(raw)


def title_from_id(identifier: str) -> str:
    return identifier.replace("_", " ").title()


def build_payload(binary: str, examples_dir: Path) -> dict[str, Any]:
    versions = run_json(binary, ["list", "versions", "--json"])

    biomes_list: list[dict[str, str]] = []
    biome_index: dict[tuple[str, str], int] = {}

    structs_list: list[dict[str, str]] = []
    struct_index: dict[tuple[str, str], int] = {}

    pieces_by_struct: dict[str, list[dict[str, str]]] = {}
    piece_index: dict[tuple[str, str, str], int] = {}

    version_catalogs: dict[str, dict[str, Any]] = {}

    for ver in versions:
        vn = ver["name"]
        v_biomes = run_json(binary, ["--mc-version", vn, "list", "biomes", "--json"])
        v_structs = run_json(binary, ["--mc-version", vn, "list", "structures", "--json"])
        v_pieces = run_json(binary, ["--mc-version", vn, "list", "pieces", "--json"])

        b_indices: list[int] = []
        for b in v_biomes:
            key = (b["name"], b["dimension"])
            idx = biome_index.get(key)
            if idx is None:
                idx = len(biomes_list)
                biome_index[key] = idx
                biomes_list.append(
                    {
                        "id": b["name"],
                        "dim": b["dimension"],
                        "zh": BIOME_ZH.get(b["name"], b["name"]),
                        "en": title_from_id(b["name"]),
                    }
                )
            b_indices.append(idx)

        s_indices: list[int] = []
        for s in v_structs:
            key = (s["name"], s["dimension"])
            idx = struct_index.get(key)
            if idx is None:
                idx = len(structs_list)
                struct_index[key] = idx
                structs_list.append(
                    {
                        "id": s["name"],
                        "dim": s["dimension"],
                        "zh": STRUCTURE_ZH.get(s["name"], s["name"]),
                        "en": title_from_id(s["name"]),
                    }
                )
            s_indices.append(idx)

        p_map: dict[str, list[int]] = {}
        for p in v_pieces:
            st = p["structure"]
            plist = pieces_by_struct.setdefault(st, [])
            key = (st, p["name"], p["kind"])
            idx = piece_index.get(key)
            if idx is None:
                idx = len(plist)
                piece_index[key] = idx
                entry: dict[str, str] = {"id": p["name"], "k": "g" if p["kind"] == "group" else "p"}
                if p["kind"] == "group" and p["name"] in PIECE_GROUP_ZH:
                    entry["zh"] = PIECE_GROUP_ZH[p["name"]]
                plist.append(entry)
            p_map.setdefault(st, []).append(idx)

        version_catalogs[vn] = {
            "b": b_indices,
            "s": s_indices,
            "p": p_map,
        }

    # Deduplicate identical piece lists per structure across versions via reference table
    piece_sets: list[list[int]] = []
    piece_set_index: dict[tuple[int, ...], int] = {}
    for vn, cat in version_catalogs.items():
        compact_p: dict[str, int] = {}
        for st, indices in cat["p"].items():
            key = tuple(indices)
            sid = piece_set_index.get(key)
            if sid is None:
                sid = len(piece_sets)
                piece_set_index[key] = sid
                piece_sets.append(indices)
            compact_p[st] = sid
        cat["p"] = compact_p

    # Load all example templates in curated order (priority templates first, then alphabetical)
    priority_order = [
        "cross_dim_26_4_1_speedrun",
        "ice_caves_camp_26_4_1",
        "dappled_forest_camp_26_3",
        "spawn_blacksmith_stronghold_26_2",
        "cross_dim_1_21_1_all_in_one",
        "cross_dim_1_20_1_survival",
        "speedrun_1_16_5_fsg",
        "legacy_1_12_2_blacksmith_end",
        "legacy_1_7_10_classic",
        "advanced",
    ]
    all_files = sorted(glob.glob(str(examples_dir / "*.json")))
    by_slug = {Path(p).stem: Path(p) for p in all_files}
    ordered_slugs = [s for s in priority_order if s in by_slug] + [
        s for s in sorted(by_slug.keys()) if s not in priority_order
    ]

    templates: list[dict[str, Any]] = []
    for slug in ordered_slugs:
        path = by_slug[slug]
        with path.open("r", encoding="utf-8") as fh:
            config = json.load(fh)
        meta = TEMPLATE_META.get(
            slug,
            {
                "zh": slug,
                "en": title_from_id(slug),
                "desc_zh": "",
                "desc_en": "",
                "cat": "general",
            },
        )
        templates.append(
            {
                "id": slug,
                "file": f"examples/{path.name}",
                "zh": meta["zh"],
                "en": meta["en"],
                "desc_zh": meta["desc_zh"],
                "desc_en": meta["desc_en"],
                "cat": meta["cat"],
                "config": config,
            }
        )

    return {
        "versions": versions,
        "biomes": biomes_list,
        "structures": structs_list,
        "pieces": pieces_by_struct,
        "pieceSets": piece_sets,
        "catalogs": version_catalogs,
        "templates": templates,
    }


def main() -> None:
    parser = argparse.ArgumentParser(description="Generate web/data.js from mcseed-finder metadata.")
    parser.add_argument(
        "--binary",
        default="./target/release/mcseed-finder",
        help="Path to compiled mcseed-finder binary",
    )
    parser.add_argument(
        "--examples",
        default="examples",
        help="Directory containing example JSON templates",
    )
    parser.add_argument(
        "--output",
        default="web/data.js",
        help="Output JS data file path",
    )
    args = parser.parse_args()

    payload = build_payload(args.binary, Path(args.examples))
    out_path = Path(args.output)
    out_path.parent.mkdir(parents=True, exist_ok=True)
    serialized = json.dumps(payload, ensure_ascii=False, separators=(",", ":"))
    out_path.write_text(
        "// Auto-generated by tools/generate_web_data.py. Do not edit by hand.\n"
        f"window.MCSEED_DATA = {serialized};\n",
        encoding="utf-8",
    )
    size_kb = os.path.getsize(out_path) / 1024
    print(
        f"Wrote {out_path} ({size_kb:.1f} KiB): "
        f"{len(payload['versions'])} versions, "
        f"{len(payload['biomes'])} biomes, "
        f"{len(payload['structures'])} structures, "
        f"{len(payload['templates'])} templates"
    )


if __name__ == "__main__":
    main()
