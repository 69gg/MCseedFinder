# MCSeed Finder

[English](README.md) | 简体中文 | [在线配置器（参数拼装）](https://www.pylindex.top/MCseedFinder/)

MCSeed Finder 在同一个命令行程序中支持 15 个 Minecraft Java 版本，默认使用 **26.4.1**。它可以按出生生物群系、周边生物群系、三维度结构，以及结构内部的具体部件组合筛选种子，例如村庄铁匠铺和各类房屋、沉船变体、埋藏宝藏箱、最近要塞传送门的已有末影之眼或末地船。搜索默认使用多核 CPU。CUDA 支持 Linux x86_64 和 Windows x86_64（MSVC），ROCm/HIP 支持 Linux x86_64。

也可以直接打开[在线配置器](https://www.pylindex.top/MCseedFinder/)（或本地直接双击打开 `web/index.html` 离线使用），在中英双语界面中加载模板、自由增删改条件并导出 JSON 配置与命令行。

世界生成核心随项目一起放在 `vendor/cubiomes/`，构建时编译为本地静态代码。程序的构建、运行和测试都不会读取 `sources/`、Minecraft JAR、游戏安装目录或其他被 Git 忽略的输入。

## 下载预编译包

从 [GitHub Releases](https://github.com/69gg/MCseedFinder/releases) 下载对应平台的压缩包，用 `SHA256SUMS.txt` 核对文件。CPU 包覆盖 Linux x86_64、Linux aarch64、Apple Silicon Mac 和 Windows x86_64。需要 GPU 加速时，按显卡选择名称带 `-cuda` 或 `-rocm` 的包。解压后进入程序目录，运行 `./mcseed-finder --help`，Windows PowerShell 用户运行 `.\mcseed-finder.exe --help`。使用 `scripts/autotune.py` 调参时，通过 `--binary` 指定解压后的程序路径。

手动运行 Release 工作流可构建并下载全部 7 个包。推送与 Cargo 版本一致的标签（如 `v1.0.0`）后，工作流会在所有构建通过时自动发布 GitHub Release。

## 构建

需要 Rust 工具链和支持 C11 的 C 编译器：

```bash
cargo build --release
./target/release/mcseed-finder --help
```

第一次构建需要从 crates.io 获取 Rust 通用依赖。Minecraft 世界生成实现已经纳入仓库，不会在构建或运行时下载游戏文件。

默认构建不依赖 GPU SDK。构建 GPU 版本时，请按显卡选择一个后端。

```bash
# NVIDIA，Linux 或 Windows（MSVC）x86_64，需要 CUDA Toolkit（nvcc）
cargo build --release --features cuda

# AMD，Linux x86_64，需要 ROCm HIP SDK（hipcc）
cargo build --release --features rocm
```

Windows 默认静态链接 CUDA 运行时，Linux 默认动态链接。设置 `MCSEED_CUDA_CUDART=static` 或 `shared` 可以切换链接方式。两个平台的 CUDA 发布包都静态链接运行时，仍需兼容的 NVIDIA 驱动。设置 `CUDAARCHS="75;80;86;89;90+PTX"` 可为更新架构的显卡保留 PTX。

GPU 版本保留完整的 CPU 搜索功能。默认的 `--accelerator auto` 在设备可用且搜索条件适合 GPU 时启用加速，否则说明原因并回退到 CPU。编译器查找顺序和调参方法见 [GPU 加速说明](docs/GPU.zh-CN.md)，实现细节见 [多版本适配与性能优化说明](docs/OPTIMIZATIONS.zh-CN.md)。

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

程序支持 `26.4.1`（默认）、`26.4`、`26.3`、`26.2`、`1.21.11`、`1.21.4`、`1.21.1`、`1.20.6`、`1.20.1`、`1.19.4`、`1.18.2`、`1.16.5`、`1.12.2`、`1.8.9`、`1.7.10`。

```bash
mcseed-finder list versions --json
mcseed-finder --mc-version 1.7.10 list structures
mcseed-finder check 0 --mc-version 1.12.2 --stronghold-eyes 0..12 --format jsonl
mcseed-finder find --mc-version 1.20.1 --structure-near village:512 --count 3
```

`--mc-version` 可以写在 `find`、`check` 或 `list` 前后。它优先于 JSON 顶层的 `"version": "1.20.1"`。两处都省略时使用 `26.4.1`。`--version` 和 `-V` 仍显示程序版本。`1.20.1` 与 `1.20.6` 共用 Cubiomes 的 `MC_1_20_6` 生成器，JSONL 报告和村庄数据查找都保留所选版本名。

`list versions --json` 为每个版本返回名称 `name`、默认标记 `default`、主世界上下界 `y_min` 和 `y_max`、要塞数量与环参数、末地折跃门标记 `end_gateway` 以及 `gpu_spawn`、`gpu_stronghold`、`gpu_end_gateway`。GPU 标记表示算法支持情况。实际启用还需要相应的构建选项和可用设备。

| 已注册版本 | 主世界 Y 范围（含端点） | 要塞数 | 末地默认锚点 |
|---|---|---:|---|
| 1.18.2 至 26.4.1 | -64 至 319 | 128 | `end_gateway` |
| 1.12.2、1.16.5 | 0 至 255 | 128 | `end_gateway` |
| 1.7.10、1.8.9 | 0 至 255 | 3 | `origin` |

`biome_near` 在三个维度都默认使用 Y=64。下界允许 0 至 127，末地允许 0 至 255。没有折跃门的版本会拒绝显式指定的 `end_gateway` 和别名 `end_gateway_exit`。

`list biomes`、`list structures` 和 `list pieces` 只列出所选版本可用的名称。全部 15 个版本都支持搜索村庄起点和部件。运行 `mcseed-finder --mc-version 1.8.9 list pieces --structure village --json` 可查看该版本的分组和精确名称。搜索前，程序会拒绝不存在或当前版本不支持的名称。

### 26.x 版本差异

| 起始版本 | 主世界新增内容 | 生成规则 |
|---|---|---|
| 26.2 | 硫磺洞穴 `sulfur_caves` | 使用 26.2 的气候树。 |
| 26.3 | 斑驳森林 `dappled_forest`、废弃营地 `abandoned_camp` | 群系气候采样以单精度累加噪声，出生点估算仍用双精度。末地远处因整数溢出形成的虚空环消失。 |
| 26.4 | 冰洞 `ice_caves` | 气候参数区间不再包含上界。查询中的 Y 范围仍包含两端。 |
| 26.4.1 | 与 26.4 相同 | 与 26.4 共用 `MC_26_4` 生成器，报告和村庄元数据保留所选版本名。 |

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
mcseed-finder --mc-version 1.8.9 check 0 --piece-near village:village/blacksmith:1024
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

15 个版本都支持 GPU 下界要塞放置预筛，支持堡垒遗迹的版本也能预筛其放置。程序先检查原点、固定坐标和末地折跃门的必要放置条件。1.16.5 使用 742 格原点包络和 380 格估计点包络，CPU 负责估算与细化。更早版本保留原有随机游走。从 1.18.2 起，GPU 可以分两轮估算出生点，也可以预筛必须满足的主世界群系条件。程序先按结构与出生点的最大可能距离排除不满足条件的种子，再逐步缩小半径。1.19.4 及之后的已注册版本还支持要塞同心环预筛。CPU 负责核对地表落脚位置、生物群系、结构位置和部件。

搜索周边生物群系：

```bash
# 主世界出生点 2000 格内，在 Y=64 处存在蘑菇岛
mcseed-finder find --biome-near overworld:mushroom_fields:2000:64

# 下界出生投影点 512 格内，在 Y=32..96 存在诡异森林或绯红森林
mcseed-finder find --biome-near nether:warped_forest,crimson_forest:512:32..96

# 26.2 新增硫磺洞穴
mcseed-finder check 0 --mc-version 26.2 --biome-near overworld:sulfur_caves:1024:-64..64

# 在 26.3 中分别从出生点查找废弃营地和斑驳森林
mcseed-finder find --mc-version 26.3 --structure-near abandoned_camp:384 \
  --biome-near overworld:dappled_forest:512:64 --count 3

# 在默认版本的 Y=-16 处查找冰洞
mcseed-finder find --biome-near overworld:ice_caves:512:-16 --count 3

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
- `--batch-size` 控制 GPU 批处理、进度刷新和停止检查粒度，默认 4096。大批次会增加显存占用和停止延迟。可以固定 `--random-seed` 和 `--max-attempts` 比较不同批大小，也可以用 `--auto-tune` 自动调参。
- `--accelerator auto|cpu|cuda|rocm` 控制搜索后端。`auto` 是默认值；显式选择 CUDA/ROCm 时，后端未编译、设备不可用或条件无法安全下推都会直接报错。
- `--gpu-device INDEX` 选择 GPU，默认是 0；它不能和 `--accelerator cpu` 一起使用。`native/version.c` 声明各版本的 GPU 出生点能力。不支持的版本由 CPU 计算出生点。
- `--format jsonl` 适合交给其他程序继续处理。匹配失败时 `check` 和没有结果的 `find` 返回退出码 1，参数或运行错误返回 2。

## 预热和自动调参

`find` 默认开启 `--auto-tune`，会先短暂预热，再按实测筛选吞吐自动选择线程数、批大小和 GPU 显存预算。短搜索或需要固定参数复现时，可传入 `--auto-tune=false`（或在 JSON 中设置 `"auto_tune": false`）关闭；关闭自动调参后，单独的 `--warmup` 仍默认关闭。

```bash
mcseed-finder find --auto-tune=false --warmup-seeds 64 --spawn-biome forest --end 1000
mcseed-finder find --gpu-memory-limit-mb 256 --config examples/cross_dim_26_4_1_speedrun.json
python3 scripts/autotune.py --backend cpu --spawn-biome plains --end 1000 --run
python3 scripts/autotune.py --backend rocm --config examples/cross_dim_26_2_speedrun.json \
  --threads-range 2:4 --batch-sizes 2048,8192 --gpu-memory-limits-mb 64,256 \
  --warmup-seeds 64 --probe-seconds 0.5 --out-json docs/benchmarks/tune.json
```

| find 参数 | JSON search 字段 | 行为 |
|---|---|---|
| `--warmup` | `warmup` | 关闭自动调参时用独立窗口短暂预热。用 `--warmup=false` 关闭配置中的预热。 |
| `--warmup-seeds N` | `warmup_seeds` | 指定预热种子数并启用预热。显式关闭预热时忽略数量。 |
| `--auto-tune` | `auto_tune` | 默认开启。始终包含预热，可替换手动线程数和批大小。用 `--auto-tune=false` 关闭。 |
| `--gpu-memory-limit-mb N` | `gpu_memory_limit_mb` | 限制所有 GPU 筛选阶段合计分配的显存，单位 MiB。省略时只受可用显存限制。 |

命令行优先。开关接受布尔值，两个数量都接受 1 至 4294967295 的整数。调参最多使用系统报告的可用并行度，按预热速度选择批大小，CPU 上限为 16384，GPU 上限为 65536。每组目标约 150 毫秒，调参开始 3 秒后停止新增试跑。正在执行的批次会完成。程序把预热和胜出参数写入 stderr，正式搜索从原定起点或随机键开始，独立统计检查数、命中和耗时。

独立脚本只依赖 Python 标准库。它默认构建 release，可用 `--binary PATH` 复用当前版本的程序。脚本在每组试跑前预热，先比较批大小和显存预算，再用最快组合比较线程数。`--threads-range` 接受逗号列表或含两端的 `起点:终点[:步长]`。显存候选受配置或命令行上限约束。脚本按吞吐降序打印结果、最佳命令和可合入配置的 `search` 片段，默认把报告写入 `docs/benchmarks/autotune_<backend>.json`。加上 `--run` 会按最佳参数正式搜索，调参信息转到 stderr。

## JSON 配置

复杂条件使用 JSON。命令行条件会追加到配置中的 `conditions`：

```bash
mcseed-finder find --config examples/village_and_nether.json
mcseed-finder check 0 --config examples/village_and_nether.json --format jsonl
mcseed-finder find --config examples/random_search.json
mcseed-finder find --config examples/village_blacksmith.json
mcseed-finder find --config examples/stronghold_eyes.json
```

在仓库根目录把链接路径传给 `find --config` 即可运行。下表的三份营地模板最多检查 1 万个种子，目标为 3 个结果。表内其余模板最多检查 100 万个种子，目标为 5 个结果。各模板都固定了随机遍历顺序。距离单位为格。主世界以出生点为中心，下界以出生点的下界投影为中心，末地以首座折跃门的外岛出口为中心。同一行的条件必须同时满足。营地和目标群系可以位于出生点的不同方向。

```bash
mcseed-finder find --config examples/cross_dim_26_4_1_speedrun.json
mcseed-finder check 6862136637629353575 --config examples/cross_dim_26_4_1_speedrun.json --format jsonl
mcseed-finder find --config examples/ice_caves_camp_26_4_1.json --max-attempts 64
```

| 版本和模板 | 主世界 | 下界 | 末地 |
| --- | --- | --- | --- |
| [26.4.1 跨维度速通](examples/cross_dim_26_4_1_speedrun.json) | 村庄铁匠铺 384 | 堡垒遗迹 160、下界要塞 192 | 带船末地城 512 |
| [26.4.1 冰洞探险](examples/ice_caves_camp_26_4_1.json) | 废弃营地 256、冰洞 512（Y=−32 至 0） | — | — |
| [26.4 冰洞定高搜索](examples/ice_caves_camp_26_4.json) | 废弃营地 384、冰洞 512（Y=−16） | — | — |
| [26.3 森林营地](examples/dappled_forest_camp_26_3.json) | 废弃营地 384、斑驳森林 512（Y=64） | — | — |
| [26.2 跨维度速通](examples/cross_dim_26_2_speedrun.json) | 村庄铁匠铺 384 | 堡垒遗迹 160、下界要塞 192 | 带船末地城 512 |
| [26.2 最近要塞](examples/spawn_blacksmith_stronghold_26_2.json) | 村庄铁匠铺 512、废弃传送门 256、最近要塞至少 3 眼 | — | — |
| [1.21.1 试炼](examples/cross_dim_1_21_1_all_in_one.json) | 村庄和试炼密室各 384 | 堡垒遗迹 160 | 末地城 512 |
| [1.20.1 生存](examples/cross_dim_1_20_1_survival.json) | 村庄铁匠铺 512、樱花树林 1024（Y=64） | 堡垒遗迹 192 | 末地城 512 |
| [1.16.5 FSG](examples/speedrun_1_16_5_fsg.json) | 村庄和废弃传送门各 256 | 堡垒遗迹 128、下界要塞 160 | 末地城 512 |
| [1.12.2 经典跨维度](examples/legacy_1_12_2_blacksmith_end.json) | 老版村庄铁匠铺 384 | 下界要塞 256 | 末地城 512 |
| [1.7.10 经典开局](examples/legacy_1_7_10_classic.json) | 老版村庄铁匠铺和沙漠神殿各 512 | 下界要塞 256 | — |

基本格式：

```json
{
  "version": "26.4.1",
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

### 组合条件

按希望在报告中看到的顺序编写条件即可。你可以任意嵌套 `all`、`any` 和 `not`，无需套用模板或手动按成本排序。`find` 会提取保守的必要条件，自动安排多级 GPU 和 CPU 筛选。例如，如果每个备选分支都要求有村庄，程序就能先检查村庄起点，再生成布局。

搜索期间，CPU 在同一种子的多个条件之间复用气候采样、结构起点和要塞定位结果，并按实测耗时和淘汰率调整 `all` 内的检查顺序。GPU 可以重排独立阶段，暂停收益过低的阶段并定期复测。加上 `--progress` 可查看重排和暂停记录。即使通过 `--warmup=false` 和 `--auto-tune=false` 关闭预热与自动调参，在线反馈仍然生效。命中集合、种子遍历顺序和报告字段的声明顺序保持不变。

搜索洞穴时，用 `y` 指定单个高度，或用 `y_min` 和 `y_max` 指定包含两端的高度区间。GPU 据此排除不可能命中的网格单元。对符合条件的单群系查询，CPU 会复用粗网格，跳过 GPU 已排除的起始区段。适用范围见 [GPU 加速说明](docs/GPU.zh-CN.md#洞穴网格与采样复用)。

## 支持范围和精度

`list structures` 列出 26.4.1 的 23 个结构族，包括废弃营地、村庄、沙漠神殿、雪屋、丛林神庙、沼泽小屋、掠夺者前哨站、远古城市、海底神殿、林地府邸、埋藏的宝藏、废弃矿井、废弃传送门、沉船、海底废墟、下界要塞、堡垒遗迹、下界化石、末地城、要塞、古迹废墟和试炼密室。废弃传送门按主世界和下界分别提供名称。

- 生物群系范围按 Minecraft 的 4×4×4 噪声生物群系单元扫描；圆形半径按水平方块距离判断。跨 Y 范围会检查所有相交的生物群系单元。
- 从 1.18 起，程序按气候适应度搜索出生点。更早的版本先定位生物群系，再沿用定位时的随机数状态查找落脚点。程序在近似地表 Y 上按方块读取出生生物群系。由于不生成完整方块区块，极少数种子的最终落脚方块仍可能与游戏有少量偏差。
- 大部分结构会执行随机放置、生物群系和已实现的地形可用性检查。沙漠神殿、丛林神庙、林地府邸的地表高度是近似检查；废弃传送门和下界化石还可能因完整区块内部地形而生成失败。`list structures` 会逐项显示精度等级。
- `structure_near` 和 `structure_piece_near` 都按村庄起始区块原点计算距离。部件查询按实例计数，同一部件匹配多个选择器时只计一次。报告同时给出部件坐标和村庄起点 `parent_position`。
- `stronghold_eyes` 在 1.9 之前遍历 3 个要塞，此后遍历 128 个要塞。程序按候选区块中心到锚点的距离选择最近者，再调用 Cubiomes 生成传送门房。1.12.2 及之前的版本采用不加装饰盐的区块随机种子，眼数按估算值使用。JSON 命中中的 `eye_count` 是 0..12，`eye_mask` 是低 12 位框架分布；两者表示世界首次生成时的状态，不包含玩家在已有存档中的修改。
- `end_gateway` 会复现世界种子决定的 20 座主岛折跃门顺序，选择首次屠龙后生成的第一座，并按末地岛屿与地表噪声寻找其链接的外岛折跃门坐标；若向外搜索完整 16 步仍没有可用区块，也会复现原版生成临时末地岛的回退路径。比较使用外岛折跃门的水平坐标；后续复活末影龙生成的另外 19 座门不参与这个锚点。
- 这里筛选的是默认世界类型；不支持大型生物群系、数据包改写的世界生成或自定义维度。

### 村庄部件

12 个现代版本都按各自的模板池、尺寸和连接点生成平原、沙漠、热带草原、雪地和针叶林村庄。Jigsaw 生成器按原版随机序列处理旋转、放置、碰撞和回退池。下表中的名称数不含 35 个分组。

| 版本 | 模板和特征名称数 | 布局规则 |
|---|---:|---|
| 1.16.5 | 490 | 模板池沿用 Fastutil 洗牌，最后只剩一个元素时仍消耗一次随机数。地表采样固定返回 Y=64。 |
| 1.18.2 | 490 | 沿用相同的洗牌规则，使用该版本的连接点，并用地形噪声估算地表。 |
| 1.19.4、1.20.1 | 491 | 增加 `village/desert/camel_spawn`。模板池洗牌省去最后一次抽取。连接点按洗牌顺序处理，部件按先进先出顺序扩展。 |
| 1.20.6 | 491 | 更新骆驼连接点，启用连接点选择优先级和部件放置优先级。种子 53 的骆驼生成点从 1.20.1 的 X=−391 移到 X=−392。 |
| 1.21.1、1.21.4、1.21.11、26.2 | 491 | 沿用优先级规则，并按维度高度上下限裁剪可放置空间。 |
| 26.3、26.4、26.4.1 | 491 | 保留高度裁剪和优先级规则。Jigsaw 提取器支持方块状态表中的新字段 `id`、`properties`，也兼容旧字段 `Name`、`Properties`。 |

这 12 个版本都近似计算 `WORLD_SURFACE_WG`。地表高度会影响 Y 坐标和后续分支。可用 `village/plains/houses/plains_weaponsmith_1` 等精确名称指定单个模板，也可以使用以下分组。

| Jigsaw 类别 | 分组 |
|---|---|
| 房屋 | `house`、`profession_house`、`residential`、`small_house`、`medium_house`、`large_house` |
| 铁匠铺 | `blacksmith` / `smith` 包含 `armorer`、`weaponsmith`、`toolsmith` |
| 其他职业 | `butcher`、`cartographer`、`fisher` / `fisherman`、`fletcher`、`library` / `librarian`、`mason`、`shepherd`、`tannery` / `leatherworker`、`temple` / `cleric`、`farm` / `farmer` |
| 其他部件 | `animal_pen`、`stable`、`meeting_point`、`town_center`、`street`、`terminator`、`decor`、`feature`、`zombie` |

**旧版村庄**使用 `StructureVillagePieces`，适用于 1.7.10、1.8.9 和 1.12.2。父结构和部件查询都要求非道路部件超过 2 个，起始水井计入其中。1.7.10 和 1.8.9 在 1:4 生物群系生成层检查区块内 (8, 8) 处的起点，再逐一检查道路和建筑的覆盖范围。水井 (2, 2) 处的方块群系用于选择建材。1.12.2 还允许村庄从针叶林起始，道路和建筑可以跨越群系边界。

下表列出 12 个旧版部件的精确名称。程序报告包围盒最小角坐标，部件类型和水平位置精确，Y 为地形调整前的高度。三个版本共有 20 个分组。1.12.2 另有 `zombie` 分组，可匹配僵尸村庄的全部部件。

| 旧版部件精确名称 | 分组 |
|---|---|
| `village/blacksmith`、`village/butcher`、`village/library`、`village/church` | `blacksmith` / `smith`、`butcher`、`library` / `librarian`、`church` / `temple` / `cleric`。这四类建筑合称 `profession_house`。 |
| `village/house_small`、`village/house_large`、`village/wood_hut` | `small_house`、`large_house`、`wood_hut` 合称 `residential`。`house` 包含前两行的全部建筑。 |
| `village/field_small`、`village/field_large` | `farm` / `farmer` |
| `village/well`、`village/road`、`village/lamp` | `well`、`road` / `street`、`lamp` |

### 其他结构部件

以下示例适用于 26.4.1。可用 `list pieces --structure STRUCTURE` 查看所选版本的部件。

- 沉船：完整、前半、后半、桅杆、完好、破损分组及全部 20 个模板变体；埋藏宝藏可查 `buried_treasure/chest`。
- 下界要塞、要塞和末地城：底层提供的全部部件类型，并提供 `blaze_spawner`、`nether_wart_room`、`portal_room`、`library`、`ship` 等常用分组。
- 雪屋、沙漠神殿、丛林神庙、沼泽小屋，以及主世界/下界废弃传送门的已知模板均可查询。
- 掠夺者前哨站目前只提供瞭望塔；堡垒遗迹目前只提供底层稳定实现的四个必有部件，二者在列表中标为 `partial`。废弃营地、矿井、林地府邸、海底神殿、海底废墟、远古城市、古迹废墟、试炼密室和下界化石目前仅支持父结构搜索。

### GPU 预筛选

GPU 在 26.2 支持 20 个随机分区结构族。26.3 加入废弃营地后，支持的结构族增至 21 个。GPU 还预筛同心环要塞。CPU 负责废弃矿井。程序会提取必须满足的正向结构条件、部件对应的父结构放置条件，以及能缩小气候范围的 `spawn_biome` 和 `biome_near` 条件。CPU 复核完整表达式，包括排除条件。

对依赖出生点的结构，GPU 先按原点周围的最大可能范围预筛，再围绕外层和内层估计点逐步缩小范围，并检查同一个出生点能否同时满足主世界和下界半径要求。搜索末地城时，GPU 还会检查可能的折跃门出口范围和地基四角的高度上界。CPU 复核地形、真实出口和部件。各版本的计算规则见 [GPU 加速说明](docs/GPU.zh-CN.md)。

如果要在游戏中长期使用找到的种子，建议先用 `check` 保存见证坐标，再在相应的原版游戏中确认。

## 测试

运行 `python3 scripts/benchmark.py --suite latest --backend cpu --tag local` 可自动构建 release 并测试 5 个 26.x 场景。将后端换成 `rocm` 或 `cuda` 即可使用对应的 GPU 构建。默认套件 `core` 包含 8 个场景。`--suite all` 还会运行 `isolated`（10 个）、`mixed`（6 个）和 `latest`（5 个），共 29 个不同场景。脚本按场景名显式传入 `--mc-version`，所有 26.2 场景都固定使用 26.2。各场景的窗口和输出见[基准测试表](docs/OPTIMIZATIONS.zh-CN.md#基准测试)。

每个计时场景都先在同一进程预热，默认检查场景窗口的八分之一，至少 1 个、最多 64 个。用 `--warmup-seeds N` 固定数量，或用 `--no-warmup` 关闭。JSON 记录预热开关、默认上限或指定数量，以及各轮实际的 `warmup_seeds` 和 `warmup_s`。搜索摘要排除预热，`wall_s` 也扣除预热耗时。

```bash
cargo test --offline
cargo clippy --all-targets --offline -- -D warnings
python3 -m unittest tests/test_autotune.py tests/test_benchmark.py
sh scripts/test-native-sanitizer.sh

# 安装对应 SDK 后额外验证 GPU 变体
cargo test --offline --features cuda
cargo test --offline --features rocm
```

`scripts/test-native-sanitizer.sh` 需要 Clang，并用 AddressSanitizer 与 UndefinedBehaviorSanitizer 独立检查 C 世界生成桥接和共享的 GPU 放置参考实现；默认同时启用 LeakSanitizer。若运行环境处于 ptrace 下而无法启动 LSan，可设置 `MCSEED_ASAN_DETECT_LEAKS=0`，地址与未定义行为检查仍会执行。测试覆盖配置严格校验、名称注册表、村庄铁匠铺/房屋的确定性布局、沉船与宝藏部件、首个末地折跃门外岛出口、最近要塞的眼框掩码、要塞剪枝与全量参考逐坐标一致性、26.x 气候树边界、新增生物群系与远处末地地形、CPU/GPU 分级出生点逐种子一致性、外层锚点共址筛选保守性、流水线掩码顺序、动态分片无遗漏/无重复、全部结构族、结构对共址预筛选、负坐标下界投影、并行搜索顺序、随机全排列、跨线程和批大小结果一致性、GPU 保守性与设备内核一致性、CLI JSON 输出和已知种子回归值。

## 扩展 Minecraft 版本

在 `native/version.c` 的 `VERSIONS` 中注册新版本，首项为默认版本。`mcseed_version_id_from_name` 按名称查找运行时 ID，`mcseed_version_at` 返回对应配置。每个工作线程通过 `mcseed_context_create_for_version` 创建固定版本的上下文。配置文件只保存公开版本名。启用新的 GPU 算法前应先对照 Cubiomes 逐种子验证。

现代村庄在 `native/jigsaw.c` 中引入生成文件，并将 `McJigsawData` 加入 `mcjigsaw_village_data` 的数据表。程序按数据集中的完整版本名匹配。1.13 及之前的村庄在 `native/bridge.c` 的 `village_provider` 中单独注册选择器和生成函数。生成函数向 `village_buffer` 写入部件并返回数量，桥接层负责父结构扫描、筛选和结果输出。

如需重新生成 12 个版本的村庄元数据，请使用 JDK 17 或更新版本，将可信的官方客户端 JAR 放在源目录下的 `版本号/.artifacts/client.jar`。提取器还会运行 1.16.5 和 1.18.2 同目录下的 `server.jar`，并读取 1.16.5 的 `server_mappings.txt`。

```bash
python3 tools/extract_jigsaw.py \
  --sources /path/to/sources \
  --version 26.4.1 26.4 26.3 26.2 1.21.11 1.21.4 1.21.1 1.20.6 1.20.1 1.19.4 1.18.2 1.16.5 \
  --output native/generated
```

请按版本从新到旧引入生成文件，方便旧版本复用新版本中相同的数据表。构建、测试和搜索只需仓库中的元数据。

## 第三方代码

项目世界生成核心基于 MIT 许可的 Cubiomes 活跃分支。固定来源、提交和许可说明见 [THIRD_PARTY_NOTICES.zh-CN.md](THIRD_PARTY_NOTICES.zh-CN.md) 与 `vendor/cubiomes/LICENSE`。
