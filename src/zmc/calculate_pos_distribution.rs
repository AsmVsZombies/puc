use super::common::*;
use rayon::prelude::*;

#[derive(Clone, Copy)]
struct IceSegment {
    chill_time_max: i64,
    norm_time_after: i64,
    freeze_span: i64,
}

struct TimePlan {
    initial_norm_time: i64,
    segments: Vec<IceSegment>,
}

// 输入按升序排列的冰时机，按“初始原速 + 每次冰后减速段与原速段”构建时间分段。
fn calc_time(data: &ZombieData, ice_times: &[i64], time: i64) -> TimePlan {
    let mut normalized_ice_times = ice_times.to_vec();
    normalized_ice_times.sort_unstable();
    normalized_ice_times.dedup();
    let valid_ice_times: Vec<i64> = normalized_ice_times
        .into_iter()
        .filter(|&t| (1..=time).contains(&t))
        .collect();
    if valid_ice_times.is_empty() || data.chill_immune {
        return TimePlan {
            initial_norm_time: time,
            segments: vec![],
        };
    }
    let initial_norm_time = max(valid_ice_times[0] - 1, 0);
    let mut segments: Vec<IceSegment> = Vec::with_capacity(valid_ice_times.len());
    let mut prev_primary_freeze = true;
    for i in 0..valid_ice_times.len() {
        let window_after_ice = if i + 1 >= valid_ice_times.len() {
            time + 1
        } else {
            valid_ice_times[i + 1]
        } - valid_ice_times[i];
        let next_primary_freeze = window_after_ice > 1999;
        let affected = if next_primary_freeze {
            1999
        } else {
            window_after_ice
        };
        let (chill_time_max, freeze_span) = if data.freeze_immune {
            (affected, 1)
        } else if prev_primary_freeze {
            (max(affected - 399, 0), 201)
        } else {
            (max(affected - 299, 0), 101)
        };
        let norm_time_after: i64 = if next_primary_freeze {
            window_after_ice - 1999
        } else {
            0
        };
        segments.push(IceSegment {
            chill_time_max,
            norm_time_after,
            freeze_span,
        });
        prev_primary_freeze = next_primary_freeze;
    }
    TimePlan {
        initial_norm_time,
        segments,
    }
}

// Only the shortest and longest freeze of each ice: the extremes of the position come from the
// extreme chill times.
fn get_segment_chill_states(seg: &IceSegment) -> Vec<i64> {
    let chill_time_min = max(seg.chill_time_max - seg.freeze_span + 1, 0);
    let mut result = vec![chill_time_min];
    if seg.chill_time_max != chill_time_min {
        result.push(seg.chill_time_max);
    }
    result
}

// 将目前状态与一个冰段卷积，得到冰段结束后的状态列表
fn convolve_chill_states(base_states: &[i64], seg: &IceSegment) -> Vec<i64> {
    let seg_states = get_segment_chill_states(seg);
    let mut next: Vec<i64> = base_states
        .iter()
        .flat_map(|b| seg_states.iter().map(move |s| b + s))
        .collect();
    next.sort_unstable();
    next.dedup();
    next
}

// 将初始状态与多个冰段卷积，得到所有可能的总冰时间
fn get_total_chill_states(plan: &TimePlan) -> Vec<i64> {
    let mut states: Vec<i64> = vec![0];
    for seg in &plan.segments {
        states = convolve_chill_states(&states, seg);
    }
    states
}

fn merge(a: Option<(Num, Num)>, b: Option<(Num, Num)>) -> Option<(Num, Num)> {
    match (a, b) {
        (Some(x), Some(y)) => Some((min(x.0, y.0), max(x.1, y.1))),
        (x, None) => x,
        (None, y) => y,
    }
}

fn calculate_constant(data: &ZombieData, ice_times: &[i64], time: i64) -> (Num, Num) {
    let speed_min_norm = (data.speed.0 * 16384).round() / 16384;
    let speed_max_norm = (data.speed.1 * 16384).round() / 16384;
    let speed_min_chill = (data.speed.0 * Num::new(2, 5) * 16384).round() / 16384;
    let speed_max_chill = (data.speed.1 * Num::new(2, 5) * 16384).round() / 16384;
    let plan = calc_time(data, ice_times, time);
    let norm_time_total =
        plan.initial_norm_time + plan.segments.iter().map(|x| x.norm_time_after).sum::<i64>();
    get_total_chill_states(&plan)
        .into_iter()
        .map(|chill_time| {
            (
                speed_min_norm * norm_time_total + speed_min_chill * chill_time,
                speed_max_norm * norm_time_total + speed_max_chill * chill_time,
            )
        })
        .fold(None, |acc, x| merge(acc, Some(x)))
        .unwrap()
}

// 返回分母 <=n 且在 (l, r) 之间的所有分数，外加 l 和 r
fn fraction_between(n: i64, l: Num, r: Num) -> Vec<Num> {
    let mut result = vec![l];
    for i in 1..=n {
        let den_l = l * i;
        let den_r = r * i;
        let den_l = if den_l.is_integer() {
            den_l + 1
        } else {
            den_l.ceil()
        };
        let den_r = if den_r.is_integer() {
            den_r - 1
        } else {
            den_r.floor()
        };
        for j in den_l.to_integer()..=den_r.to_integer() {
            if num_integer::gcd(i, j) == 1 {
                result.push(Num::new(j, i));
            }
        }
    }
    result.push(r);
    result.sort_unstable();
    return result;
}

// arr[x0] + arr[x0 + k] + ... + arr[x0 + (n - 1) * k]
fn total_shift(arr: &[Num], n: i64, k: Num, x0: Num) -> Num {
    let n = Num::new(n, 1);
    let mut result = Num::new(0, 1);
    let first = x0.floor().to_integer();
    let last = (x0 + (n - 1) * k).floor().to_integer();
    let mut cur = Num::new(0, 1);
    for i in first..last {
        let next = ((Num::new(i + 1, 1) - x0) / k).ceil();
        result += arr[i as usize % arr.len()] * (next - cur);
        cur = next;
    }
    return result + arr[last as usize % arr.len()] * (n - cur);
}

fn calculate_animation(
    data: &ZombieData,
    ice_times: &[i64],
    time: i64,
    animation: Option<&Vec<Num>>,
) -> (Num, Num) {
    let animation = animation.unwrap_or_else(|| match &data.movement_type {
        MovementType::Animation(x) | MovementType::Dancing(x) => x,
        _ => unreachable!(),
    });
    let anim_len = animation.len() as i64;
    let total: Num = animation.iter().sum();
    let speed_scale_factor = Num::new(47, 100) * anim_len / total;
    let dis_scale_factor = Num::new(anim_len + 1, anim_len);
    let plan = calc_time(data, ice_times, time);
    let n: i64 = plan.initial_norm_time * 2
        + plan
            .segments
            .iter()
            .map(|x| x.chill_time_max + x.norm_time_after * 2)
            .sum::<i64>();
    // k 是减速状态下相位的变化率
    let k_min = data.speed.0 * speed_scale_factor / 2;
    let k_max = data.speed.1 * speed_scale_factor / 2;
    // k 在 [k_segments[i], k_segments[i+1]) 范围内变化时 dx 正比于 k
    let has_chill = plan.segments.iter().any(|x| x.chill_time_max > 0);
    let k_segments = if has_chill {
        // A plan ending in a chilled tick reads its last frame at phase (n + 1) * k.
        fraction_between(n + 1, k_min, k_max)
    } else {
        fraction_between(n / 2, k_min * 2, k_max * 2)
            .iter()
            .map(|x| x / 2)
            .collect()
    };
    k_segments
        .par_windows(2)
        .map(|lr| {
            let (l, r) = (lr[0], lr[1]);
            let mut phase = l * 2;
            let shift_norm_l: Vec<_> = animation
                .iter()
                .map(|x| (x * dis_scale_factor * l * 32768).round() / 16384)
                .collect();
            let shift_norm_r: Vec<_> = animation
                .iter()
                .map(|x| (x * dis_scale_factor * r * 32768).round() / 16384)
                .collect();
            let shift_l: Vec<_> = animation
                .iter()
                .map(|x| (x * dis_scale_factor * l * 16384).round() / 16384)
                .collect();
            let shift_r: Vec<_> = animation
                .iter()
                .map(|x| (x * dis_scale_factor * r * 16384).round() / 16384)
                .collect();

            let shift_min = total_shift(&shift_norm_l, plan.initial_norm_time, l * 2, phase);
            let shift_max = total_shift(&shift_norm_r, plan.initial_norm_time, l * 2, phase);
            phase += l * 2 * plan.initial_norm_time;

            let mut states: Vec<(Num, Num, Num)> = vec![(phase, shift_min, shift_max)];
            let mut seg_index = 0usize;
            while seg_index < plan.segments.len() {
                let mut run_states: Vec<i64> = vec![0];
                let mut tail_norm_after: i64 = 0;
                while seg_index < plan.segments.len() {
                    let seg = &plan.segments[seg_index];
                    run_states = convolve_chill_states(&run_states, seg);
                    seg_index += 1;
                    if seg.norm_time_after > 0 {
                        tail_norm_after = seg.norm_time_after;
                        break;
                    }
                }

                let mut next_states: Vec<(Num, Num, Num)> = Vec::new();
                for (phase, shift_min, shift_max) in states {
                    let chill_time_base = run_states[0];
                    let mut shift_min_cur =
                        shift_min + total_shift(&shift_l, chill_time_base, l, phase);
                    let mut shift_max_cur =
                        shift_max + total_shift(&shift_r, chill_time_base, l, phase);
                    let mut phase_cur = phase + l * chill_time_base;
                    let mut prev_chill = chill_time_base;
                    for run_chill in &run_states {
                        for _ in 0..(*run_chill - prev_chill) {
                            shift_min_cur +=
                                shift_l[phase_cur.to_integer() as usize % animation.len()];
                            shift_max_cur +=
                                shift_r[phase_cur.to_integer() as usize % animation.len()];
                            phase_cur += l;
                        }
                        next_states.push((
                            phase_cur + l * 2 * tail_norm_after,
                            shift_min_cur
                                + total_shift(&shift_norm_l, tail_norm_after, l * 2, phase_cur),
                            shift_max_cur
                                + total_shift(&shift_norm_r, tail_norm_after, l * 2, phase_cur),
                        ));
                        prev_chill = *run_chill;
                    }
                }
                states = next_states;
            }
            states
                .into_iter()
                .map(|(_, a, b)| (a, b))
                .reduce(|x, y| (min(x.0, y.0), max(x.1, y.1)))
                .unwrap()
        })
        .reduce_with(|x, y| (min(x.0, y.0), max(x.1, y.1)))
        .unwrap()
}

fn calculate_regular(data: &ZombieData, ice_times: &[i64], time: i64) -> (Num, Num) {
    let MovementType::Regular(anim_a, anim_b) = &data.movement_type else {
        unreachable!();
    };
    let a = calculate_animation(data, ice_times, time, Some(anim_a));
    let b = calculate_animation(data, ice_times, time, Some(anim_b));
    (min(a.0, b.0), max(a.1, b.1))
}

// The dancer walks until it stops to summon, 299..=310 ticks into its walk; ice is not modelled
// beyond freezing that walk.
fn calculate_dancing(data: &ZombieData, ice_times: &[i64], time: i64) -> (Num, Num) {
    let norm_time = calc_time(data, ice_times, time).initial_norm_time;
    if norm_time < 299 {
        return calculate_animation(data, &[], norm_time, None);
    }
    (299..=min(norm_time, 310))
        .map(|norm| calculate_animation(data, &[], norm, None))
        .reduce(|x, y| (min(x.0, y.0), max(x.1, y.1)))
        .unwrap()
}

/// Extremes `(dx_min, dx_max)` of the walked distance (px) after `time` updates, over every speed
/// and freeze length, or `None` for movement types the model does not cover (DC, zomboni).
pub fn dx_extremes(data: &ZombieData, ice_times: &[i64], time: i64) -> Option<(Num, Num)> {
    Some(match data.movement_type {
        MovementType::Constant => calculate_constant(data, ice_times, time),
        MovementType::Animation(_) => calculate_animation(data, ice_times, time, None),
        MovementType::Regular(_, _) => calculate_regular(data, ice_times, time),
        MovementType::Dancing(_) => calculate_dancing(data, ice_times, time),
        MovementType::DanceCheat | MovementType::Zomboni => return None,
    })
}
