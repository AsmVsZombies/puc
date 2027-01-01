//! A cohort consists of the zombies making a transition on the same update. Their next
//! transition depends on the actual ice clock, so two cohorts cannot in general be collapsed
//! to the first and last one. In particular, a middle cohort may dodge a freeze while jumping
//! or receive a longer freeze just after leaving the pool.

use super::*;
use crate::positions::Track;
use std::collections::HashMap;

type Bounds = (f64, f64);

fn include(slot: &mut Option<Bounds>, (lo, hi): Bounds) {
    *slot = Some(match *slot {
        Some((a, b)) => (lo.min(a), hi.max(b)),
        None => (lo, hi),
    });
}

struct Batch {
    /// The requested state (false = regular, true = alternate). Motion queries request both.
    alternate: Option<bool>,
    x: Vec<Option<Bounds>>,
}

impl Batch {
    fn add(&mut self, t: usize, alternate: bool, x: Bounds) {
        if self.alternate.is_none_or(|a| a == alternate) {
            include(&mut self.x[t], x);
        }
    }

    fn last(&self) -> usize {
        self.x.len() - 1
    }
}

pub(in crate::positions) fn track(
    ty: ZombieType,
    spawn: (i64, i64),
    ice: &[i32],
    end: i32,
    alternate: Option<bool>,
) -> Track {
    let mut batch = Batch {
        alternate,
        x: vec![None; end.min(MAX_TICKS) as usize + 1],
    };
    match ty {
        ZombieType::Digger => diggers(&mut batch, spawn, ice),
        ZombieType::Flag => flag(&mut batch, spawn.0, ice),
        _ => swimmers(&mut batch, ty, spawn, ice),
    }
    while batch.x.last().is_some_and(Option::is_none) {
        batch.x.pop();
    }
    Track { x: batch.x }
}

// A land freeze can last any whole number of updates between its ends. Consequently
// the reachable numbers of moving updates always form an interval. Keep the interval
// before this tick's movement (eligible to change phase) and after it (still walking).
fn approach_times(
    len: usize,
    ice: &[i32],
    end: usize,
    mut visit: impl FnMut(usize, std::ops::Range<usize>, std::ops::Range<usize>),
) {
    let mut fast = Sim::new(Side::Fast, ice, 0.0, end as i32);
    let mut slow = Sim::new(Side::Slow, ice, 0.0, end as i32);
    let (mut lo, mut hi) = (0, 1);
    for t in 1..=end {
        let before = if fast.begin(LAND).moving {
            let before = lo..hi.min(len);
            hi += 1;
            before
        } else {
            0..0
        };
        lo += usize::from(slow.begin(LAND).moving);
        visit(t, before, lo..hi.min(len));
        if lo == len {
            break;
        }
    }
}

/// A flag has a single speed and animation. Advance its phase and position in f32 like the
/// game: even a subpixel shift in the exit tick can change a water freeze to a land one.
struct FixedWalk {
    steps: Vec<f32>,
    rate: f32,
}

impl FixedWalk {
    fn new(anim: &[Num], speed: Num) -> Self {
        let float = |x: &Num| *x.numer() as f32 / *x.denom() as f32;
        let frames = (anim.len() + 1) as f32;
        let distance = anim.iter().sum::<Num>();
        let fps = frames / float(&distance) * float(&speed) * 47.0;
        Self {
            steps: anim.iter().map(|x| float(x) * 0.01 * fps).collect(),
            rate: fps * 0.01 / frames,
        }
    }

    fn step(&self, phase: f32, slow: bool) -> f32 {
        let i = (phase * self.steps.len() as f32) as usize;
        self.steps[i] * if slow { 0.5 } else { 1.0 }
    }
}

fn flag(batch: &mut Batch, spawn: i64, ice: &[i32]) {
    let ty = ZombieType::Flag;
    let data = zmc::zombie_data(ty);
    let walk = FixedWalk::new(land_anims(ty)[0], data.speed.0);
    let swim = FixedWalk::new(data.alt_anim.as_deref().expect("swim track"), data.speed.0);
    let mut phase = walk.rate;
    let mut x = spawn as f32;
    let mut path = vec![x];
    while x >= 680.0 && path.len() <= batch.last() {
        let slow = ice.first().is_some_and(|&i| path.len() >= i as usize);
        x -= walk.step(phase, slow);
        phase = (phase + walk.rate * if slow { 0.5 } else { 1.0 }).fract();
        path.push(x);
    }
    batch.add(0, false, (spawn as f64, spawn as f64));
    approach_times(path.len(), ice, batch.last(), |t, moving, walking| {
        if t > batch.last() {
            return;
        }
        if !walking.is_empty() {
            batch.add(
                t,
                false,
                (path[walking.end - 1] as f64, path[walking.start] as f64),
            );
        }
        if !moving.contains(&(path.len() - 1)) {
            return;
        }
        // A middle freeze length can put the flag at the edge while the pool is still
        // icy. Replay each actual entry tick, including the renewed chill in that case.
        let sides: &[Side] = if ice.last().is_some_and(|&i| i > t as i32) {
            &[Side::Fast, Side::Slow]
        } else {
            &[Side::Fast]
        };
        for &side in sides {
            let mut s = Sim::resume(side, ice, x as f64, t, batch.last());
            let mut pool = Pool::Land;
            let mut phase = phase;
            while s.running() {
                let up = s.begin(pool.rules());
                if up.moving {
                    let next = pool.advance(&mut s);
                    let anim = if next == Pool::Swim || pool == Pool::Swim {
                        &swim
                    } else {
                        &walk
                    };
                    if next == Pool::Swim && pool != next {
                        phase = 0.0;
                    }
                    s.x = (s.x as f32 - anim.step(phase, up.slowed)) as f64;
                    let rate = if pool == Pool::Swim && pool != next {
                        phase = 0.0;
                        walk.rate
                    } else {
                        anim.rate
                    };
                    if s.freeze == 0 {
                        phase = (phase + rate * if up.slowed { 0.5 } else { 1.0 }).fract();
                    }
                    pool = next;
                }
                if s.int_x() <= edge_x(ty) {
                    batch.x.truncate(s.u as usize);
                    break;
                }
                batch.add(s.u as usize, false, (s.x, s.x));
            }
        }
    });
}

// The digger crosses x < 10 after a constant-speed move. It starts drilling on the next
// update and stays immune to ice through the 130-update drill. Each possible crossing tick
// gives a separate cohort that can be caught by a different first ice after emerging.
fn diggers(batch: &mut Batch, spawn: (i64, i64), ice: &[i32]) {
    let data = zmc::zombie_data(ZombieType::Digger);
    let (v_min, v_max) = data.speed;
    let slow = *v_min.numer() as f32 / *v_min.denom() as f32;
    let fast = *v_max.numer() as f32 / *v_max.denom() as f32;
    let (mut left, mut right) = (spawn.0 as f32, spawn.1 as f32);
    let mut emerged = Vec::new();
    for t in 0..=batch.last() {
        if right >= 10.0 {
            batch.add(t, false, (left.max(10.0) as f64, right as f64));
        }
        if left < 10.0 {
            // A crossing is at most one dig step past 10. Limit the step by the farthest
            // spawn still able to be at x >= 10 on the previous tick.
            let step = fast.min((spawn.1 - 10) as f32 / (t - 1) as f32);
            let x = (
                left.max(10.0 - step) as f64,
                right.min(10.0f32.next_down()) as f64,
            );
            for u in t..=(t + 130).min(batch.last()) {
                batch.add(u, false, x);
            }
            if t + 131 <= batch.last() {
                emerged.push((t + 131, x));
            }
        }
        if right < 10.0 {
            break;
        }
        left -= fast;
        right -= slow;
    }

    if batch.alternate == Some(false) || emerged.is_empty() {
        return;
    }
    let speed = Num::new(12, 100);
    let anim = data.alt_anim.as_deref().expect("digger walk track");
    let walk = anim_walk(&[anim], (speed, speed), LAND, 0);
    let mut cached = None;
    for (start, x) in emerged {
        if start > batch.last() {
            break;
        }
        // The first dizzy update still sees an immune zombie in the plant phase.
        let active = &ice[ice.partition_point(|&i| i <= start as i32)..];
        let sides: &[Side] = if active.is_empty() {
            &[Side::Fast]
        } else {
            &[Side::Fast, Side::Slow]
        };
        for &side in sides {
            let mut sim = Sim::new(side, active, 0.0, batch.last() as i32);
            sim.u = start as i32;
            batch.add(start, true, x);
            let mut dizzy = 2;
            let first = loop {
                if !sim.running() {
                    break None;
                }
                let up = sim.begin(LAND);
                if up.moving {
                    if dizzy >= 700 {
                        break Some(sim.u as usize);
                    }
                    dizzy += if up.slowed { 1 } else { 2 };
                }
                batch.add(sim.u as usize, true, x);
            };
            let Some(first) = first else { continue };
            let trajectory;
            let dx = if active.is_empty() {
                cached.get_or_insert_with(|| walk.dx_path(&[], batch.x.len() as i64, true))
            } else {
                let ice: Vec<_> = active.iter().map(|&t| i64::from(t - sim.u + 1)).collect();
                trajectory = walk.dx_path(&ice, (batch.x.len() - first) as i64, side == Side::Fast);
                &trajectory
            };
            for (t, &d) in (first..batch.x.len()).zip(&dx[1..]) {
                let d = d as f64 / UNIT as f64;
                if (x.1 + d) as f32 > 850.0 {
                    batch.x.truncate(t);
                    break;
                }
                batch.add(t, true, (x.0 + d, x.1 + d));
            }
        }
    }
}

// A landing retains its crossing speed on a dolphin. The snorkel uses only x.
#[derive(Clone, Copy)]
struct Crossing {
    x: Bounds,
    speed: Bounds,
}

fn merge(slot: &mut Option<Crossing>, value: Crossing) {
    if let Some(old) = slot {
        old.x.0 = old.x.0.min(value.x.0);
        old.x.1 = old.x.1.max(value.x.1);
        old.speed.0 = old.speed.0.min(value.speed.0);
        old.speed.1 = old.speed.1.max(value.speed.1);
    } else {
        *slot = Some(value);
    }
}

#[derive(Clone, Copy, Default)]
struct Approach {
    walking: Option<Bounds>,
    ready: Option<Crossing>,
}

// Index the approach by moving updates. The first chill outlasts even the slowest approach,
// so all moving updates after the first ice are at half animation rate. An interval of
// speeds reads the same frames. Interpolate its displacement to split it at the exact
// integer spawn positions where an individual first crosses x < 721.
fn approach(ty: ZombieType, spawn: (i64, i64), ice: &[i32], end: usize) -> Vec<Approach> {
    let d = zmc::zombie_data(ty);
    let v = *d.speed.0.numer() as f64 / *d.speed.0.denom() as f64;
    let walk = anim_walk(&land_anims(ty), d.speed, UNFREEZABLE, 2);
    let first = ice.first().map_or(i64::MAX, |&i| i64::from(i));
    let cap = (end as i64).min(1024);
    let path = walk.dx_path(&[first], cap, false);
    let count = path
        .iter()
        .position(|&d| d > (spawn.1 - 721) * UNIT)
        .map_or(cap, |i| (i as i64 + 8).min(cap));
    let normal = (first - 1).min(count);
    let mut steps = vec![Approach::default(); count as usize + 1];
    steps[0].walking = Some((spawn.0 as f64, spawn.1 as f64));
    walk.visit_speeds(normal, count - normal, |a, b, slow, fast| {
        for i in 1..steps.len() {
            let s0 = spawn.0.max(721 + (slow[i - 1] + UNIT - 1) / UNIT);
            if s0 > spawn.1 {
                break;
            }
            let diff = (fast[i] - slow[i]) as f64;
            let at = |s: i64, f: f64| s as f64 - (slow[i] as f64 + diff * f) / UNIT as f64;
            let last = |s: i64| {
                let remaining = (s - 721) * UNIT - slow[i - 1];
                let width = fast[i - 1] - slow[i - 1];
                if remaining >= width {
                    1.0
                } else {
                    remaining as f64 / width as f64
                }
            };
            include(&mut steps[i].walking, (at(s0, last(s0)), at(spawn.1, 0.0)));
            let s1 = spawn.1.min(721 + (fast[i] - 1) / UNIT);
            for s in s0..=s1 {
                let lower = (s - 721) * UNIT - slow[i];
                let l = if lower < 0 { 0.0 } else { lower as f64 / diff };
                let r = last(s);
                if l <= r {
                    let x = (at(s, r), at(s, l).min(721.0f32.next_down() as f64));
                    let speed = (v * (a + (b - a) * l), v * (a + (b - a) * r));
                    merge(&mut steps[i].ready, Crossing { x, speed });
                }
            }
        }
    });
    steps
}

fn swimmers(batch: &mut Batch, ty: ZombieType, spawn: (i64, i64), ice: &[i32]) {
    let steps = approach(ty, spawn, ice, batch.last());
    let mut shore = vec![None; batch.x.len()];
    batch.add(0, false, steps[0].walking.unwrap());
    approach_times(steps.len(), ice, batch.last(), |t, moving, walking| {
        let mut jump = None;
        for step in &steps[moving] {
            if let Some(crossing) = step.ready {
                merge(&mut jump, crossing);
            }
        }
        if let Some(entry) = jump {
            swim(batch, &mut shore, ty, ice, t, entry);
        }
        for step in &steps[walking] {
            if let Some(x) = step.walking {
                batch.add(t, false, x);
            }
        }
    });
    ashore(batch, ty, ice, &shore);
}

// The game tests the previous integer x before movement. A crossing remains in its old
// state until the next moving update, including an ice that hits exactly at the boundary.
fn swim(
    batch: &mut Batch,
    shore: &mut [Option<Bounds>],
    ty: ZombieType,
    ice: &[i32],
    start: usize,
    entry: Crossing,
) {
    let dolphin = ty == ZombieType::DolphinRider;
    let ride = start + if dolphin { 282 } else { 119 };
    let mut x = (entry.x.0 as f32, entry.x.1 as f32);
    for t in start..ride.min(batch.x.len()) {
        if !dolphin {
            x.0 -= 0.2;
            x.1 -= 0.2;
        }
        batch.add(t, false, (x.0 as f64, x.1 as f64));
    }
    if ride >= batch.x.len() {
        return;
    }
    let (v, threshold, offset) = if dolphin {
        x.0 -= 70.0;
        x.1 -= 70.0;
        (entry.speed, 11.0f32, 0.0)
    } else {
        ((0.2, 0.2), 26.0, 15.0)
    };
    // Ice can chill the jump but cannot freeze it. The first ride update is still
    // in the jump phase when the plant acts.
    let mut sim = Sim::resume(Side::Fast, ice, 0.0, ride, batch.last());
    for (t, landing) in shore.iter_mut().enumerate().skip(ride) {
        let up = sim.begin(if t == ride { UNFREEZABLE } else { WATER });
        if up.moving {
            if x.0 < threshold {
                include(
                    landing,
                    (
                        (x.0 - offset) as f64,
                        (x.1.min(threshold.next_down()) - offset) as f64,
                    ),
                );
                if x.1 < threshold {
                    break;
                }
                x.0 = threshold;
            }
            let factor = if up.slowed { 0.4 } else { 1.0 };
            x.0 -= v.1 as f32 * factor;
            x.1 -= v.0 as f32 * factor;
        }
        batch.add(t, dolphin, (x.0 as f64, x.1 as f64));
    }
}

// Once ashore the speed and animation are redrawn independently. Cohorts with the same
// relative ice timeline then have identical displacement tracks. Stop the entire batch
// when the first individual reaches the house, even when querying the swimming row.
fn ashore(batch: &mut Batch, ty: ZombieType, ice: &[i32], shore: &[Option<Bounds>]) {
    let Some(first) = shore.iter().position(Option::is_some) else {
        return;
    };
    let snorkel = ty == ZombieType::Snorkel;
    let mut walk = anim_walk(&land_anims(ty), zmc::zombie_data(ty).speed, LAND, 0);
    let edge = edge_x(ty);
    let mut tracks = HashMap::new();
    for (t, &start) in shore.iter().enumerate().skip(first) {
        if t >= batch.x.len() {
            break;
        }
        let Some((left, right)) = start else { continue };
        let dry = dry_at(t as i32 + 1, if snorkel { 45 } else { 40 }, ice);
        let i = ice.partition_point(|&u| u < t as i32);
        let mut rel = Vec::new();
        if i > 0 {
            let past = i64::from(ice[i - 1]) + 1 - t as i64;
            if past + 1998 > 0 {
                rel.push(past);
            }
        }
        let wet = ice[i..].iter().take_while(|&&u| u < dry).count();
        rel.extend(
            ice[i..]
                .iter()
                .take_while(|&&u| u <= batch.last() as i32)
                .map(|&u| i64::from(u) + 1 - t as i64),
        );
        let (lo, hi) = tracks.entry((rel, wet)).or_insert_with_key(|(rel, _)| {
            walk.in_pool(1..=i64::from(dry) - t as i64);
            let n = (batch.x.len() - t) as i64;
            let path = walk.dx_path(rel, n, true);
            let len = path
                .iter()
                .position(|&d| (left - d as f64 / UNIT as f64) as f32 as i32 <= edge)
                .map_or(n, |i| i as i64);
            walk.dx_all(rel, len)
        });
        for (u, (&slow, &fast)) in (t..batch.x.len()).zip(lo[1..].iter().zip(&hi[1..])) {
            let x = (
                left - fast as f64 / UNIT as f64,
                right - slow as f64 / UNIT as f64,
            );
            if x.0 as f32 as i32 <= edge {
                batch.x.truncate(u);
                break;
            }
            batch.add(u, snorkel, x);
        }
    }
}
