//! Multi-phase motion. The walkers with distinct damage boxes use separate cohorts.
//! Pool walkers keep their depth with their position through each change of gait.

pub(super) mod cohort;

use crate::zmc::{self, IceRules, Num, Walk, ZombieType, UNIT};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Side {
    Fast,
    Slow,
}

/// One side's position after each update. The side leaves the board after the last.
pub type Path = Vec<f64>;

#[derive(Clone, Copy)]
struct Rules {
    freeze: bool,
    slow: bool,
    water: bool,
}

const LAND: Rules = Rules {
    freeze: true,
    slow: true,
    water: false,
};
const WATER: Rules = Rules {
    freeze: true,
    slow: true,
    water: true,
};
// Slowed but not frozen (jumps into the pool); the jump itself ignores the slowdown.
const UNFREEZABLE: Rules = Rules {
    freeze: false,
    slow: true,
    water: false,
};
const IMMUNE: Rules = Rules {
    freeze: false,
    slow: false,
    water: false,
};

impl Rules {
    fn zmc(self) -> IceRules {
        IceRules {
            freeze_immune: !self.freeze,
            chill_immune: !self.slow,
            water: self.water,
        }
    }
}

/// Last x (integer, truncated) at which a zombie is still on the board: at or below it the
/// zombie reaches the house (Zombie::CheckForBoardEdge).
pub const fn edge_x(t: ZombieType) -> i32 {
    use ZombieType::*;
    match t {
        Gargantuar | GigaGargantuar | PoleVaulting => -150,
        Catapult | Football | Zomboni => -175,
        Dancing | Snorkel => -130,
        _ => -100,
    }
}

const MAX_TICKS: i32 = 30000;

/// One side of a walker, stepped one update at a time.
struct Sim<'a> {
    side: Side,
    ice: &'a [i32],
    next: usize,
    freeze: i32,
    slow: i32,
    u: i32,
    x: f64,
    t_end: i32,
    /// Ices that reached the zombie (immune phases drop theirs).
    applied: Vec<i32>,
    out: Path,
}

/// Per-update countdown result.
struct Upd {
    /// Action timers run (not frozen at the start of the update).
    timer: bool,
    moving: bool,
    slowed: bool,
}

impl<'a> Sim<'a> {
    fn new(side: Side, ice: &'a [i32], x: f64, t_end: i32) -> Sim<'a> {
        Sim {
            side,
            ice,
            next: 0,
            freeze: 0,
            slow: 0,
            u: 0,
            x,
            t_end: t_end.min(MAX_TICKS),
            applied: vec![],
            out: vec![x],
        }
    }

    /// Start an unfrozen phase with the chill left by the most recent ice.
    fn resume(side: Side, ice: &'a [i32], x: f64, first: usize, end: usize) -> Self {
        let mut sim = Self::new(side, ice, x, end as i32);
        sim.u = first as i32 - 1;
        sim.next = ice.partition_point(|&i| i <= sim.u);
        if sim.next > 0 {
            sim.slow = (ice[sim.next - 1] + 1999 - sim.u).max(0);
        }
        sim
    }

    fn running(&self) -> bool {
        self.u < self.t_end
    }

    // Ice in this update's plant phase, then the zombie-phase countdowns.
    fn begin(&mut self, r: Rules) -> Upd {
        self.u += 1;
        while self.next < self.ice.len() && self.ice[self.next] <= self.u {
            if self.ice[self.next] == self.u && r.slow {
                self.applied.push(self.u);
                let had = self.slow > 0 || self.freeze > 0;
                self.slow = 2000;
                if r.freeze {
                    self.freeze = match (r.water, had, self.side) {
                        (true, _, _) => 300,
                        (false, false, Side::Fast) => 400,
                        (false, false, Side::Slow) => 600,
                        (false, true, Side::Fast) => 300,
                        (false, true, Side::Slow) => 400,
                    };
                }
            }
            self.next += 1;
        }
        let timer = self.freeze == 0;
        if self.freeze > 0 {
            self.freeze -= 1;
        }
        if self.slow > 0 {
            self.slow -= 1;
        }
        Upd {
            timer,
            moving: self.freeze == 0,
            slowed: self.slow > 0,
        }
    }

    // Ice timeline of a walk whose first update is `u0`: the ices that reached the zombie before
    // it, then every later one.
    fn leg_ice(&self, u0: i32) -> Vec<i32> {
        let mut v: Vec<i32> = self.applied.iter().copied().filter(|&i| i < u0).collect();
        v.extend(self.ice.iter().copied().filter(|&i| i >= u0));
        v
    }

    fn int_x(&self) -> i32 {
        self.x as f32 as i32
    }

    // Constant-speed move in f32: x -= dx (× 0.4 when slowed and the phase is slowable).
    fn constant(&mut self, dx: f32, slowable: bool, slowed: bool) {
        let step = if slowable && slowed {
            (dx as f64 * 0.4000000059604645) as f32
        } else {
            dx
        };
        self.x = (self.x as f32 - step) as f64;
    }
}

/// An animated walk of the zmc model whose first update is `u0`, starting at `x0`.
struct ZmcLeg {
    walk: Walk,
    rel: Vec<i64>,
    u0: i32,
    x0: f64,
    d: Vec<i64>,
    fast: bool,
}

impl ZmcLeg {
    /// The leg is computed up to the walk past `stop` (one realization, plus a margin) or the
    /// sim's last update, since the all-ticks cost grows steeply with the length.
    fn new(walk: Walk, s: &Sim, u0: i32, stop: f64) -> ZmcLeg {
        let ice = s.leg_ice(u0);
        let rel: Vec<i64> = ice.iter().map(|&i| i64::from(i - u0 + 1)).collect();
        let fast = s.side == Side::Fast;
        let cap = i64::from(s.t_end - u0 + 2).max(1);
        let need = (stop - s.x).abs() * UNIT as f64;
        let mut len: i64 = 256;
        let len = loop {
            let p = walk.dx_path(&rel, len.min(cap), fast);
            if let Some(i) = p.iter().position(|&d| d as f64 >= need) {
                break (i as i64 + 64).min(cap);
            }
            if len >= cap {
                break cap;
            }
            len *= 2;
        };
        let mut leg = ZmcLeg {
            walk,
            rel,
            u0,
            x0: s.x,
            d: vec![],
            fast,
        };
        leg.extend(len);
        leg
    }

    fn extend(&mut self, len: i64) {
        let (lo, hi) = self.walk.dx_all(&self.rel, len);
        self.d = if self.fast { hi } else { lo };
    }

    // Position after update u (u >= u0 - 1).
    fn x(&mut self, u: i32) -> f64 {
        let i = (u - self.u0 + 1) as usize;
        if i >= self.d.len() {
            let len = (self.d.len() as i64 * 5 / 4).max(i as i64 + 64);
            self.extend(len);
        }
        self.x0 - self.d[i] as f64 / UNIT as f64
    }
}

fn side_speed((a, b): (Num, Num), side: Side) -> f32 {
    let v = if side == Side::Fast { b } else { a };
    *v.numer() as f32 / *v.denom() as f32
}

fn anim_walk(anims: &[&[Num]], speed: (Num, Num), r: Rules, c0: i64) -> Walk {
    Walk::animation(anims, speed, r.zmc(), c0)
}

fn land_anims(t: ZombieType) -> Vec<&'static [Num]> {
    match &zmc::zombie_data(t).movement_type {
        zmc::MovementType::Animation(a) | zmc::MovementType::Dancing(a) => vec![a.as_slice()],
        zmc::MovementType::Regular(a, b) => vec![a.as_slice(), b.as_slice()],
        _ => unreachable!("not an animated walker"),
    }
}

/// First update back on land, given the first action that changes pool depth.
/// Only moving updates count. Each ice in the water restarts the same 300-tick freeze.
fn dry_at(start: i32, depth: i32, ice: &[i32]) -> i32 {
    let mut end = start + depth;
    let mut thaw = start;
    for &tick in &ice[ice.partition_point(|&i| i < start)..] {
        if tick >= end {
            break;
        }
        let next = tick + 299;
        end += next - thaw.max(tick);
        thaw = next;
    }
    end
}

/// Both pool walkers keep walking during the change in depth. Freeze duration, however,
/// depends on pool membership from the start of entry to the end of exit.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Pool {
    Land,
    Entering(i32),
    Swim,
    Leaving(i32),
    Ashore,
}

impl Pool {
    fn depth_step(self) -> i32 {
        match self {
            Self::Entering(_) => 1,
            Self::Leaving(_) => -1,
            _ => 0,
        }
    }

    fn vertical(self, depth: i32) -> (i32, i32) {
        match self {
            Self::Land | Self::Ashore => (0, 115),
            _ => (depth, 122),
        }
    }

    fn rules(self) -> Rules {
        match self {
            Self::Land | Self::Ashore => LAND,
            _ => WATER,
        }
    }

    fn advance(self, s: &mut Sim) -> Self {
        let (x, u, ice) = (s.int_x(), s.u, s.ice);
        match self {
            Self::Land if (-5..680).contains(&x) => {
                // CheckForPool runs after movement. An icy pool refreshes the chill and
                // keeps the zombie on land for the remaining duration of the pool ice.
                if let Some(&last) = ice[..s.next].last().filter(|&&i| u - i < 300) {
                    s.freeze = last + 300 - u;
                    s.slow = 2000;
                    s.applied.push(u + 1);
                    Self::Land
                } else {
                    Self::Entering(dry_at(u + 1, 40, ice) - 1)
                }
            }
            Self::Entering(end) if u == end => Self::Swim,
            Self::Swim if x <= -6 => Self::Leaving(dry_at(u + 1, 40, ice) - 1),
            Self::Leaving(end) if u == end => Self::Ashore,
            _ => self,
        }
    }
}

impl ZmcLeg {
    fn pool(sp: (Num, Num), s: &Sim, pool: Pool) -> Self {
        let t = ZombieType::Regular;
        let swim = pool == Pool::Swim;
        let anims = if swim {
            vec![zmc::zombie_data(t).alt_anim.as_deref().expect("swim track")]
        } else {
            land_anims(t)
        };
        let mut w = anim_walk(
            &anims,
            sp,
            if swim { WATER } else { LAND },
            if pool == Pool::Land { 2 } else { 0 },
        );
        let stop = match pool {
            Pool::Land => 665.0,
            Pool::Swim => -6.0,
            Pool::Leaving(end) => {
                w.in_pool(1..=i64::from(end - s.u));
                edge_x(t) as f64
            }
            _ => unreachable!(),
        };
        Self::new(w, s, if swim { s.u } else { s.u + 1 }, stop)
    }
}

pub(super) type PoolPath = Vec<(f64, (i32, i32))>;

/// A common zombie in a pool lane. The swim animation starts on the last update
/// of entry. The walk restarts *after* movement on the first update of exit.
pub(super) fn duck(side: Side, x0: i64, ice: &[i32], t_end: i32, top_speed_only: bool) -> PoolPath {
    let t = ZombieType::Regular;
    let d = zmc::zombie_data(t);
    let sp = if top_speed_only {
        (d.speed.1, d.speed.1)
    } else {
        d.speed
    };
    let mut s = Sim::new(side, ice, x0 as f64, t_end);
    let mut pool = Pool::Land;
    let mut depth = 0;
    let mut path = vec![(s.x, pool.vertical(depth))];
    let mut leg = ZmcLeg::pool(sp, &s, pool);
    let edge = edge_x(t);
    while s.running() {
        let up = s.begin(pool.rules());
        if up.moving {
            let next = pool.advance(&mut s);
            depth += pool.depth_step();
            if next == Pool::Swim && pool != Pool::Swim {
                leg = ZmcLeg::pool(sp, &s, next);
            }
            s.x = leg.x(s.u);
            if pool != next {
                match next {
                    Pool::Entering(end) if ice.get(s.next).is_some_and(|&i| i <= end) => {
                        // The original forecast assumed a land freeze for the whole walk.
                        leg.walk.in_pool(i64::from(s.u + 1)..=i64::from(end));
                        leg.extend(i64::from(end.min(s.t_end)));
                    }
                    Pool::Leaving(_) => leg = ZmcLeg::pool(sp, &s, next),
                    _ => {}
                }
                pool = next;
            }
        }
        if s.int_x() <= edge {
            break;
        }
        path.push((s.x, pool.vertical(depth)));
    }
    path
}

/// Constant-speed walker (balloon, pogo, catapult): the game's f32 `x -= dx` (× 0.4 slowed).
/// The extremes are the speed and spawn endpoints, since f32 rounding is monotone.
pub fn constant(t: ZombieType, side: Side, x0: i64, ice: &[i32], t_end: i32) -> Path {
    let d = zmc::zombie_data(t);
    let dx = side_speed(d.speed, side);
    let rules = if d.freeze_immune { UNFREEZABLE } else { LAND };
    let mut s = Sim::new(side, ice, x0 as f64, t_end);
    let edge = edge_x(t);
    while s.running() {
        let up = s.begin(rules);
        if up.moving {
            s.constant(dx, true, up.slowed);
        }
        if s.int_x() <= edge {
            break;
        }
        s.out.push(s.x);
    }
    s.out
}

/// The speed curve takes integer x. At x <= 400 the last speed is retained.
pub fn zomboni(side: Side, x0: i64, t_end: i32) -> Path {
    let mut s = Sim::new(side, &[], x0 as f64, t_end);
    let mut dx = 0.0f32;
    let edge = edge_x(ZombieType::Zomboni);
    while s.running() {
        s.begin(IMMUNE);
        if s.x > 400.0 {
            let progress = (700 - s.int_x()).max(0) as f32 / 400.0;
            dx = 0.25 + (0.05 - 0.25) * progress;
        }
        s.constant(dx, false, false);
        if s.int_x() <= edge {
            break;
        }
        s.out.push(s.x);
    }
    s.out
}

/// DC (dance cheat) statistics of one state: per-tick mean and σ of the displacement and its
/// physical bounds.
#[derive(Clone, Copy)]
pub struct DcStep {
    pub mean: f64,
    pub sd: f64,
    pub min: f64,
    pub max: f64,
}

/// One side of a DC walker: every tick redraws speed and restarts the animation, so the walked
/// distance is a sum of i.i.d. steps; the side is the mean ± 5σ, clamped to the physical
/// bounds. `pool`: the lane has water (int x < 680 enters, int x <= -6 leaves).
pub(super) fn dc(
    side: Side,
    x0: i64,
    ice: &[i32],
    land: DcStep,
    swim: Option<DcStep>,
    t_end: i32,
) -> PoolPath {
    let x0 = x0 as f64;
    let mut s = Sim::new(side, ice, x0, t_end);
    let (mut mean, mut var, mut lo, mut hi) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
    let mut pool = Pool::Land;
    let mut depth = 0;
    let mut path = vec![(s.x, pool.vertical(depth))];
    while s.running() {
        let up = s.begin(pool.rules());
        if up.moving {
            let w = if up.slowed { 0.5 } else { 1.0 };
            let p = if let Some(swim) = swim {
                let next = pool.advance(&mut s);
                depth += pool.depth_step();
                let swimming = pool == Pool::Swim || next == Pool::Swim;
                pool = next;
                if swimming {
                    swim
                } else {
                    land
                }
            } else {
                land
            };
            mean += p.mean * w;
            var += p.sd * p.sd * w * w;
            lo += p.min * w;
            hi += p.max * w;
            let dx = match side {
                Side::Fast => (mean + 5.0 * var.sqrt()).min(hi),
                Side::Slow => (mean - 5.0 * var.sqrt()).max(lo),
            };
            s.x = x0 - dx;
        }
        if s.int_x() <= -100 {
            break;
        }
        path.push((s.x, pool.vertical(depth)));
    }
    path
}

/// Update at which `n` unfrozen updates have passed on one side's land freezes.
pub fn unfrozen_tick(side: Side, ice: &[i32], n: i32) -> i32 {
    let mut s = Sim::new(side, ice, 0.0, MAX_TICKS);
    let mut count = 0;
    while s.running() {
        if s.begin(LAND).timer {
            count += 1;
        }
        if count >= n {
            break;
        }
    }
    s.u
}
