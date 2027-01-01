use clap::{Parser as ClapParser, Subcommand, ValueEnum};
use puc::calc::extreme::Speed;
use puc::commands::{Coord, Extreme, Intercept, Ipp, Seml, Time};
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
    Examples,
}

#[derive(Subcommand)]
enum Command {
    /// 运行拦截指令（分号分隔可串联）
    Intercept(Intercept),
    /// 落点计算器，按爆炸生效时机计算各类僵尸的全伤落点列范围
    Coord(Coord),
    /// 时机计算器，按固定炮或核的落点计算可全收各行僵尸的爆炸生效时机窗口
    Time(Time),
    /// 慢速/快速计算器，按僵尸类型和多段行走时间计算极限坐标
    Extreme {
        /// 计算最快僵尸坐标（默认）
        #[arg(long, conflicts_with = "slow")]
        fast: bool,
        /// 计算最慢僵尸坐标（与 fast 互斥）
        #[arg(long)]
        slow: bool,
        #[command(flatten)]
        params: Extreme,
    },
    /// 解析 SEML 文件，运行对应模拟器或用炮复用计算
    Seml(Seml),
    /// 热过渡，计算炸虚落点和同收冰车及矿工的落点范围
    Ipp(Ipp),
    /// 输出编译进 puc 的离线文档（Markdown）
    Docs {
        #[arg(value_enum)]
        topic: DocTopic,
    },
    /// 运行 MCP（模型上下文协议）stdio 服务器
    #[cfg(feature = "mcp")]
    McpServer,
}

fn run(command: Command) -> Result<(), String> {
    match command {
        Command::Intercept(p) => p.run(),
        Command::Coord(p) => p.run(),
        Command::Time(p) => p.run(),
        Command::Extreme {
            slow, mut params, ..
        } => {
            if slow {
                params.speed = Some(Speed::Slow);
            }
            params.run()
        }
        Command::Ipp(p) => p.run(),
        Command::Seml(p) => p.run(),
        #[cfg(feature = "mcp")]
        Command::McpServer => puc::mcp::serve(),
        Command::Docs { topic } => {
            let text = match topic {
                DocTopic::Conventions => puc::docs::CONVENTIONS,
                DocTopic::Seml => puc::docs::SEML,
                DocTopic::Intercept => puc::docs::INTERCEPT,
                DocTopic::Examples => puc::docs::EXAMPLES,
            };
            print!("{text}");
            Ok(())
        }
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    rust_i18n::set_locale(resolve_locale(cli.lang.as_deref()));
    match run(cli.command) {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            eprintln!("error: {msg}");
            ExitCode::FAILURE
        }
    }
}
