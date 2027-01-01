//! `puc time` — effect ticks that hit the whole batch at a fixed placement.

use super::geometry::{Batch, Geometry};
use super::{fmt_col, select_targets, ExplodeKind, SceneArg, Wave};
use crate::game::Ticks;
use crate::positions;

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
    let max_row = scene.row_count();
    if !(1..=max_row).contains(&row) {
        return Err(t!("time_bad_row", max = max_row).to_string());
    }
    let geom = Geometry::new(scene, kind, roof_tail)?;
    let center = geom.placement(row, col)?;
    let span = kind.hit_span();
    let lanes = (row - span).max(1)..=(row + span).min(max_row);
    let selected = select_targets(zombies, scene, wave, lanes.clone())?;
    outln!(
        "time scene={scene} kind={kind} row={row} col={} wave={wave} cx={} cy={} rows={}",
        fmt_col(col),
        center.x,
        center.y,
        lanes
            .clone()
            .map(|r| r.to_string())
            .collect::<Vec<_>>()
            .join(",")
    );
    out!("  {:<16}", t!("time_hdr_zombie"));
    for r in lanes.clone() {
        out!(" {:<13}", format!("{}{}", t!("time_hdr_row"), r));
    }
    outln!();

    for v in selected {
        // Intersect the damage domain with the widest possible horizontal reach.
        // This lets track skip motion outside the window even on a sloped lane.
        let lo = v.dmg_range.0.max(center.x - v.def_x.1 - kind.radius());
        let hi = v.dmg_range.1.min(center.x - v.def_x.0 + kind.radius());
        if lo > hi {
            continue;
        }
        let track = positions::track(v, wave, ice, Some((lo, hi)));
        let mut cells = Vec::new();
        let mut any = false;
        for lane in lanes.clone() {
            if !v.can_appear(scene, wave, lane) {
                cells.push("—".to_string());
                continue;
            }
            let target = geom.target(v, lane);
            // Walking and phase changes need not be monotone, so keep disjoint windows.
            let flags: Vec<_> = track
                .ticks()
                .iter()
                .enumerate()
                .map(|(t, entry)| {
                    entry.is_some_and(|x| {
                        let batch = Batch::new(x).with_bands(track.bands(t));
                        lo <= batch.x.lo
                            && batch.x.hi <= hi
                            && target.centers(batch, center.y).contains(center.x)
                    })
                })
                .collect();
            let ticks = Ticks::from_flags(kind.effect_delay(), &flags, false);
            if ticks.is_empty() {
                cells.push("—".to_string());
            } else {
                any = true;
                cells.push(ticks.to_string());
            }
        }
        if any {
            out!("  {:<16}", v.key);
            for cell in cells {
                out!(" {:<13}", cell);
            }
            outln!();
        }
    }
    Ok(())
}
