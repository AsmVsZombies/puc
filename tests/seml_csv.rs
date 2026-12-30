//! Integration tests for `puc seml … --csv`: the export lands as a UTF-8-BOM
//! file (named per the `open_csv` convention for directory targets), the
//! aligned-text table is still printed, and absent `--csv` produces no file.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// A unique scratch directory under the system temp dir, removed on drop.
struct TmpDir(PathBuf);

impl TmpDir {
    fn new(tag: &str) -> Self {
        static SEQ: AtomicU32 = AtomicU32::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("puc_csv_{tag}_{nanos}_{seq}"));
        std::fs::create_dir_all(&dir).unwrap();
        TmpDir(dir)
    }
    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TmpDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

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

fn fixture(name: &str) -> String {
    format!("{}/tests/fixtures/{}", env!("CARGO_MANIFEST_DIR"), name)
}

/// Reads a CSV export, asserting the UTF-8 BOM and returning the body after it.
fn read_csv_body(path: &Path) -> String {
    let bytes = std::fs::read(path).unwrap();
    assert_eq!(&bytes[..3], b"\xEF\xBB\xBF", "missing UTF-8 BOM: {path:?}");
    String::from_utf8(bytes[3..].to_vec()).unwrap()
}

#[test]
fn directory_target_uses_naming_convention() {
    let dir = TmpDir::new("pos");
    let stdout = run(&[
        "seml",
        "pos",
        &fixture("pos.seml"),
        "--csv",
        dir.path().to_str().unwrap(),
    ]);

    // The aligned-text table is still printed (keep-both).
    assert!(stdout.contains("seml pos"), "text table missing: {stdout}");
    assert!(stdout.contains("CSV written to"), "no CSV notice: {stdout}");

    // Exactly one file, named "<stem> (<timestamp>) .csv".
    let entries: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(entries.len(), 1, "expected one CSV, got {entries:?}");
    let name = &entries[0];
    assert!(name.starts_with("pos ("), "bad name: {name}");
    assert!(name.ends_with(") .csv"), "bad name: {name}");

    let body = read_csv_body(&dir.path().join(name));
    assert!(body.starts_with(",900\n"), "row1 mismatch: {body:?}");
    assert!(body.contains("僵尸类别,红\n"), "header row missing");
    assert!(body.contains("\n累积概率,\n"), "cumulative marker missing");
}

#[test]
fn file_target_written_verbatim() {
    let dir = TmpDir::new("pogo");
    let target = dir.path().join("out.csv");
    run(&[
        "seml",
        "pogo",
        &fixture("pogo.seml"),
        "--csv",
        target.to_str().unwrap(),
    ]);

    assert!(target.exists(), "literal-file target not written");
    let body = read_csv_body(&target);
    // Header matches the reference driver exactly (including the trailing comma).
    assert!(
        body.starts_with("时刻,收上行跳跳左,右,收本行跳跳左,右,收下行跳跳左,右,\n"),
        "pogo header mismatch: {:?}",
        body.lines().next()
    );
    // Each data row has 7 comma-terminated cells (tick + 3 ranges × min/max).
    let data = body.lines().nth(1).unwrap();
    assert_eq!(data.matches(',').count(), 7, "row width: {data}");
}

#[test]
fn survive_table_and_csv() {
    let dir = TmpDir::new("survive");
    let stdout = run(&[
        "seml",
        "survive",
        &fixture("survive.seml"),
        "--csv",
        dir.path().to_str().unwrap(),
    ]);

    // Header echoes the (defaulted) hit threshold; the auto-derived type set
    // includes 白/红 (gargs) but never 鸭 (ducky tube, always excluded).
    assert!(stdout.contains("seml survive"), "header missing: {stdout}");
    assert!(stdout.contains("hitThres=1800"), "no hitThres: {stdout}");
    assert!(
        stdout.contains("白") && stdout.contains("红"),
        "garg rows missing"
    );
    assert!(
        !stdout.contains("鸭"),
        "ducky tube should be excluded: {stdout}"
    );
    assert!(
        !stdout.contains("偷"),
        "bungee should be excluded: {stdout}"
    );

    // Every printed 受击率 cell is a percentage in [0, 100].
    for line in stdout.lines().filter(|l| l.trim_start().starts_with("1 ")) {
        let pct = line
            .split_whitespace()
            .find_map(|t| t.strip_suffix('%'))
            .and_then(|n| n.parse::<f64>().ok())
            .unwrap_or_else(|| panic!("no rate in row: {line}"));
        assert!((0.0..=100.0).contains(&pct), "rate out of range: {line}");
    }

    let entries: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(entries.len(), 1, "expected one CSV, got {entries:?}");
    let body = read_csv_body(&dir.path().join(&entries[0]));
    assert!(body.contains("受击率,"), "csv 受击率 row missing: {body}");
    assert!(
        body.contains("未受击均血,"),
        "csv 未受击均血 row missing: {body}"
    );
}

#[test]
fn refresh_table_and_csv() {
    let dir = TmpDir::new("refresh");
    let stdout = run(&[
        "seml",
        "refresh",
        &fixture("refresh.seml"),
        "--csv",
        dir.path().to_str().unwrap(),
    ]);

    // Terminal: per-wave columns (both w6) plus the 总计 (total) column and the
    // 平均意外率 summary row.
    assert!(stdout.contains("seml refresh"), "header missing: {stdout}");
    assert!(stdout.matches("w6").count() >= 2, "wave labels missing");
    assert!(stdout.contains("总计"), "total column missing: {stdout}");
    assert!(stdout.contains("平均意外率"), "avg row missing: {stdout}");

    let entries: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(entries.len(), 1, "expected one CSV, got {entries:?}");
    let body = read_csv_body(&dir.path().join(&entries[0]));

    // Roster + per-wave + 总计 header row.
    assert!(
        body.lines().any(|l| l.ends_with(",w6,w6,总计")),
        "roster/wave/total header missing: {body}"
    );

    // 平均意外率 row: the 总计 cell is the probability of at least one accident
    // across the waves, 1 - prod(1 - rate). Per sample this is bounded by
    // max(rates) <= total <= min(sum(rates), 1); averaging preserves the bounds.
    let avg = body
        .lines()
        .find(|l| l.starts_with("平均意外率,"))
        .expect("avg row");
    let cells: Vec<f64> = avg
        .trim_start_matches("平均意外率,")
        .split(',')
        .map(|c| c.trim_end_matches('%').parse::<f64>().expect("pct cell"))
        .collect();
    assert_eq!(cells.len(), 3, "expected w1,w2,total cells: {avg}");
    // Cells are rounded to 3 decimals, so allow a small tolerance for the bounds.
    let tol = 0.01;
    assert!(cells[2] >= cells[0] - tol, "total < w1: {avg}");
    assert!(cells[2] >= cells[1] - tol, "total < w2: {avg}");
    assert!(
        cells[2] <= cells[0] + cells[1] + tol,
        "total > sum of waves: {avg}"
    );
    assert!(cells[2] <= 100.0 + tol, "total exceeds 100%: {avg}");
}

#[test]
fn refresh_accepts_skipped_duplicated_and_out_of_order_waves() {
    let dir = TmpDir::new("refresh_waves");
    let seml_path = dir.path().join("waves.seml");
    std::fs::write(
        &seml_path,
        "\
scene:PE
require:红白
repeat:1

w1 601
PP 225 25 9

w3 601
PP 260 25 9

w3 601
PP 300 25 9

w2 601
PP 318 25 9
",
    )
    .unwrap();

    let stdout = run(&["seml", "refresh", seml_path.to_str().unwrap(), "--compact"]);

    let header = stdout
        .lines()
        .find(|line| line.contains("w1") && line.contains("w2") && line.contains("w3"))
        .unwrap_or_else(|| panic!("wave header missing: {stdout}"));
    let labels: Vec<&str> = header
        .split_whitespace()
        .filter(|cell| cell.starts_with('w'))
        .collect();
    assert_eq!(labels, vec!["w1", "w3", "w3", "w2"]);
}

#[test]
fn refresh_total_with_certain_empty_wave() {
    // An empty wave spawns zombies but fires no cob, so curr_hp == init_hp and
    // hp_ratio == 1.0. Under activate:true that makes accident_rate exactly 1.0
    // (get_accident_rate's clamp boundary, where the raw value is 1 + eps). This
    // exercises the rate >= 1 branch of the 1 - prod(1 - rate) total: log1p(-1)
    // is -inf, so the total must resolve to 100% rather than NaN.
    let dir = TmpDir::new("refresh_certain");
    let seml_path = dir.path().join("certain.seml");
    std::fs::write(
        &seml_path,
        "\
scene:PE
require:红白
activate:true
repeat:1

w1 601
",
    )
    .unwrap();

    let stdout = run(&[
        "seml",
        "refresh",
        seml_path.to_str().unwrap(),
        "--csv",
        dir.path().to_str().unwrap(),
    ]);
    assert!(!stdout.contains("NaN"), "NaN leaked into output: {stdout}");

    let entries: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|n| n.ends_with(".csv"))
        .collect();
    assert_eq!(entries.len(), 1, "expected one CSV, got {entries:?}");
    let body = read_csv_body(&dir.path().join(&entries[0]));
    assert!(!body.contains("NaN"), "NaN leaked into csv: {body}");

    let avg = body
        .lines()
        .find(|l| l.starts_with("平均意外率,"))
        .expect("avg row");
    let cells: Vec<f64> = avg
        .trim_start_matches("平均意外率,")
        .split(',')
        .map(|c| c.trim_end_matches('%').parse::<f64>().expect("pct cell"))
        .collect();
    // Lone w1 column plus the 总计 total, both certain at 100%.
    assert_eq!(cells.len(), 2, "expected w1,total cells: {avg}");
    for cell in &cells {
        assert!(
            (cell - 100.0).abs() < 0.01,
            "expected 100%, got {cell}: {avg}"
        );
    }
}

#[test]
fn absent_csv_writes_no_file() {
    let dir = TmpDir::new("none");
    let stdout = run(&["seml", "smash", &fixture("smash.seml")]);
    assert!(!stdout.contains("CSV written to"), "unexpected CSV notice");
    // The flag default is off — nothing should have been created anywhere we own.
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

/// 瞬伤 equals the sum of its three row columns and 炮伤 = 瞬伤 + 损伤, in
/// both the default (pop-timing averaged) and `rawExplode:true` modes.
#[test]
fn explode_csv_rows_sum_in_both_modes() {
    let src = std::fs::read_to_string(fixture("explode.seml")).unwrap();
    let src = src.replace("repeat:10000", "repeat:300");
    for raw in [false, true] {
        let dir = TmpDir::new(if raw { "explode_raw" } else { "explode" });
        let seml = dir.path().join("e.seml");
        let body = if raw {
            format!("rawExplode:true\n{src}")
        } else {
            src.clone()
        };
        std::fs::write(&seml, body).unwrap();
        let target = dir.path().join("out.csv");
        run(&[
            "seml",
            "explode",
            seml.to_str().unwrap(),
            "--csv",
            target.to_str().unwrap(),
        ]);
        let csv = read_csv_body(&target);
        let last = csv.lines().last().unwrap();
        let cells: Vec<&str> = last.split(',').collect();
        // tick, then 6 groups of 3 waves, each group followed by an empty cell.
        let cell = |group: usize, wave: usize| -> f64 {
            cells[1 + group * 4 + wave]
                .trim_matches(|c| c == '[' || c == ']')
                .parse()
                .unwrap_or_else(|_| panic!("bad cell in {last}"))
        };
        for w in 0..3 {
            let (total, explode, hp) = (cell(0, w), cell(1, w), cell(2, w));
            let rows = cell(3, w) + cell(4, w) + cell(5, w);
            assert!((explode - rows).abs() < 0.003, "raw={raw} rows: {last}");
            assert!(
                (total - explode - hp).abs() < 0.003,
                "raw={raw} total: {last}"
            );
            assert!(explode > 0.0, "raw={raw} no 瞬伤: {last}");
        }
    }
}
