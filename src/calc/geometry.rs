//! Shared integer hit windows for coord, time and ipp.
use super::{fmt_pixel, ExplodeKind, SceneArg};
use crate::game::{
    self, IntVec2, Landing, RelRow, Scene, COB_X_SHIFT, COL_WIDTH, MAX_HIT_COL_PIXEL, ROOF_FLAT_X,
    ROOF_SLOPE_WIDTH,
};
use crate::positions::{HitBand, Sample};
use crate::variants::Variant;

// A time query revisits the same vertical distances across thousands of ticks.
// Include the tangent (dy == radius), where horizontal reach is exactly zero.
const fn horizontal_reach<const N: usize>() -> [i32; N] {
    let radius = N as i32 - 1;
    let mut reach = [0; N];
    let mut dy = 0;
    while dy <= radius {
        reach[dy as usize] = (radius * radius - dy * dy).isqrt();
        dy += 1;
    }
    reach
}

const COB_REACH: [i32; game::COB_RADIUS as usize + 1] = horizontal_reach();
const DOOM_REACH: [i32; game::DOOM_RADIUS as usize + 1] = horizontal_reach();

/// Inclusive pixels. Keep reversed endpoints for ipp's gap between two windows.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Span {
    pub lo: i32,
    pub hi: i32,
}

impl Span {
    const EMPTY: Self = Self { lo: 1, hi: 0 };
    pub const COB_FIELD: Self = Self {
        lo: 0,
        hi: MAX_HIT_COL_PIXEL,
    };

    pub fn intersect(self, other: Self) -> Self {
        Self {
            lo: self.lo.max(other.lo),
            hi: self.hi.min(other.hi),
        }
    }

    pub fn is_empty(self) -> bool {
        self.lo > self.hi
    }

    pub fn contains(self, x: i32) -> bool {
        self.lo <= x && x <= self.hi
    }

    pub fn columns(self) -> String {
        format!("{}~{}", fmt_pixel(self.lo), fmt_pixel(self.hi))
    }
}

/// Level-ground rows share one result. Use the same legal landings as intercept.
pub(super) fn garg_hit(x: f32, scene: Scene, above: bool) -> String {
    let rows = [RelRow::Above, RelRow::Same, RelRow::Below];
    let targets = if above { &rows[..] } else { &rows[1..] };
    game::landing_xs(&scene, None, x, targets, Landing::Hit)[0]
        .1
        .map_or_else(|| "—".to_string(), fmt_pixel)
}

pub(super) fn garg_safe(x: f32) -> String {
    game::landing_xs(&Scene::PE, None, x, &[RelRow::Same], Landing::NoHit)[0]
        .1
        .map_or_else(|| "—".to_string(), fmt_pixel)
}

/// mX truncates toward zero, but the roof height depends on the original mPosX.
#[derive(Clone, Copy)]
pub(super) struct Batch<'a> {
    pub x: Span,
    left: f32,
    right: f32,
    bands: &'a [HitBand],
}

impl<'a> Batch<'a> {
    pub fn new((lo, hi): (f64, f64)) -> Self {
        let (left, right) = (lo as f32, hi as f32);
        Self {
            x: Span {
                lo: left as i32,
                hi: right as i32,
            },
            left,
            right,
            bands: &[],
        }
    }

    pub fn sample(s: &'a Sample) -> Self {
        Self::new(s.x).with_bands(&s.bands)
    }

    pub fn with_bands(mut self, bands: &'a [HitBand]) -> Self {
        self.bands = bands;
        self
    }

    pub fn pixels((lo, hi): (i32, i32)) -> Self {
        Self {
            x: Span { lo, hi },
            left: lo as f32,
            right: hi as f32,
            bands: &[],
        }
    }

    pub fn full(self, v: &Variant) -> bool {
        v.dmg_range.0 <= self.x.lo && self.x.hi <= v.dmg_range.1
    }

    /// Coord can still show hits on the damageable part of a batch.
    pub fn damageable(mut self, v: &Variant) -> Option<Self> {
        let (lo, hi) = v.dmg_range;
        if self.x.lo < lo {
            self.x.lo = lo;
            self.left = lo as f32;
        }
        if self.x.hi > hi {
            self.x.hi = hi;
            self.right = hi as f32;
        }
        (!self.x.is_empty()).then_some(self)
    }
}

pub(super) struct Geometry {
    scene: Scene,
    kind: ExplodeKind,
    tail: Option<i32>,
}

impl Geometry {
    pub fn new(scene: SceneArg, kind: ExplodeKind, tail: Option<i32>) -> Result<Self, String> {
        if scene == SceneArg::Re && kind == ExplodeKind::Cob {
            let col = tail.ok_or_else(|| t!("coord_need_roof_tail").to_string())?;
            if !(1..=8).contains(&col) {
                return Err(t!("coord_bad_roof_tail").to_string());
            }
        }
        let scene = match scene {
            SceneArg::De => Scene::DE,
            SceneArg::Pe => Scene::PE,
            SceneArg::Re => Scene::RE,
        };
        Ok(Self { scene, kind, tail })
    }

    /// Only this combination can clamp the first row's explosion y to zero.
    pub fn row1_exception(&self) -> bool {
        self.scene.is_roof() && self.kind == ExplodeKind::Cob && self.tail == Some(1)
    }

    fn field(&self) -> Span {
        match self.kind {
            ExplodeKind::Cob => Span::COB_FIELD,
            ExplodeKind::Doom if self.scene.is_roof() => Span {
                lo: COL_WIDTH,
                hi: 9 * COL_WIDTH,
            },
            ExplodeKind::Doom => Span {
                lo: 0,
                hi: 10 * COL_WIDTH,
            },
        }
    }

    pub fn placement(&self, row: i32, col: f64) -> Result<IntVec2, String> {
        let pixel = match self.kind {
            ExplodeKind::Cob => {
                game::hit_pixel(col).ok_or_else(|| t!("time_bad_col").to_string())?
            }
            ExplodeKind::Doom if self.scene.is_roof() => {
                if col.fract() != 0.0 || !(1.0..=9.0).contains(&col) {
                    return Err(t!("time_bad_roof_doom_col").to_string());
                }
                col as i32 * COL_WIDTH
            }
            ExplodeKind::Doom => {
                if !(0.0..=10.0).contains(&col) {
                    return Err(t!("time_bad_col").to_string());
                }
                (col * COL_WIDTH as f64).round() as i32
            }
        };
        Ok(self.center(row, pixel))
    }

    fn center(&self, row: i32, pixel: i32) -> IntVec2 {
        match self.kind {
            ExplodeKind::Cob => game::cob_center(&self.scene, row, pixel, self.tail),
            ExplodeKind::Doom => IntVec2 {
                x: pixel,
                y: game::doom_center_y(&self.scene, row, pixel / COL_WIDTH),
            },
        }
    }

    pub fn target(&self, v: &Variant, lane: i32) -> Target {
        Target {
            roof: self.scene.is_roof(),
            reach: match self.kind {
                ExplodeKind::Cob => &COB_REACH,
                ExplodeKind::Doom => &DOOM_REACH,
            },
            def_x: v.def_x,
            base: self.scene.zombie_base_y() + (lane - 1) * self.scene.row_height(),
            vertical: v.vertical(),
        }
    }

    /// On level ground the center height is constant, so invert the x transform directly.
    fn ground_window(&self, v: &Variant, batch: Batch, offset: i32) -> Span {
        let centers = self
            .target(v, 2 + offset)
            .centers(batch, self.center(2, 0).y);
        match self.kind {
            ExplodeKind::Doom => centers,
            // At the left edge both landing pixels 6 and 7 give center x = 0.
            ExplodeKind::Cob => Span {
                lo: centers.lo + COB_X_SHIFT - i32::from(centers.lo <= 0),
                hi: centers.hi + COB_X_SHIFT - i32::from(centers.hi < 0),
            },
        }
    }

    /// Two-row shots cover same and below. Three-row shots also cover above.
    pub fn yard_window(&self, v: &Variant, batch: Batch, above: bool) -> Span {
        let both = self
            .ground_window(v, batch, 0)
            .intersect(self.ground_window(v, batch, 1));
        if above {
            both.intersect(self.ground_window(v, batch, -1))
        } else {
            both
        }
    }

    /// A change in roof height can split an otherwise continuous landing range.
    pub fn landings(&self, v: &Variant, batch: Batch, row: i32, offset: i32) -> Vec<Span> {
        let field = self.field();
        if !self.scene.is_roof() {
            let hit = self.ground_window(v, batch, offset).intersect(field);
            return if hit.is_empty() { vec![] } else { vec![hit] };
        }

        let step = if self.kind == ExplodeKind::Doom {
            COL_WIDTH
        } else {
            1
        };
        let target = self.target(v, row + offset);
        let mut runs: Vec<Span> = Vec::new();
        let mut last_y = None;
        let mut centers = Span::EMPTY;
        for pixel in (field.lo..=field.hi).step_by(step as usize) {
            let center = self.center(row, pixel);
            if last_y != Some(center.y) {
                last_y = Some(center.y);
                centers = target.centers(batch, center.y);
            }
            if centers.contains(center.x) {
                match runs.last_mut() {
                    Some(last) if last.hi + step == pixel => last.hi = pixel,
                    _ => runs.push(Span {
                        lo: pixel,
                        hi: pixel,
                    }),
                }
            }
        }
        runs
    }
}

pub(super) struct Target {
    roof: bool,
    reach: &'static [i32],
    def_x: (i32, i32),
    base: i32,
    vertical: (i32, i32),
}

impl Target {
    fn window(&self, x: Span, (top, bottom): (i32, i32), cy: i32) -> Span {
        // The game tests the top first, even for an initially negative height.
        let dy = if cy < top {
            top - cy
        } else {
            (cy - bottom).max(0)
        };
        let Some(&reach) = self.reach.get(dy as usize) else {
            return Span::EMPTY;
        };
        Span {
            lo: x.hi + self.def_x.0 - reach,
            hi: x.lo + self.def_x.1 + reach,
        }
    }

    /// Center x values that hit every position in this batch for a fixed explosion y.
    /// On the slope, mY is constant per four pixels. For each such strip it suffices
    /// to check the two ends, intersecting the results across the entire batch.
    pub fn centers(&self, batch: Batch, cy: i32) -> Span {
        let cy = cy - self.base;
        // Pool entry and digging are level-ground trajectories. Never pair the
        // right edge of one group with a height reached only by another.
        if !self.roof {
            if batch.bands.is_empty() {
                return self.window(batch.x, self.vertical, cy);
            }
            return batch
                .bands
                .iter()
                .filter_map(|band| {
                    let (lo, hi) = band.x;
                    let x = batch.x.intersect(Span { lo, hi });
                    (!x.is_empty()).then(|| self.window(x, band.y, cy))
                })
                .reduce(Span::intersect)
                .unwrap_or(Span::EMPTY);
        }
        let left = game::roof_y_shift(batch.left, self.roof) as i32;
        let right = game::roof_y_shift(batch.right, self.roof) as i32;
        let mut allowed = Span {
            lo: i32::MIN,
            hi: i32::MAX,
        };
        let mut x_hi = batch.x.hi;
        for rise in right..=left {
            let edge = ROOF_FLAT_X - (rise + 1) * ROOF_SLOPE_WIDTH;
            // The strip starts just to the right of edge. Truncation rounds negative x up.
            let x_lo = if rise == left {
                batch.x.lo
            } else {
                edge + i32::from(edge < 0)
            };
            allowed = allowed.intersect(self.window(
                Span { lo: x_lo, hi: x_hi },
                self.vertical,
                cy - rise,
            ));
            if allowed.is_empty() {
                break;
            }
            x_hi = edge;
        }
        allowed
    }
}
