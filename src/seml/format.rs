//! Clean aligned-text output for each calculator's result JSON. Numbers are
//! derived the same way the standalone CSV drivers do (rates, averages, SEs);
//! the `std:` header toggles `± se` columns.

use serde_json::Value;
use std::collections::BTreeSet;

use super::parser::max_rows;
use super::stats::{edge_bound, sample_standard_error, Round};
use super::types::Params;
use super::zombie;

// --- small helpers ----------------------------------------------------------

fn f(v: &Value, key: &str) -> Option<f64> {
    v.get(key).and_then(|x| x.as_f64())
}
fn i(v: &Value, key: &str) -> i64 {
    v.get(key).and_then(|x| x.as_i64()).unwrap_or(0)
}
fn arr<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    v.get(key)
        .and_then(|x| x.as_array())
        .map(|a| a.as_slice())
        .unwrap_or(&[])
}
fn hist(v: &Value) -> Option<&serde_json::Map<String, Value>> {
    v.get("histogram").and_then(|x| x.as_object())
}

/// Binomial proportion (percent) and its standard error.
fn rate_pct(num: i64, den: i64) -> (f64, f64) {
    if den <= 0 {
        return (0.0, 0.0);
    }
    let p = num as f64 / den as f64;
    let se = (p * (1.0 - p) / den as f64).sqrt();
    (100.0 * p, 100.0 * se)
}

/// If `v` rounds to zero at `dp` decimals, returns `+0.0` so a value that would
/// display as zero (e.g. tiny negative FP noise in refresh rates) never prints
/// with a spurious `-` sign as `-0.00`. Non-zero values pass through unchanged,
/// leaving the final rounding to the formatter (no double-rounding).
pub(super) fn no_neg_zero(v: f64, dp: i32) -> f64 {
    let scale = 10f64.powi(dp);
    if (v * scale).round() == 0.0 {
        0.0
    } else {
        v
    }
}

/// `n` is the number of independent units behind the estimate; with `std:`
/// on, an estimate of exactly 0% or 100% shows its exact-95%-interval end.
fn fmt_pct(mean: f64, se: f64, n: i64, show_std: bool) -> String {
    fmt_pct_dp(mean, se, n, show_std, 2)
}

/// [`fmt_pct`] with `dp` decimal places.
fn fmt_pct_dp(mean: f64, se: f64, n: i64, show_std: bool, dp: i32) -> String {
    if show_std {
        if let Some(b) = edge_bound(mean, 100.0, n, Round::Decimals(dp)) {
            return format!("{}%", b);
        }
    }
    let p = dp as usize;
    let mean = no_neg_zero(mean, dp);
    if show_std {
        format!("{:.*}±{:.*}%", p, mean, p, no_neg_zero(se, dp))
    } else {
        format!("{:.*}%", p, mean)
    }
}

fn fmt_prob(q: f64, total: i64, show_std: bool) -> String {
    if show_std {
        if let Some(b) = edge_bound(q, 1.0, total, Round::Decimals(6)) {
            return b;
        }
        let se = if total > 0 {
            (q * (1.0 - q) / total as f64).sqrt()
        } else {
            0.0
        };
        format!("{:.6}±{:.6}", q, se)
    } else {
        format!("{:.6}", q)
    }
}

// --- pos --------------------------------------------------------------------

pub fn pos(v: &Value, p: &Params, compact: bool) {
    let time_mode = v.get("mode").and_then(|m| m.as_str()) == Some("time");
    let columns = arr(v, "columns");
    let stats = arr(v, "stats");

    let rows = p
        .rows
        .as_ref()
        .map(|rows| {
            let digits: String = rows.iter().map(|r| r.to_string()).collect();
            format!(" rows={}", digits)
        })
        .unwrap_or_default();
    outln!(
        "seml pos mode={} repeat={}{}",
        if time_mode { "time" } else { "pos" },
        i(v, "repeat"),
        rows,
    );
    if time_mode {
        outln!(
            "  {:<6} {:<8} {:<14} {:<10} {:<8} {:<8}",
            "wave",
            "zombie",
            t!("seml_arrival_rate"),
            t!("seml_arrival_count"),
            t!("seml_tick_min"),
            t!("seml_tick_max")
        );
    } else {
        outln!(
            "  {:<6} {:<8} {:<14} {:<10} {:<8} {:<8}",
            "wave",
            "zombie",
            t!("seml_alive_rate"),
            t!("seml_alive_count"),
            t!("seml_x_min"),
            t!("seml_x_max")
        );
    }

    for (col, st) in columns.iter().zip(stats.iter()) {
        let wave = i(col, "waveIdx") + 1;
        let zname = zombie::name_i18n(i(col, "zombieType") as i32);
        let total = i(st, "totalCount");
        if time_mode {
            let arrived = i(st, "arrivedCount");
            let (mean, se) = rate_pct(arrived, total);
            let min = f(st, "minTick")
                .map(|x| format!("{}", x as i64))
                .unwrap_or_else(|| "—".into());
            let max = f(st, "maxTick")
                .map(|x| format!("{}", x as i64))
                .unwrap_or_else(|| "—".into());
            outln!(
                "  {:<6} {:<8} {:<14} {:<10} {:<8} {:<8}",
                wave,
                zname,
                fmt_pct(mean, se, total, p.show_std),
                arrived,
                min,
                max
            );
        } else {
            let alive = i(st, "aliveCount");
            let (mean, se) = rate_pct(alive, total);
            let min = f(st, "minX")
                .map(|x| format!("{:.1}", x))
                .unwrap_or_else(|| "—".into());
            let max = f(st, "maxX")
                .map(|x| format!("{:.1}", x))
                .unwrap_or_else(|| "—".into());
            outln!(
                "  {:<6} {:<8} {:<14} {:<10} {:<8} {:<8}",
                wave,
                zname,
                fmt_pct(mean, se, total, p.show_std),
                alive,
                min,
                max
            );
        }
    }

    if !compact {
        print_pos_cumulative(time_mode, columns, stats, p.show_std);
    }
}

fn print_pos_cumulative(time_mode: bool, columns: &[Value], stats: &[Value], show_std: bool) {
    let mut keys = BTreeSet::new();
    for st in stats {
        if let Some(h) = hist(st) {
            for key in h.keys() {
                if let Ok(k) = key.parse::<i32>() {
                    keys.insert(k);
                }
            }
        }
    }
    if keys.is_empty() {
        return;
    }

    let labels: Vec<String> = columns
        .iter()
        .map(|col| {
            format!(
                "w{}{}",
                i(col, "waveIdx") + 1,
                zombie::name_i18n(i(col, "zombieType") as i32)
            )
        })
        .collect();
    let mut cumulative = vec![0_i64; stats.len()];

    outln!("\n  {}", t!("seml_cumulative_prob"));
    out!("  {:<8}", if time_mode { "tick" } else { "x" });
    for label in &labels {
        out!(" {:<16}", label);
    }
    outln!();

    for key in keys {
        out!("  {:<8}", key);
        for (idx, st) in stats.iter().enumerate() {
            if let Some(count) = hist(st)
                .and_then(|h| h.get(&key.to_string()))
                .and_then(|v| v.as_i64())
            {
                cumulative[idx] += count;
            }

            let total = i(st, "totalCount");
            let in_range = if time_mode {
                let arrived = i(st, "arrivedCount");
                let min = st.get("minTick").and_then(|x| x.as_i64());
                let max = st.get("maxTick").and_then(|x| x.as_i64());
                arrived > 0
                    && total > 0
                    && min.is_some_and(|m| key as i64 >= m)
                    && max.is_some_and(|m| key as i64 <= m)
            } else {
                let alive = i(st, "aliveCount");
                let min = f(st, "minX").map(|x| x as i32);
                let max = f(st, "maxX").map(|x| x as i32);
                alive > 0
                    && total > 0
                    && min.is_some_and(|m| key >= m)
                    && max.is_some_and(|m| key <= m)
            };

            if in_range {
                let q = cumulative[idx] as f64 / total as f64;
                out!(" {:<16}", fmt_prob(q, total, show_std));
            } else {
                out!(" {:<16}", "");
            }
        }
        outln!();
    }
}

// --- smash ------------------------------------------------------------------

pub fn smash(v: &Value, scene: &str, p: &Params, compact: bool) {
    let protect = arr(v, "protectPositions");
    let action_infos = arr(v, "actionInfos");
    let summary = arr(v, "summary");
    let table = arr(v, "table");

    let prot_str: Vec<String> = protect
        .iter()
        .map(|pp| {
            format!(
                "{}{}{}",
                i(pp, "row"),
                i(pp, "col"),
                if pp.get("isCob").and_then(|b| b.as_bool()).unwrap_or(false) {
                    ""
                } else {
                    "'"
                }
            )
        })
        .collect();
    outln!(
        "seml smash repeat={} protect={}",
        i(v, "repeat"),
        if prot_str.is_empty() {
            "—".into()
        } else {
            prot_str.join(" ")
        }
    );

    // Per-wave summary.
    outln!(
        "  {:<6} {:<16} {:<10} {}",
        "wave",
        t!("seml_smash_rate"),
        t!("seml_smash_over_total"),
        t!("seml_by_row", max = max_rows(scene))
    );
    for s in summary {
        let wave = i(s, "wave");
        let smashed = i(s, "smashedGargCount");
        let total = i(s, "totalGargCount");
        let (mean, se) = rate_pct(smashed, total);
        let by_row: Vec<String> = arr(s, "smashedByRow")
            .iter()
            .take(max_rows(scene) as usize)
            .map(|x| x.as_i64().unwrap_or(0).to_string())
            .collect();
        outln!(
            "  {:<6} {:<16} {:<10} {}",
            wave,
            fmt_pct(mean, se, total, p.show_std),
            format!("{}/{}", smashed, total),
            by_row.join(" "),
        );
    }

    // Per-op-state breakdown: columns align with actionInfos; OpState
    // 0=Dead 1=Hit 2=Miss 3=NotBorn. Display only effective ops: Hit.
    if !compact && !table.is_empty() && !action_infos.is_empty() {
        let actions: Vec<(i64, String)> = action_infos
            .iter()
            .map(|a| {
                (
                    i(a, "wave"),
                    a.get("desc")
                        .and_then(|d| d.as_str())
                        .unwrap_or("")
                        .to_string(),
                )
            })
            .collect();
        outln!("\n  {}", t!("seml_by_effective_ops"));
        for row in table {
            let ops = effective_smash_ops(&actions, arr(row, "opStates"));
            let smashed = i(row, "smashedGargCount");
            let total = i(row, "totalGargCount");
            let (mean, se) = rate_pct(smashed, total);
            outln!(
                "  [{}] {} ({}/{})",
                ops,
                fmt_pct(mean, se, total, p.show_std),
                smashed,
                total,
            );
        }
    }
}

fn effective_smash_ops(actions: &[(i64, String)], states: &[Value]) -> String {
    let mut groups: Vec<(i64, Vec<String>)> = Vec::new();
    for ((wave, desc), state) in actions.iter().zip(states.iter()) {
        if state.as_i64().unwrap_or(0) != 1 {
            continue;
        }
        if let Some((last_wave, labels)) = groups.last_mut() {
            if *last_wave == *wave {
                labels.push(desc.clone());
                continue;
            }
        }
        groups.push((*wave, vec![desc.clone()]));
    }

    if groups.is_empty() {
        "—".to_string()
    } else {
        groups
            .into_iter()
            .map(|(wave, labels)| format!("w{} {}", wave, labels.join(", ")))
            .collect::<Vec<_>>()
            .join("; ")
    }
}

// --- explode ----------------------------------------------------------------

/// Per-run means and standard errors of one tick of an explode wave. 瞬伤 and
/// its row split use the pop-timing-averaged estimate (`rb`) when present,
/// otherwise (`rawExplode:true`) the realized explosions; 损伤 is always the
/// realized hp loss.
pub(super) struct ExplodeTick {
    pub explode: f64,
    pub explode_se: f64,
    pub hp: f64,
    pub hp_se: f64,
    pub total_se: f64,
    /// 瞬伤 by the row the jack blasts, from the jack's view: 炸上行 / 炸本行 / 炸下行.
    pub rows: [f64; 3],
    pub rows_se: [f64; 3],
}

// The emulator counts from the plant's view (fromUpper = jack in the row above the plant),
// so the jack's 炸上行 (plant above the jack) is fromLower.
pub(super) const EXPLODE_ROWS: [&str; 3] = ["fromLower", "fromSame", "fromUpper"];

pub(super) fn explode_tick(
    li: &Value,
    sq: Option<&Value>,
    rb: Option<&Value>,
    n: i64,
) -> ExplodeTick {
    let sq_f = |key: &str| sq.and_then(|q| f(q, key)).unwrap_or(0.0);
    // Sums of the 瞬伤 source: (value, value^2) for the total, each row, and
    // the sum of (瞬伤 + 损伤)^2.
    let (e, rows, total_sq) = match rb {
        Some(q) => {
            let g = |key: &str| f(q, key).unwrap_or(0.0);
            (
                (g("explode"), g("explodeSq")),
                EXPLODE_ROWS.map(|k| (g(k), g(&format!("{k}Sq")))),
                g("totalSq"),
            )
        }
        None => (
            (
                EXPLODE_ROWS.iter().map(|k| i(li, k)).sum::<i64>() as f64 * 300.0,
                sq_f("explode"),
            ),
            EXPLODE_ROWS.map(|k| (i(li, k) as f64 * 300.0, sq_f(k))),
            sq_f("total"),
        ),
    };
    let h = i(li, "hpLoss") as f64;
    let r = n.max(1) as f64;
    ExplodeTick {
        explode: e.0 / r,
        explode_se: sample_standard_error(e.0, e.1, n),
        hp: h / r,
        hp_se: sample_standard_error(h, sq_f("hp"), n),
        total_se: sample_standard_error(e.0 + h, total_sq, n),
        rows: rows.map(|(s, _)| s / r),
        rows_se: rows.map(|(s, ss)| sample_standard_error(s, ss, n)),
    }
}

pub fn explode(v: &Value, _p: &Params, compact: bool) {
    let repeat_n = i(v, "repeat").max(1);
    let waves = arr(v, "waves");

    outln!("seml explode repeat={}", i(v, "repeat"));
    for (wi, wave) in waves.iter().enumerate() {
        let start_tick = i(wave, "startTick");
        let actions: Vec<String> = arr(wave, "actions")
            .iter()
            .map(|a| a.as_str().unwrap_or("").to_string())
            .collect();
        outln!(
            "\n  wave={} start_tick={} actions={}",
            wi + 1,
            start_tick,
            if actions.is_empty() {
                "—".to_string()
            } else {
                actions.join(" ")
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

        // Per-run 瞬伤 by row (same estimate as csv::explode) and realized hp loss.
        let loss = arr(wave, "lossInfos");
        let sqs = arr(wave, "lossSumSq");
        let rbs = arr(wave, "rb");
        let end_tick = start_tick + loss.len().saturating_sub(1) as i64;
        for (idx, li) in loss.iter().enumerate() {
            let tick = start_tick + idx as i64;
            if compact && !sample_tick(tick, start_tick, end_tick) {
                continue;
            }
            let t = explode_tick(li, sqs.get(idx), rbs.get(idx), repeat_n);
            let [above, same, below] = t.rows;
            let hp = t.hp;
            outln!(
                "    {:<8} {:<10.3} {:<10.3} {:<10.3} {:<12.3}",
                tick,
                above,
                same,
                below,
                hp,
            );
        }
    }
}

fn sample_tick(tick: i64, start: i64, end: i64) -> bool {
    tick == start || tick == end || tick % 50 == 0
}

#[cfg(test)]
mod explode_tick_tests {
    use super::*;
    use serde_json::json;

    // Two runs: realized explosions (upper, same, lower) = (0,1,0) and (1,0,0),
    // hp loss 4 and 0; pop-timing averages A = 120 and 90 split by row.
    fn fixture() -> (Value, Value, Value) {
        let li = json!({"fromUpper": 1, "fromSame": 1, "fromLower": 0, "hpLoss": 4});
        let sq = json!({"explode": 180000.0, "hp": 16.0, "total": 304.0f64.powi(2) + 300.0f64.powi(2),
            "fromUpper": 90000.0, "fromSame": 90000.0, "fromLower": 0.0});
        let rb = json!({"explode": 210.0, "explodeSq": 120.0f64.powi(2) + 90.0f64.powi(2),
            "fromUpper": 30.0, "fromUpperSq": 900.0,
            "fromSame": 170.0, "fromSameSq": 100.0f64.powi(2) + 70.0f64.powi(2),
            "fromLower": 10.0, "fromLowerSq": 100.0,
            "totalSq": 124.0f64.powi(2) + 90.0f64.powi(2)});
        (li, sq, rb)
    }

    #[test]
    fn uses_rb_when_present() {
        let (li, sq, rb) = fixture();
        let t = explode_tick(&li, Some(&sq), Some(&rb), 2);
        assert!((t.explode - 105.0).abs() < 1e-9);
        assert!((t.explode_se - 15.0).abs() < 1e-9);
        assert!((t.hp - 2.0).abs() < 1e-9);
        assert!((t.total_se - 17.0).abs() < 1e-9);
        assert!((t.rows.iter().sum::<f64>() - t.explode).abs() < 1e-9);
        assert!((t.rows[1] - 85.0).abs() < 1e-9 && (t.rows_se[1] - 15.0).abs() < 1e-9);
    }

    #[test]
    fn falls_back_to_realized_without_rb() {
        let (li, sq, _) = fixture();
        let t = explode_tick(&li, Some(&sq), None, 2);
        assert!((t.explode - 300.0).abs() < 1e-9);
        assert!(t.explode_se.abs() < 1e-9);
        assert!((t.total_se - 2.0).abs() < 1e-9);
        // fromUpper (jack above the plant) is the jack's 炸下行, the last slot.
        assert_eq!(t.rows, [0.0, 150.0, 150.0]);
        assert!((t.rows_se[2] - 150.0).abs() < 1e-9);
    }
}
// --- refresh ----------------------------------------------------------------

pub fn refresh(v: &Value, p: &Params, compact: bool) {
    let scene = v.get("scene").and_then(|s| s.as_str()).unwrap_or("?");
    let cols = arr(v, "cols");
    let headers = arr(v, "headers");
    let show_std = p.show_std;
    // 总计 column: probability of at least one accident across the round's waves
    // (1 - prod(1 - rate)) with a correlation-aware SE, computed by the emulator
    // (waves share the round's roster, so a marginal SE combination would be wrong).
    let total_avg = v.get("total").map_or((0.0, 0.0, 0), |t| {
        (
            f(t, "averageAccidentRate").unwrap_or(0.0) * 100.0,
            f(t, "averageAccidentRateSe").unwrap_or(0.0) * 100.0,
            i(t, "averageAccidentRateCount"),
        )
    });
    let total_rows = refresh_total_map(v.get("total"));

    outln!("seml refresh repeat={} scene={}", i(v, "repeat"), scene);

    // Per-wave column header (w1, w6, …) plus the 总计 (total) column.
    let mut head = format!("  {:<16}", "");
    for col in cols {
        head.push_str(&format!("{:<15}", format!("w{}", i(col, "waveNum"))));
    }
    head.push_str(&t!("seml_refresh_total"));
    outln!("{}", head);

    // Operation descriptions under each wave column, when any wave has actions.
    if headers
        .iter()
        .any(|h| h.as_array().is_some_and(|a| !a.is_empty()))
    {
        let mut desc = format!("  {:<16}", "");
        for h in headers {
            desc.push_str(&format!("{:<15}", header_descs(h).join(" ")));
        }
        outln!("{}", desc);
    }

    // 平均意外率 row: per-wave averages and the cross-wave total.
    let mut line = format!("  {:<16}", t!("seml_refresh_avg"));
    for col in cols {
        let mean = f(col, "averageAccidentRate").unwrap_or(0.0) * 100.0;
        let se = f(col, "averageAccidentRateSe").unwrap_or(0.0) * 100.0;
        let n = i(col, "averageAccidentRateCount");
        line.push_str(&format!("{:<15}", fmt_pct_dp(mean, se, n, show_std, 3)));
    }
    line.push_str(&fmt_pct_dp(
        total_avg.0,
        total_avg.1,
        total_avg.2,
        show_std,
        3,
    ));
    outln!("{}", line);

    if compact {
        return;
    }

    // Compositions are shared across waves (same spawn roster per run), so align
    // them by type set into one row each, ordered by descending displayed 总计 rate.
    let comps = refresh_comps(cols, &total_rows);
    for comp in comps.iter().take(20) {
        let names: Vec<String> = comp
            .key
            .iter()
            .filter(|&&id| id != zombie::YETI)
            .map(|&id| zombie::name_i18n(id))
            .collect();
        let label = if names.is_empty() {
            t!("seml_none").to_string()
        } else {
            names.join("")
        };
        let mut line = format!("  {:<16}", label);
        for cell in &comp.cells {
            match cell {
                Some((m, se, n)) => {
                    line.push_str(&format!("{:<15}", fmt_pct_dp(*m, *se, *n, show_std, 3)))
                }
                None => line.push_str(&format!("{:<15}", "—")),
            }
        }
        let (tm, tse, tn) = total_rows
            .get(&comp.key)
            .copied()
            .expect("refresh total row missing for composition");
        line.push_str(&fmt_pct_dp(tm, tse, tn, show_std, 3));
        outln!("{}", line);
    }
}

/// Maps each composition (sorted type set) to its cross-wave total (mean%, se%,
/// reroll count; 0 when absent).
fn refresh_total_map(
    total: Option<&Value>,
) -> std::collections::HashMap<Vec<i32>, (f64, f64, i64)> {
    let mut m = std::collections::HashMap::new();
    if let Some(t) = total {
        for row in arr(t, "rows") {
            let mut key: Vec<i32> = arr(row, "types")
                .iter()
                .filter_map(|x| x.as_i64().map(|y| y as i32))
                .collect();
            key.sort_unstable();
            m.insert(
                key,
                (
                    f(row, "mean").unwrap_or(0.0) * 100.0,
                    f(row, "se").unwrap_or(0.0) * 100.0,
                    i(row, "count"),
                ),
            );
        }
    }
    m
}

/// Action descriptions for one wave's `headers` entry.
fn header_descs(h: &Value) -> Vec<String> {
    h.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default()
}

/// One zombie composition aligned across all wave columns.
struct RefreshComp {
    key: Vec<i32>,
    cells: Vec<Option<(f64, f64, i64)>>, // (mean%, se%, reroll count) per column
}

/// Aligns compositions across columns in a single pass (compositions are shared,
/// keyed by sorted type set), ordered by descending displayed 总计 rate.
fn refresh_comps(
    cols: &[Value],
    total_rows: &std::collections::HashMap<Vec<i32>, (f64, f64, i64)>,
) -> Vec<RefreshComp> {
    use std::collections::HashMap;
    let n = cols.len();
    let mut idx: HashMap<Vec<i32>, usize> = HashMap::new();
    let mut comps: Vec<RefreshComp> = Vec::new();
    for (ci, col) in cols.iter().enumerate() {
        for row in arr(col, "rows") {
            let mut key: Vec<i32> = arr(row, "types")
                .iter()
                .filter_map(|t| t.as_i64().map(|x| x as i32))
                .collect();
            key.sort_unstable();
            let mean = f(row, "mean").unwrap_or(0.0) * 100.0;
            let se = f(row, "se").unwrap_or(0.0) * 100.0;
            let count = i(row, "count");
            let at = *idx.entry(key.clone()).or_insert_with(|| {
                comps.push(RefreshComp {
                    key: key.clone(),
                    cells: vec![None; n],
                });
                comps.len() - 1
            });
            comps[at].cells[ci] = Some((mean, se, count));
        }
    }
    comps.sort_by(|a, b| {
        total_rows
            .get(&b.key)
            .expect("refresh total row missing for composition")
            .0
            .partial_cmp(
                &total_rows
                    .get(&a.key)
                    .expect("refresh total row missing for composition")
                    .0,
            )
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    comps
}

// --- pogo -------------------------------------------------------------------

pub fn pogo(v: &Value, _p: &Params, compact: bool) {
    let start = i(v, "startTick");
    let wave_len = i(v, "waveLength");
    let ticks = arr(v, "ticks");

    outln!(
        "seml pogo repeat={} start_tick={} wave_length={}",
        i(v, "repeat"),
        start,
        wave_len
    );
    outln!(
        "  {:<8} {:<14} {:<14} {:<14}",
        "tick",
        t!("seml_pogo_above"),
        t!("seml_pogo_same"),
        t!("seml_pogo_below")
    );

    let fmt_range = |r: &Value| -> String {
        if r.is_null() {
            "ERR".to_string()
        } else {
            format!("{}~{}", i(r, "min"), i(r, "max"))
        }
    };

    let visible_ticks: Vec<&Value> = ticks
        .iter()
        .filter(|t| {
            let ranges = arr(t, "ranges");
            !ranges.iter().all(|r| r.is_null())
        })
        .collect();
    let first_tick = visible_ticks.first().map(|t| i(t, "tick")).unwrap_or(start);
    let last_tick = visible_ticks.last().map(|t| i(t, "tick")).unwrap_or(start);

    for t in visible_ticks {
        let tick = i(t, "tick");
        if compact && !sample_tick(tick, first_tick, last_tick) {
            continue;
        }
        let ranges = arr(t, "ranges");
        // Range k is for the cob row pogoRow + (k - 1); the cob in the row below the pogo
        // (k = 2) collects the row above it, so print 2, 1, 0 like the CSV.
        let cells: Vec<String> = (0..3)
            .rev()
            .map(|k| ranges.get(k).map(fmt_range).unwrap_or_else(|| "ERR".into()))
            .collect();
        outln!(
            "  {:<8} {:<14} {:<14} {:<14}",
            tick,
            cells[0],
            cells[1],
            cells[2]
        );
    }
}

// --- survive -----------------------------------------------------------------

pub fn survive(v: &Value, p: &Params, _compact: bool) {
    let columns = arr(v, "columns");
    let stats = arr(v, "stats");

    outln!(
        "seml survive repeat={} hitThres={}",
        i(v, "repeat"),
        i(v, "hitThres")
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

    for (col, st) in columns.iter().zip(stats.iter()) {
        let wave = i(col, "waveIdx") + 1;
        let zname = zombie::name_i18n(i(col, "zombieType") as i32);
        let total = i(st, "totalCount");
        let hit = i(st, "hitCount");
        let not_hit = total - hit;
        let (mean, se) = rate_pct(hit, total);
        // hp averages are over each bucket; an empty bucket shows 0.
        let hit_avg = if hit > 0 {
            f(st, "hitHpSum").unwrap_or(0.0) / hit as f64
        } else {
            0.0
        };
        let not_hit_avg = if not_hit > 0 {
            f(st, "notHitHpSum").unwrap_or(0.0) / not_hit as f64
        } else {
            0.0
        };
        outln!(
            "  {:<6} {:<8} {:<14} {:<10} {:<10.1} {:<10.1}",
            wave,
            zname,
            fmt_pct(mean, se, total, p.show_std),
            hit,
            hit_avg,
            not_hit_avg
        );
    }
}
