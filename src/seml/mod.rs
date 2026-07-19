//! `puc seml <type> <file>` — parse a SEML scenario, run it through the PvZ
//! emulator (`pvz-emulator-sys`), and print a clean aligned-text table.
//!
//! The SEML parser is a port of the `../seml` VSCode extension; markdown block
//! extraction is intentionally out of scope (the `<type>` comes from the CLI).

pub mod csv;
pub mod format;
pub mod parser;
pub mod plant;
pub mod reuse;
pub mod string;
pub mod types;
pub mod zombie;

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use chrono::Local;
use clap::ValueEnum;
use serde_json::{json, Value};

use types::{Params, ProtectKind, ProtectPos};

/// Where to write a CSV export. `path` is the user-supplied target: if it is an
/// existing directory the file is named `<default_stem> (<timestamp>) .csv`
/// inside it (the `open_csv` convention), otherwise it is written verbatim.
pub struct CsvTarget<'a> {
    pub path: &'a Path,
    pub default_stem: &'a str,
}

#[derive(Clone, Copy, ValueEnum)]
pub enum SemlType {
    /// 坐标分布（僵尸 x 坐标 / 到达时刻分布）
    Pos,
    /// 砸率（巨人砸炮率）
    Smash,
    /// 炮伤（保护植物所受小丑爆炸与其他损伤）
    Explode,
    /// 刷新（出怪刷新意外率）
    Refresh,
    /// 跳跳（全收跳跳所需的炮落点范围）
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
}

pub fn run(
    kind: SemlType,
    file: &Path,
    compact: bool,
    strict: bool,
    csv: Option<&Path>,
) -> Result<(), String> {
    let text = std::fs::read_to_string(file)
        .map_err(|err| t!("seml_read_file_failed", file = file.display(), err = err).to_string())?;
    // A directory CSV target names the file after the input scenario's stem.
    let stem = file
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| kind.as_str().to_string());
    let target = csv.map(|path| CsvTarget {
        path,
        default_stem: &stem,
    });
    run_text(kind, &text, compact, strict, target)
}

/// Same as [`run`] but takes the SEML source directly (no file I/O). Used by the
/// MCP server so a tool call can pass inline content instead of a path.
pub fn run_text(
    kind: SemlType,
    text: &str,
    compact: bool,
    strict: bool,
    csv: Option<CsvTarget>,
) -> Result<(), String> {
    // The reuse scheduler is a pure timing calculation; it shares the SEML parser
    // but not the emulator pipeline below, so dispatch it before any sim setup.
    if let SemlType::Reuse = kind {
        return reuse::run_text(text, compact, strict);
    }

    let parsed = parser::parse(text, strict)?;
    validate_protect(kind, parsed.config.setting.protect.as_deref())?;

    let scenario = serde_json::to_string(&parsed.config)
        .map_err(|err| t!("seml_serialize_failed", err = err).to_string())?;
    let original_scene = parsed
        .config
        .setting
        .original_scene
        .as_deref()
        .unwrap_or("PE");
    let params_json = build_params(kind, &parsed.params, original_scene).to_string();

    let result = pvz_emulator_sys::run(kind.as_str(), &scenario, &params_json)?;
    let value: Value = serde_json::from_str(&result)
        .map_err(|err| t!("seml_parse_result_failed", err = err).to_string())?;

    match kind {
        SemlType::Pos => format::pos(&value, &parsed.params, compact),
        SemlType::Smash => format::smash(&value, &parsed.params, compact),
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
        let out_path = write_csv(&target, &body)?;
        outln!("CSV written to {}", out_path.display());
    }

    Ok(())
}

fn validate_protect(kind: SemlType, protect: Option<&[ProtectPos]>) -> Result<(), String> {
    let positions = protect.unwrap_or_default();

    if matches!(kind, SemlType::Smash | SemlType::Explode) {
        if positions.is_empty() {
            return Err(t!("seml_protect_required", kind = kind.as_str()).to_string());
        }

        let mut rows = HashSet::new();
        for pos in positions {
            if !rows.insert(pos.row) {
                return Err(t!(
                    "seml_protect_duplicate_row",
                    kind = kind.as_str(),
                    row = pos.row
                )
                .to_string());
            }
        }
    }

    if matches!(kind, SemlType::Pogo) {
        for (index, pos) in positions.iter().enumerate() {
            let start = if pos.kind == ProtectKind::Cob {
                pos.col - 1
            } else {
                pos.col
            };
            for prev in &positions[..index] {
                let prev_start = if prev.kind == ProtectKind::Cob {
                    prev.col - 1
                } else {
                    prev.col
                };
                if start <= prev.col && prev_start <= pos.col {
                    return Err(t!("seml_pogo_protect_overlap").to_string());
                }
            }
        }
    }

    Ok(())
}

/// Resolves the CSV output path and writes the body with a UTF-8 BOM, matching
/// the `open_csv` convention (`"<stem> (<YYYY.MM.DD_HH.MM.SS>) .csv"`).
fn write_csv(target: &CsvTarget, body: &str) -> Result<PathBuf, String> {
    let path = if target.path.is_dir() {
        let ts = Local::now().format("%Y.%m.%d_%H.%M.%S");
        target
            .path
            .join(format!("{} ({}) .csv", target.default_stem, ts))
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
/// Omitting `repeat` when absent lets the shim apply its per-calculator default.
fn build_params(kind: SemlType, p: &Params, original_scene: &str) -> Value {
    let mut obj = serde_json::Map::new();
    if let Some(r) = p.repeat {
        obj.insert("repeat".into(), json!(r));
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
            obj.insert("huge".into(), json!(p.huge.unwrap_or(false)));
            obj.insert("disableCobDelay".into(), json!(disable_cob_delay(p)));
        }
        SemlType::Smash | SemlType::Explode => {
            obj.insert("disableCobDelay".into(), json!(disable_cob_delay(p)));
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

    fn cob(row: i32, col: i32) -> ProtectPos {
        ProtectPos {
            kind: ProtectKind::Cob,
            row,
            col,
        }
    }

    #[test]
    fn protect_constraints_follow_calculator_semantics() {
        assert!(validate_protect(SemlType::Smash, None).is_err());
        assert!(validate_protect(SemlType::Explode, Some(&[cob(1, 3), cob(1, 8)])).is_err());
        assert!(validate_protect(SemlType::Pos, Some(&[cob(1, 3), cob(1, 8)])).is_ok());
        assert!(validate_protect(SemlType::Pogo, Some(&[cob(1, 5), cob(2, 5)])).is_err());
        assert!(validate_protect(SemlType::Pogo, Some(&[cob(1, 5), cob(2, 7)])).is_ok());
    }
}
