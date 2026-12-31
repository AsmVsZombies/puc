//! Calculators ported from 万能表 (universal table): coord, time, extreme, ipp.
//! Each sheet is lookups over the `positions` model plus geometry; we reproduce the
//! cell arithmetic directly. Functions print an aligned table to stdout and return
//! `Result<(), String>` (the `Err` message is printed as `error: ...` by `main`).

pub mod coord;
pub mod extreme;
pub mod ipp;
pub mod time;

use clap::ValueEnum;

#[derive(Clone, Copy, PartialEq, ValueEnum)]
pub enum Wave {
    Normal,
    Flag,
}

#[derive(Clone, Copy, PartialEq, ValueEnum)]
pub enum ExplodeKind {
    Cob,
    Doom,
}

impl ExplodeKind {
    /// Explosion radius in px. Shared by `coord` and `time` so they can't drift.
    pub fn radius(self) -> f64 {
        match self {
            ExplodeKind::Cob => 115.0,
            ExplodeKind::Doom => 250.0,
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
            ExplodeKind::Cob => 1,
            ExplodeKind::Doom => 3,
        }
    }
}

#[derive(Clone, Copy, PartialEq, ValueEnum)]
pub enum SceneArg {
    /// 前院（5 行）
    De,
    /// 后院 / 泳池（6 行）
    Pe,
    /// 屋顶（5 行）
    Re,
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

/// Equivalent-y offsets to test for a variant. A jumping pogo's hit box sits 9..=49 px
/// above its standing position (emulator pogo.cpp: dy = 40*f + 9), so both ends are
/// checked and the worse one decides; other variants have a single offset of 0.
pub fn jump_offsets(key: &str) -> &'static [f64] {
    match key {
        "pogo" => &[-9.0, -49.0],
        _ => &[0.0],
    }
}

/// MEDIAN(a,b,c) — clamps `c` into `[min(a,b), max(a,b)]`.
pub fn median(a: f64, b: f64, c: f64) -> f64 {
    a + b + c - a.min(b).min(c) - a.max(b).max(c)
}

/// Format a landing-column value the way the sheet does (multiples of 1/80), trimming zeros.
pub fn fmt_col(x: f64) -> String {
    let s = format!("{:.4}", x);
    let s = s.trim_end_matches('0').trim_end_matches('.');
    s.to_string()
}

/// Format an inclusive landing-column range, or a marker when empty.
pub fn fmt_range(lo: f64, hi: f64) -> String {
    if lo > hi + 1e-9 {
        "—".to_string()
    } else {
        format!("{}~{}", fmt_col(lo), fmt_col(hi))
    }
}
