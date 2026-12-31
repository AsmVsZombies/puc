//! `puc time` — 时机计算器 (timing calculator). Inverse of coord: given a fixed cob/doom
//! placement (scene, kind, row, col), report for each hittable row the explosion-time window
//! during which the cob collects each zombie variant in that row.

use super::{jump_offsets, median, ExplodeKind, SceneArg, Wave};
use crate::game::Ticks;
use crate::positions::{self, Track};
use crate::variants;

struct Explosion {
    x: f64,
    y: f64,
    radius: f64,
    hit_rows: Vec<i32>,
    start_y: f64, // 僵尸起始y
    spacing: f64, // 行距
}

fn max_row(scene: SceneArg) -> i32 {
    match scene {
        SceneArg::Pe => 6,
        SceneArg::De | SceneArg::Re => 5,
    }
}

// Port of the workbook's Worksheet_Change (computes 爆心x/y, radius, hittable rows).
fn explosion(
    scene: SceneArg,
    kind: ExplodeKind,
    row: i32,
    col: f64,
    roof_tail: Option<i32>,
) -> Result<Explosion, String> {
    let maxrow = max_row(scene);
    if row < 1 || row > maxrow {
        return Err(t!("time_bad_row", max = maxrow).to_string());
    }
    let row_height = if scene == SceneArg::De { 100.0 } else { 85.0 };
    let radius = kind.radius();
    let span = kind.hit_span();
    let hit_rows: Vec<i32> = ((row - span).max(1)..=(row + span).min(maxrow)).collect();

    let (x, y) = match (kind, scene) {
        (ExplodeKind::Doom, SceneArg::Re) => {
            // The doom is a planted shroom, so its column is a grid column; the roof slope
            // makes its center depend on that column. Same formula as Explode::of_doom
            // in game.rs.
            if col.fract() != 0.0 || !(1.0..=9.0).contains(&col) {
                return Err(t!("time_bad_roof_doom_col").to_string());
            }
            (
                round_x(col),
                110.0 + (row as f64 - 1.0) * row_height + 20.0 * (6.0 - col).max(0.0),
            )
        }
        (ExplodeKind::Doom, _) => (round_x(col), 120.0 + (row as f64 - 1.0) * row_height),
        (ExplodeKind::Cob, SceneArg::De) | (ExplodeKind::Cob, SceneArg::Pe) => {
            (cob_x(col), 120.0 + (row as f64 - 1.0) * row_height)
        }
        (ExplodeKind::Cob, SceneArg::Re) => {
            let tail = roof_tail.ok_or_else(|| t!("time_need_roof_tail").to_string())?;
            if !(1..=8).contains(&tail) {
                return Err(t!("time_bad_roof_tail").to_string());
            }
            roof_cob_xy(col, row, tail)
        }
    };
    let start_y = if scene == SceneArg::Re { 40.0 } else { 50.0 };
    let spacing = if scene == SceneArg::De { 100.0 } else { 85.0 };
    Ok(Explosion {
        x,
        y,
        radius,
        hit_rows,
        start_y,
        spacing,
    })
}

fn round_x(col: f64) -> f64 {
    (col * 80.0).round()
}

// cob explosion x on ground (front/back): round(col*80) shifted left by 7 (or 6 if <7).
fn cob_x(col: f64) -> f64 {
    let x = round_x(col);
    if x >= 7.0 {
        x - 7.0
    } else {
        x - 6.0
    }
}

// roof cob explosion x/y, shared with the interception calculator.
fn roof_cob_xy(col: f64, row: i32, tail: i32) -> (f64, f64) {
    let c = crate::game::roof_cob_center(round_x(col) as i32, row, tail);
    (c.x as f64, c.y as f64)
}

/// Effect ticks (position tick + `delay`) at which the variant applies and the whole batch is
/// at integer x in `[lo, hi]`. The game tests `(int)x`, truncation toward zero, so x in
/// (-1, 0) counts as 0. Checked per tick because positions are not monotone for every variant
/// (digger_reverse walks right, newspaper sways).
fn window(tr: &Track, lo: i32, hi: i32, delay: i32) -> Ticks {
    let flags: Vec<bool> = tr
        .ticks()
        .iter()
        .map(|e| e.is_some_and(|(a, b)| lo <= a as f32 as i32 && b as f32 as i32 <= hi))
        .collect();
    Ticks::from_flags(delay, &flags, false)
}

#[allow(clippy::too_many_arguments)]
pub fn run(
    scene: SceneArg,
    kind: ExplodeKind,
    row: i32,
    col: f64,
    wave: Wave,
    roof_tail: Option<i32>,
    zombies: Option<&str>,
    ice: &[i32],
) -> Result<(), String> {
    if !col.is_finite() {
        return Err(t!("time_bad_col").to_string());
    }
    let ex = explosion(scene, kind, row, col, roof_tail)?;
    let selected = variants::select(zombies)?;

    let wave_name = match wave {
        Wave::Normal => "normal",
        Wave::Flag => "flag",
    };
    let kind_name = match kind {
        ExplodeKind::Cob => "cob",
        ExplodeKind::Doom => "doom",
    };
    outln!(
        "time scene={} kind={} row={} col={} wave={} cx={} cy={} rows={}",
        scene_key(scene),
        kind_name,
        row,
        super::fmt_col(col),
        wave_name,
        ex.x,
        ex.y,
        ex.hit_rows
            .iter()
            .map(|r| r.to_string())
            .collect::<Vec<_>>()
            .join(",")
    );
    out!("  {:<16}", t!("time_hdr_zombie"));
    for r in &ex.hit_rows {
        out!(" {:<13}", format!("{}{}", t!("time_hdr_row"), r));
    }
    outln!();

    for v in selected {
        if !positions::exists(v, wave) {
            continue;
        }
        let dmg_lo = v.dmg_range.0 as f64;
        let dmg_hi = v.dmg_range.1 as f64;

        // Per lane: the integer x bounds that keep the whole batch inside the explosion.
        let mut bounds: Vec<Option<(i32, i32)>> = Vec::new();
        for &lane in &ex.hit_rows {
            let zombie_y = ex.start_y + (lane as f64 - 1.0) * ex.spacing + balloon_shift(v.key);

            // worst-case horizontal reach over the variant's jump phases.
            let mut ydist_max: f64 = 0.0;
            for &dy in jump_offsets(v.key) {
                let equiv_y = zombie_y - v.h as f64 + dy;
                let def_top = equiv_y + v.def_y.0 as f64;
                let def_bot = equiv_y + v.def_y.1 as f64;
                let ydist = (def_top - ex.y).max(ex.y - def_bot).max(0.0);
                ydist_max = ydist_max.max(ydist);
            }
            if ydist_max > ex.radius {
                bounds.push(None);
                continue;
            }
            let reach = (ex.radius * ex.radius - ydist_max * ydist_max)
                .sqrt()
                .trunc();

            let coord_min_raw = ex.x - reach - v.def_x.1 as f64; // C32 (B8 - reach - defx_r)
            if coord_min_raw < dmg_lo {
                bounds.push(None);
                continue;
            }
            let coord_min = median(dmg_lo, dmg_hi, coord_min_raw.max(dmg_lo)); // already >= dmg_lo
            let coord_max = (ex.x + reach - v.def_x.0 as f64).min(dmg_hi); // C38

            // Both bounds are integers: the center, the truncated reach and the box offsets are.
            bounds.push(Some((coord_min as i32, coord_max as i32)));
        }
        let (Some(lo), Some(hi)) = (
            bounds.iter().flatten().map(|b| b.0).min(),
            bounds.iter().flatten().map(|b| b.1).max(),
        ) else {
            continue;
        };
        let tr = positions::track(v, wave, ice, Some((lo, hi)));
        let mut cells: Vec<String> = Vec::new();
        let mut any = false;
        for b in &bounds {
            let Some((lo, hi)) = *b else {
                cells.push("—".to_string());
                continue;
            };
            let ticks = window(&tr, lo, hi, kind.effect_delay());
            if ticks.is_empty() {
                cells.push("—".to_string());
            } else {
                any = true;
                cells.push(ticks.to_string());
            }
        }
        if !any {
            continue;
        }
        out!("  {:<16}", v.key);
        for c in &cells {
            out!(" {:<13}", c);
        }
        outln!();
    }
    Ok(())
}

fn balloon_shift(key: &str) -> f64 {
    if key == "balloon" {
        -30.0
    } else {
        0.0
    }
}

fn scene_key(s: SceneArg) -> &'static str {
    match s {
        SceneArg::De => "de",
        SceneArg::Pe => "pe",
        SceneArg::Re => "re",
    }
}
