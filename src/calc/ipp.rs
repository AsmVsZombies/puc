//! `puc ipp` — hot transition. Ground shots collect the whole zomboni and digger
//! batches. Roof shots collect the whole zomboni batch for the requested row.

use super::geometry::{garg_safe, Batch, Geometry, Span};
use super::{fmt_col, fmt_pixel, ExplodeKind, SceneArg, Wave};
use crate::{positions, variants};

fn yard_range(window: Span) -> String {
    let legal = window.intersect(Span::COB_FIELD);
    if window.is_empty() {
        // Preserve the gap between incompatible car and digger windows.
        format!("—({})", window.columns())
    } else if legal.is_empty() {
        "—".to_string()
    } else {
        legal.columns()
    }
}

pub fn run(transition: i32, wave_len: Option<i32>, ice: i32) -> Result<(), String> {
    if transition < 0 {
        return Err(t!("calc_bad_time").to_string());
    }
    if wave_len.is_some_and(|len| len < 0) {
        return Err(t!("ipp_wave_len_nonnegative").to_string());
    }
    let new_ice = (ice > 0 && ice <= transition).then_some(ice);
    let motion = |v: &variants::Variant| {
        positions::x_motion(v, Wave::Normal, new_ice.as_slice(), transition)
            .map(Batch::new)
            .ok_or_else(|| t!("ipp_gone", zombie = v.key).to_string())
    };
    let car = variants::get("zomboni");
    let cars = motion(car)?;
    let diggers = [variants::get("digger"), variants::get("digger_reverse")];
    // During the turn, some diggers can already be walking back with a different
    // defense box. Each phase contributes only its own positions.
    let miners: Vec<_> = diggers
        .iter()
        .filter_map(|&v| {
            positions::sample_at(v, Wave::Normal, new_ice.as_slice(), transition).map(|s| (v, s))
        })
        .collect();
    if miners.is_empty() {
        // An early wave has positions but is not damageable yet. An expired one is an error.
        motion(diggers[0])?;
    }
    let car_full = cars.full(car);
    let both_full =
        car_full && !miners.is_empty() && miners.iter().all(|(v, s)| Batch::sample(s).full(v));

    if let Some(len) = wave_len {
        let tick = len
            .checked_add(transition)
            .ok_or("wave_len + transition > i32::MAX")?;
        let garg_ice = new_ice.map(|i| len + i);
        let x = positions::garg_x(garg_ice.as_slice(), tick).0;
        outln!(
            "ipp transition={} wave_len={} ice={} garg_x={} cob_col={}",
            transition,
            len,
            ice,
            fmt_col(x as f64),
            garg_safe(x),
        );
    } else {
        outln!("ipp transition={}", transition);
    }

    for (scene, label) in [
        (SceneArg::Pe, t!("ipp_back")),
        (SceneArg::De, t!("ipp_front")),
    ] {
        let geom = Geometry::new(scene, ExplodeKind::Cob, None)?;
        let yard = |above| {
            if !both_full {
                return "—".to_string();
            }
            let mut window = geom.yard_window(car, cars, above);
            for (v, s) in &miners {
                window = window.intersect(geom.yard_window(v, Batch::sample(s), above));
            }
            yard_range(window)
        };
        outln!(
            "  {:<6} {:<2}={:<12} {:<2}={}",
            label,
            t!("ipp_two_rows"),
            yard(false),
            t!("ipp_three_rows"),
            yard(true),
        );
    }

    outln!(
        "  {} {:<8} {:<8} {}",
        t!("ipp_roof"),
        t!("ipp_above"),
        t!("ipp_same"),
        t!("ipp_below")
    );
    for (tail, label) in (1..=7).zip(["1", "2", "3", "4", "5", "6", "7/8"]) {
        let geom = Geometry::new(SceneArg::Re, ExplodeKind::Cob, Some(tail))?;
        let col = |row, off| {
            if car_full {
                if let Some(hit) = geom.landings(car, cars, row, off).first() {
                    return fmt_pixel(hit.lo);
                }
            }
            "—".to_string()
        };
        let same = col(2, 0);
        let below = col(2, 1);
        outln!("  {:<6} {:<8} {:<8} {}", label, col(2, -1), same, below);
        if geom.row1_exception() {
            let same1 = col(1, 0);
            let below1 = col(1, 1);
            if same1 != same || below1 != below {
                outln!("  {:<6} {:<8} {:<8} {}", "1@row1", "—", same1, below1);
            }
        }
    }
    Ok(())
}
