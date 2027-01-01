use puc::{capture, parser::run_intercept};

fn query(command: &str) -> String {
    let (result, text, diagnostics) = capture(|| run_intercept(command));
    assert!(
        result.is_ok() && !text.is_empty(),
        "{command}: {result:?} {diagnostics}"
    );
    text
}

fn field<'a>(result: &'a str, name: &str) -> &'a str {
    result
        .split_whitespace()
        .find_map(|s| s.strip_prefix(name))
        .expect(result)
}

#[test]
fn equivalent_expressions_give_the_same_intercept() {
    let expression = query("pe; delay 9-1/16");
    let decimal = query("pe; delay 8.9375");
    assert_eq!(
        field(&expression, "intercept="),
        field(&decimal, "intercept=")
    );
}

#[test]
fn a_fractional_pixel_is_rounded_only_inside_the_board() {
    let (result, text, warnings) = capture(|| run_intercept("pe; delay 9.987"));
    result.unwrap();
    assert!(!warnings.is_empty());
    let edge = query("pe; delay 9.9875");
    assert_eq!(field(&text, "col="), field(&edge, "col="));
    assert_eq!(field(&text, "intercept="), field(&edge, "intercept="));
}

#[test]
fn invalid_queries_return_a_reason() {
    for command in [
        "imp 0/0",
        "imp 1/0",
        "imp 1e60",
        "imp 855",
        "delay 1 8 > 1 0/0,700",
        "delay 9.99",
        "max 1 8,9.999 > 1",
        "hit 2147483647",
        "wave 424 318; delay 1 8 > 1 400.05,400.05",
    ] {
        let (result, _, _) = capture(|| run_intercept(command));
        assert!(
            result.is_err_and(|message| !message.is_empty()),
            "{command}"
        );
    }
}

#[test]
fn a_delayed_query_accounts_for_later_ice_without_changing_the_wave() {
    let positions = |text: &str| {
        text.split_whitespace()
            .filter_map(|s| s.strip_prefix("garg_x="))
            .map(|x| x.parse::<f32>().unwrap())
            .collect::<Vec<_>>()
    };
    for (scene, tail) in [("pe", ""), ("re", " 1")] {
        for action in ["hit", "nohit"] {
            let cmd = format!("{action}{tail}");
            let base = positions(&query(&format!("{scene}; wave 400 318; {cmd}")));
            let later = positions(&query(&format!("{scene}; wave 400 568; {cmd}")));
            assert_ne!(base, later);
            let pair = query(&format!("{scene}; wave 400 318; {cmd} 250; {cmd}"));
            assert_eq!(positions(&pair), [later, base].concat());
        }
    }
}

#[test]
fn a_plant_can_still_intercept_on_the_bite_tick() {
    let eat = |action| {
        let report = query(&format!("pe; {action} 1 8 > 1 700,700"));
        field(&report, "eat=").parse::<i32>().unwrap()
    };
    assert_eq!(eat("doom"), eat("delay") + 1);
}

#[test]
fn ice_on_release_defers_biting_until_after_the_rethrow() {
    let times = |wave: &str| {
        let result = query(&format!("pe; wave {wave}; delay 1 8 > 1 700,700"));
        let tick = |key| field(&result, key).parse::<i32>().unwrap();
        (tick("eat="), tick("iceable="))
    };
    let plain = times("318");
    let during = times("423 318");
    let release = times("424 318");
    assert!(plain.0 < during.0 && during.0 < release.0);
    assert!(plain.1 < during.1 && during.1 < release.1);
}

#[test]
fn a_garg_that_has_moved_since_the_ice_is_already_thawed() {
    let iceable = |x: i32, activation: i32| {
        let report = query(&format!("pe; wave 400 {activation}; delay 1 8 > 1 {x},{x}"));
        field(&report, "iceable=").parse::<i32>().unwrap()
    };
    // At 900 the freeze may still be active. A garg at 760 has already
    // walked left of the frozen group, while one at 790 may still be frozen.
    assert_eq!(iceable(760, 900), iceable(760, 1000));
    assert!(iceable(790, 900) > iceable(790, 1000));
}

#[test]
fn the_best_landing_is_usable_as_a_delay_query() {
    let best = query("pe; max 1 8,9 > 1 700,700");
    for col in field(&best, "best_cols=")
        .trim_matches(['[', ']'])
        .split(',')
    {
        assert!((8.0..=9.0).contains(&col.parse::<f64>().unwrap()));
        let direct = query(&format!("pe; delay 1 {col} > 1 700,700"));
        assert_eq!(field(&direct, "intercept="), field(&best, "intercept="));
    }
}

#[test]
fn all_roof_tails_cover_the_individual_queries() {
    let all = query("re; hit 0");
    let mut tails = Vec::new();
    for line in all.lines() {
        let range = field(line, "cob_col=");
        let (a, b) = range.split_once('~').unwrap_or((range, range));
        for tail in a.parse::<u8>().unwrap()..=b.parse().unwrap() {
            let single = query(&format!("re; hit {tail}"));
            for key in ["above=", "same=", "below="] {
                assert_eq!(field(line, key), field(&single, key));
            }
            tails.push(tail);
        }
    }
    assert!(tails.into_iter().eq(1..=8));
}

#[test]
fn reverse_lookup_includes_the_throwing_gargantuar() {
    let range = |line: &str, key| {
        let (lo, hi) = field(line, key).split_once('~').unwrap();
        (lo.parse::<f32>().unwrap(), hi.parse::<f32>().unwrap())
    };
    for scene in ["pe", "re"] {
        for x in [400.00003f32, 400.99997, 700., 854.] {
            let (lo, hi) = range(&query(&format!("{scene}; imp {x}")), "imp_x=");
            let back = query(&format!("{scene}; imp garg {},{}", lo as i32, hi as i32));
            let (left, right) = range(&back, "garg_x=");
            assert!((left..=right).contains(&x));
            for endpoint in [left, right] {
                query(&format!("{scene}; imp {endpoint}"));
            }
        }
    }
}
