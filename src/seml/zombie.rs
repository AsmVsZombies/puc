//! Zombie abbreviations shared by the SEML parser and reports.
//! Types are the integer enum values used by the reader and emulator.

// Enum values (see vendor/lib/object/zombie.h).
pub const ZOMBIE: i32 = 0x0;
pub const FLAG: i32 = 0x1;
pub const CONEHEAD: i32 = 0x2;
pub const POLE_VAULTING: i32 = 0x3;
pub const BUCKETHEAD: i32 = 0x4;
pub const NEWSPAPER: i32 = 0x5;
pub const SCREENDOOR: i32 = 0x6;
pub const FOOTBALL: i32 = 0x7;
pub const DANCING: i32 = 0x8;
pub const BACKUP_DANCER: i32 = 0x9;
pub const DUCKY_TUBE: i32 = 0xa;
pub const SNORKEL: i32 = 0xb;
pub const ZOMBONI: i32 = 0xc;
pub const DOLPHIN_RIDER: i32 = 0xe;
pub const JACK_IN_THE_BOX: i32 = 0xf;
pub const BALLOON: i32 = 0x10;
pub const DIGGER: i32 = 0x11;
pub const POGO: i32 = 0x12;
pub const YETI: i32 = 0x13;
pub const BUNGEE: i32 = 0x14;
pub const LADDER: i32 = 0x15;
pub const CATAPULT: i32 = 0x16;
pub const GARGANTUAR: i32 = 0x17;
pub const IMP: i32 = 0x18;
pub const GIGA_GARGANTUAR: i32 = 0x20;

// CN single-char abbreviation -> enum.
//
// Diverges from upstream `zombie_types.ts`, which aliased 报/news to BUCKETHEAD;
// here they map to NEWSPAPER (the glyph name.h assigns to that type), so the
// abbreviation matches the display name and round-trips.
pub const CN_ABBR: &[(&str, i32)] = &[
    ("普", ZOMBIE),
    ("旗", FLAG),
    ("障", CONEHEAD),
    ("杆", POLE_VAULTING),
    ("桶", BUCKETHEAD),
    ("报", NEWSPAPER),
    ("门", SCREENDOOR),
    ("橄", FOOTBALL),
    ("舞", DANCING),
    ("伴", BACKUP_DANCER),
    ("鸭", DUCKY_TUBE),
    ("潜", SNORKEL),
    ("车", ZOMBONI),
    ("豚", DOLPHIN_RIDER),
    ("丑", JACK_IN_THE_BOX),
    ("气", BALLOON),
    ("矿", DIGGER),
    ("跳", POGO),
    ("雪", YETI),
    ("偷", BUNGEE),
    ("梯", LADDER),
    ("篮", CATAPULT),
    ("白", GARGANTUAR),
    ("鬼", IMP),
    ("红", GIGA_GARGANTUAR),
];

// EN abbreviation -> enum.
pub const EN_ABBR: &[(&str, i32)] = &[
    ("regu", ZOMBIE),
    ("flag", FLAG),
    ("cone", CONEHEAD),
    ("pole", POLE_VAULTING),
    ("buck", BUCKETHEAD),
    ("news", NEWSPAPER),
    ("scre", SCREENDOOR),
    ("foot", FOOTBALL),
    ("danc", DANCING),
    ("back", BACKUP_DANCER),
    ("duck", DUCKY_TUBE),
    ("snor", SNORKEL),
    ("zomb", ZOMBONI),
    ("dolp", DOLPHIN_RIDER),
    ("jack", JACK_IN_THE_BOX),
    ("ball", BALLOON),
    ("digg", DIGGER),
    ("pogo", POGO),
    ("yeti", YETI),
    ("bung", BUNGEE),
    ("ladd", LADDER),
    ("cata", CATAPULT),
    ("garg", GARGANTUAR),
    ("imp", IMP),
    ("giga", GIGA_GARGANTUAR),
];

// Types `require:`/`ban:` may name. Newspaper is left out: the emulator can force it
// into a roster regardless of the ban list (seml/refresh/spawn.h).
pub const ACCEPTABLE: &[i32] = &[
    POLE_VAULTING,
    BUCKETHEAD,
    SCREENDOOR,
    FOOTBALL,
    DANCING,
    SNORKEL,
    ZOMBONI,
    DOLPHIN_RIDER,
    JACK_IN_THE_BOX,
    BALLOON,
    DIGGER,
    POGO,
    BUNGEE,
    LADDER,
    CATAPULT,
    GARGANTUAR,
    GIGA_GARGANTUAR,
];

/// Initial spawns in enum order. Backup dancers and imps appear via
/// other zombies. A ducky tube is not an independent spawn.
pub const ALL_TYPES: &[i32] = &[
    ZOMBIE,
    FLAG,
    CONEHEAD,
    POLE_VAULTING,
    BUCKETHEAD,
    NEWSPAPER,
    SCREENDOOR,
    FOOTBALL,
    DANCING,
    SNORKEL,
    ZOMBONI,
    DOLPHIN_RIDER,
    JACK_IN_THE_BOX,
    BALLOON,
    DIGGER,
    POGO,
    YETI,
    BUNGEE,
    LADDER,
    CATAPULT,
    GARGANTUAR,
    GIGA_GARGANTUAR,
];

/// Zombie types the `survive` calculator spawns for a scene: every non-summon
/// type, minus `BUNGEE` (drops onto plants without walking) and the
/// scene's [`banned`] list. `scene` is the *original* code (DE/NE/PE/FE/RE/ME).
pub fn survive_types(scene: &str) -> Vec<i32> {
    let banned = banned(scene);
    ALL_TYPES
        .iter()
        .copied()
        .filter(|t| *t != BUNGEE && !banned.contains(t))
        .collect()
}

/// Banned zombie types per *original* scene code.
pub fn banned(scene: &str) -> &'static [i32] {
    match scene {
        "DE" => &[SNORKEL, DOLPHIN_RIDER],
        "NE" => &[SNORKEL, ZOMBONI, DOLPHIN_RIDER],
        "RE" | "ME" => &[DANCING, SNORKEL, DOLPHIN_RIDER, DIGGER],
        _ => &[], // PE, FE
    }
}

pub fn cn_lookup(abbr: &str) -> Option<i32> {
    CN_ABBR.iter().find(|(k, _)| *k == abbr).map(|(_, v)| *v)
}

pub fn en_lookup(abbr: &str) -> Option<i32> {
    EN_ABBR.iter().find(|(k, _)| *k == abbr).map(|(_, v)| *v)
}

pub fn en_keys() -> Vec<&'static str> {
    EN_ABBR.iter().map(|(k, _)| *k).collect()
}

fn abbreviation(id: i32, table: &[(&str, i32)]) -> String {
    table
        .iter()
        .find(|(_, ty)| *ty == id)
        .map_or_else(|| id.to_string(), |(abbr, _)| (*abbr).to_string())
}

/// CSV uses the Chinese abbreviations regardless of the selected locale.
pub fn name(id: i32) -> String {
    abbreviation(id, CN_ABBR)
}

pub fn name_i18n(id: i32) -> String {
    if rust_i18n::locale().eq_ignore_ascii_case("en") {
        abbreviation(id, EN_ABBR)
    } else {
        name(id)
    }
}
