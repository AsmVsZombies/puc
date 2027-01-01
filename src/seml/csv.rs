//! CSV tables for SEML. The terminal and CSV share their observations but use
//! different precision and layout. The caller adds the UTF-8 BOM.

use super::report::{Column, Explode, Pogo, Pos, Rate, Refresh, Sample, Smash, Survive, WaveKind};
use super::stats::{edge_bound, no_neg_zero, Round};
use super::types::Params;
use super::zombie;

// --- ported numeric helpers (vendor/common/test.h) --------------------------

/// `vendor/common/test.h::format_mean_std`: `mean ± sd` with the sd rounded to
/// two significant figures and the mean shown at the same decimal place.
fn format_mean_std(mean: f64, sd: f64, suffix: &str, fallback_precision: i32) -> String {
    if !sd.is_finite() || sd <= 0.0 {
        let p = fallback_precision.max(0) as usize;
        return format!(
            "{:.*}{}±0{}",
            p,
            no_neg_zero(mean, p as i32),
            suffix,
            suffix
        );
    }
    let round_to = |value: f64, dp: i32| {
        let scale = 10f64.powi(dp);
        (value * scale).round() / scale
    };
    let mag = sd.log10().floor() as i32;
    let mut decimals = 1 - mag; // decimal places that keep 2 significant figures
    let mut sd_rounded = round_to(sd, decimals);
    // Rounding may bump the magnitude up (e.g. 0.0999 -> 0.10): re-fit decimals.
    if sd_rounded > 0.0 && (sd_rounded.log10().floor() as i32) > mag {
        decimals -= 1;
        sd_rounded = round_to(sd, decimals);
    }
    let mean_rounded = round_to(mean, decimals) + 0.0; // collapse -0.0 → +0.0
    let p = decimals.max(0) as usize;
    format!(
        "{:.*}{}±{:.*}{}",
        p, mean_rounded, suffix, p, sd_rounded, suffix
    )
}

/// [`format_mean_std`] for a proportion shown as `mean = p * scale` over `n`
/// independent units, except that p == 0 or 1 shows its exact-95%-interval end
/// at 2 significant figures.
fn format_rate_std(mean: f64, sd: f64, scale: f64, n: i64, suffix: &str, fallback: i32) -> String {
    match edge_bound(mean, scale, n, Round::SigFigs(2)) {
        Some(b) => format!("{}{}", b, suffix),
        None => format_mean_std(mean, sd, suffix, fallback),
    }
}

// --- zombie naming (vendor/seml/refresh/name.h) -----------------------------

// Keep the roster order from refresh/name.h. Summons, ducky tubes and
// flags are not roster choices. Yeti is present in every roster and omitted.
fn roster_zombies() -> impl Iterator<Item = (&'static str, i32)> {
    zombie::CN_ABBR.iter().copied().filter(|&(_, id)| {
        !matches!(
            id,
            zombie::FLAG | zombie::BACKUP_DANCER | zombie::DUCKY_TUBE | zombie::YETI | zombie::IMP
        )
    })
}

fn zombie_types_to_names(types: &[i32], fallback: &str) -> String {
    if types.is_empty() {
        return "无".to_string();
    }
    let mut s = String::new();
    for (abbr, id) in roster_zombies() {
        s.push_str(if types.contains(&id) { abbr } else { fallback });
    }
    s
}

// --- pos / survive ---------------------------------------------------------

fn percent(rate: Option<Rate>, show_std: bool, dp: usize) -> String {
    let Some(rate) = rate else {
        return String::new();
    };
    let mean = 100.0 * rate.mean;
    if show_std {
        format_rate_std(mean, 100.0 * rate.se, 100.0, rate.n, "%", dp as i32)
    } else {
        format!("{:.dp$}%", no_neg_zero(mean, dp as i32))
    }
}

fn row(s: &mut String, label: &str, cells: impl Iterator<Item = String>) {
    s.push_str(label);
    for cell in cells {
        s.push(',');
        s.push_str(&cell);
    }
    s.push('\n');
}

fn sampled_columns<'a>(
    columns: &[Column],
    samples: impl Iterator<Item = &'a Sample> + Clone,
    label: &str,
    show_std: bool,
) -> String {
    let mut s = String::new();
    let mut prev = None;
    row(
        &mut s,
        "",
        columns.iter().map(|col| {
            if prev.replace(col.wave_idx) == Some(col.wave_idx) {
                String::new()
            } else {
                col.wave_length.to_string()
            }
        }),
    );
    row(
        &mut s,
        "僵尸类别",
        columns.iter().map(|col| zombie::name(col.zombie_type)),
    );
    row(
        &mut s,
        &format!("{label}率"),
        samples.clone().map(|x| percent(x.rate, show_std, 2)),
    );
    row(
        &mut s,
        &format!("{label}数"),
        samples.clone().map(|x| x.count.to_string()),
    );
    row(&mut s, "总数", samples.map(|x| x.total.to_string()));
    s
}

pub(super) fn pos(report: &Pos, p: &Params) -> String {
    let (label, unit, span, dp) = if report.time_mode {
        ("到达", "时刻", "时间范围", 0)
    } else {
        ("存活", "坐标", "整数坐标", 3)
    };
    let samples = report.stats.iter().map(|st| &st.sample);
    let mut s = sampled_columns(&report.columns, samples, label, p.show_std);
    for (suffix, min) in [("min", true), ("max", false)] {
        row(
            &mut s,
            &format!("{unit}{suffix}"),
            report.stats.iter().map(|st| {
                let value = if min { st.min } else { st.max };
                value.map(|v| format!("{v:.dp$}")).unwrap_or_default()
            }),
        );
    }
    row(
        &mut s,
        span,
        report.stats.iter().map(|st| {
            // The simulator bins x by truncation towards zero.
            st.min
                .zip(st.max)
                .map(|(min, max)| format!("\"{},{}\"", min as i32, max as i32))
                .unwrap_or_default()
        }),
    );
    for label in ["", "累积概率"] {
        row(&mut s, label, report.columns.iter().map(|_| String::new()));
    }
    for &key in &report.keys {
        row(
            &mut s,
            &key.to_string(),
            report.stats.iter().map(|st| match st.cumulative(key) {
                None => String::new(),
                Some(r) if p.show_std => format_rate_std(r.mean, r.se, 1.0, r.n, "", 6),
                Some(r) => format!("{:.6}", r.mean),
            }),
        );
    }
    s
}

pub(super) fn survive(report: &Survive, p: &Params) -> String {
    let samples = report.stats.iter().map(|st| &st.sample);
    let mut s = sampled_columns(&report.columns, samples, "受击", p.show_std);
    for (label, hit) in [("受击均血", true), ("未受击均血", false)] {
        row(
            &mut s,
            label,
            report.stats.iter().map(|st| {
                let value = if hit { st.hit_hp } else { st.not_hit_hp };
                value.map(|v| format!("{v:.3}")).unwrap_or_default()
            }),
        );
    }
    s
}

// --- smash ------------------------------------------------------------------

pub(super) fn smash(report: &Smash, p: &Params) -> String {
    let mut s = String::from("单只红眼砸率,");
    for sm in &report.summary {
        s.push_str(&format!("w{},", sm.wave));
    }
    s.push_str("\n总和,");
    for sm in &report.summary {
        s.push_str(&percent(sm.sample.rate, p.show_std, 2));
        s.push(',');
    }
    s.push('\n');
    for &r in &report.spawn_rows {
        s.push_str(&format!("{r}路,"));
        for sm in &report.summary {
            s.push_str(&percent(sm.contribution(r), p.show_std, 2));
            s.push(',');
        }
        s.push('\n');
    }
    s.push_str("\n出生波数,组内砸率,砸中红眼数,总数,");
    let mut prev = None;
    for a in &report.actions {
        if prev.replace(a.wave) != Some(a.wave) {
            s.push_str(&format!("[w{}] ", a.wave));
        }
        s.push_str(&a.desc);
        s.push(',');
    }
    for r in &report.spawn_rows {
        s.push_str(&format!("{r}路,"));
    }
    s.push('\n');
    for item in &report.table {
        let sample = &item.sample;
        s.push_str(&format!(
            "{},{},{},{},",
            item.wave,
            percent(sample.rate, p.show_std, 2),
            sample.count,
            sample.total
        ));
        for &state in &item.op_states {
            s.push_str(match state {
                1 => "HIT",
                2 => "MISS",
                _ => "", // Dead, NotBorn
            });
            s.push(',');
        }
        for &r in &report.spawn_rows {
            s.push_str(&format!("{},", item.by_row[r - 1]));
        }
        s.push('\n');
    }
    s
}

// --- explode ----------------------------------------------------------------

pub(super) fn explode(report: &Explode, p: &Params) -> String {
    let waves = &report.waves;
    let mut s = String::new();
    const GROUPS: [&str; 6] = [
        "炮伤",
        "瞬伤",
        "损伤",
        "炸上行瞬伤",
        "炸本行瞬伤",
        "炸下行瞬伤",
    ];
    for label in GROUPS {
        s.push(',');
        s.push_str(label);
        for _ in waves {
            s.push(',');
        }
    }
    s.push('\n');

    let height = waves
        .iter()
        .map(|w| w.actions.len())
        .max()
        .unwrap_or_default();
    for i in 0..height {
        if i + 1 == height {
            s.push_str("时刻");
        }
        s.push(',');
        for _ in GROUPS {
            for wave in waves {
                if let Some(action) = wave.actions.get(i) {
                    s.push_str(action);
                }
                s.push(',');
            }
            s.push(',');
        }
        s.push('\n');
    }

    let first = waves.iter().map(|w| w.start_tick).min().unwrap_or(0);
    let last = waves.iter().map(|w| w.end_tick()).max().unwrap_or(-1);
    let mut cells = Vec::with_capacity(waves.len());
    for tick in first..=last {
        s.push_str(&format!("{tick},"));
        cells.clear();
        for wave in waves {
            let index = usize::try_from(tick - wave.start_tick).ok();
            cells.push(index.and_then(|i| wave.ticks.get(i)));
        }
        for group in 0..GROUPS.len() {
            // Highlight the last minimum only when there are multiple samples.
            let mut best = None;
            let mut minimum = f64::INFINITY;
            let mut present = 0;
            for (i, tick) in cells.iter().enumerate() {
                if let Some(row) = tick {
                    present += 1;
                    if row[group].mean <= minimum {
                        minimum = row[group].mean;
                        best = Some(i);
                    }
                }
            }
            for (i, tick) in cells.iter().enumerate() {
                if let Some(row) = tick {
                    let estimate = row[group];
                    let cell = if !p.show_std {
                        format!("{:.3}", estimate.mean)
                    } else if estimate.mean == 0.0 {
                        // Non-negative damage averages to zero only when all runs do.
                        "0".to_string()
                    } else {
                        format_mean_std(estimate.mean, estimate.se, "", 3)
                    };
                    if present > 1 && best == Some(i) {
                        s.push('[');
                        s.push_str(&cell);
                        s.push(']');
                    } else {
                        s.push_str(&cell);
                    }
                }
                s.push(',');
            }
            s.push(',');
        }
        s.push('\n');
    }
    s
}

// --- refresh ----------------------------------------------------------------

pub(super) fn refresh(report: &Refresh, p: &Params) -> String {
    let activate = p.activate.unwrap_or(false);
    let dance = if !p.dance.unwrap_or(false) {
        "无dance"
    } else if activate {
        "dance快"
    } else {
        "dance慢"
    };
    let kind = match report.wave_kind() {
        WaveKind::Normal => "普通波",
        WaveKind::Flag => "旗帜波",
        WaveKind::Mixed => "普通波和旗帜波",
    };
    let mut s = format!(
        "测试环境: {} {} {} {} {}\n必出类型: {}\n禁出类型: {}\n",
        report.scene,
        kind,
        if activate { "激活" } else { "分离" },
        dance,
        if p.natural.unwrap_or(false) {
            "自然出怪"
        } else {
            "均匀出怪"
        },
        zombie_types_to_names(p.require.as_deref().unwrap_or_default(), ""),
        zombie_types_to_names(p.ban.as_deref().unwrap_or_default(), ""),
    );
    if report.has_actions() {
        s.push(',');
        for wave in &report.waves {
            s.push_str(&wave.actions);
            s.push(',');
        }
        s.push('\n');
    }
    s.extend(roster_zombies().map(|(abbr, _)| abbr));
    s.push(',');
    for wave in &report.waves {
        s.push_str(&format!("w{},", wave.number));
    }
    s.push_str("总计\n");
    let mut write_rates = |label: &str, rates: &[Rate]| {
        row(
            &mut s,
            label,
            rates.iter().map(|&r| percent(Some(r), p.show_std, 3)),
        );
    };
    write_rates("平均意外率", &report.averages);
    for (types, rates) in &report.rosters {
        write_rates(&zombie_types_to_names(types, "　"), rates);
    }
    s
}

// --- pogo -------------------------------------------------------------------

pub(super) fn pogo(report: &Pogo) -> String {
    let mut s = String::from("时刻,收上行跳跳左,右,收本行跳跳左,右,收下行跳跳左,右,\n");
    for tick in &report.ticks {
        s.push_str(&tick.tick.to_string());
        s.push(',');
        for ranges in tick.rows() {
            s.push_str(&ranges.joined(|r| r.min.to_string()));
            s.push(',');
            s.push_str(&ranges.joined(|r| r.max.to_string()));
            s.push(',');
        }
        s.push('\n');
    }
    s
}
