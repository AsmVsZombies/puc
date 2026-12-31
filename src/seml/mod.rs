//! `puc seml [type] <file>` — parse a SEML scenario, run it through the PvZ
//! emulator (`pvz-emulator-sys`), and print a clean aligned-text table.
//!
//! The SEML parser is a port of the `../seml` VSCode extension; markdown block
//! extraction is intentionally out of scope (the type comes from the CLI or the
//! file's `#! <type>` directive).

pub mod csv;
pub mod format;
pub mod parser;
pub mod plant;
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

    let parsed = match kind {
        SemlType::Refresh => parser::parse(text, strict, parser::WaveNumbering::Permissive)?,
        _ => parser::parse(text, strict, parser::WaveNumbering::Contiguous)?,
    };

    let Some(original_scene) = parsed.config.setting.original_scene.as_deref() else {
        return Err(t!("seml_scene_required", kind = kind.as_str()).to_string());
    };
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
    let value: Value = serde_json::from_str(&result)
        .map_err(|err| t!("seml_parse_result_failed", err = err).to_string())?;

    match kind {
        SemlType::Pos => format::pos(&value, &parsed.params, compact),
        SemlType::Smash => format::smash(
            &value,
            &parsed.config.setting.scene,
            &parsed.params,
            compact,
        ),
        SemlType::Explode => format::explode(&value, &parsed.params, compact),
        SemlType::Refresh => format::refresh(&value, &parsed.params, compact),
        SemlType::Pogo => format::pogo(&value, &parsed.params, compact),
        SemlType::Survive => format::survive(&value, &parsed.params, compact),
        SemlType::Reuse => unreachable!("reuse handled before emulator dispatch"),
    }

    if let Some(target) = csv {
        let body = match kind {
            SemlType::Pos => csv::pos(&value, &parsed.params),
            SemlType::Smash => csv::smash(&value, &parsed.config.setting.scene, &parsed.params),
            SemlType::Explode => csv::explode(&value, &parsed.params),
            SemlType::Refresh => csv::refresh(&value, &parsed.params),
            SemlType::Pogo => csv::pogo(&value),
            SemlType::Survive => csv::survive(&value, &parsed.params),
            SemlType::Reuse => unreachable!("reuse handled before emulator dispatch"),
        };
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

/// `disableCobDelay = !cobDelay` (header default false => disable true, the shim default).
fn disable_cob_delay(p: &Params) -> bool {
    !p.cob_delay.unwrap_or(false)
}

/// Build the per-calculator params JSON, including only the keys it reads.
/// Omitting `repeat` / `threadNum` when absent lets the shim apply its defaults
/// (per-calculator repeat; half the logical cores).
fn build_params(kind: SemlType, p: &Params, original_scene: &str, threads: Option<u32>) -> Value {
    let mut obj = serde_json::Map::new();
    if let Some(r) = p.repeat {
        obj.insert("repeat".into(), json!(r));
    }
    if let Some(n) = threads {
        obj.insert("threadNum".into(), json!(n));
    }
    match kind {
        SemlType::Pos => {
            obj.insert(
                "zombies".into(),
                json!(p.zombies.clone().unwrap_or_default()),
            );
            if let Some(x) = p.target_x {
                obj.insert("targetX".into(), json!(x));
            }
            if let Some(rows) = &p.rows {
                obj.insert("rows".into(), json!(rows));
            }
            obj.insert("huge".into(), json!(p.huge.unwrap_or(false)));
            obj.insert("disableCobDelay".into(), json!(disable_cob_delay(p)));
        }
        SemlType::Smash => {
            obj.insert("disableCobDelay".into(), json!(disable_cob_delay(p)));
        }
        SemlType::Explode => {
            obj.insert("disableCobDelay".into(), json!(disable_cob_delay(p)));
            obj.insert("rawExplode".into(), json!(p.raw_explode.unwrap_or(false)));
        }
        SemlType::Refresh => {
            obj.insert(
                "require".into(),
                json!(p.require.clone().unwrap_or_default()),
            );
            obj.insert("ban".into(), json!(p.ban.clone().unwrap_or_default()));
            obj.insert("huge".into(), json!(p.huge.unwrap_or(false)));
            obj.insert("activate".into(), json!(p.activate.unwrap_or(false)));
            obj.insert("dance".into(), json!(p.dance.unwrap_or(false)));
            obj.insert("natural".into(), json!(p.natural.unwrap_or(false)));
            obj.insert("disableCobDelay".into(), json!(disable_cob_delay(p)));
        }
        SemlType::Survive => {
            obj.insert(
                "zombies".into(),
                json!(zombie::survive_types(original_scene)),
            );
            obj.insert("hitThres".into(), json!(p.hit_thres.unwrap_or(1800)));
            obj.insert("huge".into(), json!(p.huge.unwrap_or(false)));
            obj.insert("disableCobDelay".into(), json!(disable_cob_delay(p)));
        }
        SemlType::Pogo => {}
        SemlType::Reuse => {}
    }
    Value::Object(obj)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simulations_need_scene_and_smash_explode_need_protect() {
        rust_i18n::set_locale("zh");
        let run = |kind, text| run_text(Some(kind), text, true, false, None, None);
        let err = run(SemlType::Pos, "types:红\nw 601\n").unwrap_err();
        assert!(err.contains("scene:"), "{err}");
        for kind in [SemlType::Smash, SemlType::Explode] {
            let err = run(kind, "scene:PE\nw 601\n").unwrap_err();
            assert!(err.contains("protect:"), "{err}");
        }
        // reuse is a timing calculation and does not read the scene
        run(SemlType::Reuse, "ncobs:2\nw 601\nP 300 2 9\n").unwrap();
    }
}
