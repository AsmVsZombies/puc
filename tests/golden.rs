//! Golden-value tests for the migrated calculators, asserting the CLI reproduces the
//! exact cell values from 万能表_260314.xlsm.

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

fn run_error(args: &[&str]) -> (String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_puc"))
        .args(args)
        .output()
        .expect("run puc");
    assert!(!out.status.success(), "puc {args:?} unexpectedly succeeded");
    (
        String::from_utf8(out.stdout).unwrap(),
        String::from_utf8(out.stderr).unwrap(),
    )
}

fn output_row<'a>(output: &'a str, key: &str) -> &'a str {
    output
        .lines()
        .find(|line| line.split_whitespace().next() == Some(key))
        .unwrap_or_else(|| panic!("missing row {key} in:\n{output}"))
}

#[test]
fn docs_are_embedded_from_the_markdown_sources() {
    assert_eq!(run(&["docs", "seml"]), include_str!("../doc/seml.md"));
    assert_eq!(
        run(&["docs", "intercept"]),
        include_str!("../doc/intercept.md")
    );
}

#[test]
fn ipp_matches_sheet() {
    let o = run(&["ipp", "433", "--wave-len", "601"]);
    assert!(o.contains("garg_x=719.94"), "{o}");
    assert!(o.contains("cob_col=7.4125"), "{o}");
    // 后院收二 7.4125~8.55, 收三 7.45~8.4625
    assert!(o.contains("7.4125~8.55"), "{o}");
    assert!(o.contains("7.45~8.4625"), "{o}");
    // 前院收二 7.425~8.5125, 收三 7.5125~8.375
    assert!(o.contains("7.425~8.5125"), "{o}");
    assert!(o.contains("7.5125~8.375"), "{o}");

    let found = run(&["ipp", "400", "--wave-len", "601", "--find", "back2"]);
    assert!(found.contains("start=400 result=433"), "{found}");
}

#[test]
fn ipp_find_requires_damageable_targets_and_bounded_range() {
    let found = run(&["ipp", "0", "--wave-len", "0", "--find", "back2"]);
    assert!(found.contains("start=0 result=104"), "{found}");

    let (stdout, stderr) = run_error(&["ipp", "2147483647", "--wave-len", "0", "--find", "back2"]);
    assert!(stdout.is_empty(), "{stdout}");
    assert!(stderr.contains("搜索区间超出支持的时机范围"), "{stderr}");
}

#[test]
fn separate_respects_damage_domain() {
    let o = run(&[
        "separate",
        "--scene",
        "pe",
        "--zombies",
        "football,dancing,snorkel",
    ]);
    assert!(
        output_row(&o, "football").contains("347      303      304"),
        "{o}"
    );
    // Targets must be damageable; an as-yet invulnerable garg needs no avoidance.
    assert!(
        output_row(&o, "dancing").contains("85       85       85"),
        "{o}"
    );
    assert!(
        output_row(&o, "snorkel").contains("94       94       94"),
        "{o}"
    );

    let (stdout, stderr) = run_error(&["separate", "--zombies", "pole"]);
    assert!(stdout.is_empty(), "{stdout}");
    assert!(stderr.contains("未选中支持的僵尸"), "{stderr}");
    assert!(stderr.contains("football,dancing,snorkel"), "{stderr}");
}

#[test]
fn extreme_slow_matches_sheet() {
    let o = run(&["extreme", "--slow", "755"]);
    assert!(o.contains("coord=760.904"), "{o}");
    assert!(o.contains("two_rows=7.9375"), "{o}");
    assert!(o.contains("back_three=8.025"), "{o}");
    assert!(o.contains("front_three=8.1125"), "{o}");
}

#[test]
fn extreme_fast_matches_sheet() {
    let o = run(&["extreme", "445"]);
    assert!(o.contains("coord=760.755"), "{o}");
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
    // regular: x 656~747, 收上/本/下 left bounds 8.5375 / 8.4375 / 8.45
    assert!(o.contains("656~747"), "{o}");
    assert!(o.contains("8.5375~10"), "{o}");
    assert!(o.contains("8.4375~10"), "{o}");
    assert!(o.contains("8.45~10"), "{o}");
    // gargantuar 718~775, 8.2125 / 8.125
    assert!(o.contains("718~775"), "{o}");
    assert!(o.contains("8.2125~10"), "{o}");
    // pogo 收上 6.3375, 收本 5.5
    assert!(o.contains("6.3375~7.525"), "{o}");
    // balloon 收上 7.625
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
    // front: regular 收上/本/下 = 8.625 / 8.4375 / 8.4875
    assert!(o.contains("8.625~10"), "{o}");
    assert!(o.contains("8.4875~10"), "{o}");
}

#[test]
fn coord_back_doom_matches() {
    // doom: hit span 3 -> 7 relative-row columns; landing cols print in integer-grid
    // units (center = col*80, the inverse of `time`'s doom placement).
    let o = run(&[
        "coord",
        "685",
        "--scene",
        "pe",
        "--kind",
        "doom",
        "--zombies",
        "gargantuar",
    ]);
    assert!(o.contains("kind=doom"), "{o}");
    // header carries the wide doom relations
    assert!(o.contains("收上3") && o.contains("收下3"), "{o}");
    // gargantuar 718~775, 收本 6.35~10, 收上1 6.4~10, 收下3 6.95~10
    assert!(o.contains("718~775"), "{o}");
    assert!(o.contains("6.35~10"), "{o}");
    assert!(o.contains("6.4~10"), "{o}");
    assert!(o.contains("6.95~10"), "{o}");
}

#[test]
fn coord_damage_range_boundaries() {
    for (key, boundary) in [
        ("pole", 764),
        ("zomboni", 800),
        ("catapult", 800),
        ("gargantuar", 817),
    ] {
        let at_boundary = boundary.to_string();
        let o = run(&["coord", "0", "--x", &at_boundary, "--zombies", key]);
        let row = output_row(&o, key);
        assert!(row.contains('√'), "{row}");
        assert!(!row.contains("不可全伤"), "{row}");
        assert_eq!(row.matches('—').count(), 0, "{row}");

        let outside = (boundary + 1).to_string();
        let o = run(&["coord", "0", "--x", &outside, "--zombies", key]);
        let row = output_row(&o, key);
        assert!(row.contains("不可全伤"), "{row}");
        assert_eq!(row.matches('—').count(), 3, "{row}");
    }
}

#[test]
fn coord_partial_damage_range_is_not_full() {
    let o = run(&["coord", "0", "--x", "817,818", "--zombies", "gargantuar"]);
    let row = output_row(&o, "gargantuar");
    assert!(row.contains("不可全伤"), "{row}");
    assert_eq!(row.matches('—').count(), 3, "{row}");
}

#[test]
fn coord_not_full_applies_to_doom_and_english() {
    let o = run(&[
        "coord",
        "0",
        "--kind",
        "doom",
        "--x",
        "818",
        "--zombies",
        "gargantuar",
    ]);
    let row = output_row(&o, "gargantuar");
    assert!(row.contains("不可全伤"), "{row}");
    assert_eq!(row.matches('—').count(), 7, "{row}");

    let o = run(&[
        "--lang",
        "en",
        "coord",
        "0",
        "--x",
        "818",
        "--zombies",
        "gargantuar",
    ]);
    assert!(output_row(&o, "gargantuar").contains("not full"), "{o}");
}

#[test]
fn normal_and_flag_full_damage_times_match_for_zero_offset_types() {
    let zombies = "pole,zomboni,catapult,gargantuar";
    let normal = run(&[
        "time",
        "pe",
        "cob",
        "2",
        "9",
        "--wave",
        "normal",
        "--zombies",
        zombies,
    ]);
    let flag = run(&[
        "time",
        "pe",
        "cob",
        "2",
        "9",
        "--wave",
        "flag",
        "--zombies",
        zombies,
    ]);

    for (key, expected_start) in [
        ("pole", "359~"),
        ("zomboni", "33~"),
        ("catapult", "144~"),
        ("gargantuar", "225~"),
    ] {
        for row in [output_row(&normal, key), output_row(&flag, key)] {
            let ranges: Vec<&str> = row.split_whitespace().skip(1).collect();
            assert_eq!(ranges.len(), 3, "{row}");
            assert!(
                ranges.iter().all(|range| range.starts_with(expected_start)),
                "{row}"
            );
        }
    }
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
    // regular lane1=486~1380 lane2=486~1449; gargantuar lane1=225~1899 lane2=225~1918
    assert!(o.contains("486~1380"), "{o}");
    assert!(o.contains("486~1449"), "{o}");
    assert!(o.contains("225~1899"), "{o}");
    assert!(o.contains("225~1918"), "{o}");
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
