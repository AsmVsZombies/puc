//! Precomputed zombie-position lookup tables (`原速极快` / `原速极慢`) exported from 万能表,
//! plus the per-variant metadata the coord/time calculators iterate over.
//!
//! `natural_fast.csv` holds each zombie's *most-advanced* x at centisecond `t` (no ice,
//! fastest random-walk realization); `natural_slow.csv` the *least-advanced* x. Each column
//! has its own length; lookups clamp `t` to the last valid centisecond, matching the sheet's
//! `OFFSET(..., MIN(lastCs, t))`.

use crate::zmc::{self, ZombieType};
use std::collections::HashMap;

pub struct PosTable {
    cols: HashMap<String, Vec<f32>>,
}

impl PosTable {
    fn from_csv(bytes: &[u8]) -> PosTable {
        let mut reader = csv::Reader::from_reader(bytes);
        let headers: Vec<String> = reader
            .headers()
            .unwrap()
            .iter()
            .map(|s| s.to_string())
            .collect();
        let mut cols: Vec<Vec<f32>> = vec![Vec::new(); headers.len()];
        for record in reader.records() {
            let record = record.unwrap();
            for (i, field) in record.iter().enumerate() {
                if field.is_empty() {
                    continue; // trailing blanks past a column's last valid cs
                }
                // Columns are dense from the top, so push directly (t == index).
                cols[i].push(field.parse::<f32>().unwrap());
            }
        }
        let cols = headers
            .into_iter()
            .zip(cols)
            .filter(|(name, _)| name != "t")
            .collect();
        PosTable { cols }
    }

    /// x-coordinate of `col` at centisecond `t`, clamped to the column's valid range.
    pub fn x_at(&self, col: &str, t: i32) -> f32 {
        let v = &self.cols[col];
        let idx = (t.max(0) as usize).min(v.len() - 1);
        v[idx]
    }

    /// Last centisecond tracked for `col` (the sheet's "最终cs").
    pub fn last_cs(&self, col: &str) -> i32 {
        self.cols[col].len() as i32 - 1
    }

    /// Raw position column (descending in `t`).
    pub fn raw(&self, col: &str) -> &[f32] {
        &self.cols[col]
    }
}

lazy_static::lazy_static! {
    pub static ref FAST: PosTable = PosTable::from_csv(include_bytes!("../assets/natural_fast.csv"));
    pub static ref SLOW: PosTable = PosTable::from_csv(include_bytes!("../assets/natural_slow.csv"));
}

/// How a zombie variant behaves on the flag (旗帜波) wave.
#[derive(Clone, Copy, PartialEq)]
pub enum FlagMode {
    /// Add `flag_offset` to the normal-wave position.
    Offset(i32),
    /// Use a dedicated `*_flag` position column (no offset).
    Column(&'static str),
    /// Only exists on the flag wave (e.g. the flag zombie itself).
    FlagOnly,
}

/// One row of the coord/time per-zombie table. There are ~28 of these because several
/// terrain/state variants reuse one position column with different defense geometry.
pub struct Variant {
    pub key: &'static str, // stable English key (also used by --zombies)
    pub pos_col: String,   // column in FAST/SLOW
    pub flag: FlagMode,
    pub min_cs_normal: Option<i32>,
    pub min_cs_flag: Option<i32>,
    /// Last valid cs per wave; `None` = until the column ends.
    pub max_cs_normal: Option<i32>,
    pub max_cs_flag: Option<i32>,
    pub dmg_range: (i32, i32), // leftmost / rightmost x still fully damageable
    pub def_x: (i32, i32),     // defense box x offset / right
    pub def_y: (i32, i32),     // defense box y offset / bottom
    pub h: i32,                // 僵尸h
}

// Override knobs for terrain/state variants that piggyback on a base zombie's position column.
struct Over {
    dmg_range: Option<(i32, i32)>,
    def_x: Option<(i32, i32)>,
    def_y: Option<(i32, i32)>,
    h: Option<i32>,
    min_cs: Option<(Option<i32>, Option<i32>)>,
    max_cs: Option<(Option<i32>, Option<i32>)>,
}
const NONE_OVER: Over = Over {
    dmg_range: None,
    def_x: None,
    def_y: None,
    h: None,
    min_cs: None,
    max_cs: None,
};

// `digger` (underground hitbox) hands off to `digger_reverse` (surfaced, walking back right),
// so the underground row ends the tick before the reverse row starts.
const DIGGER_REVERSE_MIN_CS: (i32, i32) = (1358, 1419);

// (key, base ZombieType, optional non-offset flag mode, override). Normal offset variants
// take their offset from assets/data.csv so the value has a single source of truth.
// Order matches the sheet.
struct Spec(&'static str, ZombieType, Option<FlagMode>, Over);

fn specs() -> Vec<Spec> {
    use FlagMode::*;
    use ZombieType::*;
    vec![
        Spec("regular", Regular, None, NONE_OVER),
        Spec("regular_dc_fast", DCFast, None, NONE_OVER),
        Spec("regular_dc_slow", DCSlow, None, NONE_OVER),
        Spec("pole", PoleVaulting, None, NONE_OVER),
        Spec("newspaper", Newspaper, None, NONE_OVER),
        Spec("door", ScreenDoor, None, NONE_OVER),
        Spec("football", Football, None, NONE_OVER),
        Spec("dancing", Dancing, None, NONE_OVER),
        Spec("snorkel", Snorkel, Some(Column("snorkel_flag")), NONE_OVER),
        Spec("zomboni", Zomboni, None, NONE_OVER),
        Spec(
            "dolphin",
            DolphinRider,
            Some(Column("dolphin_flag")),
            NONE_OVER,
        ),
        Spec("jack", JackInTheBox, None, NONE_OVER),
        Spec("balloon", Balloon, None, NONE_OVER),
        Spec(
            "digger",
            Digger,
            Some(Column("digger_flag")),
            Over {
                max_cs: Some((
                    Some(DIGGER_REVERSE_MIN_CS.0 - 1),
                    Some(DIGGER_REVERSE_MIN_CS.1 - 1),
                )),
                ..NONE_OVER
            },
        ),
        Spec("pogo", Pogo, None, NONE_OVER),
        Spec("ladder", Ladder, None, NONE_OVER),
        Spec("catapult", Catapult, None, NONE_OVER),
        Spec("gargantuar", Gargantuar, None, NONE_OVER),
        Spec("flag", Flag, Some(FlagOnly), NONE_OVER),
        // Terrain / state variants reuse a base position column with tweaks; each keeps its
        // base zombie's flag behavior (availability is driven by min_cs per wave).
        Spec(
            "duck",
            Regular,
            None,
            Over {
                h: Some(-40),
                ..NONE_OVER
            },
        ),
        Spec(
            "duck_dc_fast",
            DCFast,
            None,
            Over {
                h: Some(-40),
                ..NONE_OVER
            },
        ),
        Spec(
            "duck_dc_slow",
            DCSlow,
            None,
            Over {
                h: Some(-40),
                ..NONE_OVER
            },
        ),
        Spec(
            "snorkel_ashore",
            Snorkel,
            Some(Column("snorkel_flag")),
            Over {
                h: Some(0),
                ..NONE_OVER
            },
        ),
        Spec(
            "digger_reverse",
            Digger,
            Some(Column("digger_flag")),
            Over {
                dmg_range: Some((9, 758)),
                def_x: Some((42, 70)),
                min_cs: Some((Some(DIGGER_REVERSE_MIN_CS.0), Some(DIGGER_REVERSE_MIN_CS.1))),
                ..NONE_OVER
            },
        ),
        Spec(
            "duck_flag",
            Flag,
            Some(FlagOnly),
            Over {
                h: Some(-40),
                ..NONE_OVER
            },
        ),
        Spec(
            "dolphin_swim",
            DolphinRider,
            Some(Column("dolphin_flag")),
            Over {
                dmg_range: Some((-99, 780)),
                def_x: Some((20, 62)),
                ..NONE_OVER
            },
        ),
        Spec(
            "balloon_ground",
            Balloon,
            None,
            Over {
                h: Some(0),
                ..NONE_OVER
            },
        ),
        Spec(
            "pogo_walk",
            Pogo,
            None,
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
        .map(|Spec(key, t, flag, ov)| {
            let z = zmc::zombie_data(t);
            Variant {
                key,
                pos_col: z.pos_col.clone(), // pos_col always comes from the base zombie
                flag: flag.unwrap_or(FlagMode::Offset(z.flag_shift() as i32)),
                min_cs_normal: ov.min_cs.map(|m| m.0).unwrap_or(z.min_cs_normal),
                min_cs_flag: ov.min_cs.map(|m| m.1).unwrap_or(z.min_cs_flag),
                max_cs_normal: ov.max_cs.and_then(|m| m.0),
                max_cs_flag: ov.max_cs.and_then(|m| m.1),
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
    fn position_lookup_matches_sheet() {
        // 原速极快!W (gargantuar) values read off the workbook.
        assert!(
            (FAST.x_at("gargantuar", 618) - 719.94).abs() < 0.01,
            "{}",
            FAST.x_at("gargantuar", 618)
        );
        assert!(
            (FAST.x_at("gargantuar", 685) - 718.947).abs() < 0.01,
            "{}",
            FAST.x_at("gargantuar", 685)
        );
        assert_eq!(FAST.x_at("gargantuar", 0), 845.0);
        assert_eq!(SLOW.x_at("gargantuar", 0), 854.0);
    }

    #[test]
    fn extreme_types_have_spawn_x() {
        // `extreme --type ladder|jack` uses each type's spawn x (t=0) as the stacking right
        // limit, mirroring garg's 845/854; pin the spawn x read off the workbook.
        assert_eq!(FAST.x_at("ladder", 0), 780.0);
        assert_eq!(SLOW.x_at("ladder", 0), 819.0);
        assert_eq!(FAST.x_at("jack", 0), 780.0);
        assert_eq!(SLOW.x_at("jack", 0), 819.0);
    }

    #[test]
    fn variants_built() {
        assert_eq!(VARIANTS.len(), 28);
        let garg = VARIANTS.iter().find(|v| v.key == "gargantuar").unwrap();
        assert_eq!(garg.pos_col, "gargantuar");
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
        for v in VARIANTS.iter() {
            if let FlagMode::Offset(o) = v.flag {
                assert!(o == 0 || o == 40, "{}", v.key);
            }
        }
    }

    #[test]
    fn flag_offsets_come_from_zombie_data() {
        for key in ["pole", "zomboni", "catapult", "gargantuar"] {
            let variant = VARIANTS.iter().find(|v| v.key == key).unwrap();
            assert!(
                matches!(variant.flag, FlagMode::Offset(0)),
                "{key} should have zero flag offset"
            );
        }

        let regular = VARIANTS.iter().find(|v| v.key == "regular").unwrap();
        assert!(matches!(regular.flag, FlagMode::Offset(40)));
        assert_eq!(zmc::zombie_data(ZombieType::GigaGargantuar).flag_shift(), 0);

        let snorkel = VARIANTS.iter().find(|v| v.key == "snorkel").unwrap();
        let dolphin = VARIANTS.iter().find(|v| v.key == "dolphin").unwrap();
        let digger = VARIANTS.iter().find(|v| v.key == "digger").unwrap();
        assert!(matches!(snorkel.flag, FlagMode::Column("snorkel_flag")));
        assert!(matches!(dolphin.flag, FlagMode::Column("dolphin_flag")));
        assert!(matches!(digger.flag, FlagMode::Column("digger_flag")));
    }
}
