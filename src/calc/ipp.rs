//! `puc ipp` — 热过渡 (hot transition).
//!
//! Given a transition timing, compute the landing-column windows that hit both the
//! zomboni (冰车) and the digger (矿工) together — for back/front yard (收两行/收三行) and roof
//! per cob column.
//!
//! When the accelerated-wave length (`wave_len`) is supplied, also compute the fastest garg's
//! x at the transition (it spawned `wave_len` earlier and is iced at `ice` of the new wave)
//! and the cob column for that "virtual" position (炸虚落点). Omitting `wave_len` skips the
//! 炸虚落点 calculation. `ice <= 0` means no ice.

use super::{fmt_col, Wave};
use crate::{positions, variants};

// back/front collect offsets: (zomboni_lo_off, zomboni_hi_off, miner_lo_off, miner_hi_off)
const BACK2: (i32, i32, i32, i32) = (107, 274, 57, 199);
const BACK3: (i32, i32, i32, i32) = (104, 271, 50, 192);
const FRONT2: (i32, i32, i32, i32) = (106, 273, 54, 196);
const FRONT3: (i32, i32, i32, i32) = (99, 266, 43, 185);

// roof cob horizontal damage distance per cob column (1,2,3,4,5,6,7/8), for hit above/same/below
const ROOF_ABOVE: [i32; 7] = [115, 115, 115, 115, 115, 113, 111];
const ROOF_SAME: [i32; 7] = [111, 114, 115, 115, 115, 115, 115];
const ROOF_BELOW: [i32; 7] = [21, 67, 88, 102, 110, 114, 114];

fn car_miner_range(
    car_fast: f32,
    car_slow: f32,
    miner_fast: f32,
    miner_slow: f32,
    off: (i32, i32, i32, i32),
) -> (f64, f64) {
    let (zlo, zhi, mlo, mhi) = off;
    let zomboni_lo = (car_slow.floor() as f64 - zlo as f64) / 80.0;
    let zomboni_hi = (car_fast.floor() as f64 + zhi as f64) / 80.0;
    let miner_lo = (miner_slow.floor() as f64 - mlo as f64) / 80.0;
    let miner_hi = (miner_fast.floor() as f64 + mhi as f64) / 80.0;
    (zomboni_lo.max(miner_lo), zomboni_hi.min(miner_hi))
}

// Like `fmt_range`, but an empty interval keeps its raw (reversed) endpoints so the user sees
// how far apart the zomboni and digger windows are.
fn fmt_ipp_range(lo: f64, hi: f64) -> String {
    if lo > hi + 1e-9 {
        format!("—({}~{})", fmt_col(lo), fmt_col(hi))
    } else {
        format!("{}~{}", fmt_col(lo), fmt_col(hi))
    }
}

pub fn run(transition: i32, wave_len: Option<i32>, ice: i32) -> Result<(), String> {
    if transition < 0 {
        return Err(t!("calc_bad_time").to_string());
    }

    let new_wave_ice: Vec<i32> = if ice > 0 { vec![ice] } else { vec![] };
    // 炸虚落点 depends on the accelerated-wave length; skip it when wave_len is absent.
    let virtual_landing = match wave_len {
        Some(wave_len) => {
            if wave_len < 0 {
                return Err(t!("ipp_wave_len_nonnegative").to_string());
            }
            // On the garg's clock the ice is at wave_len + ice and the transition at
            // wave_len + transition.
            let garg_ice: Vec<i32> = new_wave_ice.iter().map(|&i| wave_len + i).collect();
            let garg_x = positions::garg_x(&garg_ice, wave_len + transition).0;
            let virtual_cob = (garg_x.floor() as f64 - 126.0) / 80.0;
            Some((wave_len, garg_x, virtual_cob))
        }
        None => None,
    };

    // Zomboni and digger of the new wave at the transition (both ignore ice while digging/driving),
    // and whether the whole batch is inside the damage domain (the same test as coord's 全伤).
    let at = |key: &str| -> Result<(f32, f32, bool), String> {
        let v = variants::select(Some(key))?[0];
        let (a, b) = positions::x_motion(v, Wave::Normal, &new_wave_ice, transition)
            .ok_or_else(|| t!("ipp_gone", zombie = key).to_string())?;
        let (a, b) = (a as f32, b as f32);
        let full = v.dmg_range.0 as f32 <= a.trunc() && b.trunc() <= v.dmg_range.1 as f32;
        Ok((a, b, full))
    };
    let (car_fast, car_slow, car_full) = at("zomboni")?;
    let (miner_fast, miner_slow, miner_full) = at("digger")?;
    let both_full = car_full && miner_full;
    let yard = |off| {
        let (lo, hi) = car_miner_range(car_fast, car_slow, miner_fast, miner_slow, off);
        if !both_full {
            "—".to_string()
        } else if lo > hi + 1e-9 {
            fmt_ipp_range(lo, hi)
        } else {
            // Landing columns stay within the field, as in coord.
            fmt_ipp_range(lo.max(0.0), hi.min(10.0))
        }
    };

    match virtual_landing {
        Some((wave_len, garg_x, virtual_cob)) => outln!(
            "ipp transition={} wave_len={} ice={} garg_x={} cob_col={}",
            transition,
            wave_len,
            ice,
            fmt_col(garg_x as f64),
            fmt_col(virtual_cob),
        ),
        None => outln!("ipp transition={}", transition),
    }

    outln!(
        "  {:<6} {:<2}={:<12} {:<2}={}",
        t!("ipp_back"),
        t!("ipp_two_rows"),
        yard(BACK2),
        t!("ipp_three_rows"),
        yard(BACK3)
    );
    outln!(
        "  {:<6} {:<2}={:<12} {:<2}={}",
        t!("ipp_front"),
        t!("ipp_two_rows"),
        yard(FRONT2),
        t!("ipp_three_rows"),
        yard(FRONT3)
    );

    // roof: single cob-landing column to hit zomboni at the row above/same/below, per cob col.
    outln!(
        "  {} {:<8} {:<8} {}",
        t!("ipp_roof"),
        t!("ipp_above"),
        t!("ipp_same"),
        t!("ipp_below")
    );
    let labels = ["1", "2", "3", "4", "5", "6", "7/8"];
    for i in 0..7 {
        let col = |d: i32| {
            if car_full {
                fmt_col((car_fast.floor() as f64 - d as f64 + 7.0) / 80.0)
            } else {
                "—".to_string()
            }
        };
        outln!(
            "  {:<6} {:<8} {:<8} {}",
            labels[i],
            col(ROOF_ABOVE[i]),
            col(ROOF_SAME[i]),
            col(ROOF_BELOW[i])
        );
    }
    Ok(())
}
