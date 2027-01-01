//! Golden-value tests for the migrated calculators. Values come from 万能表_260314.xlsm where the
//! position model agrees with it; positions are computed (zmc / phase chains), so a few cells
//! differ from the workbook's tables by a pixel or a tick (noted per test).

use std::process::Command;

fn run(args: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_puc"))
        .args(args)
        .output()
        .expect("run puc");
    assert!(
        out.status.success(),
        "puc {:?} failed: {}",
        args,
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn run_err(args: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_puc"))
        .args(args)
        .output()
        .expect("run puc");
    assert!(!out.status.success(), "puc {args:?} unexpectedly succeeded");
    String::from_utf8(out.stderr).unwrap()
}

#[test]
fn coord_pogo_uses_worst_jump_phase() {
    // The hit box rises 9..=49 px; below the explosion row the lowest phase (-9) is
    // the far one, which still lets the full 115 px reach through in pe.
    let o = run(&["coord", "0", "--x", "700", "--zombies", "pogo"]);
    assert!(o.contains("8.7125~10     7.875~10      7.85~10"), "{o}");
}

#[test]
fn coord_marks_batch_outside_damage_domain() {
    let o = run(&["coord", "0", "--x", "900", "--zombies", "gargantuar"]);
    let row = o.lines().find(|l| l.contains("gargantuar")).unwrap();
    assert!(row.contains('×'), "{row}");
    assert_eq!(row.matches('—').count(), 3, "{row}");
}

#[test]
fn unknown_zombie_keys_are_rejected() {
    for args in [
        &["coord", "300", "--zombies", "football,footbal"][..],
        &["time", "pe", "cob", "2", "9", "--zombies", "footbal"][..],
    ] {
        let err = run_err(args);
        assert!(
            err.contains("footbal") && err.contains("football,dancing"),
            "{err}"
        );
    }
}

#[test]
fn docs_are_embedded() {
    assert_eq!(run(&["docs", "seml"]), include_str!("../doc/seml.md"));
    assert_eq!(
        run(&["docs", "intercept"]),
        include_str!("../doc/intercept.md")
    );
    assert_eq!(
        run(&["docs", "conventions"]),
        include_str!("../doc/conventions.md")
    );
    assert_eq!(
        run(&["docs", "examples"]),
        include_str!("../doc/examples.md")
    );
}

#[test]
fn ipp_matches_sheet() {
    let o = run(&["ipp", "433", "--wave-len", "601"]);
    assert!(o.contains("garg_x=719.94"), "{o}");
    assert!(o.contains("cob_col=7.4125"), "{o}");
    // 后院收两行 7.4125~8.55, 收三行 7.45~8.4625
    assert!(o.contains("7.4125~8.55"), "{o}");
    assert!(o.contains("7.45~8.4625"), "{o}");
    // 前院收两行 7.425~8.5125, 收三行 7.5125~8.375
    assert!(o.contains("7.425~8.5125"), "{o}");
    assert!(o.contains("7.5125~8.375"), "{o}");
}

#[test]
fn extreme_slow_matches_sheet() {
    let o = run(&["extreme", "--slow", "755"]);
    assert!(o.contains("coord=760.904"), "{o}");
    assert!(o.contains("two_rows=7.9375"), "{o}");
    assert!(o.contains("three_rows_pe=8.025"), "{o}");
    assert!(o.contains("three_rows_de=8.1125"), "{o}");
}

#[test]
fn extreme_fast_matches_sheet() {
    let o = run(&["extreme", "445"]);
    assert!(o.contains("coord=760.7549"), "{o}");
    assert!(o.contains("just_safe=7.925"), "{o}");
}

#[test]
fn coord_back_matches_sheet() {
    let o = run(&[
        "coord",
        "685",
        "--wave",
        "normal",
        "--scene",
        "pe",
        "--zombies",
        "regular,gargantuar,pogo,balloon",
    ]);
    // regular: x 656~747, 收上行/收本行/收下行 left bounds 8.5375 / 8.4375 / 8.45
    assert!(o.contains("656~747"), "{o}");
    assert!(o.contains("8.5375~10"), "{o}");
    assert!(o.contains("8.4375~10"), "{o}");
    assert!(o.contains("8.45~10"), "{o}");
    // gargantuar 719~775 (workbook 718: its table is 0.06 px ahead), 8.2125 / 8.125
    assert!(o.contains("719~775"), "{o}");
    assert!(o.contains("8.2125~10"), "{o}");
    // pogo 收上行 6.3375, 收本行 5.5
    assert!(o.contains("6.3375~7.525"), "{o}");
    // balloon 收上行 7.625
    assert!(o.contains("7.625~8.8125"), "{o}");
}

#[test]
fn coord_front_matches_sheet() {
    let o = run(&[
        "coord",
        "685",
        "--wave",
        "normal",
        "--scene",
        "de",
        "--zombies",
        "regular,gargantuar",
    ]);
    // front: regular 收上行/收本行/收下行 = 8.625 / 8.4375 / 8.4875
    assert!(o.contains("8.625~10"), "{o}");
    assert!(o.contains("8.4875~10"), "{o}");
}

#[test]
fn coord_back_doom_matches() {
    // doom: hit span 3 -> 7 relative-row columns; landing cols print in integer-grid
    // units (center = col*80, the inverse of `time`'s doom placement).
    // Deliberately one tick off the 万能表 workbook: puc's doom time is the effect tick (plant
    // phase, sees positions at the end of the previous tick), so the sheet's 685 row is 686.
    let o = run(&[
        "coord",
        "686",
        "--scene",
        "pe",
        "--kind",
        "doom",
        "--zombies",
        "gargantuar",
    ]);
    assert!(o.contains("kind=doom"), "{o}");
    // header carries the wide doom relations
    assert!(o.contains("收上3行") && o.contains("收下3行"), "{o}");
    // gargantuar 719~775 (workbook 718), 收本行 6.35~10, 收上1行 6.4~10, 收下3行 6.95~10
    assert!(o.contains("719~775"), "{o}");
    assert!(o.contains("6.35~10"), "{o}");
    assert!(o.contains("6.4~10"), "{o}");
    assert!(o.contains("6.95~10"), "{o}");
}

#[test]
fn time_roof_doom_follows_roof_slope() {
    // center y = 110 + 85*(row-1) + 20*max(0, 6-col)
    let o = run(&["time", "re", "doom", "3", "3", "--zombies", "regular"]);
    assert!(o.contains("cx=240 cy=340"), "{o}");
    let o = run(&["time", "re", "doom", "2", "6", "--zombies", "regular"]);
    assert!(o.contains("cx=480 cy=195"), "{o}");
    let o = run(&["time", "re", "doom", "1", "9", "--zombies", "regular"]);
    assert!(o.contains("cx=720 cy=110"), "{o}");
}

#[test]
fn coord_roof_doom_lists_integer_columns() {
    // doom effect tick 686 = positions at 685
    let o = run(&[
        "coord",
        "686",
        "--scene",
        "re",
        "--kind",
        "doom",
        "--zombies",
        "regular",
    ]);
    // regular 656~747: 收上3行 only reaches col 9, 收上2行 8~9, 收本行 7~9
    assert!(o.contains("656~747"), "{o}");
    assert!(o.contains("9~9"), "{o}");
    assert!(o.contains("8~9"), "{o}");
    assert!(o.contains("7~9"), "{o}");
}

#[test]
fn flag_wave_offset_follows_spawn_rules() {
    let rows = |wave: &str, zombies: &str| -> Vec<String> {
        run(&[
            "time",
            "pe",
            "cob",
            "2",
            "9",
            "--wave",
            wave,
            "--zombies",
            zombies,
        ])
        .lines()
        .filter(|l| !l.contains("wave="))
        .map(str::to_owned)
        .collect()
    };
    // These types re-roll their spawn x after the flag-wave +40.
    let reset = "pole,zomboni,catapult,gargantuar";
    assert_eq!(rows("normal", reset), rows("flag", reset));
    assert_ne!(rows("normal", "regular"), rows("flag", "regular"));
}

#[test]
fn digger_rows_follow_phases() {
    // digger (digging, drilling up) lasts until the slowest digger is dizzy (1357);
    // digger_reverse (dizzy, walking back) starts when the fastest one is (1264).
    let o = run(&["time", "de", "cob", "2", "4", "--zombies", "digger"]);
    let row = o.lines().find(|l| l.contains("digger")).unwrap();
    assert!(row.contains("667~970"), "{row}");
    let o = run(&["coord", "1263", "--zombies", "digger,digger_reverse"]);
    assert!(
        o.contains("  digger ") && !o.contains("digger_reverse"),
        "{o}"
    );
    let o = run(&["coord", "1356", "--zombies", "digger,digger_reverse"]);
    assert!(
        o.contains("  digger ") && o.contains("digger_reverse"),
        "{o}"
    );
    let o = run(&["coord", "1357", "--zombies", "digger,digger_reverse"]);
    assert!(
        !o.contains("  digger ") && o.contains("digger_reverse"),
        "{o}"
    );
    let o = run(&["coord", "3000", "--zombies", "digger,digger_reverse"]);
    assert!(
        !o.contains("  digger ") && o.contains("digger_reverse"),
        "{o}"
    );
}

#[test]
fn digger_reverse_window_depends_on_column() {
    // Walking back right, a digger reaches column 4 long before column 8.
    let cells = |col: &str| -> String {
        let o = run(&["time", "de", "cob", "2", col, "--zombies", "digger_reverse"]);
        o.lines()
            .find(|l| l.contains("digger_reverse"))
            .unwrap()
            .to_owned()
    };
    let (c4, c8) = (cells("4"), cells("8"));
    assert!(c4.contains("3651~8136"), "{c4}");
    assert!(c8.contains("9231~13630"), "{c8}");
}

#[test]
fn coord_range_is_sorted_for_right_walkers() {
    let o = run(&["coord", "3000", "--zombies", "digger_reverse"]);
    let row = o.lines().find(|l| l.contains("digger_reverse")).unwrap();
    assert!(row.contains("84~89"), "{row}");
}
#[test]
fn doom_coord_and_time_agree() {
    // Doom time is the effect tick in both calculators: coord at T includes column 7 two rows
    // up iff T is inside time's window for that column. (Row 1 is used because there both window
    // ends come from the explosion reach, not from the damage domain, which coord only flags.)
    let o = run(&["time", "pe", "doom", "3", "7", "--zombies", "gargantuar"]);
    let row = o.lines().find(|l| l.contains("gargantuar")).unwrap();
    // cells are rows 1..6
    let cell = row.split_whitespace().nth(1).unwrap();
    let (a, b) = cell.split_once('~').unwrap();
    let (a, b): (i32, i32) = (a.parse().unwrap(), b.parse().unwrap());
    let includes_7 = |t: i32| -> bool {
        let o = run(&[
            "coord",
            &t.to_string(),
            "--kind",
            "doom",
            "--zombies",
            "gargantuar",
        ]);
        let Some(row) = o.lines().find(|l| l.contains("gargantuar")) else {
            return false;
        };
        // zombie, x-range, full flag (may be blank), then 7 cells (above 3 … below 3)
        let cells: Vec<&str> = row.split_whitespace().rev().take(7).collect();
        let above2 = cells[5];
        match above2.split_once('~') {
            Some((lo, hi)) => {
                lo.parse::<f64>().unwrap() <= 7.0 && 7.0 <= hi.parse::<f64>().unwrap()
            }
            None => false,
        }
    };
    assert!(!includes_7(a - 1) && includes_7(a), "{a}");
    assert!(includes_7(b) && !includes_7(b + 1), "{b}");
}

#[test]
fn doom_time_must_be_positive() {
    let err = run_err(&["coord", "0", "--kind", "doom"]);
    assert!(err.contains("1"), "{err}");
}

#[test]
fn ipp_empty_interval_keeps_endpoints() {
    let o = run(&["ipp", "700", "--wave-len", "601"]);
    assert!(o.contains("—("), "{o}");
}

#[test]
fn ipp_requires_damage_domain() {
    // The slowest digger enters its damage domain (x <= 750) at 104, as time's digger windows do.
    let early = run(&["ipp", "103"]);
    assert!(!early.contains('~'), "{early}");
    let ready = run(&["ipp", "104"]);
    // 后院收两行 8.6625~11.35 before the landing column is clamped to the field.
    assert!(ready.contains("8.6625~10"), "{ready}");
    // The slowest zomboni (spawned at 809) is fully damageable (x <= 800) from 33; before that
    // the roof columns, which only need the zomboni, are empty too.
    let o = run(&["ipp", "32"]);
    assert!(o.lines().skip(4).all(|l| l.matches('—').count() == 3), "{o}");
}
#[test]
fn time_back_matches_sheet() {
    let o = run(&[
        "time",
        "pe",
        "cob",
        "2",
        "9",
        "--zombies",
        "regular,gargantuar",
    ]);
    // regular lane1=485~1380 lane2=485~1453 (workbook 486~1380 / 486~1449: its regular column
    // merged land and pool lanes); gargantuar lane1=225~1899 lane2=225~1918
    assert!(o.contains("485~1380"), "{o}");
    assert!(o.contains("485~1453"), "{o}");
    assert!(o.contains("225~1899"), "{o}");
    assert!(o.contains("225~1918"), "{o}");
}

#[test]
fn time_window_truncates_x_toward_zero() {
    // Row 1's left bound is x = 0 (center 193 - reach 115 - defx 78). The game truncates x
    // toward zero, so the fastest ladder still counts as 0 while x is in (-1, 0) (ticks 1962..=1966).
    let o = run(&["time", "de", "cob", "1", "2.5", "--zombies", "ladder"]);
    let row = o.lines().find(|l| l.contains("ladder")).unwrap();
    assert_eq!(row.split_whitespace().nth(1), Some("1441~1966"), "{row}");
}

#[test]
fn seml_reuse_loop() {
    let o = run(&["seml", "reuse", "tests/fixtures/reuse_loop.seml"]);
    assert!(o.contains("seml reuse ncobs=15 loop=true"), "{o}");
    // First shot reuses exactly at the 3475cs recharge boundary.
    assert!(o.contains("w1 395 -> w3 968: 3475cs"), "{o}");
    // The 2nd cob of the PP at 1251 reuses two cycles later.
    assert!(o.contains("w1 1251 -> w4 623: 3725cs"), "{o}");
    // Loop mode is cyclic: no trailing `next:` line.
    assert!(!o.contains("next:"), "{o}");
}

#[test]
fn seml_reuse_noloop() {
    let o = run(&["seml", "reuse", "tests/fixtures/reuse_noloop.seml"]);
    assert!(o.contains("seml reuse ncobs=4 loop=false"), "{o}");
    // Both cobs of w1's PP reuse at w4's PP, right at the recharge boundary.
    assert_eq!(o.matches("w1 1525 -> w4 341: 3475cs").count(), 2, "{o}");
    // Remaining recharge per cannon at sim end (sorted ascending, unclamped).
    assert!(o.contains("next: 1525 1525 3215 3215"), "{o}");
}

#[test]
fn seml_reuse_compact_all_ok() {
    // No reuse falls short of recharge -> compact drops the per-shot lines but keeps
    // the header, "all ok", and the `next:` detail.
    let o = run(&[
        "seml",
        "--compact",
        "reuse",
        "tests/fixtures/reuse_noloop.seml",
    ]);
    assert!(o.contains("seml reuse ncobs=4 loop=false"), "{o}");
    assert!(o.contains("all ok"), "{o}");
    assert!(!o.contains("->"), "{o}");
    assert!(o.contains("next: 1525 1525 3215 3215"), "{o}");
}

#[test]
fn seml_reuse_compact_shows_failures() {
    // ncobs=2 with shots 1000cs apart can't recharge (need 3475) -> only the flagged
    // failing lines are shown, and no "all ok".
    let dir = std::env::temp_dir().join("puc_reuse_tight");
    std::fs::create_dir_all(&dir).unwrap();
    let f = dir.join("tight.seml");
    std::fs::write(&f, "ncobs:2\nloop:true\n\nw 0 1000\nP 100 1 9\nP 200 1 9\n").unwrap();
    let o = run(&["seml", "--compact", "reuse", f.to_str().unwrap()]);
    assert!(o.contains("w1 100 -> w2 100: 1000cs (!)"), "{o}");
    assert!(!o.contains("all ok"), "{o}");
}

#[test]
fn seml_reuse_orders_by_absolute_time() {
    // A delayed cob in w1 (time 1600 > wave_length 1000, abs 1600) fires *after*
    // w2's cob (time 100, abs 1100). FIFO must follow absolute time, so the source
    // is w2 100 and its reuse target is the later w1 1600 shot.
    let dir = std::env::temp_dir().join("puc_reuse_spill");
    std::fs::create_dir_all(&dir).unwrap();
    let f = dir.join("spill.seml");
    std::fs::write(&f, "ncobs:1\n\nw 0 1000\nP 1600 1 9\n\nw 1000\nP 100 1 9\n").unwrap();
    let o = run(&["seml", "reuse", f.to_str().unwrap()]);
    assert!(o.contains("w2 100 -> w1 1600: 500cs (!)"), "{o}");
}
