//! A cohort consists of the zombies making a transition on the same update. Their next
//! transition depends on the actual ice clock, so two cohorts cannot in general be collapsed
//! to the first and last one. In particular, a middle cohort may dodge a freeze while jumping
//! or receive a longer freeze just after leaving the pool.

use super::*;
use crate::positions::{int_x, HitBand, Track};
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
    bands: Vec<Vec<HitBand>>,
}

impl Batch {
    fn new(len: usize, alternate: Option<bool>) -> Self {
        Self {
            alternate,
            x: vec![None; len],
            bands: (0..len).map(|_| Vec::new()).collect(),
        }
    }

    fn endpoints(spawn: (i64, i64), path: impl Fn(Side, i64) -> PoolPath + Sync) -> Self {
        let (fast, slow) = rayon::join(|| path(Side::Fast, spawn.0), || path(Side::Slow, spawn.1));
        let len = fast.len().min(slow.len());
        let mut batch = Self::new(len, None);
        for side in [fast, slow] {
            for (t, (x, y)) in side.into_iter().take(len).enumerate() {
                batch.add_box(t, false, (x, x), y);
            }
        }
        batch
    }

    fn finish(mut self) -> Track {
        while self.x.last().is_some_and(Option::is_none) {
            self.x.pop();
        }
        self.bands.truncate(self.x.len());
        Track {
            x: self.x,
            bands: self.bands,
        }
    }

    fn add(&mut self, t: usize, alternate: bool, x: Bounds) {
        self.add_box(t, alternate, x, (0, 115));
    }

    fn add_box(&mut self, t: usize, alternate: bool, x: Bounds, y: (i32, i32)) {
        if self.alternate.is_none_or(|a| a == alternate) {
            include(&mut self.x[t], x);
            let bands = &mut self.bands[t];
            let (lo, hi) = (int_x(x.0), int_x(x.1));
            if let Some(band) = bands.iter_mut().find(|b| b.y == y) {
                band.x.0 = band.x.0.min(lo);
                band.x.1 = band.x.1.max(hi);
            } else {
                bands.push(HitBand { x: (lo, hi), y });
            }
        }
    }

    fn last(&self) -> usize {
        self.x.len() - 1
    }
}

pub(in crate::positions) fn dc(
    spawn: (i64, i64),
    ice: &[i32],
    land: DcStep,
    swim: Option<DcStep>,
    end: i32,
) -> Track {
    Batch::endpoints(spawn, |side, x| super::dc(side, x, ice, land, swim, end)).finish()
}

pub(in crate::positions) fn track(
    ty: ZombieType,
    spawn: (i64, i64),
    ice: &[i32],
    end: i32,
    alternate: Option<bool>,
) -> Track {
    let len = end.min(MAX_TICKS) as usize + 1;
    let mut batch = if ty == ZombieType::Regular {
        Batch::endpoints(spawn, |side, x| duck(side, x, ice, end, false))
    } else {
        Batch::new(len, alternate)
    };
    match ty {
        ZombieType::Digger => diggers(&mut batch, spawn, ice),
        ZombieType::Flag => flag(&mut batch, spawn.0, ice),
        ZombieType::Regular => regular(&mut batch, spawn, ice),
        _ => swimmers(&mut batch, ty, spawn, ice),
    }
    batch.finish()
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

/// Use the game's f32 arithmetic. A subpixel shift at exit can change
/// a water freeze to a land freeze.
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

    fn advance(&self, s: &mut Sim, phase: &mut f32, slow: bool) {
        s.x = (s.x as f32 - self.step(*phase, slow)) as f64;
        if s.freeze == 0 {
            *phase = (*phase + self.rate * if slow { 0.5 } else { 1.0 }).fract();
        }
    }
}

// At an animation reset the new speed is independent of the old one. Keep
// position bounds per tick and remaining chill: the icy pool can renew it.
#[derive(Default)]
struct Arrivals(std::collections::BTreeMap<(usize, i32), Bounds>);

impl Arrivals {
    fn add(&mut self, t: usize, chill: i32, x: f64) {
        let bounds = self.0.entry((t, chill)).or_insert((x, x));
        bounds.0 = bounds.0.min(x);
        bounds.1 = bounds.1.max(x);
    }

    fn replay(
        &self,
        batch: &mut Batch,
        ice: &[i32],
        side: Side,
        mut run: impl FnMut(&mut Batch, Sim),
    ) {
        for (&(t, chill), &(lo, hi)) in &self.0 {
            if t > batch.last() {
                break;
            }
            let x = if side == Side::Fast { lo } else { hi };
            let mut s = Sim::resume(side, ice, x, t, batch.last());
            s.slow = chill;
            run(batch, s);
        }
    }
}

/// The last land stride can put an interior speed or spawn ahead at entry.
/// Supplement the continuous-speed endpoint paths with both gaits at each
/// whole-tick animation period.
fn regular(batch: &mut Batch, spawn: (i64, i64), ice: &[i32]) {
    if batch.x.iter().flatten().all(|&(x, _)| x >= 680.0) {
        return;
    }
    let ty = ZombieType::Regular;
    let (slow, fast) = zmc::zombie_data(ty).speed;
    let mut starts = Arrivals::default();
    for anim in land_anims(ty) {
        let length = anim.iter().sum::<Num>() * 100 / 47;
        let periods = (length / fast).ceil().to_integer()..=(length / slow).floor().to_integer();
        for speed in [slow, fast].into_iter().chain(periods.map(|p| length / p)) {
            let walk = FixedWalk::new(anim, speed);
            walk_to_pool(batch, &mut starts, spawn, ice, &walk);
        }
    }
    cross_pool(batch, ty, ice, starts);
}

// Up to entry every spawn takes identical steps, shifted by a whole
// number of pixels in the same f32 exponent range.
fn walk_to_pool(
    batch: &mut Batch,
    starts: &mut Arrivals,
    spawn: (i64, i64),
    ice: &[i32],
    walk: &FixedWalk,
) {
    let last = (spawn.1 - spawn.0) as f64;
    for side in [Side::Fast, Side::Slow] {
        let mut s = Sim::new(side, ice, spawn.0 as f64, batch.last() as i32);
        let mut phase = walk.rate;
        let mut first = 0.0;
        while s.running() {
            let up = s.begin(LAND);
            let t = s.u as usize;
            if up.moving {
                while first <= last && s.x + first < 680.0 {
                    let entrant = Sim::resume(side, ice, s.x + first, t, batch.last());
                    enter(batch, starts, entrant, walk, phase);
                    first += 1.0;
                }
                if first > last {
                    break;
                }
                walk.advance(&mut s, &mut phase, up.slowed);
            }
            batch.add(t, false, (s.x + first, s.x + last));
        }
        if s.next == 0 {
            break;
        }
    }
}

fn enter(batch: &mut Batch, starts: &mut Arrivals, mut s: Sim, walk: &FixedWalk, mut phase: f32) {
    let mut pool = Pool::Land;
    let mut depth = 0;
    while s.running() {
        let chill = s.slow;
        let up = s.begin(pool.rules());
        if up.moving {
            let next = pool.advance(&mut s);
            if next == Pool::Swim {
                starts.add(s.u as usize, chill, s.x);
                return;
            }
            depth += pool.depth_step();
            walk.advance(&mut s, &mut phase, up.slowed);
            pool = next;
        }
        batch.add_box(s.u as usize, false, (s.x, s.x), pool.vertical(depth));
    }
}

fn cross_pool(batch: &mut Batch, ty: ZombieType, ice: &[i32], starts: Arrivals) {
    if starts.0.is_empty() {
        return;
    }
    let data = zmc::zombie_data(ty);
    let speeds = [(Side::Fast, data.speed.1), (Side::Slow, data.speed.0)];
    let mut exits = Arrivals::default();
    for (side, speed) in speeds {
        let swim = FixedWalk::new(data.alt_anim.as_deref().expect("swim track"), speed);
        starts.replay(batch, ice, side, |batch, mut s| {
            let mut phase = 0.0;
            while s.running() {
                let up = s.begin(WATER);
                let leaving = up.moving && Pool::Swim.advance(&mut s) != Pool::Swim;
                if up.moving {
                    swim.advance(&mut s, &mut phase, up.slowed);
                }
                batch.add_box(s.u as usize, false, (s.x, s.x), Pool::Swim.vertical(40));
                if leaving {
                    exits.add(s.u as usize + 1, s.slow, s.x);
                    break;
                }
            }
        });
    }
    for anim in land_anims(ty) {
        for (side, speed) in speeds {
            let walk = FixedWalk::new(anim, speed);
            exits.replay(batch, ice, side, |batch, mut s| {
                let mut depth = 40;
                let mut pool = Pool::Leaving(dry_at(s.u + 1, depth, ice) - 1);
                let mut phase = walk.rate * if s.slow > 0 { 0.5 } else { 1.0 };
                while s.running() {
                    let up = s.begin(pool.rules());
                    if up.moving {
                        depth += pool.depth_step();
                        pool = pool.advance(&mut s);
                        walk.advance(&mut s, &mut phase, up.slowed);
                    }
                    if s.int_x() <= edge_x(ty) {
                        batch.x.truncate(s.u as usize);
                        break;
                    }
                    batch.add_box(s.u as usize, false, (s.x, s.x), pool.vertical(depth));
                }
            });
        }
    }
}

fn flag(batch: &mut Batch, spawn: i64, ice: &[i32]) {
    let ty = ZombieType::Flag;
    let data = zmc::zombie_data(ty);
    let walk = FixedWalk::new(land_anims(ty)[0], data.speed.0);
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
    let mut starts = Arrivals::default();
    approach_times(path.len(), ice, batch.last(), |t, moving, walking| {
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
        let s = Sim::resume(Side::Fast, ice, x as f64, t, batch.last());
        enter(batch, &mut starts, s, &walk, phase);
    });
    cross_pool(batch, ty, ice, starts);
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
            batch.add(t, false, x);
            // Facing reverses on the first drilling update. The dirt clips
            // the bottom of the box until the last 20 ticks of the rise.
            for u in t + 1..=(t + 130).min(batch.last()) {
                let remaining = (t + 131 - u) as i32;
                let altitude = if remaining > 40 {
                    let f = (130 - remaining) as f32 / 90.0;
                    -120.0 + 140.0 * (2.0 * f - f * f)
                } else {
                    let f = (30 - remaining).max(0) as f32 / 30.0;
                    20.0 - 20.0 * f * f
                };
                let top = -(altitude.round() as i32);
                let bottom = if remaining > 20 { 115 } else { top + 115 };
                batch.add_box(u, true, x, (top, bottom));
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

// Moving left, a rider behind a faster rider can never set the left edge.
// Keep the symmetric set for the right edge. This preserves the link between
// the jump position and its speed without replaying every speed interval.
#[derive(Clone, Copy)]
struct Rider {
    x: f32,
    speed: f32,
}

#[derive(Clone, Default)]
struct Riders {
    left: Vec<Rider>,
    right: Vec<Rider>,
}

impl Riders {
    fn insert(&mut self, side: Side, rider: Rider) {
        let edge = match side {
            Side::Fast => &mut self.left,
            Side::Slow => &mut self.right,
        };
        let dominates = |a: &Rider, b: &Rider| match side {
            Side::Fast => a.x <= b.x && a.speed >= b.speed,
            Side::Slow => a.x >= b.x && a.speed <= b.speed,
        };
        if !edge.iter().any(|r| dominates(r, &rider)) {
            edge.retain(|r| !dominates(&rider, r));
            edge.push(rider);
        }
    }

    fn advance(&mut self, factor: f32) -> (f32, f32) {
        let step = |r: &mut Rider| {
            r.x = r.x.max(11.0) - r.speed * factor;
            r.x
        };
        (
            self.left.iter_mut().map(step).fold(f32::INFINITY, f32::min),
            self.right
                .iter_mut()
                .map(step)
                .fold(f32::NEG_INFINITY, f32::max),
        )
    }
}

#[derive(Clone, Default)]
struct Approach {
    walking: Option<Bounds>,
    ready: Option<Bounds>,
    riders: Riders,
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
                    include(&mut steps[i].ready, x);
                    if ty == ZombieType::DolphinRider {
                        let rider = |x: f64, f: f64| Rider {
                            x: x as f32 - 70.0,
                            speed: (v * (a + (b - a) * f)) as f32,
                        };
                        steps[i].riders.insert(Side::Fast, rider(x.0, r));
                        steps[i].riders.insert(Side::Slow, rider(x.1, l));
                    }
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
        let entries = &steps[moving];
        for step in entries {
            if let Some(crossing) = step.ready {
                include(&mut jump, crossing);
            }
        }
        if let Some(entry) = jump {
            swim(batch, &mut shore, ty, ice, t, entry, entries);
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
    entry: Bounds,
    entries: &[Approach],
) {
    let dolphin = ty == ZombieType::DolphinRider;
    let ride = start + if dolphin { 282 } else { 119 };
    let mut x = (entry.0 as f32, entry.1 as f32);
    let rate = 0.16f32 / if dolphin { 45.0 } else { 19.0 };
    let mut phase = 0.0f32;
    for t in start..ride.min(batch.x.len()) {
        // Altitude uses the animation before the update. The clip decision
        // for the end-of-tick hit box sees the advanced animation.
        let altitude = if dolphin {
            0.0
        } else {
            x.0 -= 0.2;
            x.1 -= 0.2;
            (phase * 1000.0).trunc() / 1000.0 * 10.0
        };
        phase += rate;
        let top = -altitude.ceil() as i32;
        let height = if phase >= if dolphin { 0.75 } else { 0.8 } {
            125
        } else {
            115
        };
        batch.add_box(t, false, (x.0 as f64, x.1 as f64), (top, top + height));
    }
    if ride >= batch.x.len() {
        return;
    }
    let mut riders = Riders::default();
    let (threshold, offset) = if dolphin {
        for step in entries {
            for &r in &step.riders.left {
                riders.insert(Side::Fast, r);
            }
            for &r in &step.riders.right {
                riders.insert(Side::Slow, r);
            }
        }
        x.0 -= 70.0;
        x.1 -= 70.0;
        (11.0f32, 0.0)
    } else {
        (26.0, 15.0)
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
            x = if dolphin {
                riders.advance(factor)
            } else {
                (x.0 - 0.2 * factor, x.1 - 0.2 * factor)
            };
        }
        let vertical = if dolphin { (0, 125) } else { (-10, 120) };
        batch.add_box(t, dolphin, (x.0 as f64, x.1 as f64), vertical);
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
        let mut exit = Sim::resume(Side::Fast, ice, 0.0, t + 1, batch.last());
        let mut depth = if snorkel { 90 } else { 40 };
        for (u, (&slow, &fast)) in (t..batch.x.len()).zip(lo[1..].iter().zip(&hi[1..])) {
            let x = (
                left - fast as f64 / UNIT as f64,
                right - slow as f64 / UNIT as f64,
            );
            if x.0 as f32 as i32 <= edge {
                batch.x.truncate(u);
                break;
            }
            if u > t && depth > 0 && exit.begin(WATER).moving {
                depth -= if snorkel { 2 } else { 1 };
            }
            let bottom = if snorkel && depth > 0 { 120 } else { 115 };
            batch.add_box(u, snorkel, x, (depth, bottom));
        }
    }
}
