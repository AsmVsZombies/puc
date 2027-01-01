//! Integer evaluation of the zmc walking model.
//!
//! An animated walker advances its animation phase by `w·k` frames per update (`w` = 2 normal,
//! 1 chilled, 0 frozen), starting at phase `c0·k`; each update moves it by the ground offset of
//! frame `⌊phase⌋` scaled to `w·k`, rounded to 2^-14 px (half away from zero). `k` ranges over
//! `[k_min, k_max]`. Between two consecutive points of the Farey sequence of the plan's order the
//! frame sequence is fixed, so the walked distance is evaluated at each point `l` (slowest) and
//! at the left limit `r⁻` of the next point (frames of `l`, steps of `r`). `k = p/q` is a Farey
//! point or a speed endpoint and the phase is an integer numerator over `q`.
//!
//! Freezes: only the shortest and the longest freeze of each ice are walked. Once a slowdown
//! ends, the following normal walk starts from a phase that depends on the freeze length, so a
//! middle length can be slightly more extreme (measured up to 0.31 px); results are approximate.
//!
//! Displacements are in units of 2^-14 px.

use super::common::*;
use rayon::prelude::*;
use std::ops::RangeInclusive;

/// How the walker reacts to ice.
#[derive(Clone, Copy, Debug)]
pub struct IceRules {
    pub freeze_immune: bool,
    pub chill_immune: bool,
    /// In water every freeze lasts 300.
    pub water: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Pick {
    Extremes,
    Shortest,
    Longest,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Run {
    w: i64,
    len: i64,
}

/// Realization tree: shared runs, then one child per distinct freeze length of the next ice.
struct Node {
    runs: Vec<Run>,
    children: Vec<Node>,
}

fn push(runs: &mut Vec<Run>, w: i64, len: i64) {
    if len > 0 {
        runs.push(Run { w, len });
    }
}

/// `ice`: sorted, deduped ticks relative to the walk (update 1 is its first move), at most
/// `t_end`. Ticks <= 0 already happened: their slowdown carries over (their freeze is over).
/// An ice at `I` acts in update `I`'s plant phase (AvZ effect tick).
fn build(walk: &Problem, ice: &[i64], t_end: i64, pick: Pick) -> Node {
    let mut root = Node {
        runs: vec![],
        children: vec![],
    };
    if walk.rules.chill_immune {
        push(&mut root.runs, 2, t_end);
        return root;
    }
    let (past, fut) = ice.split_at(ice.partition_point(|&i| i <= 0));
    let past = past.last().copied();
    let first = fut.first().map_or(t_end, |&i| i - 1);
    let slow_end = past.map_or(0, |i| i + 1998);
    push(&mut root.runs, 1, min(slow_end, first));
    push(&mut root.runs, 2, first - max(slow_end, 0));
    if !fut.is_empty() {
        root.children = segment(walk, fut, past, 0, t_end, pick);
    }
    root
}

fn segment(
    walk: &Problem,
    ice: &[i64],
    past: Option<i64>,
    j: usize,
    t_end: i64,
    pick: Pick,
) -> Vec<Node> {
    let i0 = ice[j];
    let end = if j + 1 < ice.len() {
        ice[j + 1] - 1
    } else {
        t_end
    };
    let prev = if j > 0 { Some(ice[j - 1]) } else { past };
    // The slowdown lasts until update I + 1998, so an ice 2000+ ticks later is a primary freeze.
    let primary = prev.is_none_or(|p| i0 - p >= 2000);
    let (lo, hi) = if walk.rules.freeze_immune {
        (1, 1)
    } else if walk.rules.water || walk.in_pool.contains(&i0) {
        (300, 300)
    } else if primary {
        (400, 600)
    } else {
        (300, 400)
    };
    let choices: Vec<i64> = match pick {
        Pick::Extremes => vec![lo, hi],
        Pick::Shortest => vec![lo],
        Pick::Longest => vec![hi],
    };
    let mut out: Vec<Node> = Vec::new();
    for f in choices {
        // Frozen in updates I..=I+F-2, chilled until I+1998, normal from I+1999.
        let mut runs = Vec::new();
        push(&mut runs, 0, min(i0 + f - 2, end) - i0 + 1);
        push(&mut runs, 1, min(i0 + 1998, end) - (i0 + f - 1) + 1);
        push(&mut runs, 2, end - (i0 + 1999) + 1);
        if out.iter().any(|n| n.runs == runs) {
            continue;
        }
        let children = if j + 1 < ice.len() {
            segment(walk, ice, past, j + 1, t_end, pick)
        } else {
            vec![]
        };
        out.push(Node { runs, children });
    }
    out
}

/// Largest phase multiplier `c` (phase = c·k) whose frame is read, and whether any update is chilled.
fn order_info(node: &Node, c: i64, acc: &mut (i64, bool)) {
    let mut c = c;
    for r in &node.runs {
        if r.w > 0 {
            acc.0 = max(acc.0, c + r.w * (r.len - 1));
            acc.1 |= r.w == 1;
            c += r.w * r.len;
        }
    }
    for ch in &node.children {
        order_info(ch, c, acc);
    }
}

const MAX_FRAMES: usize = 64;

#[derive(Clone, Copy)]
struct Steps {
    norm: [i64; MAX_FRAMES],
    chill: [i64; MAX_FRAMES],
}

// round(x / d), halves away from zero (num_rational's `round`), d > 0.
fn rnd(x: i128, d: i128) -> i64 {
    if let (Ok(x), Ok(d)) = (i64::try_from(x), i64::try_from(d)) {
        if x.unsigned_abs() < (1 << 61) && d < (1 << 61) {
            return if x >= 0 {
                (2 * x + d) / (2 * d)
            } else {
                -((-2 * x + d) / (2 * d))
            };
        }
    }
    let v = if x >= 0 {
        (2 * x + d) / (2 * d)
    } else {
        -((-2 * x + d) / (2 * d))
    };
    i64::try_from(v).expect("step overflow")
}

/// Ground offsets per frame (0.1 px) of an animation, or a constant speed.
enum Shape {
    Anim(Vec<i64>),
    Constant,
}

impl Shape {
    fn frames(&self) -> usize {
        match self {
            Shape::Anim(a) => a.len(),
            Shape::Constant => 1,
        }
    }

    // Per-update steps at k = p/q (animation) or speed p/q (constant).
    fn steps(&self, p: i64, q: i64) -> Steps {
        let mut s = Steps {
            norm: [0; MAX_FRAMES],
            chill: [0; MAX_FRAMES],
        };
        match self {
            Shape::Anim(a) => {
                let m = a.len() as i128;
                let d = 10 * m * q as i128;
                let kk = (m + 1) * p as i128 * 16384;
                for (i, &ai) in a.iter().enumerate() {
                    let x = ai as i128 * kk;
                    s.chill[i] = rnd(x, d);
                    s.norm[i] = rnd(2 * x, d);
                }
            }
            Shape::Constant => {
                s.norm[0] = rnd(p as i128 * 16384, q as i128);
                s.chill[0] = rnd(p as i128 * 16384 * 2, q as i128 * 5);
            }
        }
        s
    }
}

#[derive(Clone, Copy)]
struct St {
    f: usize,
    rem: i64,
    dl: i64,
    dr: i64,
    t: usize,
}

struct Ctx<'a> {
    m: usize,
    p: i64,
    q: i64,
    sl: &'a Steps,
    sr: &'a Steps,
}

/// Per-tick extremes for ticks `from..from + lo.len()`: `lo[t - from]` = min walked distance
/// (slowest), `hi[t - from]` = max (fastest).
pub struct Track {
    pub from: usize,
    pub lo: Vec<i64>,
    pub hi: Vec<i64>,
}

impl Track {
    fn new(from: usize, to: usize) -> Track {
        let n = (to + 1).saturating_sub(from);
        let mut tr = Track {
            from,
            lo: vec![i64::MAX; n],
            hi: vec![i64::MIN; n],
        };
        if from == 0 && n > 0 {
            tr.lo[0] = 0;
            tr.hi[0] = 0;
        }
        tr
    }

    pub fn merge(mut self, o: Track) -> Track {
        for (a, b) in self.lo.iter_mut().zip(&o.lo) {
            *a = min(*a, *b);
        }
        for (a, b) in self.hi.iter_mut().zip(&o.hi) {
            *a = max(*a, *b);
        }
        self
    }
}

// Ticks t + 1..=t + n moving by a (slowest) / b (fastest) per tick; only the track's range is kept.
#[inline(always)]
fn record(tr: &mut Track, t: usize, n: usize, dl: i64, dr: i64, a: i64, b: i64) {
    let first = (t + 1).max(tr.from);
    let last = (t + n + 1).min(tr.from + tr.lo.len()); // exclusive
    if first >= last {
        return;
    }
    let j0 = (first - t) as i64;
    let lo = &mut tr.lo[first - tr.from..last - tr.from];
    for (j, v) in lo.iter_mut().enumerate() {
        *v = min(*v, dl + (j0 + j as i64) * a);
    }
    let hi = &mut tr.hi[first - tr.from..last - tr.from];
    for (j, v) in hi.iter_mut().enumerate() {
        *v = max(*v, dr + (j0 + j as i64) * b);
    }
}

fn walk<const REC: bool>(c: &Ctx, st: &mut St, run: Run, tr: &mut Track) {
    let len = run.len;
    if run.w == 0 {
        if REC {
            record(tr, st.t, len as usize, st.dl, st.dr, 0, 0);
        }
        st.t += len as usize;
        return;
    }
    let (sl, sr) = if run.w == 2 {
        (&c.sl.norm, &c.sr.norm)
    } else {
        (&c.sl.chill, &c.sr.chill)
    };
    if c.m == 1 {
        if REC {
            record(tr, st.t, len as usize, st.dl, st.dr, sl[0], sr[0]);
        }
        st.dl += len * sl[0];
        st.dr += len * sr[0];
        st.t += len as usize;
        return;
    }
    let wp = run.w * c.p;
    let lc = (c.q + wp - 1) / wp;
    let mut n = len;
    let mut first = true;
    while n > 0 {
        let need = c.q - st.rem;
        // After a frame change the remainder is below w·p, so the frame lasts lc - 1 or lc ticks.
        let l = if first {
            (need + wp - 1) / wp
        } else if (lc - 1) * wp >= need {
            lc - 1
        } else {
            lc
        };
        first = false;
        let k = min(l, n);
        let (a, b) = (sl[st.f], sr[st.f]);
        if REC {
            record(tr, st.t, k as usize, st.dl, st.dr, a, b);
        }
        st.dl += k * a;
        st.dr += k * b;
        st.t += k as usize;
        n -= k;
        st.rem += k * wp;
        if st.rem >= c.q {
            st.rem -= c.q;
            st.f += 1;
            if st.f == c.m {
                st.f = 0;
            }
        }
    }
}

fn dfs<const REC: bool>(c: &Ctx, node: &Node, mut st: St, tr: &mut Track, leaf: &mut (i64, i64)) {
    for r in &node.runs {
        walk::<REC>(c, &mut st, *r, tr);
    }
    if node.children.is_empty() {
        leaf.0 = min(leaf.0, st.dl);
        leaf.1 = max(leaf.1, st.dr);
    }
    for ch in &node.children {
        dfs::<REC>(c, ch, st, tr, leaf);
    }
}

// Initial state at phase c0·p/q.
fn start(m: usize, c0: i64, p: i64, q: i64) -> St {
    let p0 = c0 * p;
    St {
        f: ((p0 / q) as usize) % m,
        rem: p0 % q,
        dl: 0,
        dr: 0,
        t: 0,
    }
}

fn modinv(a: i64, m: i64) -> i64 {
    let (mut r0, mut r1) = (a, m);
    let (mut s0, mut s1) = (1i64, 0i64);
    while r1 != 0 {
        let qt = r0 / r1;
        (r0, r1) = (r1, r0 - qt * r1);
        (s0, s1) = (s1, s0 - qt * s1);
    }
    debug_assert_eq!(r0, 1);
    s0.rem_euclid(m)
}

/// Largest a/b <= xn/xd with 1 <= b <= n (lowest terms).
fn farey_pred(xn: i64, xd: i64, n: i64) -> (i64, i64) {
    let mut best = (0i64, 1i64);
    let small = (xn as i128) * (n as i128) < (1i128 << 62);
    for b in 1..=n {
        let a = if small {
            xn * b / xd
        } else {
            ((xn as i128 * b as i128) / xd as i128) as i64
        };
        if (a as i128) * (best.1 as i128) > (best.0 as i128) * (b as i128) {
            best = (a, b);
        }
    }
    best
}

/// Successor of a/b in the Farey sequence of order n.
fn farey_succ(a: i64, b: i64, n: i64) -> (i64, i64) {
    if b == 1 {
        return (a * n + 1, n);
    }
    let d0 = (b - modinv(a.rem_euclid(b), b)) % b;
    let d = d0 + (n - d0) / b * b;
    ((a * d + 1) / b, d)
}

// Predecessor of the Farey term a/b in order n.
fn farey_prev(x: (i64, i64), n: i64) -> (i64, i64) {
    let (a, b) = x;
    if b == 1 {
        return (a * n - 1, n);
    }
    let d0 = modinv(a.rem_euclid(b), b);
    let d = d0 + (n - d0) / b * b;
    ((a * d - 1) / b, d)
}

fn lt(a: (i64, i64), b: (i64, i64)) -> bool {
    (a.0 as i128) * (b.1 as i128) < (b.0 as i128) * (a.1 as i128)
}

fn reduce(a: i64, b: i64) -> (i64, i64) {
    let g = num_integer::gcd(a, b);
    (a / g, b / g)
}

/// A walker: its gait, speed range, ice rules and starting phase multiplier.
pub struct Problem {
    shape: Shape,
    /// k range (animation) or speed range (constant), lowest terms.
    k_min: (i64, i64),
    k_max: (i64, i64),
    rules: IceRules,
    /// Part of a land animation spent entering or leaving the pool.
    pub(super) in_pool: RangeInclusive<i64>,
    c0: i64,
}

impl Problem {
    /// Animated walk with ground offsets `anim` (px per frame, one decimal). `c0` is the phase
    /// multiplier of the first update (2 at spawn, 0 after an animation restart).
    pub fn animation(anim: &[Num], speed: (Num, Num), rules: IceRules, c0: i64) -> Problem {
        let a: Vec<i64> = anim
            .iter()
            .map(|x| {
                let y = x * 10;
                assert!(y.is_integer(), "frame offsets must have one decimal");
                y.to_integer()
            })
            .collect();
        assert!(a.len() <= MAX_FRAMES);
        let m = a.len() as i64;
        let total: i64 = a.iter().sum();
        let scale = Num::new(47 * m, 20 * total);
        let k = |v: Num| {
            let r = v * scale;
            (*r.numer(), *r.denom())
        };
        Problem {
            k_min: k(speed.0),
            k_max: k(speed.1),
            shape: Shape::Anim(a),
            rules,
            in_pool: 0..=0,
            c0,
        }
    }

    pub fn constant(speed: (Num, Num), rules: IceRules) -> Problem {
        Problem {
            shape: Shape::Constant,
            k_min: (*speed.0.numer(), *speed.0.denom()),
            k_max: (*speed.1.numer(), *speed.1.denom()),
            rules,
            in_pool: 0..=0,
            c0: 0,
        }
    }

    /// The pool approach is short. Keep each speed interval separate here, because a dolphin
    /// retains the speed with which it first crossed the jump threshold. Within one interval
    /// both endpoints read the same frames. Frozen updates have already been taken out.
    pub(super) fn visit_speeds(
        &self,
        normal: i64,
        chilled: i64,
        mut visit: impl FnMut(f64, f64, &[i64], &[i64]),
    ) {
        let n = self.c0 + 2 * normal + chilled;
        let m = self.shape.frames();
        let mut a = farey_pred(self.k_min.0, self.k_min.1, n);
        let mut b = farey_succ(a.0, a.1, n);
        let mut l = self.k_min;
        let ratio = |k: (i64, i64)| (k.0 * self.k_min.1) as f64 / (k.1 * self.k_min.0) as f64;
        let mut tr = Track::new(0, (normal + chilled) as usize);
        loop {
            let r = if lt(b, self.k_max) { b } else { self.k_max };
            let (p, q) = l;
            let ctx = Ctx {
                m,
                p,
                q,
                sl: &self.shape.steps(p, q),
                sr: &self.shape.steps(r.0, r.1),
            };
            let mut state = start(m, self.c0, p, q);
            tr.lo[1..].fill(i64::MAX);
            tr.hi[1..].fill(i64::MIN);
            walk::<true>(&ctx, &mut state, Run { w: 2, len: normal }, &mut tr);
            walk::<true>(&ctx, &mut state, Run { w: 1, len: chilled }, &mut tr);
            visit(ratio(l), ratio(r), &tr.lo, &tr.hi);
            if r == self.k_max {
                break;
            }
            l = r;
            let k = (n + a.1) / b.1;
            (a, b) = (b, (k * b.0 - a.0, k * b.1 - a.1));
        }
    }

    /// Walked-distance extremes after `t_end` updates (single tick) or per tick `from..=t_end`.
    fn solve<const REC: bool>(&self, ice: &[i64], from: i64, t_end: i64) -> (Track, (i64, i64)) {
        let tree = build(self, ice, t_end, Pick::Extremes);
        let m = self.shape.frames();
        let (from, size) = if REC {
            (from as usize, t_end as usize)
        } else {
            (1, 0)
        };
        let init = |_: &mut Track| {};
        if let Shape::Constant = self.shape {
            let sl = self.shape.steps(self.k_min.0, self.k_min.1);
            let sr = self.shape.steps(self.k_max.0, self.k_max.1);
            let c = Ctx {
                m: 1,
                p: 0,
                q: 1,
                sl: &sl,
                sr: &sr,
            };
            let mut tr = Track::new(from, size);
            init(&mut tr);
            let mut leaf = (i64::MAX, i64::MIN);
            dfs::<REC>(&c, &tree, start(1, 0, 0, 1), &mut tr, &mut leaf);
            return (tr, leaf);
        }
        let mut info = (0i64, false);
        order_info(&tree, self.c0, &mut info);
        // Plans reading frames only at even multiples of k partition 2k instead.
        let even = !info.1 && self.c0 % 2 == 0;
        let (scale, order) = if even { (2, info.0 / 2) } else { (1, info.0) };
        let lu = reduce(self.k_min.0 * scale, self.k_min.1);
        let ru = reduce(self.k_max.0 * scale, self.k_max.1);
        let to_k = |u: (i64, i64)| (u.0, u.1 * scale);
        let c0 = self.c0;

        let run_interval =
            |l: (i64, i64), sl: &Steps, sr: &Steps, tr: &mut Track, leaf: &mut (i64, i64)| {
                let (p, q) = to_k(l);
                let c = Ctx { m, p, q, sl, sr };
                dfs::<REC>(&c, &tree, start(m, c0, p, q), tr, leaf);
            };

        let chunks = chunks(lu, ru, order);
        let n = order;
        let next_term = |fa: (i64, i64), fb: (i64, i64)| {
            let kf = (n + fa.1) / fb.1;
            (kf * fb.0 - fa.0, kf * fb.1 - fa.1)
        };
        chunks
            .par_iter()
            .fold(
                || {
                    let mut tr = Track::new(from, size);
                    init(&mut tr);
                    (tr, (i64::MAX, i64::MIN))
                },
                |(mut tr, mut leaf), &(from, to, first)| {
                    // Partition points in [from, to): the leading endpoint k_min, then Farey terms.
                    // Each point pairs with the next partition point. (fa, fb) are consecutive
                    // Farey terms with fb the first term after `cur`.
                    if n == 0 {
                        let sl = self.shape.steps(to_k(lu).0, to_k(lu).1);
                        let sr = self.shape.steps(to_k(ru).0, to_k(ru).1);
                        run_interval(lu, &sl, &sr, &mut tr, &mut leaf);
                        return (tr, leaf);
                    }
                    let (mut fa, mut fb, mut cur);
                    if first {
                        fa = farey_pred(lu.0, lu.1, n);
                        fb = farey_succ(fa.0, fa.1, n);
                        cur = lu;
                    } else {
                        let pr = farey_pred(from.0, from.1, n);
                        if pr.0 as i128 * from.1 as i128 == from.0 as i128 * pr.1 as i128 {
                            (fa, fb) = (farey_prev(pr, n), pr);
                        } else {
                            (fa, fb) = (pr, farey_succ(pr.0, pr.1, n));
                        }
                        if !(lt(fb, to) && lt(fb, ru)) {
                            return (tr, leaf);
                        }
                        cur = fb;
                        (fa, fb) = (fb, next_term(fa, fb));
                    }
                    let mut sl = self.shape.steps(to_k(cur).0, to_k(cur).1);
                    loop {
                        let nxt = if lt(fb, ru) { fb } else { ru };
                        let sr = self.shape.steps(to_k(nxt).0, to_k(nxt).1);
                        run_interval(cur, &sl, &sr, &mut tr, &mut leaf);
                        if nxt == ru || !lt(nxt, to) {
                            break;
                        }
                        cur = nxt;
                        sl = sr;
                        (fa, fb) = (fb, next_term(fa, fb));
                    }
                    (tr, leaf)
                },
            )
            .reduce(
                || (Track::new(from, size), (i64::MAX, i64::MIN)),
                |a, b| (a.0.merge(b.0), (min(a.1 .0, b.1 .0), max(a.1 .1, b.1 .1))),
            )
    }
}

// Chunk boundaries in u-units: (from, to, is_first). Inner boundaries are dyadic so the
// predecessor search stays in i64.
type Chunk = ((i64, i64), (i64, i64), bool);

fn chunks(lu: (i64, i64), ru: (i64, i64), order: i64) -> Vec<Chunk> {
    const D: i64 = 1 << 24;
    let want = if order < 64 { 1 } else { min(1024, order / 16) };
    let base = ((lu.0 as i128 * D as i128) / lu.1 as i128) as i64;
    let top = ((ru.0 as i128 * D as i128 + ru.1 as i128 - 1) / ru.1 as i128) as i64;
    let step = (top - base) / want;
    let n = if step < 1 { 1 } else { want };
    let mut bounds: Vec<(i64, i64)> = vec![lu];
    for i in 1..n {
        let x = (base + i * step, D);
        if lt(bounds[bounds.len() - 1], x) && lt(x, ru) {
            bounds.push(x);
        }
    }
    bounds.push(ru);
    (0..bounds.len() - 1)
        .map(|i| (bounds[i], bounds[i + 1], i == 0))
        .collect()
}

/// Walked-distance extremes `(min, max)` after `t_end` updates.
pub fn extremes(p: &Problem, ice: &[i64], t_end: i64) -> (i64, i64) {
    p.solve::<false>(ice, 0, t_end).1
}

/// Walked-distance extremes for every tick `from..=t_end`.
pub fn extremes_range(p: &Problem, ice: &[i64], from: i64, t_end: i64) -> Track {
    p.solve::<true>(ice, from, t_end).0
}

/// One realization per tick `0..=t_end`: the fastest (left limit at k_max, shortest freezes) or
/// the slowest (k_min, longest freezes).
pub fn path(p: &Problem, ice: &[i64], t_end: i64, fast: bool) -> Vec<i64> {
    let tree = build(
        p,
        ice,
        t_end,
        if fast { Pick::Shortest } else { Pick::Longest },
    );
    // The fastest walk is the left limit at k_max (the population's last interval is
    // [l, k_max)): steps of k_max, frames of k_max - 1/(q·2^20), which read every frame boundary
    // hit exactly at k_max one frame earlier.
    let pq = if fast { p.k_max } else { p.k_min };
    let m = p.shape.frames();
    let s = p.shape.steps(pq.0, pq.1);
    const N: i64 = 1 << 20;
    let (cp, cq) = if m == 1 {
        (0, 1)
    } else if fast && p.k_min != p.k_max {
        (pq.0 * N - 1, pq.1 * N)
    } else {
        pq
    };
    let c = Ctx {
        m,
        p: cp,
        q: cq,
        sl: &s,
        sr: &s,
    };
    let mut tr = Track::new(0, t_end as usize);
    let mut leaf = (i64::MAX, i64::MIN);
    let st = if m == 1 {
        start(1, 0, 0, 1)
    } else {
        start(m, p.c0, cp, cq)
    };
    dfs::<true>(&c, &tree, st, &mut tr, &mut leaf);
    tr.lo
}
