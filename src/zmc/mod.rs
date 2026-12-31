mod calculate_pos_distribution;
pub mod common;
mod parse_data;

pub use common::{ZombieData, ZombieType};

use num_traits::ToPrimitive;
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

/// Static metadata for a zombie type (spawn, defense box, calculator metadata).
pub fn zombie_data(t: ZombieType) -> &'static common::ZombieData {
    &ZOMBIE_DB[&t]
}

fn ensure_rayon_pool_initialized() {
    static INIT: std::sync::Once = std::sync::Once::new();
    INIT.call_once(|| {
        let _ = rayon::ThreadPoolBuilder::new()
            .stack_size(16 << 20)
            .build_global();
    });
}

lazy_static::lazy_static! {
    static ref ZOMBIE_DB: std::collections::HashMap<ZombieType, common::ZombieData> =
        parse_data::get_zombie_db(include_bytes!("../../assets/data.csv"));
}

type GargXKey = (Vec<i32>, i32);

// Process-wide so a long-running MCP server also reuses results across tool calls.
static GARG_X_CACHE: LazyLock<Mutex<HashMap<GargXKey, (f32, f32)>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
const GARG_X_CACHE_CAP: usize = 4096;

pub fn min_max_garg_x_from_zmc(ice_times: &[i32], time: i32) -> (f32, f32) {
    // Same normalization as calculate_pos_distribution's time plan (sorted, deduped, only
    // ice in 1..=time), so equivalent inputs share one entry.
    let mut ice: Vec<i32> = ice_times
        .iter()
        .copied()
        .filter(|t| (1..=time).contains(t))
        .collect();
    ice.sort_unstable();
    ice.dedup();
    let key = (ice, time);
    if let Some(&hit) = GARG_X_CACHE.lock().unwrap().get(&key) {
        return hit;
    }

    ensure_rayon_pool_initialized();
    let ice_times_i64: Vec<i64> = key.0.iter().map(|&x| i64::from(x)).collect();
    let data = &ZOMBIE_DB[&ZombieType::Gargantuar];
    let (dx_min, dx_max) =
        calculate_pos_distribution::dx_extremes(data, &ice_times_i64, i64::from(time)).unwrap();
    let x_min = common::Num::from_integer(data.spawn.0) - dx_max;
    let x_max = common::Num::from_integer(data.spawn.1) - dx_min;
    let result = (
        x_min.to_f64().unwrap() as f32,
        x_max.to_f64().unwrap() as f32,
    );
    let mut cache = GARG_X_CACHE.lock().unwrap();
    if cache.len() >= GARG_X_CACHE_CAP {
        cache.clear();
    }
    cache.insert(key, result);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use common::Num;

    #[test]
    fn far_left_and_long_walks() {
        // x < 0 used to index a histogram out of bounds.
        let (dx_min, dx_max) =
            calculate_pos_distribution::dx_extremes(zombie_data(ZombieType::Ladder), &[], 2300)
                .unwrap();
        assert!(dx_max > Num::from_integer(780) && dx_min < dx_max);
        // Walks over 1000 px used to be clamped by a 1000 px sentinel.
        let (dx_min, _) =
            calculate_pos_distribution::dx_extremes(zombie_data(ZombieType::Balloon), &[], 4000)
                .unwrap();
        assert_eq!(dx_min, Num::new(3768 * 4000, 16384));
    }
}
