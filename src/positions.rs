//! Zombie x extremes per type, wave and ice timeline.

use crate::zmc::{self, Walk, ZombieType, UNIT};
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

type GargKey = (Vec<i64>, i64);

// Process-wide so a long-running MCP server also reuses results; bounded.
static GARG: LazyLock<Mutex<HashMap<GargKey, (f32, f32)>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
const GARG_CAP: usize = 4096;

/// Gargantuar x range at `tick` as the game's f32. Ice ticks outside `1..=tick` do nothing.
pub fn garg_x(ice: &[i32], tick: i32) -> (f32, f32) {
    let mut v: Vec<i64> = ice
        .iter()
        .filter(|&&t| (1..=tick).contains(&t))
        .map(|&t| i64::from(t))
        .collect();
    v.sort_unstable();
    v.dedup();
    let key = (v, i64::from(tick));
    if let Some(&hit) = GARG.lock().unwrap().get(&key) {
        return hit;
    }
    let d = zmc::zombie_data(ZombieType::Gargantuar);
    let (lo, hi) = Walk::land(ZombieType::Gargantuar)
        .unwrap()
        .dx_at(&key.0, key.1);
    let x = |spawn: i64, dx: i64| ((spawn * UNIT - dx) as f64 / UNIT as f64) as f32;
    let r = (x(d.spawn.0, hi), x(d.spawn.1, lo));
    let mut c = GARG.lock().unwrap();
    if c.len() >= GARG_CAP {
        c.clear();
    }
    c.insert(key, r);
    r
}
