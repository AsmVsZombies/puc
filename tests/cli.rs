use std::process::{Command, Output};

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_puc"))
        .args(args)
        .output()
        .expect("start puc")
}

fn query(args: &[&str]) -> String {
    let out = run(args);
    assert!(
        out.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(!text.trim().is_empty(), "{args:?}");
    text
}

#[test]
fn invalid_requests_are_rejected() {
    for args in [
        &["coord", "300", "--zombies", "football,footbal"][..],
        &["time", "pe", "cob", "2", "9", "--zombies", "footbal"],
        &["coord", "0", "--kind", "doom"],
        &["coord", "100", "--ice", "1", "--x", "700"],
        &["time", "re", "cob", "2", "7"],
        &["time", "de", "cob", "2", "9.99"],
        &["coord", "500", "--scene", "de", "--zombies", "regular,duck"],
        &["coord", "500", "--zombies", "flag"],
        &["time", "pe", "cob", "1", "9", "--zombies", "duck"],
        &["time", "pe", "cob", "2", "9", "--zombies", "pogo_walk"],
        &["intercept", "pe; wave 7/2"],
    ] {
        let out = run(args);
        assert!(!out.status.success() && !out.stderr.is_empty(), "{args:?}");
    }
}

#[test]
fn spawn_rules_apply_to_trajectories_but_not_custom_positions() {
    let normal = query(&["coord", "500", "--scene", "de"]);
    let custom = query(&[
        "coord",
        "500",
        "--scene",
        "de",
        "--x",
        "600",
        "--zombies",
        "duck,flag,pogo_walk",
    ]);
    for key in ["duck", "flag", "pogo_walk"] {
        let present = |report: &str| {
            report
                .lines()
                .any(|s| s.split_whitespace().next() == Some(key))
        };
        assert!(!present(&normal) && present(&custom), "{key}");
    }
    // A shot in pool row 2 can hit cars in both land lanes, never in the water.
    let times = query(&["time", "pe", "cob", "2", "9", "--zombies", "zomboni"]);
    let lanes: Vec<_> = times
        .lines()
        .last()
        .unwrap()
        .split_whitespace()
        .skip(1)
        .map(|c| c.contains('~'))
        .collect();
    assert_eq!(lanes, [true, true, false]);
}

#[test]
fn docs_fit_in_one_resource_read() {
    let bpe = tiktoken_rs::o200k_base().unwrap();
    for topic in ["seml", "intercept", "conventions", "examples"] {
        let doc = query(&["docs", topic]).replace("\r\n", "\n");
        assert!(
            bpe.encode_with_special_tokens(&doc).len() <= 5000,
            "{topic}"
        );
    }
}

#[test]
fn landing_and_timing_queries_agree_at_the_window_edges() {
    // For a throw at the centre of the field, test the target in the same row.
    // The day field has two actual lanes below row 3. Coord also lists
    // theoretical offsets outside the field for doom.
    for (kind, span) in [("cob", 1), ("doom", 3)] {
        let times = query(&["time", "de", kind, "3", "6", "--zombies", "gargantuar"]);
        let (first, last) = window(&times, span.min(2));
        assert!(first <= last);
        for (tick, hits) in [
            (first - 1., false),
            (first, true),
            (last, true),
            (last + 1., false),
        ] {
            let landings = query(&[
                "coord",
                &tick.to_string(),
                "--scene",
                "de",
                "--kind",
                kind,
                "--zombies",
                "gargantuar",
            ]);
            let (lo, hi) = window(&landings, span);
            assert_eq!((lo..=hi).contains(&6.), hits, "{kind} at {tick}");
        }
    }
}

fn window(report: &str, cells_after: usize) -> (f64, f64) {
    let cell = report
        .split_whitespace()
        .rev()
        .nth(cells_after)
        .expect(report);
    let (lo, hi) = cell.split_once('~').expect(report);
    (lo.parse().unwrap(), hi.parse().unwrap())
}

#[test]
fn hitting_the_left_of_the_damage_domain_does_not_discard_a_lane() {
    let landings = query(&["coord", "1000", "--scene", "de", "--zombies", "digger"]);
    let col = window(&landings, 1).0.to_string();
    let times = query(&["time", "de", "cob", "2", &col, "--zombies", "digger"]);
    let (first, last) = window(&times, 1);
    assert!((first..=last).contains(&1000.));
}

#[test]
fn transition_covers_the_entire_car_batch_and_the_returning_miners() {
    let roof = query(&[
        "coord",
        "33",
        "--scene",
        "re",
        "--roof-tail",
        "1",
        "--zombies",
        "zomboni",
    ]);
    let car = roof
        .lines()
        .find(|s| s.split_whitespace().next() == Some("zomboni"))
        .unwrap();
    let early = query(&["ipp", "33"]);
    let tail = early
        .lines()
        .find(|s| s.split_whitespace().next() == Some("1"))
        .unwrap();
    let above: f64 = tail.split_whitespace().nth(1).unwrap().parse().unwrap();
    assert_eq!(above, window(car, 2).0);

    let late = query(&["--lang", "en", "ipp", "3000", "--ice", "0"]);
    let two_rows = late
        .split_whitespace()
        .find_map(|s| s.strip_prefix("two_rows="))
        .unwrap();
    let mut expected = (f64::NEG_INFINITY, f64::INFINITY);
    for zombie in ["zomboni", "digger_reverse"] {
        let report = query(&["coord", "3000", "--scene", "pe", "--zombies", zombie]);
        for lane in [0, 1] {
            let (lo, hi) = window(&report, lane);
            expected = (expected.0.max(lo), expected.1.min(hi));
        }
    }
    assert_eq!(window(two_rows, 0), expected);
}

#[test]
fn transition_and_extreme_agree_on_the_last_safe_landing() {
    let fast = query(&["extreme", "--fast", "1034", "--ice", "602"]);
    let slow = query(&["extreme", "--slow", "1034", "--ice", "602"]);
    let transition = query(&["ipp", "433", "--wave-len", "601", "--ice", "1"]);
    let value = |report: &str, field: &str| -> f64 {
        report
            .split_whitespace()
            .find_map(|s| s.strip_prefix(field))
            .expect(report)
            .parse()
            .unwrap()
    };
    assert!(value(&fast, "coord=") < value(&slow, "coord="));
    assert_eq!(value(&fast, "just_safe="), value(&transition, "cob_col="));
}

#[cfg(feature = "mcp")]
#[test]
fn mcp_and_cli_agree_on_flag_landings_and_reject_misspelled_options() {
    use serde_json::{json, Value};
    use std::io::{BufRead, BufReader, Write};
    use std::process::Stdio;

    let mut server = Command::new(env!("CARGO_BIN_EXE_puc"))
        .arg("mcp-server")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = server.stdin.take().unwrap();
    let mut lines = BufReader::new(server.stdout.take().unwrap()).lines();
    let mut read = || serde_json::from_str::<Value>(&lines.next().unwrap().unwrap()).unwrap();
    let init = json!({
        "jsonrpc":"2.0", "id":1, "method":"initialize",
        "params":{"protocolVersion":"2025-06-18", "capabilities":{},
                  "clientInfo":{"name":"test", "version":"1"}}
    });
    writeln!(input, "{init}").unwrap();
    assert!(read()["result"].is_object());
    let ready = json!({"jsonrpc":"2.0", "method":"notifications/initialized"});
    writeln!(input, "{ready}").unwrap();
    let mut coord = |id: u8, arguments: Value| {
        let call = json!({
            "jsonrpc":"2.0", "id":id, "method":"tools/call",
            "params":{"name":"puc_coord", "arguments":arguments}
        });
        writeln!(input, "{call}").unwrap();
        read()
    };
    let valid = coord(
        2,
        json!({"time":1000, "wave":"flag", "zombies":"flag", "scene":null}),
    );
    let typo = coord(3, json!({"time":1000, "waves":"flag"}));
    drop(input);
    assert!(server.wait().unwrap().success());

    let cli = query(&["coord", "1000", "--wave", "FLAG", "--zombies", "FLAG"]);
    let mcp = valid["result"]["content"][0]["text"].as_str().unwrap();
    assert_eq!(window(&cli, 1), window(mcp, 1));
    assert_eq!(typo["result"]["isError"], true);
    assert!(!run(&["coord", "1000", "--waves", "flag"]).status.success());
}
