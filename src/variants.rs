//! Zombie variants iterated by coord/time: base type, position model, hit box and, for a
//! multi-phase walker, the phases the row covers.

use crate::calc::{SceneArg, Wave};
use crate::zmc::{self, ZombieType};

/// How a variant's positions are computed.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Model {
    /// The zmc land walk of the base type.
    Walk,
    /// A hit box after an interaction that has no independent spawn trajectory.
    Hypothetical,
    /// The dancer's entrance moonwalk, cut at the first ice or the summon.
    Dancing,
    Zomboni,
    /// A common or flag zombie in a pool lane.
    Duck,
    Snorkel {
        ashore: bool,
    },
    Dolphin {
        swimming: bool,
    },
    Digger {
        returning: bool,
    },
    /// Dance cheat: every tick redraws speed and animation (mean ± 5σ), optionally in a pool lane.
    Dc {
        pool: bool,
    },
}

pub struct Variant {
    pub key: &'static str, // stable English key (also used by --zombies)
    pub base: ZombieType,
    pub model: Model,
    pub dmg_range: (i32, i32), // leftmost / rightmost x still fully damageable
    pub def_x: (i32, i32),     // defense box x offset / right
    pub def_y: (i32, i32),     // defense box y offset / bottom
    pub h: i32,                // elevation relative to the base of the lane
}

impl Variant {
    /// Losing a balloon or pogo stick requires an interaction that has no spawn trajectory.
    pub fn hypothetical_only(&self) -> bool {
        self.model == Model::Hypothetical
    }

    /// Vertical extent relative to the lane for a fixed-position query.
    /// A timed query also accounts for the changing depth during entry and exit.
    pub(crate) fn vertical(&self) -> (i32, i32) {
        let top = self.def_y.0 - self.h;
        let bottom = self.def_y.1 - self.h;
        match self.model {
            Model::Duck | Model::Dc { pool: true } => (40, 122),
            Model::Snorkel { ashore: false } => (-10, 120),
            Model::Dolphin { swimming: true } => (0, 125),
            _ if self.base == ZombieType::Balloon => (top - 30, bottom - 30),
            // Cover every jump phase with the lowest top and the highest bottom.
            Model::Walk if self.base == ZombieType::Pogo => (top - 9, bottom - 49),
            _ => (top, bottom),
        }
    }

    pub fn has_trajectory(&self, wave: Wave) -> bool {
        !self.hypothetical_only() && (self.base != ZombieType::Flag || wave == Wave::Flag)
    }

    /// Possible on some wave of this kind in a survival game. The caller uses 1-based rows.
    pub fn can_appear(&self, scene: SceneArg, wave: Wave, lane: i32) -> bool {
        if !(1..=scene.row_count()).contains(&lane) || !self.has_trajectory(wave) {
            return false;
        }
        let water = scene == SceneArg::Pe && matches!(lane, 3 | 4);
        match self.model {
            Model::Duck
            | Model::Dc { pool: true }
            | Model::Snorkel { .. }
            | Model::Dolphin { .. } => water,
            Model::Digger { .. } => !water && scene != SceneArg::Re,
            Model::Dancing => match scene {
                SceneArg::De => (2..=4).contains(&lane),
                SceneArg::Pe => !water,
                SceneArg::Re => false,
            },
            _ => !water || self.base == ZombieType::Balloon,
        }
    }
}

// Override knobs for terrain/state variants that share a base zombie's motion.
struct Over {
    dmg_range: Option<(i32, i32)>,
    def_x: Option<(i32, i32)>,
    def_y: Option<(i32, i32)>,
    h: Option<i32>,
}
const NONE_OVER: Over = Over {
    dmg_range: None,
    def_x: None,
    def_y: None,
    h: None,
};

// (key, base type, model, override). Order matches the sheet.
struct Spec(&'static str, ZombieType, Model, Over);

fn specs() -> Vec<Spec> {
    use Model::{Dc, Walk};
    use ZombieType::*;
    let h = |h: i32| Over {
        h: Some(h),
        ..NONE_OVER
    };
    vec![
        Spec("regular", Regular, Walk, NONE_OVER),
        Spec("regular_dc_fast", DCFast, Dc { pool: false }, NONE_OVER),
        Spec("regular_dc_slow", DCSlow, Dc { pool: false }, NONE_OVER),
        Spec("pole", PoleVaulting, Walk, NONE_OVER),
        Spec("newspaper", Newspaper, Walk, NONE_OVER),
        Spec("door", ScreenDoor, Walk, NONE_OVER),
        Spec("football", Football, Walk, NONE_OVER),
        Spec("dancing", Dancing, Model::Dancing, NONE_OVER),
        Spec(
            "snorkel",
            Snorkel,
            Model::Snorkel { ashore: false },
            NONE_OVER,
        ),
        Spec("zomboni", Zomboni, Model::Zomboni, NONE_OVER),
        Spec(
            "dolphin",
            DolphinRider,
            Model::Dolphin { swimming: false },
            NONE_OVER,
        ),
        Spec("jack", JackInTheBox, Walk, NONE_OVER),
        Spec("balloon", Balloon, Walk, NONE_OVER),
        Spec(
            "digger",
            Digger,
            Model::Digger { returning: false },
            NONE_OVER,
        ),
        Spec("pogo", Pogo, Walk, NONE_OVER),
        Spec("ladder", Ladder, Walk, NONE_OVER),
        Spec("catapult", Catapult, Walk, NONE_OVER),
        Spec("gargantuar", Gargantuar, Walk, NONE_OVER),
        Spec("flag", Flag, Walk, NONE_OVER),
        // Pool lanes and state variants.
        Spec("duck", Regular, Model::Duck, NONE_OVER),
        Spec("duck_dc_fast", DCFast, Dc { pool: true }, NONE_OVER),
        Spec("duck_dc_slow", DCSlow, Dc { pool: true }, NONE_OVER),
        Spec(
            "snorkel_ashore",
            Snorkel,
            Model::Snorkel { ashore: true },
            h(0),
        ),
        Spec(
            "digger_reverse",
            Digger,
            Model::Digger { returning: true },
            Over {
                dmg_range: Some((9, 758)),
                def_x: Some((42, 70)),
                ..NONE_OVER
            },
        ),
        Spec("duck_flag", Flag, Model::Duck, NONE_OVER),
        Spec(
            "dolphin_swim",
            DolphinRider,
            Model::Dolphin { swimming: true },
            NONE_OVER,
        ),
        Spec("balloon_ground", Balloon, Model::Hypothetical, h(0)),
        Spec(
            "pogo_walk",
            Pogo,
            Model::Hypothetical,
            Over {
                def_y: Some((17, 132)),
                h: Some(16),
                ..NONE_OVER
            },
        ),
    ]
}

lazy_static::lazy_static! {
    pub static ref VARIANTS: Vec<Variant> = specs()
        .into_iter()
        .map(|Spec(key, base, model, ov)| {
            let z = zmc::zombie_data(base);
            Variant {
                key,
                base,
                model,
                dmg_range: ov.dmg_range.unwrap_or(z.dmg_range),
                def_x: ov.def_x.unwrap_or(z.def_x),
                def_y: ov.def_y.unwrap_or(z.def_y),
                h: ov.h.unwrap_or(z.coord_h),
            }
        })
        .collect();
}

/// List the valid filter keys without loading the motion data.
pub fn keys(include_hypothetical: bool) -> String {
    specs()
        .into_iter()
        .filter(|v| include_hypothetical || v.2 != Model::Hypothetical)
        .map(|v| v.0)
        .collect::<Vec<_>>()
        .join(", ")
}

/// Look up a built-in key. User-supplied filters go through `select`.
pub(crate) fn get(key: &str) -> &'static Variant {
    VARIANTS
        .iter()
        .find(|v| v.key == key)
        .expect("known zombie variant")
}

/// Find variants matching a user `--zombies` filter (comma-separated keys); `None` = all.
/// Unknown keys are an error that lists the valid ones.
pub fn select(filter: Option<&str>) -> Result<Vec<&'static Variant>, String> {
    let Some(f) = filter else {
        return Ok(VARIANTS.iter().collect());
    };
    let wanted: Vec<&str> = f
        .split(',')
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect();
    let unknown: Vec<&str> = wanted
        .iter()
        .copied()
        .filter(|w| !VARIANTS.iter().any(|v| v.key.eq_ignore_ascii_case(w)))
        .collect();
    if !unknown.is_empty() {
        return Err(t!(
            "calc_unknown_zombies",
            keys = unknown.join(","),
            valid = keys(true)
        )
        .to_string());
    }
    Ok(VARIANTS
        .iter()
        .filter(|v| wanted.iter().any(|w| v.key.eq_ignore_ascii_case(w)))
        .collect())
}
