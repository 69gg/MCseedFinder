# MCSeed Finder

[English](README.md) | 简体中文

MCSeed Finder 在同一个命令行程序中支持 12 个 Minecraft Java 版本，默认使用 **26.2**。它可以按出生生物群系、周边生物群系、三维度结构，以及结构内部的具体部件组合筛选种子；例如村庄铁匠铺和各类房屋、沉船变体、埋藏宝藏箱、最近要塞传送门的已有末影之眼或末地船。搜索默认使用多核 CPU，也可以在 Linux x86_64 上选择 CUDA 或 ROCm/HIP 加速。

世界生成核心随项目一起放在 `vendor/cubiomes/`，构建时编译为本地静态代码。程序的构建、运行和测试都不会读取 `sources/`、Minecraft JAR、游戏安装目录或其他被 Git 忽略的输入。

## 构建

需要 Rust 工具链和支持 C11 的 C 编译器：

```bash
cargo build --release
./target/release/mcseed-finder --help
```

第一次构建需要从 crates.io 获取 Rust 通用依赖。Minecraft 世界生成实现已经纳入仓库，不会在构建或运行时下载游戏文件。

默认构建不依赖任何 GPU SDK。Linux x86_64 可以按显卡平台构建一个 GPU 变体；两个 feature 互斥：

```bash
# NVIDIA：需要 CUDA Toolkit（nvcc）
cargo build --release --features cuda

# AMD：需要 ROCm HIP SDK（hipcc）
cargo build --release --features rocm
```

构建脚本会从 `PATH` 查找 `nvcc`/`hipcc`，也接受 `NVCC` 或 `HIPCC` 指定编译器。GPU 变体仍保留完整 CPU 搜索路径；默认 `--accelerator auto` 会在有可下推条件且设备可用时启用已编译的后端，否则说明原因并回退 CPU。完整的构建要求、工作方式和调优建议见 [GPU 加速说明](docs/GPU.zh-CN.md)。

## 语言切换

命令行帮助、进度日志、条件描述与错误提示默认使用英文，可随时切换为简体中文：

```bash
# 通过全局命令行参数切换（可放在子命令前或后，包括 --help）
mcseed-finder --lang zh --help
mcseed-finder check 0 --spawn-biome forest --lang zh

# 通过环境变量切换（--lang 优先级高于 MCSEED_LANG）
MCSEED_LANG=zh mcseed-finder find --random --count 5 --structure-near village:512
```

支持的值为 `en`（默认）和 `zh`。

## 选择 Minecraft 版本

程序支持 `26.2`、`1.21.11`、`1.21.4`、`1.21.1`、`1.20.6`、`1.20.1`、`1.19.4`、`1.18.2`、`1.16.5`、`1.12.2`、`1.8.9`、`1.7.10`。

```bash
mcseed-finder list versions --json
mcseed-finder --mc-version 1.7.10 list structures
mcseed-finder check 0 --mc-version 1.12.2 --stronghold-eyes 0..12 --format jsonl
mcseed-finder find --mc-version 1.20.1 --structure-near village:512 --count 3
```

`--mc-version` 可以写在 `find`、`check` 或 `list` 前后。它优先于 JSON 顶层的 `"version": "1.20.1"`。两处都省略时使用 `26.2`。`--version` 和 `-V` 仍显示程序版本。`1.20.1` 与 `1.20.6` 共用 Cubiomes 的 `MC_1_20_6` 生成器，JSONL 报告和村庄数据查找都保留所选版本名。

`list versions --json` 为每个版本返回名称 `name`、默认标记 `default`、主世界上下界 `y_min` 和 `y_max`、要塞数量与环参数、末地折跃门标记 `end_gateway` 以及 `gpu_spawn`、`gpu_stronghold`、`gpu_end_gateway`。GPU 标记表示算法支持情况。实际启用还需要相应的构建选项和可用设备。

| 已注册版本 | 主世界 Y 范围（含端点） | 要塞数 | 末地默认锚点 |
|---|---|---:|---|
| 1.18.2 至 26.2 | -64 至 319 | 128 | `end_gateway` |
| 1.12.2、1.16.5 | 0 至 255 | 128 | `end_gateway` |
| 1.7.10、1.8.9 | 0 至 255 | 3 | `origin` |

`biome_near` 在三个维度都默认使用 Y=64。下界允许 0 至 127，末地允许 0 至 255。没有折跃门的版本会拒绝显式指定的 `end_gateway` 和别名 `end_gateway_exit`。

`list biomes`、`list structures` 和 `list pieces` 只列出所选版本可用的名称。所有版本都支持搜索村庄起点。目前只有 26.2 提供村庄部件数据。其他版本执行 `list pieces --structure village --json` 会返回 `[]`，指定村庄部件条件会在搜索前报错。

## 常用命令

列出程序实际接受的名称：

```bash
mcseed-finder list biomes
mcseed-finder list structures
mcseed-finder list structures --json
mcseed-finder list pieces --structure village
mcseed-finder list pieces --structure shipwreck --json
```

检查单个种子：

```bash
mcseed-finder check 0 --spawn-biome plains,forest
```

检查出生点 1024 格内的村庄是否包含铁匠铺。现代村庄中的 `blacksmith` 分组包含盔甲匠、武器匠和工具匠房屋：

```bash
mcseed-finder check 0 --piece-near village:blacksmith:1024
```

也可以寻找任一房屋、指定模板、完整沉船或埋藏宝藏箱：

```bash
mcseed-finder find --piece-near village:house:1024 --count 5
mcseed-finder find --piece-near village:village/plains/houses/plains_library_1:1024
mcseed-finder find --piece-near shipwreck:full:4096
mcseed-finder find --piece-near buried_treasure:buried_treasure/chest:4096
```

查询从出生点投掷末影之眼会定位到的最近要塞。`0..12` 只查询并报告，指定精确值或更窄范围即可筛选：

```bash
mcseed-finder check 0 --stronghold-eyes 0..12
mcseed-finder find --random --count 5 --stronghold-eyes 3..12
```

搜索出生在平原或森林、出生点 1024 格内有村庄，并且进入下界后 512 格内有堡垒或堡垒遗迹的种子：

```bash
mcseed-finder find \
  --start 0 \
  --end 1000000 \
  --count 5 \
  --spawn-biome plains,forest \
  --structure-near village:1024 \
  --structure-near fortress,bastion_remnant:512 \
  --progress
```

随机搜索完整 64 位种子空间，并持续到找到 10 个结果：

```bash
mcseed-finder find \
  --random \
  --count 10 \
  --spawn-biome plains,forest \
  --structure-near village:1024 \
  --progress
```

程序默认使用系统报告的全部可用逻辑 CPU。也可以显式指定线程数，并用随机化键复现一次搜索：

```bash
mcseed-finder find \
  --config examples/random_search.json \
  --threads 12 \
  --progress
```

GPU 变体使用 `auto`、`cuda` 或 `rocm`，`hip` 是 `rocm` 的别名；多卡机器可指定设备索引：

```bash
mcseed-finder find \
  --random \
  --count 5 \
  --accelerator rocm \
  --gpu-device 0 \
  --structure-near ruined_portal:256 \
  --piece-near village:blacksmith:512 \
  --progress
```

从 1.18.2 起，GPU 可以分两轮估算出生点。程序先按结构与出生点的最大可能距离排除不满足条件的种子，再逐步缩小半径。1.19.4 及之后的已注册版本还支持要塞同心环预筛。CPU 负责核对地表落脚位置、生物群系、结构位置和部件。

搜索周边生物群系：

```bash
# 主世界出生点 2000 格内，在 Y=64 处存在蘑菇岛
mcseed-finder find --biome-near overworld:mushroom_fields:2000:64

# 下界出生投影点 512 格内，在 Y=32..96 存在诡异森林或绯红森林
mcseed-finder find --biome-near nether:warped_forest,crimson_forest:512:32..96

# 26.2 新增硫磺洞穴
mcseed-finder check 0 --biome-near overworld:sulfur_caves:1024:-64..64

# 首次击杀末影龙后，穿过第一座折跃门到达的外岛出口 500 格内有末地城
mcseed-finder find --structure-near end_city:500
```

命令行快捷条件的规则：

- `--spawn-biome BIOME[,BIOME]`：逗号内为“任一”。
- `--biome-near DIMENSION:BIOME[,BIOME]:RADIUS[:Y|Y_MIN..Y_MAX]`。
- `--structure-near STRUCTURE[,STRUCTURE]:RADIUS`：结构自身决定维度；主世界默认以出生点为中心，下界默认以 `floor(spawn / 8)` 为中心，末地有折跃门时默认以首个外岛出口为中心，否则使用原点。
- `--piece-near STRUCTURE:PIECE[,PIECE]:RADIUS`：逗号内为“任一子部件”；`--substructure-near` 是等价别名。半径判断父结构起点，命中同时报告具体部件坐标与父结构起点。
- `--stronghold-eyes EYES|MIN..MAX`：按末影之眼原版定位规则选择距出生点最近的要塞，并筛选传送门框架初始已有眼数；`--end-portal-eyes` 是等价别名。
- 同一种快捷参数可以重复，重复的条件之间为“并且”。
- 顺序模式使用半开区间 `[start, end)`；每批结果会按遍历位置合并，因此不同线程数会返回相同的最小匹配种子。
- `find --random` 使用完整有符号 64 位种子空间的伪随机全排列，不会重复抽取种子。省略 `--random-seed` 时会生成随机化键并立即写到 stderr；使用相同键和条件可以复现相同结果顺序。
- 命令行显式传入 `--random` 时会覆盖配置文件中的 `start`/`end`，便于复用只为顺序搜索编写的条件文件；JSON 自身若设置 `"random": true`，则不能再包含 `start`/`end`。
- `--count N` 指定目标结果数。随机模式省略 `--max-attempts` 时会持续搜索到找满，或在理论上遍历完全部 2^64 个种子；可以随时按 Ctrl+C 停止。
- `--threads N` 控制并行度，默认使用 `available_parallelism` 返回的可用逻辑 CPU 数。工作线程和各自的世界生成上下文会在整次搜索中复用；GPU 模式下它主要影响粗筛幸存者的出生点细化和最终复核，动态分片会让空闲核心继续领取长尾任务。
- `--batch-size` 控制 GPU 批处理、进度刷新和停止检查粒度，默认 4096。出生点管线会缓存外层候选的噪声状态，因此超大批次会明显增加显存占用且不保证更快；建议用固定种子短测 10000、20000、40000 等档位。10 GB RX 6750 GRE 上，本项目的重出生点组合实测约 40000 最快，`120000` 略慢且停止延迟更大。
- `--accelerator auto|cpu|cuda|rocm` 控制搜索后端。`auto` 是默认值；显式选择 CUDA/ROCm 时，后端未编译、设备不可用或条件无法安全下推都会直接报错。
- `--gpu-device INDEX` 选择 GPU，默认是 0；它不能和 `--accelerator cpu` 一起使用。`native/version.c` 声明各版本的 GPU 出生点能力。不支持的版本由 CPU 计算出生点。
- `--format jsonl` 适合交给其他程序继续处理。匹配失败时 `check` 和没有结果的 `find` 返回退出码 1，参数或运行错误返回 2。

## JSON 配置

复杂条件使用 JSON。命令行条件会追加到配置中的 `conditions`：

```bash
mcseed-finder find --config examples/village_and_nether.json
mcseed-finder check 0 --config examples/village_and_nether.json --format jsonl
mcseed-finder find --config examples/random_search.json
mcseed-finder find --config examples/village_blacksmith.json
mcseed-finder find --config examples/stronghold_eyes.json
```

基本格式：

```json
{
  "version": "26.2",
  "search": {
    "start": 0,
    "end": 1000000,
    "results": 5,
    "threads": 8,
    "batch_size": 4096,
    "accelerator": "auto"
  },
  "conditions": [
    {
      "type": "spawn_biome",
      "any_of": ["plains", "forest"]
    },
    {
      "type": "structure_near",
      "any_of": ["village"],
      "radius": 1024,
      "min_count": 1
    },
    {
      "type": "structure_piece_near",
      "structure": "village",
      "any_of": ["blacksmith"],
      "anchor": "spawn",
      "radius": 1024,
      "min_count": 1
    },
    {
      "type": "stronghold_eyes",
      "anchor": "spawn",
      "min_eyes": 3,
      "max_eyes": 12
    },
    {
      "type": "biome_near",
      "dimension": "overworld",
      "any_of": ["mushroom_fields"],
      "anchor": "spawn",
      "radius": 2000,
      "y": 64
    }
  ]
}
```

`search.accelerator` 接受 `auto`、`cpu`、`cuda`、`rocm`（以及 `hip` 别名），`search.gpu_device` 是可选的非负设备索引。命令行值优先于 JSON。

JSON 中也可以启用随机模式。随机模式不能同时设置 `start`/`end`：

```json
{
  "search": {
    "random": true,
    "random_seed": 20260725,
    "max_attempts": 100000000,
    "results": 5,
    "threads": 12,
    "batch_size": 4096
  }
}
```

支持的条件：

- `spawn_biome`：字段 `any_of`。
- `biome_near`：字段 `dimension`、`any_of`、`radius`，可选 `anchor`、`y` 或 `y_min`/`y_max`、`min_count`、`max_count`。
- `structure_near`：字段 `any_of`、`radius`，可选 `dimension`、`anchor`、`min_count`、`max_count`。
- `structure_piece_near`（别名 `substructure_near`）：字段 `structure`、`any_of`、`radius`，可选 `anchor`、`min_count`、`max_count`。计数对象是匹配的部件实例，不是父结构数量。
- `stronghold_eyes`：可选 `anchor`、`eyes`、`min_eyes`、`max_eyes`。`eyes` 表示精确值且不能和范围字段并用；范围缺省为 `0..=12`，默认锚点是出生点。
- `all` / `any`：字段 `conditions`，可任意递归组合。
- `not`：字段 `condition`。

`anchor` 可以是 `origin`、`spawn`、`nether_spawn`、`end_gateway`，也可以是自定义坐标，例如 `{"x": 1200, "z": -300}`。`end_gateway` 表示首次击杀末影龙后生成的第一座主岛折跃门所链接的外岛出口；兼容别名是 `end_gateway_exit`。支持折跃门的版本默认使用该锚点。显式写 `origin` 可指定以 `(0, 0)` 为中心。用 `min_count: 0, max_count: 0` 可以表达“范围内不能有该目标”。配置采用严格字段校验，拼错的字段会直接报错。

## 支持范围和精度

`list structures` 列出 26.2 的全部内置结构族：村庄、沙漠神殿、雪屋、丛林神庙、沼泽小屋、掠夺者前哨站、远古城市、海底神殿、林地府邸、埋藏的宝藏、废弃矿井、废弃传送门、沉船、海底废墟、下界要塞、堡垒遗迹、下界化石、末地城、要塞、古迹废墟和试炼密室；废弃传送门按主世界和下界分别提供名称。

- 生物群系范围按 Minecraft 的 4×4×4 噪声生物群系单元扫描；圆形半径按水平方块距离判断。跨 Y 范围会检查所有相交的生物群系单元。
- 从 1.18 起，程序按气候适应度搜索出生点。更早的版本先定位生物群系，再沿用定位时的随机数状态查找落脚点。程序在近似地表 Y 上按方块读取出生生物群系。由于不生成完整方块区块，极少数种子的最终落脚方块仍可能与游戏有少量偏差。
- 大部分结构会执行随机放置、生物群系和已实现的地形可用性检查。沙漠神殿、丛林神庙、林地府邸的地表高度是近似检查；废弃传送门和下界化石还可能因完整区块内部地形而生成失败。`list structures` 会逐项显示精度等级。
- 村庄部件使用从对应版本原版数据提取的模板池权重、模板尺寸和 Jigsaw 连接点，并复现旧式随机源、连接优先级、旋转、碰撞、回退池及最大深度。水平布局与随机序列按 26.2 实现；`WORLD_SURFACE_WG` 使用随项目编译的地形噪声近似，因此极端地形中的 Y 坐标或后续分支可能出现偏差。`list pieces` 会逐项显示这一精度。
- `stronghold_eyes` 在 1.9 之前遍历 3 个要塞，此后遍历 128 个要塞。程序按候选区块中心到锚点的距离选择最近者，再调用 Cubiomes 生成传送门房。1.12.2 及之前的版本采用不加装饰盐的区块随机种子，眼数按估算值使用。JSON 命中中的 `eye_count` 是 0..12，`eye_mask` 是低 12 位框架分布；两者表示世界首次生成时的状态，不包含玩家在已有存档中的修改。
- `end_gateway` 会复现世界种子决定的 20 座主岛折跃门顺序，选择首次屠龙后生成的第一座，并按末地岛屿与地表噪声寻找其链接的外岛折跃门坐标；若向外搜索完整 16 步仍没有可用区块，也会复现原版生成临时末地岛的回退路径。比较使用外岛折跃门的水平坐标；后续复活末影龙生成的另外 19 座门不参与这个锚点。
- 这里筛选的是默认世界类型；不支持大型生物群系、数据包改写的世界生成或自定义维度。

以下部件适用于 26.2。其他版本以对应的 `list pieces` 结果为准。

- 村庄：`blacksmith`、`house`、`profession_house`、`residential`、全部村民职业（同时接受 `librarian`/`library`、`cleric`/`temple` 等职业名和建筑名）、农田、畜栏、马厩、大小房屋、集会点、街道、装饰、僵尸村庄等分组，以及 491 个完整模板/特征名称。
- 沉船：完整、前半、后半、桅杆、完好、破损分组及全部 20 个模板变体；埋藏宝藏可查 `buried_treasure/chest`。
- 下界要塞、要塞和末地城：底层提供的全部部件类型，并提供 `blaze_spawner`、`nether_wart_room`、`portal_room`、`library`、`ship` 等常用分组。
- 雪屋、沙漠神殿、丛林神庙、沼泽小屋，以及主世界/下界废弃传送门的已知模板均可查询。
- 掠夺者前哨站目前只提供瞭望塔；堡垒遗迹目前只提供底层稳定实现的四个必有部件，二者在列表中标为 `partial`。矿井、林地府邸、海底神殿、海底废墟、远古城市、古迹废墟、试炼密室和下界化石目前仅支持父结构搜索。

名称不需要猜：用 `list pieces --structure STRUCTURE` 获取程序实际接受的分组和精确名称。

26.2 的 GPU 预筛选覆盖注册表中采用随机分区放置的 20 个结构族，并额外覆盖现代版本的同心环要塞；废弃矿井继续由 CPU 处理。需要出生点的查询采用分级管线：先用严格原点包络筛结构，再以 64 线程核求外层出生点候选，以 649/84 格版本上界和同锚跨维几何关系淘汰种子，最后只为幸存者执行完整内层估算。它不会把出生点不安全地假定为 `(0, 0)`。要塞 GPU 阶段只计算原版近似环，并以生物群系搜索半径和设备数学舍入余量扩张包络，幸存者仍由 Cubiomes 精确定位。末地折跃门锚点会在 GPU 上复现种子决定的第一座门方向，并以版本配置给出的严格误差包络扩大结构半径；CPU 最终仍使用真实外岛地形出口。程序会自动提取必须成立的正向 `structure_near` 条件、正向 `structure_piece_near` 所必需的父结构候选，以及共享同一出生点锚点的随机分区结构对所必须满足的共址关系。`any`、`not`、纯上限/排除条件不会被不安全地下推；不能加速的条件始终留在 CPU 精确路径中。

如果要在游戏中长期使用找到的种子，建议先用 `check` 保存见证坐标，再在相应的原版游戏中确认。

## 测试

```bash
cargo test --offline
cargo clippy --all-targets --offline -- -D warnings
sh scripts/test-native-sanitizer.sh

# 安装对应 SDK 后额外验证 GPU 变体
cargo test --offline --features cuda
cargo test --offline --features rocm
```

`scripts/test-native-sanitizer.sh` 需要 Clang，并用 AddressSanitizer 与 UndefinedBehaviorSanitizer 独立检查 C 世界生成桥接和共享的 GPU 放置参考实现；默认同时启用 LeakSanitizer。若运行环境处于 ptrace 下而无法启动 LSan，可设置 `MCSEED_ASAN_DETECT_LEAKS=0`，地址与未定义行为检查仍会执行。测试覆盖配置严格校验、名称注册表、村庄铁匠铺/房屋的确定性布局、沉船与宝藏部件、首个末地折跃门外岛出口、最近要塞的眼框掩码、强要塞剪枝与全量参考逐坐标一致性、26.2 生物群系树索引边界与新增生物群系、CPU/GPU 分级出生点逐种子一致性、外层锚点共址筛选保守性、流水线掩码顺序、动态分片无遗漏/无重复、全部结构族、结构对共址预筛选、负坐标下界投影、并行搜索顺序、随机全排列、跨线程和批大小结果一致性、GPU 保守性与设备内核一致性、CLI JSON 输出和已知种子回归值。

## 扩展 Minecraft 版本

在 `native/version.c` 的 `VERSIONS` 中注册新版本，首项为默认版本。`mcseed_version_id_from_name` 按名称查找运行时 ID，`mcseed_version_at` 返回对应配置。每个工作线程通过 `mcseed_context_create_for_version` 创建固定版本的上下文。配置文件只保存公开版本名。启用新的 GPU 算法前应先对照 Cubiomes 逐种子验证。

现代村庄在 `native/jigsaw.c` 中引入生成文件，并将 `McJigsawData` 加入 `mcjigsaw_village_data` 的数据表。程序按数据集中的完整版本名匹配。1.13 及之前的村庄在 `native/bridge.c` 的 `village_provider` 中单独注册选择器和生成函数。生成函数向 `village_buffer` 写入部件并返回数量，桥接层负责父结构扫描、筛选和结果输出。

需要重新提取现代村庄数据时，可以对合法取得的客户端 JAR 执行以下命令。

```bash
python3 tools/extract_jigsaw.py \
  --jar /path/to/client.jar \
  --version 26.2 \
  --output native/generated/village_26_2.inc
```

生成文件只包含池权重、尺寸和连接点；将它纳入 `native/jigsaw.c` 的版本注册表后提交。提取脚本和 JAR 都不会在构建、测试或运行时执行/读取。

## 第三方代码

项目世界生成核心基于 MIT 许可的 Cubiomes 活跃分支。固定来源、提交和许可说明见 [THIRD_PARTY_NOTICES.zh-CN.md](THIRD_PARTY_NOTICES.zh-CN.md) 与 `vendor/cubiomes/LICENSE`。
