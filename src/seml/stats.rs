//! One-sided 95% confidence bounds for estimates that sit exactly at 0 or 1,
//! where `mean±se` would claim zero uncertainty. The two-sided exact
//! (Clopper–Pearson) 95% interval for k successes in n independent units
//! reaches 0 only when k = 0 (upper end 1 - 0.025^(1/n)) and reaches 1 only
//! when k = n (lower end 0.025^(1/n)); every other estimate keeps `mean±se`.

const TAIL: f64 = 0.025;
const EXACT_TOL: f64 = 1e-12;
/// Two-sided 95% normal quantile, i.e. a one-sided 97.5% bound.
const Z_975: f64 = 1.959963984540054;
/// Smallest nonzero per-run loss of one explosion and of one bite on a cob.
pub const EXPLODE_TIER: f64 = 300.0;
pub const BITE_TIER: f64 = 4.0;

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

/// Upper bound for a non-negative per-run mean that is exactly 0 over `n`
/// runs, whose smallest nonzero per-run value is `tier`: at most a fraction
/// `U(n)` of runs can be nonzero, each contributing at least `tier`.
pub fn zero_mean_bound(mean: f64, tier: f64, n: i64) -> Option<String> {
    if mean.abs() > EXACT_TOL {
        return None;
    }
    edge_bound(0.0, tier, n, Round::SigFigs(2))
}

/// Upper bound for the total per-run loss (炮伤 = 瞬伤 + 损伤) when at least
/// one component is exactly 0 over `n` runs. Data cannot tell an impossible
/// component from a rare one, so an all-zero component contributes its worst
/// case `tier * U(n)` (300 per explosion, 4 per bite); an observed component
/// contributes `mean + z * se`. Each part is a one-sided 97.5% bound, so the
/// sum holds at >= 95% (Bonferroni).
pub fn total_loss_bound(
    explode_mean: f64,
    explode_se: f64,
    hp_mean: f64,
    hp_se: f64,
    n: i64,
) -> Option<String> {
    let explode_zero = explode_mean.abs() <= EXACT_TOL;
    let hp_zero = hp_mean.abs() <= EXACT_TOL;
    if n <= 0 || !(explode_zero || hp_zero) {
        return None;
    }
    let u = upper_at_zero(n);
    let part = |zero: bool, mean: f64, se: f64, tier: f64| {
        if zero {
            tier * u
        } else {
            mean + Z_975 * se
        }
    };
    let bound = part(explode_zero, explode_mean, explode_se, EXPLODE_TIER)
        + part(hp_zero, hp_mean, hp_se, BITE_TIER);
    let (r, dp) = ceil_sig(bound, 2);
    Some(format!("<{}", fmt_dp(r, dp)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounds_at_1500() {
        let u = upper_at_zero(1500);
        let l = lower_at_one(1500);
        assert!((u - 0.002456229).abs() < 1e-8, "{u}");
        assert!((l - 0.997543771).abs() < 1e-8, "{l}");
        assert!((u + l - 1.0).abs() < 1e-15);
        // Definition check: L^n == 0.025.
        assert!((l.powf(1500.0) - 0.025).abs() < 1e-12);
    }

    #[test]
    fn rounding_helpers() {
        assert_eq!(ceil_dp(0.2456229, 2), 0.25);
        assert_eq!(ceil_dp(0.25, 2), 0.25);
        assert_eq!(floor_dp(99.7543771, 2), 99.75);
        assert_eq!(ceil_dp(0.002456229, 6), 0.002457);
        assert_eq!(ceil_sig(0.2456229, 2), (0.25, 2));
        assert_eq!(ceil_sig(0.0996, 2), (0.10, 2));
        assert_eq!(ceil_sig(0.0991, 2), (0.10, 2));
        assert_eq!(ceil_sig(30.85, 2), (31.0, 0));
        assert_eq!(ceil_sig(123.4, 2), (130.0, -1));
        assert_eq!(ceil_sig(120.0, 2), (120.0, -1));
    }

    #[test]
    fn proportion_bounds() {
        // 0/1500 and 1500/1500 as percent cells.
        assert_eq!(
            edge_bound(0.0, 100.0, 1500, Round::Decimals(2)).as_deref(),
            Some("<0.25")
        );
        assert_eq!(
            edge_bound(100.0, 100.0, 1500, Round::Decimals(2)).as_deref(),
            Some(">99.75")
        );
        assert_eq!(
            edge_bound(0.0, 100.0, 1500, Round::SigFigs(2)).as_deref(),
            Some("<0.25")
        );
        assert_eq!(
            edge_bound(100.0, 100.0, 1500, Round::SigFigs(2)).as_deref(),
            Some(">99.75")
        );
        // Plain probabilities at 6 decimals and 2 significant figures.
        assert_eq!(
            edge_bound(0.0, 1.0, 1500, Round::Decimals(6)).as_deref(),
            Some("<0.002457")
        );
        assert_eq!(
            edge_bound(1.0, 1.0, 1500, Round::Decimals(6)).as_deref(),
            Some(">0.997543")
        );
        assert_eq!(
            edge_bound(1.0, 1.0, 1500, Round::SigFigs(2)).as_deref(),
            Some(">0.9975")
        );
        // Interior estimate and missing n keep mean±se.
        assert_eq!(
            edge_bound(100.0 / 1500.0, 100.0, 1500, Round::Decimals(2)),
            None
        );
        assert_eq!(edge_bound(0.0, 100.0, 0, Round::Decimals(2)), None);
        // Scaled rate (smash CSV k*p with k = 500).
        assert_eq!(
            edge_bound(0.0, 500.0, 1500, Round::SigFigs(2)).as_deref(),
            Some("<1.3")
        );
        assert_eq!(
            edge_bound(500.0, 500.0, 1500, Round::SigFigs(2)).as_deref(),
            Some(">498.7")
        );
    }

    #[test]
    fn explode_zero_bounds() {
        // U(10000) = 3.6882e-4: 4 * U = 0.001475, 300 * U = 0.1106.
        assert_eq!(zero_mean_bound(0.0, 4.0, 10000).as_deref(), Some("<0.0015"));
        assert_eq!(zero_mean_bound(0.0, 300.0, 10000).as_deref(), Some("<0.12"));
        assert_eq!(zero_mean_bound(0.03, 4.0, 10000), None);
    }

    #[test]
    fn total_loss_bounds() {
        // Both zero at R = 10000: (300 + 4) * 3.6882e-4 = 0.1121.
        assert_eq!(
            total_loss_bound(0.0, 0.0, 0.0, 0.0, 10000).as_deref(),
            Some("<0.12")
        );
        // No explosion seen, bites observed: 0.30 + 1.96 * 0.30 + 300 * U(1000).
        // U(1000) = 3.6822e-3 -> 1.1047; total 1.9927 -> "<2.0".
        assert_eq!(
            total_loss_bound(0.0, 0.0, 0.30, 0.30, 1000).as_deref(),
            Some("<2.0")
        );
        // Explosions seen, no bites: 33.9 + 1.96 * 2.3 + 4 * U(1000) = 38.4227 -> "<39".
        assert_eq!(
            total_loss_bound(33.9, 2.3, 0.0, 0.0, 1000).as_deref(),
            Some("<39")
        );
        // Both observed: keep mean±se.
        assert_eq!(total_loss_bound(33.9, 2.3, 0.3, 0.3, 1000), None);
    }
}
