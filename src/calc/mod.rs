//! Calculators ported from 万能表 (universal table): coord, time, extreme, ipp.
//! Each query combines the `positions` model with the game's hit geometry.
//! Functions print an aligned table to stdout and return
//! `Result<(), String>` (the `Err` message is printed as `error: ...` by `main`).

pub mod coord;
pub mod extreme;
mod geometry;
pub mod ipp;
pub mod time;

use crate::{game, variants};
use clap::ValueEnum;
use std::ops::RangeInclusive;

#[derive(Clone, Copy, PartialEq, ValueEnum, strum::Display)]
#[strum(serialize_all = "lowercase")]
pub enum Wave {
    Normal,
    Flag,
}

#[derive(Clone, Copy, PartialEq, ValueEnum, strum::Display)]
#[strum(serialize_all = "lowercase")]
pub enum ExplodeKind {
    Cob,
    Doom,
}

impl ExplodeKind {
    fn radius(self) -> i32 {
        match self {
            ExplodeKind::Cob => game::COB_RADIUS,
            ExplodeKind::Doom => game::DOOM_RADIUS,
        }
    }

    /// Ticks between the position-table tick and the effect tick the user gives. A cob explodes
    /// in the projectile phase and sees zombies of the same tick; a doom acts in the plant phase
    /// and sees them at the end of the previous tick (same convention as `intercept`).
    pub fn effect_delay(self) -> i32 {
        match self {
            ExplodeKind::Cob => 0,
            ExplodeKind::Doom => 1,
        }
    }

    /// Hit span: number of rows above/below the explosion row it can also damage
    /// (cob 1 → 3 rows total; doom 3 → 7 rows total).
    pub fn hit_span(self) -> i32 {
        match self {
            ExplodeKind::Cob => game::COB_HIT_RANGE,
            ExplodeKind::Doom => game::DOOM_HIT_RANGE,
        }
    }
}

#[derive(Clone, Copy, PartialEq, ValueEnum, strum::Display)]
#[strum(serialize_all = "lowercase")]
pub enum SceneArg {
    /// 前院（5 行）
    De,
    /// 后院 / 泳池（6 行）
    Pe,
    /// 屋顶（5 行）
    Re,
}

impl SceneArg {
    pub(crate) fn row_count(self) -> i32 {
        match self {
            Self::Pe => 6,
            Self::De | Self::Re => 5,
        }
    }
}

/// Explicitly requested targets must be possible in at least one queried lane.
/// For an unfiltered query, omit impossible targets instead.
fn select_targets(
    zombies: Option<&str>,
    scene: SceneArg,
    wave: Wave,
    lanes: RangeInclusive<i32>,
) -> Result<Vec<&'static variants::Variant>, String> {
    let mut selected = variants::select(zombies)?;
    let possible =
        |v: &&variants::Variant| lanes.clone().any(|lane| v.can_appear(scene, wave, lane));
    if zombies.is_some() {
        if let Some(v) = selected.iter().find(|v| !possible(v)) {
            return Err(if v.hypothetical_only() {
                t!("calc_hypothetical_zombie", zombie = v.key).to_string()
            } else {
                t!("calc_impossible_zombie", zombie = v.key).to_string()
            });
        }
    } else {
        selected.retain(possible);
    }
    Ok(selected)
}

/// Parse `--ice` ("t1,t2,..."): AvZ effect ticks on the zombie's own wave clock, >= 0 and
/// increasing. Shared by the CLI and the MCP server.
pub fn parse_ice(s: &str) -> Result<Vec<i32>, String> {
    let bad = || t!("calc_bad_ice", ice = s).to_string();
    let mut v: Vec<i32> = Vec::new();
    for p in s.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let t: i32 = p.parse().map_err(|_| bad())?;
        if t < 0 || v.last().is_some_and(|&l| t <= l) {
            return Err(bad());
        }
        v.push(t);
    }
    Ok(v)
}

/// Parse a `--x` / `x` override string ("x" or "min,max") into an inclusive (min, max) range.
/// Shared by the CLI (`--x` flag) and the MCP server (`x` param).
pub fn parse_x_override(s: &str) -> Result<(i32, i32), String> {
    let parts: Vec<&str> = s.split(',').collect();
    match parts.as_slice() {
        [a] => {
            let v = a.trim().parse::<i32>().map_err(|_| format!("bad x: {s}"))?;
            Ok((v, v))
        }
        [a, b] => {
            let lo = a.trim().parse::<i32>().map_err(|_| format!("bad x: {s}"))?;
            let hi = b.trim().parse::<i32>().map_err(|_| format!("bad x: {s}"))?;
            if lo > hi {
                return Err(format!("bad x: min > max ({s})"));
            }
            Ok((lo, hi))
        }
        _ => Err(format!("bad x: {s}")),
    }
}

/// Format a landing-column value the way the sheet does (multiples of 1/80), trimming zeros.
pub fn fmt_col(x: f64) -> String {
    let s = format!("{:.4}", x);
    let s = s.trim_end_matches('0').trim_end_matches('.');
    s.to_string()
}

fn fmt_pixel(x: i32) -> String {
    fmt_col(x as f64 / game::COL_WIDTH as f64)
}
