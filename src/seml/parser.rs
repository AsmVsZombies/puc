//! Faithful port of `../seml/src/parser.ts`. Parses a plain SEML document into a
//! [`Config`] (scenario for the emulator reader) plus header-derived [`Params`].
//! Error strings keep the source's Chinese wording, prefixed with the line number.

use std::collections::HashSet;

use crate::game::MAX_HIT_COL;

use super::plant;
use super::string::{chop_prefix, chop_suffix, find_closest_string, parse_decimal, parse_natural};
use super::types::{
    Action, CardPos, CobPos, Config, Fodder, Params, ProtectKind, ProtectPos, Wave,
};
use super::zombie;
use super::SemlType;

pub struct Parsed {
    pub config: Config,
    pub params: Params,
}

type R<T> = Result<T, String>;

const MIN_REFRESH_WAVE_LENGTH: i32 = 601;

/// A known header not used by this test is always an error. Unknown
/// headers can be ignored in lenient mode.
fn field_applies(field: &str, kind: SemlType) -> Option<bool> {
    use SemlType::*;
    Some(match field {
        "protect" => matches!(kind, Pos | Smash | Explode | Pogo | Survive),
        "repeat" | "avzTime" => kind != Reuse,
        "require" | "ban" | "activate" | "dance" | "natural" => kind == Refresh,
        "huge" => matches!(kind, Pos | Refresh | Survive),
        "cobDelay" | "std" => matches!(kind, Pos | Smash | Explode | Refresh | Survive),
        "rawExplode" => kind == Explode,
        "hitThres" => kind == Survive,
        "types" | "rows" | "targetPos" => kind == Pos,
        "ncobs" | "loop" => kind == Reuse,
        _ => return None,
    })
}

fn e(line_num: usize, msg: &str, src: &str) -> String {
    if src.is_empty() {
        t!("seml_line_prefix", line = line_num, msg = msg).to_string()
    } else {
        t!(
            "seml_line_prefix_src",
            line = line_num,
            msg = msg,
            src = src
        )
        .to_string()
    }
}

fn unknown_symbol(line_num: usize, symbol: &str) -> String {
    e(
        line_num,
        &t!("seml_unknown_symbol"),
        &t!("seml_help_hint", symbol = symbol),
    )
}

fn max_rows(scene: &str) -> i32 {
    if scene == "FE" {
        6
    } else {
        5
    }
}

struct Line {
    line_num: usize,
    line: String,
}

/// Parse a full SEML document for test `kind`. When `strict` is false, unrecognized
/// header-style lines (whose first token contains `:`) are silently skipped instead of
/// erroring; known fields that `kind` ignores always error.
pub(crate) fn parse(text: &str, strict: bool, kind: SemlType) -> R<Parsed> {
    let raw: Vec<String> = text
        .split('\n')
        .map(|l| l.trim_end_matches('\r').to_string())
        .collect();
    let lines = expand_lines(&raw)?;

    let mut config = Config::default();
    let mut params = Params::default();
    let mut variables: Vec<(String, f64)> = Vec::new();
    let mut seen = HashSet::new();
    // A header can follow the waves it affects.
    let avz_time = lines.iter().any(|Line { line, .. }| {
        line.starts_with("avzTime:") && arg_value(line).eq_ignore_ascii_case("true")
    });

    parse_scene(&mut config, &lines, kind)?;

    for Line { line_num, line } in &lines {
        let line_num = *line_num;
        if line.is_empty() || line.starts_with("scene:") {
            continue;
        }
        // Variable substitution never changes the first token.
        let symbol = line.split(' ').next().unwrap();
        let line = replace_variables(&variables, line);

        if let Some((field, _)) = symbol.split_once(':') {
            let Some(applies) = field_applies(field, kind) else {
                if strict {
                    return Err(unknown_symbol(line_num, symbol));
                }
                continue;
            };
            if !applies {
                return Err(e(
                    line_num,
                    &t!(
                        "seml_param_not_applicable",
                        field = field,
                        kind = kind.as_str()
                    ),
                    &line,
                ));
            }
            if !seen.insert(field) {
                return Err(e(line_num, &t!("seml_dup_param"), field));
            }
            let value = arg_value(&line);
            let integer = || parse_int_arg(field, line_num, value);
            let boolean = || parse_bool_arg(field, line_num, value);
            let original = config.setting.original_scene.as_deref().unwrap_or_default();
            let zombie_types =
                |other| parse_zombie_type_arg(original, line_num, value, other, field);
            match field {
                "protect" => parse_protect(&mut config, line_num, value)?,
                "repeat" => params.repeat = Some(integer()?),
                "require" => params.require = Some(zombie_types(params.ban.as_deref())?),
                "ban" => params.ban = Some(zombie_types(params.require.as_deref())?),
                "huge" => params.huge = Some(boolean()?),
                "activate" => params.activate = Some(boolean()?),
                "dance" => params.dance = Some(boolean()?),
                "natural" => params.natural = Some(boolean()?),
                "cobDelay" => params.cob_delay = Some(boolean()?),
                "rawExplode" => params.raw_explode = Some(boolean()?),
                "std" => params.show_std = boolean()?,
                "hitThres" => params.hit_thres = Some(integer()?),
                "types" => params.zombies = Some(zombie_types(None)?),
                "rows" => {
                    params.rows = Some(parse_rows_arg(&config.setting.scene, line_num, value)?)
                }
                "targetPos" => params.target_x = Some(integer()?),
                "avzTime" => {
                    boolean()?;
                }
                "ncobs" => params.ncobs = Some(integer()?),
                "loop" => params.r#loop = Some(boolean()?),
                _ => unreachable!(),
            }
        } else if symbol.starts_with('w') {
            if kind == SemlType::Pogo && !config.waves.is_empty() {
                return Err(e(line_num, &t!("seml_pogo_single_wave"), &line));
            }
            parse_wave(&mut config, line_num, &line, avz_time, kind)?;
        } else if let Some(cob_num) = cob_kind(&symbol.to_uppercase()) {
            parse_cob(&mut config, line_num, &line, cob_num)?;
        } else if symbol == "C" || symbol == "C_POS" || symbol == "C_NUM" {
            parse_fodder(&mut config, line_num, &line)?;
        } else if symbol == "G" {
            parse_fixed_card(&mut config, line_num, &line, plant::GARLIC)?;
        } else if symbol == "A" {
            parse_fixed_card(&mut config, line_num, &line, plant::CHERRY_BOMB)?;
        } else if symbol == "J" {
            parse_fixed_card(&mut config, line_num, &line, plant::JALAPENO)?;
        } else if symbol == "a" || symbol == "W" {
            parse_fixed_card(&mut config, line_num, &line, plant::SQUASH)?;
        } else if symbol == "N" {
            parse_fixed_card(&mut config, line_num, &line, plant::DOOMSHROOM)?;
        } else if symbol == "A_NUM" {
            parse_smart_card(&mut config, line_num, &line, plant::CHERRY_BOMB)?;
        } else if symbol == "J_NUM" {
            parse_smart_card(&mut config, line_num, &line, plant::JALAPENO)?;
        } else if symbol == "a_NUM" || symbol == "W_NUM" {
            parse_smart_card(&mut config, line_num, &line, plant::SQUASH)?;
        } else if symbol == "SET" {
            parse_set(&mut variables, line_num, &line)?;
        } else {
            return Err(unknown_symbol(line_num, symbol));
        }
    }

    if avz_time {
        // AvZ time base sits 1 cs later than SEML's (perfect prejudge ice is 1 in
        // AvZ, 0 in SEML). Shift the wave's ice times and the instant cards back by
        // 1 to get SEML time. Fodder (C and its variants) and garlic (G) are left
        // uncorrected.
        for wave in &mut config.waves {
            for ice in &mut wave.ice_times {
                *ice -= 1;
            }
            for action in &mut wave.actions {
                match action {
                    Action::FixedCard { symbol, time, .. }
                        if matches!(symbol.as_str(), "A" | "J" | "a" | "N" | "W") =>
                    {
                        *time -= 1;
                    }
                    Action::SmartCard { symbol, time, .. }
                        if matches!(symbol.as_str(), "A_NUM" | "J_NUM" | "a_NUM" | "W_NUM") =>
                    {
                        *time -= 1;
                    }
                    _ => {}
                }
            }
        }
    }

    // Reuse sorts by launch time and keeps the input order for simultaneous shots.
    if kind != SemlType::Reuse {
        for wave in &mut config.waves {
            wave.actions.sort_by_key(|a| a.time());
        }
    }

    Ok(Parsed { config, params })
}

// --- line preprocessing -----------------------------------------------------

fn expand_lines(raw: &[String]) -> R<Vec<Line>> {
    // Strip comments, collapse whitespace.
    let original: Vec<Line> = raw
        .iter()
        .enumerate()
        .map(|(i, l)| {
            let no_comment = l.split('#').next().unwrap_or("").trim();
            let collapsed = collapse_ws(no_comment);
            Line {
                line_num: i + 1,
                line: collapsed,
            }
        })
        .collect();

    let mut out: Vec<Line> = Vec::new();
    let mut cur = 0;
    while cur < original.len() {
        let Line { line_num, line } = &original[cur];
        let line_num = *line_num;
        let symbol = line.split(' ').next().unwrap_or("");

        if !(symbol.starts_with('w') && symbol.contains('~')) {
            out.push(Line {
                line_num,
                line: line.clone(),
            });
        } else {
            let tilde = symbol.find('~').unwrap();
            let start_wave = parse_natural(&symbol[1..tilde]);
            let end_wave = parse_natural(&symbol[tilde + 1..]);
            let (start_wave, end_wave) = match (start_wave, end_wave) {
                (Some(s @ 1..=99), Some(en @ 1..=99)) => (s, en),
                _ => return Err(e(line_num, &t!("seml_wave_num_positive_int"), symbol)),
            };
            if start_wave > end_wave {
                return Err(e(line_num, &t!("seml_start_wave_gt_end"), symbol));
            }

            let prev_cur = cur;
            while cur + 1 < original.len() && !original[cur + 1].line.starts_with('w') {
                cur += 1;
            }
            for wave_num in start_wave..=end_wave {
                for item in original.iter().take(cur + 1).skip(prev_cur) {
                    out.push(Line {
                        line_num: item.line_num,
                        line: populate_line_with_wave(&item.line, wave_num),
                    });
                }
            }
        }
        cur += 1;
    }
    Ok(out)
}

fn collapse_ws(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut prev_space = false;
    for c in s.chars() {
        if c == ' ' || c == '\t' {
            if !prev_space {
                out.push(' ');
            }
            prev_space = true;
        } else {
            out.push(c);
            prev_space = false;
        }
    }
    out
}

fn populate_line_with_wave(line: &str, wave_num: i32) -> String {
    if line.starts_with('w') {
        let rest: Vec<&str> = line.split(' ').skip(1).collect();
        format!("w{} {}", wave_num, rest.join(" "))
            .trim()
            .to_string()
    } else {
        line.to_string()
    }
}

fn replace_variables(vars: &[(String, f64)], line: &str) -> String {
    if vars.is_empty() {
        return line.to_string();
    }
    let reserved = if line.starts_with("SET") { 2 } else { 1 };
    let toks: Vec<&str> = line.split(' ').collect();
    let head = toks
        .iter()
        .take(reserved)
        .cloned()
        .collect::<Vec<_>>()
        .join(" ");
    let mut tail = toks
        .iter()
        .skip(reserved)
        .cloned()
        .collect::<Vec<_>>()
        .join(" ");
    for (name, val) in vars {
        tail = tail.replace(name, &fmt_num(*val));
    }
    format!("{} {}", head, tail).trim().to_string()
}

fn fmt_num(x: f64) -> String {
    if x.fract() == 0.0 && x.is_finite() {
        format!("{}", x as i64)
    } else {
        format!("{}", x)
    }
}

// --- scene + settings -------------------------------------------------------

fn parse_scene(config: &mut Config, lines: &[Line], kind: SemlType) -> R<()> {
    // Reuse can omit the scene. Simulation still requires original_scene.
    config.setting.scene = "FE".to_string();
    for Line { line_num, line } in lines {
        if !line.starts_with("scene:") {
            continue;
        }
        if config.setting.original_scene.is_some() {
            return Err(e(*line_num, &t!("seml_dup_param"), "scene"));
        }
        let scene = arg_value(line);
        let upper = scene.to_ascii_uppercase();
        let mapped = match upper.as_str() {
            "DE" | "NE" => "NE",
            "PE" | "FE" => "FE",
            "RE" | "ME" if kind == SemlType::Reuse => {
                return Err(e(*line_num, &t!("seml_reuse_no_roof"), scene));
            }
            "RE" | "ME" => "ME",
            _ => {
                return Err(e(
                    *line_num,
                    &t!("seml_unknown_scene"),
                    &t!("seml_supported_scenes", scene = scene),
                ))
            }
        };
        config.setting.scene = mapped.to_string();
        config.setting.original_scene = Some(upper);
    }
    Ok(())
}

fn parse_protect(config: &mut Config, line_num: usize, value: &str) -> R<()> {
    if value.is_empty() {
        return Err(e(line_num, &t!("seml_protect_value_empty"), "protect"));
    }

    let mut protect: Vec<ProtectPos> = Vec::new();
    for pos_token in value.split(' ') {
        let is_normal = pos_token.ends_with('\'');
        let chopped = chop_suffix(pos_token, "'");
        let chars: Vec<char> = chopped.chars().collect();
        if chars.len() != 2 || !chars.iter().all(|c| c.is_ascii_digit()) {
            return Err(e(line_num, &t!("seml_invalid_protect_token"), pos_token));
        }
        let row = parse_natural(&chars[0].to_string());
        let col = parse_natural(&chars[1].to_string());

        let row = match row {
            Some(r) if r >= 1 && r <= max_rows(&config.setting.scene) => r,
            _ => {
                return Err(e(
                    line_num,
                    &t!(
                        "seml_protect_row_range",
                        max = max_rows(&config.setting.scene)
                    ),
                    &chars[0].to_string(),
                ))
            }
        };
        let min_col = if is_normal { 1 } else { 2 };
        let col = match col {
            Some(c) if c >= min_col && c <= 9 => c,
            _ => {
                return Err(e(
                    line_num,
                    &t!(
                        "seml_col_range",
                        who = if is_normal {
                            t!("seml_normal_plant")
                        } else {
                            t!("seml_cob")
                        },
                        min = min_col
                    ),
                    &chars[1].to_string(),
                ))
            }
        };

        let kind = if is_normal {
            ProtectKind::Normal
        } else {
            ProtectKind::Cob
        };
        let pos = ProtectPos { kind, row, col };
        if protect.iter().any(|prev| prev.overlaps(&pos)) {
            return Err(e(line_num, &t!("seml_protect_overlap"), pos_token));
        }
        protect.push(pos);
    }
    config.setting.protect = Some(protect);
    Ok(())
}

// --- argument headers -------------------------------------------------------

fn arg_value(line: &str) -> &str {
    line.split_once(':').map_or("", |(_, value)| value.trim())
}

fn parse_int_arg(name: &str, line_num: usize, value: &str) -> R<i32> {
    parse_natural(value)
        .filter(|&v| v > 0)
        .ok_or_else(|| e(line_num, &t!("seml_value_positive_int", name = name), value))
}

fn parse_bool_arg(name: &str, line_num: usize, value: &str) -> R<bool> {
    value
        .to_ascii_lowercase()
        .parse()
        .map_err(|_| e(line_num, &t!("seml_value_bool", name = name), value))
}

fn parse_zombie_type_arg(
    original_scene: &str,
    line_num: usize,
    abbrs: &str,
    prev_types: Option<&[i32]>,
    field: &str,
) -> R<Vec<i32>> {
    let position_test = field == "types";
    let allowed = |ty: i32| {
        if position_test {
            matches!(ty, zombie::IMP | zombie::BACKUP_DANCER) || zombie::ALL_TYPES.contains(&ty)
        } else {
            zombie::ACCEPTABLE.contains(&ty)
        }
    };
    let contain_chinese = !abbrs
        .chars()
        .all(|c| c.is_ascii_alphabetic() || c.is_whitespace());
    let prev = prev_types.unwrap_or_default();
    let mut types: Vec<i32> = Vec::new();

    let tokens: Vec<String> = if contain_chinese {
        abbrs.chars().map(|c| c.to_string()).collect()
    } else {
        abbrs.split(' ').map(|s| s.to_string()).collect()
    };

    for abbr in tokens {
        let lower = abbr.to_lowercase();
        let zombie_type = if contain_chinese {
            match zombie::cn_lookup(&abbr) {
                Some(z) => z,
                None => {
                    let keys: Vec<_> = zombie::CN_ABBR
                        .iter()
                        .filter(|(_, ty)| allowed(*ty))
                        .map(|(k, _)| *k)
                        .collect();
                    return Err(e(
                        line_num,
                        &t!("seml_unknown_zombie"),
                        &t!("seml_supported_zombies", abbr = abbr, keys = keys.join(",")),
                    ));
                }
            }
        } else {
            match zombie::en_lookup(&lower) {
                Some(z) => z,
                None => {
                    let keys: Vec<_> = zombie::EN_ABBR
                        .iter()
                        .filter(|(_, ty)| allowed(*ty))
                        .map(|(k, _)| *k)
                        .collect();
                    let mut src = abbr.clone();
                    if let Some(closest) = find_closest_string(&lower, &keys) {
                        src = t!("seml_did_you_mean", abbr = abbr, closest = closest).to_string();
                    }
                    return Err(e(line_num, &t!("seml_unknown_zombie"), &src));
                }
            }
        };

        if !allowed(zombie_type) {
            let message = if position_test {
                t!("seml_invalid_initial_spawn")
            } else {
                t!("seml_cannot_specify_zombie")
            };
            return Err(e(line_num, &message, &abbr));
        }
        if types.contains(&zombie_type) || prev.contains(&zombie_type) {
            return Err(e(line_num, &t!("seml_dup_zombie"), &abbr));
        }
        if zombie::banned(original_scene).contains(&zombie_type) {
            return Err(e(
                line_num,
                &t!("seml_scene_cannot_zombie", scene = original_scene),
                &abbr,
            ));
        }
        types.push(zombie_type);
    }

    if types.contains(&zombie::IMP)
        && !types.contains(&zombie::GARGANTUAR)
        && !types.contains(&zombie::GIGA_GARGANTUAR)
    {
        return Err(e(line_num, &t!("seml_imp_needs_garg"), abbrs));
    }
    if types.contains(&zombie::BACKUP_DANCER) && !types.contains(&zombie::DANCING) {
        return Err(e(line_num, &t!("seml_backup_needs_dancer"), abbrs));
    }
    Ok(types)
}

/// `rows:125` keeps only the zombies spawned in rows 1, 2 and 5.
fn parse_rows_arg(scene: &str, line_num: usize, value: &str) -> R<Vec<i32>> {
    if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
        return Err(e(line_num, &t!("seml_rows_digits"), value));
    }
    let max = max_rows(scene);
    let mut rows: Vec<i32> = Vec::new();
    for c in value.chars() {
        let row = c as i32 - '0' as i32;
        if row < 1 || row > max {
            return Err(e(
                line_num,
                &t!("seml_row_range", max = max),
                &c.to_string(),
            ));
        }
        if rows.contains(&row) {
            return Err(e(line_num, &t!("seml_dup_row"), &c.to_string()));
        }
        rows.push(row);
    }
    Ok(rows)
}

// --- waves ------------------------------------------------------------------

fn parse_wave(
    config: &mut Config,
    line_num: usize,
    line: &str,
    avz_time: bool,
    kind: SemlType,
) -> R<()> {
    let tokens: Vec<&str> = line.split(' ').collect();
    if tokens.len() < 2 {
        return Err(e(line_num, &t!("seml_need_wave_length"), line));
    }
    let wave_num_token = tokens[0];
    let ice_time_tokens = &tokens[1..tokens.len() - 1];
    let wave_range_token = tokens[tokens.len() - 1];

    let next = config.waves.last().map_or(1, |w| w.wave_num + 1);
    let wave_num = if wave_num_token == "w" {
        Some(next)
    } else {
        parse_natural(chop_prefix(wave_num_token, "w"))
    }
    .filter(|n| (1..=99).contains(n))
    .ok_or_else(|| e(line_num, &t!("seml_wave_num_positive_int"), wave_num_token))?;
    // Refresh tests each wave independently, allowing gaps and repeats.
    if kind != SemlType::Refresh {
        if wave_num < next {
            return Err(e(line_num, &t!("seml_dup_wave_num"), wave_num_token));
        }
        if wave_num > next {
            return Err(e(
                line_num,
                &t!("seml_need_set_wave_n", n = next),
                wave_num_token,
            ));
        }
    }

    // Under avzTime every ice time is shifted back by 1 (perfect prejudge is 1, not
    // 0), so 0 would underflow; require a positive value up front.
    let min_ice = if avz_time { 1 } else { 0 };
    let mut ice_times: Vec<i32> = Vec::new();
    for t in ice_time_tokens {
        match parse_natural(t) {
            Some(v) if v >= min_ice => ice_times.push(v),
            _ if avz_time => return Err(e(line_num, &t!("seml_avztime_ice_positive"), t)),
            _ => return Err(e(line_num, &t!("seml_ice_nonneg"), t)),
        }
    }

    let (start_tick, wave_length) = parse_wave_range(line_num, wave_range_token)?;
    if kind == SemlType::Refresh && wave_length < MIN_REFRESH_WAVE_LENGTH {
        return Err(e(
            line_num,
            &t!("seml_refresh_wave_too_short", min = MIN_REFRESH_WAVE_LENGTH),
            wave_range_token,
        ));
    }

    if let Some(last_ice) = ice_times.last() {
        if wave_length < *last_ice {
            return Err(e(line_num, &t!("seml_wave_len_ge_last_ice"), line));
        }
    }

    config.waves.push(Wave {
        wave_num,
        ice_times,
        wave_length,
        start_tick,
        actions: Vec::new(),
    });
    Ok(())
}

fn parse_wave_range(line_num: usize, token: &str) -> R<(Option<i32>, i32)> {
    let (start_token, length_token) = match token.split_once('~') {
        Some((s, l)) => (Some(s), l),
        None => (None, token),
    };
    let wave_length = match parse_natural(length_token) {
        Some(v) if v > 0 => v,
        _ => return Err(e(line_num, &t!("seml_wave_len_positive"), token)),
    };
    let start_tick = match start_token {
        Some(s) => match parse_natural(s) {
            Some(v) if v <= wave_length => Some(v),
            _ => return Err(e(line_num, &t!("seml_start_le_wavelen"), s)),
        },
        None => None,
    };
    Ok((start_tick, wave_length))
}

// --- time helpers -----------------------------------------------------------

fn parse_time(line_num: usize, token: &str, prev_time: Option<i32>) -> R<i32> {
    let is_delay = token.starts_with('+');
    let chopped = chop_prefix(token, "+");
    let time = match parse_natural(chopped) {
        Some(v) if v >= 0 => v,
        _ => return Err(e(line_num, &t!("seml_time_nonneg"), chopped)),
    };
    if !is_delay {
        Ok(time)
    } else {
        match prev_time {
            Some(p) => p
                .checked_add(time)
                .ok_or_else(|| e(line_num, &t!("seml_time_overflow"), token)),
            None => Err(e(line_num, &t!("seml_no_delay_base"), token)),
        }
    }
}

/// Parses `time`, `time~shovel`, or `time+shovel` (shovel may itself be relative).
fn parse_card_time_and_shovel(
    line_num: usize,
    token: &str,
    prev_action_time: Option<i32>,
) -> R<(i32, Option<i32>)> {
    let plus = token.rfind('+').map(|i| i as isize).unwrap_or(-1);
    let tilde = token.rfind('~').map(|i| i as isize).unwrap_or(-1);
    let delim = plus.max(tilde);

    let (card_token, shovel_token) = if delim <= 0 {
        (token, None)
    } else {
        let d = delim as usize;
        (&token[..d], Some(chop_prefix(&token[d..], "~").to_string()))
    };

    let card_time = parse_time(line_num, card_token, prev_action_time)?;
    match shovel_token {
        None => Ok((card_time, None)),
        Some(st) => {
            let shovel_time = parse_time(line_num, &st, Some(card_time))?;
            if shovel_time < card_time {
                return Err(e(line_num, &t!("seml_shovel_before_card"), &st));
            }
            Ok((card_time, Some(shovel_time)))
        }
    }
}

/// Every action takes a time, row(s) and column. Only smart fodder
/// accepts parameters after the column.
fn action_args(line_num: usize, line: &str) -> R<([&str; 4], &str)> {
    let mut fields = line.splitn(5, ' ');
    let symbol = fields.next().unwrap();
    let (Some(time), Some(rows), Some(col)) = (fields.next(), fields.next(), fields.next()) else {
        let message = if cob_kind(&symbol.to_ascii_uppercase()).is_some() {
            t!("seml_need_cob_args")
        } else {
            t!("seml_need_card_args")
        };
        return Err(e(line_num, &message, line));
    };
    let tail = fields.next().unwrap_or_default();
    if !tail.is_empty() && !matches!(symbol, "C_POS" | "C_NUM") {
        return Err(e(line_num, &t!("seml_remove_extra_args"), tail));
    }
    Ok(([symbol, time, rows, col], tail))
}

// --- cob --------------------------------------------------------------------

/// Returns the cob count (1 or 2) if `up` (uppercased symbol) is a cob symbol.
fn cob_kind(up: &str) -> Option<i32> {
    let c: Vec<char> = up.chars().collect();
    if !c.is_empty()
        && matches!(c[0], 'B' | 'P' | 'D')
        && (c.len() == 1 || (c.len() == 2 && c[1].is_ascii_digit()))
    {
        return Some(1);
    }
    if c.len() >= 2
        && matches!((c[0], c[1]), ('B', 'B') | ('P', 'P') | ('D', 'D'))
        && (c.len() == 2 || (c.len() == 3 && c[2].is_ascii_digit()))
    {
        return Some(2);
    }
    None
}

fn parse_cob(config: &mut Config, line_num: usize, line: &str, cob_num: i32) -> R<()> {
    let scene = config.setting.scene.as_str();
    let wave = current_wave(&mut config.waves, line_num, line)?;
    let prev_time = wave.actions.last().map(Action::time);

    let ([symbol, time_token, rows_token, col_token], _) = action_args(line_num, line)?;

    let mut cob_col: Option<i32> = None;
    if symbol
        .chars()
        .last()
        .map(|c| c.is_ascii_digit())
        .unwrap_or(false)
    {
        if scene != "ME" {
            return Err(e(line_num, &t!("seml_cob_tail_roof_only"), symbol));
        }
        let last = symbol.chars().last().unwrap().to_string();
        match parse_natural(&last) {
            Some(v) if (1..=8).contains(&v) => cob_col = Some(v),
            _ => return Err(e(line_num, &t!("seml_cob_tail_range"), &last)),
        }
    } else if scene == "ME" {
        return Err(e(line_num, &t!("seml_roof_need_col"), symbol));
    }

    let time = parse_time(line_num, time_token, prev_time)?;
    let rows = parse_cob_rows(line_num, rows_token, cob_num, scene)?;
    let col = match parse_decimal(col_token) {
        Some(v) if (0.0..=MAX_HIT_COL).contains(&v) => v,
        _ => {
            return Err(e(
                line_num,
                &t!("seml_landing_col_range", max = MAX_HIT_COL),
                col_token,
            ))
        }
    };

    let positions: Vec<CobPos> = rows.iter().map(|&row| CobPos { row, col }).collect();
    let symbol = symbol.to_string();
    wave.actions.push(Action::Cob {
        symbol,
        time,
        positions,
        cob_col,
    });
    Ok(())
}

fn parse_cob_rows(line_num: usize, token: &str, cob_num: i32, scene: &str) -> R<Vec<i32>> {
    let chars: Vec<char> = token.chars().collect();
    if chars.len() != cob_num as usize {
        return Err(e(
            line_num,
            &t!("seml_need_n_landing_rows", n = cob_num),
            token,
        ));
    }
    let mut rows: Vec<i32> = Vec::new();
    for c in chars {
        match parse_natural(&c.to_string()) {
            Some(r) if r >= 1 && r <= max_rows(scene) => rows.push(r),
            _ => {
                return Err(e(
                    line_num,
                    &t!("seml_landing_row_range", max = max_rows(scene)),
                    &c.to_string(),
                ))
            }
        }
    }
    rows.sort_unstable();
    Ok(rows)
}

// --- fodder -----------------------------------------------------------------

fn parse_fodder(config: &mut Config, line_num: usize, line: &str) -> R<()> {
    let scene = config.setting.scene.as_str();
    let wave = current_wave(&mut config.waves, line_num, line)?;
    let prev_time = wave.actions.last().map(Action::time);

    let ([symbol, time_token, rows_token, col_token], params) = action_args(line_num, line)?;

    let (time, shovel_time) = parse_card_time_and_shovel(line_num, time_token, prev_time)?;
    let mut rows = parse_fodder_rows(line_num, rows_token, scene)?;
    let col = parse_card_col(line_num, col_token)?;

    // Fixed fodder follows its row, including backups in written order.
    // For smart fodder only positions are sorted; types stay in priority order.
    if symbol == "C" {
        rows.sort_by_key(|&(row, _)| row);
    }
    let (mut positions, fodders): (Vec<_>, Vec<_>) = rows
        .into_iter()
        .map(|(row, card)| (CardPos { row, col }, card))
        .unzip();
    if symbol == "C" {
        if shovel_time.is_none() && positions.windows(2).any(|p| p[0].row == p[1].row) {
            return Err(e(
                line_num,
                &t!("seml_repeated_row_need_shovel"),
                rows_token,
            ));
        }
        wave.actions.push(Action::FixedFodder {
            symbol: symbol.to_string(),
            time,
            shovel_time,
            fodders,
            positions,
        });
    } else {
        sort_smart_positions(line_num, rows_token, &mut positions)?;
        let (choose, waves) = parse_fodder_args(
            line_num,
            params,
            positions.len() as i32,
            shovel_time.is_some(),
            wave.wave_num,
        )?;
        wave.actions.push(Action::SmartFodder {
            symbol: symbol.to_string(),
            time,
            shovel_time,
            fodders,
            positions,
            choose,
            waves,
        });
    }
    Ok(())
}

fn parse_fodder_rows(line_num: usize, token: &str, scene: &str) -> R<Vec<(i32, Fodder)>> {
    let mut chars = token.chars().peekable();
    let mut rows = Vec::new();
    while let Some(c) = chars.next() {
        let row = parse_card_row(line_num, &c.to_string(), scene)?;
        let card = match chars.next_if(|&c| matches!(c, '\'' | '"')) {
            Some('\'') => Fodder::Puff,
            Some(_) => Fodder::Pot,
            None => Fodder::Normal,
        };
        rows.push((row, card));
    }
    Ok(rows)
}

fn parse_card_col(line_num: usize, token: &str) -> R<i32> {
    match parse_natural(token) {
        Some(c) if (1..=9).contains(&c) => Ok(c),
        _ => Err(e(line_num, &t!("seml_card_col_range"), token)),
    }
}

fn parse_card_row(line_num: usize, token: &str, scene: &str) -> R<i32> {
    match parse_natural(token) {
        Some(r) if r >= 1 && r <= max_rows(scene) => Ok(r),
        _ => Err(e(
            line_num,
            &t!("seml_card_row_range", max = max_rows(scene)),
            token,
        )),
    }
}

fn parse_fodder_args(
    line_num: usize,
    params: &str,
    card_num: i32,
    has_shovel_time: bool,
    curr_wave_num: i32,
) -> R<(i32, Vec<i32>)> {
    let mut choose: Option<i32> = None;
    let mut waves: Option<Vec<i32>> = None;
    let mut seen: HashSet<&str> = HashSet::new();

    for token in params.split_ascii_whitespace() {
        let (key, value) = match token.split_once(':') {
            Some(kv) => kv,
            None => return Err(e(line_num, &t!("seml_param_format"), token)),
        };
        if key.is_empty() {
            return Err(e(line_num, &t!("seml_param_empty"), token));
        }
        if value.is_empty() {
            return Err(e(line_num, &t!("seml_value_empty"), token));
        }
        if !seen.insert(key) {
            return Err(e(line_num, &t!("seml_dup_param"), key));
        }

        if key == "choose" {
            let n = parse_int_arg(key, line_num, value)?;
            if n > card_num && !has_shovel_time {
                return Err(e(
                    line_num,
                    &t!("seml_choose_exceeds_rows", n = card_num),
                    value,
                ));
            }
            choose = Some(n);
        } else if key == "waves" {
            let mut ws: Vec<i32> = Vec::new();
            for wt in value.split(',') {
                match parse_natural(wt) {
                    Some(n) if n >= 1 && n <= curr_wave_num => {
                        if ws.contains(&n) {
                            return Err(e(line_num, &t!("seml_dup_waves"), &n.to_string()));
                        }
                        ws.push(n);
                    }
                    _ => {
                        return Err(e(
                            line_num,
                            &t!("seml_waves_range", max = curr_wave_num),
                            value,
                        ))
                    }
                }
            }
            waves = Some(ws);
        } else {
            return Err(e(
                line_num,
                &t!("seml_unknown_param"),
                &t!("seml_supported_params", key = key),
            ));
        }
    }

    Ok((choose.unwrap_or(card_num), waves.unwrap_or_default()))
}

// --- cards ------------------------------------------------------------------

fn parse_fixed_card(config: &mut Config, line_num: usize, line: &str, plant_type: i32) -> R<()> {
    let scene = config.setting.scene.as_str();
    let wave = current_wave(&mut config.waves, line_num, line)?;
    let prev_time = wave.actions.last().map(Action::time);

    let ([symbol, time_token, row_token, col_token], _) = action_args(line_num, line)?;

    let (time, shovel_time) = if symbol == "G" {
        parse_card_time_and_shovel(line_num, time_token, prev_time)?
    } else {
        (parse_time(line_num, time_token, prev_time)?, None)
    };

    let row = parse_card_row(line_num, row_token, scene)?;
    let col = parse_card_col(line_num, col_token)?;
    let symbol = symbol.to_string();

    wave.actions.push(Action::FixedCard {
        symbol,
        time,
        shovel_time,
        plant_type,
        position: CardPos { row, col },
    });
    Ok(())
}

fn parse_smart_card(config: &mut Config, line_num: usize, line: &str, plant_type: i32) -> R<()> {
    let scene = config.setting.scene.as_str();
    let wave = current_wave(&mut config.waves, line_num, line)?;
    let prev_time = wave.actions.last().map(Action::time);

    let ([symbol, time_token, rows_token, col_token], _) = action_args(line_num, line)?;

    let time = parse_time(line_num, time_token, prev_time)?;
    let col = parse_card_col(line_num, col_token)?;
    let mut positions = Vec::new();
    for c in rows_token.chars() {
        let row = parse_card_row(line_num, &c.to_string(), scene)?;
        positions.push(CardPos { row, col });
    }
    sort_smart_positions(line_num, rows_token, &mut positions)?;
    wave.actions.push(Action::SmartCard {
        symbol: symbol.to_string(),
        time,
        plant_type,
        positions,
    });
    Ok(())
}

fn sort_smart_positions(line_num: usize, token: &str, positions: &mut [CardPos]) -> R<()> {
    if positions.len() < 2 {
        return Err(e(line_num, &t!("seml_need_2_card_rows"), token));
    }
    positions.sort_unstable_by_key(|p| p.row);
    if let Some(pair) = positions.windows(2).find(|p| p[0].row == p[1].row) {
        return Err(e(
            line_num,
            &t!("seml_dup_card_row"),
            &pair[0].row.to_string(),
        ));
    }
    Ok(())
}

// --- SET --------------------------------------------------------------------

fn parse_set(variables: &mut Vec<(String, f64)>, line_num: usize, line: &str) -> R<()> {
    let tokens: Vec<&str> = line.split(' ').collect();
    let var_name = match tokens.get(1) {
        Some(v) => *v,
        None => return Err(e(line_num, &t!("seml_need_var_expr"), line)),
    };
    let expr = tokens.get(2..).map(|s| s.join(" ")).unwrap_or_default();

    if var_name.is_empty() {
        return Err(e(line_num, &t!("seml_var_name_empty"), line));
    }
    if !var_name.is_empty() && var_name.bytes().all(|b| b.is_ascii_digit()) {
        return Err(e(line_num, &t!("seml_var_name_not_numeric"), var_name));
    }
    if expr.is_empty() {
        return Err(e(line_num, &t!("seml_expr_empty"), line));
    }
    if !expr
        .bytes()
        .all(|b| matches!(b, b'0'..=b'9' | b'+' | b'-' | b'*' | b'/' | b'(' | b')'))
    {
        return Err(e(line_num, &t!("seml_expr_chars"), &expr));
    }
    // The grammar above forbids '.', so every literal is an integer; +/-/* match
    // JS exactly. (Division-with-remainder would differ — evalexpr does integer
    // division — but no SEML uses it.)
    let val = match evalexpr::eval(&expr).ok().and_then(|v| v.as_number().ok()) {
        Some(v) if v.is_finite() => v,
        _ => return Err(e(line_num, &t!("seml_expr_invalid"), &expr)),
    };

    if let Some(entry) = variables.iter_mut().find(|(n, _)| n == var_name) {
        entry.1 = val;
    } else {
        variables.push((var_name.to_string(), val));
    }
    Ok(())
}

// --- #! directive -----------------------------------------------------------

/// Reads the `#! <type>` directive. It is an ordinary comment to the parser, but
/// may only appear on the first line so a misplaced one is not silently ignored.
pub(crate) fn parse_directive(text: &str) -> R<Option<SemlType>> {
    let mut directive = None;
    for (i, raw) in text.split('\n').enumerate() {
        let line = raw.trim();
        if !line.starts_with("#!") {
            continue;
        }
        if i != 0 {
            return Err(e(i + 1, &t!("seml_directive_not_first"), line));
        }
        let value = line[2..].split('#').next().unwrap_or("").trim();
        if value.is_empty() {
            return Err(e(1, &t!("seml_directive_empty"), line));
        }
        directive = Some(SemlType::from_alias(value).ok_or_else(|| {
            e(
                1,
                &t!("seml_unknown_type"),
                &t!(
                    "seml_supported_types",
                    value = value,
                    types = SemlType::ALIASES.join(", ")
                ),
            )
        })?);
    }
    Ok(directive)
}

// --- helpers ----------------------------------------------------------------

fn current_wave<'a>(waves: &'a mut [Wave], line_num: usize, line: &str) -> R<&'a mut Wave> {
    waves
        .last_mut()
        .ok_or_else(|| e(line_num, &t!("seml_set_wave_first"), line))
}
