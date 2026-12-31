#![allow(clippy::needless_return)]

use clap::{Parser as ClapParser, Subcommand, ValueEnum};
use puc::calc::{self, ExplodeKind, SceneArg, Wave};
use puc::parser;
use puc::seml;
use std::path::PathBuf;
use std::process::ExitCode;

#[derive(ClapParser)]
#[command(name = "puc", version, about = "植物大战僵尸终极计算器")]
struct Cli {
    /// 输出语言（覆盖 PUC_LANG 环境变量；默认：zh）
    #[arg(long, global = true, value_parser = ["zh", "en"])]
    lang: Option<String>,
    #[command(subcommand)]
    command: Command,
}

/// Resolve the output locale: `--lang` flag > `PUC_LANG` env > default "zh".
/// Only `zh`/`en` are recognized; anything else falls back to the default.
fn resolve_locale(flag: Option<&str>) -> &'static str {
    let pick = |s: &str| match s {
        "en" => Some("en"),
        "zh" => Some("zh"),
        _ => None,
    };
    flag.and_then(pick)
        .or_else(|| std::env::var("PUC_LANG").ok().as_deref().and_then(pick))
        .unwrap_or("zh")
}

#[derive(Clone, Copy, ValueEnum)]
enum DocTopic {
    Conventions,
    Seml,
    Intercept,
    InterceptAssumptions,
}

#[derive(Subcommand)]
enum Command {
    /// 运行拦截指令（分号分隔可串联）
    Intercept {
        /// 指令字符串，例如 "pe; wave 1 400 800; delay 8.8"
        command: String,
    },
    /// 落点计算器：给定爆炸生效时机，对每种僵尸类型计算收上行/收本行/收下行的落点列范围
    Coord {
        /// 爆炸生效时机 (cs)。核武为生效时刻（种植阶段，看到上一刻末的僵尸位置，与 intercept 一致），须 ≥ 1
        time: i32,
        #[arg(long, value_enum, default_value_t = Wave::Normal)]
        wave: Wave,
        #[arg(long, value_enum, default_value_t = ExplodeKind::Cob)]
        kind: ExplodeKind,
        #[arg(long, value_enum, default_value_t = SceneArg::Pe)]
        scene: SceneArg,
        /// 屋顶炮尾列 (1..=8)，--scene re 时必填
        #[arg(long)]
        roof_tail: Option<i32>,
        /// 覆盖僵尸 x 范围："x" 或 "min,max"
        #[arg(long)]
        x: Option<String>,
        /// 筛选指定僵尸键，逗号分隔
        #[arg(long)]
        zombies: Option<String>,
        /// 冰生效时机，逗号分隔（本波时钟，≥0 且递增；0 不影响本波僵尸）。不能与 --x 同用
        #[arg(long)]
        ice: Option<String>,
    },
    /// 时机计算器：给定固定炮/核落点，计算可全收各行僵尸的爆炸生效时机窗口（核武为生效时刻）。
    Time {
        #[arg(value_enum)]
        scene: SceneArg,
        #[arg(value_enum)]
        kind: ExplodeKind,
        /// 落点行
        row: i32,
        /// 落点列
        col: f64,
        #[arg(long, value_enum, default_value_t = Wave::Normal)]
        wave: Wave,
        #[arg(long)]
        roof_tail: Option<i32>,
        #[arg(long)]
        zombies: Option<String>,
        /// 冰生效时机，逗号分隔（本波时钟，≥0 且递增；0 不影响本波僵尸）
        #[arg(long)]
        ice: Option<String>,
    },
    /// 慢速/快速计算器：给定僵尸类型和多段行走时间，计算极限坐标
    Extreme {
        /// 计算最快僵尸坐标（默认）
        #[arg(long, conflicts_with = "slow")]
        fast: bool,
        /// 计算最慢僵尸坐标（与 fast 互斥）
        #[arg(long)]
        slow: bool,
        /// 僵尸类型：garg（默认）、ladder 或 jack
        #[arg(long, value_enum, default_value_t = calc::extreme::ExtremeType::Garg)]
        r#type: calc::extreme::ExtremeType,
        /// 行走时间 (cs)；多个值表示多段行走时间
        walk: Vec<i32>,
        /// 冰生效时机，逗号分隔（每段各自的时钟，≥0 且递增）
        #[arg(long)]
        ice: Option<String>,
    },
    /// seml: 解析 seml 文件并运行对应模拟器, 输出整洁表格 (reuse 为用炮复用计算)
    #[command(allow_missing_positional = true)]
    Seml {
        /// 测试类型：pos/smash/explode/refresh/pogo/survive/reuse（或 坐标/砸率/炮伤/刷新/跳跳/存活/复用，不区分大小写）；省略时取文件首行的 `#! <类型>` 预设，两者同时给出时必须一致
        #[arg(value_name = "TYPE")]
        r#type: Option<String>,
        /// seml 文件路径
        #[arg(value_name = "FILE")]
        file: PathBuf,
        /// 精简输出：省略冗长明细；长时刻表每 50cs 显示一行并含端点
        #[arg(long)]
        compact: bool,
        /// 严格模式：遇到无法识别的头部行时报错而非跳过
        #[arg(long)]
        strict: bool,
        /// 同时将 CSV 导出到 TARGET（文件路径，或已存在的目录则使用默认
        /// "<stem> (timestamp) .csv" 名；reuse 忽略）。默认关闭。
        #[arg(long, value_name = "TARGET")]
        csv: Option<PathBuf>,
        /// 模拟器工作线程数。默认为逻辑核心数的一半；仅在需要占满 CPU 时显式设置
        #[arg(long, value_name = "N", value_parser = clap::value_parser!(u32).range(1..))]
        threads: Option<u32>,
    },
    /// 热过渡：计算炸虚落点和同收冰车/矿工的落点范围
    Ipp {
        /// 热过渡时机 (cs)
        transition: i32,
        /// 加速波波长 (cs)。省略则跳过炸虚落点计算。
        #[arg(long)]
        wave_len: Option<i32>,
        /// 用冰时机 (cs，新波时钟)；≤0 表示不用冰
        #[arg(long, default_value_t = 1)]
        ice: i32,
    },
    /// 输出编译进 puc 的离线文档（Markdown）
    Docs {
        #[arg(value_enum)]
        topic: DocTopic,
    },
    /// 运行 MCP（模型上下文协议）stdio 服务器，将以上每个子命令暴露为工具。
    #[cfg(feature = "mcp")]
    McpServer,
}

fn run_calc(command: Command) -> Result<(), String> {
    match command {
        Command::Intercept { .. } => unreachable!(),
        #[cfg(feature = "mcp")]
        Command::McpServer => unreachable!(),
        Command::Coord {
            time,
            wave,
            kind,
            scene,
            roof_tail,
            x,
            zombies,
            ice,
        } => {
            let x_override = x.as_deref().map(calc::parse_x_override).transpose()?;
            let ice = ice
                .as_deref()
                .map(calc::parse_ice)
                .transpose()?
                .unwrap_or_default();
            calc::coord::run(
                time,
                wave,
                kind,
                scene,
                roof_tail,
                x_override,
                zombies.as_deref(),
                &ice,
            )
        }
        Command::Time {
            scene,
            kind,
            row,
            col,
            wave,
            roof_tail,
            zombies,
            ice,
        } => {
            let ice = ice
                .as_deref()
                .map(calc::parse_ice)
                .transpose()?
                .unwrap_or_default();
            calc::time::run(
                scene,
                kind,
                row,
                col,
                wave,
                roof_tail,
                zombies.as_deref(),
                &ice,
            )
        }
        Command::Extreme {
            slow,
            r#type,
            walk,
            ice,
            ..
        } => {
            let ice = ice
                .as_deref()
                .map(calc::parse_ice)
                .transpose()?
                .unwrap_or_default();
            let speed = if slow {
                calc::extreme::Speed::Slow
            } else {
                calc::extreme::Speed::Fast
            };
            calc::extreme::run(speed, r#type, &walk, &ice)
        }
        Command::Ipp {
            transition,
            wave_len,
            ice,
        } => calc::ipp::run(transition, wave_len, ice),
        Command::Docs { topic } => {
            print!(
                "{}",
                match topic {
                    DocTopic::Conventions => puc::docs::CONVENTIONS,
                    DocTopic::Seml => puc::docs::SEML,
                    DocTopic::Intercept => puc::docs::INTERCEPT,
                    DocTopic::InterceptAssumptions => puc::docs::INTERCEPT_ASSUMPTIONS,
                }
            );
            Ok(())
        }
        Command::Seml {
            r#type,
            file,
            compact,
            strict,
            csv,
            threads,
        } => {
            let kind = r#type.as_deref().map(seml::parse_type_arg).transpose()?;
            seml::run(kind, &file, compact, strict, csv.as_deref(), threads)
        }
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    rust_i18n::set_locale(resolve_locale(cli.lang.as_deref()));

    let command = match cli.command {
        Command::Intercept { command } => command,
        #[cfg(feature = "mcp")]
        Command::McpServer => {
            return match puc::mcp::serve() {
                Ok(()) => ExitCode::SUCCESS,
                Err(msg) => {
                    eprintln!("error: {}", msg);
                    ExitCode::from(1)
                }
            };
        }
        other => {
            return match run_calc(other) {
                Ok(()) => ExitCode::SUCCESS,
                Err(msg) => {
                    eprintln!("error: {}", msg);
                    ExitCode::from(1)
                }
            };
        }
    };

    match parser::run_intercept(&command) {
        Ok(()) => ExitCode::SUCCESS,
        Err(()) => ExitCode::from(1),
    }
}
