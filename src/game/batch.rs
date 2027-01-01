//! Exact evaluation of an imp batch: every f32 garg x in a range, every f32 random throw
//! reduction in [0, 100] and every listed garg row.
//!
//! An imp's flight depends only on the garg x and the throw distance; the garg row only shifts the
//! rect top, and the explosion only enters the hit test. So the candidate flights are built once
//! per batch and every explosion only runs hit tests.
//!
//! The hit set of rect positions (left `L`, top `T`) of one explosion is convex (a circle against
//! a rect), so all imps of the batch are hit at update `k` iff every vertex of the convex hull of
//! their `(L, T)` points is hit. Within one integer cell `X = floor(garg x)` the left is
//! `X - 133 - 3 * min(k, K)` (K = landing update), and the top is monotone in the altitude.
//!
//! Ground: a flight depends only on the throw distance `d`, and every f32 operation is monotone
//! in it, so the landing update and every altitude are monotone in `d`. Per cell the reachable
//! `d` form a known lattice segment; the extremes of each landing class are its lowest/highest
//! reachable `d`. This is exact in f32.
//!
//! Roof: inside a cell the altitude is linear in (x, rnd) in real arithmetic and the slope term
//! `int(y + shift)` is constant on the open cell, jumping only at its left edge. The extremes of
//! each landing class are at the cell corners, the left limit (the first f32 x past the jump),
//! and the landing-class boundaries, where the altitude tends to 0 (top = int(y + shift) - 1).
//! This is exact in real arithmetic; f32 rounding jitter of about 1e-4 px is not modelled.

use super::throw::{self, IceTimeline};
use super::walk::{self, Profile, Walks, OPEN};
use super::{
    circle_rectangle_intersect, roof_y_shift, Eat, Explode, IceAndCobTimes, IntVec2, Intercept,
    Rectangle, Scene, Ticks, GARG_THROW_IMP_THRES, IMP_DEFENSE_HEIGHT, IMP_DEFENSE_SHIFT,
    IMP_DEFENSE_WIDTH,
};
use std::collections::{BTreeMap, HashMap};

const RND_MAX: f32 = 100.;
const GROUND_RND_X: f32 = 500.;

/// Throw distance (before the conversion to vertical speed) of a garg at `x > 400`.
pub(super) fn throw_distance(x: f32, rnd: f32, roof: bool) -> f32 {
    let mut d = x - 360. - (if roof { 180. } else { 0. });
    let lowerbound = if roof { -140. } else { 40. };
    if d >= lowerbound {
        if d > 140. {
            d -= rnd;
        }
    } else {
        d = lowerbound;
    }
    d
}

fn rnd_applies(x: f32, roof: bool) -> bool {
    throw_distance(x, 0., roof) > 140.
}

/// Imp x after `k` updates (exact in f32: every partial result is representable).
fn imp_x(garg_x: f32, k: u32) -> f32 {
    (garg_x - 133.) - 3. * k as f32
}

/// Rect top before truncation, `(int(y + shift) - h)` in f32, widened to f64 so that a landing
/// boundary (altitude tending to 0) can be written as `int - BOUNDARY_ALTITUDE`.
fn raw_top(i: i32, h: f32) -> f64 {
    (i as f32 - h) as f64
}

const BOUNDARY_ALTITUDE: f64 = 1e-6;

/// Flights stored as altitude sequences; `h[k]` is the altitude after `k` updates (0 once landed).
#[derive(Default)]
pub(super) struct Flights {
    alt: Vec<f32>,
    list: Vec<(u32, u32)>, // (offset, landing update)
}

impl Flights {
    pub(super) fn simulate(&mut self, garg_x: f32, d: f32, roof: bool) -> u32 {
        let off = self.alt.len() as u32;
        let mut vy = d / 3. * 0.5 * 0.05;
        let mut x = garg_x - 133.;
        let mut h: f32 = 88.;
        let mut shift: f32 = 0.;
        self.alt.push(h);
        loop {
            vy += -0.05;
            x += -3.;
            let new_shift = roof_y_shift(x, roof);
            h += vy;
            h += new_shift - shift;
            shift = new_shift;
            if h <= 0. {
                self.alt.push(0.);
                break;
            }
            self.alt.push(h);
        }
        let land = self.alt.len() as u32 - off - 1;
        self.list.push((off, land));
        self.list.len() as u32 - 1
    }

    pub(super) fn land(&self, f: u32) -> u32 {
        self.list[f as usize].1
    }

    pub(super) fn h(&self, f: u32, k: u32) -> f32 {
        let (off, land) = self.list[f as usize];
        debug_assert!(k <= land);
        self.alt[(off + k) as usize]
    }
}

/// Whether a ground flight with throw distance `d` is still in the air after `k` updates.
fn ground_flies_past(d: f32, k: u32) -> bool {
    let mut vy = d / 3. * 0.5 * 0.05;
    let mut h: f32 = 88.;
    for _ in 0..k {
        vy += -0.05;
        h += vy;
        if h <= 0. {
            return false;
        }
    }
    true
}

#[derive(Clone, Copy)]
pub(super) struct GroundPart {
    dmin: f32,
    dmax: f32,
    /// Random part: every f32 d >= 64 and every multiple of 2^-17 below 64 is reachable. Otherwise
    /// d = x - 360 for every f32 x of the part.
    rnd: bool,
}

impl GroundPart {
    /// Smallest reachable d >= `d` in the part, if any.
    fn round_up(&self, d: f32) -> Option<f32> {
        let r = if self.rnd {
            if d >= 64. {
                d
            } else {
                ((d as f64 * 131072.).ceil() / 131072.) as f32
            }
        } else {
            let t = 360. + d as f64;
            let mut x = t as f32;
            if (x as f64) < t {
                x = x.next_up();
            }
            x - 360.
        };
        let r = r.max(self.dmin);
        (r <= self.dmax).then_some(r)
    }
}

pub(super) struct GroundCell {
    pub(super) x_int: i32,
    lo: f32,
    hi: f32,
    parts: Vec<GroundPart>,
    d_lo: f32,
    d_hi: f32,
    f_lo: u32,
    f_hi: u32,
    pub(super) kmin: u32,
    pub(super) kmax: u32,
    /// Flight with the smallest reachable d landing after update k, for k in kmin..kmax.
    thr: Vec<u32>,
    /// Garg x extremes landing at update k, for k in kmin..=kmax.
    x_of_k: Vec<(f64, f64)>,
}

pub(super) struct RoofVal {
    x: f32,
    f0: u32,
    f100: Option<u32>,
    k0: u32,
    k100: u32,
}

pub(super) struct RoofCell {
    pub(super) x_int: i32,
    vals: Vec<RoofVal>,
    /// Landing range of the open cell (x > X), if it has any garg.
    open: Option<(u32, u32)>,
    pub(super) kmin: u32,
    pub(super) kmax: u32,
    x_of_k: Vec<(f64, f64)>,
}

pub(super) enum Cell {
    Ground(GroundCell),
    Roof(RoofCell),
}

impl Cell {
    pub(super) fn x_int(&self) -> i32 {
        match self {
            Cell::Ground(c) => c.x_int,
            Cell::Roof(c) => c.x_int,
        }
    }

    pub(super) fn k_range(&self) -> (u32, u32) {
        match self {
            Cell::Ground(c) => (c.kmin, c.kmax),
            Cell::Roof(c) => (c.kmin, c.kmax),
        }
    }

    /// Lowest and highest garg x of the cell whose imp lands at update `k` (some random value),
    /// in real arithmetic; None if none does.
    fn x_of_k(&self, k: u32) -> Option<(f64, f64)> {
        let (kmin, kmax, v) = match self {
            Cell::Ground(c) => (c.kmin, c.kmax, &c.x_of_k),
            Cell::Roof(c) => (c.kmin, c.kmax, &c.x_of_k),
        };
        if k < kmin || k > kmax {
            return None;
        }
        let (a, b) = v[(k - kmin) as usize];
        (a <= b).then_some((a, b))
    }

    /// Range of the untruncated rect top of the imps still in the air after `k` updates, for
    /// row base `y`.
    pub(super) fn in_flight_raw(&self, fl: &Flights, k: u32, y: f32) -> Option<(f64, f64)> {
        match self {
            Cell::Ground(c) => {
                if k >= c.kmax {
                    return None;
                }
                let f_star = if k < c.kmin {
                    c.f_lo
                } else {
                    c.thr[(k - c.kmin) as usize]
                };
                let i = y as i32;
                Some((raw_top(i, fl.h(c.f_hi, k)), raw_top(i, fl.h(f_star, k))))
            }
            Cell::Roof(c) => {
                let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
                for v in &c.vals {
                    if v.k0 <= k {
                        continue;
                    }
                    let i = (y + roof_y_shift(imp_x(v.x, k), true)) as i32;
                    lo = lo.min(raw_top(i, fl.h(v.f0, k)));
                    let t = match v.f100 {
                        None => raw_top(i, fl.h(v.f0, k)),
                        Some(f) if v.k100 > k => raw_top(i, fl.h(f, k)),
                        // A landing-class boundary crosses this edge: altitude tends to 0.
                        Some(_) => i as f64 - BOUNDARY_ALTITUDE,
                    };
                    hi = hi.max(t);
                }
                if let Some((kmin, kmax)) = c.open {
                    if kmin <= k && k < kmax {
                        hi = hi.max(roof_open_int(y, c.x_int, k) as f64 - BOUNDARY_ALTITUDE);
                    }
                }
                (lo <= hi).then_some((lo, hi))
            }
        }
    }

    /// Top range of the imps still in the air after `k` updates, for row base `y`.
    fn in_flight(&self, fl: &Flights, k: u32, y: f32) -> Option<(i32, i32)> {
        self.in_flight_raw(fl, k, y)
            .map(|(lo, hi)| (lo as i32, hi as i32))
    }

    /// Tops of the imps landing exactly at update `k`.
    pub(super) fn landed(&self, k: u32, y: f32, out: &mut impl FnMut(i32)) {
        match self {
            Cell::Ground(c) => {
                if c.kmin <= k && k <= c.kmax {
                    out(y as i32);
                }
            }
            Cell::Roof(c) => {
                for v in &c.vals {
                    if v.k100 <= k && k <= v.k0 {
                        out((y + roof_y_shift(imp_x(v.x, k), true)) as i32);
                    }
                }
                if let Some((kmin, kmax)) = c.open {
                    if kmin <= k && k <= kmax {
                        out(roof_open_int(y, c.x_int, k));
                    }
                }
            }
        }
    }
}

/// `int(y + shift)` after `k` updates for a garg x strictly inside the cell (X, X + 1), in real
/// arithmetic.
fn roof_open_int(y: f32, x_int: i32, k: u32) -> i32 {
    let n = 533 + 3 * k as i32 - x_int;
    y as i32 + if n <= 0 { 0 } else { (n - 1).div_euclid(4) }
}

fn roof_cell(fl: &mut Flights, x_int: i32, lo: f32, hi: f32) -> RoofCell {
    let xf = x_int as f32;
    let ulp = xf.next_up() - xf;
    // First f32 x past X where int(y + shift) drops for every row base and update.
    let j_max = if x_int < 512 { 3 } else { 2 };
    let mut xs = vec![lo, hi];
    for j in 1..=j_max {
        let v = xf + j as f32 * ulp;
        if lo <= v && v <= hi {
            xs.push(v);
        }
    }
    xs.sort_by(f32::total_cmp);
    xs.dedup();
    let vals = xs
        .into_iter()
        .map(|x| {
            let f0 = fl.simulate(x, throw_distance(x, 0., true), true);
            let f100 = rnd_applies(x, true)
                .then(|| fl.simulate(x, throw_distance(x, RND_MAX, true), true));
            let k0 = fl.land(f0);
            let k100 = f100.map_or(k0, |f| fl.land(f));
            RoofVal {
                x,
                f0,
                f100,
                k0,
                k100,
            }
        })
        .collect::<Vec<_>>();
    let kmin = vals.iter().map(|v| v.k100).min().unwrap();
    let kmax = vals.iter().map(|v| v.k0).max().unwrap();
    RoofCell {
        x_int,
        vals,
        open: (hi > xf).then_some((kmin, kmax)),
        kmin,
        kmax,
        x_of_k: x_of_k_by_search(lo, hi, kmin, kmax, true),
    }
}

/// Landing update of a flight (as `Flights::simulate`, without storing it).
fn land_update(garg_x: f32, d: f32, roof: bool) -> u32 {
    let mut vy = d / 3. * 0.5 * 0.05;
    let mut x = garg_x - 133.;
    let mut h: f32 = 88.;
    let mut shift: f32 = 0.;
    let mut k = 0;
    loop {
        k += 1;
        vy += -0.05;
        x += -3.;
        let new_shift = roof_y_shift(x, roof);
        h += vy;
        h += new_shift - shift;
        shift = new_shift;
        if h <= 0. {
            return k;
        }
    }
}

/// Garg x extremes in `[lo, hi]` landing at each update of `kmin..=kmax`, by bisection on f32
/// x; the landing update of a fixed random value is taken as non-decreasing in x (in real
/// arithmetic the altitude is linear in x inside a cell).
fn x_of_k_by_search(lo: f32, hi: f32, kmin: u32, kmax: u32, roof: bool) -> Vec<(f64, f64)> {
    let special = if roof { 680f32 } else { GROUND_RND_X };
    let mut parts = Vec::with_capacity(2);
    if lo <= special {
        parts.push((lo, hi.min(special), 0f32));
    }
    if hi > special {
        parts.push((lo.max(special.next_up()), hi, RND_MAX));
    }
    let land = |x: f32, r: f32| land_update(x, throw_distance(x, r, roof), roof);
    // Extreme f32 in [a, b] where `pred` holds, `pred` monotone (false..true if `first`, true..false
    // otherwise), given that it holds at the searched end.
    let search = |a: f32, b: f32, pred: &dyn Fn(f32) -> bool, first: bool| -> f32 {
        let (mut no, mut yes) = if first {
            (a.to_bits(), b.to_bits())
        } else {
            (b.to_bits(), a.to_bits())
        };
        while no.abs_diff(yes) > 1 {
            let mid = (no.min(yes) + no.max(yes)) / 2;
            if pred(f32::from_bits(mid)) {
                yes = mid;
            } else {
                no = mid;
            }
        }
        f32::from_bits(yes)
    };
    let ends = parts
        .iter()
        .map(|&(a, b, r)| (land(a, 0.), land(b, 0.), land(a, r), land(b, r)))
        .collect::<Vec<_>>();
    (kmin..=kmax)
        .map(|k| {
            let (mut xa, mut xb) = (f64::INFINITY, f64::NEG_INFINITY);
            for (&(a, b, r), &(hi_a, hi_b, lo_a, lo_b)) in parts.iter().zip(&ends) {
                // Lowest x whose rnd-0 flight lands at k or later; highest x whose shortest
                // flight lands at k or earlier.
                let first = if hi_a >= k {
                    a
                } else if hi_b < k {
                    continue;
                } else {
                    search(a, b, &|x| land(x, 0.) >= k, true)
                };
                let last = if lo_b <= k {
                    b
                } else if lo_a > k {
                    continue;
                } else {
                    search(a, b, &|x| land(x, r) <= k, false)
                };
                if first <= last {
                    xa = xa.min(first as f64);
                    xb = xb.max(last as f64);
                }
            }
            (xa, xb)
        })
        .collect()
}

fn ground_parts(lo: f32, hi: f32) -> Vec<GroundPart> {
    let mut parts = Vec::with_capacity(2);
    if lo <= GROUND_RND_X {
        parts.push(GroundPart {
            dmin: lo - 360.,
            dmax: hi.min(GROUND_RND_X) - 360.,
            rnd: false,
        });
    }
    if hi > GROUND_RND_X {
        let x_rnd = lo.max(GROUND_RND_X.next_up());
        parts.push(GroundPart {
            dmin: throw_distance(x_rnd, RND_MAX, false),
            dmax: throw_distance(hi, 0., false),
            rnd: true,
        });
    }
    parts
}

fn ground_cells(fl: &mut Flights, cells: &[(i32, f32, f32)]) -> Vec<Cell> {
    let mut memo: HashMap<u32, u32> = HashMap::new();
    let mut flight = |fl: &mut Flights, d: f32| -> u32 {
        *memo
            .entry(d.to_bits())
            .or_insert_with(|| fl.simulate(0., d, false))
    };
    let mut out = cells
        .iter()
        .map(|&(x_int, lo, hi)| {
            let parts = ground_parts(lo, hi);
            let d_lo = parts.iter().map(|p| p.dmin).fold(f32::INFINITY, f32::min);
            let d_hi = parts
                .iter()
                .map(|p| p.dmax)
                .fold(f32::NEG_INFINITY, f32::max);
            let f_lo = flight(fl, d_lo);
            let f_hi = flight(fl, d_hi);
            GroundCell {
                x_int,
                lo,
                hi,
                parts,
                d_lo,
                d_hi,
                f_lo,
                f_hi,
                kmin: fl.land(f_lo),
                kmax: fl.land(f_hi),
                thr: Vec::new(),
                x_of_k: Vec::new(),
            }
        })
        .collect::<Vec<_>>();
    // Smallest f32 d landing after update k (landing update is monotone in d), shared by all
    // cells.
    let d_lo = out.iter().map(|c| c.d_lo).fold(f32::INFINITY, f32::min);
    let d_hi = out.iter().map(|c| c.d_hi).fold(f32::NEG_INFINITY, f32::max);
    let k_lo = out.iter().map(|c| c.kmin).min().unwrap();
    let k_hi = out.iter().map(|c| c.kmax).max().unwrap();
    let mut thresholds = Vec::with_capacity((k_hi - k_lo) as usize);
    let mut below = d_lo.to_bits();
    for k in k_lo..k_hi {
        let mut above = d_hi.to_bits();
        while above - below > 1 {
            let mid = below + (above - below) / 2;
            if ground_flies_past(f32::from_bits(mid), k) {
                above = mid;
            } else {
                below = mid;
            }
        }
        thresholds.push(f32::from_bits(above));
    }
    for c in &mut out {
        c.thr = (c.kmin..c.kmax)
            .map(|k| {
                let t = thresholds[(k - k_lo) as usize];
                let d = c
                    .parts
                    .iter()
                    .filter_map(|p| p.round_up(t))
                    .fold(f32::INFINITY, f32::min);
                flight(fl, d)
            })
            .collect();
        // d lands at k iff thr(k - 1) <= d < thr(k). Without the random value x = 360 + d;
        // with it (x > 500) d spans [x - 460, x - 360].
        let thr = |k: u32| -> f64 {
            if k < k_lo + 1 {
                f64::NEG_INFINITY
            } else if k > k_hi {
                f64::INFINITY
            } else {
                thresholds[(k - 1 - k_lo) as usize] as f64
            }
        };
        c.x_of_k = (c.kmin..=c.kmax)
            .map(|k| {
                let (mut xa, mut xb) = (f64::INFINITY, f64::NEG_INFINITY);
                let below = thr(k);
                let above = if k < k_hi {
                    thresholds[(k - k_lo) as usize] as f64
                } else {
                    f64::INFINITY
                };
                if c.lo <= GROUND_RND_X {
                    let a = (c.lo as f64).max(360. + below);
                    let b = (c.hi.min(GROUND_RND_X) as f64).min(360. + above);
                    if a <= b {
                        (xa, xb) = (xa.min(a), xb.max(b));
                    }
                }
                if c.hi > GROUND_RND_X {
                    let a = (c.lo.max(GROUND_RND_X.next_up()) as f64).max(360. + below);
                    let b = (c.hi as f64).min(460. + above);
                    if a <= b {
                        (xa, xb) = (xa.min(a), xb.max(b));
                    }
                }
                (xa, xb)
            })
            .collect();
    }
    out.into_iter().map(Cell::Ground).collect()
}

/// Candidate model of every garg in `[min_x, max_x]` that throws an imp (x > 400), split into
/// integer cells.
pub(super) fn build_cells(roof: bool, min_x: f32, max_x: f32) -> Option<(Flights, Vec<Cell>)> {
    let lo = min_x.max(GARG_THROW_IMP_THRES.next_up());
    if lo > max_x {
        return None;
    }
    let cells = (lo.floor() as i32..=max_x.floor() as i32)
        .map(|x_int| {
            (
                x_int,
                lo.max(x_int as f32),
                max_x.min(((x_int + 1) as f32).next_down()),
            )
        })
        .collect::<Vec<_>>();
    let mut fl = Flights::default();
    let cells = if roof {
        cells
            .iter()
            .map(|&(x_int, lo, hi)| Cell::Roof(roof_cell(&mut fl, x_int, lo, hi)))
            .collect()
    } else {
        ground_cells(&mut fl, &cells)
    };
    Some((fl, cells))
}

/// Lower and upper convex chains of points `(L, T)` given per L as a top range, in L order.
fn hull(points: &mut [(i32, i32, i32)], out: &mut Vec<(i32, i32)>) {
    points.sort_unstable();
    let mut lower: Vec<(i32, i32)> = Vec::new();
    let mut upper: Vec<(i32, i32)> = Vec::new();
    let mut i = 0;
    while i < points.len() {
        let (l, mut a, mut b) = points[i];
        i += 1;
        while i < points.len() && points[i].0 == l {
            a = a.min(points[i].1);
            b = b.max(points[i].2);
            i += 1;
        }
        push_chain(&mut lower, (l, a), true);
        push_chain(&mut upper, (l, b), false);
    }
    out.extend_from_slice(&lower);
    out.extend_from_slice(&upper);
}

fn cross(o: (i32, i32), a: (i32, i32), b: (i32, i32)) -> i64 {
    (a.0 - o.0) as i64 * (b.1 - o.1) as i64 - (a.1 - o.1) as i64 * (b.0 - o.0) as i64
}

fn push_chain(chain: &mut Vec<(i32, i32)>, p: (i32, i32), lower: bool) {
    while chain.len() >= 2 {
        let c = cross(chain[chain.len() - 2], chain[chain.len() - 1], p);
        if (lower && c <= 0) || (!lower && c >= 0) {
            chain.pop();
        } else {
            break;
        }
    }
    chain.push(p);
}

/// Rect top `int(y + shift(x))` of a landed imp at real x (roof slope, f64).
fn roof_top(y: f32, x: f64) -> i32 {
    let shift = if x < 400. { (400. - x) / 4. } else { 0. };
    (y as f64 + shift).floor() as i32
}

/// Imp rects of one garg x range (every f32 garg x, random value and row of the batch): the
/// flying imps per update (hull vertices per update and row) and the landed imps per landing
/// update and walk state.
pub(super) struct Geometry {
    rows: Vec<i32>,
    ys: Vec<f32>,
    roof: bool,
    cells: Vec<Cell>,
    k_end: u32,
    /// Reachable landing updates, ascending.
    ks: Vec<u32>,
    /// Vertex range of the imps still flying after update k and row i at `(k - 1) * rows + i`.
    fly_vertices: Vec<(i32, i32)>,
    fly_index: Vec<u32>,
    /// (landing update, walk state) pairs and their vertex ranges at `pair * rows + i`.
    pairs: Vec<(u32, u32)>,
    pair_vertices: Vec<(i32, i32)>,
    pair_index: Vec<u32>,
}

impl Geometry {
    fn new(scene: &Scene, rows: &[i32], min_x: f32, max_x: f32) -> Option<Geometry> {
        let (fl, cells) = build_cells(scene.is_roof(), min_x, max_x)?;
        let ys = rows
            .iter()
            .map(|r| (scene.zombie_base_y() + (r - 1) * scene.row_height()) as f32)
            .collect::<Vec<_>>();
        let k_end = cells.iter().map(|c| c.k_range().1).max().unwrap();
        let mut reachable = vec![false; k_end as usize + 1];
        for c in &cells {
            let (a, b) = c.k_range();
            reachable[a as usize..=b as usize].fill(true);
        }
        let ks = (0..=k_end).filter(|&k| reachable[k as usize]).collect();
        let l_of = |x_int: i32, k: u32| x_int - 133 - 3 * k as i32;
        let mut fly_vertices = Vec::new();
        let mut fly_index = vec![0u32];
        let mut points = Vec::new();
        for k in 1..=k_end {
            for &y in &ys {
                points.clear();
                for c in cells.iter().filter(|c| k < c.k_range().1) {
                    if let Some((a, b)) = c.in_flight(&fl, k, y) {
                        points.push((l_of(c.x_int(), k), a, b));
                    }
                }
                hull(&mut points, &mut fly_vertices);
                fly_index.push(fly_vertices.len() as u32);
            }
        }
        Some(Geometry {
            rows: rows.to_vec(),
            ys,
            roof: scene.is_roof(),
            cells,
            k_end,
            ks,
            fly_vertices,
            fly_index,
            pairs: Vec::new(),
            pair_vertices: Vec::new(),
            pair_index: vec![0],
        })
    }

    /// Hull vertices of every (landing update, walk state) pair, per row.
    fn set_pairs(&mut self, pairs: Vec<(u32, u32)>, walks: &Walks) {
        let mut by_k: Vec<Vec<usize>> = vec![Vec::new(); self.k_end as usize + 1];
        for (i, c) in self.cells.iter().enumerate() {
            let (a, b) = c.k_range();
            for k in a..=b {
                by_k[k as usize].push(i);
            }
        }
        let mut points = Vec::new();
        for &(k, id) in &pairs {
            let walked = (id != 0).then(|| walks.d_range(id));
            for &y in &self.ys {
                points.clear();
                for c in by_k[k as usize].iter().map(|&i| &self.cells[i]) {
                    let l0 = c.x_int() - 133 - 3 * k as i32;
                    match walked {
                        None => c.landed(k, y, &mut |t| points.push((l0, t, t))),
                        Some((dmin, dmax)) => {
                            let Some((xa, xb)) = c.x_of_k(k) else {
                                continue;
                            };
                            // Walked imp x: landing x (garg x - 133 - 3k, exact) minus the walk.
                            let off = -133. - 3. * k as f64;
                            let (a, b) = (xa + off - dmax, xb + off - dmin);
                            for l in a.floor() as i32..=b.floor() as i32 {
                                if self.roof {
                                    let left = a.max(l as f64);
                                    let right = b.min(l as f64 + 1. - 1e-9);
                                    points.push((l, roof_top(y, right), roof_top(y, left)));
                                } else {
                                    points.push((l, y as i32, y as i32));
                                }
                            }
                        }
                    }
                }
                hull(&mut points, &mut self.pair_vertices);
                self.pair_index.push(self.pair_vertices.len() as u32);
            }
        }
        self.pairs = pairs;
    }
}

/// Imps released at every tick of a set that share one post-landing profile.
struct Run {
    /// Release ticks as inclusive runs.
    s: Vec<(i32, i32)>,
    /// Post-landing segments relative to the release: (first, last or OPEN, pair index).
    segs: Vec<(i32, i32, u32)>,
    /// Length of the relative tick range to evaluate (every finite segment ends before it).
    end: i32,
    eat: i32,
    iceable: i32,
    /// First relative tick at which some imp has walked.
    #[cfg_attr(not(test), allow(dead_code))]
    first_walk: i32,
}

struct Variant {
    geo: Geometry,
    runs: Vec<Run>,
}

/// Every imp of a garg x range and rows under the ice of a wave: every release tick the ice can
/// cause (with its random freeze durations), every f32 garg x and random throw value, every
/// row, both update orders, the walk after landing (every walk speed) and every random freeze
/// of the walking imp. A garg whose throw is lost re-throws after one walk step, from a shifted
/// x range (a separate geometry).
pub struct ImpBatch {
    variants: Vec<Variant>,
}

/// Bit set over relative ticks.
#[derive(Default)]
struct Bits {
    words: Vec<u64>,
}

impl Bits {
    fn reset(&mut self, len: usize) {
        self.words.clear();
        self.words.resize(len.div_ceil(64), 0);
    }

    fn mask(a: usize, b: usize, w: usize) -> u64 {
        let lo = a.saturating_sub(w * 64);
        let hi = (b - w * 64).min(63);
        (u64::MAX >> (63 - hi)) & (u64::MAX << lo)
    }

    /// Sets ticks a..=b.
    fn set(&mut self, a: usize, b: usize) {
        let first = a / 64;
        for (i, word) in self.words[first..=b / 64].iter_mut().enumerate() {
            *word |= Bits::mask(a, b, first + i);
        }
    }

    /// Whether ticks a..=b are all set.
    fn all(&self, a: usize, b: usize) -> bool {
        (a / 64..=b / 64).all(|w| {
            let m = Bits::mask(a, b, w);
            self.words[w] & m == m
        })
    }

    fn get(&self, i: usize) -> bool {
        self.words[i / 64] >> (i % 64) & 1 == 1
    }
}

/// Final states first (by start), then the longest segments: evaluation is lazy and skips
/// segments whose ticks are already missed.
fn eval_order(&(a, b, _): &(i32, i32, u32)) -> (u8, i32) {
    if b == OPEN {
        (0, a)
    } else {
        (1, a - b)
    }
}

fn runs_of(sorted: &[i32]) -> Vec<(i32, i32)> {
    let mut out: Vec<(i32, i32)> = Vec::new();
    for &s in sorted {
        match out.last_mut() {
            Some(r) if r.1 + 1 == s => r.1 = s,
            _ => out.push((s, s)),
        }
    }
    out
}

impl ImpBatch {
    /// Gargs of `[min_x, max_x]` (wave-derived or explicit) under the wave's ice. A garg still
    /// frozen at activation by the last ice before it has not moved since that ice, so when the
    /// freeze may end on either side of the activation, the frozen gargs (at their position when
    /// the ice hit) and the thawed ones are separate cases. None if no garg throws (x <= 400).
    pub fn of_wave(
        scene: &Scene,
        rows: &[i32],
        min_x: f32,
        max_x: f32,
        wave: &IceAndCobTimes,
    ) -> Option<ImpBatch> {
        let ice = wave.timeline();
        let Some((frozen, thawed)) = ice.split_at_activation() else {
            return ImpBatch::of_cases(scene, rows, &[(ice, min_x, max_x)]);
        };
        let pre = wave.pre_ice();
        let last = *pre.last().expect("a freeze needs an ice");
        // Positions at the end of the ice's tick: the ice acts before the garg's update.
        let (a, b) = crate::positions::garg_x(pre, last);
        let mut cases = vec![(thawed, min_x, max_x)];
        let (lo, hi) = (a.max(min_x), b.min(max_x));
        if lo <= hi {
            cases.push((frozen, lo, hi));
        }
        ImpBatch::of_cases(scene, rows, &cases)
    }

    /// Gargs of `[min_x, max_x]` under `ice`. None if no garg throws (x <= 400).
    #[cfg(test)]
    pub fn new(
        scene: &Scene,
        rows: &[i32],
        min_x: f32,
        max_x: f32,
        ice: &IceTimeline,
    ) -> Option<ImpBatch> {
        ImpBatch::of_cases(scene, rows, &[(ice.clone(), min_x, max_x)])
    }

    /// Union of the imps of every case (ice, garg x range).
    fn of_cases(
        scene: &Scene,
        rows: &[i32],
        cases: &[(IceTimeline, f32, f32)],
    ) -> Option<ImpBatch> {
        let mut rows = rows.to_vec();
        rows.sort();
        rows.dedup();
        let mut walks = Walks::new();
        let mut variants = Vec::new();
        for (ice, min_x, max_x) in cases {
            let (min_x, max_x) = (*min_x, *max_x);
            for (steps, releases) in throw::releases(ice) {
                let (lo, hi) = throw::shifted_x_range(min_x, max_x, &steps);
                let Some(mut geo) = Geometry::new(scene, &rows, lo, hi) else {
                    continue;
                };
                let k_max = *geo.ks.last().unwrap();
                let mut profiles: BTreeMap<Profile, Vec<i32>> = BTreeMap::new();
                for s in releases {
                    let later = ice.post().iter().filter(|&&i| i > s).map(|&i| i - s);
                    let p = Profile::new(ice.garg_chill(s), later, k_max);
                    profiles.entry(p).or_default().push(s);
                }
                let mut pair_of: HashMap<(u32, u32), u32> = HashMap::new();
                let mut pairs = Vec::new();
                let runs = profiles
                    .into_iter()
                    .map(|(p, ss)| {
                        let lines = walk::lines(&p, &geo.ks, &mut walks);
                        let mut segs = Vec::new();
                        let mut end = geo.k_end as i32 + 1;
                        let mut first_walk = i32::MAX;
                        for (k, line) in &lines.lines {
                            for &(a, b, id) in line {
                                let pair = *pair_of.entry((*k, id)).or_insert_with(|| {
                                    pairs.push((*k, id));
                                    pairs.len() as u32 - 1
                                });
                                segs.push((a, b, pair));
                                end = end.max(if b == OPEN { a } else { b + 1 });
                                if id != 0 {
                                    first_walk = first_walk.min(a);
                                }
                            }
                        }
                        // Merge the segments of each pair (both update orders, every outcome).
                        segs.sort_unstable_by_key(|s| (s.2, s.0));
                        segs.dedup_by(|b, a| {
                            let merge = a.2 == b.2 && (a.1 == OPEN || b.0 <= a.1 + 1);
                            if merge {
                                a.1 = a.1.max(b.1);
                            }
                            merge
                        });
                        segs.sort_unstable_by_key(eval_order);
                        Run {
                            s: runs_of(&ss),
                            segs,
                            end,
                            eat: lines.eat,
                            iceable: lines.iceable,
                            first_walk,
                        }
                    })
                    .collect();
                geo.set_pairs(pairs, &walks);
                variants.push(Variant { geo, runs });
            }
        }
        (!variants.is_empty()).then_some(ImpBatch { variants })
    }

    /// Earliest bite (min) and latest earliest-ice tick (max) over every imp.
    pub fn eat(&self) -> Eat {
        let runs = self.variants.iter().flat_map(|v| &v.runs);
        let eat = runs.clone().map(|r| r.s[0].0 + r.eat).min();
        let iceable = runs.map(|r| r.s.last().unwrap().1 + r.iceable).max();
        match (eat, iceable) {
            (Some(eat), Some(iceable)) => Eat::Some { eat, iceable },
            _ => Eat::Empty,
        }
    }

    /// Earliest tick at which some imp may have walked (test reference cut-off).
    #[cfg(test)]
    fn first_walk(&self) -> i32 {
        self.variants
            .iter()
            .flat_map(|v| &v.runs)
            .map(|r| r.s[0].0 + r.first_walk)
            .min()
            .unwrap()
    }

    /// Ticks at which `explode` hits every imp thrown by gargs of `rows` (a subset of the batch
    /// rows) in both update orders.
    pub fn intercept(&self, explode: &Explode, rows: &[i32]) -> Intercept {
        let hittable = rows.iter().all(|r| explode.hittable_rows.contains(r));
        let hit = |verts: &[(i32, i32)]| {
            verts.iter().all(|&(l, t)| {
                circle_rectangle_intersect(
                    &explode.range,
                    &Rectangle {
                        upper_left: IntVec2 { x: l, y: t } + IMP_DEFENSE_SHIFT,
                        width: IMP_DEFENSE_WIDTH,
                        height: IMP_DEFENSE_HEIGHT,
                    },
                )
            })
        };
        let mut total: Option<Ticks> = None;
        let mut bad = Bits::default();
        let mut flags: Vec<bool> = Vec::new();
        for v in &self.variants {
            let g = &v.geo;
            let n = g.rows.len();
            let row_idx = rows
                .iter()
                .map(|r| g.rows.iter().position(|v| v == r).expect("row in batch"))
                .collect::<Vec<_>>();
            let all_hit = |verts: &[(i32, i32)], index: &[u32], base: usize| {
                hittable
                    && row_idx.iter().all(|&ri| {
                        let i = base + ri;
                        hit(&verts[index[i] as usize..index[i + 1] as usize])
                    })
            };
            let fly_ok = (1..=g.k_end as usize)
                .map(|k| all_hit(&g.fly_vertices, &g.fly_index, (k - 1) * n))
                .collect::<Vec<_>>();
            // 0: not evaluated, 1: hit, 2: missed.
            let mut pair_ok = vec![0u8; g.pairs.len()];
            for run in &v.runs {
                // Relative ticks 0..=end; `end` stands for every later tick.
                let end = run.end as usize;
                bad.reset(end + 1);
                // The low-index imp's stale spawn rect is never hit; a flying imp's update k is
                // seen at relative tick k - 1 (high-index imp) or k (low-index imp).
                bad.set(0, 0);
                for (k, &ok) in fly_ok.iter().enumerate() {
                    if !ok {
                        bad.set(k, k + 1);
                    }
                }
                for &(a, b, p) in &run.segs {
                    let (a, b) = (a as usize, if b == OPEN { end } else { b as usize });
                    if bad.all(a, b) {
                        continue;
                    }
                    let ok = &mut pair_ok[p as usize];
                    if *ok == 0 {
                        *ok = if all_hit(&g.pair_vertices, &g.pair_index, p as usize * n) {
                            1
                        } else {
                            2
                        };
                    }
                    if *ok == 2 {
                        bad.set(a, b);
                        if bad.all(0, end) {
                            return Intercept::Ticks(Ticks::from_flags(0, &[], false));
                        }
                    }
                }
                flags.clear();
                flags.extend((0..=end).map(|i| !bad.get(i)));
                let tail = flags[end];
                let good = Ticks::from_flags(0, &flags, tail);
                for &(s1, s2) in &run.s {
                    let e = good.erode(s1, s2);
                    total = Some(match total {
                        None => e,
                        Some(t) => t.intersect(&e),
                    });
                }
            }
        }
        match total {
            None => Intercept::Empty,
            Some(t) => Intercept::Ticks(t),
        }
    }
}
#[cfg(test)]
mod tests {
    use super::super::{judge_internal, Cob, Explode, Scene, Vec2};
    use super::*;

    /// Wave ice giving garg chill `r` (<= 1399) at the end of the activation tick, thawed.
    fn timeline_of(r: i32) -> IceTimeline {
        assert!((0..=1399).contains(&r));
        if r == 0 {
            IceTimeline::new(&[], &[])
        } else {
            IceTimeline::new(&[r - 1999], &[])
        }
    }
    use rayon::prelude::*;

    fn all_garg_rows(scene: &Scene) -> Vec<i32> {
        match scene {
            Scene::PE => vec![1, 2, 5, 6],
            _ => vec![1, 2, 3, 4, 5],
        }
    }

    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 = self.0.wrapping_add(0x9E3779B97F4A7C15);
            let mut z = self.0;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
            z ^ (z >> 31)
        }
        fn unit(&mut self) -> f64 {
            (self.next() >> 11) as f64 / (1u64 << 53) as f64
        }
        fn range(&mut self, a: f64, b: f64) -> f64 {
            a + (b - a) * self.unit()
        }
        fn int(&mut self, a: i32, b: i32) -> i32 {
            a + (self.next() % (b - a + 1) as u64) as i32
        }
    }

    /// Altitude after `k` updates, or None if the imp lands within them.
    fn altitude_after(garg_x: f32, d: f32, roof: bool, k: u32) -> Option<f32> {
        let mut vy = d / 3. * 0.5 * 0.05;
        let mut x = garg_x - 133.;
        let mut h: f32 = 88.;
        let mut shift: f32 = 0.;
        for _ in 0..k {
            vy += -0.05;
            x += -3.;
            let new_shift = roof_y_shift(x, roof);
            h += vy;
            h += new_shift - shift;
            shift = new_shift;
            if h <= 0. {
                return None;
            }
        }
        Some(h)
    }

    /// Last draw that is still airborne at the selected tick.
    fn threshold(flies: impl Fn(f32) -> bool) -> f32 {
        let (mut a, mut b) = (0u32, RND_MAX.to_bits());
        while b - a > 1 {
            let m = a + (b - a) / 2;
            if flies(f32::from_bits(m)) {
                a = m;
            } else {
                b = m;
            }
        }
        f32::from_bits(a)
    }

    /// A guaranteed window must hit every independently simulated throw. The
    /// earliest bite and latest freezable time must also cover those samples.
    #[test]
    fn guarantees_cover_simulated_throws() {
        use super::super::reference::{judge_reference, Choices, Setup};

        let choices = [0, 100, 200].map(|draw| Choices {
            garg_freezes: vec![draw],
            imp_freezes: vec![draw],
            garg_vel_x: 0.3,
            imp_vel_x: 0.3,
        });
        let mut saw_window = false;
        let scene = Scene::PE;
        let rows = vec![1];
        let cob = Explode::of_cob(
            &Cob {
                row: 1,
                pixel: 8 * super::super::COL_WIDTH,
                cob_col: None,
            },
            &scene,
        );
        for ice in [&[][..], &[105], &[106], &[180], &[250]] {
            let wave = IceAndCobTimes::of_ice_times_and_cob_time(ice, 0).unwrap();
            let batch = ImpBatch::of_wave(&scene, &rows, 700., 700., &wave).unwrap();
            let setup = Setup {
                row: 1,
                chill: 0,
                freeze: 0,
                ice,
            };
            let samples = [(700., 0.), (700., 50.), (700., 100.)];
            let sample = judge_reference(&scene, &cob, &setup, &samples, &choices);
            let predicted = super::super::judge(&batch, &[(cob.clone(), &rows)]);
            assert!(matches!(sample.0, Eat::Some { .. }));
            assert!(
                covers(&predicted, &sample),
                "ice {ice:?}: {predicted:?} missed {sample:?}"
            );
            saw_window |= matches!(predicted.1, Intercept::Ticks(t) if !t.is_empty());
        }
        assert!(saw_window);
    }

    struct Config {
        scene: Scene,
        explode: Explode,
        doom: bool,
        rows: Vec<i32>,
        /// Garg chill at the end of the activation tick (no ice after it).
        iced: i32,
        min: f32,
        max: f32,
        desc: String,
    }

    fn scene_of(i: u64) -> Scene {
        match i % 3 {
            0 => Scene::PE,
            1 => Scene::DE,
            _ => Scene::RE,
        }
    }

    fn random_config(rng: &mut Rng, scene: Scene) -> Config {
        let roof = scene.is_roof();
        let special = if roof { 680. } else { 500. };
        let (mut min, mut max) = match rng.next() % 20 {
            0..=3 => {
                let x = rng.range(398., 854.);
                (x, x)
            }
            4..=8 => {
                let c = rng.range(398., 854.);
                (c, c + rng.range(0., 3.))
            }
            9..=11 => {
                let s = [400., special, rng.range(401., 854.).floor()][rng.next() as usize % 3];
                (s - rng.range(0., 6.), s + rng.range(0., 6.))
            }
            12..=18 => {
                let c = rng.range(398., 854.);
                (c, c + rng.range(0., 40.))
            }
            _ => {
                let c = rng.range(380., 854.);
                (c, c + rng.range(0., 454.))
            }
        };
        min = min.clamp(380., 854.);
        max = max.clamp(min, 854.);
        let (mut min, mut max) = (min as f32, max as f32);
        // Sometimes snap to cell edges.
        if rng.next().is_multiple_of(4) {
            min = min.floor();
        }
        if rng.next().is_multiple_of(4) {
            max = max.ceil().min(854.);
        }
        if rng.next().is_multiple_of(8) {
            min = (min.floor() + 1.).min(max);
            min = f32::from_bits(min.to_bits() + rng.int(0, 3) as u32).min(max);
        }
        let all_rows = scene.all_rows();
        let garg_rows = all_garg_rows(&scene);
        let iced = match rng.next() % 5 {
            0 | 1 => 0,
            2 => 1399,
            _ => rng.int(1, 1399),
        };
        // Aim the explosion at some imp of the batch.
        let x = rng.range(min.max(400.001) as f64, max.max(400.002) as f64) as f32;
        let mut fl = Flights::default();
        let f = fl.simulate(x, throw_distance(x, rng.range(0., 100.) as f32, roof), roof);
        let k = rng.int(1, fl.land(f) as i32 + 10).min(fl.land(f) as i32) as u32;
        let pixel = imp_x(x, k) as i32 + 36 + rng.int(-60, 100);
        let doom = rng.next().is_multiple_of(4);
        let row = all_rows[rng.next() as usize % all_rows.len()];
        let (explode, hittable, desc) = if doom {
            let col = (pixel as f64 / 80.).round().clamp(1., 9.) as i32;
            let doom = super::super::Doom { row, col };
            (
                Explode::of_doom(&doom, &scene),
                scene.garg_rows_for_doom(row),
                format!("doom {row} {col}"),
            )
        } else {
            let pixel = pixel.clamp(0, super::super::MAX_HIT_COL_PIXEL);
            let col = super::super::pixel_to_col(pixel);
            let cob_col = roof.then(|| rng.int(1, 8));
            let cob = Cob {
                row,
                pixel,
                cob_col,
            };
            let desc = match cob_col {
                Some(tail) => format!("delay {row} {col} {tail}"),
                None => format!("delay {row} {col}"),
            };
            (
                Explode::of_cob(&cob, &scene),
                scene.garg_rows_for_cob(row),
                desc,
            )
        };
        let pool = if hittable.is_empty() || rng.next().is_multiple_of(10) {
            garg_rows
        } else {
            hittable
        };
        let mut rows = pool
            .iter()
            .copied()
            .filter(|_| rng.next().is_multiple_of(2))
            .collect::<Vec<_>>();
        if rows.is_empty() {
            rows.push(pool[rng.next() as usize % pool.len()]);
        }
        let name = match scene {
            Scene::PE => "pe",
            Scene::DE => "de",
            Scene::RE => "re",
        };
        let slow = format!("iced={iced}");
        let desc = format!(
            "{name}; {desc} > {} {:?},{:?} {slow}",
            rows.iter()
                .map(|r| r.to_string())
                .collect::<Vec<_>>()
                .join(","),
            min,
            max
        );
        Config {
            scene,
            explode,
            doom,
            rows,
            iced,
            min,
            max,
            desc,
        }
    }

    fn reference(cfg: &Config) -> Option<(Eat, Intercept)> {
        let roof = cfg.scene.is_roof();
        let samples = reference_samples(roof, cfg.min, cfg.max, None);
        if samples.is_empty() {
            return None;
        }
        let mut eat = Eat::Empty;
        let mut intercept = Intercept::Empty;
        for &row in &cfg.rows {
            let y = (cfg.scene.zombie_base_y() + (row - 1) * cfg.scene.row_height()) as f32;
            for &(x, r) in &samples {
                let (e, i) =
                    judge_internal(&Vec2 { x, y }, row, r, cfg.iced, &cfg.scene, &cfg.explode);
                eat = eat.merge(e);
                intercept = intercept.merge(i);
            }
        }
        if cfg.doom {
            eat.shift_to_plant_intercept();
            intercept.shift_to_plant_intercept();
        }
        Some((eat, intercept))
    }

    /// Batch result and the first tick at which an imp may have walked (plant-phase shifted).
    fn batch_result(cfg: &Config) -> Option<(Eat, Intercept, i32)> {
        let batch = ImpBatch::new(
            &cfg.scene,
            &cfg.rows,
            cfg.min,
            cfg.max,
            &timeline_of(cfg.iced),
        )?;
        let (mut eat, mut intercept) =
            super::super::judge(&batch, &[(cfg.explode.clone(), &cfg.rows)]);
        if cfg.doom {
            eat.shift_to_plant_intercept();
            intercept.shift_to_plant_intercept();
        }
        Some((eat, intercept, batch.first_walk() + cfg.doom as i32))
    }

    fn before(i: &Intercept, tick: i32) -> Option<Ticks> {
        match i {
            Intercept::Ticks(t) => Some(t.at_or_before(tick - 1)),
            Intercept::Empty => None,
        }
    }

    fn count(name: &str, default: u64) -> u64 {
        std::env::var(name)
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(default)
    }

    /// Batch results against the old per-trajectory model (imp standing at its landing spot)
    /// of dense samples plus the candidate trajectories, on random configs without ice after the
    /// activation: eat/iceable must match, and the intercept before the first walked tick. Run with
    /// `cargo test --release -- --ignored batch_matches_brute_force --nocapture`
    /// (PUC_E2E_CONFIGS sets the number of configs per scene, default 2000).
    #[test]
    #[ignore]
    fn batch_matches_brute_force() {
        let per_scene = count("PUC_E2E_CONFIGS", 2000);
        assert!(per_scene > 0);
        (0..3 * per_scene).into_par_iter().for_each(|i| {
            let mut rng = Rng(0xC0FFEE ^ (i * 0x9E37));
            let cfg = random_config(&mut rng, scene_of(i));
            match (reference(&cfg), batch_result(&cfg)) {
                (None, None) => {}
                (Some((eat, hits)), Some((predicted, window, first_walk))) => {
                    assert_eq!(predicted, eat, "#{} {}", i, cfg.desc);
                    assert_eq!(
                        before(&window, first_walk),
                        before(&hits, first_walk),
                        "#{} {}",
                        i,
                        cfg.desc
                    );
                }
                results => panic!("throw mismatch #{} {}: {results:?}", i, cfg.desc),
            }
        });
    }

    /// Cover the release interval with a grid and both sides of landing thresholds.
    /// Exhaustive freeze simulations scale down the grid to fit their budget.
    fn reference_samples(roof: bool, lo: f32, hi: f32, budget: Option<usize>) -> Vec<(f32, f32)> {
        let lo = lo.max(GARG_THROW_IMP_THRES.next_up());
        if lo > hi {
            return vec![];
        }
        let cells = (hi.floor() - lo.floor()) as usize + 1;
        let levels = [
            (400, 101, usize::MAX),
            (200, 51, 200),
            (100, 26, 100),
            (50, 11, 50),
            (25, 6, 25),
            (12, 3, 12),
            (6, 2, 6),
        ];
        let (nx, nr, cmax) = match budget {
            None => (
                (1 + ((hi - lo) * 64.).ceil() as usize).clamp(2, 401),
                401,
                usize::MAX,
            ),
            Some(n) => *levels
                .iter()
                .find(|&&(nx, nr, cmax)| nx * nr + cells.min(cmax) * 40 <= n)
                .unwrap_or(levels.last().unwrap()),
        };
        let mut out = Vec::new();
        let rnds = (0..nr)
            .map(|i| RND_MAX * i as f32 / (nr - 1) as f32)
            .collect::<Vec<_>>();
        let mut xs = (0..nx)
            .map(|i| lo + (hi - lo) * i as f32 / (nx - 1) as f32)
            .collect::<Vec<_>>();
        let special = if roof { 680f32 } else { 500. };
        xs.extend(
            [special, special.next_up()]
                .into_iter()
                .filter(|s| lo <= *s && *s <= hi),
        );
        for &x in &xs {
            if rnd_applies(x, roof) {
                out.extend(rnds.iter().map(|&r| (x, r)));
            } else {
                out.push((x, 0.));
            }
        }
        let first_cell = lo.floor() as i32;
        let picked = if cells <= cmax {
            (0..cells).collect::<Vec<_>>()
        } else {
            (0..cmax).map(|i| i * (cells - 1) / (cmax - 1)).collect()
        };
        let mut cand_xs = Vec::new();
        for c in picked {
            let x_int = first_cell + c as i32;
            let clo = lo.max(x_int as f32);
            let chi = hi.min(((x_int + 1) as f32).next_down());
            if clo > chi {
                continue;
            }
            let xf = x_int as f32;
            let ulp = xf.next_up() - xf;
            cand_xs.extend([clo, chi]);
            for j in 1..=3 {
                let v = xf + j as f32 * ulp;
                if clo <= v && v <= chi {
                    cand_xs.push(v);
                }
            }
        }
        cand_xs.sort_by(f32::total_cmp);
        cand_xs.dedup();
        let land = |x: f32, r: f32| {
            let mut fl = Flights::default();
            let f = fl.simulate(x, throw_distance(x, r, roof), roof);
            fl.land(f)
        };
        for &x in &cand_xs {
            out.push((x, 0.));
            if rnd_applies(x, roof) {
                out.push((x, RND_MAX));
                for k in land(x, RND_MAX)..land(x, 0.) {
                    let r = threshold(|r| {
                        altitude_after(x, throw_distance(x, r, roof), roof, k).is_some()
                    });
                    out.extend([(x, r), (x, r.next_up())]);
                }
            }
        }
        for w in cand_xs.windows(2) {
            if w[0].floor() != w[1].floor() {
                continue;
            }
            for r in [0., RND_MAX] {
                let (mut a, mut b) = (w[0].to_bits(), w[1].to_bits());
                let ka = land(f32::from_bits(a), r);
                if ka == land(f32::from_bits(b), r) {
                    continue;
                }
                while b - a > 1 {
                    let m = a + (b - a) / 2;
                    if land(f32::from_bits(m), r) == ka {
                        a = m;
                    } else {
                        b = m;
                    }
                }
                for bits in [a, b] {
                    let x = f32::from_bits(bits);
                    if r == 0. || rnd_applies(x, roof) {
                        out.push((x, r));
                    }
                }
            }
        }
        out
    }

    const ICE_CATS: [&str; 9] = [
        "no ice",
        "pre ice, thawed",
        "pre ice, frozen at activation",
        "ICE2 (during throw)",
        "ICE3 (release tick)",
        "ice during flight",
        "ice during S72",
        "ice on/after iceable",
        "multiple post ice",
    ];

    struct IceConfig {
        scene: Scene,
        explode: Explode,
        doom: bool,
        rows: Vec<i32>,
        min: f32,
        max: f32,
        cob_time: i32,
        /// Relative to activation.
        pre: Vec<i32>,
        post: Vec<i32>,
        desc: String,
    }

    /// Garg chill and freeze counter range at the end of tick 0 from the ice before activation.
    fn pre_state(pre: &[i32]) -> (i32, (i32, i32)) {
        match pre.last() {
            None => (0, (0, 0)),
            Some(&p) => {
                let cold = pre.len() >= 2 && p - pre[pre.len() - 2] < 2000;
                let (a, b) = if cold { (300, 400) } else { (400, 600) };
                ((1999 + p).max(0), ((a - 1 + p).max(0), (b - 1 + p).max(0)))
            }
        }
    }

    fn ice_config(i: u64) -> IceConfig {
        use super::super::reference::{simulate, Choices, Setup};
        let mut rng = Rng(0x1CE5EED ^ i.wrapping_mul(0x9E3779B97F4A7C15));
        let cat = (i % 9) as usize;
        let scene = scene_of(i / 9);
        let cfg = random_config(&mut rng, scene);
        let (mut min, mut max) = (cfg.min, cfg.max);
        let width = if matches!(cat, 2 | 3 | 4 | 8) {
            6.
        } else {
            40.
        };
        if max - min > width {
            let c = rng.range(min as f64, (max - width) as f64) as f32;
            min = c;
            max = c + rng.range(0., width as f64) as f32;
        }
        let mut pre: Vec<i32> = Vec::new();
        match cat {
            0 => {}
            1 => {
                let p = -rng.int(600, 2300);
                if rng.next().is_multiple_of(3) {
                    pre.push(p - rng.int(1, 2500));
                }
                pre.push(p);
            }
            2 => {
                let p = -rng.int(0, 599);
                if rng.next().is_multiple_of(2) {
                    pre.push(p - rng.int(300, 2500));
                }
                pre.push(p);
            }
            4 if i % 18 < 9 => {}
            _ => {
                if cat == 4 || rng.next().is_multiple_of(2) {
                    pre.push(-rng.int(600, 1999));
                }
            }
        }
        let (chill, freeze) = pre_state(&pre);
        let x_mid = ((min + max) / 2.).clamp(400.5, 854.);
        let row = cfg.rows[0];
        let nominal = |post: &[i32]| {
            let setup = Setup {
                row,
                chill,
                freeze: freeze.0,
                ice: post,
            };
            let choices = Choices {
                garg_freezes: vec![100; 64],
                imp_freezes: vec![100; 64],
                garg_vel_x: 0.3,
                imp_vel_x: 0.3,
            };
            simulate(&cfg.scene, &setup, x_mid, 0., &choices)
        };
        let mut post: Vec<i32> = Vec::new();
        let picks = match cat {
            3..=7 => vec![cat],
            8 => (0..2).map(|_| rng.int(3, 7) as usize).collect(),
            _ => vec![],
        };
        for pick in picks {
            let Some(run) = nominal(&post) else { break };
            let (t, imp) = (run.release.tick, &run.imps[1]);
            let tick = match pick {
                3 => rng.int(1, t - 1),
                4 => t,
                5 => rng.int(t + 1, imp.landing),
                6 => rng.int(imp.landing + 1, imp.normal + 1),
                _ => rng.int(imp.normal + 1, run.imps[0].bite + 30),
            };
            if !post.contains(&tick) {
                post.push(tick);
                post.sort();
            }
        }
        let mut head = cfg.desc.split(" iced=").next().unwrap().to_string();
        let (mut explode, mut doom, mut rows) = (cfg.explode.clone(), cfg.doom, cfg.rows.clone());
        // Half of the configs aim a cob at an edge of the landed imp, where its walk matters.
        if rng.next().is_multiple_of(2) {
            if let Some(run) = nominal(&post) {
                let imp = &run.imps[1];
                let r = imp.rects[(imp.landing - run.release.tick) as usize].unwrap();
                let roof = cfg.scene.is_roof();
                let cob_col = rng.int(1, 8);
                let make = |pixel: i32| {
                    let cob = Cob {
                        row,
                        pixel,
                        cob_col: roof.then_some(cob_col),
                    };
                    Explode::of_cob(&cob, &cfg.scene)
                };
                let hit = |e: &Explode, x: i32, y: i32| {
                    circle_rectangle_intersect(
                        &e.range,
                        &Rectangle {
                            upper_left: IntVec2 { x, y },
                            width: IMP_DEFENSE_WIDTH,
                            height: IMP_DEFENSE_HEIGHT,
                        },
                    )
                };
                let edges = (0..=799)
                    .filter(|&p| {
                        let e = make(p);
                        let h = [0, 1, 2].map(|d| hit(&e, r.x - d, r.y));
                        h[0] != h[1] || h[1] != h[2]
                    })
                    .collect::<Vec<_>>();
                if !edges.is_empty() {
                    let p = edges[rng.next() as usize % edges.len()];
                    explode = make(p);
                    doom = false;
                    rows = vec![row];
                    let name = ["pe", "de", "re"][(i / 9 % 3) as usize];
                    let col = p as f32 / 80.;
                    let cob = if roof {
                        format!("{row} {col} {cob_col}")
                    } else {
                        format!("{row} {col}")
                    };
                    head = format!("{name}; delay {cob} > {row} {min:?},{max:?} (edge)");
                }
            }
        }
        let cob_time = rng.int(2500, 3000);
        let desc = format!(
            "[{}] {head} | garg x {min:?},{max:?} cob_time={cob_time} ice={:?} (rel pre {pre:?} post {post:?})",
            ICE_CATS[cat],
            pre.iter()
                .chain(&post)
                .map(|v| v + cob_time)
                .collect::<Vec<_>>()
        );
        IceConfig {
            scene: cfg.scene,
            explode,
            doom,
            rows,
            min,
            max,
            cob_time,
            pre,
            post,
            desc,
        }
    }

    // The sampled x range is independent of freeze duration. The wave-specific
    // relationship between position and thawing is tested via the command.
    fn batch_for_sampled_range(cfg: &IceConfig) -> Option<(Eat, Intercept)> {
        let wave = cfg
            .pre
            .iter()
            .chain(&cfg.post)
            .map(|v| v + cfg.cob_time)
            .collect::<Vec<_>>();
        let times =
            super::super::IceAndCobTimes::of_ice_times_and_cob_time(&wave, cfg.cob_time).unwrap();
        let batch = ImpBatch::new(&cfg.scene, &cfg.rows, cfg.min, cfg.max, &times.timeline())?;
        let (mut eat, mut intercept) =
            super::super::judge(&batch, &[(cfg.explode.clone(), &cfg.rows)]);
        if cfg.doom {
            eat.shift_to_plant_intercept();
            intercept.shift_to_plant_intercept();
        }
        Some((eat, intercept))
    }

    fn exhaustive(
        cfg: &IceConfig,
        budget: u64,
    ) -> Result<super::super::reference::Verdict, String> {
        use super::super::reference::{judge_exhaustive, Exhaustive};
        let (chill, freeze) = pre_state(&cfg.pre);
        let ex = Exhaustive {
            chill,
            freeze,
            ice: &cfg.post,
            rows: &cfg.rows,
            min_x: cfg.min,
            max_x: cfg.max,
            imp_vels: &[0.23, 0.265, 0.3, 0.335, 0.37],
            budget,
            check_every: 4999,
        };
        let roof = cfg.scene.is_roof();
        let mut v = judge_exhaustive(&cfg.scene, &cfg.explode, &ex, &|lo, hi, n| {
            reference_samples(roof, lo, hi, Some(n))
        })?;
        if cfg.doom {
            v.eat.shift_to_plant_intercept();
            v.intercept.shift_to_plant_intercept();
        }
        Ok(v)
    }

    /// The model can be stricter than a sample, but must never promise a hit
    /// the sample misses or allow a later bite or an earlier freeze.
    fn covers(predicted: &(Eat, Intercept), sample: &(Eat, Intercept)) -> bool {
        if predicted.0.merge(sample.0) != predicted.0 {
            return false;
        }
        match (&predicted.1, &sample.1) {
            (Intercept::Empty, _) => true,
            (Intercept::Ticks(window), Intercept::Empty) => window.is_empty(),
            (Intercept::Ticks(window), Intercept::Ticks(hits)) => window.intersect(hits) == *window,
        }
    }

    /// Run with cargo test --release --lib batch_matches_reference_with_ice -- --ignored.
    /// PUC_ICE_CONFIGS sets scenarios per category and scene. PUC_ICE_BUDGET
    /// controls sampling. Recheck up to PUC_ICE_INVESTIGATE conservative results.
    #[test]
    #[ignore]
    fn batch_matches_reference_with_ice() {
        let per = count("PUC_ICE_CONFIGS", 10);
        let budget = count("PUC_ICE_BUDGET", 80_000_000);
        let check = |i: u64, budget| {
            let cfg = ice_config(i);
            let predicted = batch_for_sampled_range(&cfg).unwrap_or((Eat::Empty, Intercept::Empty));
            let reference = match exhaustive(&cfg, budget) {
                Ok(v) => v,
                Err(reason) => {
                    eprintln!("skipping #{i} {}: {reason}", cfg.desc);
                    return (0, false);
                }
            };
            let sample = (reference.eat, reference.intercept);
            assert!(
                covers(&predicted, &sample),
                "#{i} {}: {predicted:?} missed {sample:?} ({} samples, {} releases)",
                cfg.desc,
                reference.samples,
                reference.releases
            );
            (reference.cases, !covers(&sample, &predicted))
        };
        let results = (0..27 * per)
            .into_par_iter()
            .map(|i| check(i, budget))
            .collect::<Vec<_>>();
        assert!(
            results.iter().any(|&(cases, _)| cases > 0),
            "no reference cases ran"
        );
        let reruns: Vec<_> = results
            .iter()
            .enumerate()
            .filter(|(_, (_, stricter))| *stricter)
            .take(count("PUC_ICE_INVESTIGATE", 8) as usize)
            .map(|(i, _)| i as u64)
            .collect();
        reruns.into_par_iter().for_each(|i| {
            check(i, budget * 16);
        });
    }
}
