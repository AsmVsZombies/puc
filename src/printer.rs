use crate::game;
use game::RelRow;

pub fn print_warning(msg: &str) {
    errln!("warning: {}", msg);
}

pub fn print_error(error: &str) {
    errln!("error: {}", error);
}

pub fn print_error_with_input(error: &str, input: &str) {
    errln!("error: {} (got: {})", error, input);
}

pub fn print_too_many_arguments_error() {
    errln!("error: too many arguments");
}

pub fn print_bad_format_error() {
    errln!("error: bad input format");
}

fn floor_3(v: f32) -> f32 {
    (v * 1000.0).floor() / 1000.0
}

fn format_ice_cob(times: &game::IceAndCobTimes, min_max_garg_x: (f32, f32)) -> String {
    let ice = times
        .ice_times
        .iter()
        .map(|t| t.to_string())
        .collect::<Vec<_>>()
        .join(",");
    let (lo, hi) = min_max_garg_x;
    format!(
        "ice=[{}] cob={} garg_x=[{:.3},{:.3}]",
        ice,
        times.cob_time,
        floor_3(lo),
        floor_3(hi),
    )
}

pub fn print_wave_status(times: &game::IceAndCobTimes, min_max_garg_x: (f32, f32)) {
    if min_max_garg_x.1 as i32 > 817 {
        print_warning("cannot hit all gargs at this tick");
    }
    outln!("wave {}", format_ice_cob(times, min_max_garg_x));
}

pub fn print_delay_status(times: &game::IceAndCobTimes, min_max_garg_x: (f32, f32)) {
    if min_max_garg_x.1 as i32 > 817 {
        print_warning("cannot hit all gargs at this tick");
    }
    errln!("# delayed {}", format_ice_cob(times, min_max_garg_x));
}

fn format_rows(rows: &[i32]) -> String {
    rows.iter()
        .map(|r| r.to_string())
        .collect::<Vec<_>>()
        .join(",")
}

fn format_cobs(cob_and_garg_rows: &[(game::Cob, Vec<i32>)]) -> String {
    let hit_rows: Vec<String> = cob_and_garg_rows
        .iter()
        .map(|(cob, _)| cob.row().to_string())
        .collect();
    let cob = &cob_and_garg_rows[0].0;
    let col_part = format!("col={}", cob.col());
    let cob_col_part = match cob {
        game::Cob::Roof { cob_col, .. } => format!(" cob_col={}", cob_col),
        _ => String::new(),
    };
    format!("row={} {}{}", hit_rows.join(","), col_part, cob_col_part)
}

fn format_eat_and_intercept(eat: &game::Eat, intercept: &game::Intercept) -> String {
    let intercept_str = match intercept {
        game::Intercept::Empty => "cannot".to_string(),
        game::Intercept::Ticks(ticks) => ticks.to_string(),
    };
    let unsafe_part = match game::unsafe_ticks(eat, intercept) {
        None => String::new(),
        Some(ticks) => format!(" unsafe={}", ticks),
    };
    let eat_str = match eat {
        game::Eat::Empty => "none".to_string(),
        game::Eat::Some { eat, iceable: _ } => eat.to_string(),
    };
    let iceable_str = match eat {
        game::Eat::Empty => "none".to_string(),
        game::Eat::Some { eat: _, iceable } => iceable.to_string(),
    };
    format!(
        "intercept={}{} eat={} iceable={}",
        intercept_str, unsafe_part, eat_str, iceable_str
    )
}

pub fn format_delay_result(
    cob_and_garg_rows: &[(game::Cob, Vec<i32>)],
    garg_rows: &[i32],
    eat: &game::Eat,
    intercept: &game::Intercept,
    modified_min_max_garg_x: Option<(f32, f32)>,
) -> String {
    let garg_x_part = match modified_min_max_garg_x {
        Some((lo, hi)) => format!(" garg_x=[{},{}]", lo, hi),
        None => String::new(),
    };
    format!(
        "delay {} garg_rows=[{}]{} {}",
        format_cobs(cob_and_garg_rows),
        format_rows(garg_rows),
        garg_x_part,
        format_eat_and_intercept(eat, intercept),
    )
}

pub fn print_doom_result(
    doom_row: i32,
    doom_col: i32,
    garg_rows: &[i32],
    eat: &game::Eat,
    intercept: &game::Intercept,
    modified_min_max_garg_x: Option<(f32, f32)>,
) {
    let garg_x_part = match modified_min_max_garg_x {
        Some((lo, hi)) => format!(" garg_x=[{},{}]", lo, hi),
        None => String::new(),
    };
    outln!(
        "doom row={} col={} garg_rows=[{}]{} {}",
        doom_row,
        doom_col,
        format_rows(garg_rows),
        garg_x_part,
        format_eat_and_intercept(eat, intercept),
    );
}

pub fn format_max_result(
    hit_row: i32,
    col_range: (f32, f32),
    cob_col: Option<i32>,
    garg_rows: &[i32],
    best_cols: &[f32],
    eat: &game::Eat,
    intercept: &game::Intercept,
    modified_min_max_garg_x: Option<(f32, f32)>,
) -> String {
    let garg_x_part = match modified_min_max_garg_x {
        Some((lo, hi)) => format!(" garg_x=[{},{}]", lo, hi),
        None => String::new(),
    };
    let cob_col_part = match cob_col {
        Some(c) => format!(" cob_col={}", c),
        None => String::new(),
    };
    let best = best_cols
        .iter()
        .map(|c| c.to_string())
        .collect::<Vec<_>>()
        .join(",");
    format!(
        "max row={} col_range={}~{}{} garg_rows=[{}]{} best_cols=[{}] {}",
        hit_row,
        col_range.0,
        col_range.1,
        cob_col_part,
        format_rows(garg_rows),
        garg_x_part,
        best,
        format_eat_and_intercept(eat, intercept),
    )
}

pub fn format_max_no_harmless(
    hit_row: i32,
    col_range: (f32, f32),
    cob_col: Option<i32>,
    garg_rows: &[i32],
    modified_min_max_garg_x: Option<(f32, f32)>,
) -> String {
    let garg_x_part = match modified_min_max_garg_x {
        Some((lo, hi)) => format!(" garg_x=[{},{}]", lo, hi),
        None => String::new(),
    };
    let cob_col_part = match cob_col {
        Some(c) => format!(" cob_col={}", c),
        None => String::new(),
    };
    format!(
        "max row={} col_range={}~{}{} garg_rows=[{}]{} result=cannot_intercept_without_harm",
        hit_row,
        col_range.0,
        col_range.1,
        cob_col_part,
        format_rows(garg_rows),
        garg_x_part,
    )
}

fn fmt_x_col(x: i32) -> String {
    format!("{}(col={})", x, (x as f32) / 80.)
}

/// Per-cob-row landing pixels merged across relations with `pick` (max for hit, min for nohit),
/// over the cob rows that have every relation in `lists` (e.g. three_rows needs a row above).
fn merge_rows(lists: &[&[(i32, i32)]], pick: fn(i32, i32) -> i32) -> Vec<(i32, i32)> {
    lists[0]
        .iter()
        .filter_map(|&(row, first)| {
            lists[1..]
                .iter()
                .try_fold(first, |acc, list| {
                    list.iter()
                        .find(|&&(r, _)| r == row)
                        .map(|&(_, x)| pick(acc, x))
                })
                .map(|x| (row, x))
        })
        .collect()
}

/// `label=X` with the value shared by most cob rows, plus `label_rowN=Y` for rows that differ.
fn fmt_by_row(label: &str, vals: &[(i32, i32)]) -> String {
    let count = |x: i32| vals.iter().filter(|&&(_, v)| v == x).count();
    let common = vals
        .iter()
        .map(|&(_, x)| x)
        .max_by_key(|&x| count(x))
        .expect("at least one cob row");
    let mut s = format!("{}={}", label, fmt_x_col(common));
    for &(row, x) in vals.iter().filter(|&&(_, x)| x != common) {
        s += &format!(" {}_row{}={}", label, row, fmt_x_col(x));
    }
    s
}

fn cob_col_part(cob_col: Option<i32>) -> String {
    match cob_col {
        Some(c) => format!(" cob_col={}", c),
        None => String::new(),
    }
}

pub fn format_hit_landing_x(scene: &game::Scene, max_garg_x: i32, cob_col: Option<i32>) -> String {
    let hit = |rel| game::hit_landing_xs(scene, cob_col, max_garg_x, rel);
    let (above, same, below) = (hit(RelRow::Above), hit(RelRow::Same), hit(RelRow::Below));
    match scene {
        game::Scene::DE | game::Scene::PE => {
            let same_below = merge_rows(&[&same, &below], i32::max);
            let three_rows = merge_rows(&[&above, &same, &below], i32::max);
            format!(
                "hit garg_x={} {} {}",
                max_garg_x,
                fmt_by_row("same_below", &same_below),
                fmt_by_row("three_rows", &three_rows),
            )
        }
        game::Scene::RE => format!(
            "hit{} garg_x={} {} {} {}",
            cob_col_part(cob_col),
            max_garg_x,
            fmt_by_row("above", &above),
            fmt_by_row("same", &same),
            fmt_by_row("below", &below),
        ),
    }
}

pub fn format_nohit_landing_x(
    scene: &game::Scene,
    min_garg_x: i32,
    cob_col: Option<i32>,
) -> String {
    let nohit = |rel| game::nohit_landing_xs(scene, cob_col, min_garg_x, rel);
    let (above, same, below) = (
        nohit(RelRow::Above),
        nohit(RelRow::Same),
        nohit(RelRow::Below),
    );
    match scene {
        game::Scene::DE | game::Scene::PE => {
            let same_below = merge_rows(&[&same, &below], i32::min);
            format!(
                "nohit garg_x={} {} {}",
                min_garg_x,
                fmt_by_row("same_below", &same_below),
                fmt_by_row("above", &above),
            )
        }
        game::Scene::RE => format!(
            "nohit{} garg_x={} {} {} {}",
            cob_col_part(cob_col),
            min_garg_x,
            fmt_by_row("above", &above),
            fmt_by_row("same", &same),
            fmt_by_row("below", &below),
        ),
    }
}

/// Prints result lines of one command computed per cob tail column, merging consecutive tail
/// columns whose lines are identical apart from `cob_col=N` into `cob_col=A~B`.
pub fn print_cob_col_lines(lines: &[String]) {
    let split = |line: &str| -> (Option<i32>, String) {
        let mut col = None;
        let rest: Vec<&str> = line
            .split(' ')
            .map(
                |tok| match tok.strip_prefix("cob_col=").map(str::parse::<i32>) {
                    Some(Ok(c)) => {
                        col = Some(c);
                        "cob_col=*"
                    }
                    _ => tok,
                },
            )
            .collect();
        (col, rest.join(" "))
    };
    let mut groups: Vec<(i32, i32, String)> = Vec::new();
    for line in lines {
        match split(line) {
            (Some(c), key) => match groups.last_mut() {
                Some((_, last, k)) if *k == key && *last + 1 == c => *last = c,
                _ => groups.push((c, c, key)),
            },
            (None, _) => outln!("{}", line),
        }
    }
    for (first, last, key) in groups {
        let cols = if first == last {
            first.to_string()
        } else {
            format!("{}~{}", first, last)
        };
        outln!(
            "{}",
            key.replacen("cob_col=*", &format!("cob_col={}", cols), 1)
        );
    }
}

pub fn print_imp_x_for_garg(garg_x: f32, imp_x_rnd_0: f32, imp_x_rnd_100: f32) {
    outln!(
        "imp garg_x={} imp_x={:.3}~{:.3}",
        garg_x,
        imp_x_rnd_0,
        imp_x_rnd_100
    );
}

pub fn print_garg_x_for_imp(imp_x_label: &str, min_garg_x: f32, max_garg_x: f32) {
    outln!(
        "imp imp_x={} garg_x={:.3}~{:.3}",
        imp_x_label,
        floor_3(min_garg_x),
        floor_3(max_garg_x),
    );
}
