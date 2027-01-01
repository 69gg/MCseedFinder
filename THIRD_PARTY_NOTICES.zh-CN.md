# 第三方声明

[English](THIRD_PARTY_NOTICES.md) | 简体中文 | [返回 README](README.zh-CN.md)

## Cubiomes

- 项目：`xpple/cubiomes`（`Cubitect/cubiomes` 的活跃维护分支）
- 来源：<https://github.com/xpple/cubiomes>
- 纳入提交：`beb97a3ccd6e88dfaffd1362b681975eec0dc7cd`
- 提交日期：2026-12-31
- 本地路径：`vendor/cubiomes/`
- 许可：MIT；原始许可文本保留在 `vendor/cubiomes/LICENSE`

本次快照包含 26.2 的硫磺洞穴、26.3 的斑驳森林和 26.4 的冰洞群系参数树。26.4 与 26.4.1 共用生成器。MCSeed Finder 使用上游的下界化石放置与群系校验逻辑。废弃营地使用随机分布规则和旋转后的帐篷中心校验群系。上游只提供营地部件的估算位置，因此项目暂未开放营地部件查询。

[本地补丁](vendor/cubiomes/UPSTREAM.md) 修正了 26.2 群系树的越界索引和硫磺洞穴的参数范围，按 26.3 起的单精度规则计算群系，保留末地折跃门的 16 步射线搜索和空路线岛屿回退，并适配 ISO C11 与 MSVC。CPU 和 GPU 使用相同的双精度算法给出生点候选排序。GPU 群系预筛会为双精度采样和单精度判定之间的误差预留范围。

上游快照还在 `vendor/cubiomes/loot/` 下携带了 ScriptLine 编写的 MIT 许可战利品辅助库，其许可保留在 `LICENSE_loot_library.h.txt`。该目录还嵌入了 Dave Gamble 与贡献者编写的 MIT 许可 cJSON，完整声明保留在 `loot/cjson/cJSON.c` 与 `cJSON.h` 顶部。MCSeed Finder 不会编译或调用该战利品辅助库，但完整保留上游源码快照与许可声明。

## Minecraft 村庄元数据

`tools/extract_jigsaw.py` 从各版本的 Minecraft Java Edition 客户端 JAR 提取元数据，生成 12 个 `native/generated/village_*.inc` 文件。提取 1.18.2 和 1.16.5 的模板池还需要官方服务端 JAR，1.16.5 另需官方服务端映射。提取器同时识别旧版调色板的 `Name` 和 `Properties` 以及 26.3 起使用的 `id` 和 `properties`。每个生成文件都记录了输入文件的 SHA-256。

元数据包括资源标识、权重、投影、模板尺寸及 Jigsaw 连接点属性，不包含方块调色板、方块、实体、战利品、完整结构模板、类文件、反编译源码或映射。三个旧版本使用 `native/legacy_village.c` 直接生成村庄布局。

Minecraft 是 Mojang Studios 的商标。本项目并非 Mojang 或 Microsoft 的官方项目。Minecraft JAR、游戏源码和 `sources/` 均不作为构建、测试或运行输入，也不会随 crate 打包。
