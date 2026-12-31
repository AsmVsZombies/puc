//! `puc coord` — 落点计算器 (landing-point calculator).
//!
//! Given a wave + explosion time, for each zombie variant look up its x-range (fast/slow batch)
//! at that time and report the cob/doom landing-column window (per row relative to the
//! explosion: 收上行/收本行/收下行 in the chosen scene) that fully damages it, plus a 全伤 flag.

use super::{fmt_col, fmt_range, jump_offsets, median, ExplodeKind, SceneArg, Wave};
use crate::{positions, variants};

// 屋顶爆心y per cob-tail column (1..=8); index 0 unused.
const ROOF_EXPLODE_Y: [f64; 9] = [0.0, 84.0, 104.0, 124.0, 144.0, 164.0, 184.0, 195.0, 195.0];

struct SceneGeom {
    explode_center: f64, // 爆炸y (back/roof) or 爆炸x-as-y (front)
    same_y: f64,         // 与爆心同行的僵尸 y
    spacing: f64,
    // Roof doom only: the center depends on the planted grid column, so `explode_center`
    // is unused and the landing columns are evaluated per integer column.
    roof_doom: bool,
}

// Roof doom center y in the same frame as `same_y` (= 125). The plant center is
// 110 + 85*(row-1) + 20*max(0, 6-col) and `same_y` is zombie row y 40 + 85*(row-1), so
// the offset is 70 + 20*max(0, 6-col); same formula as Explode::of_doom in game.rs.
fn roof_doom_center(same_y: f64, col: i32) -> f64 {
    same_y + 70.0 + 20.0 * (6 - col).max(0) as f64
}

fn scene_geom(
    scene: SceneArg,
    kind: ExplodeKind,
    roof_tail: Option<i32>,
) -> Result<SceneGeom, String> {
    Ok(match scene {
        // Ground scenes: doom and cob share the same explosion height, so explode_center
        // is identical for both kinds (= same_y + 70).
        SceneArg::Pe => SceneGeom {
            explode_center: 205.0,
            same_y: 135.0,
            spacing: 85.0,
            roof_doom: false,
        },
        SceneArg::De => SceneGeom {
            explode_center: 220.0,
            same_y: 150.0,
            spacing: 100.0,
            roof_doom: false,
        },
        SceneArg::Re => {
            // Doom's roof height is tail-independent but follows the roof slope with its
            // own column (see roof_doom_center); cob's depends on where its tail lands, so
            // only cob needs --roof-tail.
            let explode_center = match kind {
                ExplodeKind::Doom => 0.0,
                ExplodeKind::Cob => {
                    let tail = roof_tail.ok_or_else(|| t!("coord_need_roof_tail").to_string())?;
                    if !(1..=8).contains(&tail) {
                        return Err(t!("coord_bad_roof_tail").to_string());
                    }
                    ROOF_EXPLODE_Y[tail as usize]
                }
            };
            SceneGeom {
                explode_center,
                same_y: 125.0,
                spacing: 85.0,
                roof_doom: kind == ExplodeKind::Doom,
            }
        }
    })
}

// Header label for a hit-row relative to the explosion row (the exploder is the subject).
// `rel_off` < 0 is above, 0 is same, > 0 is below. Cob (span 1) uses 收上行/收本行/收下行;
// doom numbers the offset (收上3行 … 收本行 … 收下3行).
fn rel_label(rel_off: i32, span: i32) -> String {
    match (rel_off.signum(), span) {
        (0, _) => t!("coord_hdr_same").to_string(),
        (-1, 1) => t!("coord_hdr_above").to_string(),
        (-1, _) => t!("coord_hdr_above_n", n = -rel_off).to_string(),
        (_, 1) => t!("coord_hdr_below").to_string(),
        _ => t!("coord_hdr_below_n", n = rel_off).to_string(),
    }
}

// Ascending integer columns as inclusive runs, e.g. [3,4,7,8,9] -> "3~4,7~9".
fn fmt_int_runs(cols: &[i32]) -> String {
    if cols.is_empty() {
        return "—".to_string();
    }
    let mut runs: Vec<String> = Vec::new();
    let mut start = cols[0];
    let mut prev = start;
    for &c in &cols[1..] {
        if c != prev + 1 {
            runs.push(format!("{start}~{prev}"));
            start = c;
        }
        prev = c;
    }
    runs.push(format!("{start}~{prev}"));
    runs.join(",")
}

fn clamp01_10(x: f64) -> f64 {
    median(0.0, 10.0, x)
}

// flying balloon (空中气球) sits 30px higher than ground zombies.
fn zombie_y_shift(key: &str) -> f64 {
    if key == "balloon" {
        -30.0
    } else {
        0.0
    }
}

#[allow(clippy::too_many_arguments)]
pub fn run(
    time: i32,
    wave: Wave,
    kind: ExplodeKind,
    scene: SceneArg,
    roof_tail: Option<i32>,
    x_override: Option<(i32, i32)>,
    zombies: Option<&str>,
    ice: &[i32],
) -> Result<(), String> {
    if time < 0 {
        return Err(t!("calc_bad_time").to_string());
    }
    if kind == ExplodeKind::Doom && time < 1 {
        return Err(t!("coord_bad_doom_time").to_string());
    }
    if !ice.is_empty() && x_override.is_some() {
        return Err(t!("coord_ice_with_x").to_string());
    }
    // A doom acts in the plant phase and sees the positions at the end of the previous tick; the
    // ice ticks keep their own clock.
    let pos_tick = time - kind.effect_delay();
    let geom = scene_geom(scene, kind, roof_tail)?;
    let selected = variants::select(zombies)?;
    let radius = kind.radius();
    let span = kind.hit_span();
    // x→col offset, inverse of time's forward placement: cob center = col*80−7 (so +7),
    // doom center = col*80 (so 0 → prints directly in integer-grid units 1..9).
    let offset = match kind {
        ExplodeKind::Cob => 7.0,
        ExplodeKind::Doom => 0.0,
    };

    let wave_name = match wave {
        Wave::Normal => "normal",
        Wave::Flag => "flag",
    };
    let kind_name = match kind {
        ExplodeKind::Cob => "cob",
        ExplodeKind::Doom => "doom",
    };
    outln!(
        "coord time={} wave={} scene={} kind={}",
        time,
        wave_name,
        scene_key(scene),
        kind_name
    );
    // hit-row relations: rel_off ∈ [-span, span] (above … same … below).
    let rel_offs: Vec<i32> = (-span..=span).collect();
    out!(
        "  {:<16} {:<13} {:<4}",
        t!("coord_hdr_zombie"),
        t!("coord_hdr_x"),
        t!("coord_hdr_full"),
    );
    for (i, &rel_off) in rel_offs.iter().enumerate() {
        let label = rel_label(rel_off, span);
        if i + 1 == rel_offs.len() {
            out!(" {}", label);
        } else {
            out!(" {:<13}", label);
        }
    }
    outln!();

    for v in selected {
        if !positions::exists(v, wave) {
            continue;
        }
        // coordinate range [min_x, max_x] as the game's integer x.
        let (min_x, max_x) = match x_override {
            Some((lo, hi)) => (lo as f64, hi as f64),
            None => {
                // 屏蔽: outside this variant's valid ticks
                let Some((a, b)) = positions::x_at(v, wave, ice, pos_tick) else {
                    continue;
                };
                ((a as f32).trunc() as f64, (b as f32).trunc() as f64)
            }
        };

        let (lo, hi) = (v.dmg_range.0 as f64, v.dmg_range.1 as f64);
        let full = lo <= min_x && max_x <= hi;
        let min_coord = median(lo, hi, min_x); // B36: right-bound coordinate
        let max_coord = median(lo, hi, max_x); // B37: left-bound coordinate

        // Whole batch outside the damage domain: no landing hits any of it.
        let none = max_x < lo || min_x > hi;

        // horizontal reach of the explosion at height `center` on the given row relation,
        // taking the worst of the variant's jump phases.
        let reach_at = |rel_off: i32, center: f64| -> Option<f64> {
            let zombie_y = geom.same_y + rel_off as f64 * geom.spacing + zombie_y_shift(v.key);
            let ydist = jump_offsets(v.key)
                .iter()
                .map(|dy| {
                    let equiv_y = zombie_y - v.h as f64 + dy;
                    let def_top = equiv_y + v.def_y.0 as f64;
                    let def_bot = equiv_y + v.def_y.1 as f64;
                    (def_top - center).max(center - def_bot).max(0.0)
                })
                .fold(0.0, f64::max);
            // beyond the radius there is no horizontal reach -> can't hit this row
            (ydist <= radius).then(|| (radius * radius - ydist * ydist).sqrt().trunc())
        };

        // landing-column range for each row-relation.
        let mut cells: Vec<String> = Vec::with_capacity(rel_offs.len());
        for &rel_off in &rel_offs {
            if none {
                cells.push("—".to_string());
                continue;
            }
            if geom.roof_doom {
                // The doom's y changes with its grid column, so the window is not a single
                // interval in x: test each plantable integer column at its own height.
                let hit: Vec<i32> = (1..=9)
                    .filter(|&c| {
                        let Some(reach) = reach_at(rel_off, roof_doom_center(geom.same_y, c))
                        else {
                            return false;
                        };
                        let x = (c * 80) as f64;
                        max_coord + v.def_x.0 as f64 - reach <= x
                            && x <= min_coord + v.def_x.1 as f64 + reach
                    })
                    .collect();
                cells.push(fmt_int_runs(&hit));
                continue;
            }
            cells.push(match reach_at(rel_off, geom.explode_center) {
                None => "—".to_string(),
                Some(reach) => {
                    let left = clamp01_10((max_coord + v.def_x.0 as f64 - reach + offset) / 80.0);
                    let right = clamp01_10((min_coord + v.def_x.1 as f64 + reach + offset) / 80.0);
                    fmt_range(left, right)
                }
            });
        }

        out!(
            "  {:<16} {:<13} {:<4}",
            v.key,
            format!("{}~{}", fmt_col(min_x), fmt_col(max_x)),
            if full {
                "√"
            } else if none {
                "×"
            } else {
                ""
            },
        );
        for (i, s) in cells.iter().enumerate() {
            if i + 1 == cells.len() {
                out!(" {}", s);
            } else {
                out!(" {:<13}", s);
            }
        }
        outln!();
    }
    Ok(())
}

fn scene_key(s: SceneArg) -> &'static str {
    match s {
        SceneArg::De => "de",
        SceneArg::Pe => "pe",
        SceneArg::Re => "re",
    }
}
