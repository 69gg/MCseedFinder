use std::env;
use std::ffi::OsStr;
use std::sync::atomic::{AtomicU8, Ordering};

use anyhow::{Result, bail};
use clap::ValueEnum;

const LANG_EN: u8 = 0;
const LANG_ZH: u8 = 1;

static CURRENT_LANGUAGE: AtomicU8 = AtomicU8::new(LANG_EN);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, ValueEnum)]
pub enum Language {
    /// English (default)
    #[default]
    En,
    /// Simplified Chinese
    Zh,
}

pub fn set_language(language: Language) {
    let raw = match language {
        Language::En => LANG_EN,
        Language::Zh => LANG_ZH,
    };
    CURRENT_LANGUAGE.store(raw, Ordering::Relaxed);
}

pub fn current_language() -> Language {
    match CURRENT_LANGUAGE.load(Ordering::Relaxed) {
        LANG_ZH => Language::Zh,
        _ => Language::En,
    }
}

pub fn is_zh() -> bool {
    current_language() == Language::Zh
}

pub fn tr<'a>(en: &'a str, zh: &'a str) -> &'a str {
    if is_zh() { zh } else { en }
}

pub fn version_help(language: Language, default: &str) -> String {
    match language {
        Language::En => format!(
            "Minecraft Java version (default {default}). Overrides JSON version. See `list versions`"
        ),
        Language::Zh => format!(
            "Minecraft Java 版本，默认 {default}，优先于 JSON 的 version 字段。运行 `list versions` 查看可用版本"
        ),
    }
}

pub fn parse_language_str(value: &str) -> Option<Language> {
    let normalized = value.trim().to_ascii_lowercase();
    if normalized == "en"
        || normalized == "english"
        || normalized.starts_with("en-")
        || normalized.starts_with("en_")
    {
        Some(Language::En)
    } else if normalized == "zh"
        || normalized == "chinese"
        || normalized.starts_with("zh-")
        || normalized.starts_with("zh_")
    {
        Some(Language::Zh)
    } else {
        None
    }
}

pub fn detect_initial_language() -> Language {
    if let Some(cli_lang) = scan_cli_lang(env::args_os()) {
        return cli_lang;
    }
    if let Ok(env_value) = env::var("MCSEED_LANG")
        && let Some(lang) = parse_language_str(&env_value)
    {
        return lang;
    }
    Language::En
}

pub fn resolve_runtime_language(cli_lang: Option<Language>) -> Result<Language> {
    if let Some(lang) = cli_lang {
        return Ok(lang);
    }
    match env::var("MCSEED_LANG") {
        Ok(value) if !value.trim().is_empty() => parse_language_str(&value).ok_or_else(|| {
            anyhow::anyhow!("invalid MCSEED_LANG value {value:?}; expected `en` or `zh`")
        }),
        Ok(_) | Err(env::VarError::NotPresent) => Ok(Language::En),
        Err(env::VarError::NotUnicode(_)) => {
            bail!("MCSEED_LANG contains non-Unicode characters; expected `en` or `zh`")
        }
    }
}

pub fn scan_cli_lang<I, S>(args: I) -> Option<Language>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let mut detected = None;
    let mut iter = args.into_iter().skip(1);
    while let Some(arg) = iter.next() {
        let Some(text) = arg.as_ref().to_str() else {
            continue;
        };
        if text == "--" {
            break;
        }
        if text == "--lang" {
            if let Some(value) = iter.next()
                && let Some(value_str) = value.as_ref().to_str()
                && let Some(lang) = parse_language_str(value_str)
            {
                detected = Some(lang);
            }
        } else if let Some(value_str) = text.strip_prefix("--lang=")
            && let Some(lang) = parse_language_str(value_str)
        {
            detected = Some(lang);
        }
    }
    detected
}

#[cfg_attr(not(any(feature = "cuda", feature = "rocm")), allow(dead_code))]
pub fn tr_gpu_backend_message(message: &str) -> String {
    if !is_zh() {
        return message.to_owned();
    }
    const EXACT_MAP: &[(&str, &str)] = &[
        (
            "GPU backend did not provide error details",
            "GPU 后端未提供错误详情",
        ),
        (
            "GPU spawn configuration is invalid or unsupported",
            "GPU 出生点配置无效或不受支持",
        ),
        (
            "GPU spawn search offset configuration is invalid",
            "GPU 出生点搜索偏移配置无效",
        ),
        (
            "GPU prefilter plan cannot be empty",
            "GPU 预筛选计划不能为空",
        ),
        ("failed to allocate GPU context", "无法分配 GPU 上下文"),
        (
            "GPU memory budget too small for filter plan",
            "GPU 显存预算不足以加载筛选条件",
        ),
        ("GPU batch exceeds memory budget", "GPU 批次超出显存预算"),
        ("GPU candidate batch size overflow", "GPU 候选批大小溢出"),
        (
            "GPU batch candidate count is too large",
            "单批 GPU 候选数过大",
        ),
        (
            "GPU spawn estimation is not enabled for this context",
            "当前 GPU 上下文未启用出生点估算",
        ),
        (
            "GPU spawn batch candidate count is too large",
            "单批 GPU 出生点候选数过大",
        ),
    ];
    for &(en, zh) in EXACT_MAP {
        if message == en {
            return zh.to_owned();
        }
    }
    const PREFIX_MAP: &[(&str, &str)] = &[
        ("query GPU device count", "读取 GPU 设备数量"),
        ("query GPU device properties", "读取 GPU 设备属性"),
        ("allocate GPU spawn configuration", "分配 GPU 出生点配置"),
        (
            "allocate GPU outer spawn offsets",
            "分配 GPU 出生点外层偏移",
        ),
        (
            "allocate GPU inner spawn offsets",
            "分配 GPU 出生点内层偏移",
        ),
        ("upload GPU spawn configuration", "上传 GPU 出生点配置"),
        ("upload GPU outer spawn offsets", "上传 GPU 出生点外层偏移"),
        ("upload GPU inner spawn offsets", "上传 GPU 出生点内层偏移"),
        ("select GPU device", "选择 GPU 设备"),
        ("create GPU stream", "创建 GPU stream"),
        ("allocate GPU structure configs", "分配 GPU 结构配置"),
        ("upload GPU structure configs", "上传 GPU 结构配置"),
        ("allocate GPU predicates", "分配 GPU 条件配置"),
        ("allocate GPU biome predicates", "分配 GPU 生物群系条件配置"),
        ("upload GPU biome predicates", "上传 GPU 生物群系条件配置"),
        (
            "launch GPU biome filter kernel",
            "启动 GPU 生物群系预筛内核",
        ),
        ("upload GPU predicates", "上传 GPU 条件配置"),
        ("allocate GPU pair predicates", "分配 GPU 共址条件配置"),
        ("upload GPU pair predicates", "上传 GPU 共址条件配置"),
        ("synchronize GPU condition setup", "同步 GPU 条件配置"),
        ("allocate GPU candidate buffer", "分配 GPU 候选缓冲区"),
        ("allocate GPU result buffer", "分配 GPU 结果缓冲区"),
        (
            "allocate GPU spawn state index buffer",
            "分配 GPU 出生点状态索引缓冲区",
        ),
        ("upload GPU candidate seeds", "上传 GPU 候选种子"),
        ("launch GPU prefilter kernel", "启动 GPU 预筛选内核"),
        ("download GPU prefilter results", "下载 GPU 预筛选结果"),
        ("synchronize GPU prefilter", "同步 GPU 预筛选"),
        (
            "upload GPU spawn candidate seeds",
            "上传 GPU 出生点候选种子",
        ),
        ("upload GPU spawn state indices", "上传 GPU 出生点状态索引"),
        (
            "launch GPU spawn estimation kernel",
            "启动 GPU 出生点估算内核",
        ),
        (
            "download GPU spawn estimation results",
            "下载 GPU 出生点估算结果",
        ),
        ("synchronize GPU spawn estimation", "同步 GPU 出生点估算"),
    ];
    for &(en_prefix, zh_prefix) in PREFIX_MAP {
        if let Some(rest) = message.strip_prefix(en_prefix) {
            return format!("{zh_prefix}{rest}");
        }
    }
    message.to_owned()
}

#[cfg(test)]
mod tests {
    use super::{Language, parse_language_str, scan_cli_lang};

    #[test]
    fn parses_supported_language_values() {
        assert_eq!(parse_language_str("en"), Some(Language::En));
        assert_eq!(parse_language_str("en-US"), Some(Language::En));
        assert_eq!(parse_language_str("zh"), Some(Language::Zh));
        assert_eq!(parse_language_str("zh_CN"), Some(Language::Zh));
        assert_eq!(parse_language_str("zh-Hans"), Some(Language::Zh));
        assert_eq!(parse_language_str("fr"), None);
        assert_eq!(parse_language_str(""), None);
    }

    #[test]
    fn scans_global_lang_flag_variants() {
        assert_eq!(
            scan_cli_lang(["mcseed-finder", "--lang", "zh", "--help"]),
            Some(Language::Zh)
        );
        assert_eq!(
            scan_cli_lang(["mcseed-finder", "find", "--lang=zh", "--help"]),
            Some(Language::Zh)
        );
        assert_eq!(
            scan_cli_lang(["mcseed-finder", "--lang", "zh", "--lang", "en"]),
            Some(Language::En)
        );
        assert_eq!(scan_cli_lang(["mcseed-finder", "--help"]), None);
    }
}
