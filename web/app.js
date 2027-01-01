(function () {
  "use strict";

  const DATA = window.MCSEED_DATA;
  if (!DATA) {
    return;
  }

  const MAX_RADIUS = 30000000;
  const DEFAULT_VERSION = (DATA.versions.find((v) => v.default) || DATA.versions[0]).name;

  const I18N = {
    zh: {
      pageTitle: "MCSeed Finder — 种子筛选配置器",
      subtitle: "种子筛选配置器",
      templates: "模板库",
      importJson: "导入 JSON",
      pageHeading: "筛选配置",
      pageLead: "选择版本与模板，自由增删条件，生成可直接交给 mcseed-finder 使用的 JSON 配置与命令。",
      clearAll: "清空条件",
      targetAndSearch: "版本与搜索方式",
      mcVersion: "Minecraft 版本",
      searchMode: "搜索模式",
      modeRandom: "随机遍历",
      modeSequential: "顺序区间",
      resultsCount: "目标结果数",
      randomSeed: "随机键（可选）",
      randomSeedPlaceholder: "留空自动生成",
      generateSeed: "随机",
      maxAttempts: "最大检查数（可选）",
      maxAttemptsPlaceholder: "留空持续直到找满",
      startSeed: "起始种子（含）",
      endSeed: "结束种子（不含）",
      advancedSearch: "性能与硬件参数（线程、批大小、GPU、自动调参）",
      accelerator: "加速后端",
      accelDefault: "默认 (auto)",
      threads: "线程数",
      defaultAuto: "默认（全部逻辑核心）",
      batchSize: "批大小",
      gpuDevice: "GPU 设备索引",
      gpuMemory: "GPU 显存上限 (MiB)",
      unlimited: "默认（可用显存）",
      warmupSeeds: "预热种子数",
      optional: "可选",
      enableWarmup: "启用搜索前预热 (warmup)",
      enableAutoTune: "启用自动调参 (auto_tune，默认开启)",
      conditionsHeading: "约束条件",
      conditionsNote: "顶层条件之间为“全部满足 (AND)”，支持嵌套组合与排除。",
      type_spawn_biome: "出生生物群系",
      type_biome_near: "周边生物群系",
      type_structure_near: "周边结构",
      type_structure_piece_near: "结构部件",
      type_stronghold_eyes: "要塞眼数",
      type_all: "全部满足 (AND)",
      type_any: "任一满足 (OR)",
      type_not: "排除 (NOT)",
      tabJson: "JSON 配置",
      tabCli: "命令行",
      copyJson: "复制 JSON",
      downloadJson: "下载 .json",
      cliWithConfig: "使用配置文件搜索",
      cliDirect: "单行命令（无需配置文件）",
      cliCheck: "验证单个种子",
      seedValue: "种子号",
      copy: "复制",
      downloadReleases: "下载预编译程序 (Releases)",
      authorHome: "作者主页",
      templatesTitle: "选择预设模板",
      searchTemplates: "搜索模板",
      searchTemplatesPlaceholder: "按名称、版本或结构关键词筛选...",
      importTitle: "导入 JSON 配置",
      importFromFile: "从本地文件选择 .json",
      importPaste: "或直接粘贴 JSON 内容",
      importPlaceholder: '{\n  "version": "26.4.1",\n  "conditions": []\n}',
      cancel: "取消",
      applyImport: "导入到编辑器",
      cat_all: "全部",
      cat_latest: "26.x 新特性",
      cat_cross_dim: "跨维度",
      cat_speedrun: "速通",
      cat_structures: "结构组合",
      cat_biomes: "群系与洞穴",
      cat_legacy: "经典老版本",
      cat_general: "基础与逻辑",
      dim_overworld: "主世界",
      dim_nether: "下界",
      dim_end: "末地",
      anchor: "锚点",
      anchor_default: "默认（按维度）",
      anchor_spawn: "出生点 (spawn)",
      anchor_origin: "世界原点 (origin)",
      anchor_nether_spawn: "下界出生投影 (nether_spawn)",
      anchor_end_gateway: "首座末地折跃门出口 (end_gateway)",
      anchor_coords: "自定义坐标 (x, z)",
      coordX: "X 坐标",
      coordZ: "Z 坐标",
      dimension: "维度",
      radius: "半径（格）",
      yMode: "Y 高度",
      yMode_default: "默认 (Y=64)",
      yMode_single: "固定高度 (y)",
      yMode_range: "高度区间 (y_min..y_max)",
      ySingle: "高度 Y",
      yMin: "最低 Y",
      yMax: "最高 Y",
      minCount: "最少数量",
      maxCount: "最多数量（可选）",
      maxCountPlaceholder: "不限",
      parentStructure: "所属结构",
      eyesMode: "眼数条件",
      eyesMode_range: "范围 (min..max)",
      eyesMode_exact: "精确值 (eyes)",
      eyesExact: "末影之眼数量 (0–12)",
      eyesMin: "最少眼数 (0–12)",
      eyesMax: "最多眼数 (0–12)",
      pickBiomesLabel: "目标生物群系（任一匹配）",
      pickBiomesPlaceholder: "搜索中文名或英文 ID，例如 平原 / ice_caves...",
      pickStructuresLabel: "目标结构（任一匹配，须同维度）",
      pickStructuresPlaceholder: "搜索结构，例如 村庄 / fortress / end_city...",
      pickPiecesLabel: "目标部件或分组（任一匹配）",
      pickPiecesPlaceholder: "搜索分组或模板名，例如 铁匠铺 / blacksmith / ship...",
      pieceGroupBadge: "分组",
      pieceExactBadge: "部件",
      noMatch: "无匹配项",
      emptyConditions: "当前没有约束条件。可点击上方按钮添加条件，或从模板库加载预设。",
      openTemplatesCta: "打开模板库",
      addChild: "添加子条件",
      addChildSelect: "选择要添加的条件类型...",
      negatedTarget: "被排除的条件",
      changeInnerType: "切换内部条件类型",
      moveUp: "上移",
      moveDown: "下移",
      duplicate: "复制条件",
      remove: "删除",
      templateLoaded: "已加载模板：{name}",
      fromTemplate: "基于模板：{name}",
      copied: "已复制到剪贴板",
      copyFailed: "复制失败，请手动选中复制",
      downloaded: "已下载 {file}",
      importedOk: "已导入配置",
      clearedOk: "已清空所有条件",
      versionHint: "主世界 Y：{ymin} 至 {ymax} · 要塞：{sh} 座 · 末地折跃门：{gw}",
      supported: "支持",
      unsupported: "不支持",
      validationHeading: "配置存在 {n} 项问题，请修正后再导出运行：",
      cliDirectNeedsConfig: "当前配置包含嵌套逻辑（all/any/not）、自定义锚点、自定义数量上限或反向条件，无法用单行参数完整表达，请使用上方的 --config 方式运行。",
      cliDirectNoConditions: "当前没有约束条件。",
      condCountUnit: "{n} 项条件",
      noTemplatesFound: "没有匹配的模板。",
      errInvalidJson: "JSON 解析失败：{msg}",
      errRootObject: "配置根节点必须是 JSON 对象。",
      errStartEndOrder: "顺序模式下起始种子必须小于结束种子。",
      errInvalidInt: "搜索参数 {field} 必须是有效整数。",
      errPositiveInt: "搜索参数 {field} 必须是正整数。",
      errGpuDeviceWithCpu: "accelerator 为 cpu 时不能设置 gpu_device。",
      errEmptyTargets: "{path}：至少选择一个目标。",
      errUnknownBiome: "{path}：版本 {ver} 不包含生物群系 `{id}`。",
      errWrongBiomeDim: "{path}：生物群系 `{id}` 不属于当前所选维度。",
      errUnknownStruct: "{path}：版本 {ver} 不包含结构 `{id}`。",
      errMixedStructDim: "{path}：同一个周边结构条件内的结构必须属于同一维度。",
      errNoPieceSupport: "{path}：版本 {ver} 中结构 `{id}` 不支持部件查询。",
      errUnknownPiece: "{path}：版本 {ver} 的 `{struct}` 不包含部件 `{id}`。",
      errNoGateway: "{path}：Minecraft {ver} 不支持 end_gateway 锚点，请改用 origin 或自定义坐标。",
      errRadiusRange: "{path}：半径必须在 0 至 30,000,000 之间。",
      errCoordRange: "{path}：自定义坐标必须在 ±30,000,000 之间。",
      errYRange: "{path}：Y 范围必须在 {min}..{max} 内且下界不大于上界。",
      errCountNoEffect: "{path}：min_count=0 且未设置 max_count 时条件无筛选作用。",
      errCountOrder: "{path}：max_count 不能小于 min_count。",
      errEyesRange: "{path}：要塞眼数必须在 0..12 内且 min_eyes ≤ max_eyes。",
      errEmptyGroup: "{path}：逻辑分组至少需要包含 1 个子条件。",
      themeToDark: "切换为深色主题",
      themeToLight: "切换为浅色主题",
    },
    en: {
      pageTitle: "MCSeed Finder — Config Builder",
      subtitle: "Config Builder",
      templates: "Templates",
      importJson: "Import JSON",
      pageHeading: "Filter Configuration",
      pageLead: "Pick a Minecraft release or template, add and edit conditions freely, and export ready-to-run JSON or CLI commands.",
      clearAll: "Clear conditions",
      targetAndSearch: "Version & Search",
      mcVersion: "Minecraft Version",
      searchMode: "Search Mode",
      modeRandom: "Random order",
      modeSequential: "Sequential range",
      resultsCount: "Target results",
      randomSeed: "Random seed key (optional)",
      randomSeedPlaceholder: "Auto-generated if empty",
      generateSeed: "Random",
      maxAttempts: "Max attempts (optional)",
      maxAttemptsPlaceholder: "Unlimited until full",
      startSeed: "Start seed (inclusive)",
      endSeed: "End seed (exclusive)",
      advancedSearch: "Performance & Hardware (threads, batch size, GPU, auto-tune)",
      accelerator: "Accelerator",
      accelDefault: "Default (auto)",
      threads: "Threads",
      defaultAuto: "Default (all logical CPUs)",
      batchSize: "Batch size",
      gpuDevice: "GPU device index",
      gpuMemory: "GPU memory limit (MiB)",
      unlimited: "Default (available VRAM)",
      warmupSeeds: "Warmup seeds",
      optional: "Optional",
      enableWarmup: "Enable pre-search warmup",
      enableAutoTune: "Enable automatic tuning (auto_tune, on by default)",
      conditionsHeading: "Conditions",
      conditionsNote: "Top-level conditions are combined with logical AND. Nest all, any, and not freely.",
      type_spawn_biome: "Spawn Biome",
      type_biome_near: "Nearby Biome",
      type_structure_near: "Nearby Structure",
      type_structure_piece_near: "Structure Piece",
      type_stronghold_eyes: "Stronghold Eyes",
      type_all: "All (AND)",
      type_any: "Any (OR)",
      type_not: "Not (Exclude)",
      tabJson: "JSON Config",
      tabCli: "CLI Command",
      copyJson: "Copy JSON",
      downloadJson: "Download .json",
      cliWithConfig: "Run with config file",
      cliDirect: "Single-line CLI (no config file)",
      cliCheck: "Check a single seed",
      seedValue: "Seed",
      copy: "Copy",
      downloadReleases: "Prebuilt binaries (Releases)",
      authorHome: "Homepage",
      templatesTitle: "Choose a Template",
      searchTemplates: "Search templates",
      searchTemplatesPlaceholder: "Filter by name, version, or structure...",
      importTitle: "Import JSON Configuration",
      importFromFile: "Choose a local .json file",
      importPaste: "Or paste JSON directly",
      importPlaceholder: '{\n  "version": "26.4.1",\n  "conditions": []\n}',
      cancel: "Cancel",
      applyImport: "Load into editor",
      cat_all: "All",
      cat_latest: "26.x New",
      cat_cross_dim: "Cross-Dim",
      cat_speedrun: "Speedrun",
      cat_structures: "Structures",
      cat_biomes: "Biomes & Caves",
      cat_legacy: "Legacy",
      cat_general: "General & Logic",
      dim_overworld: "Overworld",
      dim_nether: "Nether",
      dim_end: "End",
      anchor: "Anchor",
      anchor_default: "Default (by dimension)",
      anchor_spawn: "Spawn (spawn)",
      anchor_origin: "World origin (origin)",
      anchor_nether_spawn: "Nether spawn projection (nether_spawn)",
      anchor_end_gateway: "First End gateway exit (end_gateway)",
      anchor_coords: "Custom coordinates (x, z)",
      coordX: "X coordinate",
      coordZ: "Z coordinate",
      dimension: "Dimension",
      radius: "Radius (blocks)",
      yMode: "Y Height",
      yMode_default: "Default (Y=64)",
      yMode_single: "Single Y (y)",
      yMode_range: "Range (y_min..y_max)",
      ySingle: "Height Y",
      yMin: "Min Y",
      yMax: "Max Y",
      minCount: "Min count",
      maxCount: "Max count (optional)",
      maxCountPlaceholder: "No limit",
      parentStructure: "Parent structure",
      eyesMode: "Eye count filter",
      eyesMode_range: "Range (min..max)",
      eyesMode_exact: "Exact (eyes)",
      eyesExact: "Eye count (0–12)",
      eyesMin: "Min eyes (0–12)",
      eyesMax: "Max eyes (0–12)",
      pickBiomesLabel: "Target biomes (matches any)",
      pickBiomesPlaceholder: "Search biomes, e.g. plains / ice_caves...",
      pickStructuresLabel: "Target structures (matches any, same dimension)",
      pickStructuresPlaceholder: "Search structures, e.g. village / fortress...",
      pickPiecesLabel: "Target pieces or groups (matches any)",
      pickPiecesPlaceholder: "Search groups or piece names, e.g. blacksmith / ship...",
      pieceGroupBadge: "Group",
      pieceExactBadge: "Piece",
      noMatch: "No matches",
      emptyConditions: "No conditions yet. Add one above or load a preset from Templates.",
      openTemplatesCta: "Browse templates",
      addChild: "Add child",
      addChildSelect: "Add child condition...",
      negatedTarget: "Negated condition",
      changeInnerType: "Change inner type",
      moveUp: "Move up",
      moveDown: "Move down",
      duplicate: "Duplicate",
      remove: "Remove",
      templateLoaded: "Loaded template: {name}",
      fromTemplate: "Template: {name}",
      copied: "Copied to clipboard",
      copyFailed: "Copy failed; select text manually",
      downloaded: "Downloaded {file}",
      importedOk: "Configuration imported",
      clearedOk: "Cleared all conditions",
      versionHint: "Overworld Y: {ymin} to {ymax} · Strongholds: {sh} · End gateway: {gw}",
      supported: "supported",
      unsupported: "unsupported",
      validationHeading: "{n} issue(s) found — fix before running:",
      cliDirectNeedsConfig: "This config uses nested logic (all/any/not), non-default anchors, or custom count bounds, so it must be run with --config above.",
      cliDirectNoConditions: "Add at least one condition.",
      condCountUnit: "{n} conditions",
      noTemplatesFound: "No matching templates.",
      errInvalidJson: "Invalid JSON: {msg}",
      errRootObject: "Root configuration must be a JSON object.",
      errStartEndOrder: "In sequential mode, start must be strictly less than end.",
      errInvalidInt: "Search field {field} must be a valid integer.",
      errPositiveInt: "Search field {field} must be a positive integer.",
      errGpuDeviceWithCpu: "gpu_device cannot be set when accelerator is cpu.",
      errEmptyTargets: "{path}: select at least one target.",
      errUnknownBiome: "{path}: biome `{id}` is not available in Minecraft {ver}.",
      errWrongBiomeDim: "{path}: biome `{id}` does not belong to the selected dimension.",
      errUnknownStruct: "{path}: structure `{id}` is not available in Minecraft {ver}.",
      errMixedStructDim: "{path}: all structures in one condition must share the same dimension.",
      errNoPieceSupport: "{path}: structure `{id}` has no piece catalog in Minecraft {ver}.",
      errUnknownPiece: "{path}: piece `{id}` is not available for `{struct}` in Minecraft {ver}.",
      errNoGateway: "{path}: Minecraft {ver} does not support end_gateway; choose origin or custom coordinates.",
      errRadiusRange: "{path}: radius must be between 0 and 30,000,000.",
      errCoordRange: "{path}: custom anchor coordinates must be within ±30,000,000.",
      errYRange: "{path}: Y must be within {min}..{max} with y_min ≤ y_max.",
      errCountNoEffect: "{path}: min_count=0 with no max_count has no filtering effect.",
      errCountOrder: "{path}: max_count cannot be less than min_count.",
      errEyesRange: "{path}: stronghold eyes must be within 0..12 with min_eyes ≤ max_eyes.",
      errEmptyGroup: "{path}: logic group must contain at least one child condition.",
      themeToDark: "Switch to dark theme",
      themeToLight: "Switch to light theme",
    },
  };

  const TEMPLATE_CATEGORIES = ["all", "latest", "cross_dim", "speedrun", "structures", "biomes", "legacy", "general"];
  const CONDITION_TYPES = [
    "spawn_biome",
    "biome_near",
    "structure_near",
    "structure_piece_near",
    "stronghold_eyes",
    "all",
    "any",
    "not",
  ];

  // Lookup maps for O(1) metadata access
  const versionMap = new Map(DATA.versions.map((v) => [v.name, v]));
  const biomeById = new Map(DATA.biomes.map((b) => [b.id, b]));
  const structById = new Map(DATA.structures.map((s) => [s.id, s]));

  let nextUid = 1;
  function uid() {
    return "c" + nextUid++;
  }

  function detectInitialLang() {
    try {
      const saved = localStorage.getItem("mcseed-lang");
      if (saved === "zh" || saved === "en") return saved;
    } catch (_) {}
    const nav = (navigator.language || "en").toLowerCase();
    return nav.startsWith("zh") ? "zh" : "en";
  }

  const state = {
    lang: detectInitialLang(),
    version: DEFAULT_VERSION,
    activeTemplateId: null,
    activeTemplateCategory: "all",
    templateQuery: "",
    activeTab: "json",
    checkSeed: "0",
    search: {
      mode: "random",
      start: "0",
      end: "1000000",
      random_seed: "",
      max_attempts: "",
      results: "5",
      threads: "",
      batch_size: "",
      accelerator: "",
      gpu_device: "",
      gpu_memory_limit_mb: "",
      warmup: false,
      warmup_seeds: "",
      auto_tune: true,
    },
    conditions: [],
  };

  function t(key, vars) {
    const dict = I18N[state.lang] || I18N.en;
    let str = dict[key] || I18N.en[key] || key;
    if (vars) {
      for (const [k, v] of Object.entries(vars)) {
        str = str.replaceAll("{" + k + "}", String(v));
      }
    }
    return str;
  }

  function getVersionInfo(verName) {
    return versionMap.get(verName) || DATA.versions[0];
  }

  function getCatalog(verName) {
    const cat = DATA.catalogs[verName] || DATA.catalogs[DEFAULT_VERSION];
    const biomes = cat.b.map((idx) => DATA.biomes[idx]);
    const structures = cat.s.map((idx) => DATA.structures[idx]);
    const piecesByStruct = new Map();
    for (const [st, setId] of Object.entries(cat.p)) {
      const full = DATA.pieces[st] || [];
      const indices = DATA.pieceSets[setId] || [];
      const items = indices.map((i) => full[i]);
      // Sort groups first, then exact templates alphabetically
      items.sort((a, b) => {
        if (a.k !== b.k) return a.k === "g" ? -1 : 1;
        return a.id.localeCompare(b.id);
      });
      piecesByStruct.set(st, items);
    }
    return {
      biomes,
      biomeSet: new Set(biomes.map((b) => b.id)),
      structures,
      structSet: new Set(structures.map((s) => s.id)),
      piecesByStruct,
    };
  }

  function displayBiome(id) {
    const info = biomeById.get(id);
    if (!info) return id;
    return state.lang === "zh" ? info.zh : info.en;
  }

  function displayStructure(id) {
    const info = structById.get(id);
    if (!info) return id;
    return state.lang === "zh" ? info.zh : info.en;
  }

  function displayPiece(structId, pieceId) {
    const list = DATA.pieces[structId] || [];
    const found = list.find((p) => p.id === pieceId);
    if (!found) return pieceId;
    if (found.k === "g") {
      return state.lang === "zh" && found.zh ? found.zh : found.id.replaceAll("_", " ");
    }
    return found.id;
  }

  function defaultCondition(type) {
    const ver = getVersionInfo(state.version);
    const cat = getCatalog(state.version);
    switch (type) {
      case "spawn_biome":
        return { _uid: uid(), type: "spawn_biome", any_of: ["plains"] };
      case "biome_near":
        return {
          _uid: uid(),
          type: "biome_near",
          dimension: "overworld",
          any_of: [cat.biomeSet.has("cherry_grove") ? "cherry_grove" : "mushroom_fields"],
          anchorMode: "default",
          coordX: "0",
          coordZ: "0",
          radius: "512",
          yMode: "default",
          y: "64",
          yMin: String(ver.y_min),
          yMax: "64",
          minCount: "1",
          maxCount: "",
        };
      case "structure_near":
        return {
          _uid: uid(),
          type: "structure_near",
          dimFilter: "all",
          any_of: ["village"],
          anchorMode: "default",
          coordX: "0",
          coordZ: "0",
          radius: "384",
          minCount: "1",
          maxCount: "",
        };
      case "structure_piece_near": {
        const defaultStruct = cat.piecesByStruct.has("village")
          ? "village"
          : Array.from(cat.piecesByStruct.keys())[0] || "village";
        const defaultPiece = defaultStruct === "village" ? "blacksmith" : (cat.piecesByStruct.get(defaultStruct)?.[0]?.id || "");
        return {
          _uid: uid(),
          type: "structure_piece_near",
          structure: defaultStruct,
          any_of: defaultPiece ? [defaultPiece] : [],
          anchorMode: "default",
          coordX: "0",
          coordZ: "0",
          radius: "384",
          minCount: "1",
          maxCount: "",
        };
      }
      case "stronghold_eyes":
        return {
          _uid: uid(),
          type: "stronghold_eyes",
          anchorMode: "default",
          coordX: "0",
          coordZ: "0",
          eyesMode: "range",
          eyes: "3",
          minEyes: "3",
          maxEyes: "12",
        };
      case "all":
        return { _uid: uid(), type: "all", conditions: [defaultCondition("structure_near")] };
      case "any":
        return {
          _uid: uid(),
          type: "any",
          conditions: [defaultCondition("spawn_biome"), defaultCondition("structure_near")],
        };
      case "not":
        return {
          _uid: uid(),
          type: "not",
          condition: {
            _uid: uid(),
            type: "structure_near",
            dimFilter: "all",
            any_of: [cat.structSet.has("pillager_outpost") ? "pillager_outpost" : "swamp_hut"],
            anchorMode: "default",
            coordX: "0",
            coordZ: "0",
            radius: "256",
            minCount: "1",
            maxCount: "",
          },
        };
      default:
        return defaultCondition("structure_near");
    }
  }

  function cloneCondition(node) {
    const copy = JSON.parse(JSON.stringify(node));
    function reUid(n) {
      n._uid = uid();
      if (Array.isArray(n.conditions)) n.conditions.forEach(reUid);
      if (n.condition) reUid(n.condition);
    }
    reUid(copy);
    return copy;
  }

  function parseAnchorFromJson(anchor) {
    if (anchor === undefined || anchor === null) {
      return { anchorMode: "default", coordX: "0", coordZ: "0" };
    }
    if (typeof anchor === "string") {
      const normalized = anchor === "end_gateway_exit" ? "end_gateway" : anchor;
      if (["origin", "spawn", "nether_spawn", "end_gateway"].includes(normalized)) {
        return { anchorMode: normalized, coordX: "0", coordZ: "0" };
      }
    }
    if (typeof anchor === "object" && anchor !== null && "x" in anchor && "z" in anchor) {
      return { anchorMode: "coords", coordX: String(anchor.x), coordZ: String(anchor.z) };
    }
    return { anchorMode: "default", coordX: "0", coordZ: "0" };
  }

  function importConditionFromJson(raw) {
    if (!raw || typeof raw !== "object") {
      throw new Error("Condition must be an object");
    }
    const rawType = raw.type === "substructure_near" ? "structure_piece_near" : raw.type;
    const anchor = parseAnchorFromJson(raw.anchor);
    switch (rawType) {
      case "spawn_biome":
        return {
          _uid: uid(),
          type: "spawn_biome",
          any_of: Array.isArray(raw.any_of) ? raw.any_of.map(String) : Array.isArray(raw.biomes) ? raw.biomes.map(String) : [],
        };
      case "biome_near": {
        const list = Array.isArray(raw.any_of) ? raw.any_of.map(String) : Array.isArray(raw.biomes) ? raw.biomes.map(String) : [];
        let dim = raw.dimension;
        if (!dim && list.length > 0 && biomeById.has(list[0])) {
          dim = biomeById.get(list[0]).dim;
        }
        let yMode = "default";
        let y = "64";
        let yMin = "-64";
        let yMax = "64";
        if (raw.y !== undefined && raw.y !== null) {
          yMode = "single";
          y = String(raw.y);
        } else if (raw.y_min !== undefined || raw.y_max !== undefined) {
          yMode = "range";
          yMin = raw.y_min !== undefined && raw.y_min !== null ? String(raw.y_min) : String(raw.y_max);
          yMax = raw.y_max !== undefined && raw.y_max !== null ? String(raw.y_max) : String(raw.y_min);
        }
        return {
          _uid: uid(),
          type: "biome_near",
          dimension: dim || "overworld",
          any_of: list,
          ...anchor,
          radius: raw.radius !== undefined ? String(raw.radius) : "512",
          yMode,
          y,
          yMin,
          yMax,
          minCount: raw.min_count !== undefined ? String(raw.min_count) : "1",
          maxCount: raw.max_count !== undefined && raw.max_count !== null ? String(raw.max_count) : "",
        };
      }
      case "structure_near": {
        const list = Array.isArray(raw.any_of) ? raw.any_of.map(String) : Array.isArray(raw.structures) ? raw.structures.map(String) : [];
        return {
          _uid: uid(),
          type: "structure_near",
          dimFilter: raw.dimension || "all",
          any_of: list,
          ...anchor,
          radius: raw.radius !== undefined ? String(raw.radius) : "384",
          minCount: raw.min_count !== undefined ? String(raw.min_count) : "1",
          maxCount: raw.max_count !== undefined && raw.max_count !== null ? String(raw.max_count) : "",
        };
      }
      case "structure_piece_near": {
        const list = Array.isArray(raw.any_of) ? raw.any_of.map(String) : Array.isArray(raw.pieces) ? raw.pieces.map(String) : [];
        return {
          _uid: uid(),
          type: "structure_piece_near",
          structure: raw.structure ? String(raw.structure) : "village",
          any_of: list,
          ...anchor,
          radius: raw.radius !== undefined ? String(raw.radius) : "384",
          minCount: raw.min_count !== undefined ? String(raw.min_count) : "1",
          maxCount: raw.max_count !== undefined && raw.max_count !== null ? String(raw.max_count) : "",
        };
      }
      case "stronghold_eyes": {
        const isExact = raw.eyes !== undefined && raw.eyes !== null;
        return {
          _uid: uid(),
          type: "stronghold_eyes",
          ...anchor,
          eyesMode: isExact ? "exact" : "range",
          eyes: isExact ? String(raw.eyes) : "3",
          minEyes: raw.min_eyes !== undefined && raw.min_eyes !== null ? String(raw.min_eyes) : "0",
          maxEyes: raw.max_eyes !== undefined && raw.max_eyes !== null ? String(raw.max_eyes) : "12",
        };
      }
      case "all":
      case "any":
        return {
          _uid: uid(),
          type: rawType,
          conditions: Array.isArray(raw.conditions) ? raw.conditions.map(importConditionFromJson) : [],
        };
      case "not":
        return {
          _uid: uid(),
          type: "not",
          condition: raw.condition ? importConditionFromJson(raw.condition) : defaultCondition("structure_near"),
        };
      default:
        throw new Error("Unsupported condition type: " + String(rawType));
    }
  }

  // Preserve 64-bit integers when importing JSON text
  function parseJsonPreservingBigInts(text) {
    const safe = text.replace(
      /("(?:start|end|random_seed|max_attempts)"\s*:\s*)(-?\d{16,})/g,
      '$1"$2"'
    );
    return JSON.parse(safe);
  }

  function loadConfigObject(cfg, templateId) {
    if (!cfg || typeof cfg !== "object" || Array.isArray(cfg)) {
      throw new Error(t("errRootObject"));
    }
    const ver = typeof cfg.version === "string" && versionMap.has(cfg.version) ? cfg.version : DEFAULT_VERSION;
    state.version = ver;
    state.activeTemplateId = templateId || null;

    const s = cfg.search && typeof cfg.search === "object" ? cfg.search : {};
    const isSeq = !s.random && (s.start !== undefined || s.end !== undefined);
    state.search = {
      mode: isSeq ? "sequential" : "random",
      start: s.start !== undefined && s.start !== null ? String(s.start) : "0",
      end: s.end !== undefined && s.end !== null ? String(s.end) : "1000000",
      random_seed: s.random_seed !== undefined && s.random_seed !== null ? String(s.random_seed) : "",
      max_attempts: s.max_attempts !== undefined && s.max_attempts !== null ? String(s.max_attempts) : "",
      results: s.results !== undefined && s.results !== null ? String(s.results) : "",
      threads: s.threads !== undefined && s.threads !== null ? String(s.threads) : "",
      batch_size: s.batch_size !== undefined && s.batch_size !== null ? String(s.batch_size) : "",
      accelerator: typeof s.accelerator === "string" ? (s.accelerator === "hip" ? "rocm" : s.accelerator) : "",
      gpu_device: s.gpu_device !== undefined && s.gpu_device !== null ? String(s.gpu_device) : "",
      gpu_memory_limit_mb: s.gpu_memory_limit_mb !== undefined && s.gpu_memory_limit_mb !== null ? String(s.gpu_memory_limit_mb) : "",
      warmup: Boolean(s.warmup),
      warmup_seeds: s.warmup_seeds !== undefined && s.warmup_seeds !== null ? String(s.warmup_seeds) : "",
      auto_tune: s.auto_tune !== undefined && s.auto_tune !== null ? Boolean(s.auto_tune) : true,
    };

    state.conditions = Array.isArray(cfg.conditions)
      ? cfg.conditions.map(importConditionFromJson)
      : [];

    syncSearchInputsFromState();
    renderAll();
  }

  function parseBigIntStrict(raw) {
    const trimmed = String(raw || "").trim();
    if (!/^-?\d+$/.test(trimmed)) return null;
    try {
      return BigInt(trimmed);
    } catch (_) {
      return null;
    }
  }

  function parseIntStrict(raw) {
    const trimmed = String(raw || "").trim();
    if (!/^-?\d+$/.test(trimmed)) return null;
    const n = Number(trimmed);
    return Number.isSafeInteger(n) ? n : null;
  }

  // Raw JSON token wrapper for exact 64-bit integer emission
  class RawIntToken {
    constructor(text) {
      this.text = text;
    }
  }

  function stringifyWithRawInts(obj) {
    const placeholders = [];
    const json = JSON.stringify(
      obj,
      (_, value) => {
        if (value instanceof RawIntToken) {
          const token = "__MCSEED_RAW_INT_" + placeholders.length + "__";
          placeholders.push({ token, text: value.text });
          return token;
        }
        return value;
      },
      2
    );
    let out = json;
    for (const item of placeholders) {
      out = out.replace('"' + item.token + '"', item.text);
    }
    return out;
  }

  function serializeAnchor(node) {
    if (node.anchorMode === "default") return undefined;
    if (node.anchorMode === "coords") {
      const x = parseIntStrict(node.coordX);
      const z = parseIntStrict(node.coordZ);
      return { x: x === null ? 0 : x, z: z === null ? 0 : z };
    }
    return node.anchorMode;
  }

  function serializeCondition(node) {
    switch (node.type) {
      case "spawn_biome":
        return { type: "spawn_biome", any_of: [...node.any_of] };
      case "biome_near": {
        const out = {
          type: "biome_near",
          dimension: node.dimension,
          any_of: [...node.any_of],
        };
        const anchor = serializeAnchor(node);
        if (anchor !== undefined) out.anchor = anchor;
        const r = parseIntStrict(node.radius);
        out.radius = r === null ? 0 : r;
        if (node.yMode === "single") {
          const yv = parseIntStrict(node.y);
          out.y = yv === null ? 64 : yv;
        } else if (node.yMode === "range") {
          const ymin = parseIntStrict(node.yMin);
          const ymax = parseIntStrict(node.yMax);
          out.y_min = ymin === null ? -64 : ymin;
          out.y_max = ymax === null ? 64 : ymax;
        }
        const minC = parseIntStrict(node.minCount);
        if (minC !== null && minC !== 1) out.min_count = minC;
        if (String(node.maxCount).trim() !== "") {
          const maxC = parseIntStrict(node.maxCount);
          if (maxC !== null) out.max_count = maxC;
        }
        return out;
      }
      case "structure_near": {
        const out = { type: "structure_near" };
        if (node.dimFilter && node.dimFilter !== "all") {
          out.dimension = node.dimFilter;
        }
        out.any_of = [...node.any_of];
        const anchor = serializeAnchor(node);
        if (anchor !== undefined) out.anchor = anchor;
        const r = parseIntStrict(node.radius);
        out.radius = r === null ? 0 : r;
        const minC = parseIntStrict(node.minCount);
        if (minC !== null && minC !== 1) out.min_count = minC;
        if (String(node.maxCount).trim() !== "") {
          const maxC = parseIntStrict(node.maxCount);
          if (maxC !== null) out.max_count = maxC;
        }
        return out;
      }
      case "structure_piece_near": {
        const out = {
          type: "structure_piece_near",
          structure: node.structure,
          any_of: [...node.any_of],
        };
        const anchor = serializeAnchor(node);
        if (anchor !== undefined) out.anchor = anchor;
        const r = parseIntStrict(node.radius);
        out.radius = r === null ? 0 : r;
        const minC = parseIntStrict(node.minCount);
        if (minC !== null && minC !== 1) out.min_count = minC;
        if (String(node.maxCount).trim() !== "") {
          const maxC = parseIntStrict(node.maxCount);
          if (maxC !== null) out.max_count = maxC;
        }
        return out;
      }
      case "stronghold_eyes": {
        const out = { type: "stronghold_eyes" };
        const anchor = serializeAnchor(node);
        if (anchor !== undefined) out.anchor = anchor;
        if (node.eyesMode === "exact") {
          const e = parseIntStrict(node.eyes);
          out.eyes = e === null ? 0 : e;
        } else {
          const lo = parseIntStrict(node.minEyes);
          const hi = parseIntStrict(node.maxEyes);
          out.min_eyes = lo === null ? 0 : lo;
          out.max_eyes = hi === null ? 12 : hi;
        }
        return out;
      }
      case "all":
      case "any":
        return {
          type: node.type,
          conditions: node.conditions.map(serializeCondition),
        };
      case "not":
        return {
          type: "not",
          condition: serializeCondition(node.condition),
        };
      default:
        return {};
    }
  }

  function buildConfigObject() {
    const searchObj = {};
    const s = state.search;
    if (s.mode === "random") {
      searchObj.random = true;
      if (s.random_seed.trim() !== "") {
        const v = parseBigIntStrict(s.random_seed);
        if (v !== null && v >= 0n) searchObj.random_seed = new RawIntToken(v.toString());
      }
      if (s.max_attempts.trim() !== "") {
        const v = parseBigIntStrict(s.max_attempts);
        if (v !== null && v > 0n) searchObj.max_attempts = new RawIntToken(v.toString());
      }
    } else {
      if (s.start.trim() !== "") {
        const v = parseBigIntStrict(s.start);
        if (v !== null) searchObj.start = new RawIntToken(v.toString());
      }
      if (s.end.trim() !== "") {
        const v = parseBigIntStrict(s.end);
        if (v !== null) searchObj.end = new RawIntToken(v.toString());
      }
    }

    const posFields = ["results", "threads", "batch_size", "gpu_memory_limit_mb", "warmup_seeds"];
    for (const field of posFields) {
      if (s[field].trim() !== "") {
        const v = parseIntStrict(s[field]);
        if (v !== null && v > 0) searchObj[field] = v;
      }
    }
    if (s.accelerator) searchObj.accelerator = s.accelerator;
    if (s.gpu_device.trim() !== "" && s.accelerator !== "cpu") {
      const v = parseIntStrict(s.gpu_device);
      if (v !== null && v >= 0) searchObj.gpu_device = v;
    }
    if (s.warmup) searchObj.warmup = true;
    searchObj.auto_tune = Boolean(s.auto_tune);

    const out = { version: state.version };
    if (Object.keys(searchObj).length > 0) {
      out.search = searchObj;
    }
    out.conditions = state.conditions.map(serializeCondition);
    return out;
  }

  function validateAll() {
    const errors = [];
    const nodeErrorMap = new Map();
    const addNodeError = (nodeUid, msg) => {
      errors.push(msg);
      if (!nodeErrorMap.has(nodeUid)) nodeErrorMap.set(nodeUid, []);
      nodeErrorMap.get(nodeUid).push(msg);
    };

    const ver = getVersionInfo(state.version);
    const cat = getCatalog(state.version);
    const s = state.search;

    if (s.mode === "sequential") {
      const st = s.start.trim() === "" ? 0n : parseBigIntStrict(s.start);
      const en = s.end.trim() === "" ? null : parseBigIntStrict(s.end);
      if (s.start.trim() !== "" && st === null) {
        errors.push(t("errInvalidInt", { field: "start" }));
      }
      if (s.end.trim() !== "" && en === null) {
        errors.push(t("errInvalidInt", { field: "end" }));
      }
      if (st !== null && en !== null && st >= en) {
        errors.push(t("errStartEndOrder"));
      }
    } else {
      if (s.random_seed.trim() !== "") {
        const v = parseBigIntStrict(s.random_seed);
        if (v === null || v < 0n || v > 18446744073709551615n) {
          errors.push(t("errInvalidInt", { field: "random_seed" }));
        }
      }
      if (s.max_attempts.trim() !== "") {
        const v = parseBigIntStrict(s.max_attempts);
        if (v === null || v <= 0n) {
          errors.push(t("errPositiveInt", { field: "max_attempts" }));
        }
      }
    }

    for (const f of ["results", "threads", "batch_size", "gpu_memory_limit_mb", "warmup_seeds"]) {
      if (s[f].trim() !== "") {
        const v = parseIntStrict(s[f]);
        if (v === null || v <= 0) errors.push(t("errPositiveInt", { field: f }));
      }
    }
    if (s.gpu_device.trim() !== "") {
      const v = parseIntStrict(s.gpu_device);
      if (v === null || v < 0) errors.push(t("errInvalidInt", { field: "gpu_device" }));
      if (s.accelerator === "cpu") errors.push(t("errGpuDeviceWithCpu"));
    }

    function checkAnchor(node, path) {
      if (node.anchorMode === "end_gateway" && !ver.end_gateway) {
        addNodeError(node._uid, t("errNoGateway", { path, ver: ver.name }));
      }
      if (node.anchorMode === "coords") {
        const x = parseIntStrict(node.coordX);
        const z = parseIntStrict(node.coordZ);
        if (x === null || z === null || Math.abs(x) > MAX_RADIUS || Math.abs(z) > MAX_RADIUS) {
          addNodeError(node._uid, t("errCoordRange", { path }));
        }
      }
    }

    function checkRadiusAndCounts(node, path) {
      const r = parseIntStrict(node.radius);
      if (r === null || r < 0 || r > MAX_RADIUS) {
        addNodeError(node._uid, t("errRadiusRange", { path }));
      }
      const minC = parseIntStrict(node.minCount);
      const hasMax = String(node.maxCount).trim() !== "";
      const maxC = hasMax ? parseIntStrict(node.maxCount) : null;
      if (minC === null || minC < 0) {
        addNodeError(node._uid, t("errCountOrder", { path }));
      } else if (hasMax && (maxC === null || maxC < minC)) {
        addNodeError(node._uid, t("errCountOrder", { path }));
      } else if (!hasMax && minC === 0) {
        addNodeError(node._uid, t("errCountNoEffect", { path }));
      }
    }

    function walk(node, path) {
      switch (node.type) {
        case "spawn_biome":
          if (node.any_of.length === 0) {
            addNodeError(node._uid, t("errEmptyTargets", { path }));
          }
          for (const id of node.any_of) {
            if (!cat.biomeSet.has(id)) {
              addNodeError(node._uid, t("errUnknownBiome", { path, id, ver: ver.name }));
            } else if (biomeById.get(id)?.dim !== "overworld") {
              addNodeError(node._uid, t("errWrongBiomeDim", { path, id }));
            }
          }
          break;

        case "biome_near": {
          checkAnchor(node, path);
          checkRadiusAndCounts(node, path);
          if (node.any_of.length === 0) {
            addNodeError(node._uid, t("errEmptyTargets", { path }));
          }
          for (const id of node.any_of) {
            if (!cat.biomeSet.has(id)) {
              addNodeError(node._uid, t("errUnknownBiome", { path, id, ver: ver.name }));
            } else if (biomeById.get(id)?.dim !== node.dimension) {
              addNodeError(node._uid, t("errWrongBiomeDim", { path, id }));
            }
          }
          const yBounds =
            node.dimension === "overworld"
              ? [ver.y_min, ver.y_max]
              : node.dimension === "nether"
              ? [0, 127]
              : [0, 255];
          if (node.yMode === "single") {
            const yv = parseIntStrict(node.y);
            if (yv === null || yv < yBounds[0] || yv > yBounds[1]) {
              addNodeError(node._uid, t("errYRange", { path, min: yBounds[0], max: yBounds[1] }));
            }
          } else if (node.yMode === "range") {
            const lo = parseIntStrict(node.yMin);
            const hi = parseIntStrict(node.yMax);
            if (lo === null || hi === null || lo > hi || lo < yBounds[0] || hi > yBounds[1]) {
              addNodeError(node._uid, t("errYRange", { path, min: yBounds[0], max: yBounds[1] }));
            }
          }
          break;
        }

        case "structure_near": {
          checkAnchor(node, path);
          checkRadiusAndCounts(node, path);
          if (node.any_of.length === 0) {
            addNodeError(node._uid, t("errEmptyTargets", { path }));
          }
          const dims = new Set();
          for (const id of node.any_of) {
            if (!cat.structSet.has(id)) {
              addNodeError(node._uid, t("errUnknownStruct", { path, id, ver: ver.name }));
            } else {
              const info = structById.get(id);
              if (info) dims.add(info.dim);
            }
          }
          if (dims.size > 1) {
            addNodeError(node._uid, t("errMixedStructDim", { path }));
          }
          break;
        }

        case "structure_piece_near": {
          checkAnchor(node, path);
          checkRadiusAndCounts(node, path);
          const availablePieces = cat.piecesByStruct.get(node.structure);
          if (!availablePieces) {
            addNodeError(node._uid, t("errNoPieceSupport", { path, id: node.structure, ver: ver.name }));
          } else {
            const validSet = new Set(availablePieces.map((p) => p.id));
            if (node.any_of.length === 0) {
              addNodeError(node._uid, t("errEmptyTargets", { path }));
            }
            for (const pid of node.any_of) {
              if (!validSet.has(pid)) {
                addNodeError(node._uid, t("errUnknownPiece", { path, struct: node.structure, id: pid, ver: ver.name }));
              }
            }
          }
          break;
        }

        case "stronghold_eyes": {
          checkAnchor(node, path);
          if (node.eyesMode === "exact") {
            const e = parseIntStrict(node.eyes);
            if (e === null || e < 0 || e > 12) {
              addNodeError(node._uid, t("errEyesRange", { path }));
            }
          } else {
            const lo = parseIntStrict(node.minEyes);
            const hi = parseIntStrict(node.maxEyes);
            if (lo === null || hi === null || lo < 0 || hi > 12 || lo > hi) {
              addNodeError(node._uid, t("errEyesRange", { path }));
            }
          }
          break;
        }

        case "all":
        case "any":
          if (node.conditions.length === 0) {
            addNodeError(node._uid, t("errEmptyGroup", { path }));
          }
          node.conditions.forEach((child, i) => walk(child, `${path}.${i + 1}`));
          break;

        case "not":
          if (node.condition) walk(node.condition, `${path}.not`);
          break;
      }
    }

    state.conditions.forEach((c, i) => walk(c, `#${i + 1}`));
    return { errors, nodeErrorMap };
  }

  function buildCliCommands() {
    const langFlag = state.lang === "zh" ? " --lang zh" : "";
    const verFlag = state.version !== DEFAULT_VERSION ? ` --mc-version ${state.version}` : "";
    const withConfig = `mcseed-finder${langFlag} find --config config.json --progress`;

    const seed = (state.checkSeed || "0").trim() || "0";
    const checkCmd = `mcseed-finder${langFlag} check ${seed} --config config.json`;

    // Determine if direct inline CLI flags can express every condition losslessly
    let direct = null;
    if (state.conditions.length === 0) {
      return { withConfig, checkCmd, direct: null, directReason: t("cliDirectNoConditions") };
    }

    const parts = [`mcseed-finder${langFlag}${verFlag} find`];
    const s = state.search;
    if (s.mode === "random") {
      parts.push("--random");
      if (s.random_seed.trim()) parts.push(`--random-seed ${s.random_seed.trim()}`);
      if (s.max_attempts.trim()) parts.push(`--max-attempts ${s.max_attempts.trim()}`);
    } else {
      if (s.start.trim()) parts.push(`--start ${s.start.trim()}`);
      if (s.end.trim()) parts.push(`--end ${s.end.trim()}`);
    }
    if (s.results.trim()) parts.push(`--count ${s.results.trim()}`);
    if (s.threads.trim()) parts.push(`--threads ${s.threads.trim()}`);
    if (s.batch_size.trim()) parts.push(`--batch-size ${s.batch_size.trim()}`);
    if (s.accelerator) parts.push(`--accelerator ${s.accelerator}`);
    if (s.gpu_device.trim() && s.accelerator !== "cpu") parts.push(`--gpu-device ${s.gpu_device.trim()}`);
    if (s.gpu_memory_limit_mb.trim()) parts.push(`--gpu-memory-limit-mb ${s.gpu_memory_limit_mb.trim()}`);
    if (s.warmup_seeds.trim()) parts.push(`--warmup-seeds ${s.warmup_seeds.trim()}`);
    else if (s.warmup) parts.push("--warmup");
    if (!s.auto_tune) parts.push("--auto-tune=false");

    let expressible = true;
    const ver = getVersionInfo(state.version);

    for (const c of state.conditions) {
      if (c.type === "all" || c.type === "any" || c.type === "not") {
        expressible = false;
        break;
      }
      if (c.type !== "spawn_biome" && c.type !== "stronghold_eyes") {
        if (String(c.minCount).trim() !== "1" || String(c.maxCount).trim() !== "") {
          expressible = false;
          break;
        }
      }
      if (c.type === "spawn_biome") {
        if (c.any_of.length === 0) {
          expressible = false;
          break;
        }
        parts.push(`--spawn-biome ${c.any_of.join(",")}`);
      } else if (c.type === "biome_near") {
        const defaultAnchor =
          c.dimension === "overworld"
            ? "spawn"
            : c.dimension === "nether"
            ? "nether_spawn"
            : ver.end_gateway
            ? "end_gateway"
            : "origin";
        if (c.anchorMode !== "default" && c.anchorMode !== defaultAnchor) {
          expressible = false;
          break;
        }
        let spec = `${c.dimension}:${c.any_of.join(",")}:${c.radius}`;
        if (c.yMode === "single") spec += `:${c.y}`;
        else if (c.yMode === "range") spec += `:${c.yMin}..${c.yMax}`;
        parts.push(`--biome-near ${spec}`);
      } else if (c.type === "structure_near") {
        const dim = structById.get(c.any_of[0])?.dim || "overworld";
        const defaultAnchor =
          dim === "overworld" ? "spawn" : dim === "nether" ? "nether_spawn" : ver.end_gateway ? "end_gateway" : "origin";
        if (c.anchorMode !== "default" && c.anchorMode !== defaultAnchor) {
          expressible = false;
          break;
        }
        parts.push(`--structure-near ${c.any_of.join(",")}:${c.radius}`);
      } else if (c.type === "structure_piece_near") {
        const dim = structById.get(c.structure)?.dim || "overworld";
        const defaultAnchor =
          dim === "overworld" ? "spawn" : dim === "nether" ? "nether_spawn" : ver.end_gateway ? "end_gateway" : "origin";
        if (c.anchorMode !== "default" && c.anchorMode !== defaultAnchor) {
          expressible = false;
          break;
        }
        parts.push(`--piece-near ${c.structure}:${c.any_of.join(",")}:${c.radius}`);
      } else if (c.type === "stronghold_eyes") {
        if (c.anchorMode !== "default" && c.anchorMode !== "spawn") {
          expressible = false;
          break;
        }
        const spec = c.eyesMode === "exact" ? `${c.eyes}` : `${c.minEyes}..${c.maxEyes}`;
        parts.push(`--stronghold-eyes ${spec}`);
      }
    }

    if (expressible) {
      parts.push("--progress");
      direct = parts.join(" \\\n  ");
    }

    return {
      withConfig,
      checkCmd,
      direct,
      directReason: expressible ? "" : t("cliDirectNeedsConfig"),
    };
  }

  // DOM References
  const elVersionSelect = document.getElementById("mc-version-select");
  const elVersionHint = document.getElementById("version-meta-hint");
  const elModeRandom = document.getElementById("mode-random-fields");
  const elModeSeq = document.getElementById("mode-seq-fields");
  const elConditionsList = document.getElementById("conditions-list");
  const elActiveTemplate = document.getElementById("active-template-label");
  const elValidationBox = document.getElementById("validation-box");
  const elValidationTitle = document.getElementById("validation-title");
  const elValidationList = document.getElementById("validation-list");
  const elJsonOutput = document.getElementById("json-output");
  const elCliConfigOutput = document.getElementById("cli-config-output");
  const elCliDirectOutput = document.getElementById("cli-direct-output");
  const elCliDirectPre = document.getElementById("cli-direct-pre");
  const elCliDirectNote = document.getElementById("cli-direct-note");
  const elCliCheckOutput = document.getElementById("cli-check-output");
  const elCheckSeedInput = document.getElementById("check-seed-input");
  const elToast = document.getElementById("status-toast");

  let toastTimer = null;
  function showToast(msg) {
    elToast.textContent = msg;
    elToast.hidden = false;
    if (toastTimer) clearTimeout(toastTimer);
    toastTimer = setTimeout(() => {
      elToast.hidden = true;
    }, 2400);
  }

  async function copyText(text) {
    try {
      await navigator.clipboard.writeText(text);
      showToast(t("copied"));
    } catch (_) {
      showToast(t("copyFailed"));
    }
  }

  function applyStaticI18n() {
    document.documentElement.lang = state.lang === "zh" ? "zh-CN" : "en";
    document.title = t("pageTitle");

    document.querySelectorAll("[data-i18n]").forEach((el) => {
      const key = el.getAttribute("data-i18n");
      if (key) el.textContent = t(key);
    });
    document.querySelectorAll("[data-i18n-placeholder]").forEach((el) => {
      const key = el.getAttribute("data-i18n-placeholder");
      if (key) el.setAttribute("placeholder", t(key));
    });

    document.getElementById("lang-zh-btn").setAttribute("aria-pressed", String(state.lang === "zh"));
    document.getElementById("lang-en-btn").setAttribute("aria-pressed", String(state.lang === "en"));
    updateThemeButtonLabel();
  }

  function populateVersions() {
    elVersionSelect.innerHTML = "";
    for (const v of DATA.versions) {
      const opt = document.createElement("option");
      opt.value = v.name;
      opt.textContent = v.default ? `${v.name} (${state.lang === "zh" ? "默认" : "default"})` : v.name;
      elVersionSelect.appendChild(opt);
    }
    elVersionSelect.value = state.version;
    updateVersionHint();
  }

  function updateVersionHint() {
    const v = getVersionInfo(state.version);
    elVersionHint.textContent = t("versionHint", {
      ymin: v.y_min,
      ymax: v.y_max,
      sh: v.stronghold_count,
      gw: v.end_gateway ? t("supported") : t("unsupported"),
    });
  }

  function syncSearchInputsFromState() {
    const s = state.search;
    elVersionSelect.value = state.version;
    updateVersionHint();

    document.querySelectorAll('input[name="search_mode"]').forEach((r) => {
      r.checked = r.value === s.mode;
    });
    elModeRandom.hidden = s.mode !== "random";
    elModeSeq.hidden = s.mode !== "sequential";

    document.getElementById("search-results").value = s.results;
    document.getElementById("search-random-seed").value = s.random_seed;
    document.getElementById("search-max-attempts").value = s.max_attempts;
    document.getElementById("search-start").value = s.start;
    document.getElementById("search-end").value = s.end;
    document.getElementById("search-accelerator").value = s.accelerator;
    document.getElementById("search-threads").value = s.threads;
    document.getElementById("search-batch-size").value = s.batch_size;
    const gpuDev = document.getElementById("search-gpu-device");
    gpuDev.value = s.gpu_device;
    gpuDev.disabled = s.accelerator === "cpu";
    document.getElementById("search-gpu-mem").value = s.gpu_memory_limit_mb;
    document.getElementById("search-warmup-seeds").value = s.warmup_seeds;
    document.getElementById("search-warmup").checked = s.warmup;
    document.getElementById("search-auto-tune").checked = s.auto_tune;
  }

  function renderOutputs() {
    const { errors, nodeErrorMap } = validateAll();

    // Update inline per-node error indicators without re-rendering inputs
    elConditionsList.querySelectorAll("[data-node-uid]").forEach((nodeEl) => {
      const id = nodeEl.getAttribute("data-node-uid");
      const errs = nodeErrorMap.get(id) || [];
      nodeEl.classList.toggle("has-error", errs.length > 0);
      const errSlot = nodeEl.querySelector(":scope > .cond-body > .cond-inline-error");
      if (errSlot) {
        errSlot.textContent = errs.join(" ");
        errSlot.hidden = errs.length === 0;
      }
    });

    if (errors.length > 0) {
      elValidationBox.hidden = false;
      elValidationTitle.textContent = t("validationHeading", { n: errors.length });
      elValidationList.innerHTML = "";
      for (const msg of errors) {
        const li = document.createElement("li");
        li.textContent = msg;
        elValidationList.appendChild(li);
      }
    } else {
      elValidationBox.hidden = true;
    }

    const cfgObj = buildConfigObject();
    elJsonOutput.textContent = stringifyWithRawInts(cfgObj);

    const cli = buildCliCommands();
    elCliConfigOutput.textContent = cli.withConfig;
    elCliCheckOutput.textContent = cli.checkCmd;
    if (cli.direct) {
      elCliDirectNote.hidden = true;
      elCliDirectPre.hidden = false;
      elCliDirectOutput.textContent = cli.direct;
      document.getElementById("copy-cli-direct-btn").disabled = false;
    } else {
      elCliDirectNote.hidden = false;
      elCliDirectNote.textContent = cli.directReason;
      elCliDirectPre.hidden = true;
      elCliDirectOutput.textContent = "";
      document.getElementById("copy-cli-direct-btn").disabled = true;
    }
  }

  // Create reusable SVG icon helper
  function makeSvg(pathD) {
    const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
    svg.setAttribute("class", "icon");
    svg.setAttribute("viewBox", "0 0 20 20");
    svg.setAttribute("fill", "none");
    svg.setAttribute("stroke", "currentColor");
    svg.setAttribute("stroke-width", "1.6");
    svg.setAttribute("aria-hidden", "true");
    const p = document.createElementNS("http://www.w3.org/2000/svg", "path");
    p.setAttribute("d", pathD);
    svg.appendChild(p);
    return svg;
  }

  // Multi-select searchable picker component
  function createTagPicker({ label, placeholder, options, selected, validSet, onChange, formatTag }) {
    const wrap = document.createElement("div");
    wrap.className = "field picker";

    const inputId = "pick-" + uid();
    const lbl = document.createElement("label");
    lbl.setAttribute("for", inputId);
    lbl.textContent = label;
    wrap.appendChild(lbl);

    const tagList = document.createElement("div");
    tagList.className = "tag-list";
    for (const id of selected) {
      const valid = validSet.has(id);
      const chip = document.createElement("span");
      chip.className = "tag" + (valid ? "" : " tag-invalid");

      const textSpan = document.createElement("span");
      textSpan.className = "tag-label";
      const display = formatTag(id);
      textSpan.textContent = display;
      chip.appendChild(textSpan);

      if (display !== id) {
        const idSpan = document.createElement("span");
        idSpan.className = "tag-id";
        idSpan.textContent = id;
        chip.appendChild(idSpan);
      }

      const rm = document.createElement("button");
      rm.type = "button";
      rm.className = "tag-remove";
      rm.setAttribute("aria-label", `${t("remove")} ${id}`);
      rm.appendChild(makeSvg("M6 6l8 8M14 6l-8 8"));
      rm.addEventListener("click", () => {
        onChange(selected.filter((x) => x !== id));
      });
      chip.appendChild(rm);
      tagList.appendChild(chip);
    }
    wrap.appendChild(tagList);

    const control = document.createElement("div");
    control.className = "picker-control";

    const input = document.createElement("input");
    input.type = "search";
    input.id = inputId;
    input.placeholder = placeholder;
    input.autocomplete = "off";
    input.setAttribute("autocorrect", "off");
    input.setAttribute("autocapitalize", "none");
    input.spellcheck = false;

    const dropdown = document.createElement("div");
    dropdown.className = "picker-dropdown";
    dropdown.hidden = true;
    dropdown.setAttribute("role", "listbox");

    let filtered = [];
    let highlightIdx = 0;

    function renderDropdown() {
      const q = input.value.trim().toLowerCase();
      const selectedSet = new Set(selected);
      filtered = options
        .filter((opt) => !selectedSet.has(opt.id))
        .filter((opt) => {
          if (!q) return true;
          return (
            opt.id.toLowerCase().includes(q) ||
            (opt.label && opt.label.toLowerCase().includes(q)) ||
            (opt.alt && opt.alt.toLowerCase().includes(q))
          );
        })
        .slice(0, 60);

      dropdown.innerHTML = "";
      if (filtered.length === 0) {
        const empty = document.createElement("div");
        empty.className = "picker-empty";
        empty.textContent = t("noMatch");
        dropdown.appendChild(empty);
        return;
      }

      if (highlightIdx >= filtered.length) highlightIdx = 0;
      filtered.forEach((opt, idx) => {
        const btn = document.createElement("button");
        btn.type = "button";
        btn.className = "picker-option";
        btn.setAttribute("role", "option");
        btn.setAttribute("aria-selected", String(idx === highlightIdx));

        const main = document.createElement("span");
        main.className = "picker-option-main";
        const nameEl = document.createElement("span");
        nameEl.className = "picker-option-name";
        nameEl.textContent = opt.label;
        main.appendChild(nameEl);
        if (opt.label !== opt.id) {
          const idEl = document.createElement("span");
          idEl.className = "picker-option-id";
          idEl.textContent = opt.id;
          main.appendChild(idEl);
        }
        btn.appendChild(main);

        if (opt.meta) {
          const metaEl = document.createElement("span");
          metaEl.className = "picker-option-meta";
          metaEl.textContent = opt.meta;
          btn.appendChild(metaEl);
        }

        btn.addEventListener("mousedown", (e) => {
          e.preventDefault();
          onChange([...selected, opt.id]);
        });
        dropdown.appendChild(btn);
      });
    }

    input.addEventListener("focus", () => {
      renderDropdown();
      dropdown.hidden = false;
    });

    input.addEventListener("input", () => {
      highlightIdx = 0;
      renderDropdown();
      dropdown.hidden = false;
    });

    input.addEventListener("blur", () => {
      dropdown.hidden = true;
    });

    input.addEventListener("keydown", (e) => {
      if (e.isComposing) return;
      if (e.key === "Escape") {
        dropdown.hidden = true;
        return;
      }
      if (dropdown.hidden) return;
      if (e.key === "ArrowDown") {
        e.preventDefault();
        if (filtered.length > 0) {
          highlightIdx = (highlightIdx + 1) % filtered.length;
          renderDropdown();
        }
      } else if (e.key === "ArrowUp") {
        e.preventDefault();
        if (filtered.length > 0) {
          highlightIdx = (highlightIdx - 1 + filtered.length) % filtered.length;
          renderDropdown();
        }
      } else if (e.key === "Enter") {
        e.preventDefault();
        if (filtered[highlightIdx]) {
          onChange([...selected, filtered[highlightIdx].id]);
        }
      }
    });

    control.appendChild(input);
    control.appendChild(dropdown);
    wrap.appendChild(control);
    return wrap;
  }

  function createAnchorControls(node, allowNetherAndEnd, onStructuralChange) {
    const ver = getVersionInfo(state.version);
    const wrap = document.createDocumentFragment();

    const anchorField = document.createElement("div");
    anchorField.className = "field";
    const anchorId = "anchor-" + node._uid;
    const lbl = document.createElement("label");
    lbl.setAttribute("for", anchorId);
    lbl.textContent = t("anchor");
    anchorField.appendChild(lbl);

    const sel = document.createElement("select");
    sel.id = anchorId;
    const opts = [
      ["default", t("anchor_default")],
      ["spawn", t("anchor_spawn")],
      ["origin", t("anchor_origin")],
    ];
    if (allowNetherAndEnd) {
      opts.push(["nether_spawn", t("anchor_nether_spawn")]);
      opts.push(["end_gateway", t("anchor_end_gateway")]);
    }
    opts.push(["coords", t("anchor_coords")]);

    for (const [val, label] of opts) {
      const o = document.createElement("option");
      o.value = val;
      o.textContent = label;
      if (val === "end_gateway" && !ver.end_gateway && node.anchorMode !== "end_gateway") {
        o.disabled = true;
      }
      sel.appendChild(o);
    }
    sel.value = node.anchorMode;
    sel.addEventListener("change", () => {
      node.anchorMode = sel.value;
      onStructuralChange();
    });
    anchorField.appendChild(sel);
    wrap.appendChild(anchorField);

    return wrap;
  }

  function createCoordRow(node) {
    const row = document.createElement("div");
    row.className = "cond-row cond-row-coords";

    const fx = createInputField(t("coordX"), node.coordX, {
      inputmode: "numeric",
      onInput: (v) => {
        node.coordX = v;
        renderOutputs();
      },
    });
    const fz = createInputField(t("coordZ"), node.coordZ, {
      inputmode: "numeric",
      onInput: (v) => {
        node.coordZ = v;
        renderOutputs();
      },
    });
    row.appendChild(fx);
    row.appendChild(fz);
    return row;
  }

  function createInputField(label, value, { type = "text", placeholder = "", min, max, inputmode, onInput }) {
    const field = document.createElement("div");
    field.className = "field";
    const id = "f-" + uid();
    const lbl = document.createElement("label");
    lbl.setAttribute("for", id);
    lbl.textContent = label;
    field.appendChild(lbl);

    const inp = document.createElement("input");
    inp.type = type;
    inp.id = id;
    inp.value = value;
    if (placeholder) inp.placeholder = placeholder;
    if (min !== undefined) inp.min = String(min);
    if (max !== undefined) inp.max = String(max);
    if (inputmode) inp.inputMode = inputmode;
    inp.setAttribute("autocorrect", "off");
    inp.setAttribute("autocapitalize", "none");
    inp.spellcheck = false;
    inp.addEventListener("input", () => onInput(inp.value));
    field.appendChild(inp);
    return field;
  }

  function renderConditionNode(node, parentArray, indexInParent, isNotChild, onReplaceNotChild) {
    const ver = getVersionInfo(state.version);
    const cat = getCatalog(state.version);

    const el = document.createElement("div");
    el.className = "cond-node";
    el.setAttribute("data-node-uid", node._uid);

    // Header
    const head = document.createElement("div");
    head.className = "cond-head";

    const titleGroup = document.createElement("div");
    titleGroup.className = "cond-title-group";
    const titleEl = document.createElement("span");
    titleEl.className = "cond-type-label";
    titleEl.textContent = t("type_" + node.type);
    const codeEl = document.createElement("span");
    codeEl.className = "cond-type-code";
    codeEl.textContent = node.type;
    titleGroup.appendChild(titleEl);
    titleGroup.appendChild(codeEl);
    head.appendChild(titleGroup);

    const actions = document.createElement("div");
    actions.className = "cond-actions";

    if (isNotChild && onReplaceNotChild) {
      const sel = document.createElement("select");
      sel.className = "group-add-select";
      sel.setAttribute("aria-label", t("changeInnerType"));
      for (const ct of CONDITION_TYPES) {
        const o = document.createElement("option");
        o.value = ct;
        o.textContent = t("type_" + ct);
        sel.appendChild(o);
      }
      sel.value = node.type;
      sel.addEventListener("change", () => {
        onReplaceNotChild(defaultCondition(sel.value));
      });
      actions.appendChild(sel);
    } else if (parentArray) {
      const btnUp = document.createElement("button");
      btnUp.type = "button";
      btnUp.className = "btn btn-ghost btn-sm";
      btnUp.disabled = indexInParent === 0;
      btnUp.setAttribute("aria-label", t("moveUp"));
      btnUp.appendChild(makeSvg("M10 15V5m0 0L6 9m4-4l4 4"));
      btnUp.addEventListener("click", () => {
        const tmp = parentArray[indexInParent - 1];
        parentArray[indexInParent - 1] = parentArray[indexInParent];
        parentArray[indexInParent] = tmp;
        renderConditions();
        renderOutputs();
      });

      const btnDown = document.createElement("button");
      btnDown.type = "button";
      btnDown.className = "btn btn-ghost btn-sm";
      btnDown.disabled = indexInParent === parentArray.length - 1;
      btnDown.setAttribute("aria-label", t("moveDown"));
      btnDown.appendChild(makeSvg("M10 5v10m0 0l-4-4m4 4l4-4"));
      btnDown.addEventListener("click", () => {
        const tmp = parentArray[indexInParent + 1];
        parentArray[indexInParent + 1] = parentArray[indexInParent];
        parentArray[indexInParent] = tmp;
        renderConditions();
        renderOutputs();
      });

      const btnDup = document.createElement("button");
      btnDup.type = "button";
      btnDup.className = "btn btn-ghost btn-sm";
      btnDup.setAttribute("aria-label", t("duplicate"));
      btnDup.appendChild(makeSvg("M7 7h9v9H7zM4 13V4h9"));
      btnDup.addEventListener("click", () => {
        parentArray.splice(indexInParent + 1, 0, cloneCondition(node));
        renderConditions();
        renderOutputs();
      });

      const btnDel = document.createElement("button");
      btnDel.type = "button";
      btnDel.className = "btn btn-danger-ghost btn-sm";
      btnDel.setAttribute("aria-label", t("remove"));
      btnDel.appendChild(makeSvg("M5 6h10M8 6V4h4v2M6.5 6l.5 10h6l.5-10"));
      btnDel.addEventListener("click", () => {
        parentArray.splice(indexInParent, 1);
        renderConditions();
        renderOutputs();
      });

      actions.append(btnUp, btnDown, btnDup, btnDel);
    }

    head.appendChild(actions);
    el.appendChild(head);

    const body = document.createElement("div");
    body.className = "cond-body";

    const rerenderAll = () => {
      renderConditions();
      renderOutputs();
    };

    if (node.type === "spawn_biome") {
      const owBiomes = cat.biomes
        .filter((b) => b.dim === "overworld")
        .map((b) => ({ id: b.id, label: displayBiome(b.id), alt: `${b.zh} ${b.en}` }));
      const validSet = new Set(owBiomes.map((b) => b.id));
      body.appendChild(
        createTagPicker({
          label: t("pickBiomesLabel"),
          placeholder: t("pickBiomesPlaceholder"),
          options: owBiomes,
          selected: node.any_of,
          validSet,
          formatTag: displayBiome,
          onChange: (next) => {
            node.any_of = next;
            rerenderAll();
          },
        })
      );
    } else if (node.type === "biome_near") {
      const row1 = document.createElement("div");
      row1.className = "cond-row";

      // Dimension
      const dimField = document.createElement("div");
      dimField.className = "field";
      const dimId = "dim-" + node._uid;
      const dimLbl = document.createElement("label");
      dimLbl.setAttribute("for", dimId);
      dimLbl.textContent = t("dimension");
      const dimSel = document.createElement("select");
      dimSel.id = dimId;
      for (const d of ["overworld", "nether", "end"]) {
        const o = document.createElement("option");
        o.value = d;
        o.textContent = t("dim_" + d);
        dimSel.appendChild(o);
      }
      dimSel.value = node.dimension;
      dimSel.addEventListener("change", () => {
        node.dimension = dimSel.value;
        // Drop biomes from other dimensions when switching
        node.any_of = node.any_of.filter((id) => biomeById.get(id)?.dim === node.dimension);
        rerenderAll();
      });
      dimField.append(dimLbl, dimSel);
      row1.appendChild(dimField);

      row1.appendChild(createAnchorControls(node, true, rerenderAll));
      row1.appendChild(
        createInputField(t("radius"), node.radius, {
          type: "number",
          min: 0,
          max: MAX_RADIUS,
          inputmode: "numeric",
          onInput: (v) => {
            node.radius = v;
            renderOutputs();
          },
        })
      );
      body.appendChild(row1);

      if (node.anchorMode === "coords") {
        body.appendChild(createCoordRow(node));
      }

      const dimBiomes = cat.biomes
        .filter((b) => b.dim === node.dimension)
        .map((b) => ({ id: b.id, label: displayBiome(b.id), alt: `${b.zh} ${b.en}` }));
      const validSet = new Set(dimBiomes.map((b) => b.id));
      body.appendChild(
        createTagPicker({
          label: t("pickBiomesLabel"),
          placeholder: t("pickBiomesPlaceholder"),
          options: dimBiomes,
          selected: node.any_of,
          validSet,
          formatTag: displayBiome,
          onChange: (next) => {
            node.any_of = next;
            rerenderAll();
          },
        })
      );

      // Y height & counts row
      const row2 = document.createElement("div");
      row2.className = "cond-row";

      const yModeField = document.createElement("div");
      yModeField.className = "field";
      const ymId = "ym-" + node._uid;
      const ymLbl = document.createElement("label");
      ymLbl.setAttribute("for", ymId);
      ymLbl.textContent = t("yMode");
      const ymSel = document.createElement("select");
      ymSel.id = ymId;
      for (const m of ["default", "single", "range"]) {
        const o = document.createElement("option");
        o.value = m;
        o.textContent = t("yMode_" + m);
        ymSel.appendChild(o);
      }
      ymSel.value = node.yMode;
      ymSel.addEventListener("change", () => {
        node.yMode = ymSel.value;
        rerenderAll();
      });
      yModeField.append(ymLbl, ymSel);
      row2.appendChild(yModeField);

      const yBounds =
        node.dimension === "overworld"
          ? [ver.y_min, ver.y_max]
          : node.dimension === "nether"
          ? [0, 127]
          : [0, 255];

      if (node.yMode === "single") {
        row2.appendChild(
          createInputField(`${t("ySingle")} (${yBounds[0]}..${yBounds[1]})`, node.y, {
            type: "number",
            min: yBounds[0],
            max: yBounds[1],
            inputmode: "numeric",
            onInput: (v) => {
              node.y = v;
              renderOutputs();
            },
          })
        );
      } else if (node.yMode === "range") {
        row2.appendChild(
          createInputField(`${t("yMin")} (${yBounds[0]}..${yBounds[1]})`, node.yMin, {
            type: "number",
            min: yBounds[0],
            max: yBounds[1],
            inputmode: "numeric",
            onInput: (v) => {
              node.yMin = v;
              renderOutputs();
            },
          })
        );
        row2.appendChild(
          createInputField(`${t("yMax")} (${yBounds[0]}..${yBounds[1]})`, node.yMax, {
            type: "number",
            min: yBounds[0],
            max: yBounds[1],
            inputmode: "numeric",
            onInput: (v) => {
              node.yMax = v;
              renderOutputs();
            },
          })
        );
      }

      row2.appendChild(
        createInputField(t("minCount"), node.minCount, {
          type: "number",
          min: 0,
          inputmode: "numeric",
          onInput: (v) => {
            node.minCount = v;
            renderOutputs();
          },
        })
      );
      row2.appendChild(
        createInputField(t("maxCount"), node.maxCount, {
          type: "number",
          min: 0,
          placeholder: t("maxCountPlaceholder"),
          inputmode: "numeric",
          onInput: (v) => {
            node.maxCount = v;
            renderOutputs();
          },
        })
      );
      body.appendChild(row2);
    } else if (node.type === "structure_near") {
      // Infer active dimension filter from selected structures if present
      const lockedDim = node.any_of.length > 0 ? structById.get(node.any_of[0])?.dim || null : null;
      const availStructs = cat.structures
        .filter((s) => !lockedDim || s.dim === lockedDim)
        .map((s) => ({
          id: s.id,
          label: displayStructure(s.id),
          alt: `${s.zh} ${s.en}`,
          meta: t("dim_" + s.dim),
        }));
      const validSet = new Set(cat.structures.map((s) => s.id));

      body.appendChild(
        createTagPicker({
          label: t("pickStructuresLabel"),
          placeholder: t("pickStructuresPlaceholder"),
          options: availStructs,
          selected: node.any_of,
          validSet,
          formatTag: displayStructure,
          onChange: (next) => {
            node.any_of = next;
            if (next.length === 0) node.dimFilter = "all";
            rerenderAll();
          },
        })
      );

      const row = document.createElement("div");
      row.className = "cond-row";
      row.appendChild(createAnchorControls(node, true, rerenderAll));
      row.appendChild(
        createInputField(t("radius"), node.radius, {
          type: "number",
          min: 0,
          max: MAX_RADIUS,
          inputmode: "numeric",
          onInput: (v) => {
            node.radius = v;
            renderOutputs();
          },
        })
      );
      row.appendChild(
        createInputField(t("minCount"), node.minCount, {
          type: "number",
          min: 0,
          inputmode: "numeric",
          onInput: (v) => {
            node.minCount = v;
            renderOutputs();
          },
        })
      );
      row.appendChild(
        createInputField(t("maxCount"), node.maxCount, {
          type: "number",
          min: 0,
          placeholder: t("maxCountPlaceholder"),
          inputmode: "numeric",
          onInput: (v) => {
            node.maxCount = v;
            renderOutputs();
          },
        })
      );
      body.appendChild(row);
      if (node.anchorMode === "coords") {
        body.appendChild(createCoordRow(node));
      }
    } else if (node.type === "structure_piece_near") {
      const row1 = document.createElement("div");
      row1.className = "cond-row";

      const stField = document.createElement("div");
      stField.className = "field";
      const stId = "pst-" + node._uid;
      const stLbl = document.createElement("label");
      stLbl.setAttribute("for", stId);
      stLbl.textContent = t("parentStructure");
      const stSel = document.createElement("select");
      stSel.id = stId;

      const pieceStructIds = Array.from(cat.piecesByStruct.keys()).sort();
      if (!pieceStructIds.includes(node.structure)) {
        const missingOpt = document.createElement("option");
        missingOpt.value = node.structure;
        missingOpt.textContent = `${displayStructure(node.structure)} (${node.structure})`;
        stSel.appendChild(missingOpt);
      }
      for (const sid of pieceStructIds) {
        const o = document.createElement("option");
        o.value = sid;
        o.textContent = `${displayStructure(sid)} (${sid})`;
        stSel.appendChild(o);
      }
      stSel.value = node.structure;
      stSel.addEventListener("change", () => {
        node.structure = stSel.value;
        const firstPiece = cat.piecesByStruct.get(node.structure)?.[0]?.id;
        node.any_of = firstPiece ? [firstPiece] : [];
        rerenderAll();
      });
      stField.append(stLbl, stSel);
      row1.appendChild(stField);

      row1.appendChild(createAnchorControls(node, true, rerenderAll));
      row1.appendChild(
        createInputField(t("radius"), node.radius, {
          type: "number",
          min: 0,
          max: MAX_RADIUS,
          inputmode: "numeric",
          onInput: (v) => {
            node.radius = v;
            renderOutputs();
          },
        })
      );
      body.appendChild(row1);
      if (node.anchorMode === "coords") {
        body.appendChild(createCoordRow(node));
      }

      const rawPieces = cat.piecesByStruct.get(node.structure) || [];
      const pieceOpts = rawPieces.map((p) => ({
        id: p.id,
        label: displayPiece(node.structure, p.id),
        alt: `${p.zh || ""} ${p.id}`,
        meta: p.k === "g" ? t("pieceGroupBadge") : t("pieceExactBadge"),
      }));
      const validSet = new Set(rawPieces.map((p) => p.id));

      body.appendChild(
        createTagPicker({
          label: t("pickPiecesLabel"),
          placeholder: t("pickPiecesPlaceholder"),
          options: pieceOpts,
          selected: node.any_of,
          validSet,
          formatTag: (pid) => displayPiece(node.structure, pid),
          onChange: (next) => {
            node.any_of = next;
            rerenderAll();
          },
        })
      );

      const row2 = document.createElement("div");
      row2.className = "cond-row cond-row-coords";
      row2.appendChild(
        createInputField(t("minCount"), node.minCount, {
          type: "number",
          min: 0,
          inputmode: "numeric",
          onInput: (v) => {
            node.minCount = v;
            renderOutputs();
          },
        })
      );
      row2.appendChild(
        createInputField(t("maxCount"), node.maxCount, {
          type: "number",
          min: 0,
          placeholder: t("maxCountPlaceholder"),
          inputmode: "numeric",
          onInput: (v) => {
            node.maxCount = v;
            renderOutputs();
          },
        })
      );
      body.appendChild(row2);
    } else if (node.type === "stronghold_eyes") {
      const row = document.createElement("div");
      row.className = "cond-row";

      row.appendChild(createAnchorControls(node, false, rerenderAll));

      const modeField = document.createElement("div");
      modeField.className = "field";
      const mid = "em-" + node._uid;
      const mlbl = document.createElement("label");
      mlbl.setAttribute("for", mid);
      mlbl.textContent = t("eyesMode");
      const msel = document.createElement("select");
      msel.id = mid;
      for (const m of ["range", "exact"]) {
        const o = document.createElement("option");
        o.value = m;
        o.textContent = t("eyesMode_" + m);
        msel.appendChild(o);
      }
      msel.value = node.eyesMode;
      msel.addEventListener("change", () => {
        node.eyesMode = msel.value;
        rerenderAll();
      });
      modeField.append(mlbl, msel);
      row.appendChild(modeField);

      if (node.eyesMode === "exact") {
        row.appendChild(
          createInputField(t("eyesExact"), node.eyes, {
            type: "number",
            min: 0,
            max: 12,
            inputmode: "numeric",
            onInput: (v) => {
              node.eyes = v;
              renderOutputs();
            },
          })
        );
      } else {
        row.appendChild(
          createInputField(t("eyesMin"), node.minEyes, {
            type: "number",
            min: 0,
            max: 12,
            inputmode: "numeric",
            onInput: (v) => {
              node.minEyes = v;
              renderOutputs();
            },
          })
        );
        row.appendChild(
          createInputField(t("eyesMax"), node.maxEyes, {
            type: "number",
            min: 0,
            max: 12,
            inputmode: "numeric",
            onInput: (v) => {
              node.maxEyes = v;
              renderOutputs();
            },
          })
        );
      }

      body.appendChild(row);
      if (node.anchorMode === "coords") {
        body.appendChild(createCoordRow(node));
      }
    } else if (node.type === "all" || node.type === "any") {
      const childrenWrap = document.createElement("div");
      childrenWrap.className = "group-children";
      childrenWrap.setAttribute("data-logic", node.type);

      node.conditions.forEach((child, idx) => {
        childrenWrap.appendChild(renderConditionNode(child, node.conditions, idx, false, null));
      });

      const addRow = document.createElement("div");
      addRow.className = "group-add-bar";
      const sel = document.createElement("select");
      sel.className = "group-add-select";
      sel.setAttribute("aria-label", t("addChildSelect"));
      const placeholderOpt = document.createElement("option");
      placeholderOpt.value = "";
      placeholderOpt.textContent = `+ ${t("addChild")}`;
      sel.appendChild(placeholderOpt);
      for (const ct of CONDITION_TYPES) {
        const o = document.createElement("option");
        o.value = ct;
        o.textContent = t("type_" + ct);
        sel.appendChild(o);
      }
      sel.addEventListener("change", () => {
        if (!sel.value) return;
        node.conditions.push(defaultCondition(sel.value));
        rerenderAll();
      });
      addRow.appendChild(sel);
      childrenWrap.appendChild(addRow);
      body.appendChild(childrenWrap);
    } else if (node.type === "not") {
      const childrenWrap = document.createElement("div");
      childrenWrap.className = "group-children";
      childrenWrap.setAttribute("data-logic", "not");
      childrenWrap.appendChild(
        renderConditionNode(node.condition, null, 0, true, (replacement) => {
          node.condition = replacement;
          rerenderAll();
        })
      );
      body.appendChild(childrenWrap);
    }

    const errSlot = document.createElement("p");
    errSlot.className = "cond-inline-error";
    errSlot.hidden = true;
    body.appendChild(errSlot);

    el.appendChild(body);
    return el;
  }

  function renderConditions() {
    elConditionsList.innerHTML = "";

    if (state.activeTemplateId) {
      const tpl = DATA.templates.find((x) => x.id === state.activeTemplateId);
      if (tpl) {
        elActiveTemplate.hidden = false;
        elActiveTemplate.textContent = t("fromTemplate", { name: state.lang === "zh" ? tpl.zh : tpl.en });
      } else {
        elActiveTemplate.hidden = true;
      }
    } else {
      elActiveTemplate.hidden = true;
    }

    if (state.conditions.length === 0) {
      const empty = document.createElement("div");
      empty.className = "empty-state";
      const p = document.createElement("p");
      p.textContent = t("emptyConditions");
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "btn btn-secondary";
      btn.textContent = t("openTemplatesCta");
      btn.addEventListener("click", openTemplatesDialog);
      empty.append(p, btn);
      elConditionsList.appendChild(empty);
      return;
    }

    state.conditions.forEach((node, idx) => {
      elConditionsList.appendChild(renderConditionNode(node, state.conditions, idx, false, null));
    });
  }

  function renderAll() {
    applyStaticI18n();
    populateVersions();
    renderConditions();
    renderOutputs();
  }

  // Template Dialog
  const elTemplatesDialog = document.getElementById("templates-dialog");
  const elTemplateSearch = document.getElementById("template-search");
  const elTemplateCategories = document.getElementById("template-categories");
  const elTemplateList = document.getElementById("template-list");

  function renderTemplateDialog() {
    elTemplateCategories.innerHTML = "";
    for (const cat of TEMPLATE_CATEGORIES) {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "pill-btn";
      btn.setAttribute("aria-pressed", String(state.activeTemplateCategory === cat));
      btn.textContent = t("cat_" + cat);
      btn.addEventListener("click", () => {
        state.activeTemplateCategory = cat;
        renderTemplateDialog();
      });
      elTemplateCategories.appendChild(btn);
    }

    const q = state.templateQuery.trim().toLowerCase();
    const matches = DATA.templates.filter((tpl) => {
      if (state.activeTemplateCategory !== "all" && tpl.cat !== state.activeTemplateCategory) {
        return false;
      }
      if (!q) return true;
      const hay = `${tpl.id} ${tpl.zh} ${tpl.en} ${tpl.desc_zh} ${tpl.desc_en} ${tpl.config.version || ""}`.toLowerCase();
      return hay.includes(q);
    });

    elTemplateList.innerHTML = "";
    if (matches.length === 0) {
      const p = document.createElement("p");
      p.className = "picker-empty";
      p.textContent = t("noTemplatesFound");
      elTemplateList.appendChild(p);
      return;
    }

    for (const tpl of matches) {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "template-item";

      const left = document.createElement("div");
      const name = document.createElement("div");
      name.className = "template-name";
      name.textContent = state.lang === "zh" ? tpl.zh : tpl.en;
      const desc = document.createElement("div");
      desc.className = "template-desc";
      desc.textContent = state.lang === "zh" ? tpl.desc_zh : tpl.desc_en;
      left.append(name, desc);

      const right = document.createElement("div");
      right.className = "template-meta";
      const verSpan = document.createElement("span");
      verSpan.textContent = tpl.config.version || DEFAULT_VERSION;
      const cntSpan = document.createElement("span");
      cntSpan.textContent = t("condCountUnit", { n: (tpl.config.conditions || []).length });
      right.append(verSpan, cntSpan);

      btn.append(left, right);
      btn.addEventListener("click", () => {
        loadConfigObject(tpl.config, tpl.id);
        elTemplatesDialog.close();
        showToast(t("templateLoaded", { name: state.lang === "zh" ? tpl.zh : tpl.en }));
      });
      elTemplateList.appendChild(btn);
    }
  }

  function openTemplatesDialog() {
    renderTemplateDialog();
    elTemplatesDialog.showModal();
    elTemplateSearch.focus();
  }

  // Import Dialog
  const elImportDialog = document.getElementById("import-dialog");
  const elImportTextarea = document.getElementById("import-textarea");
  const elImportFile = document.getElementById("import-file-input");
  const elImportError = document.getElementById("import-error");

  function openImportDialog() {
    elImportError.hidden = true;
    elImportFile.value = "";
    elImportTextarea.value = "";
    elImportDialog.showModal();
    elImportTextarea.focus();
  }

  // Theme Toggle (2-state override reverting cleanly to system preference)
  const themeMeta = document.querySelector('meta[name="color-scheme"]');
  const themeBtn = document.getElementById("theme-toggle-btn");

  function getSystemScheme() {
    return window.matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light";
  }

  function getStoredScheme() {
    try {
      const v = localStorage.getItem("mcseed-color-scheme");
      return v === "light" || v === "dark" ? v : null;
    } catch (_) {
      return null;
    }
  }

  function getEffectiveScheme() {
    return getStoredScheme() || getSystemScheme();
  }

  function updateThemeButtonLabel() {
    const eff = getEffectiveScheme();
    themeBtn.setAttribute("aria-label", eff === "dark" ? t("themeToLight") : t("themeToDark"));
  }

  function toggleTheme() {
    const target = getEffectiveScheme() === "dark" ? "light" : "dark";
    const sys = getSystemScheme();
    try {
      if (target === sys) {
        localStorage.removeItem("mcseed-color-scheme");
        themeMeta.content = "light dark";
      } else {
        localStorage.setItem("mcseed-color-scheme", target);
        themeMeta.content = target;
      }
    } catch (_) {
      themeMeta.content = target;
    }
    updateThemeButtonLabel();
  }

  // Dialog closedby="any" fallback for browsers without native closedBy
  function setupDialogFallbacks() {
    for (const dlg of document.querySelectorAll("dialog")) {
      dlg.addEventListener("close", () => {
        dlg.returnValue = "";
      });
    }
    if (!("closedBy" in HTMLDialogElement.prototype)) {
      const outside = (e, dialog) => {
        const r = dialog.getBoundingClientRect();
        return e.clientX < r.left || e.clientX > r.right || e.clientY < r.top || e.clientY > r.bottom;
      };
      for (const dialog of document.querySelectorAll('dialog[closedby="any"]')) {
        let pressedOutside = false;
        dialog.addEventListener("pointerdown", (e) => {
          pressedOutside = outside(e, dialog);
        });
        dialog.addEventListener("pointerup", (e) => {
          if (pressedOutside && outside(e, dialog)) dialog.close();
        });
      }
    }
  }

  function wireEvents() {
    // Language toggle
    document.querySelectorAll("[data-lang]").forEach((btn) => {
      btn.addEventListener("click", () => {
        const lang = btn.getAttribute("data-lang");
        if (lang !== "zh" && lang !== "en") return;
        state.lang = lang;
        try {
          localStorage.setItem("mcseed-lang", lang);
        } catch (_) {}
        renderAll();
      });
    });

    // Theme toggle & cross-tab storage sync
    themeBtn.addEventListener("click", toggleTheme);
    window.addEventListener("storage", (e) => {
      if (e.key === "mcseed-color-scheme") {
        themeMeta.content = e.newValue === "light" || e.newValue === "dark" ? e.newValue : "light dark";
        updateThemeButtonLabel();
      }
    });

    // Version selector
    elVersionSelect.addEventListener("change", () => {
      state.version = elVersionSelect.value;
      updateVersionHint();
      renderConditions();
      renderOutputs();
    });

    // Search mode radios
    document.querySelectorAll('input[name="search_mode"]').forEach((radio) => {
      radio.addEventListener("change", () => {
        if (!radio.checked) return;
        state.search.mode = radio.value;
        elModeRandom.hidden = state.search.mode !== "random";
        elModeSeq.hidden = state.search.mode !== "sequential";
        renderOutputs();
      });
    });

    // Search text/number fields
    const bindSearchInput = (id, key) => {
      const el = document.getElementById(id);
      el.addEventListener("input", () => {
        state.search[key] = el.value;
        renderOutputs();
      });
    };
    bindSearchInput("search-results", "results");
    bindSearchInput("search-random-seed", "random_seed");
    bindSearchInput("search-max-attempts", "max_attempts");
    bindSearchInput("search-start", "start");
    bindSearchInput("search-end", "end");
    bindSearchInput("search-threads", "threads");
    bindSearchInput("search-batch-size", "batch_size");
    bindSearchInput("search-gpu-device", "gpu_device");
    bindSearchInput("search-gpu-mem", "gpu_memory_limit_mb");
    bindSearchInput("search-warmup-seeds", "warmup_seeds");

    document.getElementById("search-accelerator").addEventListener("change", (e) => {
      state.search.accelerator = e.target.value;
      const gpuDev = document.getElementById("search-gpu-device");
      gpuDev.disabled = state.search.accelerator === "cpu";
      if (state.search.accelerator === "cpu") {
        state.search.gpu_device = "";
        gpuDev.value = "";
      }
      renderOutputs();
    });

    document.getElementById("search-warmup").addEventListener("change", (e) => {
      state.search.warmup = e.target.checked;
      renderOutputs();
    });

    document.getElementById("search-auto-tune").addEventListener("change", (e) => {
      state.search.auto_tune = e.target.checked;
      renderOutputs();
    });

    document.getElementById("gen-random-seed-btn").addEventListener("click", () => {
      const buf = new Uint32Array(2);
      crypto.getRandomValues(buf);
      const val = (BigInt(buf[0]) << 32n) | BigInt(buf[1]);
      state.search.random_seed = val.toString();
      document.getElementById("search-random-seed").value = state.search.random_seed;
      renderOutputs();
    });

    // Add condition toolbar
    document.querySelectorAll("[data-add-type]").forEach((btn) => {
      btn.addEventListener("click", () => {
        const type = btn.getAttribute("data-add-type");
        state.conditions.push(defaultCondition(type));
        renderConditions();
        renderOutputs();
      });
    });

    // Clear all conditions
    document.getElementById("reset-blank-btn").addEventListener("click", () => {
      state.conditions = [];
      state.activeTemplateId = null;
      renderConditions();
      renderOutputs();
      showToast(t("clearedOk"));
    });

    // Tabs (JSON / CLI)
    const tabJson = document.getElementById("tab-json");
    const tabCli = document.getElementById("tab-cli");
    const panelJson = document.getElementById("panel-json");
    const panelCli = document.getElementById("panel-cli");

    const setTab = (tab) => {
      state.activeTab = tab;
      tabJson.setAttribute("aria-selected", String(tab === "json"));
      tabCli.setAttribute("aria-selected", String(tab === "cli"));
      panelJson.hidden = tab !== "json";
      panelCli.hidden = tab !== "cli";
    };
    tabJson.addEventListener("click", () => setTab("json"));
    tabCli.addEventListener("click", () => setTab("cli"));

    // Copy & download buttons
    document.getElementById("copy-json-btn").addEventListener("click", () => {
      copyText(elJsonOutput.textContent);
    });
    document.getElementById("download-json-btn").addEventListener("click", () => {
      const filename = `mcseed-${state.version.replaceAll(".", "_")}.json`;
      const blob = new Blob([elJsonOutput.textContent + "\n"], { type: "application/json;charset=utf-8" });
      const url = URL.createObjectURL(blob);
      const a = document.createElement("a");
      a.href = url;
      a.download = filename;
      document.body.appendChild(a);
      a.click();
      a.remove();
      URL.revokeObjectURL(url);
      showToast(t("downloaded", { file: filename }));
    });
    document.getElementById("copy-cli-config-btn").addEventListener("click", () => {
      copyText(elCliConfigOutput.textContent);
    });
    document.getElementById("copy-cli-direct-btn").addEventListener("click", () => {
      if (elCliDirectOutput.textContent) copyText(elCliDirectOutput.textContent);
    });
    document.getElementById("copy-cli-check-btn").addEventListener("click", () => {
      copyText(elCliCheckOutput.textContent);
    });
    elCheckSeedInput.addEventListener("input", () => {
      state.checkSeed = elCheckSeedInput.value;
      renderOutputs();
    });

    // Dialog open & close buttons
    document.getElementById("open-templates-btn").addEventListener("click", openTemplatesDialog);
    document.getElementById("open-import-btn").addEventListener("click", openImportDialog);
    document.querySelectorAll("[data-close-dialog]").forEach((btn) => {
      btn.addEventListener("click", () => {
        const dlg = document.getElementById(btn.getAttribute("data-close-dialog"));
        if (dlg) dlg.close();
      });
    });

    elTemplateSearch.addEventListener("input", () => {
      state.templateQuery = elTemplateSearch.value;
      renderTemplateDialog();
    });

    elImportFile.addEventListener("change", () => {
      const file = elImportFile.files && elImportFile.files[0];
      if (!file) return;
      const reader = new FileReader();
      reader.onload = () => {
        elImportTextarea.value = String(reader.result || "");
        elImportError.hidden = true;
      };
      reader.readAsText(file);
    });

    document.getElementById("confirm-import-btn").addEventListener("click", () => {
      try {
        const parsed = parseJsonPreservingBigInts(elImportTextarea.value);
        loadConfigObject(parsed, null);
        elImportDialog.close();
        showToast(t("importedOk"));
      } catch (err) {
        elImportError.textContent = t("errInvalidJson", { msg: err.message || String(err) });
        elImportError.hidden = false;
      }
    });

    setupDialogFallbacks();
  }

  // Initialize with the default 26.4.1 cross-dimension speedrun preset
  wireEvents();
  const initialTpl =
    DATA.templates.find((x) => x.id === "cross_dim_26_4_1_speedrun") || DATA.templates[0];
  if (initialTpl) {
    loadConfigObject(initialTpl.config, initialTpl.id);
  } else {
    renderAll();
  }
})();
