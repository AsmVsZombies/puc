//! Zombie variants iterated by coord/time: base type, position model, hit box and, for a
//! multi-phase walker, the phases the row covers.

use crate::positions::chain::*;
use crate::zmc::{self, ZombieType};

/// Multi-phase walkers simulated phase by phase (see `positions::chain`).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Chain {
    Zomboni,
    Snorkel,
    Dolphin,
    Digger,
    /// A common or flag zombie in a pool lane.
    Duck,
}

/// How a variant's positions are computed.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Model {
    /// The zmc land walk of the base type.
    Walk,
    /// The dancer's entrance moonwalk, cut at the first ice or the summon.
    Dancing,
    /// A multi-phase walker; the row covers the ticks at which either extreme is in a phase of
    /// the mask (bit `1 << phase`).
    Chain(Chain, u8),
    /// Dance cheat: every tick redraws speed and animation (mean ± 5σ), optionally in a pool lane.
    Dc { pool: bool },
}

pub struct Variant {
    pub key: &'static str, // stable English key (also used by --zombies)
    pub base: ZombieType,
    pub model: Model,
    /// Exists only on flag waves (the flag zombie itself).
    pub flag_only: bool,
    pub dmg_range: (i32, i32), // leftmost / rightmost x still fully damageable
    pub def_x: (i32, i32),     // defense box x offset / right
    pub def_y: (i32, i32),     // defense box y offset / bottom
    pub h: i32,                // 僵尸h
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
    type C = self::Chain;
    let h = |h: i32| Over {
        h: Some(h),
        ..NONE_OVER
    };
    let snorkel = 1 << SN_WALK | 1 << SN_JUMP | 1 << SN_SWIM;
    let dolphin = 1 << DO_WALK | 1 << DO_JUMP | 1 << DO_ASHORE;
    let digger = 1 << DI_DIG | 1 << DI_DRILL;
    let reverse = 1 << DI_DIZZY | 1 << DI_WALK;
    let all = u8::MAX;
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
            Model::Chain(C::Snorkel, snorkel),
            NONE_OVER,
        ),
        Spec("zomboni", Zomboni, Model::Chain(C::Zomboni, all), NONE_OVER),
        Spec(
            "dolphin",
            DolphinRider,
            Model::Chain(C::Dolphin, dolphin),
            NONE_OVER,
        ),
        Spec("jack", JackInTheBox, Walk, NONE_OVER),
        Spec("balloon", Balloon, Walk, NONE_OVER),
        Spec("digger", Digger, Model::Chain(C::Digger, digger), NONE_OVER),
        Spec("pogo", Pogo, Walk, NONE_OVER),
        Spec("ladder", Ladder, Walk, NONE_OVER),
        Spec("catapult", Catapult, Walk, NONE_OVER),
        Spec("gargantuar", Gargantuar, Walk, NONE_OVER),
        Spec("flag", Flag, Walk, NONE_OVER),
        // Pool lanes and state variants.
        Spec("duck", Regular, Model::Chain(C::Duck, all), h(-40)),
        Spec("duck_dc_fast", DCFast, Dc { pool: true }, h(-40)),
        Spec("duck_dc_slow", DCSlow, Dc { pool: true }, h(-40)),
        Spec(
            "snorkel_ashore",
            Snorkel,
            Model::Chain(C::Snorkel, 1 << SN_ASHORE),
            h(0),
        ),
        Spec(
            "digger_reverse",
            Digger,
            Model::Chain(C::Digger, reverse),
            Over {
                dmg_range: Some((9, 758)),
                def_x: Some((42, 70)),
                ..NONE_OVER
            },
        ),
        Spec("duck_flag", Flag, Model::Chain(C::Duck, all), h(-40)),
        Spec(
            "dolphin_swim",
            DolphinRider,
            Model::Chain(C::Dolphin, 1 << DO_RIDE),
            Over {
                dmg_range: Some((-99, 780)),
                def_x: Some((20, 62)),
                ..NONE_OVER
            },
        ),
        Spec("balloon_ground", Balloon, Walk, h(0)),
        Spec(
            "pogo_walk",
            Pogo,
            Walk,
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
                flag_only: base == ZombieType::Flag,
                dmg_range: ov.dmg_range.unwrap_or(z.dmg_range),
                def_x: ov.def_x.unwrap_or(z.def_x),
                def_y: ov.def_y.unwrap_or(z.def_y),
                h: ov.h.unwrap_or(z.coord_h),
            }
        })
        .collect();
}

/// Find variants matching a user `--zombies` filter (comma-separated keys); `None` = all.
/// Unknown keys are an error that lists the valid ones.
pub fn select<'a>(filter: Option<&str>) -> Result<Vec<&'a Variant>, String> {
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
        .filter(|w| !VARIANTS.iter().any(|v| v.key == *w))
        .collect();
    if !unknown.is_empty() {
        let valid: Vec<&str> = VARIANTS.iter().map(|v| v.key).collect();
        return Err(t!(
            "calc_unknown_zombies",
            keys = unknown.join(","),
            valid = valid.join(",")
        )
        .to_string());
    }
    Ok(VARIANTS
        .iter()
        .filter(|v| wanted.contains(&v.key))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variants_built() {
        assert_eq!(VARIANTS.len(), 28);
        let garg = VARIANTS.iter().find(|v| v.key == "gargantuar").unwrap();
        assert_eq!(garg.model, Model::Walk);
        assert_eq!(garg.dmg_range, (-149, 817));
        assert_eq!(garg.def_x, (-17, 108));
    }

    #[test]
    fn flag_shift_matches_former_offset_column() {
        // The removed data.csv flag_offset column, per type; spawn_hugewave must reproduce it
        // and shift both spawn ends equally.
        use ZombieType::*;
        let former = [
            (Regular, 40),
            (DCFast, 40),
            (DCSlow, 40),
            (Conehead, 40),
            (PoleVaulting, 0),
            (Buckethead, 40),
            (Newspaper, 40),
            (ScreenDoor, 40),
            (Football, 40),
            (Dancing, 40),
            (Zomboni, 0),
            (JackInTheBox, 40),
            (Balloon, 40),
            (Pogo, 40),
            (Ladder, 40),
            (Catapult, 0),
            (Gargantuar, 0),
            (GigaGargantuar, 0),
        ];
        for (t, off) in former {
            let z = zmc::zombie_data(t);
            assert_eq!(z.flag_shift(), off, "{t:?}");
            assert_eq!(z.spawn_hugewave.1 - z.spawn.1, off, "{t:?}");
        }
    }
}
