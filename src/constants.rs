#![allow(clippy::excessive_precision)]

/// Garg release tick minus 1 by its chill counter at the end of the activation tick (test anchor).
#[cfg(test)]
pub const IMP_SPAWN_TIME_OF_SLOW_CD_AT_COB_TIME: [i32; 211] = [
    105, 105, 106, 106, 107, 107, 108, 108, 109, 109, 110, 110, 111, 111, 112, 112, 113, 113, 114,
    114, 115, 115, 116, 116, 117, 117, 118, 118, 119, 119, 120, 120, 121, 121, 122, 122, 123, 123,
    124, 124, 125, 125, 126, 126, 127, 127, 128, 128, 129, 129, 130, 130, 131, 131, 132, 132, 133,
    133, 134, 134, 135, 135, 136, 136, 137, 137, 138, 138, 139, 139, 140, 140, 141, 141, 142, 142,
    143, 143, 144, 144, 145, 145, 146, 146, 147, 147, 148, 148, 149, 149, 150, 150, 151, 151, 152,
    152, 153, 153, 154, 154, 155, 155, 156, 156, 157, 157, 158, 158, 159, 159, 160, 160, 161, 161,
    162, 162, 163, 163, 164, 164, 165, 165, 166, 166, 167, 167, 168, 168, 169, 169, 170, 170, 171,
    171, 172, 172, 173, 173, 174, 174, 175, 175, 176, 176, 177, 177, 178, 178, 179, 179, 180, 180,
    181, 181, 182, 182, 183, 183, 184, 184, 185, 185, 186, 186, 187, 187, 188, 188, 189, 189, 190,
    190, 191, 191, 192, 192, 193, 193, 194, 194, 195, 195, 196, 196, 197, 197, 198, 198, 199, 199,
    200, 200, 201, 201, 202, 202, 203, 203, 204, 204, 205, 205, 206, 206, 207, 207, 208, 208, 209,
    209, 210,
];
/// Imp landing-anim ticks by its chill counter before the landing update (test anchor).
#[cfg(test)]
pub const IMP_S72_TIME_OF_SLOW_CD_AT_BIRTH: [i32; 52] = [
    25, 25, 26, 26, 27, 27, 28, 28, 29, 29, 30, 30, 31, 31, 32, 32, 33, 33, 34, 34, 35, 35, 36, 36,
    37, 37, 38, 38, 39, 39, 40, 40, 41, 41, 42, 42, 43, 43, 44, 45, 45, 46, 46, 47, 47, 48, 48, 49,
    49, 50, 50, 51,
];

pub use crate::imp_garg_tables::{MAX_IMP_X, MAX_IMP_X_OF_ROOF, MIN_IMP_X, MIN_IMP_X_OF_ROOF};
use crate::imp_garg_tables::{MIN_MAX_GARG_X_OF_IMP_POS, MIN_MAX_GARG_X_OF_IMP_POS_OF_ROOF};

pub fn imp_x_bounds(is_roof: bool) -> (i32, i32) {
    if is_roof {
        (MIN_IMP_X_OF_ROOF, MAX_IMP_X_OF_ROOF)
    } else {
        (MIN_IMP_X, MAX_IMP_X)
    }
}

pub fn min_max_garg_pos_of_imp_x_by_scene(imp_x: i32, is_roof: bool) -> Option<(f32, f32)> {
    let (min_imp_x, max_imp_x) = imp_x_bounds(is_roof);
    if imp_x < min_imp_x || imp_x > max_imp_x {
        return None;
    }
    if is_roof {
        MIN_MAX_GARG_X_OF_IMP_POS_OF_ROOF
            .get((imp_x - MIN_IMP_X_OF_ROOF) as usize)
            .cloned()
    } else {
        MIN_MAX_GARG_X_OF_IMP_POS
            .get((imp_x - MIN_IMP_X) as usize)
            .cloned()
    }
}

pub fn union_min_max_garg_pos_of_imp_x_range(
    min_imp_x: i32,
    max_imp_x: i32,
    is_roof: bool,
) -> Option<(f32, f32)> {
    let mut min_garg_x = f32::INFINITY;
    let mut max_garg_x = f32::NEG_INFINITY;
    let mut found = false;
    for imp_x in min_imp_x..=max_imp_x {
        if let Some((curr_min, curr_max)) = min_max_garg_pos_of_imp_x_by_scene(imp_x, is_roof) {
            if curr_min < min_garg_x {
                min_garg_x = curr_min;
            }
            if curr_max > max_garg_x {
                max_garg_x = curr_max;
            }
            found = true;
        }
    }
    if found {
        Some((min_garg_x, max_garg_x))
    } else {
        None
    }
}
