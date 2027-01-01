//! Gargantuar throw under ice, tick by tick from activation (tick 0, the cob's projectile phase).
//!
//! Per tick (Board::UpdateGameObjects): an ice-shroom acts in the plant phase (HitIceTrap: chill
//! = max(2000, chill), freeze counter overwritten with RandRangeInt(300, 400) if the garg is
//! chilled or frozen at that moment, else RandRangeInt(400, 600)); then the garg's zombie phase
//! (UpdatePlaying) decrements both counters and runs its actions only if not frozen; the body
//! reanim advances at the end of the update (Reanimation::Update), by nothing while frozen.
//!
//! anim_throw has 34 frames at rate 24 (12 when chilled): 2u per tick (1u chilled), u = 0.12/34.
//! The release event 0.74 is 209.67u and fires in the update whose window [last, anim) holds it
//! (last > 0); the anim ends at 1.0 = 283.33u. Both thresholds are far from a multiple of u, so
//! integer progress in u is exact. A frozen tick sets last = anim, so an ice on the tick that
//! would release skips the event: the throw is lost, the anim plays out, the garg turns normal
//! (StartWalkAnim + one walk step in the same update) and throws again one update later.

use std::collections::BTreeMap;

const RELEASE_LAST_MAX: i16 = 209;
const RELEASE_ANIM_MIN: i16 = 210;
const ANIM_END: i16 = 284;

/// Ice as seen by the garg and its imp, on the activation clock (activation at tick 0).
#[derive(Clone, Debug)]
pub struct IceTimeline {
    /// Garg chill counter at the end of tick 0.
    chill0: i32,
    /// Range of the garg freeze counter at the end of tick 0 (0 = not frozen).
    freeze0: (i32, i32),
    /// Ice ticks after activation, ascending.
    post: Vec<i32>,
}

/// Freeze counter range set by an ice-shroom.
pub(super) fn freeze_range(cold: bool) -> (i32, i32) {
    if cold {
        (300, 400)
    } else {
        (400, 600)
    }
}

impl IceTimeline {
    /// `pre`: ice ticks relative to activation (<= 0), ascending; `post`: ice ticks relative to
    /// activation (> 0).
    pub fn new(pre: &[i32], post: &[i32]) -> IceTimeline {
        let (chill0, freeze0) = match pre.last() {
            None => (0, (0, 0)),
            Some(&p) => {
                let cold = pre
                    .iter()
                    .rev()
                    .nth(1)
                    .is_some_and(|&q| p - q < super::ICE_SLOW_TOTAL_TIME);
                let (a, b) = freeze_range(cold);
                // Set in the plant phase of tick p, decremented from the zombie phase of p on.
                ((1999 + p).max(0), ((a - 1 + p).max(0), (b - 1 + p).max(0)))
            }
        };
        let mut post = post.to_vec();
        post.sort();
        post.dedup();
        IceTimeline {
            chill0,
            freeze0,
            post,
        }
    }

    /// Chill counter at the end of tick `t >= 0` of a zombie that had `chill0` at the end of
    /// tick 0 and was decremented every tick since (the garg).
    pub(super) fn garg_chill(&self, t: i32) -> i32 {
        let last_ice = self.post.iter().rev().find(|&&i| i <= t);
        let from_ice = last_ice.map_or(0, |&i| 1999 - (t - i));
        (self.chill0 - t).max(from_ice).max(0)
    }

    /// If the last ice before the activation may or may not still freeze the garg at it: the
    /// still-frozen and the thawed timelines.
    pub(super) fn split_at_activation(&self) -> Option<(IceTimeline, IceTimeline)> {
        let (lo, hi) = self.freeze0;
        (lo == 0 && hi > 0).then(|| {
            (
                IceTimeline {
                    freeze0: (1, hi),
                    ..self.clone()
                },
                IceTimeline {
                    freeze0: (0, 0),
                    ..self.clone()
                },
            )
        })
    }

    /// Ice ticks after activation.
    pub(super) fn post(&self) -> &[i32] {
        &self.post
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Garg {
    /// Freeze counter at the end of the previous tick.
    freeze: i32,
    throwing: bool,
    last: i16,
    anim: i16,
    /// Walk steps taken after lost throws: count and chilled flags (bit i = step i).
    steps: u8,
    step_chill: u32,
}

/// Release ticks (relative to activation) of the imp, grouped by the walk steps the garg took
/// after lost throws (chilled flag per step). Every random freeze duration is enumerated.
pub(super) fn releases(ice: &IceTimeline) -> Vec<(Vec<bool>, Vec<i32>)> {
    let mut states: Vec<Garg> = (ice.freeze0.0..=ice.freeze0.1)
        .map(|freeze| Garg {
            freeze,
            throwing: false,
            last: 0,
            anim: 0,
            steps: 0,
            step_chill: 0,
        })
        .collect();
    let mut out: BTreeMap<(u8, u32), Vec<i32>> = BTreeMap::new();
    let mut next = Vec::new();
    let mut t = 0;
    while !states.is_empty() {
        t += 1;
        assert!(t < 100_000, "garg throw does not end");
        let iced = ice.post.binary_search(&t).is_ok();
        let chilled_before = ice.garg_chill(t - 1) > 0;
        let chilled = ice.garg_chill(t) > 0;
        next.clear();
        let mut update = |mut g: Garg| {
            if g.freeze > 0 {
                g.freeze -= 1;
            }
            let active = g.freeze == 0;
            if active {
                if !g.throwing {
                    g.throwing = true;
                    g.last = -1;
                    g.anim = 0;
                } else if g.last >= 1 && g.last <= RELEASE_LAST_MAX && g.anim >= RELEASE_ANIM_MIN {
                    out.entry((g.steps, g.step_chill)).or_default().push(t);
                    return;
                } else if g.anim >= ANIM_END {
                    g.throwing = false;
                    assert!(g.steps < 32, "too many lost throws");
                    g.step_chill |= (chilled as u32) << g.steps;
                    g.steps += 1;
                }
            }
            if g.throwing {
                g.last = g.anim;
                if active {
                    g.anim = (g.anim + if chilled { 1 } else { 2 }).min(ANIM_END);
                }
            }
            next.push(g);
        };
        for &g in &states {
            if iced {
                let (a, b) = freeze_range(chilled_before || g.freeze > 0);
                for freeze in a..=b {
                    update(Garg { freeze, ..g });
                }
            } else {
                update(g);
            }
        }
        next.sort();
        next.dedup();
        std::mem::swap(&mut states, &mut next);
    }
    out.into_iter()
        .map(|((n, bits), mut ss)| {
            ss.sort();
            ss.dedup();
            ((0..n).map(|i| bits >> i & 1 == 1).collect(), ss)
        })
        .collect()
}

/// One walk step of a garg that has just turned normal (StartWalkAnim: anim_walk from time 0,
/// speed from the `_ground` track, Zombie::UpdateZombieWalking), for walk speed `vel_x`.
pub(super) fn garg_step(vel_x: f32, chilled: bool) -> f32 {
    // Zombie_gargantuar.reanim `_ground` x at anim_walk frames 22 (first), 23 and 70 (last).
    let (x0, x1, x_last) = (-79.8f32, -75.3f32, 44.3f32);
    let frames = 49f32;
    let mut rate = vel_x * (frames / (x_last - x0)) * 47.;
    if chilled {
        rate *= 0.5;
    }
    ((x1 - x0) as f64 * 0.01f32 as f64 * rate as f64) as f32
}

/// Garg x range after the walk steps `steps` from `[min, max]` (walk speed in [0.23, 0.37]).
pub(super) fn shifted_x_range(min: f32, max: f32, steps: &[bool]) -> (f32, f32) {
    steps.iter().fold((min, max), |(lo, hi), &c| {
        (lo - garg_step(0.37, c), hi - garg_step(0.23, c))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn only(ice: &IceTimeline) -> Vec<i32> {
        let r = releases(ice);
        assert_eq!(r.len(), 1);
        assert!(r[0].0.is_empty());
        r[0].1.clone()
    }

    #[test]
    fn release_matches_chill_table() {
        // Release tick = 106 + floor(min(r, 210) / 2), r = chill at the end of tick 0.
        for r in 0..600 {
            let ice = IceTimeline {
                chill0: r,
                freeze0: (0, 0),
                post: vec![],
            };
            assert_eq!(only(&ice), vec![106 + r.min(210) / 2], "r={r}");
            if r <= 210 {
                assert_eq!(
                    106 + r.min(210) / 2,
                    crate::constants::IMP_SPAWN_TIME_OF_SLOW_CD_AT_COB_TIME[r as usize] + 1
                );
            }
        }
    }

    #[test]
    fn ice_during_throw_and_on_release_tick() {
        // ICE2: ice one tick before the release (r = 0, release 106): T = I + N + 209 - P(I).
        let ice2 = releases(&IceTimeline::new(&[], &[105]));
        assert_eq!(ice2.len(), 1);
        assert_eq!(ice2[0].1, (506..=706).collect::<Vec<_>>());
        // ICE3: ice on the release tick loses the throw; the re-throw releases 284 ticks later,
        // after one chilled walk step.
        let ice3 = releases(&IceTimeline::new(&[], &[106]));
        assert_eq!(ice3.len(), 1);
        assert_eq!(ice3[0].0, vec![true]);
        assert_eq!(ice3[0].1, (790..=990).collect::<Vec<_>>());
        // Ice at tick 1 blocks the throw start: release at I + N + 209.
        let early = releases(&IceTimeline::new(&[], &[1]));
        assert_eq!(early[0].1, (610..=810).collect::<Vec<_>>());
        // Chilled throw (r >= 210): ice on the release tick 211.
        let ice = IceTimeline::new(&[-1788], &[211]);
        assert_eq!(ice.chill0, 211);
        let r = releases(&ice);
        assert_eq!(r[0].0, vec![true]);
        // I + N + 494 - P(I), P(211) = 210 (chilled), N in [300, 400].
        assert_eq!(r[0].1, (795..=895).collect::<Vec<_>>());
    }

    #[test]
    fn frozen_at_activation() {
        // Ice at activation tick 0 (not chilled before): frozen until N - 1, release N + 209.
        let ice = IceTimeline::new(&[0], &[]);
        assert_eq!(ice.freeze0, (399, 599));
        assert_eq!(only(&ice), (609..=809).collect::<Vec<_>>());
        // Thawed long before activation.
        let ice = IceTimeline::new(&[-700], &[]);
        assert_eq!(ice.freeze0, (0, 0));
        assert_eq!(only(&ice), vec![211]);
        // Partly thawed: counter range includes 0.
        let ice = IceTimeline::new(&[-500], &[]);
        assert_eq!(ice.freeze0, (0, 99));
        let s = only(&ice);
        assert_eq!(s.first(), Some(&211));
        assert_eq!(s.last(), Some(&(99 + 210)));
    }

    #[test]
    fn garg_step_range() {
        let (a, b) = (garg_step(0.23, true), garg_step(0.37, true));
        assert!(0.09 < a && a < b && b < 0.16, "{a} {b}");
        assert!((garg_step(0.37, false) - 2. * b).abs() < 1e-6);
    }
}
