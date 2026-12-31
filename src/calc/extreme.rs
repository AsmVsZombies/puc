//! `puc extreme` — 慢速 / 快速计算器 (extreme slow / fast).
//!
//! Given the walk-time(s) (cs) of stacked zombies of one `--type` (garg / ladder / jack) in a
//! lane, sum their advance distances to get the extreme coordinate: `coord = R − Σ dᵢ` with `R`
//! the type's spawn x and `dᵢ` the distance walked in `tᵢ`; multiple walk times = same-lane
//! stacked segments. `--slow` uses the least-advanced realization (right spawn, shortest walk)
//! and (for garg) reports 收两行 / 后院收三行 / 前院收三行; `--fast` the most-advanced one and
//! (for garg) the 正好不伤 (just-not-hitting) column. ladder / jack report the coordinate only.
//! `ice` ticks apply to every segment on its own clock.

use super::fmt_col;
use crate::positions;
use crate::zmc::{self, ZombieType};
use clap::ValueEnum;

/// Slowest (least-advanced) vs fastest (most-advanced) realization.
#[derive(Clone, Copy, PartialEq, ValueEnum)]
pub enum Speed {
    Slow,
    Fast,
}

/// Which zombie type is stacked in the lane.
#[derive(Clone, Copy, PartialEq, ValueEnum)]
pub enum ExtremeType {
    Garg,
    Ladder,
    Jack,
}

impl ExtremeType {
    fn zombie(self) -> ZombieType {
        match self {
            ExtremeType::Garg => ZombieType::Gargantuar,
            ExtremeType::Ladder => ZombieType::Ladder,
            ExtremeType::Jack => ZombieType::JackInTheBox,
        }
    }

    fn name(self) -> &'static str {
        match self {
            ExtremeType::Garg => "garg",
            ExtremeType::Ladder => "ladder",
            ExtremeType::Jack => "jack",
        }
    }
}

pub fn run(speed: Speed, ty: ExtremeType, walk: &[i32], ice: &[i32]) -> Result<(), String> {
    if walk.is_empty() {
        return Err(t!("extreme_need_walk").to_string());
    }
    if walk.iter().any(|&t| t < 0) {
        return Err(t!("calc_bad_time").to_string());
    }
    let spawn = zmc::zombie_data(ty.zombie()).spawn;
    let (r, speed_name) = match speed {
        Speed::Slow => (spawn.1 as f64, "slow"),
        Speed::Fast => (spawn.0 as f64, "fast"),
    };
    let total: f64 = walk
        .iter()
        .map(|&t| {
            let (lo, hi) = positions::walked(ty.zombie(), ice, t);
            if speed == Speed::Slow {
                lo
            } else {
                hi
            }
        })
        .sum();
    // The game's f32 x.
    let coord = (r - total) as f32 as f64;

    let mut line = format!(
        "extreme {} type={} walk={} coord={}",
        speed_name,
        ty.name(),
        walk.iter()
            .map(|t| t.to_string())
            .collect::<Vec<_>>()
            .join(","),
        fmt_col(coord),
    );
    if !ice.is_empty() {
        let s: Vec<String> = ice.iter().map(|t| t.to_string()).collect();
        line.push_str(&format!(" ice={}", s.join(",")));
    }
    // Safe landing columns are garg-specific defense geometry; ladder/jack get coordinate only.
    if ty == ExtremeType::Garg {
        let c = coord.trunc();
        match speed {
            Speed::Slow => {
                // (rightmost cob that still hits the row above): (coord - dist)/80
                line.push_str(&format!(
                    " two_rows={} three_rows_pe={} three_rows_de={}",
                    fmt_col((c - 125.0) / 80.0), // 收两行
                    fmt_col((c - 118.0) / 80.0), // 后院收三行
                    fmt_col((c - 111.0) / 80.0), // 前院收三行
                ));
            }
            Speed::Fast => {
                line.push_str(&format!(" just_safe={}", fmt_col((c - 126.0) / 80.0)));
                // 正好不伤
            }
        }
    }
    outln!("{}", line);
    Ok(())
}
