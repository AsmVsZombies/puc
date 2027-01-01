//! Aligned terminal tables for simulation results.

use super::report::{Action, Explode, Pogo, Pos, Rate, Refresh, Smash, Survive, WaveKind};
use super::stats::{edge_bound, no_neg_zero, Round};
use super::types::Params;
use super::zombie;

// --- small helpers ----------------------------------------------------------

fn percent(rate: Option<Rate>, show_std: bool, dp: usize) -> String {
    let Some(rate) = rate else {
        return "—".into();
    };
    let mean = no_neg_zero(100.0 * rate.mean, dp as i32);
    if !show_std {
        return format!("{mean:.dp$}%");
    }
    if let Some(bound) = edge_bound(100.0 * rate.mean, 100.0, rate.n, Round::Decimals(dp as i32)) {
        return format!("{bound}%");
    }
    let se = no_neg_zero(100.0 * rate.se, dp as i32);
    format!("{mean:.dp$}±{se:.dp$}%")
}

fn probability(rate: Rate, show_std: bool) -> String {
    if !show_std {
        return format!("{:.6}", rate.mean);
    }
    edge_bound(rate.mean, 1.0, rate.n, Round::Decimals(6))
        .unwrap_or_else(|| format!("{:.6}±{:.6}", rate.mean, rate.se))
}

fn optional(value: Option<f64>, dp: usize) -> String {
    value.map_or_else(|| "—".into(), |v| format!("{v:.dp$}"))
}

// --- pos --------------------------------------------------------------------

pub(super) fn pos(report: &Pos, p: &Params, compact: bool) {
    let rows = p
        .rows
        .as_ref()
        .map(|rows| {
            let digits: String = rows.iter().map(|r| r.to_string()).collect();
            format!(" rows={digits}")
        })
        .unwrap_or_default();
    let (mode, rate, count, min, max, dp) = if report.time_mode {
        (
            "time",
            t!("seml_arrival_rate"),
            t!("seml_arrival_count"),
            t!("seml_tick_min"),
            t!("seml_tick_max"),
            0,
        )
    } else {
        (
            "pos",
            t!("seml_alive_rate"),
            t!("seml_alive_count"),
            t!("seml_x_min"),
            t!("seml_x_max"),
            1,
        )
    };
    outln!("seml pos mode={} repeat={}{}", mode, report.repeat, rows);
    outln!(
        "  {:<6} {:<8} {:<14} {:<10} {:<8} {:<8}",
        "wave",
        "zombie",
        rate,
        count,
        min,
        max
    );
    for (col, st) in report.columns.iter().zip(&report.stats) {
        outln!(
            "  {:<6} {:<8} {:<14} {:<10} {:<8} {:<8}",
            col.wave_idx + 1,
            zombie::name_i18n(col.zombie_type),
            percent(st.sample.rate, p.show_std, 2),
            st.sample.count,
            optional(st.min, dp),
            optional(st.max, dp),
        );
    }
    if compact || report.keys.is_empty() {
        return;
    }

    outln!("\n  {}", t!("seml_cumulative_prob"));
    out!("  {:<8}", if report.time_mode { "tick" } else { "x" });
    for col in &report.columns {
        let label = format!(
            "w{}{}",
            col.wave_idx + 1,
            zombie::name_i18n(col.zombie_type)
        );
        out!(" {:<16}", label);
    }
    outln!();
    for &key in &report.keys {
        out!("  {:<8}", key);
        for st in &report.stats {
            let value = st
                .cumulative(key)
                .map(|r| probability(r, p.show_std))
                .unwrap_or_default();
            out!(" {:<16}", value);
        }
        outln!();
    }
}

// --- smash ------------------------------------------------------------------

pub(super) fn smash(report: &Smash, p: &Params, compact: bool) {
    let protect: Vec<_> = report
        .protect_positions
        .iter()
        .map(|pp| format!("{}{}{}", pp.row, pp.col, if pp.is_cob { "" } else { "'" }))
        .collect();
    outln!(
        "seml smash repeat={} protect={}",
        report.repeat,
        protect.join(" ")
    );
    outln!(
        "  {:<6} {:<16} {:<10} {}",
        "wave",
        t!("seml_smash_rate"),
        t!("seml_smash_over_total"),
        t!("seml_by_row")
    );
    for row in &report.summary {
        let s = &row.sample;
        let by_row: Vec<_> = report
            .spawn_rows
            .iter()
            .map(|&lane| format!("{lane}={}", percent(row.contribution(lane), p.show_std, 2)))
            .collect();
        outln!(
            "  {:<6} {:<16} {:<10} {}",
            row.wave,
            percent(s.rate, p.show_std, 2),
            format!("{}/{}", s.count, s.total),
            by_row.join(" "),
        );
    }
    if !compact && !report.table.is_empty() && !report.actions.is_empty() {
        outln!("\n  {}", t!("seml_by_effective_ops"));
        for row in &report.table {
            let s = &row.sample;
            let ops = effective_smash_ops(&report.actions, &row.op_states);
            outln!(
                "  [w{}] [{}] {} ({}/{})",
                row.wave,
                ops,
                percent(s.rate, p.show_std, 2),
                s.count,
                s.total,
            );
        }
    }
}

fn effective_smash_ops(actions: &[Action], states: &[u8]) -> String {
    let mut ops = String::new();
    let mut last = None;
    for (a, &state) in actions.iter().zip(states) {
        if state != 1 {
            continue;
        }
        if last == Some(a.wave) {
            ops.push_str(", ");
        } else {
            if last.is_some() {
                ops.push_str("; ");
            }
            ops.push_str(&format!("w{} ", a.wave));
            last = Some(a.wave);
        }
        ops.push_str(&a.desc);
    }
    if ops.is_empty() {
        "—".into()
    } else {
        ops
    }
}

// --- explode ----------------------------------------------------------------

pub(super) fn explode(report: &Explode, compact: bool) {
    outln!("seml explode repeat={}", report.repeat);
    for (wi, wave) in report.waves.iter().enumerate() {
        outln!(
            "\n  wave={} start_tick={} actions={}",
            wi + 1,
            wave.start_tick,
            if wave.actions.is_empty() {
                "—".to_string()
            } else {
                wave.actions.join(" ")
            }
        );
        outln!(
            "    {:<8} {:<10} {:<10} {:<10} {:<12}",
            "tick",
            t!("seml_blast_above"),
            t!("seml_blast_same"),
            t!("seml_blast_below"),
            t!("seml_hp_loss")
        );
        for (idx, [_, _, hp, above, same, below]) in wave.ticks.iter().enumerate() {
            let tick = wave.start_tick + idx as i64;
            if compact && !sample_tick(tick, wave.start_tick, wave.end_tick()) {
                continue;
            }
            outln!(
                "    {:<8} {:<10.3} {:<10.3} {:<10.3} {:<12.3}",
                tick,
                above.mean,
                same.mean,
                below.mean,
                hp.mean,
            );
        }
    }
}

fn sample_tick(tick: i64, start: i64, end: i64) -> bool {
    tick == start || tick == end || tick % 50 == 0
}

// --- refresh ----------------------------------------------------------------

pub(super) fn refresh(report: &Refresh, p: &Params, compact: bool) {
    outln!(
        "seml refresh repeat={} scene={} wave={}",
        report.repeat,
        report.scene,
        match report.wave_kind() {
            WaveKind::Normal => "normal",
            WaveKind::Flag => "flag",
            WaveKind::Mixed => "mixed",
        }
    );
    out!("  {:<16}", "");
    for wave in &report.waves {
        out!(" {:<15}", format!("w{}", wave.number));
    }
    outln!(" {}", t!("seml_refresh_total"));
    if report.has_actions() {
        out!("  {:<16}", "");
        for wave in &report.waves {
            out!(" {:<15}", wave.actions);
        }
        outln!();
    }

    let print_row = |name: &str, rates: &[Rate]| {
        let mut line = format!("  {:<16}", name);
        for rate in rates {
            line.push_str(&format!(" {:<15}", percent(Some(*rate), p.show_std, 3)));
        }
        outln!("{}", line.trim_end());
    };
    print_row(&t!("seml_refresh_avg"), &report.averages);
    if compact {
        return;
    }
    for (types, rates) in report.rosters.iter().take(20) {
        let mut label: String = types
            .iter()
            .filter(|&&id| id != zombie::YETI)
            .map(|&id| zombie::name_i18n(id))
            .collect();
        if label.is_empty() {
            label = t!("seml_none").to_string();
        }
        print_row(&label, rates);
    }
}

// --- pogo -------------------------------------------------------------------

pub(super) fn pogo(report: &Pogo, compact: bool) {
    outln!(
        "seml pogo repeat={} start_tick={} wave_length={}",
        report.repeat,
        report.start_tick,
        report.wave_length
    );
    outln!(
        "  {:<8} {:<14} {:<14} {:<14}",
        "tick",
        t!("seml_pogo_above"),
        t!("seml_pogo_same"),
        t!("seml_pogo_below")
    );
    let visible = report.ticks.iter().filter(|tick| tick.sampled());
    let (Some(first), Some(last)) = (visible.clone().next(), visible.clone().next_back()) else {
        return;
    };
    for tick in visible {
        if compact && !sample_tick(tick.tick, first.tick, last.tick) {
            continue;
        }
        let [above, same, below] = tick
            .rows()
            .map(|ranges| ranges.joined(|r| format!("{}~{}", r.min, r.max)));
        outln!(
            "  {:<8} {:<14} {:<14} {:<14}",
            tick.tick,
            above,
            same,
            below
        );
    }
}

// --- survive -----------------------------------------------------------------

pub(super) fn survive(report: &Survive, p: &Params) {
    outln!(
        "seml survive repeat={} hitThres={}",
        report.repeat,
        report.hit_thres,
    );
    outln!(
        "  {:<6} {:<8} {:<14} {:<10} {:<10} {:<10}",
        "wave",
        "zombie",
        t!("seml_hit_rate"),
        t!("seml_hit_count"),
        t!("seml_hit_avg_hp"),
        t!("seml_nothit_avg_hp")
    );
    for (col, st) in report.columns.iter().zip(&report.stats) {
        outln!(
            "  {:<6} {:<8} {:<14} {:<10} {:<10} {:<10}",
            col.wave_idx + 1,
            zombie::name_i18n(col.zombie_type),
            percent(st.sample.rate, p.show_std, 2),
            st.sample.count,
            optional(st.hit_hp, 1),
            optional(st.not_hit_hp, 1),
        );
    }
}
