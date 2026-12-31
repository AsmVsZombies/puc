//! Multi-phase walkers as two virtual realizations per tick: the fastest (left spawn, top speed,
//! shortest freezes) and the slowest (right spawn, bottom speed, longest freezes). Random-speed
//! animated walks come from the zmc model (that side's extreme over every speed); the other
//! phases are deterministic and replayed in f32 like the game. Between phases only these two
//! extremes are carried: deterministic phases keep the order of realizations, and a speed drawn
//! anew is independent of the previous phase.

use crate::zmc::{self, IceRules, Num, Walk, ZombieType, UNIT};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Side {
    Fast,
    Slow,
}

/// One side's x and phase after each update `0..len` (the side leaves the board after the last).
#[derive(Default, Debug)]
pub struct Path {
    pub x: Vec<f64>,
    pub phase: Vec<u8>,
}

/// Spawn x range and, for probing single realizations, one speed for every draw.
#[derive(Clone, Copy)]
pub struct Pop {
    pub spawn: (i64, i64),
    pub lock: Option<f32>,
}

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
pub fn edge_x(t: ZombieType) -> i32 {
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
    fn new(side: Side, ice: &'a [i32], x: f64, phase: u8, t_end: i32) -> Sim<'a> {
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
            out: Path {
                x: vec![x],
                phase: vec![phase],
            },
        }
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

    fn push(&mut self, phase: u8) {
        self.out.x.push(self.x);
        self.out.phase.push(phase);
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
    dir: f64,
    d: Vec<i64>,
    fast: bool,
}

impl ZmcLeg {
    /// The leg is computed up to the walk past `stop` (one realization, plus a margin) or the
    /// sim's last update, since the all-ticks cost grows steeply with the length.
    fn new(walk: Walk, s: &Sim, u0: i32, dir: f64, stop: f64) -> ZmcLeg {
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
            dir,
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
        self.x0 + self.dir * self.d[i] as f64 / UNIT as f64
    }
}

fn speed(pop: &Pop, range: (Num, Num)) -> (Num, Num) {
    match pop.lock {
        Some(v) => {
            let n = decimal(v);
            (n, n)
        }
        None => range,
    }
}

// The f32 speed as the shortest decimal that round-trips (how data.csv writes speeds).
fn decimal(v: f32) -> Num {
    let s = format!("{v}");
    let (a, b) = s.split_once('.').unwrap_or((&s, ""));
    let den = 10i64.pow(b.len() as u32);
    Num::new(
        a.parse::<i64>().unwrap() * den + b.parse::<i64>().unwrap_or(0),
        den,
    )
}

fn side_speed(pop: &Pop, range: (Num, Num), side: Side) -> f32 {
    let (a, b) = speed(pop, range);
    let v = if side == Side::Fast { b } else { a };
    *v.numer() as f32 / *v.denom() as f32
}

fn anim_walk(anims: &[&[Num]], speed: (Num, Num), r: Rules, c0: i64) -> Walk {
    Walk::animation(anims, speed, r.zmc(), c0)
}

fn spawn_x(pop: &Pop, side: Side) -> f64 {
    (if side == Side::Fast {
        pop.spawn.0
    } else {
        pop.spawn.1
    }) as f64
}

fn land_anims(t: ZombieType) -> Vec<&'static [Num]> {
    match &zmc::zombie_data(t).movement_type {
        zmc::MovementType::Animation(a) | zmc::MovementType::Dancing(a) => vec![a.as_slice()],
        zmc::MovementType::Regular(a, b) => vec![a.as_slice(), b.as_slice()],
        _ => unreachable!("not an animated walker"),
    }
}

// Snorkel phases.
pub const SN_WALK: u8 = 1;
pub const SN_JUMP: u8 = 2;
pub const SN_SWIM: u8 = 3;
pub const SN_ASHORE: u8 = 4;

/// Snorkel: walk, jump into the pool at 700 < int x <= 720 (119 ticks of 0.2 px, cannot be
/// frozen, slowdown has no effect), swim at 0.2 (water: freeze 300, slowed ×0.4), surface at
/// int x <= 25 (x − 15) and walk again from animation phase 0 at a new speed.
pub fn snorkel(side: Side, pop: &Pop, ice: &[i32], t_end: i32) -> Path {
    let t = ZombieType::Snorkel;
    let d = zmc::zombie_data(t);
    let anims = land_anims(t);
    let sp = speed(pop, d.speed);
    let mut s = Sim::new(side, ice, spawn_x(pop, side), SN_WALK, t_end);
    let mut phase = SN_WALK;
    let mut leg = ZmcLeg::new(anim_walk(&anims, sp, LAND, 2), &s, 1, -1.0, 720.0);
    let mut jump = 0;
    let edge = edge_x(t);
    while s.running() {
        let r = match phase {
            SN_WALK | SN_ASHORE => LAND,
            SN_JUMP => UNFREEZABLE,
            _ => WATER,
        };
        let up = s.begin(r);
        if up.moving {
            match phase {
                SN_WALK if s.int_x() > 700 && s.int_x() <= 720 => phase = SN_JUMP,
                SN_JUMP if jump == 119 => phase = SN_SWIM,
                SN_SWIM if s.int_x() <= 25 => {
                    phase = SN_ASHORE;
                    s.x = (s.x as f32 - 15.0) as f64;
                    let w = anim_walk(&anims, sp, LAND, 0);
                    leg = ZmcLeg::new(w, &s, s.u, -1.0, edge as f64);
                }
                _ => {}
            }
        }
        match phase {
            SN_WALK | SN_ASHORE => s.x = leg.x(s.u),
            SN_JUMP => {
                if up.moving {
                    s.constant(0.2, false, false);
                    jump += 1;
                }
            }
            _ => {
                if up.moving {
                    s.constant(0.2, true, up.slowed);
                }
            }
        }
        if s.int_x() <= edge {
            break;
        }
        s.push(phase);
    }
    s.out
}

// Dolphin phases.
pub const DO_WALK: u8 = 1;
pub const DO_JUMP: u8 = 2;
pub const DO_RIDE: u8 = 3;
pub const DO_ASHORE: u8 = 4;

/// Dolphin rider: walk, jump into the pool at 700 < int x <= 720 (stands 282 ticks, cannot be
/// frozen), then x − 70 and ride at its walking speed (water: freeze 300, slowed ×0.4); at x <= 10
/// walk again from animation phase 0 at a new speed.
pub fn dolphin(side: Side, pop: &Pop, ice: &[i32], t_end: i32) -> Path {
    let t = ZombieType::DolphinRider;
    let d = zmc::zombie_data(t);
    let anims = land_anims(t);
    let sp = speed(pop, d.speed);
    let ride = side_speed(pop, d.speed, side);
    let mut s = Sim::new(side, ice, spawn_x(pop, side), DO_WALK, t_end);
    let mut phase = DO_WALK;
    let mut leg = ZmcLeg::new(anim_walk(&anims, sp, LAND, 2), &s, 1, -1.0, 720.0);
    let mut jump = 0;
    let edge = edge_x(t);
    while s.running() {
        let r = match phase {
            DO_WALK | DO_ASHORE => LAND,
            DO_JUMP => UNFREEZABLE,
            _ => WATER,
        };
        let up = s.begin(r);
        if up.moving {
            match phase {
                DO_WALK if s.int_x() > 700 && s.int_x() <= 720 => phase = DO_JUMP,
                DO_JUMP if jump == 282 => {
                    phase = DO_RIDE;
                    s.x = (s.x as f32 - 70.0) as f64;
                }
                DO_RIDE if s.x as f32 <= 10.0 => {
                    phase = DO_ASHORE;
                    let w = anim_walk(&anims, sp, LAND, 0);
                    leg = ZmcLeg::new(w, &s, s.u, -1.0, edge as f64);
                }
                _ => {}
            }
        }
        match phase {
            DO_WALK | DO_ASHORE => s.x = leg.x(s.u),
            DO_JUMP => {
                if up.moving {
                    jump += 1;
                }
            }
            _ => {
                if up.moving {
                    s.constant(ride, true, up.slowed);
                }
            }
        }
        if s.int_x() <= edge {
            break;
        }
        s.push(phase);
    }
    s.out
}

// Digger phases.
pub const DI_DIG: u8 = 1;
pub const DI_DRILL: u8 = 2;
pub const DI_DIZZY: u8 = 3;
pub const DI_WALK: u8 = 4;

/// Digger: digs at constant speed (ignores ice) until x < 10, drills up for 130 ticks (ignores
/// ice), is dizzy for two animation loops (350 ticks; frozen ticks pause it, slowed ones count
/// half), then walks right at speed 0.12 until x > 850.
pub fn digger(side: Side, pop: &Pop, ice: &[i32], t_end: i32) -> Path {
    let d = zmc::zombie_data(ZombieType::Digger);
    let dig = side_speed(pop, d.speed, side);
    let walk_anim = d.alt_anim.as_ref().expect("digger walk track");
    let mut s = Sim::new(side, ice, spawn_x(pop, side), DI_DIG, t_end);
    let mut phase = DI_DIG;
    let mut leg: Option<ZmcLeg> = None;
    let mut timer = 0;
    let mut dizzy = 0.0f64;
    while s.running() {
        let r = match phase {
            DI_DIG | DI_DRILL => IMMUNE,
            _ => LAND,
        };
        let up = s.begin(r);
        if phase == DI_DRILL && up.timer {
            timer -= 1;
        }
        if up.moving {
            match phase {
                DI_DIG if (s.x as f32) < 10.0 => {
                    phase = DI_DRILL;
                    timer = 130;
                }
                DI_DRILL if timer == 0 => phase = DI_DIZZY,
                DI_DIZZY if dizzy >= 350.0 => {
                    phase = DI_WALK;
                    let speed = (Num::new(12, 100), Num::new(12, 100));
                    let w = anim_walk(&[walk_anim], speed, LAND, 0);
                    leg = Some(ZmcLeg::new(w, &s, s.u, 1.0, 850.0));
                }
                _ => {}
            }
        }
        match phase {
            DI_DIG => s.constant(dig, false, false),
            DI_DIZZY => {
                if up.moving {
                    dizzy += if up.slowed { 0.5 } else { 1.0 };
                }
            }
            DI_WALK => s.x = leg.as_mut().unwrap().x(s.u),
            _ => {}
        }
        if phase == DI_WALK && s.x as f32 > 850.0 {
            break;
        }
        s.push(phase);
    }
    s.out
}

// Pool-lane walker phases.
pub const DU_WALK: u8 = 1;
pub const DU_SWIM: u8 = 2;
pub const DU_ASHORE: u8 = 3;

/// Common zombie (or flag zombie) in a pool lane: walks; once int x < 680 it is in the water
/// (freeze 300) and walks on for 40 ticks, then swims from animation phase 0 at a new speed; at
/// int x <= -6 it leaves the water and walks from phase 0 at a new speed.
pub fn duck(t: ZombieType, side: Side, pop: &Pop, ice: &[i32], t_end: i32) -> Path {
    let d = zmc::zombie_data(t);
    let anims = land_anims(t);
    let swim = d.alt_anim.as_ref().expect("swim track");
    let sp = speed(pop, d.speed);
    let mut s = Sim::new(side, ice, spawn_x(pop, side), DU_WALK, t_end);
    let mut phase = DU_WALK;
    // The walk goes on for 40 ticks after entering the water at 680.
    let mut leg = ZmcLeg::new(anim_walk(&anims, sp, LAND, 2), &s, 1, -1.0, 665.0);
    let mut in_water: Option<i32> = None;
    let edge = edge_x(t);
    while s.running() {
        let r = if in_water.is_some() && phase != DU_ASHORE {
            WATER
        } else {
            LAND
        };
        let prev = s.int_x();
        let up = s.begin(r);
        if up.moving && phase == DU_WALK && in_water.is_some_and(|u| s.u - u == 40) {
            phase = DU_SWIM;
            let w = anim_walk(&[swim], sp, WATER, 0);
            leg = ZmcLeg::new(w, &s, s.u, -1.0, -6.0);
        }
        s.x = leg.x(s.u);
        if up.moving {
            match phase {
                DU_WALK if in_water.is_none() && prev < 680 => in_water = Some(s.u),
                DU_SWIM if prev <= -6 => {
                    phase = DU_ASHORE;
                    let w = anim_walk(&anims, sp, LAND, 0);
                    leg = ZmcLeg::new(w, &s, s.u + 1, -1.0, edge as f64);
                }
                _ => {}
            }
        }
        if s.int_x() <= edge {
            break;
        }
        s.push(phase);
    }
    s.out
}

/// Constant-speed walker (balloon, pogo, catapult): the game's f32 `x -= dx` (× 0.4 slowed).
/// The extremes are the speed and spawn endpoints, since f32 rounding is monotone.
pub fn constant(t: ZombieType, side: Side, pop: &Pop, ice: &[i32], t_end: i32) -> Path {
    let d = zmc::zombie_data(t);
    let dx = side_speed(pop, d.speed, side);
    let rules = if d.freeze_immune { UNFREEZABLE } else { LAND };
    let mut s = Sim::new(side, ice, spawn_x(pop, side), 1, t_end);
    let edge = edge_x(t);
    while s.running() {
        let up = s.begin(rules);
        if up.moving {
            s.constant(dx, true, up.slowed);
        }
        if s.int_x() <= edge {
            break;
        }
        s.push(1);
    }
    s.out
}

/// Zomboni: speed 0.25 down to 0.05 with x (fixed below x = 400); ignores ice.
pub fn zomboni(side: Side, pop: &Pop, t_end: i32) -> Path {
    let mut s = Sim::new(side, &[], spawn_x(pop, side), 1, t_end);
    let mut dx = 0.0f32;
    let edge = edge_x(ZombieType::Zomboni);
    while s.running() {
        s.begin(IMMUNE);
        let x = s.x as f32;
        if x > 400.0 {
            let r = (x as f64 - 700.0) / -400.0;
            dx = if r > 0.0 {
                if r < 1.0 {
                    (r * -0.1999999992549419 + 0.25) as f32
                } else {
                    0.05f32
                }
            } else {
                0.25
            };
        }
        s.constant(dx, false, false);
        if s.int_x() <= edge {
            break;
        }
        s.push(1);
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
pub fn dc(
    side: Side,
    pop: &Pop,
    ice: &[i32],
    land: DcStep,
    swim: Option<DcStep>,
    t_end: i32,
) -> Path {
    let x0 = spawn_x(pop, side);
    let mut s = Sim::new(side, ice, x0, 1, t_end);
    let (mut mean, mut var, mut lo, mut hi) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
    let mut water = false;
    while s.running() {
        let prev = s.int_x();
        if swim.is_some() {
            water = if water { prev > -6 } else { prev < 680 };
        }
        let up = s.begin(if water { WATER } else { LAND });
        if up.moving {
            let w = if up.slowed { 0.5 } else { 1.0 };
            let p = if water { swim.unwrap() } else { land };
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
        s.push(u8::from(water) + 1);
    }
    s.out
}

/// Update at which `n` unfrozen updates have passed on one side's land freezes.
pub fn unfrozen_tick(side: Side, ice: &[i32], n: i32) -> i32 {
    let mut s = Sim::new(side, ice, 0.0, 1, MAX_TICKS);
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

#[cfg(test)]
pub(crate) fn lock(v: f32, x0: i64) -> Pop {
    Pop {
        spawn: (x0, x0),
        lock: Some(v),
    }
}
