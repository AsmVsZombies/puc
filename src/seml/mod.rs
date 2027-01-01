//! `puc seml [type] <file>` — parse a SEML scenario, run it through the PvZ
//! emulator (`pvz-emulator-sys`), and print a clean aligned-text table.
//!
//! The SEML parser is a port of the `../seml` VSCode extension; markdown block
//! extraction is intentionally out of scope (the type comes from the CLI or the
//! file's `#! <type>` directive).

mod csv;
mod format;
pub mod parser;
pub mod plant;
mod report;
pub mod reuse;
pub mod stats;
pub mod string;
pub mod types;
pub mod zombie;

use std::path::{Path, PathBuf};

use chrono::Local;
use serde_json::{json, Value};

use types::Params;

/// Where to write a CSV export. `path` is the user-supplied target: if it is an
/// existing directory the file is named `<default_stem> (<timestamp>) .csv`
/// inside it (the `open_csv` convention), otherwise it is written verbatim.
/// A `None` stem falls back to the test type name.
pub struct CsvTarget<'a> {
    pub path: &'a Path,
    pub default_stem: Option<&'a str>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SemlType {
    /// 坐标分布（僵尸 x 坐标 / 到达时刻分布）
    Pos,
    /// 砸率（巨人砸炮率）
    Smash,
    /// 炮伤（玉米炮爆炸伤害）
    Explode,
    /// 刷新（出怪刷新意外率）
    Refresh,
    /// 跳跳（各时刻全收跳跳的炮落点范围）
    Pogo,
    /// 存活（各僵尸类型受击率与受击/未受击均血）
    Survive,
    /// 用炮复用（炮复用计算；不经模拟器）
    Reuse,
}

impl SemlType {
    pub fn as_str(self) -> &'static str {
        match self {
            SemlType::Pos => "pos",
            SemlType::Smash => "smash",
            SemlType::Explode => "explode",
            SemlType::Refresh => "refresh",
            SemlType::Pogo => "pogo",
            SemlType::Survive => "survive",
            SemlType::Reuse => "reuse",
        }
    }

    /// Names accepted for a test type, both on the command line and in `#!`.
    pub const ALIASES: &'static [&'static str] = &[
        "smash", "explode", "refresh", "pogo", "pos", "survive", "reuse", "砸率", "炮伤", "刷新",
        "跳跳", "坐标", "存活", "复用",
    ];

    /// Resolves a test type name or alias (case-insensitive).
    pub fn from_alias(name: &str) -> Option<SemlType> {
        Some(match name.to_lowercase().as_str() {
            "smash" | "砸率" => SemlType::Smash,
            "explode" | "炮伤" => SemlType::Explode,
            "refresh" | "刷新" => SemlType::Refresh,
            "pogo" | "跳跳" => SemlType::Pogo,
            "pos" | "坐标" => SemlType::Pos,
            "survive" | "存活" => SemlType::Survive,
            "reuse" | "复用" => SemlType::Reuse,
            _ => return None,
        })
    }
}

/// Parses a user-supplied test type argument (CLI `TYPE` / MCP `type`).
pub fn parse_type_arg(name: &str) -> Result<SemlType, String> {
    SemlType::from_alias(name).ok_or_else(|| {
        t!(
            "seml_unknown_type_arg",
            value = name,
            types = SemlType::ALIASES.join(", ")
        )
        .to_string()
    })
}

/// Combines the explicit type (if any) with the text's `#!` directive (if any).
fn resolve_type(arg: Option<SemlType>, text: &str) -> Result<SemlType, String> {
    let directive = parser::parse_directive(text)?;
    match (arg, directive) {
        (Some(a), Some(d)) if a != d => Err(t!(
            "seml_type_conflict",
            arg = a.as_str(),
            directive = d.as_str()
        )
        .to_string()),
        (Some(a), _) => Ok(a),
        (None, Some(d)) => Ok(d),
        (None, None) => Err(t!("seml_type_missing").to_string()),
    }
}

pub fn run(
    kind: Option<SemlType>,
    file: &Path,
    compact: bool,
    strict: bool,
    csv: Option<&Path>,
    threads: Option<u32>,
) -> Result<(), String> {
    let text = std::fs::read_to_string(file)
        .map_err(|err| t!("seml_read_file_failed", file = file.display(), err = err).to_string())?;
    // A directory CSV target names the file after the input scenario's stem.
    let stem = file.file_stem().map(|s| s.to_string_lossy().into_owned());
    let target = csv.map(|path| CsvTarget {
        path,
        default_stem: stem.as_deref(),
    });
    run_text(kind, &text, compact, strict, target, threads)
}

/// Same as [`run`] but takes the SEML source directly (no file I/O). Used by the
/// MCP server so a tool call can pass inline content instead of a path. A `None`
/// `kind` takes the type from the text's `#! <type>` directive.
pub fn run_text(
    kind: Option<SemlType>,
    text: &str,
    compact: bool,
    strict: bool,
    csv: Option<CsvTarget>,
    threads: Option<u32>,
) -> Result<(), String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let kind = resolve_type(kind, text)?;

    // The reuse scheduler is a pure timing calculation; it shares the SEML parser
    // but not the emulator pipeline below, so dispatch it before any sim setup.
    if let SemlType::Reuse = kind {
        return reuse::run_text(text, compact, strict);
    }

    let parsed = parser::parse(text, strict, kind)?;

    let Some(original_scene) = parsed.config.setting.original_scene.as_deref() else {
        return Err(t!("seml_scene_required", kind = kind.as_str()).to_string());
    };
    if parsed.config.waves.is_empty() {
        return Err(t!("seml_wave_required", kind = kind.as_str()).to_string());
    }
    if kind == SemlType::Pos && parsed.params.zombies.as_ref().is_none_or(Vec::is_empty) {
        return Err(t!("seml_pos_types_required").to_string());
    }
    if matches!(kind, SemlType::Smash | SemlType::Explode)
        && parsed
            .config
            .setting
            .protect
            .as_ref()
            .is_none_or(|p| p.is_empty())
    {
        return Err(t!("seml_protect_required", kind = kind.as_str()).to_string());
    }

    let scenario = serde_json::to_string(&parsed.config)
        .map_err(|err| t!("seml_serialize_failed", err = err).to_string())?;
    let params_json = build_params(kind, &parsed.params, original_scene, threads).to_string();

    let result = pvz_emulator_sys::run(kind.as_str(), &scenario, &params_json)?;
    let p = &parsed.params;
    let export = csv.is_some();
    let body = match kind {
        SemlType::Pos => {
            let view = report::Pos::read(&result)?;
            format::pos(&view, p, compact);
            export.then(|| csv::pos(&view, p))
        }
        SemlType::Smash => {
            let view = report::Smash::read(&result)?;
            format::smash(&view, p, compact);
            export.then(|| csv::smash(&view, p))
        }
        SemlType::Explode => {
            let view = report::Explode::read(&result)?;
            format::explode(&view, compact);
            export.then(|| csv::explode(&view, p))
        }
        SemlType::Refresh => {
            let view = report::Refresh::read(&result)?;
            format::refresh(&view, p, compact);
            export.then(|| csv::refresh(&view, p))
        }
        SemlType::Pogo => {
            let view = report::decode(&result)?;
            format::pogo(&view, compact);
            export.then(|| csv::pogo(&view))
        }
        SemlType::Survive => {
            let view = report::Survive::read(&result)?;
            format::survive(&view, p);
            export.then(|| csv::survive(&view, p))
        }
        SemlType::Reuse => unreachable!("reuse handled before emulator dispatch"),
    };
    if let Some((target, body)) = csv.zip(body) {
        let out_path = write_csv(&target, kind, &body)?;
        outln!("CSV written to {}", out_path.display());
    }

    Ok(())
}

/// Resolves the CSV output path and writes the body with a UTF-8 BOM, matching
/// the `open_csv` convention (`"<stem> (<YYYY.MM.DD_HH.MM.SS>) .csv"`).
fn write_csv(target: &CsvTarget, kind: SemlType, body: &str) -> Result<PathBuf, String> {
    let path = if target.path.is_dir() {
        let ts = Local::now().format("%Y.%m.%d_%H.%M.%S");
        let stem = target.default_stem.unwrap_or(kind.as_str());
        target.path.join(format!("{} ({}) .csv", stem, ts))
    } else {
        target.path.to_path_buf()
    };
    let mut bytes = Vec::with_capacity(body.len() + 3);
    bytes.extend_from_slice(&[0xEF, 0xBB, 0xBF]); // UTF-8 BOM
    bytes.extend_from_slice(body.as_bytes());
    std::fs::write(&path, bytes)
        .map_err(|err| t!("seml_write_csv_failed", file = path.display(), err = err).to_string())?;
    Ok(path)
}

/// The parser checks which headers apply. Forward supplied options and let the
/// simulator own the defaults for each calculator.
fn build_params(kind: SemlType, p: &Params, original_scene: &str, threads: Option<u32>) -> Value {
    let mut obj = serde_json::Map::new();
    if let Some(n) = threads {
        obj.insert("threadNum".into(), json!(n));
    }
    for (key, value) in [
        ("repeat", p.repeat),
        ("targetX", p.target_x),
        ("hitThres", p.hit_thres),
    ] {
        if let Some(number) = value {
            obj.insert(key.into(), json!(number));
        }
    }
    for (key, value) in [
        ("disableCobDelay", p.cob_delay.map(|delay| !delay)),
        ("huge", p.huge),
        ("activate", p.activate),
        ("dance", p.dance),
        ("natural", p.natural),
        ("rawExplode", p.raw_explode),
    ] {
        if let Some(flag) = value {
            obj.insert(key.into(), json!(flag));
        }
    }
    for (key, value) in [
        ("zombies", &p.zombies),
        ("rows", &p.rows),
        ("require", &p.require),
        ("ban", &p.ban),
    ] {
        if let Some(list) = value {
            obj.insert(key.into(), json!(list));
        }
    }
    if kind == SemlType::Survive {
        obj.insert(
            "zombies".into(),
            json!(zombie::survive_types(original_scene)),
        );
    }
    Value::Object(obj)
}
