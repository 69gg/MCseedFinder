use std::path::PathBuf;

use clap::{Args, Command as ClapCommand, CommandFactory, Parser, Subcommand, ValueEnum};

use crate::accelerator::AcceleratorKind;
use crate::i18n::Language;

#[derive(Debug, Parser)]
#[command(
    name = "mcseed-finder",
    version,
    about = "Minecraft Java seed finder",
    long_about = "Search Minecraft Java seeds by spawn biome, nearby biomes, Overworld/Nether/End structures, and structure pieces."
)]
pub struct Cli {
    /// Output language (`en` or `zh`, overrides `MCSEED_LANG`)
    #[arg(long, global = true, value_enum, value_name = "LANG")]
    pub lang: Option<Language>,

    #[arg(long, global = true, value_name = "VERSION")]
    pub mc_version: Option<String>,

    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Search seeds sequentially or in random order
    Find(FindArgs),
    /// Check a single seed and report every condition
    Check(CheckArgs),
    /// List supported versions, biomes, structures, or structure pieces
    List(ListArgs),
}

#[derive(Debug, Args)]
pub struct FindArgs {
    #[command(flatten)]
    pub filters: FilterArgs,

    /// Starting seed (inclusive)
    #[arg(long, allow_hyphen_values = true)]
    pub start: Option<i128>,

    /// Ending seed (exclusive); set to 9223372036854775808 to include i64::MAX
    #[arg(long, allow_hyphen_values = true)]
    pub end: Option<i128>,

    /// Search the full 64-bit seed space in non-repeating random order until enough matches are found
    #[arg(long)]
    pub random: bool,

    /// Reproducible key for random order; generated and printed to stderr when omitted
    #[arg(long, value_name = "U64")]
    pub random_seed: Option<u64>,

    /// Maximum number of seeds to inspect in random mode; scans up to 2^64 when omitted
    #[arg(long, value_name = "N")]
    pub max_attempts: Option<u128>,

    /// Target number of matching seeds to output
    #[arg(short = 'n', long = "count")]
    pub results: Option<usize>,

    /// Number of parallel worker threads; defaults to available logical CPUs
    #[arg(short, long)]
    pub threads: Option<usize>,

    /// Number of seeds dispatched per batch in traversal order
    #[arg(long)]
    pub batch_size: Option<usize>,

    /// Search backend: auto, cpu, cuda, or rocm (`hip` is an alias for `rocm`)
    #[arg(
        long,
        value_enum,
        long_help = "Search backend: auto, cpu, cuda, or rocm (`hip` is an alias for `rocm`).\n  auto: use a compiled, runtime-available GPU when safe, otherwise fall back to CPU\n  cpu:  use multithreaded CPU only\n  cuda: NVIDIA CUDA (requires `--features cuda`)\n  rocm: AMD ROCm/HIP (requires `--features rocm`)"
    )]
    pub accelerator: Option<AcceleratorKind>,

    /// CUDA/ROCm device index; defaults to device 0
    #[arg(long, value_name = "INDEX")]
    pub gpu_device: Option<u32>,

    /// Limit total GPU plan, batch and cache allocations in MiB (default: available memory)
    #[arg(long, value_name = "MB")]
    pub gpu_memory_limit_mb: Option<std::num::NonZeroU32>,

    /// Warm up and measure threads, batch size and GPU memory before searching (on by default; pass --auto-tune=false to disable)
    #[arg(long, num_args = 0..=1, require_equals = true, default_missing_value = "true")]
    pub auto_tune: Option<bool>,

    /// Warm up on a separate seed window before searching (off by default)
    #[arg(long, num_args = 0..=1, require_equals = true, default_missing_value = "true")]
    pub warmup: Option<bool>,

    /// Set the warmup window size and enable warmup
    #[arg(long, value_name = "N")]
    pub warmup_seeds: Option<std::num::NonZeroU32>,

    // Measurement-only entry point for scripts/autotune.py.
    #[arg(long, hide = true)]
    pub probe_ms: Option<std::num::NonZeroU32>,

    /// Output format
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    pub format: OutputFormat,

    /// Print search progress and speed to stderr
    #[arg(long)]
    pub progress: bool,
}

#[derive(Debug, Args)]
pub struct CheckArgs {
    /// Signed 64-bit Minecraft seed
    #[arg(allow_hyphen_values = true)]
    pub seed: i64,

    #[command(flatten)]
    pub filters: FilterArgs,

    /// Output format
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    pub format: OutputFormat,
}

#[derive(Debug, Clone, Args)]
pub struct FilterArgs {
    /// JSON config file; CLI conditions are appended to file conditions
    #[arg(short, long, value_name = "FILE")]
    pub config: Option<PathBuf>,

    /// Allowed spawn biomes, comma-separated for any-of; repeatable
    #[arg(long, value_name = "BIOME[,BIOME]")]
    pub spawn_biome: Vec<String>,

    /// DIMENSION:BIOME[,BIOME]:RADIUS[:Y|Y_MIN..Y_MAX]; End uses the first gateway exit when available, otherwise origin
    #[arg(long, value_name = "SPEC")]
    pub biome_near: Vec<String>,

    /// STRUCTURE[,STRUCTURE]:RADIUS; End uses the first gateway exit when available, otherwise origin, repeatable
    #[arg(long, value_name = "SPEC")]
    pub structure_near: Vec<String>,

    /// STRUCTURE:PIECE[,PIECE]:RADIUS; End uses the first gateway exit when available, otherwise origin, repeatable
    #[arg(long, alias = "substructure-near", value_name = "SPEC")]
    pub piece_near: Vec<String>,

    /// Preset Eye of Ender count in the nearest stronghold portal, e.g. 3 or 3..12; repeatable
    #[arg(long, alias = "end-portal-eyes", value_name = "EYES|MIN..MAX")]
    pub stronghold_eyes: Vec<String>,
}

#[derive(Debug, Args)]
pub struct ListArgs {
    #[arg(value_enum)]
    pub kind: ListKind,

    /// Output JSON
    #[arg(long)]
    pub json: bool,

    /// Filter pieces by parent structure; only valid for `pieces`
    #[arg(long, value_name = "STRUCTURE")]
    pub structure: Option<String>,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum ListKind {
    Versions,
    Biomes,
    Structures,
    Pieces,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum OutputFormat {
    Text,
    Jsonl,
}

pub fn localized_command(language: Language) -> ClapCommand {
    let command = Cli::command().mut_arg("mc_version", |arg| {
        arg.help(crate::i18n::version_help(
            language,
            crate::native::Version::default().name,
        ))
    });
    match language {
        Language::En => command,
        Language::Zh => localize_zh(command),
    }
}

fn localize_zh(command: ClapCommand) -> ClapCommand {
    command
        .about("Minecraft Java 种子筛选器")
        .long_about(
            "按出生生物群系、指定半径内的生物群系、主世界/下界/末地结构及结构内部部件搜索 Minecraft Java 种子。",
        )
        .mut_arg("lang", |arg| {
            arg.help("输出语言（`en` 或 `zh`，优先级高于 `MCSEED_LANG`）")
        })
        .mut_subcommand("find", |sub| {
            localize_filter_args(
                sub.about("按顺序或随机顺序查找匹配项")
                    .mut_arg("start", |arg| arg.help("起始种子（包含）"))
                    .mut_arg("end", |arg| {
                        arg.help("结束种子（不包含）；可设为 9223372036854775808 以包含 i64::MAX")
                    })
                    .mut_arg("random", |arg| {
                        arg.help("在完整 64 位种子空间中以无重复随机顺序查找，默认持续到找满")
                    })
                    .mut_arg("random_seed", |arg| {
                        arg.help("随机顺序的可复现键；省略时自动生成并输出到 stderr")
                    })
                    .mut_arg("max_attempts", |arg| {
                        arg.help("随机模式最多检查多少个种子；省略时可遍历完整 64 位空间")
                    })
                    .mut_arg("results", |arg| arg.help("目标输出多少个匹配种子"))
                    .mut_arg("threads", |arg| {
                        arg.help("并行工作线程数；默认使用系统报告的可用逻辑 CPU 数")
                    })
                    .mut_arg("batch_size", |arg| {
                        arg.help("每批按当前遍历顺序派发的种子数量")
                    })
                    .mut_arg("accelerator", |arg| {
                        arg.help("搜索后端：auto、cpu、cuda 或 rocm（hip 是 rocm 的别名）")
                            .long_help(
                                "搜索后端：auto、cpu、cuda 或 rocm（hip 是 rocm 的别名）。\n  auto：使用构建时包含且运行时可用的 GPU，否则安全回退 CPU\n  cpu：仅使用多线程 CPU\n  cuda：NVIDIA CUDA（构建时需要 `--features cuda`）\n  rocm：AMD ROCm/HIP（构建时需要 `--features rocm`）",
                            )
                    })
                    .mut_arg("gpu_device", |arg| {
                        arg.help("CUDA/ROCm 设备索引；默认使用设备 0")
                    })
                    .mut_arg("gpu_memory_limit_mb", |arg| arg.help("限制 GPU 筛选表、批缓冲和缓存的显存总量（MiB），默认使用可用显存"))
                    .mut_arg("auto_tune", |arg| arg.help("先预热，再实测选择线程数、批大小和显存预算，默认开启（可用 --auto-tune=false 关闭）"))
                    .mut_arg("warmup", |arg| arg.help("搜索前用独立种子窗口预热，默认关闭"))
                    .mut_arg("warmup_seeds", |arg| arg.help("设置预热种子数并启用预热"))
                    .mut_arg("format", |arg| arg.help("输出格式"))
                    .mut_arg("progress", |arg| arg.help("在 stderr 显示搜索速度")),
            )
        })
        .mut_subcommand("check", |sub| {
            localize_filter_args(
                sub.about("检查一个种子并输出每个条件的结果")
                    .mut_arg("seed", |arg| arg.help("Minecraft 有符号 64 位种子"))
                    .mut_arg("format", |arg| arg.help("输出格式")),
            )
        })
        .mut_subcommand("list", |sub| {
            sub.about("列出可用的版本、生物群系、结构或子部件名称")
                .mut_arg("json", |arg| arg.help("输出 JSON"))
                .mut_arg("structure", |arg| {
                    arg.help("仅列出指定父结构的子结构；只用于 pieces")
                })
        })
}

fn localize_filter_args(command: ClapCommand) -> ClapCommand {
    command
        .mut_arg("config", |arg| {
            arg.help("JSON 配置文件；命令行条件会追加到文件条件中")
        })
        .mut_arg("spawn_biome", |arg| {
            arg.help("允许的出生生物群系，逗号表示“任一”；可重复")
        })
        .mut_arg("biome_near", |arg| {
            arg.help("DIMENSION:BIOME[,BIOME]:RADIUS[:Y|Y_MIN..Y_MAX]；末地默认使用首个折跃门外岛出口，无折跃门时使用原点")
        })
        .mut_arg("structure_near", |arg| {
            arg.help("STRUCTURE[,STRUCTURE]:RADIUS；末地默认使用首个折跃门外岛出口，无折跃门时使用原点，可重复")
        })
        .mut_arg("piece_near", |arg| {
            arg.help("STRUCTURE:PIECE[,PIECE]:RADIUS；末地默认使用首个折跃门外岛出口，无折跃门时使用原点，可重复")
        })
        .mut_arg("stronghold_eyes", |arg| {
            arg.help("最近要塞传送门的已有眼数；例如 3 或 3..12，可重复")
        })
}

#[cfg(test)]
mod tests {
    use clap::FromArgMatches;

    use super::{Cli, Command, localized_command};
    use crate::accelerator::AcceleratorKind;
    use crate::i18n::Language;

    #[test]
    fn hip_cli_alias_selects_the_rocm_backend() {
        let matches = localized_command(Language::En)
            .try_get_matches_from(["mcseed-finder", "find", "--accelerator", "hip"])
            .expect("hip should be a valid ROCm CLI alias");
        let cli = Cli::from_arg_matches(&matches).expect("CLI matches should convert");
        let Command::Find(arguments) = cli.command else {
            panic!("expected find subcommand");
        };
        assert_eq!(arguments.accelerator, Some(AcceleratorKind::Rocm));
    }

    #[test]
    fn global_lang_flag_parses_before_or_after_subcommand() {
        for args in [
            ["mcseed-finder", "--lang", "zh", "list", "biomes"],
            ["mcseed-finder", "list", "biomes", "--lang", "zh"],
        ] {
            let matches = localized_command(Language::Zh)
                .try_get_matches_from(args)
                .expect("--lang should parse globally");
            let cli = Cli::from_arg_matches(&matches).expect("CLI matches should convert");
            assert_eq!(cli.lang, Some(Language::Zh));
        }
    }

    #[test]
    fn localized_help_renders_english_by_default_and_chinese_when_requested() {
        let en_short = localized_command(Language::En).render_help().to_string();
        let en_long = localized_command(Language::En)
            .render_long_help()
            .to_string();
        assert!(en_short.contains("Minecraft Java seed finder"));
        assert!(en_long.contains("Search Minecraft Java seeds by spawn biome"));
        assert!(!en_long.contains("种子筛选器"));

        let zh_short = localized_command(Language::Zh).render_help().to_string();
        let zh_long = localized_command(Language::Zh)
            .render_long_help()
            .to_string();
        assert!(zh_short.contains("Minecraft Java 种子筛选器"));
        assert!(zh_long.contains("按出生生物群系"));
    }
}
