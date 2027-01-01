//! `puc seml reuse <file>` — cob-cannon reuse scheduler.
//!
//! Given a SEML scenario plus the `ncobs:` (cannon pool size) and `loop:` headers,
//! reports which earlier shot's cannon each later shot reuses. Shots are ordered
//! globally by launch time and cannons are assigned FIFO / round-robin, so the
//! shot at global index `i` reuses the cannon last used by shot `i - ncobs`; the
//! gap between them is the actual recharge interval (must be `>= 3475`cs to be
//! feasible). This is pure timing math — the emulator is not involved.

use std::cmp::Reverse;

use super::parser;
use super::types::Action;

/// Cob cannon recharge time (cs).
const RECHARGE: i128 = 3475;

/// Identify shots by their SEML landing labels, schedule by the launch clock.
struct Shot {
    wave: i128,   // source wave, extended across cycles (w0 precedes w1)
    landing: i32, // effect time relative to the source wave
    launch: i128, // absolute, can be negative; ncobs × cycle length can exceed i64
}

pub fn run_text(text: &str, compact: bool, strict: bool) -> Result<(), String> {
    let parsed = parser::parse(text, strict, super::SemlType::Reuse)?;
    // `parse_int_arg` already guarantees ncobs > 0 when present.
    let ncobs = parsed
        .params
        .ncobs
        .ok_or_else(|| t!("seml_need_ncobs").to_string())? as usize;
    let looping = parsed.params.r#loop.unwrap_or(false);

    // A pair can land together but fire on different ticks. Pool shots descend
    // another 40 px at 8 px per tick (Projectile::UpdateLobMotion).
    let backyard = parsed.config.setting.scene == "FE";
    let mut base: Vec<Shot> = Vec::new();
    let mut cycle_len = 0;
    for wave in &parsed.config.waves {
        for action in &wave.actions {
            if let Action::Cob {
                time, positions, ..
            } = action
            {
                for pos in positions {
                    let flight = if backyard && matches!(pos.row, 3 | 4) {
                        378
                    } else {
                        373
                    };
                    base.push(Shot {
                        wave: i128::from(wave.wave_num),
                        landing: *time,
                        launch: cycle_len + i128::from(*time) - flight,
                    });
                }
            }
        }
        cycle_len += i128::from(wave.wave_length);
    }
    base.sort_by_key(|s| s.launch);
    let waves_per_cycle = parsed.config.waves.len() as i128;
    let per_cycle = base.len();
    if per_cycle == 0 {
        return Err(t!("seml_no_cob_action").to_string());
    }

    outln!("seml reuse ncobs={} loop={}", ncobs, looping);

    // In compact mode only failing reuses (recharge gap < 3475cs) are printed and a
    // lone `all ok` is shown when nothing fails; the `next:` line is kept either way.
    let mut any_fail = false;

    if looping {
        // Pre-firing a shot can place it in the previous cycle. At equal
        // phases the earlier source cycle goes first, then written order.
        let mut order: Vec<_> = (0..per_cycle).collect();
        order.sort_by_cached_key(|&i| {
            (
                base[i].launch.rem_euclid(cycle_len),
                Reverse(base[i].launch),
            )
        });

        // Keep the report in absolute source-time order. Jump directly to
        // the target rank, even when the pool spans many cycles.
        let mut target_rank = vec![0; per_cycle];
        for (rank, &i) in order.iter().enumerate() {
            target_rank[i] = rank + ncobs;
        }
        for (src, rank) in base.iter().zip(target_rank) {
            let target = &base[order[rank % per_cycle]];
            // Convert from the target's launch cycle back to its source
            // cycle. A delayed shot can originate in w0 or an earlier wave.
            let cycles = src.launch.div_euclid(cycle_len) + (rank / per_cycle) as i128
                - target.launch.div_euclid(cycle_len);
            let dst = Shot {
                wave: target.wave + cycles * waves_per_cycle,
                landing: target.landing,
                launch: target.launch + cycles * cycle_len,
            };
            any_fail |= emit_line(src, &dst, compact);
        }
    } else {
        for (src, dst) in base.iter().zip(base.iter().skip(ncobs)) {
            any_fail |= emit_line(src, dst, compact);
        }
    }

    if compact && !any_fail {
        outln!("all ok");
    }
    if !looping {
        // FIFO leaves the last ncobs shots on distinct cannons. They are
        // already in recharge order, after any cannons that never fired.
        out!("next:");
        for _ in per_cycle..ncobs {
            out!(" -inf");
        }
        for shot in &base[per_cycle.saturating_sub(ncobs)..] {
            out!(" {}", shot.launch + RECHARGE - cycle_len);
        }
        outln!();
    }

    Ok(())
}

/// Emit one reuse line and report whether it failed (recharge gap < 3475cs, flagged
/// `(!)`). In compact mode successful reuses are suppressed (nothing printed).
fn emit_line(src: &Shot, dst: &Shot, compact: bool) -> bool {
    let elapsed = dst.launch - src.launch;
    let fail = elapsed < RECHARGE;
    if !compact || fail {
        let flag = if fail { " (!)" } else { "" };
        outln!(
            "w{} {} -> w{} {}: {}cs{}",
            src.wave,
            src.landing,
            dst.wave,
            dst.landing,
            elapsed,
            flag
        );
    }
    fail
}
