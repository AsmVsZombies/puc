//! CLI regression tests for `puc intercept`. Expected values come from independent models of the
//! decompiled game (timing / physics / binary audits), not from puc's own output.

use std::process::Command;

struct Out {
    stdout: String,
    stderr: String,
    ok: bool,
}

fn run(cmd: &str) -> Out {
    let out = Command::new(env!("CARGO_BIN_EXE_puc"))
        .args(["--lang", "en", "intercept", cmd])
        .output()
        .expect("run puc");
    Out {
        stdout: String::from_utf8(out.stdout).unwrap(),
        stderr: String::from_utf8(out.stderr).unwrap(),
        ok: out.status.success(),
    }
}

fn last_line(cmd: &str) -> String {
    let o = run(cmd);
    assert!(o.ok, "puc intercept {cmd:?} failed: {}", o.stderr);
    o.stdout.lines().last().unwrap().to_string()
}

fn assert_has(cmd: &str, expected: &[&str]) {
    let line = last_line(cmd);
    for e in expected {
        assert!(
            line.split_whitespace().any(|w| w == *e),
            "{cmd}: expected `{e}` in `{line}`"
        );
    }
}

// Non-contiguous windows; a tick needs the imp hit in both update orders (timing T3, physics B3).
#[test]
fn intercept_windows_are_segments() {
    assert_has(
        "pe; delay 1 5.7125 > 1 689.06298828125,689.06298828125 u",
        &["intercept=134~150,169~185", "eat=241"],
    );
    assert_has(
        "pe; delay 1 5.5 > 1 731.5990600585938,731.5990600585938 u",
        &["intercept=207~211"],
    );
    assert_has(
        "pe; delay 1 6.15 > 1 713.7536010742188,713.7536010742188 u",
        &["intercept=130~132"],
    );
    assert_has(
        "pe; delay 1 6.1375 > 1 713.375,713.375 u",
        &["intercept=129~129"],
    );
    assert_has(
        "pe; delay 1 8.0 > 1 843,843 u",
        &["intercept=cannot", "eat=281"],
    );
}

// Doom acts in the plant phase: windows +1, open end stays open, harm starts one tick after the
// bite (timing T8/T9, physics B10/B11); iceable +1 (timing T7).
#[test]
fn doom_open_end_and_harm_start() {
    assert_has(
        "pe; doom 1 3 > 1 700,700 u",
        &["intercept=155+", "unsafe=242+", "eat=242", "iceable=270"],
    );
}

// Imp chill counter off by one at the end of the slowdown (timing T5).
#[test]
fn chill_countdown_eat() {
    assert_has("pe; wave 1 1625; delay 1 8 > 1 700,700", &["eat=374"]);
    assert_has("pe; wave 1 1626; delay 1 8 > 1 700,700", &["eat=374"]);
}

// Earliest ice-shroom tick (timing T7).
#[test]
fn iceable_plant_phase() {
    assert_has(
        "pe; delay 1 8 > 1 700,700 u",
        &["intercept=107~129", "eat=241", "iceable=270"],
    );
}

// Only columns with the latest safe tick are reported (timing T10; timing model: 129 at 8..8.0375).
#[test]
fn max_reports_only_tied_columns() {
    assert_has(
        "pe; max 1 8,9 > 1 700,700 u",
        &["best_cols=[8,8.0125,8.025,8.0375]", "intercept=107~129"],
    );
}

// Roof imp altitude: two separate f32 additions (binary Q1, physics B9).
#[test]
fn roof_altitude_update_order() {
    assert_has("re; delay 1 3.1375 1 > 1 469,469 u", &["intercept=118+"]);
    assert_has("re; delay 2 6.1875 1 > 1 469,469 u", &["intercept=107~117"]);
}

// Roof doom center follows the roof slope (physics B1, binary Q4).
#[test]
fn roof_doom_center() {
    assert_has("re; wave 600; doom 3 3", &["intercept=cannot"]);
    assert_has("re; wave 600; doom 5 4", &["intercept=cannot"]);
    assert_has("re; wave 1 400 900; doom 1 3", &["intercept=308+"]);
    // Combined model (binary flight + timing landing + roof doom center).
    assert_has(
        "re; wave 600; doom 3 7",
        &["intercept=108~116,158+", "eat=210"],
    );
}

// Roof cob tail column 1 uses the general left edge 67 (binary Q2, physics B7).
#[test]
fn roof_cob_tail_col_1() {
    assert_has("re; delay 2 0.85 1 > 2 403,408 u", &["intercept=154+"]);
}

// hit/nohit computed from the roof cob center and the garg rect (physics B5 / hit_truth model).
#[test]
fn roof_hit_nohit() {
    assert_has(
        "re; wave 1900; hit 8",
        &[
            "garg_x=635",
            "above=527(col=6.5875)",
            "same=510(col=6.375)",
            "below=510(col=6.375)",
        ],
    );
    assert_has(
        "re; wave 1500; nohit 4",
        &[
            "garg_x=568",
            "above=446(col=5.575)",
            "same=442(col=5.525)",
            "below=442(col=5.525)",
        ],
    );
    // Per cob row: a roof cob aimed at row 1 has its center y clamped to 0, so its below value
    // differs (hit_truth model per row: 716 for row 1, 717 for rows 2-4).
    assert_has(
        "re; hit 1",
        &[
            "garg_x=801",
            "below=717(col=8.9625)",
            "below_row1=716(col=8.95)",
        ],
    );
    // Ground distances 125 (same/below) and 118 (PE above).
    assert_has(
        "pe; hit",
        &[
            "garg_x=801",
            "same_below=676(col=8.45)",
            "three_rows=683(col=8.5375)",
        ],
    );
}

// imp garg tables cover garg x up to 854 (physics B6, binary Q5).
#[test]
fn imp_garg_tables() {
    assert_has("re; imp garg 120", &["garg_x=451.000~451.999"]);
    assert_has("pe; imp garg 259", &["garg_x=839.000~854.000"]);
}

// Float division in expressions; integer parameters reject non-integral results (timing T11).
#[test]
fn float_division() {
    assert_eq!(
        last_line("pe; delay 9-1/16").replace("col=8.9375", "col=X"),
        last_line("pe; delay 8.9375").replace("col=8.9375", "col=X")
    );
    assert_has("pe; delay 7/2", &["col=3.5"]);
    assert!(!run("pe; wave 7/2").ok);
    assert!(run("pe; wave 14/2").ok);
}

// wave warns about ignored ice times (timing T12) and a possibly frozen garg (timing T6).
#[test]
fn wave_warnings() {
    let o = run("pe; wave 300 200");
    assert!(
        o.ok && o.stderr.contains("ice times [300] are ignored"),
        "{}",
        o.stderr
    );
    let frozen = |cmd: &str| run(cmd).stderr.contains("may still freeze");
    // Freeze N <= 600 ticks (400 if already chilled); the garg acts again at ice + N - 1 and
    // would start throwing at cob + 1.
    assert!(frozen("pe; wave 1 200"));
    assert!(frozen("pe; wave 1 598"));
    assert!(!frozen("pe; wave 1 599"));
    assert!(frozen("pe; wave 1 1000 1397"));
    assert!(!frozen("pe; wave 1 1000 1398"));
    // A previous ice 2000+ ticks earlier no longer chills the garg: back to the 600 bound.
    assert!(frozen("pe; wave 1 3000 3397"));
}

// Every f32 garg x in the range and every random value, not only the range ends and rnd 0 / 100
// (timing T1/T2/T4, physics B2/B4); expected values from the timing and physics audit models.
#[test]
fn exact_garg_x_and_random() {
    // Range crossing x = 500: the lowest throw (x just above 500, rnd 100) bites first.
    assert_has(
        "pe; wave 2000; delay 3",
        &["intercept=171+", "unsafe=197+", "eat=197"],
    );
    assert_has("pe; delay 2 3.0 > 2 500,600 u", &["eat=197"]);
    // Gargs at x <= 400 do not throw and are left out; x just above 400 still throws.
    let o = run("pe; delay 1 7 > 1 350,700 u");
    assert!(o.stderr.contains("x ≤ 400 do not throw"), "{}", o.stderr);
    assert_has(
        "pe; delay 1 7 > 1 350,700 u",
        &["intercept=cannot", "eat=197"],
    );
    assert_has(
        "pe; wave 2600; delay 1 5 > 1",
        &["intercept=107~125", "eat=197"],
    );
    // Gargs inside the range whose imps land outside the explosion.
    assert_has("pe; delay 2 2.05 > 2 646,717.11 u", &["intercept=cannot"]);
    assert_has(
        "pe; delay 6 2.275 > 5 761.875,771.875 u",
        &["intercept=cannot"],
    );
    assert_has(
        "pe; delay 4 4.2625 > 5 638.125,648.125 u",
        &["intercept=141~226"],
    );
    // Intermediate random values end the window earlier than both extremes.
    assert_has("pe; delay 4 5.0 > 5 780,854 u", &["intercept=215~253"]);
    assert_has("de; delay 1 5.0 > 1,2 820,854 u", &["intercept=251~266"]);
}

// Tail column 0 = every tail column: one line per tail column, consecutive identical results merged
// into `cob_col=A~B`. Each expanded line must equal the single-tail-column output.
#[test]
fn every_cob_col() {
    for template in [
        "re; delay 1 7 {} > 1,2 700,800 u",
        "re; delay2 6 {}",
        "re; hit {}",
        "re; nohit {} 100",
        "re; max 1 2,4 {} > 1,2 700,800 u",
    ] {
        let all = run(&template.replace("{}", "0"));
        assert!(all.ok, "{template}: {}", all.stderr);
        let mut expanded = Vec::new();
        for line in all.stdout.lines() {
            let tok = line
                .split_whitespace()
                .find_map(|w| w.strip_prefix("cob_col="))
                .unwrap_or_else(|| panic!("{template}: no cob_col in `{line}`"));
            let (a, b) = tok.split_once('~').unwrap_or((tok, tok));
            for c in a.parse::<i32>().unwrap()..=b.parse::<i32>().unwrap() {
                expanded.push(line.replacen(&format!("cob_col={tok}"), &format!("cob_col={c}"), 1));
            }
        }
        let singles: Vec<String> = (1..=8)
            .map(|c| last_line(&template.replace("{}", &c.to_string())))
            .collect();
        assert_eq!(expanded, singles, "{template}");
        assert!(all.stdout.lines().count() < 8, "{template}: nothing merged");
    }
    assert!(!run("re; delay 3.5 9").ok);
    assert!(!run("pe; delay 3.5 0").ok);
}
