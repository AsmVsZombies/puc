//! Confidence bounds for estimates that sit exactly at 0 or 1, where
//! `mean±se` would claim zero uncertainty: one end of the two-sided exact
//! (Clopper–Pearson) 95% interval, i.e. a one-sided 97.5% bound. For k
//! successes in n independent units the interval reaches 0 only when k = 0
//! (upper end 1 - 0.025^(1/n)) and reaches 1 only when k = n (lower end
//! 0.025^(1/n)); every other estimate keeps `mean±se`.

const TAIL: f64 = 0.025;
const EXACT_TOL: f64 = 1e-12;

/// Suppress a displayed negative zero without pre-rounding other values.
pub(super) fn no_neg_zero(v: f64, dp: i32) -> f64 {
    if (v * 10f64.powi(dp)).round() == 0.0 {
        0.0
    } else {
        v
    }
}

/// `1 - 0.025^(1/n)`: the upper bound after 0 of `n` successes, and also the
/// distance `1 - L` of the lower bound `L` after `n` of `n`.
pub fn upper_at_zero(n: i64) -> f64 {
    // expm1 keeps precision for large n, where 0.025^(1/n) is close to 1.
    -(TAIL.ln() / n as f64).exp_m1()
}

/// `0.025^(1/n)`: the lower bound after `n` of `n` successes.
pub fn lower_at_one(n: i64) -> f64 {
    (TAIL.ln() / n as f64).exp()
}

/// Display rounding of a bound; always rounded away from the estimate so the
/// printed bound stays valid.
#[derive(Clone, Copy)]
pub enum Round {
    Decimals(i32),
    SigFigs(i32),
}

// The epsilon keeps FP noise on an exactly representable product (0.25 * 100 =
// 25.000000000000004) from bumping the result a whole unit up.
pub fn ceil_dp(x: f64, dp: i32) -> f64 {
    round_dp(x, dp, |v| (v - 1e-9).ceil())
}

pub fn floor_dp(x: f64, dp: i32) -> f64 {
    round_dp(x, dp, |v| (v + 1e-9).floor())
}

fn round_dp(x: f64, dp: i32, op: impl Fn(f64) -> f64) -> f64 {
    if dp >= 0 {
        let scale = 10f64.powi(dp);
        op(x * scale) / scale
    } else {
        let scale = 10f64.powi(-dp);
        op(x / scale) * scale
    }
}

/// Rounds positive `x` up to `sig` significant figures; returns the value and
/// the decimal places it needs (negative for magnitudes above `sig` digits).
pub fn ceil_sig(x: f64, sig: i32) -> (f64, i32) {
    let mag = x.log10().floor() as i32;
    let mut dp = sig - 1 - mag;
    let mut r = ceil_dp(x, dp);
    // Rounding up may carry into the next magnitude (0.0996 -> 0.100).
    if r.log10().floor() as i32 > mag {
        dp -= 1;
        r = ceil_dp(x, dp);
    }
    (r, dp)
}

fn fmt_dp(v: f64, dp: i32) -> String {
    format!("{:.*}", dp.max(0) as usize, v)
}

/// The bound string (no suffix) for a displayed estimate `mean = p * scale`
/// over `n` independent units: `<scale*U` when p == 0, `>scale*L` when p == 1,
/// `None` otherwise (or when `n <= 0`). The `>` side rounds the distance
/// `scale*(1-L)` up and subtracts it from `scale`, so it is rounded down.
pub fn edge_bound(mean: f64, scale: f64, n: i64, round: Round) -> Option<String> {
    if n <= 0 || !scale.is_finite() || scale <= 0.0 {
        return None;
    }
    let p = mean / scale;
    let at_one = if p.abs() <= EXACT_TOL {
        false
    } else if (p - 1.0).abs() <= EXACT_TOL {
        true
    } else {
        return None;
    };
    let d = scale * upper_at_zero(n);
    let (r, dp) = match round {
        Round::Decimals(dp) => (ceil_dp(d, dp), dp),
        Round::SigFigs(sig) => ceil_sig(d, sig),
    };
    Some(if at_one {
        format!(">{}", fmt_dp(scale - r, dp))
    } else {
        format!("<{}", fmt_dp(r, dp))
    })
}

/// Standard error of the mean from a sum and sum of squares over `count` runs
/// (`vendor/common/test.h::sample_standard_error`).
pub fn sample_standard_error(sum: f64, sum_sq: f64, count: i64) -> f64 {
    if count < 2 {
        return 0.0;
    }
    let n = count as f64;
    let mean = sum / n;
    let variance = (sum_sq - n * mean * mean) / (n - 1.0);
    if variance > 0.0 {
        (variance / n).sqrt()
    } else {
        0.0
    }
}
