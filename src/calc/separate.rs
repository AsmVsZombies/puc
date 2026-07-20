//! `puc separate` — 无冰分离。
//!
//! For each fast zombie, find the earliest natural-speed cob timing whose rightmost
//! garg-safe landing point still fully collects that zombie above / in / below the
//! explosion row.  This is the calculation behind the workbook's 「无冰分离」 table;
//! no workbook result is embedded here.

use super::{ExplodeKind, SceneArg, Wave};
use crate::tables::{self, Variant, FAST, SLOW};

const SEPARATION_KEYS: &[&str] = &[
    "football", "dancing", "snorkel", "dolphin", "jack", "digger", "pogo", "ladder", "catapult",
];

const GROUND_KEYS: &[&str] = &[
    "football", "dancing", "jack", "digger", "pogo", "ladder", "catapult",
];

const ROOF_KEYS: &[&str] = &["football", "jack", "pogo", "ladder", "catapult"];

// The workbook's table is an early-wave separation table; solutions after 600 cs are
// outside that window (and are already too late for the operation's purpose).
const MAX_SEPARATION_TIME: i32 = 600;

// Cob explosion y per roof tail column (1..=8); index 0 is unused.
const ROOF_EXPLODE_Y: [i32; 9] = [0, 84, 104, 124, 144, 164, 184, 195, 195];

struct SceneGeom {
    explode_y: i32,
    same_y: i32,
    spacing: i32,
}

fn scene_geom(scene: SceneArg, roof_tail: Option<i32>) -> Result<SceneGeom, String> {
    Ok(match scene {
        SceneArg::Pe => SceneGeom {
            explode_y: 205,
            same_y: 135,
            spacing: 85,
        },
        SceneArg::De => SceneGeom {
            explode_y: 220,
            same_y: 150,
            spacing: 100,
        },
        SceneArg::Re => {
            let tail = roof_tail.ok_or_else(|| t!("coord_need_roof_tail").to_string())?;
            if !(1..=8).contains(&tail) {
                return Err(t!("coord_bad_roof_tail").to_string());
            }
            SceneGeom {
                explode_y: ROOF_EXPLODE_Y[tail as usize],
                same_y: 125,
                spacing: 85,
            }
        }
    })
}

fn scene_key(scene: SceneArg) -> &'static str {
    match scene {
        SceneArg::De => "de",
        SceneArg::Pe => "pe",
        SceneArg::Re => "re",
    }
}

fn available_in_scene(key: &str, scene: SceneArg) -> bool {
    scene_keys(scene).contains(&key)
}

fn scene_keys(scene: SceneArg) -> &'static [&'static str] {
    match scene {
        SceneArg::Pe => SEPARATION_KEYS,
        SceneArg::De => GROUND_KEYS,
        SceneArg::Re => ROOF_KEYS,
    }
}

fn vertical_reach(v: &Variant, geom: &SceneGeom, rel_off: i32) -> Option<i32> {
    let radius = ExplodeKind::Cob.radius() as i32;
    let zombie_y = geom.same_y + rel_off * geom.spacing + if v.key == "balloon" { -30 } else { 0 };
    let pogo_dy = if v.key == "pogo" {
        if rel_off <= 0 {
            -49
        } else {
            9
        }
    } else {
        0
    };
    let equiv_y = zombie_y - v.h + pogo_dy;
    let def_top = equiv_y + v.def_y.0;
    let def_bottom = equiv_y + v.def_y.1;
    let ydist = (def_top - geom.explode_y)
        .max(geom.explode_y - def_bottom)
        .max(0);
    if ydist > radius {
        return None;
    }
    Some(libm::sqrt((radius * radius - ydist * ydist) as f64).trunc() as i32)
}

/// Rightmost integer-pixel cob landing that misses the most advanced garg in every
/// affected row.  Cob landing x is `col * 80`; its explosion center is 7 px left.
fn garg_safe_landing_px(time: i32, garg: &Variant, geom: &SceneGeom) -> Option<i32> {
    let garg_x = FAST.x_at(&garg.pos_col, time).trunc() as i32;
    // Before even the most advanced garg enters the damageable domain, every landing is safe.
    if garg_x > garg.dmg_range.1 {
        return Some(800);
    }
    (-1..=1)
        .filter_map(|rel| {
            vertical_reach(garg, geom, rel).map(|reach| garg_x + garg.def_x.0 - reach + 7 - 1)
        })
        .min()
        .map(|x| x.clamp(0, 800))
}

fn earliest(v: &Variant, garg: &Variant, geom: &SceneGeom, rel_off: i32) -> Option<i32> {
    let reach = vertical_reach(v, geom, rel_off)?;
    let start = super::wave_lookup(v, Wave::Normal)?.2.unwrap_or(0).max(0);
    let last = FAST
        .last_cs(&v.pos_col)
        .min(SLOW.last_cs(&v.pos_col))
        .min(FAST.last_cs(&garg.pos_col))
        .min(MAX_SEPARATION_TIME);

    (start..=last).find(|&time| {
        let min_x = FAST.x_at(&v.pos_col, time).trunc() as i32;
        let max_x = SLOW.x_at(&v.pos_col, time).trunc() as i32;
        if min_x < v.dmg_range.0 || max_x > v.dmg_range.1 {
            return false;
        }

        let left = (max_x + v.def_x.0 - reach + 7).clamp(0, 800);
        let Some(nohit) = garg_safe_landing_px(time, garg, geom) else {
            return false;
        };
        left <= nohit
    })
}

fn fmt_time(t: Option<i32>) -> String {
    t.map_or_else(|| "—".to_string(), |v| v.to_string())
}

pub fn run(scene: SceneArg, roof_tail: Option<i32>, zombies: Option<&str>) -> Result<(), String> {
    let geom = scene_geom(scene, roof_tail)?;
    let garg = tables::VARIANTS
        .iter()
        .find(|v| v.key == "gargantuar")
        .expect("gargantuar variant");
    let selected: Vec<&Variant> = tables::select(zombies)
        .into_iter()
        .filter(|v| available_in_scene(v.key, scene))
        .collect();
    if selected.is_empty() {
        return Err(t!(
            "separate_no_supported_zombies",
            scene = scene_key(scene),
            keys = scene_keys(scene).join(",")
        )
        .to_string());
    }

    out!(
        "separate scene={} window=0..={}",
        scene_key(scene),
        MAX_SEPARATION_TIME
    );
    if scene == SceneArg::Re {
        out!(" roof_tail={}", roof_tail.expect("validated roof tail"));
    }
    outln!();
    outln!(
        "  {:<16} {:<8} {:<8} {}",
        t!("coord_hdr_zombie"),
        t!("coord_hdr_above"),
        t!("coord_hdr_same"),
        t!("coord_hdr_below")
    );

    for v in selected {
        outln!(
            "  {:<16} {:<8} {:<8} {}",
            v.key,
            fmt_time(earliest(v, garg, &geom, -1)),
            fmt_time(earliest(v, garg, &geom, 0)),
            fmt_time(earliest(v, garg, &geom, 1)),
        );
    }
    Ok(())
}
