mod common;
mod engine;
mod parse_data;
#[cfg(test)]
mod tests;

pub use common::{MovementType, Num, ZombieData, ZombieType};
pub use engine::IceRules;

use engine::Problem;

/// Displacement unit: 2^-14 px.
pub const UNIT: i64 = 16384;

/// Static metadata for a zombie type (spawn, defense box, calculator metadata).
pub fn zombie_data(t: ZombieType) -> &'static common::ZombieData {
    &ZOMBIE_DB[&t]
}

lazy_static::lazy_static! {
    static ref ZOMBIE_DB: std::collections::HashMap<ZombieType, common::ZombieData> =
        parse_data::get_zombie_db(include_bytes!("../../assets/data.csv"));
}

/// One walking stretch of the zmc model: one or two animations (a random one of them) or a
/// constant speed, a speed range, ice rules and the starting animation phase.
pub struct Walk {
    problems: Vec<Problem>,
}

impl Walk {
    /// Visit each speed interval of a short walk with a normal and a chilled part. Speeds are
    /// given as multiples of the minimum speed, followed by the two displacement tracks.
    pub(crate) fn visit_speeds(
        &self,
        normal: i64,
        chilled: i64,
        mut visit: impl FnMut(f64, f64, &[i64], &[i64]),
    ) {
        for problem in &self.problems {
            problem.visit_speeds(normal, chilled, &mut visit);
        }
    }

    /// Ice already uses the pool duration during these updates of a land animation.
    pub(crate) fn in_pool(&mut self, updates: std::ops::RangeInclusive<i64>) {
        for problem in &mut self.problems {
            problem.in_pool = updates.clone();
        }
    }

    /// Animated walk. `c0` is the phase multiplier of the first update: 2 for a zombie walking
    /// from its spawn, 0 after the animation restarts.
    pub fn animation(anims: &[&[Num]], speed: (Num, Num), rules: IceRules, c0: i64) -> Walk {
        Walk {
            problems: anims
                .iter()
                .map(|a| Problem::animation(a, speed, rules, c0))
                .collect(),
        }
    }

    pub fn constant(speed: (Num, Num), rules: IceRules) -> Walk {
        Walk {
            problems: vec![Problem::constant(speed, rules)],
        }
    }

    /// A type's land walk from its spawn; `None` for movement the model does not cover.
    pub fn land(t: ZombieType) -> Option<Walk> {
        let d = zombie_data(t);
        let rules = IceRules {
            freeze_immune: d.freeze_immune,
            chill_immune: d.chill_immune,
            water: false,
        };
        Some(match &d.movement_type {
            MovementType::Constant => Walk::constant(d.speed, rules),
            MovementType::Animation(a) | MovementType::Dancing(a) => {
                Walk::animation(&[a], d.speed, rules, 2)
            }
            MovementType::Regular(a, b) => Walk::animation(&[a, b], d.speed, rules, 2),
            MovementType::DanceCheat | MovementType::Zomboni => return None,
        })
    }

    /// Walked-distance extremes `(min, max)` in 2^-14 px after `tick` updates. `ice`: AvZ ticks
    /// relative to the walk (update 1 is its first move); ticks <= 0 happened before it started
    /// (their slowdown carries over).
    pub fn dx_at(&self, ice: &[i64], tick: i64) -> (i64, i64) {
        let ice = normalize(ice, tick);
        self.problems
            .iter()
            .map(|p| engine::extremes(p, &ice, tick))
            .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
            .unwrap()
    }

    /// Walked-distance extremes for every tick `0..=t_end` (`lo`, `hi`).
    pub fn dx_all(&self, ice: &[i64], t_end: i64) -> (Vec<i64>, Vec<i64>) {
        self.dx_range(ice, 0, t_end)
    }

    /// Walked-distance extremes for every tick `from..=t_end` (`lo`, `hi`, index `t - from`);
    /// cheaper than `dx_all` when `from` is late.
    pub fn dx_range(&self, ice: &[i64], from: i64, t_end: i64) -> (Vec<i64>, Vec<i64>) {
        let ice = normalize(ice, t_end);
        let tr = self
            .problems
            .iter()
            .map(|p| engine::extremes_range(p, &ice, from, t_end))
            .reduce(|a, b| a.merge(b))
            .unwrap();
        (tr.lo, tr.hi)
    }

    /// Per-tick walked distance `0..=t_end` of one realization: the fastest (top speed,
    /// shortest freezes) or the slowest (bottom speed, longest freezes); for two animations the
    /// faster / slower of the two at each tick.
    pub fn dx_path(&self, ice: &[i64], t_end: i64, fast: bool) -> Vec<i64> {
        let ice = normalize(ice, t_end);
        self.problems
            .iter()
            .map(|p| engine::path(p, &ice, t_end, fast))
            .reduce(|a, b| {
                a.iter()
                    .zip(&b)
                    .map(|(x, y)| if fast { *x.max(y) } else { *x.min(y) })
                    .collect()
            })
            .unwrap()
    }
}

// Sorted, deduped, at most `t_end`; of the ticks before the walk only those whose slowdown can
// still matter.
fn normalize(ice: &[i64], t_end: i64) -> Vec<i64> {
    let mut v: Vec<i64> = ice
        .iter()
        .copied()
        .filter(|&t| t > -2000 && t <= t_end)
        .collect();
    v.sort_unstable();
    v.dedup();
    v
}
