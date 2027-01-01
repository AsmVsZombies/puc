//! Exercise the CLI in an isolated directory. Check the data, independent of labels and filenames.

use csv::StringRecord;
use std::{fs, path::PathBuf, process::Command, time::SystemTime};

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn run(kind: &str, input: &str, target: Option<&str>) -> Vec<StringRecord> {
    let id = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path = std::env::temp_dir().join(format!("puc_{kind}_{}_{id}", std::process::id()));
    fs::create_dir(&path).unwrap();
    let dir = Scratch(path);
    fs::write(dir.0.join("input.seml"), input).unwrap();

    let mut cmd = Command::new(env!("CARGO_BIN_EXE_puc"));
    cmd.current_dir(&dir.0)
        .args(["seml", "--threads", "1", kind, "input.seml"]);
    if let Some(path) = target {
        cmd.args(["--csv", path]);
    }
    let out = cmd.output().unwrap();
    assert!(
        out.status.success(),
        "{kind}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(!out.stdout.is_empty());

    let mut exports = fs::read_dir(&dir.0)
        .unwrap()
        .map(|f| f.unwrap().path())
        .filter(|p| p.extension().is_some_and(|ext| ext == "csv"));
    let Some(target) = target else {
        assert!(exports.next().is_none());
        return vec![];
    };
    let file = exports.next().expect("missing CSV");
    assert!(exports.next().is_none());
    if target != "." {
        assert_eq!(file, dir.0.join(target));
    }
    csv::ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .from_path(file)
        .unwrap()
        .records()
        .collect::<Result<_, _>>()
        .unwrap()
}

#[test]
fn csv_is_opt_in() {
    run("smash", include_str!("fixtures/smash.seml"), None);
}

#[test]
fn the_pogo_scan_covers_every_requested_tick() {
    let input = include_str!("fixtures/pogo.seml");
    let rows = run("pogo", input, Some("scan.csv"));
    check_scan(input, &rows);
}

fn check_scan(input: &str, rows: &[StringRecord]) {
    let (first, last) = input
        .lines()
        .find(|s| s.starts_with('w'))
        .unwrap()
        .split_whitespace()
        .skip(1)
        .find_map(|s| s.split_once('~'))
        .unwrap();
    let ticks = rows.iter().filter_map(|row| row[0].parse::<i32>().ok());
    assert!(ticks.eq(first.parse().unwrap()..=last.parse().unwrap()));
}

fn percentages(row: &StringRecord) -> Vec<f64> {
    row.iter()
        .filter_map(|cell| cell.strip_suffix('%'))
        .map(|x| x.parse().unwrap())
        .collect()
}

#[test]
fn survival_and_hit_rates_agree_with_counts() {
    for (kind, input) in [
        ("pos", include_str!("fixtures/pos.seml")),
        ("survive", include_str!("fixtures/survive.seml")),
    ] {
        let rows = run(kind, input, Some("."));
        let i = rows
            .iter()
            .position(|row| !percentages(row).is_empty())
            .expect(kind);
        for (j, rate) in percentages(&rows[i]).into_iter().enumerate() {
            let count: f64 = rows[i + 1][j + 1].parse().unwrap();
            let total: f64 = rows[i + 2][j + 1].parse().unwrap();
            assert!((0.0..=total).contains(&count));
            assert!((rate - 100.0 * count / total).abs() < 0.01);
        }
    }
}

#[test]
fn pos_counts_only_actual_summons_even_after_the_parent_crosses_the_target() {
    for target in ["", "targetPos:799\n"] {
        let plan =
            format!("scene:PE\ntypes:白鬼舞伴\nrepeat:1\n{target}w1 100\nw2 1100\nPP 750 25 9.9");
        let rows = run("pos", &plan, Some("."));
        let i = rows
            .iter()
            .position(|r| !percentages(r).is_empty())
            .unwrap();
        let total = |col: usize| rows[i + 2][col].parse::<usize>().unwrap();
        for (early, late) in [(2, 6), (4, 8)] {
            assert!(rows[i][early].is_empty());
            assert_eq!(total(early), 0);
            assert!(rows[i + 1][late].parse::<usize>().unwrap() > 0);
        }
        assert!(total(6) <= total(5)); // At most one imp per giant.
        assert!(total(8) > total(7)); // Each dancer calls several backups.
    }
}

#[test]
fn smash_counts_each_eligible_lane_once_and_reports_per_giant_probabilities() {
    // Both cannons share a lane. The protected water lane cannot spawn a giant.
    let plan = "scene:PE\nprotect:15 18 38\nrepeat:2\nw 2500";
    let rows = run("smash", plan, Some("."));
    let mut rates = rows.iter().map(percentages).skip_while(Vec::is_empty);
    let total = rates.next().unwrap();
    let per_lane = rates.take_while(|r| !r.is_empty()).collect::<Vec<_>>();
    assert_eq!(per_lane.as_slice(), std::slice::from_ref(&total));
    assert!(total.iter().all(|p| (0.0..=100.0).contains(p)));
}

#[test]
fn an_unattended_wave_cannot_end_other_refresh_trials() {
    let attack = "w6 601\nPP 225 25 9\nPP 260 25 9\nPP 300 25 9";
    let plan =
        format!("scene:PE\nrepeat:1\nrequire:杆桶门橄舞潜车豚丑\n{attack}\nw6 6000\n{attack}");
    let rows = run("refresh", &plan, Some("."));
    let rates = rows
        .iter()
        .map(percentages)
        .find(|r| !r.is_empty())
        .unwrap();
    let [before, unattended, after, _] = rates.as_slice() else {
        panic!("missing wave results");
    };
    assert!(before > unattended && after > unattended);
}

#[test]
fn refresh_total_is_the_probability_of_at_least_one_accident() {
    let input = include_str!("fixtures/refresh.seml");
    let rows = run("refresh", input, Some("."));
    let requested = input
        .split_whitespace()
        .filter(|s| s.starts_with('w'))
        .collect::<Vec<_>>();
    assert!(rows.iter().any(|row| row
        .iter()
        .filter(|s| s.starts_with('w'))
        .eq(requested.iter().copied())));
    let rates = rows
        .iter()
        .map(percentages)
        .find(|r| !r.is_empty())
        .unwrap();
    let (&total, waves) = rates.split_last().unwrap();
    assert_eq!(waves.len(), requested.len());
    assert!(rates.iter().all(|p| (0.0..=100.0).contains(p)));
    assert!(waves.iter().all(|p| *p <= total + 0.01));
    assert!(total <= waves.iter().sum::<f64>().min(100.0) + 0.01);
}

#[test]
fn explosion_damage_adds_up_in_both_modes() {
    for raw in [false, true] {
        let input = format!(
            "rawExplode:{raw}\n{}",
            include_str!("fixtures/explode.seml")
        );
        let rows = run("explode", &input, Some("."));
        check_scan(&input, &rows);
        for row in rows.iter().filter(|r| r[0].parse::<i32>().is_ok()) {
            let values: Vec<f64> = row
                .iter()
                .skip(1)
                .filter(|s| !s.is_empty())
                .map(|s| s.trim_matches(['[', ']']).parse().unwrap())
                .collect();
            // Each of the six damage measures has one value per wave.
            let waves = values.len() / 6;
            assert!(waves > 0 && values.len() == 6 * waves);
            for w in 0..waves {
                let [total, instant, bites, above, same, below] =
                    std::array::from_fn(|i| values[i * waves + w]);
                assert!((instant - above - same - below).abs() < 0.003);
                assert!((total - instant - bites).abs() < 0.003);
            }
        }
    }
}
