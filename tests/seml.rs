use puc::seml::{
    run_text,
    SemlType::{self, *},
};

fn run(kind: Option<SemlType>, text: &str, strict: bool) -> Result<String, String> {
    let (result, report, _) = puc::capture(|| run_text(kind, text, false, strict, None, Some(1)));
    result.map(|()| report)
}

fn gaps(report: &str) -> Vec<i128> {
    report
        .split_whitespace()
        .filter_map(|s| s.strip_suffix("cs")?.parse().ok())
        .collect()
}

#[test]
fn directive_can_supply_the_type_but_cannot_contradict_it() {
    let plan = include_str!("fixtures/reuse_loop.seml");
    let automatic = format!("\u{feff}#! 复用\n{plan}");
    let explicit = gaps(&run(Some(Reuse), plan, true).unwrap());
    assert!(!explicit.is_empty());
    assert_eq!(gaps(&run(None, &automatic, true).unwrap()), explicit);
    assert!(run(Some(Pos), &automatic, true).is_err());
    assert!(run(None, plan, true).is_err());
    assert!(run(None, &format!("#! unknown\n{plan}"), true).is_err());
    assert!(run(None, &format!("#! reuse\n#! reuse\n{plan}"), true).is_err());
}

#[test]
fn reuse_expands_expressions_ranges_and_relative_times() {
    let abbreviated = "ncobs:2\nSET t 76\nSET t t+(99/4)\nw1~2 900\nP t 1 9\nP +100 1 9";
    let explicit = "ncobs:2\nw 900\nP 100 1 9\nP 200 1 9\nw 900\nP 100 1 9\nP 200 1 9";
    let schedule = gaps(&run(Some(Reuse), explicit, true).unwrap());
    assert!(!schedule.is_empty());
    assert_eq!(
        gaps(&run(Some(Reuse), abbreviated, true).unwrap()),
        schedule
    );
}

#[test]
fn reuse_schedules_in_absolute_time_even_when_a_shot_spills_over() {
    let spill = "ncobs:1\nw 1000\nP 1600 1 9\nw 1000\nP 100 1 9";
    let ordered = "ncobs:1\nw 1000\nw 1000\nP 100 1 9\nP 600 1 9";
    let actual = gaps(&run(Some(Reuse), spill, true).unwrap());
    assert_eq!(actual, gaps(&run(Some(Reuse), ordered, true).unwrap()));
    assert!(matches!(actual.as_slice(), [gap] if *gap > 0));
}

#[test]
fn looping_reuse_matches_a_steady_cycle_of_an_expanded_schedule() {
    // A water shot launches before the earlier landing. The 1900cs shot
    // shares a launch tick with the 100cs shot two cycles later.
    let cycle = "w 900\nP 100 1 9\nP 102 3 9\nP 1200 1 9\nP 1900 1 9\n";
    for count in [1, 8] {
        let looping = format!("ncobs:{count}\nloop:true\n{cycle}");
        let finite = format!("ncobs:{count}\n{}", cycle.repeat(12));
        let reference: Vec<_> = run(Some(Reuse), &finite, true)
            .unwrap()
            .lines()
            .filter(|line| line.starts_with("w5 "))
            .flat_map(gaps)
            .collect();
        assert!(!reference.is_empty());
        assert_eq!(gaps(&run(Some(Reuse), &looping, true).unwrap()), reference);
    }
}

#[test]
fn reuse_counts_from_each_launch_even_in_a_mixed_pair() {
    // The land shot is ready exactly at wave end. The water shot fired earlier.
    let plan = "ncobs:2\nw 1700\nPP 400 23 9\nw 1802";
    let remaining = |scene: &str| {
        let report = run(Some(Reuse), &format!("{scene}{plan}"), true).unwrap();
        report
            .lines()
            .last()
            .unwrap()
            .split_whitespace()
            .skip(1)
            .map(|s| s.parse::<i128>().unwrap())
            .collect::<Vec<_>>()
    };
    let pool = remaining("scene:PE\n");
    assert!(matches!(pool.as_slice(), [water, 0] if *water < 0));
    assert_eq!(remaining(""), pool);
    assert_eq!(remaining("scene:DE\n"), [0, 0]);
}

#[test]
fn roof_cannons_are_unavailable_only_to_reuse() {
    for scene in ["RE", "ME"] {
        let plan = format!("scene:{scene}\nw 601\nP1 300 2 9");
        assert!(run(Some(Reuse), &format!("ncobs:1\n{plan}"), false).is_err());
        run(Some(Pos), &format!("types:红\nrepeat:1\n{plan}"), true).unwrap();
    }
}

#[test]
fn cob_landings_stay_within_the_board() {
    let check = |col| run(Some(Reuse), &format!("ncobs:1\nw 900\nP 100 1 {col}"), true);
    check("0").unwrap();
    check("9.9875").unwrap();
    assert!(check("9.99").is_err());
}

#[test]
fn leniency_only_applies_to_unknown_headers() {
    let plan = include_str!("fixtures/reuse_noloop.seml");
    let unknown = format!("extension:yes\n{plan}");
    let expected = gaps(&run(Some(Reuse), plan, true).unwrap());
    assert!(!expected.is_empty());
    assert_eq!(gaps(&run(Some(Reuse), &unknown, false).unwrap()), expected);
    assert!(run(Some(Reuse), &unknown, true).is_err());
    for extra in ["repeat:1", "Z 1 2 3"] {
        assert!(run(Some(Reuse), &format!("{extra}\n{plan}"), false).is_err());
    }
}

#[test]
fn duplicate_booleans_are_rejected_in_either_order() {
    for values in [["false", "true"], ["true", "false"], ["false", "false"]] {
        let plan = format!(
            "loop:{}\nloop:{}\nncobs:1\nw 900\nP 100 1 9",
            values[0], values[1]
        );
        assert!(run(Some(Reuse), &plan, false).is_err());
    }
}

#[test]
fn compact_reuse_only_lists_insufficient_recharge_intervals() {
    // The landings are 3475cs apart. Only the shot onto water fires too early.
    let plan =
        "scene:PE\nncobs:1\nw 2000\nP 400 2 9\nw 2000\nP 1875 3 9\nw 2000\nw 2000\nP 1350 2 9";
    let full = gaps(&run(Some(Reuse), plan, true).unwrap());
    let (result, report, _) = puc::capture(|| run_text(Some(Reuse), plan, true, true, None, None));
    result.unwrap();
    let short = gaps(&report);
    assert!(short.len() < full.len());
    assert_eq!(short.as_slice(), [*full.iter().min().unwrap()]);
}

#[test]
fn invalid_scenarios_are_rejected() {
    for (kind, text) in [
        (Pos, "types:红\nw 601"),
        (Pos, "scene:PE\nw 601"),
        (Pos, "scene:PE\ntypes:红"),
        (Smash, "scene:PE\nw 601"),
        (Smash, "scene:PE\nprotect:38 48\nw 601"),
        (Explode, "scene:PE\nw 601"),
        (Pos, "scene:PE\ntypes:gigaa\nw 601"),
        (Pos, "scene:PE\ntypes:伴\nw 601"),
        (Pos, "scene:PE\ntypes:duck\nw 601"),
        (Pos, "scene:PE\ntypes:鬼\nw 601"),
        (Pos, "scene:PE\ntypes:regu imp\nw 601"),
        (Pos, "scene:PE\ntypes:红\nrawExplode:true\nw 601"),
        (Pos, "scene:PE\ntypes:红\nprotect:18abc\nw 601"),
        (Pos, "scene:DE\ntypes:红\nrows:16\nw 601"),
        (Pos, "scene:PE\ntypes:红\nrows:121\nw 601"),
        (Pos, "scene:PE\ntypes:红\nw1 601\nw3 601"),
        (Pos, "scene:PE\ntypes:红\nw1 601\nw1 601"),
        (Pogo, "scene:PE\nw 601\nw 601"),
        (Refresh, "scene:PE\nrequire:报\nw 601"),
        (Refresh, "scene:PE\nban:报\nw 601"),
        (Refresh, "scene:PE\nban:杆桶门橄舞潜车豚丑气矿跳\nw 601"),
    ] {
        assert!(
            run(Some(kind), &format!("repeat:1\n{text}"), false).is_err(),
            "{kind:?} {text}"
        );
    }
}

#[test]
fn refresh_minimum_wave_length_does_not_limit_observation_times() {
    let refresh = |length| {
        run(
            Some(Refresh),
            &format!("scene:PE\nrepeat:1\nw {length}"),
            true,
        )
    };
    assert!(refresh(600).is_err());
    refresh(601).unwrap();
    run(Some(Pos), "scene:PE\nrepeat:1\ntypes:红\nw 600", true).unwrap();
}

#[test]
fn valid_position_queries_can_have_no_samples() {
    for (types, rows) in [("红", "34"), ("鬼白", "16"), ("giga imp", "16")] {
        let plan = format!("scene:PE\ntypes:{types}\nrows:{rows}\nrepeat:1\nw 601");
        run(Some(Pos), &plan, true).unwrap();
    }
}

#[test]
fn spare_fodder_needs_a_shovel_time_and_smart_targets_need_distinct_rows() {
    let pos = |action| {
        run(
            Some(Pos),
            &format!("scene: PE\ntypes:红\nrows:16\nrepeat:1\nw 601\n{action}"),
            true,
        )
    };
    for valid in [
        "C 300~600 2\"1'21 9",
        "C_NUM 300~600 25 9 choose:3",
        "C_POS 300 25 9",
        "C_NUM 300 25 9",
    ] {
        pos(valid).unwrap();
    }
    for invalid in [
        "C 300 11 9",
        "C 300 12 9 choose:1",
        "C 300 12 9 waves:1",
        "C_NUM 300 25 9 choose:3",
        "C_POS 300~600 252 9 choose:2",
        "C_NUM 300 1' 9",
        "C_POS 300 25 9 choose:0",
    ] {
        assert!(pos(invalid).is_err(), "{invalid}");
    }
}
