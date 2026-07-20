//! `puc coord` — 落点计算器 (landing-point calculator).
//!
//! Given a wave + explosion-effect time, for each zombie variant look up its x-range `[fast, slow]`
//! at that time and report the cob/doom landing-column window (per hit-row-relation
//! above/same/below in the chosen scene) that fully damages it, plus a 全伤 flag.

use super::{fmt_col, fmt_range, median, wave_lookup, ExplodeKind, SceneArg, Wave};
use crate::tables::{self, FAST, SLOW};

// 屋顶爆心y per cob-tail column (1..=8); index 0 unused.
const ROOF_EXPLODE_Y: [f64; 9] = [0.0, 84.0, 104.0, 124.0, 144.0, 164.0, 184.0, 195.0, 195.0];

struct SceneGeom {
    explode_center: f64, // 爆炸y (back/roof) or 爆炸x-as-y (front)
    same_y: f64,         // 与爆心同行的僵尸 y
    spacing: f64,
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
        },
        SceneArg::De => SceneGeom {
            explode_center: 220.0,
            same_y: 150.0,
            spacing: 100.0,
        },
        SceneArg::Re => {
            // Doom's roof height is tail-independent (same_y + 80 = 205); cob's depends on
            // where its tail lands, so only cob needs --roof-tail.
            let explode_center = match kind {
                ExplodeKind::Doom => 205.0,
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
            }
        }
    })
}

// Header label for a hit-row relative to the explosion row. `rel_off` < 0 is above,
// 0 is same, > 0 is below. Cob (span 1) keeps the bare 收上/收本/收下 labels; doom
// numbers them (收上3 … 收本 … 收下3).
fn rel_label(rel_off: i32, span: i32) -> String {
    if rel_off == 0 {
        t!("coord_hdr_same").to_string()
    } else if rel_off < 0 {
        if span == 1 {
            t!("coord_hdr_above").to_string()
        } else {
            format!("{}{}", t!("coord_hdr_above"), -rel_off)
        }
    } else if span == 1 {
        t!("coord_hdr_below").to_string()
    } else {
        format!("{}{}", t!("coord_hdr_below"), rel_off)
    }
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

// per-row-relation extra equivalent-y offset (pogo's jump quirk). `rel_off` < 0 is
// above, 0 same, > 0 below.
fn pogo_dy(key: &str, rel_off: i32) -> f64 {
    if key == "pogo" {
        if rel_off <= 0 {
            -49.0 // above / same
        } else {
            9.0 // below
        }
    } else {
        0.0
    }
}

pub fn run(
    time: i32,
    wave: Wave,
    kind: ExplodeKind,
    scene: SceneArg,
    roof_tail: Option<i32>,
    x_override: Option<(i32, i32)>,
    zombies: Option<&str>,
) -> Result<(), String> {
    if time < 0 {
        return Err(t!("calc_bad_time").to_string());
    }
    let geom = scene_geom(scene, kind, roof_tail)?;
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

    for v in tables::select(zombies) {
        let Some((col, off, min_cs)) = wave_lookup(v, wave) else {
            continue;
        };
        let col = col.as_str();
        let last = FAST.last_cs(col).min(SLOW.last_cs(col));

        // coordinate range [min_x (most advanced), max_x (least advanced)].
        let (min_x, max_x) = match x_override {
            Some((lo, hi)) => (lo as f64, hi as f64),
            None => {
                if let Some(mc) = min_cs {
                    if time < mc || time > last {
                        continue; // 屏蔽: outside this variant's valid window
                    }
                }
                let tc = time.min(last);
                (
                    (FAST.x_at(col, tc) as f64 + off).trunc(),
                    (SLOW.x_at(col, tc) as f64 + off).trunc(),
                )
            }
        };

        let (lo, hi) = (v.dmg_range.0 as f64, v.dmg_range.1 as f64);
        let full = lo <= min_x && max_x <= hi;

        // landing-column range for each row-relation.
        let mut cols: Vec<Option<(f64, f64)>> = vec![None; rel_offs.len()];
        if full {
            for (&rel_off, cell) in rel_offs.iter().zip(cols.iter_mut()) {
                let zombie_y = geom.same_y + rel_off as f64 * geom.spacing + zombie_y_shift(v.key);
                let equiv_y = zombie_y - v.h as f64 + pogo_dy(v.key, rel_off);
                let def_top = equiv_y + v.def_y.0 as f64;
                let def_bot = equiv_y + v.def_y.1 as f64;
                let ydist = (def_top - geom.explode_center)
                    .max(geom.explode_center - def_bot)
                    .max(0.0);
                if ydist > radius {
                    continue; // no horizontal reach -> can't hit this row
                }
                let reach = (radius * radius - ydist * ydist).sqrt().trunc();
                let left = clamp01_10((max_x + v.def_x.0 as f64 - reach + offset) / 80.0);
                let right = clamp01_10((min_x + v.def_x.1 as f64 + reach + offset) / 80.0);
                *cell = Some((left, right));
            }
        }

        let fmt_rel = |c: Option<(f64, f64)>| match c {
            Some((l, r)) => fmt_range(l, r),
            None => "—".to_string(),
        };
        out!(
            "  {:<16} {:<13} {:<4}",
            v.key,
            format!("{}~{}", fmt_col(min_x), fmt_col(max_x)),
            if full {
                "√".to_string()
            } else {
                t!("coord_not_full").to_string()
            },
        );
        for (i, c) in cols.iter().enumerate() {
            let s = fmt_rel(*c);
            if i + 1 == cols.len() {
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
