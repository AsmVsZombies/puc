mod calculate_pos_distribution;
pub mod common;
mod parse_data;

pub use common::{ZombieData, ZombieType};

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
    let d = calculate_pos_distribution::calculate_pos_distribution(
        &ZOMBIE_DB[&ZombieType::Gargantuar],
        &ice_times_i64,
        i64::from(time),
    );
    let result = (d.min as f32, d.max as f32);
    let mut cache = GARG_X_CACHE.lock().unwrap();
    if cache.len() >= GARG_X_CACHE_CAP {
        cache.clear();
    }
    cache.insert(key, result);
    result
}
