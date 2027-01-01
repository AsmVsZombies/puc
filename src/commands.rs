//! Shared input contracts for the CLI and MCP. Only the wire representation
//! differs (notably the extreme speed flags and inline SEML content).

use crate::calc::extreme::{ExtremeType, Speed};
use crate::calc::{self, ExplodeKind, SceneArg, Wave};
use crate::{parser, seml, variants};
use clap::Args;
#[cfg(feature = "mcp")]
use rmcp::schemars;
use std::num::NonZeroU32;
use std::path::PathBuf;

fn zombie_help(include_hypothetical: bool) -> String {
    let x_hint = if include_hypothetical {
        "查询 balloon_ground 或 pogo_walk 需指定 x。"
    } else {
        ""
    };
    format!(
        "僵尸键用逗号分隔，不区分大小写。查询真实轨迹时，按场地、波次和目标行自动筛选。\
         显式指定的类型若在所有目标行都不可能出现，则报错。flag 和 duck_flag 只在旗帜波出现。\
         {x_hint}可选键为 {}",
        variants::keys(include_hypothetical)
    )
}

fn seml_type_help() -> String {
    format!(
        "类型可选 {}（不区分大小写）。省略时取首行的 #! <类型>，两者同时给出时必须一致。",
        seml::SemlType::ALIASES.join("、")
    )
}

fn column_help() -> String {
    format!(
        "落点列。玉米炮 0～{}，平地核武 0～10，屋顶核武仅限整数 1～9。",
        crate::game::MAX_HIT_COL
    )
}

fn ice_times(ice: Option<&str>) -> Result<Vec<i32>, String> {
    ice.map_or_else(|| Ok(Vec::new()), calc::parse_ice)
}

#[derive(Args)]
#[cfg_attr(
    feature = "mcp",
    derive(serde::Deserialize, schemars::JsonSchema),
    serde(deny_unknown_fields)
)]
pub struct Intercept {
    /// 分号分隔的拦截指令，例如 "pe; wave 1 400 800; delay 8.8"。
    command: String,
}

impl Intercept {
    pub fn run(self) -> Result<(), String> {
        parser::run_intercept(&self.command)
    }
}

#[derive(Args)]
#[cfg_attr(
    feature = "mcp",
    derive(serde::Deserialize, schemars::JsonSchema),
    serde(deny_unknown_fields)
)]
pub struct Coord {
    /// 爆炸生效时机 (cs)，须 ≥ 0。核武在种植阶段生效，看到上一刻末的僵尸位置，须 ≥ 1。
    time: i32,
    /// 波类型，默认 normal（普通波），flag 表示旗帜波。
    #[arg(long, value_enum, ignore_case = true)]
    wave: Option<Wave>,
    /// 爆炸类型，默认 cob（玉米炮）。doom（核武）上下各覆盖 3 行，屋顶核武仅显示整数列。
    #[arg(long, value_enum, ignore_case = true)]
    kind: Option<ExplodeKind>,
    /// 场地，de 为前院，pe 为后院（默认），re 为屋顶。
    #[arg(long, value_enum, ignore_case = true)]
    scene: Option<SceneArg>,
    /// 屋顶炮尾列 (1..=8)，仅屋顶玉米炮必填，屋顶核武无需提供。
    #[arg(long)]
    roof_tail: Option<i32>,
    /// 假设僵尸横坐标为 "x" 或 "min,max"（像素）。忽略僵尸实际出现场地、波次和行的限制，
    /// 保留场地几何和受伤范围判定。不能与 ice 同用。
    #[arg(long, allow_hyphen_values = true)]
    x: Option<String>,
    #[arg(long, help = zombie_help(true))]
    #[cfg_attr(feature = "mcp", schemars(description = zombie_help(true)))]
    zombies: Option<String>,
    /// 冰生效时机，逗号分隔（本波时钟，≥0 且递增，0 不影响本波僵尸）。不能与 x 同用。
    #[arg(long)]
    ice: Option<String>,
}

impl Coord {
    pub fn run(self) -> Result<(), String> {
        calc::coord::run(
            self.time,
            self.wave.unwrap_or(Wave::Normal),
            self.kind.unwrap_or(ExplodeKind::Cob),
            self.scene.unwrap_or(SceneArg::Pe),
            self.roof_tail,
            self.x.as_deref().map(calc::parse_x_override).transpose()?,
            self.zombies.as_deref(),
            &ice_times(self.ice.as_deref())?,
        )
    }
}

#[derive(Args)]
#[cfg_attr(
    feature = "mcp",
    derive(serde::Deserialize, schemars::JsonSchema),
    serde(deny_unknown_fields)
)]
pub struct Time {
    /// 场地，de 为前院，pe 为后院，re 为屋顶。
    #[arg(value_enum, ignore_case = true)]
    scene: SceneArg,
    /// 爆炸类型，cob 为玉米炮，doom 为核武。核武窗口按生效时刻计算，比位置表晚 1。
    #[arg(value_enum, ignore_case = true)]
    kind: ExplodeKind,
    /// 爆炸落点行（1..=5，pe 为 1..=6）。只查询爆炸可覆盖、且目标僵尸能出现的行。
    row: i32,
    #[arg(help = column_help())]
    #[cfg_attr(feature = "mcp", schemars(description = column_help()))]
    col: f64,
    /// 波类型，默认 normal（普通波），flag 表示旗帜波。
    #[arg(long, value_enum, ignore_case = true)]
    wave: Option<Wave>,
    /// 屋顶炮尾列 (1..=8)，仅屋顶玉米炮必填，屋顶核武无需提供。
    #[arg(long)]
    roof_tail: Option<i32>,
    #[arg(long, help = zombie_help(false))]
    #[cfg_attr(feature = "mcp", schemars(description = zombie_help(false)))]
    zombies: Option<String>,
    /// 冰生效时机，逗号分隔（本波时钟，≥0 且递增，0 不影响本波僵尸）。
    #[arg(long)]
    ice: Option<String>,
}

impl Time {
    pub fn run(self) -> Result<(), String> {
        calc::time::run(
            self.scene,
            self.kind,
            self.row,
            self.col,
            self.wave.unwrap_or(Wave::Normal),
            self.roof_tail,
            self.zombies.as_deref(),
            &ice_times(self.ice.as_deref())?,
        )
    }
}

#[derive(Args)]
#[cfg_attr(
    feature = "mcp",
    derive(serde::Deserialize, schemars::JsonSchema),
    serde(deny_unknown_fields)
)]
#[group(skip)] // The CLI flattens these fields into its own Extreme group.
pub struct Extreme {
    /// 速度，fast（默认）为最快，slow 为最慢。
    #[arg(skip)]
    pub speed: Option<Speed>,
    /// 僵尸类型，默认 garg（巨人），还可选 ladder（扶梯）或 jack（小丑）。
    #[arg(long, value_enum, ignore_case = true)]
    r#type: Option<ExtremeType>,
    /// 各段行走时间 (cs)，至少提供一段。
    walk: Vec<i32>,
    /// 冰生效时机，逗号分隔（每段各自的时钟，≥0 且递增）。
    #[arg(long)]
    ice: Option<String>,
}

impl Extreme {
    pub fn run(self) -> Result<(), String> {
        calc::extreme::run(
            self.speed.unwrap_or(Speed::Fast),
            self.r#type.unwrap_or(ExtremeType::Garg),
            &self.walk,
            &ice_times(self.ice.as_deref())?,
        )
    }
}

#[derive(Args)]
#[cfg_attr(
    feature = "mcp",
    derive(serde::Deserialize, schemars::JsonSchema),
    serde(deny_unknown_fields)
)]
pub struct Ipp {
    /// 热过渡时机 (cs)，须 ≥ 0。
    transition: i32,
    /// 加速波波长 (cs)，须 ≥ 0。省略则跳过炸虚落点计算。
    #[arg(long)]
    wave_len: Option<i32>,
    /// 用冰时机 (cs，新波时钟)，默认 1。≤0 表示不用冰。
    #[arg(long, allow_negative_numbers = true)]
    ice: Option<i32>,
}

impl Ipp {
    pub fn run(self) -> Result<(), String> {
        calc::ipp::run(self.transition, self.wave_len, self.ice.unwrap_or(1))
    }
}

#[derive(Args)]
#[cfg_attr(
    feature = "mcp",
    derive(serde::Deserialize, schemars::JsonSchema),
    serde(deny_unknown_fields)
)]
#[command(allow_missing_positional = true)]
pub struct Seml {
    #[arg(value_name = "TYPE", help = seml_type_help())]
    #[cfg_attr(feature = "mcp", schemars(description = seml_type_help()))]
    r#type: Option<String>,
    /// SEML 文件路径。
    #[arg(value_name = "FILE", required = true)]
    file: Option<PathBuf>,
    /// 内联 SEML 源，与 file 必须二选一。
    #[arg(skip)]
    content: Option<String>,
    /// 精简输出，省略冗长明细，长时刻表每 50cs 显示一行并含端点。
    #[arg(long)]
    #[cfg_attr(feature = "mcp", serde(default))]
    compact: bool,
    /// 严格模式，遇到无法识别的头部行时报错。
    #[arg(long)]
    #[cfg_attr(feature = "mcp", serde(default))]
    strict: bool,
    /// 同时将 CSV 导出到 TARGET（文件路径，或已存在的目录则使用默认文件名，reuse 忽略）。
    #[arg(long, value_name = "TARGET")]
    csv: Option<PathBuf>,
    /// 模拟器工作线程数（正整数）。默认为逻辑核心数的一半，仅在需要占满 CPU 时显式设置。
    #[arg(long, value_name = "N")]
    threads: Option<NonZeroU32>,
}

impl Seml {
    pub fn run(self) -> Result<(), String> {
        let kind = self
            .r#type
            .as_deref()
            .map(seml::parse_type_arg)
            .transpose()?;
        let threads = self.threads.map(NonZeroU32::get);
        let csv = self.csv.as_deref();
        match (self.file, self.content) {
            (Some(file), None) => seml::run(kind, &file, self.compact, self.strict, csv, threads),
            (None, Some(text)) => {
                let target = csv.map(|path| seml::CsvTarget {
                    path,
                    default_stem: None,
                });
                seml::run_text(kind, &text, self.compact, self.strict, target, threads)
            }
            _ => Err("请在内联 SEML 的 content 与文件路径 file 中提供且只提供一项".into()),
        }
    }
}
