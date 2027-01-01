#[cfg(test)]
use crate::constants;
use std::{cmp, ops::Add};

mod batch;
#[cfg(test)]
mod reference;
mod throw;
mod walk;
pub use batch::ImpBatch;
pub use throw::IceTimeline;

const GRAVITY: Vec2 = Vec2 { x: 0., y: -0.05 };
const COL_WIDTH: i32 = 80;
const COB_RADIUS: i32 = 115;
const COB_HIT_RANGE: i32 = 1;
const DOOM_RADIUS: i32 = 250;
const DOOM_HIT_RANGE: i32 = 3;
const GARG_THROW_IMP_THRES: f32 = 400.;
const IMP_DEFENSE_SHIFT: IntVec2 = IntVec2 { x: 36, y: 0 };
const IMP_DEFENSE_WIDTH: i32 = 42;
const IMP_DEFENSE_HEIGHT: i32 = 115;
pub const MIN_GARG_X: f32 = -152.; // 如果 x <= -152., 巨人将进家
pub const MAX_GARG_X: f32 = 854.;
pub const ICE_SLOW_TOTAL_TIME: i32 = 2000;
const FLOAT_INT_DIFF_TOLERANCE: f32 = 0.01;
const GARG_DEFENSE_SHIFT: IntVec2 = IntVec2 { x: -17, y: -38 };
const GARG_DEFENSE_WIDTH: i32 = 125;
const GARG_DEFENSE_HEIGHT: i32 = 154;
const MAX_HIT_COL_PIXEL: i32 = 799;
const COB_HIT_SCAN_RANGE: i32 = 300;

#[derive(Debug)]
struct Vec2 {
    x: f32,
    y: f32,
}

impl Add for Vec2 {
    type Output = Vec2;

    fn add(self, other: Vec2) -> Vec2 {
        Vec2 {
            x: self.x + other.x,
            y: self.y + other.y,
        }
    }
}

#[derive(Debug, Clone)]
pub struct IntVec2 {
    pub x: i32,
    pub y: i32,
}

impl Add for IntVec2 {
    type Output = IntVec2;

    fn add(self, other: IntVec2) -> IntVec2 {
        IntVec2 {
            x: self.x + other.x,
            y: self.y + other.y,
        }
    }
}

struct Rectangle {
    upper_left: IntVec2,
    width: i32,
    height: i32,
}

#[derive(Debug, Clone)]
pub struct Circle {
    pub center: IntVec2,
    radius: i32,
}

fn circle_rectangle_intersect(
    Circle {
        center: IntVec2 { x: cir_x, y: cir_y },
        radius,
    }: &Circle,
    Rectangle {
        upper_left: IntVec2 {
            x: rect_x,
            y: rect_y,
        },
        width: rect_w,
        height: rect_h,
    }: &Rectangle,
) -> bool {
    let x = if *cir_x < *rect_x {
        *rect_x
    } else if *cir_x > *rect_x + *rect_w {
        *rect_x + *rect_w
    } else {
        *cir_x
    };
    let y = if *cir_y < *rect_y {
        *rect_y
    } else if *cir_y > *rect_y + *rect_h {
        *rect_y + *rect_h
    } else {
        *cir_y
    };
    ((*cir_x - x).pow(2) + (*cir_y - y).pow(2)) <= radius.pow(2)
}

#[derive(Clone)]
pub enum DelayMode {
    Delay1, // 拦下行
    Delay2, // 拦两行（本行 + 下行）
    Delay3, // 拦三行（上行 + 本行 + 下行）
}

/// Garg row relative to the cob row.
#[derive(Clone, Copy)]
pub enum RelRow {
    Above,
    Same,
    Below,
}

impl RelRow {
    fn offset(self) -> i32 {
        match self {
            RelRow::Above => -1,
            RelRow::Same => 0,
            RelRow::Below => 1,
        }
    }
}

#[derive(PartialEq, Eq)]
pub enum Scene {
    DE,
    PE,
    RE,
}

impl Scene {
    pub fn all_rows(&self) -> Vec<i32> {
        match self {
            Scene::DE | Scene::RE => vec![1, 2, 3, 4, 5],
            Scene::PE => vec![1, 2, 3, 4, 5, 6],
        }
    }

    pub fn garg_rows_for_cob(&self, hit_row: i32) -> Vec<i32> {
        let mut garg_rows = self
            .hittable_rows(hit_row, COB_HIT_RANGE)
            .into_iter()
            .collect::<Vec<i32>>();
        garg_rows.sort();
        garg_rows
    }

    pub fn garg_rows_for_doom(&self, doom_row: i32) -> Vec<i32> {
        let mut garg_rows = self
            .hittable_rows(doom_row, DOOM_HIT_RANGE)
            .into_iter()
            .collect::<Vec<i32>>();
        garg_rows.sort();
        garg_rows
    }

    fn hittable_rows(&self, hit_row: i32, hit_range: i32) -> Vec<i32> {
        let garg_rows = match self {
            Scene::DE | Scene::RE => vec![1, 2, 3, 4, 5],
            Scene::PE => vec![1, 2, 5, 6],
        };
        garg_rows
            .into_iter()
            .filter(|&v| (v - hit_row).abs() <= hit_range)
            .collect()
    }

    pub fn default_delay_mode(&self, hit_col: f32, cob_col: Option<i32>) -> DelayMode {
        match self {
            Scene::DE => {
                if hit_col <= 5. {
                    DelayMode::Delay3
                } else {
                    DelayMode::Delay2
                }
            }
            Scene::PE => DelayMode::Delay2,
            Scene::RE => {
                if hit_col <= 5. || cob_col.expect(&t!("need_cob_col")) <= 4 {
                    DelayMode::Delay3
                } else {
                    DelayMode::Delay2
                }
            }
        }
    }

    pub fn hit_row_and_garg_rows_of_delay_mode(
        &self,
        delay_mode: &DelayMode,
    ) -> Vec<(i32, Vec<i32>)> {
        match delay_mode {
            DelayMode::Delay1 => match self {
                Scene::DE => vec![(1, vec![2]), (4, vec![5])],
                Scene::PE => vec![(1, vec![2]), (5, vec![6])],
                Scene::RE => vec![(2, vec![3]), (4, vec![5])],
            },
            DelayMode::Delay2 => match self {
                Scene::DE => vec![(1, vec![1, 2]), (4, vec![4, 5])],
                Scene::PE => vec![(1, vec![1, 2]), (5, vec![5, 6])],
                Scene::RE => vec![(2, vec![2, 3]), (4, vec![4, 5])],
            },
            DelayMode::Delay3 => match self {
                Scene::DE => vec![(2, vec![1, 2, 3]), (4, vec![3, 4, 5])],
                Scene::PE => vec![(2, vec![1, 2]), (6, vec![5, 6])],
                Scene::RE => vec![(2, vec![1, 2, 3]), (4, vec![3, 4, 5])],
            },
        }
    }

    fn row_height(&self) -> i32 {
        match self {
            Scene::DE => 100,
            Scene::PE | Scene::RE => 85,
        }
    }

    fn zombie_base_y(&self) -> i32 {
        match self {
            Scene::DE | Scene::PE => 50,
            Scene::RE => 40,
        }
    }

    pub fn is_roof(&self) -> bool {
        *self == Scene::RE
    }
}

#[derive(Clone)]
pub enum Cob {
    Ground { row: i32, col: f32 },
    Roof { row: i32, col: f32, cob_col: i32 },
}

impl Cob {
    pub fn row(&self) -> i32 {
        match self {
            Cob::Ground { row, .. } | Cob::Roof { row, .. } => *row,
        }
    }
    pub fn col(&self) -> f32 {
        match self {
            Cob::Ground { col, .. } | Cob::Roof { col, .. } => *col,
        }
    }
}

pub struct Doom {
    pub row: i32,
    pub col: i32,
}

#[derive(Debug, Clone)]
pub struct Explode {
    pub range: Circle,
    hittable_rows: Vec<i32>,
}

fn cob_explode_x(x: i32) -> i32 {
    if x >= 7 {
        x - 7
    } else {
        x - 6
    }
}

/// Roof cob explosion center for landing pixel `x` (= round(col * 80)), target row `row` and
/// tail column `cob_col`. The game adds a further ±5 px at `x == left_edge` that depends on the
/// cob's own row (float rounding); it is deliberately not modelled.
pub fn roof_cob_center(x: i32, row: i32, cob_col: i32) -> IntVec2 {
    let mut y = 209 + (row - 1) * 85;
    let step1 = if x <= 206 {
        0
    } else if x >= 527 {
        5
    } else {
        (x - 127) / 80
    };
    y -= step1 * 20;

    let (left_edge, right_edge) = if cob_col >= 7 {
        (510, 523)
    } else {
        (80 * cob_col - 13, 524)
    };
    let step2_shift = 5;
    let step2 = if x <= left_edge {
        0
    } else if x >= right_edge {
        (right_edge - left_edge + 3) / 4 - step2_shift
    } else {
        (x - left_edge + 3) / 4 - step2_shift
    };
    y -= step2;

    IntVec2 {
        x: cob_explode_x(x),
        y: cmp::max(y, 0),
    }
}

fn cob_center(scene: &Scene, row: i32, x: i32, cob_col: Option<i32>) -> IntVec2 {
    match cob_col {
        Some(cob_col) if scene.is_roof() => roof_cob_center(x, row, cob_col),
        _ => IntVec2 {
            x: cob_explode_x(x),
            y: 120 + (row - 1) * scene.row_height(),
        },
    }
}

impl Explode {
    pub fn of_cob(cob: &Cob, scene: &Scene) -> Explode {
        let x = (cob.col() * COL_WIDTH as f32).round() as i32;
        let cob_col = match cob {
            Cob::Ground { .. } => None,
            Cob::Roof { cob_col, .. } => Some(*cob_col),
        };
        Explode {
            range: Circle {
                center: cob_center(scene, cob.row(), x, cob_col),
                radius: COB_RADIUS,
            },
            hittable_rows: scene.hittable_rows(cob.row(), COB_HIT_RANGE),
        }
    }

    pub fn of_doom(Doom { row, col }: &Doom, scene: &Scene) -> Explode {
        // Plant center: mY + 40 with the roof's GridToPixelY slope for columns left of 6.
        let y = if scene.is_roof() {
            110 + (row - 1) * scene.row_height() + 20 * cmp::max(0, 6 - col)
        } else {
            120 + (row - 1) * scene.row_height()
        };
        Explode {
            range: Circle {
                center: IntVec2 {
                    x: col * COL_WIDTH,
                    y,
                },
                radius: DOOM_RADIUS,
            },
            hittable_rows: scene.hittable_rows(*row, DOOM_HIT_RANGE),
        }
    }
}

fn cob_hits_garg(
    scene: &Scene,
    cob_row: i32,
    x: i32,
    cob_col: Option<i32>,
    garg_x: i32,
    garg_row: i32,
) -> bool {
    let rect = Rectangle {
        upper_left: IntVec2 {
            x: garg_x,
            y: scene.zombie_base_y() + (garg_row - 1) * scene.row_height(),
        } + GARG_DEFENSE_SHIFT,
        width: GARG_DEFENSE_WIDTH,
        height: GARG_DEFENSE_HEIGHT,
    };
    circle_rectangle_intersect(
        &Circle {
            center: cob_center(scene, cob_row, x, cob_col),
            radius: COB_RADIUS,
        },
        &rect,
    )
}

/// Cob rows for which a garg at `rel` to the cob row exists on the board.
fn cob_rows_for_rel(scene: &Scene, rel: RelRow) -> Vec<i32> {
    let rows = scene.all_rows();
    rows.iter()
        .copied()
        .filter(|r| rows.contains(&(r + rel.offset())))
        .collect()
}

/// For each cob row with a garg at `rel` to it: the smallest landing pixel such that every
/// landing pixel from it up to `garg_x` hits that garg (truncated mX).
pub fn hit_landing_xs(
    scene: &Scene,
    cob_col: Option<i32>,
    garg_x: i32,
    rel: RelRow,
) -> Vec<(i32, i32)> {
    cob_rows_for_rel(scene, rel)
        .into_iter()
        .map(|cob_row| {
            let hits =
                |x: i32| cob_hits_garg(scene, cob_row, x, cob_col, garg_x, cob_row + rel.offset());
            let lowest = garg_x - COB_HIT_SCAN_RANGE;
            let mut x = garg_x;
            while x > lowest && !hits(x) {
                x -= 1;
            }
            while x > lowest && hits(x - 1) {
                x -= 1;
            }
            (cob_row, x)
        })
        .collect()
}

/// For each cob row with a garg at `rel` to it: the largest landing pixel such that no landing
/// pixel from the far left up to it hits that garg (truncated mX).
pub fn nohit_landing_xs(
    scene: &Scene,
    cob_col: Option<i32>,
    garg_x: i32,
    rel: RelRow,
) -> Vec<(i32, i32)> {
    cob_rows_for_rel(scene, rel)
        .into_iter()
        .map(|cob_row| {
            let hits =
                |x: i32| cob_hits_garg(scene, cob_row, x, cob_col, garg_x, cob_row + rel.offset());
            let mut x = cmp::max(garg_x - COB_HIT_SCAN_RANGE, 0);
            while x < cmp::max(garg_x, MAX_HIT_COL_PIXEL) && !hits(x) {
                x += 1;
            }
            (cob_row, x - 1)
        })
        .collect()
}
#[derive(Debug)]
#[cfg_attr(not(test), allow(dead_code))]
enum ImpState {
    S0,
    S71,
    S72 { countdown: i32 },
}

#[derive(Debug)]
#[cfg_attr(not(test), allow(dead_code))]
struct Position {
    x: f32,
    y: f32,
    h: f32,
    y_shift: f32,
    row: i32,
}

impl Position {
    #[cfg(test)]
    fn interceptable(
        &self,
        Explode {
            range,
            hittable_rows,
        }: &Explode,
    ) -> bool {
        hittable_rows.contains(&self.row)
            && circle_rectangle_intersect(
                range,
                &Rectangle {
                    upper_left: IntVec2 {
                        x: self.x as i32,
                        y: ((self.y + self.y_shift) as i32 as f32 - self.h) as i32,
                    } + IMP_DEFENSE_SHIFT,
                    width: IMP_DEFENSE_WIDTH,
                    height: IMP_DEFENSE_HEIGHT,
                },
            )
    }
}

fn roof_y_shift(x: f32, roof: bool) -> f32 {
    if !roof || x >= 400. {
        0.
    } else {
        (400. - x) / 4.
    }
}

#[derive(Debug)]
#[cfg_attr(not(test), allow(dead_code))]
struct Imp {
    state: ImpState,
    velocity: Vec2,
    position: Position,
    exist_time: i32,
    chill_cd: i32,
}

impl Imp {
    /// Imp thrown by a garg at `garg_pos` with random throw-distance reduction `rnd`, or None if the
    /// garg does not throw (or `rnd` has no effect and a nonzero `rnd` would duplicate rnd = 0).
    fn thrown(
        garg_pos: &Vec2,
        garg_row: i32,
        rnd: f32,
        chill_cd: i32,
        scene: &Scene,
    ) -> Option<Imp> {
        if garg_pos.x <= GARG_THROW_IMP_THRES {
            return None;
        }
        let mut imp_velocity_y = garg_pos.x - 360. - (if scene.is_roof() { 180. } else { 0. });
        let lowerbound = if scene.is_roof() { -140. } else { 40. };
        if imp_velocity_y >= lowerbound {
            if imp_velocity_y > 140. {
                imp_velocity_y -= rnd;
            } else if rnd != 0.0 {
                return None;
            }
        } else {
            imp_velocity_y = lowerbound;
        }
        Some(Imp {
            state: ImpState::S71,
            position: Position {
                x: garg_pos.x - 133.,
                y: garg_pos.y,
                h: 88.,
                y_shift: roof_y_shift(garg_pos.x, scene.is_roof()),
                row: garg_row,
            },
            velocity: Vec2 {
                x: -3.,
                y: imp_velocity_y / 3. * 0.5 * 0.05,
            },
            exist_time: 0,
            chill_cd,
        })
    }

    /// One flight update; returns true when the imp lands.
    fn fly(&mut self, roof: bool) -> bool {
        self.velocity.x += GRAVITY.x;
        self.velocity.y += GRAVITY.y;
        self.position.x += self.velocity.x;
        let new_y_shift = roof_y_shift(self.position.x, roof);
        // Two separate f32 additions, as in the game (altitude += vz; altitude += dy).
        self.position.h += self.velocity.y;
        self.position.h += new_y_shift - self.position.y_shift;
        self.position.y_shift = new_y_shift;
        if self.position.h <= 0. {
            self.position.h = 0.;
            true
        } else {
            false
        }
    }
}

#[derive(PartialEq, Debug, Clone, Copy)]
pub enum Eat {
    Empty,
    Some { eat: i32, iceable: i32 },
}

impl Eat {
    #[cfg(test)]
    fn new(eat: Option<i32>, iceable: Option<i32>) -> Self {
        match (eat, iceable) {
            (Some(e), Some(i)) => Self::Some { eat: e, iceable: i },
            _ => Self::Empty,
        }
    }

    #[cfg(test)]
    fn merge(self, other: Self) -> Self {
        match (self, other) {
            (Self::Empty, any) | (any, Self::Empty) => any,
            (
                Self::Some { eat, iceable },
                Self::Some {
                    eat: other_eat,
                    iceable: other_iceable,
                },
            ) => Self::Some {
                eat: (cmp::min(eat, other_eat)),
                iceable: (cmp::max(iceable, other_iceable)),
            },
        }
    }

    /// Doom acts in the plant phase, before the imp's bite in the zombie phase of the same tick,
    /// so the first harmful doom tick is one after the bite.
    pub fn shift_to_plant_intercept(&mut self) {
        if let Eat::Some { eat, .. } = self {
            *eat += 1;
        }
    }
}

/// Sorted, disjoint, non-adjacent tick segments `(start, end)`; `end == None` marks an open
/// segment (every later tick), which can only be the last one.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Ticks {
    segments: Vec<(i32, Option<i32>)>,
}

impl Ticks {
    /// `flags[i]` tells whether tick `first + i` belongs to the set; if `open`, the run reaching the
    /// last flag continues forever.
    pub(crate) fn from_flags(first: i32, flags: &[bool], open: bool) -> Ticks {
        let mut segments = Vec::new();
        let mut start: Option<i32> = None;
        for (i, &flag) in flags.iter().enumerate() {
            let tick = first + i as i32;
            match (flag, start) {
                (true, None) => start = Some(tick),
                (false, Some(s)) => {
                    segments.push((s, Some(tick - 1)));
                    start = None;
                }
                _ => {}
            }
        }
        if let Some(s) = start {
            let last = first + flags.len() as i32 - 1;
            segments.push((s, if open { None } else { Some(last) }));
        }
        Ticks { segments }
    }

    fn end_value(end: Option<i32>) -> i32 {
        end.unwrap_or(i32::MAX)
    }

    fn intersect(&self, other: &Ticks) -> Ticks {
        let mut segments = Vec::new();
        let (mut i, mut j) = (0, 0);
        while i < self.segments.len() && j < other.segments.len() {
            let (a_start, a_end) = self.segments[i];
            let (b_start, b_end) = other.segments[j];
            let start = cmp::max(a_start, b_start);
            let end = cmp::min(Ticks::end_value(a_end), Ticks::end_value(b_end));
            if start <= end {
                segments.push((start, if end == i32::MAX { None } else { Some(end) }));
            }
            if Ticks::end_value(a_end) < Ticks::end_value(b_end) {
                i += 1;
            } else {
                j += 1;
            }
        }
        Ticks { segments }
    }

    /// Ticks t such that t - s is in the set for every s in [s1, s2].
    fn erode(&self, s1: i32, s2: i32) -> Ticks {
        let segments = self
            .segments
            .iter()
            .filter_map(|&(a, b)| match b {
                None => Some((a + s2, None)),
                Some(b) => (a + s2 <= b + s1).then_some((a + s2, Some(b + s1))),
            })
            .collect();
        Ticks { segments }
    }

    fn shift(&mut self, delta: i32) {
        for (start, end) in &mut self.segments {
            *start += delta;
            if let Some(e) = end {
                *e += delta;
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        self.segments.is_empty()
    }

    /// Ticks at or after `tick`.
    pub fn at_or_after(&self, tick: i32) -> Ticks {
        self.intersect(&Ticks {
            segments: vec![(tick, None)],
        })
    }

    /// Ticks at or before `tick`.
    pub fn at_or_before(&self, tick: i32) -> Ticks {
        self.intersect(&Ticks {
            segments: vec![(i32::MIN, Some(tick))],
        })
    }

    /// Latest tick, or None if the set is empty or open-ended.
    pub fn last_tick(&self) -> Option<i32> {
        self.segments.last().and_then(|(_, end)| *end)
    }
}

impl std::fmt::Display for Ticks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.segments.is_empty() {
            return write!(f, "cannot");
        }
        let parts = self
            .segments
            .iter()
            .map(|(start, end)| match end {
                Some(end) => format!("{}~{}", start, end),
                None => format!("{}+", start),
            })
            .collect::<Vec<_>>();
        write!(f, "{}", parts.join(","))
    }
}

/// Interceptable ticks. `Empty` means no trajectory was simulated (no garg throws); an empty
/// `Ticks` means trajectories were simulated but no tick intercepts all of them.
#[derive(PartialEq, Debug)]
pub enum Intercept {
    Empty,
    Ticks(Ticks),
}

impl Intercept {
    fn merge(self, other: Self) -> Self {
        match (self, other) {
            (Self::Empty, any) | (any, Self::Empty) => any,
            (Self::Ticks(a), Self::Ticks(b)) => Self::Ticks(a.intersect(&b)),
        }
    }

    /// Plant-phase explosions see the imp as it was at the end of the previous tick.
    pub fn shift_to_plant_intercept(&mut self) {
        if let Intercept::Ticks(ticks) = self {
            ticks.shift(1);
        }
    }
}

pub enum GargXRange {
    /// No garg in the range throws (x <= 400).
    Cancelled,
    /// Gargs at x <= 400 are in the range; they do not throw and are left out.
    Clipped {
        min: f32,
        max: f32,
    },
    Ok {
        min: f32,
        max: f32,
    },
}

impl GargXRange {
    pub fn of_min_max_garg_pos(min_max_garg_pos: (f32, f32)) -> GargXRange {
        let (min, max) = min_max_garg_pos;
        if max <= GARG_THROW_IMP_THRES {
            GargXRange::Cancelled
        } else if min <= GARG_THROW_IMP_THRES {
            GargXRange::Clipped { min, max }
        } else {
            GargXRange::Ok { min, max }
        }
    }
}

/// Earliest bite over the whole batch, and the ticks at which every explosion hits every imp of
/// its garg rows.
pub fn judge(batch: &ImpBatch, explode_and_garg_rows: &[(Explode, &Vec<i32>)]) -> (Eat, Intercept) {
    let mut intercept = Intercept::Empty;
    for (explode, garg_rows) in explode_and_garg_rows {
        intercept = intercept.merge(batch.intercept(explode, garg_rows));
    }
    (batch.eat(), intercept)
}

/// Reference simulation of one trajectory (used to validate the batch model).
#[cfg(test)]
fn judge_internal(
    garg_pos: &Vec2,
    garg_row: i32,
    rnd: f32,
    iced: i32,
    scene: &Scene,
    explode: &Explode,
) -> (Eat, Intercept) {
    let imp_spawn_time =
        constants::IMP_SPAWN_TIME_OF_SLOW_CD_AT_COB_TIME[iced.clamp(0, 210) as usize];
    // imp_spawn_time is one less than the spawn frame, at which the garg has already decremented
    // its chill counter; the imp inherits that value.
    let Some(mut imp) = Imp::thrown(garg_pos, garg_row, rnd, iced - imp_spawn_time - 1, scene)
    else {
        return (Eat::Empty, Intercept::Empty);
    };
    let mut eat: Option<i32> = None;
    let mut iceable: Option<i32> = None;
    // hits[k]: whether the imp is hit after k updates. hits[0] stands for the low-index imp's
    // stale rect at its spawn tick, treated as never hit.
    let mut hits = vec![false];
    let mut tick = imp_spawn_time + 1;
    while eat.is_none() || iceable.is_none() {
        imp.exist_time += 1;
        imp.chill_cd -= 1;
        let eat_loop = if imp.chill_cd > 0 { 8 } else { 4 };
        match imp.state {
            ImpState::S71 => {
                if imp.fly(scene.is_roof()) {
                    imp.state = ImpState::S72 {
                        countdown: constants::IMP_S72_TIME_OF_SLOW_CD_AT_BIRTH
                            [(imp.chill_cd + 1).clamp(0, 51) as usize],
                    }
                }
            }
            ImpState::S72 { countdown } => {
                imp.state = ImpState::S72 {
                    countdown: (countdown - 1),
                };
                if countdown - 1 == 0 {
                    imp.state = ImpState::S0;
                    if imp.exist_time % eat_loop == 0 {
                        eat = Some(tick);
                    }
                }
            }
            ImpState::S0 => {
                if iceable.is_none() {
                    // The low-index imp turns normal one tick later, and an ice-shroom (plant
                    // phase) only sees the previous tick's state.
                    iceable = Some(tick + 1);
                }
                if eat.is_none() && imp.exist_time % eat_loop == 0 {
                    eat = Some(tick);
                }
            }
        }
        hits.push(imp.position.interceptable(explode));
        tick += 1;
    }
    // The tick of the high-index imp's k-th update needs both its k-th state and the low-index
    // imp's (k-1)-th state hit. The imp no longer moves once the loop ends, so if its final state
    // is hit, every later tick is interceptable.
    let open = *hits.last().unwrap();
    let mut flags = hits.windows(2).map(|w| w[0] && w[1]).collect::<Vec<bool>>();
    if open {
        flags.push(true);
    }
    let intercept = Ticks::from_flags(imp_spawn_time + 1, &flags, open);
    (Eat::new(eat, iceable), Intercept::Ticks(intercept))
}

pub struct IceAndCobTimes {
    /// Ice times up to the activation (`0 < t <= cob_time`).
    pub ice_times: Vec<i32>,
    /// Ice times after the activation; only the throw and the imp see them.
    pub post_ice_times: Vec<i32>,
    pub cob_time: i32,
}

impl IceAndCobTimes {
    pub fn of_ice_times_and_cob_time(
        ice_times: &[i32],
        cob_time: i32,
    ) -> Result<IceAndCobTimes, String> {
        if cob_time < 0 {
            return Err(format!(
                "{} ({}: {cob_time})",
                t!("cob_time_should_be_non_negative"),
                t!("input_error_got")
            ));
        }
        let mut ice_times = ice_times
            .iter()
            .filter(|&&v| v > 0)
            .cloned()
            .collect::<Vec<i32>>();
        ice_times.sort();
        ice_times.dedup();
        let post_ice_times = ice_times.split_off(ice_times.partition_point(|&v| v <= cob_time));
        Ok(IceAndCobTimes {
            ice_times,
            post_ice_times,
            cob_time,
        })
    }

    /// Ice times that `of_ice_times_and_cob_time` ignores (not after wave start).
    pub fn dropped_ice_times(ice_times: &[i32]) -> Vec<i32> {
        ice_times.iter().filter(|&&v| v <= 0).cloned().collect()
    }

    /// Every ice time of the wave, before and after the activation.
    pub fn all_ice_times(&self) -> Vec<i32> {
        [&self.ice_times[..], &self.post_ice_times[..]].concat()
    }

    /// The wave's ice on the activation clock.
    pub fn timeline(&self) -> IceTimeline {
        let rel = |v: &Vec<i32>| v.iter().map(|t| t - self.cob_time).collect::<Vec<_>>();
        IceTimeline::new(&rel(&self.ice_times), &rel(&self.post_ice_times))
    }
}

pub fn min_max_garg_x(
    IceAndCobTimes {
        ice_times,
        cob_time,
        ..
    }: &IceAndCobTimes,
) -> Result<(f32, f32), String> {
    let (min_x, max_x) = crate::positions::garg_x(ice_times, *cob_time);
    Ok((min_x, max_x))
}

pub fn hit_col_matching_int_pixel(unvalidated_hit_col: f32) -> Option<f32> {
    let pixel = unvalidated_hit_col * 80.;
    let diff_to_int_pixel = f32::min(pixel - pixel.floor(), pixel.ceil() - pixel);
    let is_close_enough_to_int = diff_to_int_pixel <= FLOAT_INT_DIFF_TOLERANCE;
    if is_close_enough_to_int {
        None
    } else {
        Some(pixel.round() / 80.)
    }
}

/// Interceptable ticks at which the imp has already done harm (`eat` is the first harmful tick).
pub fn unsafe_ticks(eat: &Eat, intercept: &Intercept) -> Option<Ticks> {
    match (eat, intercept) {
        (Eat::Some { eat, .. }, Intercept::Ticks(ticks)) => {
            Some(ticks.at_or_after(*eat)).filter(|t| !t.is_empty())
        }
        _ => None,
    }
}

/// Interceptable ticks before the imp does harm.
pub fn safe_ticks(eat: &Eat, intercept: &Intercept) -> Option<Ticks> {
    match (eat, intercept) {
        (Eat::Some { eat, .. }, Intercept::Ticks(ticks)) => {
            Some(ticks.at_or_before(*eat - 1)).filter(|t| !t.is_empty())
        }
        _ => None,
    }
}

fn simulate_flight(garg_x: f32, rnd: f32, scene: &Scene) -> Option<Vec<f32>> {
    let garg_row = 2;
    let mut imp = Imp::thrown(
        &Vec2 {
            x: garg_x,
            y: (scene.zombie_base_y() + (garg_row - 1) * scene.row_height()) as f32,
        },
        garg_row,
        rnd,
        0,
        scene,
    )?;
    let mut xs = Vec::new();
    loop {
        let landed = imp.fly(scene.is_roof());
        xs.push(imp.position.x);
        if landed {
            return Some(xs);
        }
    }
}

pub fn get_imp_x(garg_x: f32, rnd: f32, scene: &Scene) -> f32 {
    // rnd only matters when the throw distance exceeds 140; otherwise rnd = 0 is the only sample.
    simulate_flight(garg_x, rnd, scene)
        .or_else(|| simulate_flight(garg_x, 0., scene))
        .map_or(0., |xs| *xs.last().unwrap())
}

#[cfg(test)]
/// Landing x of every reachable landing frame for a garg at `garg_x` (rnd over [0, 100]). The
/// rnd = 0 imp lands last; the x path does not depend on rnd, and every landing frame between
/// the rnd = 100 and rnd = 0 ones is reachable.
pub fn reachable_imp_landing_xs(garg_x: f32, scene: &Scene) -> Vec<f32> {
    let Some(latest) = simulate_flight(garg_x, 0., scene) else {
        return vec![];
    };
    let earliest_len = simulate_flight(garg_x, 100., scene).map_or(latest.len(), |xs| xs.len());
    latest[earliest_len - 1..].to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ticks(segments: &[(i32, Option<i32>)]) -> Ticks {
        Ticks {
            segments: segments.to_vec(),
        }
    }

    #[test]
    fn ticks_from_flags_and_display() {
        let t = Ticks::from_flags(10, &[false, true, true, false, true], false);
        assert_eq!(t.to_string(), "11~12,14~14");
        let t = Ticks::from_flags(10, &[true, false, true, true], true);
        assert_eq!(t.to_string(), "10~10,12+");
        assert_eq!(
            Ticks::from_flags(10, &[false, false], false).to_string(),
            "cannot"
        );
    }

    #[test]
    fn ticks_intersect_shift_and_bounds() {
        let a = ticks(&[(100, Some(120)), (130, None)]);
        let b = ticks(&[(110, Some(135)), (140, Some(150))]);
        assert_eq!(a.intersect(&b).to_string(), "110~120,130~135,140~150");
        let c = ticks(&[(125, None)]);
        assert_eq!(a.intersect(&c).to_string(), "130+");
        let mut d = a.clone();
        d.shift(1);
        assert_eq!(d.to_string(), "101~121,131+");
        assert_eq!(a.at_or_after(115).to_string(), "115~120,130+");
        assert_eq!(a.at_or_before(131).to_string(), "100~120,130~131");
        assert_eq!(a.at_or_before(131).last_tick(), Some(131));
        assert_eq!(a.at_or_before(99).to_string(), "cannot");
    }

    #[test]
    fn ticks_erode() {
        let a = ticks(&[(0, Some(20)), (25, Some(27)), (30, None)]);
        // Every tick t with t - s in the set for all s in [100, 105].
        assert_eq!(a.erode(100, 105).to_string(), "105~120,135+");
        assert_eq!(a.erode(100, 100).to_string(), "100~120,125~127,130+");
    }

    #[test]
    fn ground_hit_distances_match_known_values() {
        // Ground hit distances 111 (DE above), 118 (PE above), 125 (same/below), for every cob row.
        let all = |v: Vec<(i32, i32)>, want: i32| v.iter().all(|&(_, x)| x == want);
        for garg_x in [450, 600, 700, 854] {
            for (scene, above) in [(Scene::DE, 111), (Scene::PE, 118)] {
                assert!(all(
                    hit_landing_xs(&scene, None, garg_x, RelRow::Above),
                    garg_x - above
                ));
                assert!(all(
                    hit_landing_xs(&scene, None, garg_x, RelRow::Same),
                    garg_x - 125
                ));
                assert!(all(
                    hit_landing_xs(&scene, None, garg_x, RelRow::Below),
                    garg_x - 125
                ));
                assert!(all(
                    nohit_landing_xs(&scene, None, garg_x, RelRow::Above),
                    garg_x - above - 1
                ));
                assert!(all(
                    nohit_landing_xs(&scene, None, garg_x, RelRow::Same),
                    garg_x - 125 - 1
                ));
            }
        }
    }

    /// Regenerates src/imp_garg_tables.rs from `reachable_imp_landing_xs` over every f32 garg x in
    /// (400, 854]. Run with `cargo test --release -- --ignored regenerate_imp_garg_tables`.
    #[test]
    #[ignore]
    fn regenerate_imp_garg_tables() {
        use std::fmt::Write;
        let mut out = String::from(
            "// Generated by game::tests::regenerate_imp_garg_tables; do not edit by hand.\n\
             // For each landing imp x (truncated), the min/max garg x over every f32 garg x in\n\
             // (400, 854] and every reachable landing frame (rnd over [0, 100]).\n\n",
        );
        for (scene, name) in [(Scene::PE, ""), (Scene::RE, "_OF_ROOF")] {
            let mut table: std::collections::BTreeMap<i32, (f32, f32)> = Default::default();
            let mut garg_x = f32::from_bits(GARG_THROW_IMP_THRES.to_bits() + 1);
            while garg_x <= MAX_GARG_X {
                for x in reachable_imp_landing_xs(garg_x, &scene) {
                    let e = table.entry(x as i32).or_insert((garg_x, garg_x));
                    e.0 = e.0.min(garg_x);
                    e.1 = e.1.max(garg_x);
                }
                garg_x = f32::from_bits(garg_x.to_bits() + 1);
            }
            let min = *table.keys().next().unwrap();
            let max = *table.keys().last().unwrap();
            assert_eq!(
                table.len() as i32,
                max - min + 1,
                "{name}: imp x set has gaps"
            );
            writeln!(out, "pub const MIN_IMP_X{name}: i32 = {min};").unwrap();
            writeln!(out, "pub const MAX_IMP_X{name}: i32 = {max};").unwrap();
            writeln!(
                out,
                "pub const MIN_MAX_GARG_X_OF_IMP_POS{name}: [(f32, f32); (MAX_IMP_X{name} - MIN_IMP_X{name} + 1) as usize] = ["
            )
            .unwrap();
            for (lo, hi) in table.values() {
                writeln!(out, "    ({:?}, {:?}),", lo, hi).unwrap();
            }
            out.push_str("];\n\n");
        }
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/src/imp_garg_tables.rs");
        std::fs::write(path, out.trim_end().to_string() + "\n").unwrap();
    }
}
