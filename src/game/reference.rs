//! Per-tick reference simulation of a gargantuar throwing its imp, ported directly from the
//! decompiled game (Lawn/Zombie.cpp, Sexy.TodLib/Reanimator.cpp, Zombie_*.reanim) rather than
//! from puc's intercept model, so that the model can be checked against it.
//!
//! Clock: tick 0 is the activation tick (the cob explodes in its projectile phase). Within a tick,
//! ice-shrooms act in the plant phase, then every zombie updates, then explosions (projectile
//! phase) see the rects those updates left. Flight numerics mirror `Imp::thrown`/`Imp::fly`.

use super::{
    circle_rectangle_intersect, Eat, Explode, IntVec2, Intercept, Rectangle, Scene, Ticks,
    IMP_DEFENSE_HEIGHT, IMP_DEFENSE_SHIFT, IMP_DEFENSE_WIDTH,
};
use std::cmp;
use std::collections::{BTreeMap, HashMap};

/// `SECONDS_PER_UPDATE` is a `double` initialised from `0.01f` (Reanimator.h:31), so reanim time
/// steps are computed in double and stored back to float.
const SECONDS_PER_UPDATE: f64 = 0.01f32 as f64;
const THROWN_GRAVITY: f32 = 0.05;
const THROW_RATE: f32 = 24.;
const THROW_FRAMES: i32 = 34; // Zombie_gargantuar.reanim anim_throw, frames 104..=137
const THROW_EVENT: f32 = 0.74;
const LAND_RATE: f32 = 24.;
const LAND_FRAMES: i32 = 6; // Zombie_imp.reanim anim_land, frames 98..=103
const TICKS_BETWEEN_EATS: i32 = 4;
const ICE_CHILL: i32 = 2000;
const MAX_TICKS: i32 = 100_000;

/// `_ground` x of Zombie_imp.reanim anim_walk (frames 0..=32).
const IMP_WALK_GROUND_X: [f32; 33] = [
    -59.8, -56.5, -53.2, -49.9, -47.8, -45.7, -43.5, -40.3, -37.1, -33.9, -33.0, -32.2, -31.3,
    -30.4, -28.7, -26.9, -25.2, -21.3, -17.4, -13.5, -12.3, -11.2, -10.0, -7.8, -5.5, -3.3, -2.2,
    -1.1, -0.1, 0.9, 1.6, 2.4, 3.1,
];

/// `_ground` x of Zombie_gargantuar.reanim anim_walk (frames 22..=70; there is no anim_walk2).
const GARG_WALK_GROUND_X: [f32; 49] = [
    -79.8, -75.3, -70.8, -66.3, -61.9, -57.4, -54.5, -51.5, -48.5, -45.6, -42.6, -38.2, -33.8,
    -29.4, -25.0, -24.6, -24.1, -23.7, -23.2, -22.8, -21.1, -19.4, -17.7, -16.0, -14.3, -11.9,
    -9.5, -7.1, -4.7, -2.3, 3.0, 8.4, 13.8, 19.2, 24.6, 29.1, 33.5, 38.0, 42.5, 42.5, 42.5, 42.5,
    42.5, 42.5, 42.9, 43.3, 43.5, 43.9, 44.3,
];

/// Garg state at activation plus the ice-shrooms after it.
pub(super) struct Setup<'a> {
    pub row: i32,
    /// `mChilledCounter` after tick 0's zombie phase (puc's `iced`, r).
    pub chill: i32,
    /// `mIceTrapCounter` after tick 0's zombie phase, 0 if not frozen: an ice-shroom at tick
    /// I <= 0 freezing for N ticks leaves max(I + N - 1, 0). The garg acts again at tick `freeze`.
    pub freeze: i32,
    /// Ticks (>= 1) at which ice-shrooms act, one entry per ice-shroom, in any order.
    pub ice: &'a [i32],
}

/// Explicit values of the random draws. A freeze duration is `RandRangeInt(300, 400)` if the
/// zombie is chilled or frozen when hit, else `RandRangeInt(400, 600)` (Zombie.cpp:8351-8372);
/// an entry is the `Rand` offset into that range, clamped to its end (`u32::MAX` = longest).
#[derive(Clone, Debug)]
pub(super) struct Choices {
    /// Freezes of the garg before the release, in order.
    pub garg_freezes: Vec<u32>,
    /// Freezes of the imp (only possible once it is normal), in order. Each update order
    /// consumes the list on its own.
    pub imp_freezes: Vec<u32>,
    /// `mVelX` in [0.23, 0.37] the garg draws when it resumes walking after a lost throw.
    pub garg_vel_x: f32,
    /// `mVelX` in [0.23, 0.37] the imp draws when it turns normal.
    pub imp_vel_x: f32,
}

/// Position of the imp in the zombie list relative to its garg.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Order {
    /// Low index: first updated the tick after the release.
    ImpFirst,
    /// High index: first updated in the release tick, right after the garg.
    GargFirst,
}

pub(super) const ORDERS: [Order; 2] = [Order::ImpFirst, Order::GargFirst];

/// Upper-left corner of the imp's defense rect (`GetZombieRect`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct ImpRect {
    pub x: i32,
    pub y: i32,
}

impl ImpRect {
    fn hit_by(&self, explode: &Explode) -> bool {
        circle_rectangle_intersect(
            &explode.range,
            &Rectangle {
                upper_left: IntVec2 {
                    x: self.x,
                    y: self.y,
                },
                width: IMP_DEFENSE_WIDTH,
                height: IMP_DEFENSE_HEIGHT,
            },
        )
    }
}

/// Outcome of the garg's throw.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Release {
    /// Tick whose zombie phase creates the imp.
    pub tick: i32,
    pub garg_x: f32,
    /// Garg `mChilledCounter` at the release (after that tick's decrement), inherited by the imp.
    pub chill: i32,
    /// Freeze durations the garg drew, in order.
    pub garg_freezes: Vec<i32>,
    /// Chilled flag of each walk step the garg took after a lost throw.
    pub steps: Vec<bool>,
}

/// One imp in one update order.
#[derive(Clone, Debug)]
pub(super) struct ImpTrace {
    /// `rects[i]`: defense rect seen by a projectile-phase explosion at tick `release + i`; None
    /// for the low-index imp's stale rect in the release tick. The last rect holds forever.
    pub rects: Vec<Option<ImpRect>>,
    pub landing: i32,
    /// Tick whose update turns the imp normal (S72 -> S0).
    pub normal: i32,
    pub bite: i32,
    pub imp_freezes: Vec<i32>,
}

impl ImpTrace {
    /// First tick whose ice-shroom can freeze the imp.
    pub fn iceable(&self) -> i32 {
        self.normal + 1
    }
}

#[derive(Clone, Debug)]
pub(super) struct Run {
    pub row: i32,
    pub release: Release,
    /// Indexed like `ORDERS`.
    pub imps: [ImpTrace; 2],
}

impl Run {
    fn rect_at(&self, order: usize, tick: i32) -> Option<ImpRect> {
        let rects = &self.imps[order].rects;
        let i = (tick - self.release.tick) as usize;
        rects[cmp::min(i, rects.len() - 1)]
    }

    /// Last tick at which either imp may still move.
    pub fn end(&self) -> i32 {
        cmp::max(self.imps[0].bite, self.imps[1].bite)
    }

    /// Whether a projectile-phase explosion at `tick` hits the imp in both update orders.
    pub fn hit_at(&self, explode: &Explode, tick: i32) -> bool {
        tick >= self.release.tick
            && explode.hittable_rows.contains(&self.row)
            && (0..2).all(|o| self.rect_at(o, tick).is_some_and(|r| r.hit_by(explode)))
    }

    pub fn intercept(&self, explode: &Explode) -> Ticks {
        let (first, end) = (self.release.tick, self.end());
        let flags = (first..=end)
            .map(|t| self.hit_at(explode, t))
            .collect::<Vec<bool>>();
        let open = *flags.last().unwrap();
        Ticks::from_flags(first, &flags, open)
    }

    /// Earliest bite and latest first-iceable tick over both update orders.
    pub fn eat(&self) -> Eat {
        Eat::new(
            Some(cmp::min(self.imps[0].bite, self.imps[1].bite)),
            Some(cmp::max(self.imps[0].iceable(), self.imps[1].iceable())),
        )
    }
}

fn freeze_duration(cold: bool, offset: u32) -> i32 {
    let (lo, hi) = if cold { (300, 400) } else { (400, 600) };
    lo + cmp::min(offset, (hi - lo) as u32) as i32
}

/// `Reanimation::Update` time step (Reanimator.cpp:407-408).
fn advance(anim: f32, rate: f32, frames: i32) -> f32 {
    (anim as f64 + SECONDS_PER_UPDATE * rate as f64 / frames as f64) as f32
}

/// `UpdateAnimSpeed` walking rate from the `_ground` track (Zombie.cpp:6604-6613) and
/// `ApplyAnimRate` halving while chilled (Zombie.cpp:6553-6559).
fn walk_rate(ground_x: &[f32], vel_x: f32, chilled: bool) -> f32 {
    let frames = ground_x.len();
    let distance = ground_x[frames - 1] - ground_x[0];
    let one_over_speed = frames as f32 / distance;
    let rate = vel_x * one_over_speed * 47.0 / 1.0;
    if chilled {
        rate * 0.5
    } else {
        rate
    }
}

/// `GetTrackVelocity("_ground")` of a looping walk (Reanimator.cpp:835-856, 1179-1189).
fn ground_speed(ground_x: &[f32], anim: f32, rate: f32) -> f32 {
    let last = ground_x.len() - 1;
    let before = (anim * last as f32).floor() as usize;
    let (before, after) = if before >= last {
        (last, last)
    } else {
        (before, before + 1)
    };
    ((ground_x[after] - ground_x[before]) as f64 * SECONDS_PER_UPDATE * rate as f64) as f32
}

fn can_start_throw(x: f32) -> bool {
    x - 360. > 40.
}

fn roof_y_shift(x: f32, roof: bool) -> f32 {
    if !roof || x >= 400. {
        0.
    } else {
        (400. - x) / 4.
    }
}

fn ice_ticks(ice: &[i32], tick: i32) -> usize {
    ice.iter().filter(|&&i| i == tick).count()
}

#[derive(Clone, Copy)]
enum GargPhase {
    /// Walking, holding the imp.
    Normal,
    Throwing {
        anim: f32,
        last: f32,
        done: bool,
    },
}

#[derive(Clone)]
struct Garg {
    x: f32,
    chill: i32,
    freeze: i32,
    phase: GargPhase,
    /// Chilled flag of each walk step after a lost throw.
    steps: Vec<bool>,
}

enum GargStep {
    Continue,
    Released,
    NoThrow,
}

impl Garg {
    /// HitIceTrap (Zombie.cpp:8349-8386); a throwing garg can be frozen. Returns the duration.
    fn hit_ice(&mut self, offset: u32) -> i32 {
        let cold = self.chill > 0 || self.freeze != 0;
        self.chill = cmp::max(ICE_CHILL, self.chill);
        self.freeze = freeze_duration(cold, offset);
        self.freeze
    }

    /// Zombie phase of one tick (UpdatePlaying, Zombie.cpp:4508-4548; UpdateZombieGargantuar,
    /// Zombie.cpp:2137-2216) and the reanim update.
    fn update(&mut self, vel_x: f32) -> GargStep {
        if self.freeze > 0 {
            self.freeze -= 1;
        }
        if self.chill > 0 {
            self.chill -= 1;
        }
        if self.freeze == 0 {
            match self.phase {
                GargPhase::Normal => {
                    if !can_start_throw(self.x) {
                        return GargStep::NoThrow;
                    }
                    self.phase = GargPhase::Throwing {
                        anim: 0.,
                        last: -1.,
                        done: false,
                    };
                }
                GargPhase::Throwing { anim, last, done } => {
                    // ShouldTriggerTimedEvent (Reanimator.cpp:1245-1255); the rate is positive
                    // since the garg is not frozen.
                    if last > 0. && THROW_EVENT >= last && THROW_EVENT < anim {
                        return GargStep::Released;
                    }
                    if done {
                        // Lost throw: StartWalkAnim(20) restarts anim_walk at time 0 and
                        // UpdateZombiePosition moves the garg once in the same tick
                        // (Zombie.cpp:2199-2203, 4542-4543, 4019-4039).
                        self.phase = GargPhase::Normal;
                        self.x -= garg_step(vel_x, self.chill > 0);
                        self.steps.push(self.chill > 0);
                    }
                }
            }
        }
        // UpdateReanim: the rate is 0 while frozen, halved while chilled.
        if let GargPhase::Throwing { anim, last, done } = &mut self.phase {
            let rate = if self.freeze > 0 {
                0.
            } else if self.chill > 0 {
                THROW_RATE * 0.5
            } else {
                THROW_RATE
            };
            *last = *anim;
            *anim = advance(*anim, rate, THROW_FRAMES);
            if rate > 0. && *anim >= 1. {
                *anim = 1.;
                *done = true;
            }
        }
        GargStep::Continue
    }

    fn key(&self) -> (u32, i32, i32, u8, u32, u32, Vec<bool>) {
        let (tag, anim, last) = match self.phase {
            GargPhase::Normal => (0, 0., 0.),
            GargPhase::Throwing { anim, last, done } => (1 + done as u8, anim, last),
        };
        (
            self.x.to_bits(),
            self.chill,
            self.freeze,
            tag,
            anim.to_bits(),
            last.to_bits(),
            self.steps.clone(),
        )
    }
}

/// Garg from activation to the release, or None if it never throws (x <= 400, also after the
/// step that follows a lost throw).
pub(super) fn simulate_garg(garg_x: f32, setup: &Setup, choices: &Choices) -> Option<Release> {
    assert!(
        setup.ice.iter().all(|&i| i >= 1),
        "post-activation ice must be at tick >= 1"
    );
    if !can_start_throw(garg_x) {
        return None;
    }
    let mut g = Garg {
        x: garg_x,
        chill: setup.chill,
        freeze: setup.freeze,
        phase: GargPhase::Normal,
        steps: Vec::new(),
    };
    let mut draws = choices.garg_freezes.iter();
    let mut garg_freezes = Vec::new();
    for tick in 1..MAX_TICKS {
        for _ in 0..ice_ticks(setup.ice, tick) {
            garg_freezes.push(g.hit_ice(*draws.next().expect("Choices lacks a garg freeze")));
        }
        match g.update(choices.garg_vel_x) {
            GargStep::Continue => {}
            GargStep::NoThrow => return None,
            GargStep::Released => {
                return Some(Release {
                    tick,
                    garg_x: g.x,
                    chill: g.chill,
                    garg_freezes,
                    steps: g.steps,
                })
            }
        }
    }
    panic!("garg simulation did not finish");
}
#[derive(Clone, Copy, Debug)]
enum ImpPhase {
    Flying,
    Landing { anim: f32, done: bool },
    Walking { anim: f32 },
    Eating,
}

#[derive(Clone, Debug)]
struct ImpState {
    x: f32,
    h: f32,
    y_shift: f32,
    vz: f32,
    phase: ImpPhase,
    age: i32,
    chill: i32,
    freeze: i32,
    vel_x: f32,
}

#[derive(Default)]
struct ImpEvents {
    landed: bool,
    normal: bool,
    bite: bool,
    /// Walk step of this update.
    walked: Option<f32>,
}

impl ImpState {
    /// Imp as created by the garg (Zombie.cpp:2137-2195); numerics as `Imp::thrown`.
    fn thrown(garg_x: f32, rnd: f32, chill: i32, roof: bool) -> ImpState {
        let mut distance = garg_x - 360. - if roof { 180. } else { 0. };
        let min_distance = if roof { -140. } else { 40. };
        if distance < min_distance {
            distance = min_distance;
        } else if distance > 140. {
            distance -= rnd;
        }
        ImpState {
            x: garg_x - 133.,
            h: 88.,
            y_shift: roof_y_shift(garg_x, roof),
            vz: distance / 3. * 0.5 * THROWN_GRAVITY,
            phase: ImpPhase::Flying,
            age: 0,
            chill,
            freeze: 0,
            vel_x: 0.,
        }
    }

    fn normal(&self) -> bool {
        matches!(self.phase, ImpPhase::Walking { .. } | ImpPhase::Eating)
    }

    /// HitIceTrap: flying and landing imps are only chilled (CanBeFrozen, Zombie.cpp:8023-8024).
    fn hit_ice(&mut self, draws: &mut std::slice::Iter<'_, u32>, freezes: &mut Vec<i32>) {
        let cold = self.chill > 0 || self.freeze != 0;
        self.chill = cmp::max(ICE_CHILL, self.chill);
        if self.normal() {
            self.freeze =
                freeze_duration(cold, *draws.next().expect("Choices lacks an imp freeze"));
            freezes.push(self.freeze);
        }
    }

    /// One `Zombie::Update` (Zombie.cpp:4198-4289).
    fn update(&mut self, roof: bool, imp_vel_x: f32) -> ImpEvents {
        let mut events = ImpEvents::default();
        self.age += 1;
        if self.freeze > 0 {
            self.freeze -= 1;
        }
        if self.chill > 0 {
            self.chill -= 1;
        }
        let chilled = self.chill > 0;
        if self.freeze == 0 {
            // UpdateZombieImp (Zombie.cpp:2252-2279).
            match self.phase {
                ImpPhase::Flying => {
                    self.vz -= THROWN_GRAVITY;
                    self.x += -3.;
                    let new_y_shift = roof_y_shift(self.x, roof);
                    self.h += self.vz;
                    self.h += new_y_shift - self.y_shift;
                    self.y_shift = new_y_shift;
                    if self.h <= 0. {
                        self.h = 0.;
                        self.phase = ImpPhase::Landing {
                            anim: 0.,
                            done: false,
                        };
                        events.landed = true;
                    }
                }
                ImpPhase::Landing { done: true, .. } => {
                    // StartWalkAnim(0): PickRandomSpeed, anim_walk from time 0.
                    self.phase = ImpPhase::Walking { anim: 0. };
                    self.vel_x = imp_vel_x;
                    events.normal = true;
                }
                _ => {}
            }
            // UpdateZombieWalking + the mPosY follow (Zombie.cpp:3996-4039, 4162-4173).
            if let ImpPhase::Walking { anim } = self.phase {
                let rate = walk_rate(&IMP_WALK_GROUND_X, self.vel_x, chilled);
                let step = ground_speed(&IMP_WALK_GROUND_X, anim, rate);
                self.x -= step;
                self.y_shift = roof_y_shift(self.x, roof);
                events.walked = Some(step);
            }
            // CheckIfPreyCaught (Zombie.cpp:6784-6792), with a plant to eat at the spot.
            if let ImpPhase::Walking { .. } = self.phase {
                let period = if chilled {
                    2 * TICKS_BETWEEN_EATS
                } else {
                    TICKS_BETWEEN_EATS
                };
                if self.age % period == 0 {
                    self.phase = ImpPhase::Eating;
                    events.bite = true;
                }
            }
        }
        // UpdateReanim.
        match &mut self.phase {
            ImpPhase::Landing { anim, done } => {
                let rate = if chilled { LAND_RATE * 0.5 } else { LAND_RATE };
                *anim = advance(*anim, rate, LAND_FRAMES);
                if *anim >= 1. {
                    *anim = 1.;
                    *done = true;
                }
            }
            ImpPhase::Walking { anim } => {
                if self.freeze == 0 {
                    let rate = walk_rate(&IMP_WALK_GROUND_X, self.vel_x, chilled);
                    *anim = advance(*anim, rate, IMP_WALK_GROUND_X.len() as i32);
                    while *anim >= 1. {
                        *anim -= 1.;
                    }
                }
            }
            _ => {}
        }
        events
    }

    fn rect(&self, base_y: f32) -> ImpRect {
        let IntVec2 { x, y } = IntVec2 {
            x: self.x as i32,
            y: ((base_y + self.y_shift) as i32 as f32 - self.h) as i32,
        } + IMP_DEFENSE_SHIFT;
        ImpRect { x, y }
    }
}

fn base_y(scene: &Scene, row: i32) -> f32 {
    (scene.zombie_base_y() + (row - 1) * scene.row_height()) as f32
}

/// The imp from its creation to its first bite, in one update order.
fn simulate_imp(
    scene: &Scene,
    setup: &Setup,
    release: &Release,
    rnd: f32,
    choices: &Choices,
    order: Order,
) -> ImpTrace {
    let roof = scene.is_roof();
    let base_y = base_y(scene, setup.row);
    let mut imp = ImpState::thrown(release.garg_x, rnd, release.chill, roof);
    let mut draws = choices.imp_freezes.iter();
    let mut imp_freezes = Vec::new();
    let mut rects = Vec::new();
    let first_update = match order {
        Order::ImpFirst => {
            rects.push(None);
            release.tick + 1
        }
        Order::GargFirst => release.tick,
    };
    let (mut landing, mut normal) = (None, None);
    for tick in first_update..release.tick + MAX_TICKS {
        // The imp exists from the release tick's zombie phase on.
        if tick > release.tick {
            for _ in 0..ice_ticks(setup.ice, tick) {
                imp.hit_ice(&mut draws, &mut imp_freezes);
            }
        }
        let events = imp.update(roof, choices.imp_vel_x);
        rects.push(Some(imp.rect(base_y)));
        if events.landed {
            landing = Some(tick);
        }
        if events.normal {
            normal = Some(tick);
        }
        if events.bite {
            return ImpTrace {
                rects,
                landing: landing.unwrap(),
                normal: normal.unwrap(),
                bite: tick,
                imp_freezes,
            };
        }
    }
    panic!("imp simulation did not finish");
}

/// Garg at `garg_x` (activation) and its imp with throw-distance reduction `rnd`, or None if the
/// garg never throws.
pub(super) fn simulate(
    scene: &Scene,
    setup: &Setup,
    garg_x: f32,
    rnd: f32,
    choices: &Choices,
) -> Option<Run> {
    let release = simulate_garg(garg_x, setup, choices)?;
    let imps = ORDERS.map(|order| simulate_imp(scene, setup, &release, rnd, choices, order));
    Some(Run {
        row: setup.row,
        release,
        imps,
    })
}

/// `judge_internal` semantics over every (x, rnd) sample and choice combination: intercept is the
/// ticks hitting every case, eat the earliest bite, iceable the latest first-iceable tick.
pub(super) fn judge_reference(
    scene: &Scene,
    explode: &Explode,
    setup: &Setup,
    samples: &[(f32, f32)],
    choices: &[Choices],
) -> (Eat, Intercept) {
    let mut eat = Eat::Empty;
    let mut intercept = Intercept::Empty;
    for &(garg_x, rnd) in samples {
        for c in choices {
            if let Some(run) = simulate(scene, setup, garg_x, rnd, c) {
                eat = eat.merge(run.eat());
                intercept = intercept.merge(Intercept::Ticks(run.intercept(explode)));
            }
        }
    }
    (eat, intercept)
}

/// One walk step of a garg that has just turned normal after a lost throw.
pub(super) fn garg_step(vel_x: f32, chilled: bool) -> f32 {
    ground_speed(
        &GARG_WALK_GROUND_X,
        0.,
        walk_rate(&GARG_WALK_GROUND_X, vel_x, chilled),
    )
}

/// Inputs of `judge_exhaustive`: a garg x range and rows, the garg state at activation and the
/// ice after it.
pub(super) struct Exhaustive<'a> {
    pub chill: i32,
    /// Inclusive range of the garg freeze counter after tick 0 (see `Setup::freeze`).
    pub freeze: (i32, i32),
    /// Ice ticks after activation (>= 1).
    pub ice: &'a [i32],
    pub rows: &'a [i32],
    pub min_x: f32,
    pub max_x: f32,
    /// Imp walk speeds tried.
    pub imp_vels: &'a [f32],
    /// Rough bound on hit-set updates per lost-throw group; sets the sample count.
    pub budget: u64,
    /// Compare every n-th reconstructed imp with a full `simulate` run (0 = never).
    pub check_every: u64,
}

pub(super) struct Verdict {
    pub eat: Eat,
    pub intercept: Intercept,
    pub samples: usize,
    pub releases: usize,
    pub cases: u64,
}

/// Distinct garg outcome: release tick and chilled flag of every walk step after a lost throw.
struct Leaf {
    tick: i32,
    chill: i32,
    steps: Vec<bool>,
    freeze: i32,
    draws: Vec<u32>,
}

const DRAW_PAD: usize = 64;

fn padded(prefix: &[u32]) -> Vec<u32> {
    let mut v = prefix.to_vec();
    v.resize(prefix.len() + DRAW_PAD, 0);
    v
}

/// Offsets 0..=width of a freeze draw whose offset-0 value is `lo`.
fn draw_width(lo: i32) -> u32 {
    if lo == 300 {
        100
    } else {
        200
    }
}

/// Every garg outcome over every initial freeze counter and every freeze duration drawn after
/// activation: the garg is stepped as a set of states (identical states merged), branching on
/// every draw. A garg at 854 always throws, and the release tick does not depend on x.
fn garg_leaves(ex: &Exhaustive, cap: usize) -> Result<Vec<Leaf>, String> {
    type Prov = (i32, Vec<u32>);
    let mut states: Vec<(Garg, Prov)> = (ex.freeze.0..=ex.freeze.1)
        .map(|freeze| {
            let g = Garg {
                x: 854.,
                chill: ex.chill,
                freeze,
                phase: GargPhase::Normal,
                steps: Vec::new(),
            };
            (g, (freeze, Vec::new()))
        })
        .collect();
    let mut out: BTreeMap<(i32, Vec<bool>), Leaf> = BTreeMap::new();
    let mut tick = 0;
    while !states.is_empty() {
        tick += 1;
        assert!(tick < MAX_TICKS);
        for _ in 0..ice_ticks(ex.ice, tick) {
            let mut next = Vec::new();
            for (g, (freeze, draws)) in states {
                let mut probe = g.clone();
                let width = draw_width(probe.hit_ice(0));
                for off in 0..=width {
                    let mut h = g.clone();
                    h.hit_ice(off);
                    let mut d = draws.clone();
                    d.push(off);
                    next.push((h, (freeze, d)));
                }
            }
            states = next;
        }
        let mut seen = std::collections::HashSet::new();
        let mut next = Vec::new();
        for (mut g, prov) in states {
            match g.update(0.3) {
                GargStep::NoThrow => unreachable!("a garg at 854 throws"),
                GargStep::Released => {
                    out.entry((tick, g.steps.clone())).or_insert(Leaf {
                        tick,
                        chill: g.chill,
                        steps: g.steps.clone(),
                        freeze: prov.0,
                        draws: prov.1,
                    });
                }
                GargStep::Continue => {
                    if seen.insert(g.key()) {
                        next.push((g, prov));
                    }
                }
            }
        }
        if next.len() > cap {
            return Err(format!("more than {cap} garg states"));
        }
        states = next;
    }
    Ok(out.into_values().collect())
}
/// Imp from its landing update on, with the x-independent part only: the walk speed of every
/// walking tick (applied to the landing x by the caller, as `ImpState::update` does).
#[derive(Clone, PartialEq, Eq, Hash)]
struct Post {
    normal: i32,
    bite: i32,
    /// (tick, f32 bits of the step).
    walks: Vec<(i32, u32)>,
}

struct PostCase {
    post: Post,
    vel: f32,
    draws: Vec<u32>,
}

/// Every post-landing outcome of an imp landing at tick `landing` (released at `release`) that
/// has aged `age` updates and has chill `chill` before that update, for every walk speed and
/// every freeze duration it draws.
fn posts(
    landing: i32,
    release: i32,
    age: i32,
    chill: i32,
    ice: &[i32],
    vels: &[f32],
    cap: usize,
) -> Result<Vec<PostCase>, String> {
    let run = |vel: f32, prefix: &[u32]| -> (Post, Vec<i32>) {
        let mut imp = ImpState {
            x: 0.,
            h: 0.001,
            y_shift: 0.,
            vz: 0.,
            phase: ImpPhase::Flying,
            age,
            chill,
            freeze: 0,
            vel_x: 0.,
        };
        let draws = padded(prefix);
        let mut it = draws.iter();
        let mut used = Vec::new();
        let mut normal = None;
        let mut walks = Vec::new();
        for t in landing..landing + MAX_TICKS {
            if t > release {
                for _ in 0..ice_ticks(ice, t) {
                    imp.hit_ice(&mut it, &mut used);
                }
            }
            let ev = imp.update(false, vel);
            assert!(t > landing || ev.landed);
            if ev.normal {
                normal = Some(t);
            }
            if let Some(step) = ev.walked {
                walks.push((t, step.to_bits()));
            }
            if ev.bite {
                let post = Post {
                    normal: normal.unwrap(),
                    bite: t,
                    walks,
                };
                return (post, used);
            }
        }
        panic!("imp does not bite");
    };
    let mut out: Vec<PostCase> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut sims = 0;
    for &vel in vels {
        let mut stack = vec![Vec::new()];
        while let Some(prefix) = stack.pop() {
            sims += 1;
            if sims > cap {
                return Err(format!("more than {cap} imp simulations"));
            }
            let (post, used) = run(vel, &prefix);
            if used.len() > prefix.len() {
                for off in 0..=draw_width(used[prefix.len()]) {
                    let mut p = prefix.clone();
                    p.push(off);
                    stack.push(p);
                }
                continue;
            }
            if seen.insert(post.clone()) {
                out.push(PostCase {
                    post,
                    vel,
                    draws: prefix,
                });
            }
        }
    }
    Ok(out)
}

/// Growable bit set over ticks.
#[derive(Default)]
struct TickBits {
    words: Vec<u64>,
}

impl TickBits {
    fn set(&mut self, a: i32, b: i32) {
        if a > b {
            return;
        }
        let (a, b) = (a as usize, b as usize);
        if self.words.len() <= b / 64 {
            self.words.resize(b / 64 + 1, 0);
        }
        for w in a / 64..=b / 64 {
            let lo = a.saturating_sub(w * 64);
            let hi = (b - w * 64).min(63);
            self.words[w] |= (u64::MAX >> (63 - hi)) & (u64::MAX << lo);
        }
    }

    fn get(&self, i: i32) -> bool {
        let i = i as usize;
        self.words
            .get(i / 64)
            .is_some_and(|w| w >> (i % 64) & 1 == 1)
    }
}

/// Flight of one sample: imp state after each update up to the landing one.
struct Flight {
    states: Vec<(f32, f32, f32)>,
}

fn flight(garg_x: f32, rnd: f32, roof: bool) -> Flight {
    let mut imp = ImpState::thrown(garg_x, rnd, 0, roof);
    let mut states = Vec::new();
    loop {
        let ev = imp.update(roof, 0.3);
        states.push((imp.x, imp.y_shift, imp.h));
        if ev.landed {
            return Flight { states };
        }
    }
}

fn rect_of(x: f32, y_shift: f32, h: f32, base_y: f32) -> ImpRect {
    let IntVec2 { x, y } = IntVec2 {
        x: x as i32,
        y: ((base_y + y_shift) as i32 as f32 - h) as i32,
    } + IMP_DEFENSE_SHIFT;
    ImpRect { x, y }
}

/// `judge_reference` over every garg freeze duration (initial counter and draws), every imp
/// freeze duration, the imp walk speeds `imp_vels`, both update orders, every row, and the
/// `(release x, rnd)` samples `sampler(lo, hi, n)` gives for the release x range `[lo, hi]`
/// (about `n` of them). A lost throw moves the garg by one walk step for some walk speed in
/// [0.23, 0.37], so the release x range is the activation range shifted by the step extremes.
/// The flight does not depend on the release tick or on ice, and after landing only the
/// x-independent `Post` timeline matters; the reconstruction reuses `ImpState::update`'s f32
/// steps and is spot-checked against `simulate` (`check_every`).
pub(super) fn judge_exhaustive(
    scene: &Scene,
    explode: &Explode,
    ex: &Exhaustive,
    sampler: &dyn Fn(f32, f32, usize) -> Vec<(f32, f32)>,
) -> Result<Verdict, String> {
    let roof = scene.is_roof();
    let leaves = garg_leaves(ex, 100_000)?;
    let mut groups: BTreeMap<Vec<bool>, Vec<&Leaf>> = BTreeMap::new();
    for leaf in &leaves {
        groups.entry(leaf.steps.clone()).or_default().push(leaf);
    }
    // Keyed by (landing tick, age before it mod 8, chill before it): the imp exists before its
    // landing tick, so every ice from it on reaches it.
    let mut cache: HashMap<(i32, i32, i32), Vec<PostCase>> = HashMap::new();
    let get_posts = |cache: &mut HashMap<(i32, i32, i32), Vec<PostCase>>,
                     landing: i32,
                     release: i32,
                     age: i32,
                     chill: i32| {
        assert!(landing > release);
        let key = (landing, age % 8 + 8, chill);
        if !cache.contains_key(&key) {
            let p = posts(landing, release, key.1, chill, ex.ice, ex.imp_vels, 200_000)?;
            cache.insert(key, p);
        }
        Ok::<_, String>(key)
    };
    let mut bad = TickBits::default();
    let mut tail_bad = i32::MAX;
    let (mut eat, mut iceable, mut horizon) = (i32::MAX, i32::MIN, 0);
    let (mut n_samples, mut cases) = (0, 0u64);
    for (steps, leaves) in &groups {
        let (lo, hi) = steps.iter().fold((ex.min_x, ex.max_x), |(lo, hi), &c| {
            (lo - garg_step(0.37, c), hi - garg_step(0.23, c))
        });
        if !can_start_throw(hi) {
            continue;
        }
        let imp_chill = |leaf: &Leaf, order: Order, landing: i32| {
            let first = leaf.tick + (order == Order::ImpFirst) as i32;
            let mut c = leaf.chill;
            for t in first..landing {
                if t > leaf.tick && ice_ticks(ex.ice, t) > 0 {
                    c = cmp::max(ICE_CHILL, c);
                }
                if c > 0 {
                    c -= 1;
                }
            }
            c
        };
        // Cost of one sample, estimated from a middle one.
        let mid = flight(((lo.max(400.001) + hi) / 2.).max(400.001), 0., roof);
        let k = mid.states.len() as i32;
        let mut per_sample = 0u64;
        for leaf in leaves {
            for order in ORDERS {
                let landing = leaf.tick + (order == Order::ImpFirst) as i32 + k - 1;
                let chill = imp_chill(leaf, order, landing);
                let key = get_posts(&mut cache, landing, leaf.tick, k - 1, chill)?;
                per_sample += (cache[&key].len() * 4) as u64 + k as u64;
            }
        }
        per_sample *= ex.rows.len() as u64;
        let n = (ex.budget / per_sample.max(1)).clamp(20, 200_000) as usize;
        let samples = sampler(lo, hi, n);
        n_samples += samples.len();
        for &(x, rnd) in &samples {
            if !can_start_throw(x) {
                continue;
            }
            let fl = flight(x, rnd, roof);
            let k = fl.states.len() as i32;
            assert!(k >= 2);
            let x_land = fl.states.last().unwrap().0;
            for &row in ex.rows {
                let base_y = base_y(scene, row);
                let hittable = explode.hittable_rows.contains(&row);
                let hit = |r: ImpRect| hittable && r.hit_by(explode);
                let fly_hit = fl
                    .states
                    .iter()
                    .map(|&(x, ys, h)| hit(rect_of(x, ys, h, base_y)))
                    .collect::<Vec<_>>();
                for leaf in leaves {
                    for order in ORDERS {
                        let first = leaf.tick + (order == Order::ImpFirst) as i32;
                        let landing = first + k - 1;
                        bad.set(0, first - 1);
                        for (i, &h) in fly_hit.iter().enumerate() {
                            if !h {
                                bad.set(first + i as i32, first + i as i32);
                            }
                        }
                        let chill = imp_chill(leaf, order, landing);
                        let key = get_posts(&mut cache, landing, leaf.tick, k - 1, chill)?;
                        for pc in &cache[&key] {
                            cases += 1;
                            let p = &pc.post;
                            eat = eat.min(p.bite);
                            iceable = iceable.max(p.normal + 1);
                            horizon = horizon.max(p.bite);
                            let mut xw = x_land;
                            let mut cur = fly_hit[k as usize - 1];
                            let mut from = landing + 1;
                            let mut trace = Vec::new();
                            for &(t, step) in &p.walks {
                                if !cur {
                                    bad.set(from, t - 1);
                                }
                                xw -= f32::from_bits(step);
                                let r = rect_of(xw, roof_y_shift(xw, roof), 0., base_y);
                                trace.push((t, r));
                                cur = hit(r);
                                from = t;
                            }
                            assert_eq!(from, p.bite);
                            if !cur {
                                tail_bad = tail_bad.min(from);
                            }
                            if ex.check_every > 0
                                && cases % ex.check_every == 0
                                && leaf.steps.is_empty()
                            {
                                check_case(
                                    scene, ex, leaf, pc, row, x, rnd, order, &fl, base_y, &trace,
                                );
                            }
                        }
                    }
                }
            }
        }
    }
    let releases = leaves.len();
    if cases == 0 {
        return Ok(Verdict {
            eat: Eat::Empty,
            intercept: Intercept::Empty,
            samples: n_samples,
            releases,
            cases,
        });
    }
    let flags = (0..=horizon)
        .map(|t| !bad.get(t) && t < tail_bad)
        .collect::<Vec<_>>();
    let open = tail_bad == i32::MAX;
    Ok(Verdict {
        eat: Eat::Some { eat, iceable },
        intercept: Intercept::Ticks(Ticks::from_flags(0, &flags, open)),
        samples: n_samples,
        releases,
        cases,
    })
}

/// The reconstructed imp equals a full `simulate` run with the same draws.
#[allow(clippy::too_many_arguments)]
fn check_case(
    scene: &Scene,
    ex: &Exhaustive,
    leaf: &Leaf,
    pc: &PostCase,
    row: i32,
    x: f32,
    rnd: f32,
    order: Order,
    fl: &Flight,
    base_y: f32,
    walk: &[(i32, ImpRect)],
) {
    let setup = Setup {
        row,
        chill: ex.chill,
        freeze: leaf.freeze,
        ice: ex.ice,
    };
    let choices = Choices {
        garg_freezes: padded(&leaf.draws),
        imp_freezes: padded(&pc.draws),
        garg_vel_x: 0.3,
        imp_vel_x: pc.vel,
    };
    let run = simulate(scene, &setup, x, rnd, &choices).expect("throws");
    assert_eq!(run.release.tick, leaf.tick);
    let trace = &run.imps[ORDERS.iter().position(|&o| o == order).unwrap()];
    assert_eq!((trace.normal, trace.bite), (pc.post.normal, pc.post.bite));
    let first = leaf.tick + (order == Order::ImpFirst) as i32;
    let mut want = vec![None; (first - leaf.tick) as usize];
    want.extend(
        fl.states
            .iter()
            .map(|&(x, ys, h)| Some(rect_of(x, ys, h, base_y))),
    );
    let landing = first + fl.states.len() as i32 - 1;
    let mut last = *want.last().unwrap();
    let mut walk = walk.iter().peekable();
    for t in landing + 1..=pc.post.bite {
        if let Some(&(_, r)) = walk.next_if(|w| w.0 == t) {
            last = Some(r);
        }
        want.push(last);
    }
    assert_eq!(trace.rects, want, "x={x} rnd={rnd} order={order:?}");
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::constants::IMP_S72_TIME_OF_SLOW_CD_AT_BIRTH;

    fn choices(garg_freezes: &[u32], imp_freezes: &[u32]) -> Choices {
        Choices {
            garg_freezes: garg_freezes.to_vec(),
            imp_freezes: imp_freezes.to_vec(),
            garg_vel_x: 0.37,
            imp_vel_x: 0.23,
        }
    }

    fn setup(chill: i32, ice: &[i32]) -> Setup<'_> {
        Setup {
            row: 2,
            chill,
            freeze: 0,
            ice,
        }
    }

    /// Progress (in chilled-tick units) of the throw after ticks 1..i-1.
    fn progress(i: i32, r: i32) -> i32 {
        2 * (i - 1) - cmp::min(i - 1, cmp::max(r - 1, 0))
    }

    #[test]
    fn release_tick_without_ice() {
        for r in 0..400 {
            let release = simulate_garg(700., &setup(r, &[]), &choices(&[], &[])).unwrap();
            assert_eq!(release.tick, 106 + cmp::min(r, 210) / 2, "r = {r}");
            assert_eq!(release.chill, cmp::max(r - release.tick, 0), "r = {r}");
            assert_eq!(release.garg_x, 700.);
        }
        assert!(simulate_garg(400., &setup(0, &[]), &choices(&[], &[])).is_none());
    }

    #[test]
    fn frozen_at_activation_starts_throw_at_thaw() {
        for (freeze, start) in [(0, 1), (1, 1), (2, 2), (450, 450)] {
            let s = Setup {
                freeze,
                ..setup(0, &[])
            };
            let release = simulate_garg(700., &s, &choices(&[], &[])).unwrap();
            assert_eq!(release.tick, start + 105, "freeze = {freeze}");
        }
    }

    #[test]
    fn s72_duration_matches_table() {
        for c in 0..=200 {
            let mut imp = ImpState::thrown(700., 0., c + 1, false);
            imp.h = 0.01;
            imp.vz = 0.;
            assert!(imp.update(false, 0.3).landed);
            let mut ticks = 0;
            while !imp.update(false, 0.3).normal {
                ticks += 1;
            }
            let expected = IMP_S72_TIME_OF_SLOW_CD_AT_BIRTH[cmp::min(c + 1, 51) as usize];
            assert_eq!(ticks + 1, expected, "chill after landing update = {c}");
        }
    }

    #[test]
    fn ice_during_throw_and_lost_throw() {
        for r in [0, 1, 2, 50, 150, 209, 210, 211, 300, 1500] {
            let t_s = 106 + cmp::min(r, 210) / 2;
            for k in [0, 37, 100, 200] {
                let i2 = t_s - 1;
                let c = choices(&[k], &[]);
                let ice2 = [i2];
                let ice2_release = simulate_garg(700., &setup(r, &ice2), &c).unwrap();
                let n2 = ice2_release.garg_freezes[0];
                let cold2 = cmp::max(r - (i2 - 1), 0) > 0;
                assert_eq!(n2, freeze_duration(cold2, k));
                assert_eq!(
                    ice2_release.tick,
                    i2 + n2 + 209 - progress(i2, r),
                    "r={r} k={k}"
                );

                let i3 = t_s;
                let ice3 = [i3];
                let ice3_release = simulate_garg(700., &setup(r, &ice3), &c).unwrap();
                let n3 = ice3_release.garg_freezes[0];
                assert_eq!(
                    ice3_release.tick,
                    i3 + n3 + 494 - progress(i3, r),
                    "r={r} k={k}"
                );
                assert!(ice3_release.garg_x < 700. && ice3_release.garg_x > 699.6);
                if n2 == n3 {
                    let gap = ice3_release.tick - ice2_release.tick;
                    let fast_before_ice3 = r - i2 <= 0;
                    assert_eq!(gap, if fast_before_ice3 { 284 } else { 285 }, "r={r} k={k}");
                }
            }
        }
        // After the step following the lost throw the garg no longer throws.
        let x = 400.1;
        assert!(simulate_garg(x, &setup(0, &[]), &choices(&[], &[])).is_some());
        assert!(simulate_garg(x, &setup(0, &[106]), &choices(&[0], &[])).is_none());
    }

    #[test]
    fn ice_during_flight_keeps_trajectory() {
        for scene in [Scene::DE, Scene::RE] {
            for garg_x in [600., 750., 850.] {
                let c = choices(&[], &[]);
                let plain = simulate(&scene, &setup(0, &[]), garg_x, 30., &c).unwrap();
                let ice = [plain.release.tick + 10];
                let iced = simulate(&scene, &setup(0, &ice), garg_x, 30., &c).unwrap();
                assert_eq!(plain.release, iced.release);
                for o in 0..2 {
                    let (a, b) = (&plain.imps[o], &iced.imps[o]);
                    assert_eq!(a.landing, b.landing);
                    assert!(a.landing > ice[0]);
                    let n = (a.landing - plain.release.tick + 1) as usize;
                    assert_eq!(a.rects[..n], b.rects[..n]);
                    // Chilled for the whole landing: 51 ticks from the landing update.
                    assert_eq!(b.normal - b.landing, 51);
                    assert!((0..8).contains(&(b.bite - b.normal)));
                }
            }
        }
    }

    #[test]
    fn orders_are_shifted_without_ice() {
        let scene = Scene::RE;
        let run = simulate(&scene, &setup(0, &[]), 700., 0., &choices(&[], &[])).unwrap();
        let [low, high] = &run.imps;
        assert_eq!(low.rects[1..], high.rects[..]);
        assert_eq!(low.normal, high.normal + 1);
        assert_eq!(low.bite, high.bite + 1);
        let (eat, _) = judge_reference(
            &scene,
            &Explode::of_cob(
                &super::super::Cob::Roof {
                    row: 2,
                    col: 4.,
                    cob_col: 1,
                },
                &scene,
            ),
            &setup(0, &[]),
            &[(700., 0.)],
            &[choices(&[], &[])],
        );
        assert_eq!(eat, run.eat());
    }

    #[test]
    fn imp_freeze_needs_normal_state() {
        let scene = Scene::DE;
        let c = choices(&[], &[50]);
        let plain = simulate(&scene, &setup(0, &[]), 700., 0., &c).unwrap();
        for o in 0..2 {
            let normal = plain.imps[o].normal;
            // One tick early the imp is still landing: chilled only.
            let early = [normal];
            let run = simulate(&scene, &setup(0, &early), 700., 0., &c).unwrap();
            assert!(run.imps[o].imp_freezes.is_empty());
            let ice = [plain.imps[o].iceable()];
            let run = simulate(&scene, &setup(0, &ice), 700., 0., &c).unwrap();
            let trace = &run.imps[o];
            // Chill ran out long before, so the freeze is a warm one.
            assert_eq!(trace.imp_freezes, vec![450]);
            let thaw = ice[0] + 450 - 1;
            assert!((0..8).contains(&(trace.bite - thaw)));
            let i = (ice[0] - run.release.tick) as usize;
            let frozen = &trace.rects[i..i + 449];
            assert!(frozen.iter().all(|r| *r == frozen[0]));
        }
    }
}
