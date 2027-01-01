//! `puc coord` — landing windows at a fixed effect tick, by relative zombie row.

use super::geometry::{Batch, Geometry, Span};
use super::{select_targets, ExplodeKind, SceneArg, Wave};
use crate::{positions, variants};

fn rel_label(rel_off: i32, span: i32) -> String {
    match (rel_off.signum(), span) {
        (0, _) => t!("coord_hdr_same").to_string(),
        (-1, 1) => t!("coord_hdr_above").to_string(),
        (-1, _) => t!("coord_hdr_above_n", n = -rel_off).to_string(),
        (_, 1) => t!("coord_hdr_below").to_string(),
        _ => t!("coord_hdr_below_n", n = rel_off).to_string(),
    }
}

fn print_cells(cells: &[String]) {
    for (i, cell) in cells.iter().enumerate() {
        if i + 1 == cells.len() {
            out!(" {}", cell);
        } else {
            out!(" {:<13}", cell);
        }
    }
    outln!();
}

fn columns(runs: Vec<Span>) -> String {
    if runs.is_empty() {
        "—".to_string()
    } else {
        runs.into_iter()
            .map(Span::columns)
            .collect::<Vec<_>>()
            .join(",")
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
    if time < kind.effect_delay() {
        return Err(t!("coord_bad_doom_time").to_string());
    }
    if !ice.is_empty() && x_override.is_some() {
        return Err(t!("coord_ice_with_x").to_string());
    }
    let pos_tick = time - kind.effect_delay();
    let geom = Geometry::new(scene, kind, roof_tail)?;
    let rows = 1..=scene.row_count();
    let selected = if x_override.is_some() {
        variants::select(zombies)?
    } else {
        select_targets(zombies, scene, wave, rows.clone())?
    };
    let span = kind.hit_span();

    outln!("coord time={time} wave={wave} scene={scene} kind={kind}");
    out!(
        "  {:<16} {:<13} {:<4}",
        t!("coord_hdr_zombie"),
        t!("coord_hdr_x"),
        t!("coord_hdr_full"),
    );
    print_cells(
        &(-span..=span)
            .map(|off| rel_label(off, span))
            .collect::<Vec<_>>(),
    );

    for v in selected {
        let sample;
        let batch = match x_override {
            Some(x) => Batch::pixels(x),
            None => {
                let Some(s) = positions::sample_at(v, wave, ice, pos_tick) else {
                    continue;
                };
                sample = s;
                Batch::sample(&sample)
            }
        };
        let hit = batch.damageable(v);
        let flag = if batch.full(v) {
            "√"
        } else if hit.is_none() {
            "×"
        } else {
            ""
        };
        let window = |row, off| {
            let Some(b) = hit else {
                return "—".to_string();
            };
            // A relative offset needs at least one real pair of explosion/target rows.
            if x_override.is_none() && !rows.clone().any(|r| v.can_appear(scene, wave, r + off)) {
                return "—".to_string();
            }
            columns(geom.landings(v, b, row, off))
        };
        let print = |label: &str, cells: &[String]| {
            out!(
                "  {:<16} {:<13} {:<4}",
                label,
                format!("{}~{}", batch.x.lo, batch.x.hi),
                flag,
            );
            print_cells(cells);
        };

        // Relative rows normally translate together. On the roof the first row's
        // explosion can be clamped to y = 0, changing the same/below windows.
        let cells: Vec<_> = (-span..=span).map(|off| window(2, off)).collect();
        print(v.key, &cells);
        if geom.row1_exception() {
            let first = ["—".to_string(), window(1, 0), window(1, 1)];
            if first[1..] != cells[1..] {
                print(&format!("{}@row1", v.key), &first);
            }
        }
    }
    Ok(())
}
