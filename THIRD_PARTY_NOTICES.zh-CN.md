# 第三方声明

[English](THIRD_PARTY_NOTICES.md) | 简体中文 | [返回 README](README.zh-CN.md)

## Cubiomes

- 项目：`xpple/cubiomes`（`Cubitect/cubiomes` 的活跃维护分支）
- 来源：<https://github.com/xpple/cubiomes>
- 纳入提交：`cf7123b3e4c9c0036e008f925cfdfab991ab7f72`
- 提交日期：2026-07-23
- 本地路径：`vendor/cubiomes/`
- 许可：MIT；原始许可文本保留在 `vendor/cubiomes/LICENSE`

纳入的版本包含 Minecraft 26.2 生物群系参数树和 `sulfur_caves` 生物群系。MCSeed Finder 在 `native/bridge.c` 中补充了一个轻量 C ABI 桥接层以及缺失的下界化石结构族放置/生物群系检查。本地补丁还将负要塞区块坐标的有符号左移替换为等价的 64 位乘法，并使末地折跃门辅助函数与 26.2 的完整 16 步射线循环及空路线岛屿回退保持同步。

上游快照还在 `vendor/cubiomes/loot/` 下携带了 ScriptLine 编写的 MIT 许可战利品辅助库，其许可保留在 `LICENSE_loot_library.h.txt`。该目录还嵌入了 Dave Gamble 与贡献者编写的 MIT 许可 cJSON，完整声明保留在 `loot/cjson/cJSON.c` 与 `cJSON.h` 顶部。MCSeed Finder 不会编译或调用该战利品辅助库，但完整保留上游源码快照与许可声明。

## Minecraft 村庄元数据

`native/generated/village_26_2.inc` 是由 `tools/extract_jigsaw.py` 从合法取得的 Minecraft Java Edition 26.2 客户端 JAR 派生的紧凑世界生成元数据。它只记录原版村庄模板池的资源标识、权重、投影、模板边界尺寸及 Jigsaw 连接点属性，不包含方块调色板、方块、实体、战利品、完整结构模板、类文件、反编译源码或映射。生成文件记录了输入 JAR 的 SHA-256，便于复现和审计。

Minecraft 是 Mojang Studios 的商标。本项目并非 Mojang 或 Microsoft 的官方项目。Minecraft JAR、游戏源码和 `sources/` 均不作为构建、测试或运行输入，也不会随 crate 打包。
