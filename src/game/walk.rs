//! Imp timeline after landing: the landing anim (S72), then walking (S0) until its first bite,
//! under the chill and ice of the wave.
//!
//! Model assumption: a plant to eat is at the landing spot, so the first bite is the first S0
//! update with `age % L == 0` (L = 8 while chilled, else 4, Zombie::CheckIfPreyCaught),
//! whatever the imp's position. The imp walks in every unfrozen update from the one it turns
//! normal (T0, StartWalkAnim(0)) through the bite, then stands still.
//!
//! Ice (plant phase, before every zombie update of the tick) chills a flying or landing imp
//! (max(2000, chill), the anim rate follows at once) but cannot freeze it; an S0 imp is frozen
//! for RandRangeInt(300, 400) (chilled or frozen) or (400, 600) ticks, during which it neither
//! walks nor checks for a bite, while its age still grows.

use std::collections::HashMap;

/// `_ground` x of Zombie_imp.reanim, anim_walk frames 0..=32.
const IMP_GROUND_X: [f32; 33] = [
    -59.8, -56.5, -53.2, -49.9, -47.8, -45.7, -43.5, -40.3, -37.1, -33.9, -33.0, -32.2, -31.3,
    -30.4, -28.7, -26.9, -25.2, -21.3, -17.4, -13.5, -12.3, -11.2, -10.0, -7.8, -5.5, -3.3, -2.2,
    -1.1, -0.1, 0.9, 1.6, 2.4, 3.1,
];
/// Walk speed `mVelX` range drawn at T0 (Zombie::PickRandomSpeed).
const VEL_X: [f32; 2] = [0.23, 0.37];
pub(super) const OPEN: i32 = i32::MAX;

/// Ticks `(first, last or OPEN)` in a walk state.
pub(super) type Seg = (i32, i32, u32);

#[derive(Clone, Copy)]
struct Node {
    /// Walked distance for the slowest and the fastest imp.
    d: [f64; 2],
    anim: [f32; 2],
}

/// Walk states: node 0 is "not walked"; every other node is one more step (chilled or not)
/// from its parent. The walked distance is monotone in `mVelX`, so its range is the two
/// extremes.
pub(super) struct Walks {
    nodes: Vec<Node>,
    next: HashMap<(u32, bool), u32>,
}

impl Walks {
    pub(super) fn new() -> Walks {
        Walks {
            nodes: vec![Node {
                d: [0.; 2],
                anim: [0.; 2],
            }],
            next: HashMap::new(),
        }
    }

    pub(super) fn step(&mut self, id: u32, chilled: bool) -> u32 {
        if let Some(&n) = self.next.get(&(id, chilled)) {
            return n;
        }
        let mut node = self.nodes[id as usize];
        let frames = IMP_GROUND_X.len() as f32;
        let one_over_speed = frames / (IMP_GROUND_X[32] - IMP_GROUND_X[0]);
        for (e, vel_x) in VEL_X.iter().enumerate() {
            let mut rate = vel_x * one_over_speed * 47.;
            if chilled {
                rate *= 0.5;
            }
            let seg = ((node.anim[e] * 32.).floor() as usize).min(31);
            let dx = IMP_GROUND_X[seg + 1] - IMP_GROUND_X[seg];
            let speed = (dx as f64 * 0.01f32 as f64 * rate as f64) as f32;
            node.d[e] += speed as f64;
            let mut anim = (node.anim[e] as f64 + 0.01f32 as f64 * rate as f64 / 33.) as f32;
            if anim >= 1. {
                anim -= 1.;
            }
            node.anim[e] = anim;
        }
        let n = self.nodes.len() as u32;
        self.nodes.push(node);
        self.next.insert((id, chilled), n);
        n
    }

    /// Walked distance range of walk state `id`.
    pub(super) fn d_range(&self, id: u32) -> (f64, f64) {
        let d = self.nodes[id as usize].d;
        (d[0].min(d[1]), d[0].max(d[1]))
    }
}

/// What the imp's post-landing timeline depends on, relative to its release tick s: the chill
/// it inherits from the garg and the later ice ticks. Values past the horizon (the latest tick
/// the timeline reads) are clipped so that equivalent releases share one profile.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(super) struct Profile {
    c0: i32,
    ices: Vec<i32>,
    horizon: i32,
}

impl Profile {
    /// `c0`: imp chill at creation; `ices`: ice ticks after the release, relative to it (> 0);
    /// `k_max`: latest landing update.
    pub(super) fn new(c0: i32, ices: impl Iterator<Item = i32>, k_max: u32) -> Profile {
        // Landing update <= k_max (low-index imp one tick later), landing anim <= 51 ticks,
        // then at most 8 ticks to the bite; every ice that can still hit adds a freeze of at most
        // 600 ticks.
        let mut horizon = k_max as i32 + 1 + 51 + 8 + 2;
        let mut kept = Vec::new();
        for r in ices {
            debug_assert!(r > 0);
            if r <= horizon {
                kept.push(r);
                horizon = horizon.max(r + 600 + 10);
            }
        }
        Profile {
            c0: c0.clamp(0, horizon + 2),
            ices: kept,
            horizon,
        }
    }
}

/// Post-landing timeline of every landing update and update order for one profile. Ticks are
/// relative to the release; segments `(first, last, walk state)` (last = OPEN for every later
/// tick) cover the landed ticks of every random outcome, possibly overlapping.
pub(super) struct Lines {
    /// Per landing update (once per update order).
    pub(super) lines: Vec<(u32, Vec<Seg>)>,
    /// Earliest bite.
    pub(super) eat: i32,
    /// Latest tick at which an ice-shroom first freezes the imp (T0 + 1).
    pub(super) iceable: i32,
}

/// Chill after the update in each tick, per update order (0: the imp updates in its release
/// tick, 1: from the next tick on).
struct Chill {
    c: [Vec<i32>; 2],
}

impl Chill {
    fn new(p: &Profile) -> Chill {
        let n = p.horizon as usize + 2;
        let c = [0, 1].map(|o| {
            let mut last_ice: Option<i32> = None;
            (0..n as i32)
                .map(|i| {
                    if p.ices.binary_search(&i).is_ok() {
                        last_ice = Some(i);
                    }
                    // The inherited counter is decremented once per imp update; an ice sets 2000
                    // before the update of its tick.
                    let inherited = p.c0 - (i + 1 - o);
                    let iced = last_ice.map_or(0, |r| 1999 - (i - r));
                    inherited.max(iced).max(0)
                })
                .collect()
        });
        Chill { c }
    }

    fn chilled(&self, o: usize, i: i32) -> bool {
        self.c[o][i as usize] > 0
    }
}

/// Landing anim: PlayZombieReanim("anim_land", 6 frames, rate 24, halved while chilled), one
/// f32 advance per update from the landing update; the imp turns normal in the update after the
/// anim reaches 1.
fn t0_after_landing(chill: &Chill, o: usize, landing: i32) -> i32 {
    let mut a: f32 = 0.;
    let mut i = landing;
    loop {
        let rate = if chill.chilled(o, i) { 12. } else { 24. };
        a = (a as f64 + 0.01f32 as f64 * rate / 6.) as f32;
        i += 1;
        if a >= 1. {
            return i;
        }
    }
}

struct Branch {
    i: i32,
    id: u32,
    /// Freeze counter before the update of tick `i`.
    freeze: i32,
    /// The plant phase of tick `i` is already done.
    past_ice: bool,
    /// First tick of the current state.
    since: i32,
}

pub(super) fn lines(p: &Profile, ks: &[u32], walks: &mut Walks) -> Lines {
    let chill = Chill::new(p);
    let is_ice = |i: i32| p.ices.binary_search(&i).is_ok();
    let mut out = Vec::with_capacity(ks.len() * 2);
    let (mut eat, mut iceable) = (i32::MAX, i32::MIN);
    let mut memo: Vec<(i32, u32, bool)> = Vec::new();
    let mut stack = Vec::new();
    for &k in ks {
        for o in 0..2usize {
            let landing = k as i32 - 1 + o as i32;
            let t0 = t0_after_landing(&chill, o, landing);
            iceable = iceable.max(t0 + 1);
            let mut segs: Vec<(i32, i32, u32)> = Vec::new();
            memo.clear();
            stack.push(Branch {
                i: t0,
                id: 0,
                freeze: 0,
                past_ice: true,
                since: landing,
            });
            while let Some(mut b) = stack.pop() {
                loop {
                    if !b.past_ice && b.i > t0 && is_ice(b.i) {
                        let cold = chill.chilled(o, b.i - 1) || b.freeze > 0;
                        if b.since < b.i {
                            segs.push((b.since, b.i - 1, b.id));
                        }
                        if !memo.contains(&(b.i, b.id, cold)) {
                            memo.push((b.i, b.id, cold));
                            let (lo, hi) = super::throw::freeze_range(cold);
                            for freeze in lo..=hi {
                                stack.push(Branch {
                                    i: b.i,
                                    id: b.id,
                                    freeze,
                                    past_ice: true,
                                    since: b.i,
                                });
                            }
                        }
                        break;
                    }
                    b.past_ice = false;
                    if b.freeze > 0 {
                        let thaw = b.i + b.freeze - 1;
                        let next_ice = p.ices.iter().find(|&&r| r > b.i && r <= thaw);
                        if let Some(&r) = next_ice {
                            b.freeze -= r - b.i;
                            b.i = r;
                            continue;
                        }
                        b.i = thaw;
                        b.freeze = 0;
                    }
                    let chilled = chill.chilled(o, b.i);
                    let id = walks.step(b.id, chilled);
                    if b.since < b.i {
                        segs.push((b.since, b.i - 1, b.id));
                    }
                    b.since = b.i;
                    b.id = id;
                    let age = b.i + 1 - o as i32;
                    if age % if chilled { 8 } else { 4 } == 0 {
                        segs.push((b.i, OPEN, b.id));
                        eat = eat.min(b.i);
                        break;
                    }
                    b.i += 1;
                    assert!(b.i <= p.horizon, "imp timeline past its horizon");
                }
            }
            out.push((k, compact(segs)));
        }
    }
    Lines {
        lines: out,
        eat,
        iceable,
    }
}

/// Merges overlapping or adjacent segments of the same state.
fn compact(mut segs: Vec<(i32, i32, u32)>) -> Vec<(i32, i32, u32)> {
    segs.sort_by_key(|&(a, _, id)| (id, a));
    let mut out: Vec<(i32, i32, u32)> = Vec::with_capacity(segs.len());
    for s in segs {
        match out.last_mut() {
            Some(l) if l.2 == s.2 && (l.1 == OPEN || s.0 <= l.1 + 1) => l.1 = l.1.max(s.1),
            _ => out.push(s),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::constants::IMP_S72_TIME_OF_SLOW_CD_AT_BIRTH;

    #[test]
    fn landing_anim_matches_table() {
        // Table index: chill before the landing update's decrement.
        for c in 0..120 {
            let p = Profile::new(c + 10, std::iter::empty(), 20);
            let chill = Chill::new(&p);
            // Landing at update 11 (high-index imp: tick 10): chill before it is c0 - 10.
            let t0 = t0_after_landing(&chill, 0, 10);
            let want = IMP_S72_TIME_OF_SLOW_CD_AT_BIRTH[c.clamp(0, 51) as usize];
            assert_eq!(t0 - 10, want, "c={c}");
        }
    }

    #[test]
    fn walk_speed_range() {
        let mut w = Walks::new();
        let a = w.step(0, false);
        let (lo, hi) = w.d_range(a);
        assert!(
            (lo - 0.187).abs() < 1e-3 && (hi - 0.301).abs() < 1e-3,
            "{lo} {hi}"
        );
        let b = w.step(0, true);
        let (lo, hi) = w.d_range(b);
        assert!(
            (lo - 0.0935).abs() < 1e-3 && (hi - 0.1505).abs() < 1e-3,
            "{lo} {hi}"
        );
        assert_eq!(w.step(0, true), b);
    }

    #[test]
    fn freeze_in_s0_delays_bite() {
        // Unchilled imp landing at update 50; ice lands 2 ticks after T0.
        let base = Profile::new(0, std::iter::empty(), 60);
        let mut w = Walks::new();
        let plain = lines(&base, &[50], &mut w);
        let t0 = plain.iceable - 1 - 1; // low-index imp's T0 is one later
        let iced = Profile::new(0, [t0 + 1].into_iter(), 60);
        let l = lines(&iced, &[50], &mut w);
        // The high-index imp turns normal at t0 and is frozen from t0 + 1 unless it bites first.
        assert!(l.eat >= plain.eat);
        assert_eq!(l.iceable, plain.iceable);
    }
}
