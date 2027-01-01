use crate::constants;
use crate::game;
use crate::printer;
use evalexpr::{eval_with_context_mut, HashMapContext, Value};

const DEFAULT_SCENE: game::Scene = game::Scene::PE;
const DEFAULT_COB_TIME: i32 = 318;

/// Rewrites integer literals as float literals so that `/` is a float division (`9-1/16` is
/// 8.9375). Identifiers containing digits and literals that already have a fraction or an exponent
/// are left alone.
fn floatify_int_literals(expr: &str) -> String {
    let chars = expr.chars().collect::<Vec<char>>();
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let mut out = String::with_capacity(expr.len() + 8);
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if !c.is_ascii_digit() || (i > 0 && (is_word(chars[i - 1]) || chars[i - 1] == '.')) {
            out.push(c);
            i += 1;
            continue;
        }
        let start = i;
        while i < chars.len() && chars[i].is_ascii_digit() {
            i += 1;
        }
        let mut is_float = false;
        if i < chars.len() && chars[i] == '.' {
            is_float = true;
            i += 1;
            while i < chars.len() && chars[i].is_ascii_digit() {
                i += 1;
            }
        }
        if i < chars.len() && (chars[i] == 'e' || chars[i] == 'E') {
            let mut j = i + 1;
            if j < chars.len() && (chars[j] == '+' || chars[j] == '-') {
                j += 1;
            }
            if j < chars.len() && chars[j].is_ascii_digit() {
                is_float = true;
                i = j;
                while i < chars.len() && chars[i].is_ascii_digit() {
                    i += 1;
                }
            }
        }
        out.extend(&chars[start..i]);
        let followed_by_word = i < chars.len() && is_word(chars[i]);
        if !is_float && !followed_by_word {
            out.push_str(".0");
        }
    }
    out
}

struct Parser {
    scene: game::Scene,
    wave: game::IceAndCobTimes,
    eval_context: HashMapContext,
}

struct Target {
    rows: Vec<i32>,
    x: Option<(f32, f32)>,
}

fn invalid(message: &str, input: impl std::fmt::Display) -> String {
    format!("{message} ({}: {input})", t!("input_error_got"))
}

/// Run the semicolon-separated commands against a fresh wave. The caller reports errors.
pub fn run_intercept(command: &str) -> Result<(), String> {
    let mut parser = Parser {
        scene: DEFAULT_SCENE,
        wave: game::IceAndCobTimes::of_ice_times_and_cob_time(&[], DEFAULT_COB_TIME)?,
        eval_context: HashMapContext::new(),
    };
    for segment in command.split(';') {
        let line = segment.trim().to_lowercase();
        match line.split_whitespace().collect::<Vec<_>>().as_slice() {
            [] => continue,
            ["de" | "ne"] => parser.scene = game::Scene::DE,
            ["pe" | "fe"] => parser.scene = game::Scene::PE,
            ["re" | "me"] => parser.scene = game::Scene::RE,
            ["wave", args @ ..] => parser.wave(args)?,
            ["hit", args @ ..] => parser.hit(args, game::Landing::Hit)?,
            ["nohit", args @ ..] => parser.hit(args, game::Landing::NoHit)?,
            ["delay", args @ ..] => parser.delay(args, None)?,
            ["delay1", args @ ..] => parser.delay(args, Some(game::DelayMode::Delay1))?,
            ["delay2", args @ ..] => parser.delay(args, Some(game::DelayMode::Delay2))?,
            ["delay3", args @ ..] => parser.delay(args, Some(game::DelayMode::Delay3))?,
            ["doom", args @ ..] => parser.doom(args)?,
            ["max", args @ ..] => parser.max_delay(args)?,
            ["imp", args @ ..] => parser.imp(args)?,
            _ => return Err(invalid("unknown command", line)),
        }
    }
    Ok(())
}

impl Parser {
    fn eval(&mut self, expr: &str) -> Result<Value, String> {
        eval_with_context_mut(&floatify_int_literals(expr), &mut self.eval_context)
            .map_err(|e| e.to_string())
    }

    fn integer(&mut self, expr: &str, label: &str) -> Result<i32, String> {
        let value = self.eval(expr)?;
        let n = match value {
            Value::Int(v) => v,
            Value::Float(f) => {
                let rounded = f.round();
                if !f.is_finite() || (f - rounded).abs() >= 1e-6 {
                    return Err(invalid(&t!(label), value));
                }
                rounded as i64
            }
            _ => return Err(invalid(&t!(label), value)),
        };
        i32::try_from(n).map_err(|_| invalid(&t!(label), value))
    }

    fn number(&mut self, expr: &str, label: &str) -> Result<f64, String> {
        let value = self.eval(expr)?;
        value.as_number().map_err(|_| invalid(&t!(label), value))
    }

    fn garg_x(&mut self, expr: &str, label: &str) -> Result<f32, String> {
        let n = self.number(expr, label)? as f32;
        if n.is_finite() {
            Ok(n)
        } else {
            Err(invalid(&t!(label), expr))
        }
    }

    fn wave(&mut self, args: &[&str]) -> Result<(), String> {
        let Some((cob_time, ice)) = args.split_last() else {
            printer::print_wave_status(&self.wave, self.wave.garg_x());
            return Ok(());
        };
        let ice = ice
            .iter()
            .map(|arg| self.integer(arg, "ice_times_should_be_integer"))
            .collect::<Result<Vec<_>, _>>()?;
        let cob_time = self.integer(cob_time, "cob_time_should_be_integer")?;
        self.wave = game::IceAndCobTimes::of_ice_times_and_cob_time(&ice, cob_time)?;
        let dropped = game::IceAndCobTimes::dropped_ice_times(&ice);
        if !dropped.is_empty() {
            printer::print_warning(&t!("ice_times_dropped", dropped = format!("{dropped:?}")));
        }
        Ok(())
    }

    fn tails(&mut self, args: &[&str]) -> Result<Vec<Option<i32>>, String> {
        match (self.scene.is_roof(), args) {
            (false, []) => Ok(vec![None]),
            (true, []) => Err(t!("need_cob_col").to_string()),
            (true, [arg]) => match self.integer(arg, "cob_col_should_be_integer")? {
                0 => Ok((1..=8).map(Some).collect()),
                col @ 1..=8 => Ok(vec![Some(col)]),
                col => Err(invalid(&t!("cob_col_should_be_in_range"), col)),
            },
            _ => Err("too many arguments".into()),
        }
    }

    fn hit(&mut self, args: &[&str], mode: game::Landing) -> Result<(), String> {
        let (tail, delay) = args
            .split_at_checked(usize::from(self.scene.is_roof()))
            .ok_or_else(|| t!("need_cob_col").to_string())?;
        let tails = self.tails(tail)?;
        let range = match delay {
            [] => self.wave.garg_x(),
            [arg] => {
                let delay = self.integer(arg, "delay_time_should_be_integer")?;
                let delayed = self.wave.delayed(delay)?;
                let range = delayed.garg_x();
                printer::print_delay_status(&delayed, range);
                range
            }
            _ => return Err("too many arguments".into()),
        };
        let lines = tails
            .into_iter()
            .map(|tail| printer::format_landing_x(&self.scene, mode, range, tail))
            .collect::<Vec<_>>();
        printer::print_cob_col_lines(&lines);
        Ok(())
    }

    fn hit_row(&mut self, expr: &str) -> Result<i32, String> {
        let row = self.integer(expr, "hit_row_should_be_integer")?;
        let valid = self.scene.all_rows();
        if !valid.contains(&row) {
            return Err(invalid(
                &t!("hit_row_out_of_range", range = format!("{valid:?}")),
                row,
            ));
        }
        Ok(row)
    }

    // Every downstream query, including a max search, works in whole pixels.
    fn hit_pixel(&mut self, expr: &str) -> Result<i32, String> {
        let col = self.number(expr, "hit_col_should_be_number")?;
        let pixel = game::hit_pixel(col).ok_or_else(|| {
            invalid(
                &t!("hit_col_should_be_in_range", max = game::MAX_HIT_COL),
                col,
            )
        })?;
        if (col * game::COL_WIDTH as f64 - pixel as f64).abs() > 0.01 {
            printer::print_warning(&t!(
                "hit_col_times_eighty_not_integer",
                col = col,
                corrected = game::pixel_to_col(pixel)
            ));
        }
        Ok(pixel)
    }

    fn target(&mut self, args: &[&str], valid: &[i32]) -> Result<Target, String> {
        let Some((rows, range)) = args.split_first() else {
            return Err(t!("need_garg_rows_x_range").to_string());
        };
        let mut selected = Vec::new();
        for arg in rows.split([',', '，']) {
            let row = self.integer(arg, "garg_rows_should_be_integer")?;
            if valid.contains(&row) && !selected.contains(&row) {
                selected.push(row);
            }
        }
        if selected.is_empty() {
            return Err(invalid(
                &t!("garg_rows_all_out_of_range", range = format!("{valid:?}")),
                rows,
            ));
        }
        let x = match range {
            [] => None,
            [pair] => {
                let (low, high) = pair
                    .split_once([',', '，'])
                    .ok_or_else(|| t!("need_max_garg_x").to_string())?;
                let min = self.garg_x(low, "min_garg_x_should_be_number")?;
                let max = self.garg_x(high, "max_garg_x_should_be_number")?;
                if min > max {
                    return Err(invalid(
                        &t!("min_garg_x_should_be_smaller_than_max_garg_x"),
                        pair,
                    ));
                }
                check_garg_x(min, max, game::MIN_GARG_X)?;
                Some((min, max)).filter(|x| *x != self.wave.garg_x())
            }
            _ => return Err("too many arguments".into()),
        };
        Ok(Target { rows: selected, x })
    }

    fn batch(&self, rows: &[i32], x: Option<(f32, f32)>) -> Result<game::ImpBatch, String> {
        let (min, max) = x.unwrap_or_else(|| self.wave.garg_x());
        if max <= game::GARG_THROW_IMP_THRES {
            return Err(t!("garg_x_range_cancelled").to_string());
        }
        let batch = game::ImpBatch::of_wave(&self.scene, rows, min, max, &self.wave)
            .ok_or_else(|| t!("garg_no_rethrow").to_string())?;
        if min <= game::GARG_THROW_IMP_THRES {
            printer::print_warning(&t!("garg_x_range_clipped", max = max));
        }
        Ok(batch)
    }

    fn delay(&mut self, args: &[&str], mode: Option<game::DelayMode>) -> Result<(), String> {
        // One set of shots per tail. On the roof, each tail can have a different default mode.
        let mut variants = Vec::new();
        let mut x = None;
        if let Some(at) = args.iter().position(|&arg| arg == ">") {
            if mode.is_some() {
                return Err("bad input format".into());
            }
            let (shot, target) = args.split_at(at);
            let [row, col, tail @ ..] = shot else {
                return Err(match (self.scene.is_roof(), shot.is_empty()) {
                    (true, true) => t!("need_hit_row_hit_col_cob_col"),
                    (true, false) => t!("need_hit_col_cob_col"),
                    (false, true) => t!("need_hit_row_hit_col"),
                    (false, false) => t!("need_hit_col"),
                }
                .to_string());
            };
            let row = self.hit_row(row)?;
            let pixel = self.hit_pixel(col)?;
            let tails = self.tails(tail)?;
            let target = self.target(&target[1..], &self.scene.garg_rows_for_cob(row))?;
            x = target.x;
            for cob_col in tails {
                let cob = game::Cob {
                    row,
                    pixel,
                    cob_col,
                };
                variants.push(vec![(cob, target.rows.clone())]);
            }
        } else {
            let Some((col, tail)) = args.split_first() else {
                return Err(if self.scene.is_roof() {
                    t!("need_hit_col_cob_col")
                } else {
                    t!("need_hit_col")
                }
                .to_string());
            };
            let pixel = self.hit_pixel(col)?;
            for cob_col in self.tails(tail)? {
                let mode = mode.unwrap_or_else(|| self.scene.default_delay_mode(pixel, cob_col));
                let shots = self
                    .scene
                    .hit_row_and_garg_rows_of_delay_mode(&mode)
                    .into_iter()
                    .map(|(row, rows)| {
                        (
                            game::Cob {
                                row,
                                pixel,
                                cob_col,
                            },
                            rows,
                        )
                    })
                    .collect();
                variants.push(shots);
            }
        }

        // All variants have the same throw times, so one batch covers their rows.
        let all_rows = variants
            .iter()
            .flatten()
            .flat_map(|(_, rows)| rows.iter().copied())
            .collect::<Vec<_>>();
        let batch = self.batch(&all_rows, x)?;
        let mut lines = Vec::with_capacity(variants.len());
        for shots in variants {
            let mut display_rows = Vec::new();
            let mut explosions = Vec::with_capacity(shots.len());
            for (cob, rows) in &shots {
                explosions.push((game::Explode::of_cob(cob, &self.scene), rows.as_slice()));
                for &row in rows {
                    if !display_rows.contains(&row) {
                        display_rows.push(row);
                    }
                }
            }
            let (eat, intercept) = game::judge(&batch, &explosions);
            lines.push(printer::format_delay_result(
                &shots,
                &display_rows,
                &eat,
                &intercept,
                x,
            ));
        }
        printer::print_cob_col_lines(&lines);
        Ok(())
    }

    fn doom(&mut self, args: &[&str]) -> Result<(), String> {
        let [row, col, rest @ ..] = args else {
            return Err(if args.is_empty() {
                t!("need_doom_row_doom_col")
            } else {
                t!("need_doom_col")
            }
            .to_string());
        };
        let row = self.integer(row, "doom_row_should_be_integer")?;
        let valid = self.scene.all_rows();
        if !valid.contains(&row) {
            return Err(invalid(
                &t!("doom_row_out_of_range", range = format!("{valid:?}")),
                row,
            ));
        }
        let col = self.integer(col, "doom_col_should_be_integer")?;
        if !(1..=9).contains(&col) {
            return Err(invalid(&t!("doom_col_should_be_in_range"), col));
        }
        let valid = self.scene.garg_rows_for_doom(row);
        let Target { rows, x } = match rest {
            [] => Target {
                rows: valid,
                x: None,
            },
            [">", args @ ..] => self.target(args, &valid)?,
            _ => return Err("bad input format".into()),
        };
        let batch = self.batch(&rows, x)?;
        let explode = game::Explode::of_doom(&game::Doom { row, col }, &self.scene);
        let (mut eat, mut intercept) = game::judge(&batch, &[(explode, &rows)]);
        eat.shift_to_plant_intercept();
        intercept.shift_to_plant_intercept();
        printer::print_doom_result(row, col, &rows, &eat, &intercept, x);
        Ok(())
    }

    fn max_delay(&mut self, args: &[&str]) -> Result<(), String> {
        let at = args
            .iter()
            .position(|&arg| arg == ">")
            .unwrap_or(args.len());
        let (shot, target) = args.split_at(at);
        let [row, range, tail @ ..] = shot else {
            return Err(match (self.scene.is_roof(), shot.is_empty()) {
                (true, true) => t!("need_hit_row_hit_col_range_cob_col"),
                (true, false) => t!("need_hit_col_range_cob_col"),
                (false, true) => t!("need_hit_row_hit_col_range"),
                (false, false) => t!("need_hit_col_range"),
            }
            .to_string());
        };
        let row = self.hit_row(row)?;
        let (lo, hi) = range
            .split_once([',', '，'])
            .ok_or_else(|| t!("need_max_hit_col").to_string())?;
        let (lo, hi) = (self.hit_pixel(lo)?, self.hit_pixel(hi)?);
        if lo > hi {
            return Err(invalid(
                &t!("min_col_should_be_smaller_than_max_col"),
                range,
            ));
        }
        let tails = self.tails(tail)?;
        let [">", target @ ..] = target else {
            return Err(t!("need_garg_rows_x_range").to_string());
        };
        let Target { rows, x } = self.target(target, &self.scene.garg_rows_for_cob(row))?;
        let batch = self.batch(&rows, x)?;
        let eat = batch.eat();
        let mut lines = Vec::with_capacity(tails.len());
        for cob_col in tails {
            let mut best_tick = None;
            let mut best_pixels = Vec::new();
            let mut intercept = game::Intercept::Empty;
            for pixel in lo..=hi {
                let cob = game::Cob {
                    row,
                    pixel,
                    cob_col,
                };
                let candidate = batch.intercept(&game::Explode::of_cob(&cob, &self.scene), &rows);
                let Some(tick) =
                    game::safe_ticks(&eat, &candidate).and_then(|safe| safe.last_tick())
                else {
                    continue;
                };
                if best_tick.is_none_or(|best| tick > best) {
                    best_tick = Some(tick);
                    best_pixels.clear();
                    intercept = candidate;
                }
                if best_tick == Some(tick) {
                    best_pixels.push(pixel);
                }
            }
            let best = best_tick.map(|_| (best_pixels.as_slice(), &eat, &intercept));
            lines.push(printer::format_max_result(
                row,
                (lo, hi),
                cob_col,
                &rows,
                best,
                x,
            ));
        }
        printer::print_cob_col_lines(&lines);
        Ok(())
    }

    fn imp(&mut self, args: &[&str]) -> Result<(), String> {
        match args {
            [] => return Err(t!("need_garg_x_or_imp_x").to_string()),
            ["garg"] => return Err(t!("need_imp_x_range").to_string()),
            ["garg", range] => {
                let roof = self.scene.is_roof();
                let (min, max) = constants::imp_x_bounds(roof);
                let (label, bounds) = if let Some((a, b)) = range.split_once([',', '，']) {
                    let a = self.integer(a, "imp_x_should_be_integer")?;
                    let b = self.integer(b, "imp_x_should_be_integer")?;
                    let (lo, hi) = (a.min(b), a.max(b));
                    (
                        format!("{lo}~{hi}"),
                        constants::union_min_max_garg_pos_of_imp_x_range(
                            lo.max(min),
                            hi.min(max),
                            roof,
                        ),
                    )
                } else {
                    let x = self.integer(range, "imp_x_should_be_integer")?;
                    (
                        x.to_string(),
                        constants::min_max_garg_pos_of_imp_x_by_scene(x, roof),
                    )
                };
                let (lo, hi) = bounds.ok_or_else(|| {
                    invalid(&t!("imp_x_should_be_in_range", min = min, max = max), range)
                })?;
                printer::print_garg_x_for_imp(&label, lo, hi);
            }
            [arg] => {
                let x = self.garg_x(arg, "garg_x_should_be_number")?;
                check_garg_x(x, x, game::GARG_THROW_IMP_THRES)?;
                let lo = game::get_imp_x(x, 0., &self.scene);
                let hi = game::get_imp_x(x, 100., &self.scene);
                printer::print_imp_x_for_garg(x, lo, hi);
            }
            _ => return Err("too many arguments".into()),
        }
        Ok(())
    }
}

fn check_garg_x(min: f32, max: f32, lower_bound: f32) -> Result<(), String> {
    if min <= lower_bound {
        return Err(invalid(
            &t!(
                "min_garg_x_should_be_larger_than_lower_bound",
                bound = lower_bound
            ),
            min,
        ));
    }
    if max > game::MAX_GARG_X {
        return Err(invalid(
            &t!(
                "max_garg_x_should_be_smaller_than_upper_bound",
                bound = game::MAX_GARG_X
            ),
            max,
        ));
    }
    Ok(())
}
