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

use super::{
    circle_rectangle_intersect, constants, roof_y_shift, Eat, Explode, IntVec2, Intercept,
    Rectangle, Scene, Ticks, GARG_THROW_IMP_THRES, IMP_DEFENSE_HEIGHT, IMP_DEFENSE_SHIFT,
    IMP_DEFENSE_WIDTH,
};
use std::collections::HashMap;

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
    parts: Vec<GroundPart>,
    d_lo: f32,
    d_hi: f32,
    f_lo: u32,
    f_hi: u32,
    pub(super) kmin: u32,
    pub(super) kmax: u32,
    /// Flight with the smallest reachable d landing after update k, for k in kmin..kmax.
    thr: Vec<u32>,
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
    }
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
                parts,
                d_lo,
                d_hi,
                f_lo,
                f_hi,
                kmin: fl.land(f_lo),
                kmax: fl.land(f_hi),
                thr: Vec::new(),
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

/// First harmful tick and earliest ice tick of an imp landing at update `land`.
pub(super) fn eat_and_iceable(land: u32, iced: i32) -> (i32, i32) {
    let spawn = constants::IMP_SPAWN_TIME_OF_SLOW_CD_AT_COB_TIME[iced.clamp(0, 210) as usize];
    let mut chill_cd = iced - spawn - 1;
    let mut exist_time = 0;
    let mut updates = 0;
    let mut countdown: Option<i32> = None;
    let mut normal = false;
    let (mut eat, mut iceable) = (None, None);
    let mut tick = spawn + 1;
    while eat.is_none() || iceable.is_none() {
        exist_time += 1;
        chill_cd -= 1;
        let eat_loop = if chill_cd > 0 { 8 } else { 4 };
        if normal {
            iceable.get_or_insert(tick + 1);
            if eat.is_none() && exist_time % eat_loop == 0 {
                eat = Some(tick);
            }
        } else if let Some(c) = countdown {
            countdown = Some(c - 1);
            if c - 1 == 0 {
                normal = true;
                if exist_time % eat_loop == 0 {
                    eat = Some(tick);
                }
            }
        } else {
            updates += 1;
            if updates == land {
                countdown = Some(
                    constants::IMP_S72_TIME_OF_SLOW_CD_AT_BIRTH
                        [(chill_cd + 1).clamp(0, 51) as usize],
                );
            }
        }
        tick += 1;
    }
    (eat.unwrap(), iceable.unwrap())
}

/// Every garg of a batch (garg x range, rows) with its imps reduced to hull vertices per update
/// count and row.
pub struct ImpBatch {
    rows: Vec<i32>,
    k_end: u32,
    reachable: Vec<bool>,
    vertices: Vec<(i32, i32)>,
    /// Vertex range of (update k, row index) at `(k - 1) * rows.len() + row_index`.
    index: Vec<u32>,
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

impl ImpBatch {
    /// None if no garg in the range throws (x <= 400).
    pub fn new(scene: &Scene, rows: &[i32], min_x: f32, max_x: f32) -> Option<ImpBatch> {
        let (fl, cells) = build_cells(scene.is_roof(), min_x, max_x)?;
        let mut rows = rows.to_vec();
        rows.sort();
        rows.dedup();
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
        let l_of = |x_int: i32, k: u32| x_int - 133 - 3 * k as i32;
        let l_min = cells
            .iter()
            .map(|c| l_of(c.x_int(), c.k_range().1))
            .min()
            .unwrap();
        let l_max = cells.iter().map(|c| l_of(c.x_int(), 1)).max().unwrap();
        let width = (l_max - l_min + 1) as usize;
        const EMPTY: (i32, i32) = (i32::MAX, i32::MIN);
        let mut landed = vec![vec![EMPTY; width]; rows.len()];
        let mut flying = vec![EMPTY; width];
        let mut vertices = Vec::new();
        let mut index = vec![0u32];
        let (mut lower, mut upper) = (Vec::new(), Vec::new());
        for k in 1..=k_end {
            for (ri, &y) in ys.iter().enumerate() {
                let landed = &mut landed[ri];
                flying.fill(EMPTY);
                for c in cells.iter().filter(|c| k <= c.k_range().1) {
                    let li = (l_of(c.x_int(), k) - l_min) as usize;
                    let e = &mut landed[li];
                    c.landed(k, y, &mut |t| {
                        e.0 = e.0.min(t);
                        e.1 = e.1.max(t);
                    });
                    if let Some((a, b)) = c.in_flight(&fl, k, y) {
                        flying[li] = (a, b);
                    }
                }
                lower.clear();
                upper.clear();
                for (li, (f, g)) in flying.iter().zip(landed.iter()).enumerate() {
                    let (a, b) = (f.0.min(g.0), f.1.max(g.1));
                    if a > b {
                        continue;
                    }
                    let l = l_min + li as i32;
                    push_chain(&mut lower, (l, a), true);
                    push_chain(&mut upper, (l, b), false);
                }
                vertices.extend_from_slice(&lower);
                vertices.extend_from_slice(&upper);
                index.push(vertices.len() as u32);
            }
        }
        Some(ImpBatch {
            rows,
            k_end,
            reachable,
            vertices,
            index,
        })
    }

    /// Earliest bite (min) and latest earliest-ice tick (max) over every reachable landing update.
    pub fn eat(&self, iced: i32) -> Eat {
        let (mut eat, mut iceable) = (i32::MAX, i32::MIN);
        for (k, _) in self.reachable.iter().enumerate().filter(|(_, r)| **r) {
            let (e, i) = eat_and_iceable(k as u32, iced);
            eat = eat.min(e);
            iceable = iceable.max(i);
        }
        Eat::Some { eat, iceable }
    }

    /// Ticks at which `explode` hits every imp thrown by gargs of `rows` (a subset of the batch
    /// rows) in both update orders.
    pub fn intercept(&self, explode: &Explode, rows: &[i32], iced: i32) -> Intercept {
        let spawn = constants::IMP_SPAWN_TIME_OF_SLOW_CD_AT_COB_TIME[iced.clamp(0, 210) as usize];
        let hittable = rows.iter().all(|r| explode.hittable_rows.contains(r));
        let row_idx = rows
            .iter()
            .map(|r| self.rows.iter().position(|v| v == r).expect("row in batch"))
            .collect::<Vec<_>>();
        let n = self.rows.len();
        let all_hit = |k: u32| {
            hittable
                && row_idx.iter().all(|&ri| {
                    let i = (k as usize - 1) * n + ri;
                    self.vertices[self.index[i] as usize..self.index[i + 1] as usize]
                        .iter()
                        .all(|&(l, t)| {
                            circle_rectangle_intersect(
                                &explode.range,
                                &Rectangle {
                                    upper_left: IntVec2 { x: l, y: t } + IMP_DEFENSE_SHIFT,
                                    width: IMP_DEFENSE_WIDTH,
                                    height: IMP_DEFENSE_HEIGHT,
                                },
                            )
                        })
                })
        };
        // A tick needs the high-index imps' k-th and the low-index imps' (k-1)-th update hit;
        // update 0 is the stale spawn rect, never hit. After the last landing nothing moves.
        let mut prev = false;
        let mut flags = Vec::with_capacity(self.k_end as usize + 1);
        for k in 1..=self.k_end {
            let cur = all_hit(k);
            flags.push(prev && cur);
            prev = cur;
        }
        if prev {
            flags.push(true);
        }
        Intercept::Ticks(Ticks::from_flags(spawn + 1, &flags, prev))
    }
}

#[cfg(test)]
mod tests {
    use super::super::{judge_internal, Cob, Explode, Imp, Scene, Vec2};
    use super::*;
    use rayon::prelude::*;
    use std::time::Instant;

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

    /// Largest f32 rnd in [0, 100] for which `flies(rnd)` holds, given flies(0) && !flies(100)
    /// and monotonicity; the search starts from `seed`.
    fn threshold(flies: impl Fn(f32) -> bool, seed: Option<f32>) -> f32 {
        let top = RND_MAX.to_bits();
        let p = |b: u32| flies(f32::from_bits(b));
        let (mut a, mut b) = (0u32, top);
        if let Some(s) = seed {
            let sb = s.to_bits().min(top);
            let mut step = 1u32;
            if p(sb) {
                a = sb;
                loop {
                    let nb = a.saturating_add(step).min(top);
                    if !p(nb) {
                        b = nb;
                        break;
                    }
                    a = nb;
                    step = step.saturating_mul(2);
                }
            } else {
                b = sb;
                loop {
                    let nb = b.saturating_sub(step);
                    if p(nb) {
                        a = nb;
                        break;
                    }
                    b = nb;
                    step = step.saturating_mul(2);
                }
            }
        }
        while b - a > 1 {
            let m = a + (b - a) / 2;
            if p(m) {
                a = m;
            } else {
                b = m;
            }
        }
        f32::from_bits(a)
    }

    #[test]
    fn flights_match_imp_updates() {
        let mut rng = Rng(7);
        for _ in 0..3000 {
            let roof = rng.next().is_multiple_of(2);
            let scene = if roof { Scene::RE } else { Scene::PE };
            let x = rng.range(400.001, 854.) as f32;
            let rnd = if rng.next().is_multiple_of(4) {
                0.
            } else {
                rng.range(0., 100.) as f32
            };
            let mut fl = Flights::default();
            let f = fl.simulate(x, throw_distance(x, rnd, roof), roof);
            let pos = Vec2 { x, y: 40. };
            let mut imp = Imp::thrown(&pos, 1, rnd, 0, &scene)
                .or_else(|| Imp::thrown(&pos, 1, 0., 0, &scene))
                .unwrap();
            let mut k = 0;
            loop {
                let landed = imp.fly(roof);
                k += 1;
                assert_eq!(imp.position.h.to_bits(), fl.h(f, k).to_bits());
                assert_eq!(imp.position.x.to_bits(), imp_x(x, k).to_bits());
                if landed {
                    break;
                }
            }
            assert_eq!(k, fl.land(f));
        }
    }

    #[test]
    fn eat_and_iceable_match_reference() {
        let mut rng = Rng(11);
        let explode = Explode::of_cob(&Cob::Ground { row: 1, col: 9. }, &Scene::PE);
        for _ in 0..500 {
            let x = rng.range(400.001, 854.) as f32;
            let rnd = rng.range(0., 100.) as f32;
            let iced = if rng.next().is_multiple_of(3) {
                0
            } else {
                rng.int(0, 2400)
            };
            let (eat, _) = judge_internal(&Vec2 { x, y: 50. }, 1, rnd, iced, &Scene::PE, &explode);
            let eat = match eat {
                Eat::Some { .. } => eat,
                Eat::Empty => {
                    judge_internal(&Vec2 { x, y: 50. }, 1, 0., iced, &Scene::PE, &explode).0
                }
            };
            let mut fl = Flights::default();
            let flight = fl.simulate(x, throw_distance(x, rnd, false), false);
            let land = fl.land(flight);
            let (e, i) = eat_and_iceable(land, iced);
            assert_eq!(
                eat,
                Eat::Some { eat: e, iceable: i },
                "x={x} rnd={rnd} iced={iced}"
            );
        }
    }

    /// Landing update and every altitude are non-decreasing in the ground throw distance, over
    /// every f32 distance a throwing garg can produce. Run with
    /// `cargo test --release -- --ignored ground_monotone_in_distance --nocapture`.
    #[test]
    #[ignore]
    fn ground_monotone_in_distance() {
        let lo = 40f32.to_bits();
        let hi = 494f32.to_bits();
        let chunk = 1u32 << 16;
        let bad: u64 = (lo..hi)
            .step_by(chunk as usize)
            .collect::<Vec<_>>()
            .into_par_iter()
            .map(|start| {
                let mut fl = Flights::default();
                let mut prev = fl.simulate(0., f32::from_bits(start), false);
                let mut bad = 0u64;
                for b in start + 1..(start + chunk + 1).min(hi + 1) {
                    let cur = fl.simulate(0., f32::from_bits(b), false);
                    let (kp, kc) = (fl.land(prev), fl.land(cur));
                    if kc < kp || (1..kp).any(|k| fl.h(cur, k) < fl.h(prev, k)) {
                        bad += 1;
                    }
                    fl = Flights::default();
                    prev = fl.simulate(0., f32::from_bits(b), false);
                }
                bad
            })
            .sum();
        println!("ground monotonicity violations: {bad}");
        assert_eq!(bad, 0);
    }

    struct CellTruth {
        ks: Vec<bool>,
        /// Per row and update k: untruncated top range of imps in the air.
        raw: Vec<Vec<(f64, f64)>>,
        /// Per row and landing update K: bitmask of `top - y` of the landed imps.
        landed: Vec<Vec<u128>>,
    }

    const N: usize = 400;

    fn cell_truth(roof: bool, ys: &[f32], x_int: i32, lo: f32, hi: f32) -> CellTruth {
        let mut t = CellTruth {
            ks: vec![false; N],
            raw: vec![vec![(f64::INFINITY, f64::NEG_INFINITY); N]; ys.len()],
            landed: vec![vec![0u128; N]; ys.len()],
        };
        let mut seeds: Vec<Option<f32>> = vec![None; N];
        let mut prev_x = lo;
        let mut x = lo;
        let mut fl = Flights::default();
        while x <= hi {
            debug_assert_eq!(x.floor() as i32, x_int);
            fl.alt.clear();
            fl.list.clear();
            let f0 = fl.simulate(x, throw_distance(x, 0., roof), roof);
            let applies = rnd_applies(x, roof);
            let f100 = if applies {
                fl.simulate(x, throw_distance(x, RND_MAX, roof), roof)
            } else {
                f0
            };
            let (k0, k100) = (fl.land(f0), fl.land(f100));
            let ints = |k: u32| {
                ys.iter()
                    .map(move |&y| (y + roof_y_shift(imp_x(x, k), roof)) as i32)
            };
            for k in 1..k0 {
                for (ri, i) in ints(k).enumerate() {
                    let e = &mut t.raw[ri][k as usize];
                    e.0 = e.0.min(raw_top(i, fl.h(f0, k)));
                    if k < k100 {
                        e.1 = e.1.max(raw_top(i, fl.h(f100, k)));
                    }
                }
            }
            for k in k100..k0 {
                let flies =
                    |r: f32| altitude_after(x, throw_distance(x, r, roof), roof, k).is_some();
                let seed = seeds[k as usize].map(|s| {
                    if roof {
                        s
                    } else {
                        // Ground thresholds follow d = x - 360 - rnd.
                        (s as f64 + (x as f64 - prev_x as f64)).clamp(0., 100.) as f32
                    }
                });
                let r = threshold(flies, seed);
                seeds[k as usize] = Some(r);
                let h = altitude_after(x, throw_distance(x, r, roof), roof, k).unwrap();
                for (ri, i) in ints(k).enumerate() {
                    let e = &mut t.raw[ri][k as usize];
                    e.1 = e.1.max(raw_top(i, h));
                }
            }
            for kk in k100..=k0 {
                t.ks[kk as usize] = true;
                for (ri, (i, y)) in ints(kk).zip(ys).enumerate() {
                    t.landed[ri][kk as usize] |= 1u128 << (i - *y as i32);
                }
            }
            prev_x = x;
            x = x.next_up();
        }
        t
    }

    fn raw_lo(t: i32) -> f64 {
        if t >= 1 {
            t as f64
        } else {
            t as f64 - 1.
        }
    }

    fn raw_hi(t: i32) -> f64 {
        if t >= 0 {
            t as f64 + 1.
        } else {
            t as f64
        }
    }

    /// How far untruncated tops in `[lo, hi]` stick out of the tops `[tmin, tmax]`.
    fn excess(lo: f64, hi: f64, tmin: i32, tmax: i32) -> f64 {
        let mut need: f64 = 0.;
        if (lo as i32) < tmin {
            need = need.max(raw_lo(tmin) - lo);
        }
        if (hi as i32) > tmax {
            need = need.max(hi - raw_hi(tmax));
        }
        need
    }

    #[derive(Default, Debug)]
    struct Report {
        cells: u64,
        checked: u64,
        k_set: u64,
        under: u64,
        over: u64,
        landed_missing: u64,
        landed_extra: u64,
        max_under: f64,
        max_over: f64,
        examples: Vec<String>,
    }

    fn compare_cell(roof: bool, ys: &[f32], fl: &Flights, cell: &Cell, lo: f32, hi: f32) -> Report {
        let truth = cell_truth(roof, ys, cell.x_int(), lo, hi);
        let mut rep = Report {
            cells: 1,
            ..Default::default()
        };
        let (kmin, kmax) = cell.k_range();
        let cand_ks = (0..N).map(|k| kmin as usize <= k && k <= kmax as usize);
        if !truth.ks.iter().copied().eq(cand_ks) {
            rep.k_set += 1;
            let tk = truth
                .ks
                .iter()
                .enumerate()
                .filter(|(_, v)| **v)
                .map(|(k, _)| k);
            rep.examples.push(format!(
                "cell {} K truth {:?}..{:?} cand {kmin}..{kmax}",
                cell.x_int(),
                tk.clone().min(),
                tk.max()
            ));
        }
        for (ri, &y) in ys.iter().enumerate() {
            for k in 1..N as u32 {
                let (tlo, thi) = truth.raw[ri][k as usize];
                let cand = if k <= kmax {
                    cell.in_flight_raw(fl, k, y)
                } else {
                    None
                };
                rep.checked += 1;
                match (tlo <= thi, cand) {
                    (false, None) => {}
                    (true, Some((clo, chi))) => {
                        let under = excess(tlo, thi, clo as i32, chi as i32);
                        let over = excess(clo, chi, tlo as i32, thi as i32);
                        if under > 0. {
                            rep.under += 1;
                            rep.max_under = rep.max_under.max(under);
                            if under > 1.2e-4 && rep.examples.len() < 12 {
                                rep.examples.push(format!(
                                    "cell {} y {y} k {k}: truth [{tlo},{thi}] cand [{clo},{chi}] under {under}",
                                    cell.x_int()
                                ));
                            }
                        }
                        if over > 0. {
                            rep.over += 1;
                            rep.max_over = rep.max_over.max(over);
                            if over > 1.2e-4 && rep.examples.len() < 12 {
                                rep.examples.push(format!(
                                    "cell {} y {y} k {k}: truth [{tlo},{thi}] cand [{clo},{chi}] over {over}",
                                    cell.x_int()
                                ));
                            }
                        }
                    }
                    _ => {
                        rep.k_set += 1;
                    }
                }
                if k <= kmax.max(truth.ks.len() as u32 - 1) {
                    let mut cmask = 0u128;
                    if k <= kmax {
                        cell.landed(k, y, &mut |t| cmask |= 1u128 << (t - y as i32));
                    }
                    let tmask = truth.landed[ri][k as usize];
                    if tmask & !cmask != 0 {
                        rep.landed_missing += 1;
                    }
                    if cmask & !tmask != 0 {
                        rep.landed_extra += 1;
                    }
                }
            }
        }
        rep
    }

    /// Candidate model against every f32 garg x of every cell in (400, 854] (with an exact
    /// per-x search over the random value). Run with
    /// `cargo test --release -- --ignored candidate_set_exhaustive --nocapture`.
    #[test]
    #[ignore]
    fn candidate_set_exhaustive() {
        let only = std::env::var("PUC_CHECK_SCENE").ok();
        let mut failed = false;
        for (roof, name, ys) in [
            (
                false,
                "ground",
                vec![50., 135., 150., 220., 250., 305., 350., 390., 450., 475.],
            ),
            (true, "roof", vec![40., 125., 210., 295., 380.]),
        ] {
            if only.as_deref().is_some_and(|o| o != name) {
                continue;
            }
            let t0 = Instant::now();
            let (fl, cells) = build_cells(roof, 400., 854.).unwrap();
            let lo = GARG_THROW_IMP_THRES.next_up();
            let reports = cells
                .par_iter()
                .map(|c| {
                    let x_int = c.x_int();
                    let clo = lo.max(x_int as f32);
                    let chi = 854f32.min(((x_int + 1) as f32).next_down());
                    compare_cell(roof, &ys, &fl, c, clo, chi)
                })
                .collect::<Vec<_>>();
            let mut total = Report::default();
            for r in reports {
                total.cells += r.cells;
                total.checked += r.checked;
                total.k_set += r.k_set;
                total.under += r.under;
                total.over += r.over;
                total.landed_missing += r.landed_missing;
                total.landed_extra += r.landed_extra;
                total.max_under = total.max_under.max(r.max_under);
                total.max_over = total.max_over.max(r.max_over);
                total.examples.extend(r.examples);
            }
            total.examples.truncate(40);
            println!("{name} ({:?}): {total:#?}", t0.elapsed());
            let clean = total.k_set == 0
                && total.landed_missing == 0
                && total.landed_extra == 0
                && if roof {
                    total.max_under <= 1.2e-4 && total.max_over <= 1.2e-4
                } else {
                    total.under == 0 && total.over == 0
                };
            failed |= !clean;
        }
        assert!(!failed);
    }

    struct Config {
        scene: Scene,
        explode: Explode,
        doom: bool,
        rows: Vec<i32>,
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
            2 => 100000,
            _ => rng.int(1, 2300),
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
            let col = (pixel.clamp(0, 799)) as f32 / 80.;
            let (cob, desc) = if roof {
                let cob_col = rng.int(1, 8);
                (
                    Cob::Roof { row, col, cob_col },
                    format!("delay {row} {col} {cob_col}"),
                )
            } else {
                (Cob::Ground { row, col }, format!("delay {row} {col}"))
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
        let slow = match iced {
            0 => "u".to_string(),
            100000 => "i".to_string(),
            c => format!("iced={c}"),
        };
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

    /// (x, rnd) of the reference trajectories: a dense grid, the candidate x values with rnd
    /// 0 / 100, the exact rnd landing thresholds at those x, and the exact x landing thresholds
    /// between them.
    fn reference_samples(roof: bool, min: f32, max: f32) -> Vec<(f32, f32)> {
        let lo = min.max(GARG_THROW_IMP_THRES.next_up());
        if lo > max {
            return vec![];
        }
        let mut xs: Vec<f32> = Vec::new();
        let width = (max - lo) as f64;
        let n = 400usize;
        let step = (width / n as f64).max(1. / 64.);
        let mut t = lo as f64;
        while t <= max as f64 {
            xs.push(t as f32);
            t += step;
        }
        let special = if roof { 680f32 } else { 500. };
        for s in [special, special.next_up()] {
            if lo <= s && s <= max {
                xs.push(s);
            }
        }
        let mut cand_xs = Vec::new();
        for x_int in lo.floor() as i32..=max.floor() as i32 {
            let clo = lo.max(x_int as f32);
            let chi = max.min(((x_int + 1) as f32).next_down());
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
        let rnds = (0..=400).map(|i| i as f32 * 0.25).collect::<Vec<_>>();
        let mut out = Vec::new();
        for &x in &xs {
            if rnd_applies(x, roof) {
                out.extend(rnds.iter().map(|&r| (x, r)));
            } else {
                out.push((x, 0.));
            }
        }
        let land = |x: f32, r: f32| {
            let mut fl = Flights::default();
            let f = fl.simulate(x, throw_distance(x, r, roof), roof);
            fl.land(f)
        };
        for &x in &cand_xs {
            out.push((x, 0.));
            if rnd_applies(x, roof) {
                out.push((x, RND_MAX));
                let (k0, k100) = (land(x, 0.), land(x, RND_MAX));
                for k in k100..k0 {
                    let r = threshold(
                        |r| altitude_after(x, throw_distance(x, r, roof), roof, k).is_some(),
                        None,
                    );
                    out.push((x, r));
                    out.push((x, r.next_up()));
                }
            }
        }
        // x landing thresholds between consecutive candidate x (rnd 0 and 100).
        for w in cand_xs.windows(2) {
            if w[0].floor() != w[1].floor() {
                continue;
            }
            for r in [0., RND_MAX] {
                let (mut a, mut b) = (w[0].to_bits(), w[1].to_bits());
                let ka = land(f32::from_bits(a), r);
                let kb = land(f32::from_bits(b), r);
                if ka == kb {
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

    fn reference(cfg: &Config) -> Option<(Eat, Intercept)> {
        let roof = cfg.scene.is_roof();
        let samples = reference_samples(roof, cfg.min, cfg.max);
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

    fn batch_result(cfg: &Config) -> Option<(Eat, Intercept)> {
        let batch = ImpBatch::new(&cfg.scene, &cfg.rows, cfg.min, cfg.max)?;
        let (mut eat, mut intercept) =
            super::super::judge(&batch, &[(cfg.explode.clone(), &cfg.rows)], cfg.iced);
        if cfg.doom {
            eat.shift_to_plant_intercept();
            intercept.shift_to_plant_intercept();
        }
        Some((eat, intercept))
    }

    fn show(r: &Option<(Eat, Intercept)>) -> String {
        match r {
            None => "none".into(),
            Some((e, Intercept::Ticks(t))) => format!("{t} {e:?}"),
            Some((e, Intercept::Empty)) => format!("empty {e:?}"),
        }
    }

    /// Batch results against per-trajectory simulation of dense samples plus the candidate
    /// trajectories, on random configs. Run with
    /// `cargo test --release -- --ignored batch_matches_brute_force --nocapture`
    /// (PUC_E2E_CONFIGS sets the number of configs per scene, default 2000).
    #[test]
    #[ignore]
    fn batch_matches_brute_force() {
        let per_scene: u64 = std::env::var("PUC_E2E_CONFIGS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(2000);
        let t0 = Instant::now();
        let results = (0..3 * per_scene)
            .into_par_iter()
            .map(|i| {
                let mut rng = Rng(0xC0FFEE ^ (i * 0x9E37));
                let cfg = random_config(&mut rng, scene_of(i));
                let want = reference(&cfg);
                let got = batch_result(&cfg);
                let same = match (&want, &got) {
                    (None, None) => true,
                    (Some((we, wi)), Some((ge, gi))) => we == ge && wi == gi,
                    _ => false,
                };
                let nontrivial = matches!(&want, Some((_, Intercept::Ticks(t))) if !t.is_empty());
                (i, same, cfg.desc, show(&want), show(&got), nontrivial)
            })
            .collect::<Vec<_>>();
        let bad = results.iter().filter(|r| !r.1).collect::<Vec<_>>();
        for (i, _, desc, want, got, _) in bad.iter().take(40) {
            println!("#{i} {desc}\n   reference {want}\n   batch     {got}");
        }
        for s in 0..3 {
            let n = results.iter().filter(|r| r.0 % 3 == s).count();
            let b = bad.iter().filter(|r| r.0 % 3 == s).count();
            let t = results.iter().filter(|r| r.0 % 3 == s && r.5).count();
            println!(
                "{:?}: {b} / {n} differ ({t} with a non-empty reference intercept)",
                ["pe", "de", "re"][s as usize]
            );
        }
        println!("elapsed {:?}", t0.elapsed());
        assert!(bad.is_empty());
    }
    /// Timing of the worst `max` case. Run with
    /// `cargo test --release -- --ignored bench_worst_max --nocapture`.
    #[test]
    #[ignore]
    fn bench_worst_max() {
        for (scene, name) in [(Scene::PE, "pe"), (Scene::DE, "de"), (Scene::RE, "re")] {
            let rows = all_garg_rows(&scene);
            for _ in 0..3 {
                let t0 = Instant::now();
                let batch = ImpBatch::new(&scene, &rows, 400.01, 854.).unwrap();
                let t1 = Instant::now();
                let mut n = 0;
                for v in 0..800 {
                    let col = v as f32 / 80.;
                    let cob = if scene.is_roof() {
                        Cob::Roof {
                            row: 3,
                            col,
                            cob_col: 4,
                        }
                    } else {
                        Cob::Ground { row: 3, col }
                    };
                    let explode = Explode::of_cob(&cob, &scene);
                    let r = rows
                        .iter()
                        .copied()
                        .filter(|r| (r - 3).abs() <= 1)
                        .collect::<Vec<_>>();
                    if let Intercept::Ticks(t) = batch.intercept(&explode, &r, 0) {
                        n += t.is_empty() as i32;
                    }
                }
                let t2 = Instant::now();
                let _ = batch.eat(0);
                println!(
                    "{name}: build {:?}, 800 explosions {:?} (empty {n}), k_end {}, vertices {}",
                    t1 - t0,
                    t2 - t1,
                    batch.k_end,
                    batch.vertices.len()
                );
            }
        }
    }
}
