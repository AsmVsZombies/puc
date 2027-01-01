//! Zombie x extremes: the min and max x over every realization (spawn x, speeds, freeze lengths)
//! of a coord/time variant, at one tick or at every tick, for a wave kind and an ice timeline
//! (AvZ effect ticks on the zombie's own wave clock).
//!
//! Land walkers come from the zmc model. Diggers, snorkels and dolphin riders are grouped
//! by the tick of each phase change and merged within each damage box. The dancer's
//! entrance is its moonwalk cut at the first ice or the summon; DC rows are mean ± 5σ.
//!
//! Bounds are approximate. Some paths sample intermediate animation periods
//! or use the shortest and longest possible freeze instead of every duration.

mod chain;
pub use chain::edge_x;

use crate::calc::Wave;
use crate::variants::{Model, Variant};
use crate::zmc::{self, Walk, ZombieType, UNIT};
use chain::{DcStep, Path, Side};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

/// Integer horizontal extent for one vertical hit box, relative to the lane.
/// Only pool and emergence transitions need more than the variant's default box.
pub(crate) struct HitBand {
    pub x: (i32, i32),
    pub y: (i32, i32),
}

pub(crate) struct Sample {
    pub x: (f64, f64),
    pub bands: Vec<HitBand>,
}

/// Per-tick x extremes `(min, max)`; `None` where the row does not apply (before the batch
/// reaches the damage domain, outside the row's phases, after the zombie is gone).
#[derive(Default)]
pub struct Track {
    x: Vec<Option<(f64, f64)>>,
    bands: Vec<Vec<HitBand>>,
}

impl Track {
    pub fn at(&self, t: i32) -> Option<(f64, f64)> {
        usize::try_from(t)
            .ok()
            .and_then(|i| self.x.get(i).copied().flatten())
    }

    /// Entries for ticks `0..len`.
    pub fn ticks(&self) -> &[Option<(f64, f64)>] {
        &self.x
    }

    pub(crate) fn bands(&self, tick: usize) -> &[HitBand] {
        self.bands.get(tick).map_or(&[], Vec::as_slice)
    }
}

/// Spawn x range of a type on a wave (the flag wave uses spawn_hugewave).
pub fn spawn(t: ZombieType, wave: Wave) -> (i64, i64) {
    let z = zmc::zombie_data(t);
    match wave {
        Wave::Normal => z.spawn,
        Wave::Flag => z.spawn_hugewave,
    }
}

/// Ice ticks that reach a zombie of this wave, sorted. The wave's zombies spawn after the plant
/// phase of its tick 0, so an ice at 0 misses them.
fn effective(ice: &[i32]) -> Vec<i32> {
    let mut v: Vec<i32> = ice.iter().copied().filter(|&t| t >= 1).collect();
    v.sort_unstable();
    v.dedup();
    v
}

fn rel(ice: &[i32]) -> Vec<i64> {
    ice.iter().map(|&t| i64::from(t)).collect()
}

fn to_x(spawn: i64, dx: i64) -> f64 {
    (spawn * UNIT - dx) as f64 / UNIT as f64
}

// The game's integer x.
fn int_x(x: f64) -> i32 {
    x as f32 as i32
}

/// x extremes `(min, max)` of a variant at `tick`, or `None` where the row does not apply.
pub fn x_at(v: &Variant, wave: Wave, ice: &[i32], tick: i32) -> Option<(f64, f64)> {
    sample_at(v, wave, ice, tick).map(|s| s.x)
}

pub(crate) fn sample_at(v: &Variant, wave: Wave, ice: &[i32], tick: i32) -> Option<Sample> {
    if !v.has_trajectory(wave) || tick < 0 {
        return None;
    }
    let ice = effective(ice);
    match v.model {
        Model::Walk if animated(v.base) => {
            let info = walk_info(v, wave, &ice, None);
            if tick < info.min_cs || tick > info.end {
                return None;
            }
            let (s0, s1) = spawn(v.base, wave);
            let (lo, hi) = land(v.base).dx_at(&rel(&ice), i64::from(tick));
            Some(Sample {
                x: (to_x(s0, hi), to_x(s1, lo)),
                bands: vec![],
            })
        }
        _ => {
            let mut track = side_track(v, wave, &ice, tick, true);
            let x = track.at(tick)?;
            let bands = track
                .bands
                .get_mut(tick as usize)
                .map(std::mem::take)
                .unwrap_or_default();
            Some(Sample { x, bands })
        }
    }
}

/// x extremes for every tick until the variant is gone. With `bounds = (lo, hi)`, ticks at which
/// the whole batch cannot be inside `[lo, hi]` may be left out (`None`): before the slowest
/// realization is within 3 px of `hi` and after the fastest is 2 px left of `lo`.
pub fn track(v: &Variant, wave: Wave, ice: &[i32], bounds: Option<(i32, i32)>) -> Track {
    if !v.has_trajectory(wave) {
        return Track::default();
    }
    let ice = effective(ice);
    match v.model {
        Model::Walk if animated(v.base) => {
            let info = walk_info(v, wave, &ice, bounds);
            let from = info.min_cs.max(info.from);
            let end = info.end.min(info.cut);
            if end < from {
                return Track::default();
            }
            let d = walk_range(v.base, &ice, from, end);
            let (s0, s1) = spawn(v.base, wave);
            let x = (0..=end)
                .map(|t| {
                    (t >= from).then(|| {
                        let i = (t - d.from) as usize;
                        (to_x(s0, d.hi[i]), to_x(s1, d.lo[i]))
                    })
                })
                .collect();
            Track { x, bands: vec![] }
        }
        Model::Duck if v.base == ZombieType::Regular => {
            let t_end = bounds.map_or(i32::MAX, |(lo, _)| duck_cut(v, wave, &ice, lo));
            side_track(v, wave, &ice, t_end, true)
        }
        _ => side_track(v, wave, &ice, i32::MAX, true),
    }
}

// The pool-lane walk is long and costly; stop it once the top-speed realization (at or behind the
// fastest side) is 5 px left of `lo`.
fn duck_cut(v: &Variant, wave: Wave, ice: &[i32], lo: i32) -> i32 {
    let p = chain::duck(Side::Fast, spawn(v.base, wave).0, ice, i32::MAX, true);
    p.iter()
        .position(|&(x, _)| x < lo as f64 - 5.0)
        .map_or(i32::MAX, |i| i as i32)
}

/// x extremes of a variant's motion at `tick`, without the row's limits (damage-domain arrival,
/// phases, explosions); `None` once a realization is gone.
pub fn x_motion(v: &Variant, wave: Wave, ice: &[i32], tick: i32) -> Option<(f64, f64)> {
    if !v.has_trajectory(wave) || tick < 0 {
        return None;
    }
    let ice = effective(ice);
    match v.model {
        Model::Walk if animated(v.base) => {
            let (s0, s1) = spawn(v.base, wave);
            let (lo, hi) = land(v.base).dx_at(&rel(&ice), i64::from(tick));
            Some((to_x(s0, hi), to_x(s1, lo)))
        }
        _ => side_track(v, wave, &ice, tick, false).at(tick),
    }
}

/// Walked distance extremes `(min, max)` in px of a land walker after `tick` updates.
pub fn walked(t: ZombieType, ice: &[i32], tick: i32) -> (f64, f64) {
    let (lo, hi) = land(t).dx_at(&rel(&effective(ice)), i64::from(tick));
    (lo as f64 / UNIT as f64, hi as f64 / UNIT as f64)
}

/// Gargantuar x range at `tick` as the game's f32. Ice ticks outside `1..=tick` do nothing.
pub fn garg_x(ice: &[i32], tick: i32) -> (f32, f32) {
    let ice: Vec<i32> = effective(ice).into_iter().filter(|&t| t <= tick).collect();
    let key = (ice, tick);
    if let Some(&hit) = GARG.lock().unwrap().get(&key) {
        return hit;
    }
    let d = zmc::zombie_data(ZombieType::Gargantuar);
    let (lo, hi) = land(ZombieType::Gargantuar).dx_at(&rel(&key.0), i64::from(tick));
    let r = (to_x(d.spawn.0, hi) as f32, to_x(d.spawn.1, lo) as f32);
    let mut c = GARG.lock().unwrap();
    if c.len() >= GARG_CAP {
        c.clear();
    }
    c.insert(key, r);
    r
}

// Process-wide so a long-running MCP server also reuses results; bounded.
type GargCache = HashMap<(Vec<i32>, i32), (f32, f32)>;
static GARG: LazyLock<Mutex<GargCache>> = LazyLock::new(|| Mutex::new(HashMap::new()));
const GARG_CAP: usize = 4096;

// Constant-speed land walkers are replayed in f32 (`chain::constant`) instead.
fn animated(t: ZombieType) -> bool {
    !matches!(
        zmc::zombie_data(t).movement_type,
        zmc::MovementType::Constant
    )
}

fn land(t: ZombieType) -> Walk {
    Walk::land(t).expect("zmc land walker")
}

// Types that walk identically share one cache entry.
fn motion(t: ZombieType) -> ZombieType {
    use ZombieType::*;
    match t {
        Conehead | Buckethead | ScreenDoor => Regular,
        GigaGargantuar => Gargantuar,
        x => x,
    }
}

/// Walked-distance extremes for ticks `from..from + lo.len()`.
struct Dx {
    from: i32,
    lo: Vec<i64>,
    hi: Vec<i64>,
}

// Most recently used last; small because one all-ticks walk can be ~100 kB.
type WalkCache = Vec<(ZombieType, Vec<i32>, Arc<Dx>)>;
static WALKS: LazyLock<Mutex<WalkCache>> = LazyLock::new(|| Mutex::new(Vec::new()));
const WALKS_CAP: usize = 8;

fn walk_range(t: ZombieType, ice: &[i32], from: i32, to: i32) -> Arc<Dx> {
    let m = motion(t);
    {
        let mut c = WALKS.lock().unwrap();
        if let Some(i) = c.iter().position(|(k, i, d)| {
            *k == m && i == ice && d.from <= from && d.from + d.lo.len() as i32 > to
        }) {
            let e = c.remove(i);
            let d = e.2.clone();
            c.push(e);
            return d;
        }
    }
    let (lo, hi) = land(m).dx_range(&rel(ice), i64::from(from), i64::from(to));
    let d = Arc::new(Dx { from, lo, hi });
    let mut c = WALKS.lock().unwrap();
    if c.len() >= WALKS_CAP {
        c.remove(0);
    }
    c.push((m, ice.to_vec(), d.clone()));
    d
}

struct WalkInfo {
    /// First tick at which the fastest realization is in the damage domain.
    min_cs: i32,
    /// Last tick before the fastest realization reaches the house (or every jack exploded).
    end: i32,
    /// First tick at which the fastest realization is more than 2 px left of the caller's `lo`.
    cut: i32,
    /// First tick at which the slowest realization is within 3 px of the caller's `hi`.
    from: i32,
}

// From the fastest / slowest single realization (top / bottom speed, shortest / longest
// freezes); cheap at any length.
fn walk_info(v: &Variant, wave: Wave, ice: &[i32], bounds: Option<(i32, i32)>) -> WalkInfo {
    let w = land(v.base);
    let (s0, s1) = spawn(v.base, wave);
    let edge = chain::edge_x(v.base);
    let r = rel(ice);
    let mut t_end: i64 = 2048;
    let (p, end) = loop {
        let p = w.dx_path(&r, t_end, true);
        if let Some(i) = p.iter().position(|&d| int_x(to_x(s0, d)) <= edge) {
            break (p, i as i32 - 1);
        }
        if t_end >= 1 << 16 {
            break (p, t_end as i32);
        }
        t_end *= 2;
    };
    let min_cs = p
        .iter()
        .position(|&d| int_x(to_x(s0, d)) <= v.dmg_range.1)
        .map_or(end + 1, |i| i as i32);
    let cut = bounds
        .and_then(|(lo, _)| p.iter().position(|&d| to_x(s0, d) < lo as f64 - 2.0))
        .map_or(i32::MAX, |i| i as i32);
    let from = match bounds {
        Some((_, hi)) => w
            .dx_path(&r, i64::from(end.max(0)), false)
            .iter()
            .position(|&d| to_x(s1, d) <= hi as f64 + 3.0)
            .map_or(end + 1, |i| i as i32),
        None => 0,
    };
    let end = if v.base == ZombieType::JackInTheBox {
        end.min(jack_end(ice))
    } else {
        end
    };
    WalkInfo {
        min_cs,
        end,
        cut,
        from,
    }
}

/// Last tick before the latest jack-in-the-box explosion: its countdown is
/// 2·⌊distance / speed⌋ (distance up to 749, speed from 0.66) and pauses while frozen.
fn jack_end(ice: &[i32]) -> i32 {
    let n = (749.0f32 / 0.66f32) as i32 * 2;
    chain::unfrozen_tick(Side::Slow, ice, n) - 1
}

// The dancer stands still from the summon until it starts dancing forward, at the earliest
// 242 ticks after the earliest summon (countdown 300).
const DANCING_END: i32 = 300 + 242 - 1;
// Last moonwalk update for the shortest / longest summon countdown (300..=311).
const DANCING_STOP: (i64, i64) = (299, 310);

// DC per-tick displacement (px) by state: walking (walk / walk2), dancing, swimming.
const DC_WALK: DcStep = DcStep {
    mean: 0.179647,
    sd: 0.025115,
    min: 0.23 * 0.57665,
    max: 0.37 * 0.62100,
};
const DC_DANCE: DcStep = DcStep {
    mean: 0.123684,
    sd: 0.016662,
    min: 0.23 * 0.41228,
    max: 0.37 * 0.41228,
};
const DC_SWIM: DcStep = DcStep {
    mean: 0.166482,
    sd: 0.022428,
    min: 0.23 * 0.55494,
    max: 0.37 * 0.55494,
};

// Keep damage-domain and phase filtering out of raw motion queries.
fn side_track(v: &Variant, wave: Wave, ice: &[i32], t_end: i32, filtered: bool) -> Track {
    let spawn = spawn(v.base, wave);
    let phases = |alt| chain::cohort::track(v.base, spawn, ice, t_end, filtered.then_some(alt));
    let mut track = match v.model {
        Model::Snorkel { ashore } => phases(ashore),
        Model::Dolphin { swimming } => phases(swimming),
        Model::Digger { returning } => phases(returning),
        Model::Duck => chain::cohort::track(v.base, spawn, ice, t_end, None),
        Model::Zomboni => pair(spawn, |side, x| chain::zomboni(side, x, t_end)),
        Model::Dc { pool } => {
            let land = if v.base == ZombieType::DCSlow {
                DC_DANCE
            } else {
                DC_WALK
            };
            chain::cohort::dc(spawn, ice, land, pool.then_some(DC_SWIM), t_end)
        }
        Model::Dancing => pair(spawn, |side, x| dancing(side, x, ice, t_end)),
        Model::Walk => pair(spawn, |side, x| {
            chain::constant(v.base, side, x, ice, t_end)
        }),
        Model::Hypothetical => unreachable!("no natural trajectory"),
    };
    if filtered {
        for x in &mut track.x {
            if x.is_some_and(|(lo, _)| int_x(lo) <= v.dmg_range.1) {
                break;
            }
            *x = None;
        }
    }
    track
}

fn pair(spawn: (i64, i64), run: impl Fn(Side, i64) -> Path + Sync) -> Track {
    let (f, s) = rayon::join(|| run(Side::Fast, spawn.0), || run(Side::Slow, spawn.1));
    Track {
        x: f.into_iter()
            .zip(s)
            .map(|(a, b)| Some((a.min(b), a.max(b))))
            .collect(),
        bands: vec![],
    }
}

// The dancer's moonwalk has one speed and is stopped for good by the first freeze (its
// animation rate stays 0) or by the summon.
fn dancing(side: Side, x0: i64, ice: &[i32], t_end: i32) -> Path {
    let t_end = t_end.min(DANCING_END) as i64;
    let stop = match side {
        Side::Fast => DANCING_STOP.1,
        Side::Slow => DANCING_STOP.0,
    };
    let stop = ice.first().map_or(stop, |&i| stop.min(i64::from(i) - 1));
    let (lo, hi) = land(ZombieType::Dancing).dx_all(&[], stop.max(0));
    let d = if side == Side::Fast { hi } else { lo };
    (0..=t_end)
        .map(|t| to_x(x0, d[t.min(stop.max(0)) as usize]))
        .collect()
}
