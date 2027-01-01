use crate::game;

pub fn print_warning(msg: &str) {
    errln!("warning: {}", msg);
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

fn garg_x_part(x: Option<(f32, f32)>) -> String {
    match x {
        Some((lo, hi)) => format!(" garg_x=[{lo},{hi}]"),
        None => String::new(),
    }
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
    let (eat_str, iceable_str) = match eat {
        game::Eat::Empty => ("none".to_string(), "none".to_string()),
        game::Eat::Some { eat, iceable } => (eat.to_string(), iceable.to_string()),
    };
    format!(
        "intercept={}{} eat={} iceable={}",
        intercept_str, unsafe_part, eat_str, iceable_str
    )
}

/// A result with the tail kept separate for grouping adjacent columns.
pub struct CobLine {
    label: String,
    tail: Option<i32>,
    result: String,
}

pub fn format_delay_result(
    shots: &[(game::Cob, Vec<i32>)],
    garg_rows: &[i32],
    eat: &game::Eat,
    intercept: &game::Intercept,
    x: Option<(f32, f32)>,
) -> CobLine {
    let rows = shots
        .iter()
        .map(|(cob, _)| cob.row.to_string())
        .collect::<Vec<_>>()
        .join(",");
    let cob = &shots[0].0;
    CobLine {
        label: format!("delay row={rows} col={}", game::pixel_to_col(cob.pixel)),
        tail: cob.cob_col,
        result: format!(
            "garg_rows=[{}]{} {}",
            format_rows(garg_rows),
            garg_x_part(x),
            format_eat_and_intercept(eat, intercept)
        ),
    }
}

pub fn print_doom_result(
    doom_row: i32,
    doom_col: i32,
    garg_rows: &[i32],
    eat: &game::Eat,
    intercept: &game::Intercept,
    modified_min_max_garg_x: Option<(f32, f32)>,
) {
    outln!(
        "doom row={} col={} garg_rows=[{}]{} {}",
        doom_row,
        doom_col,
        format_rows(garg_rows),
        garg_x_part(modified_min_max_garg_x),
        format_eat_and_intercept(eat, intercept),
    );
}

pub fn format_max_result(
    hit_row: i32,
    pixels: (i32, i32),
    cob_col: Option<i32>,
    garg_rows: &[i32],
    best: Option<(&[i32], &game::Eat, &game::Intercept)>,
    x: Option<(f32, f32)>,
) -> CobLine {
    let result = match best {
        Some((pixels, eat, intercept)) => {
            let cols = pixels
                .iter()
                .map(|&p| game::pixel_to_col(p).to_string())
                .collect::<Vec<_>>()
                .join(",");
            format!(
                "best_cols=[{cols}] {}",
                format_eat_and_intercept(eat, intercept)
            )
        }
        None => "result=cannot_intercept_without_harm".into(),
    };
    CobLine {
        label: format!(
            "max row={hit_row} col_range={}~{}",
            game::pixel_to_col(pixels.0),
            game::pixel_to_col(pixels.1),
        ),
        tail: cob_col,
        result: format!(
            "garg_rows=[{}]{} {result}",
            format_rows(garg_rows),
            garg_x_part(x)
        ),
    }
}

fn fmt_x_col(pixel: Option<i32>) -> String {
    match pixel {
        Some(x) => format!("{x}(col={})", game::pixel_to_col(x)),
        None => "cannot".into(),
    }
}

/// Show the most common landing and any row-specific exceptions.
fn fmt_by_row(label: &str, vals: &[(i32, Option<i32>)]) -> String {
    let count = |x| vals.iter().filter(|&&(_, v)| v == x).count();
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

pub fn format_landing_x(
    scene: &game::Scene,
    mode: game::Landing,
    range: (f32, f32),
    tail: Option<i32>,
) -> CobLine {
    use game::RelRow::{Above, Below, Same};
    let (label, x) = match mode {
        game::Landing::Hit => ("hit", range.1),
        game::Landing::NoHit => ("nohit", range.0),
    };
    let landing = |name: &str, rels: &[game::RelRow]| {
        fmt_by_row(name, &game::landing_xs(scene, tail, x, rels, mode))
    };
    let rows = if scene.is_roof() {
        format!(
            "{} {} {}",
            landing("above", &[Above]),
            landing("same", &[Same]),
            landing("below", &[Below])
        )
    } else {
        let two = landing("two_rows", &[Same, Below]);
        let other = match mode {
            game::Landing::Hit => landing("three_rows", &[Above, Same, Below]),
            game::Landing::NoHit => landing("above", &[Above]),
        };
        format!("{two} {other}")
    };
    CobLine {
        label: label.into(),
        tail,
        result: format!("garg_x={} {rows}", x as i32),
    }
}

pub fn print_cob_col_lines(lines: &[CobLine]) {
    for group in lines.chunk_by(|a, b| {
        a.tail.zip(b.tail).is_some_and(|(x, y)| x + 1 == y)
            && a.label == b.label
            && a.result == b.result
    }) {
        let first = &group[0];
        let tail = match first.tail {
            None => String::new(),
            Some(c) if group.len() == 1 => format!(" cob_col={c}"),
            Some(c) => format!(" cob_col={c}~{}", c + group.len() as i32 - 1),
        };
        outln!("{}{} {}", first.label, tail, first.result);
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
