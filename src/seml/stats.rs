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

/// Per-tick sums over `n` runs of the realized explosion damage X and the
/// pop-timing-averaged estimate A (same expectation), their squares and the
/// squared difference.
pub struct ExplodePair {
    pub x: f64,
    pub xx: f64,
    pub a: f64,
    pub aa: f64,
    pub dd: f64,
}

/// Sample covariance from sums.
fn sample_cov(sxy: f64, sx: f64, sy: f64, n: f64) -> f64 {
    (sxy - sx * sy / n) / (n - 1.0)
}

impl ExplodePair {
    fn cov_xa(&self, n: f64) -> f64 {
        sample_cov((self.xx + self.aa - self.dd) / 2.0, self.x, self.a, n)
    }

    /// Var(X), floored at 300 E[X] - E[X]^2 with E[X] estimated by A: X is
    /// a multiple of 300 per run, so X^2 >= 300 X. Without the floor, a tick
    /// where no run happened to explode would estimate Var(X) = 0 and pick
    /// X = 0 over the informative A.
    fn var_x(&self, n: f64) -> f64 {
        let a = self.a / n;
        sample_cov(self.xx, self.x, self.x, n).max(EXPLODE_TIER * a - a * a)
    }

    /// Coefficient of the control variate X - A (mean 0) minimizing the
    /// variance of Y = X - beta (X - A): beta = 1 gives A, beta = 0 gives X.
    /// Estimated from the same runs (bias O(1/n)).
    pub fn beta(&self, n: i64) -> f64 {
        if n < 2 {
            return 1.0;
        }
        let n = n as f64;
        let vx = self.var_x(n);
        let va = sample_cov(self.aa, self.a, self.a, n);
        let c = self.cov_xa(n);
        let vd = vx + va - 2.0 * c;
        if vd > 0.0 {
            (vx - c) / vd
        } else {
            1.0
        }
    }

    pub fn mean(&self, beta: f64, n: i64) -> f64 {
        (self.x - beta * (self.x - self.a)) / n.max(1) as f64
    }

    /// Per-run sample variance of Y.
    pub fn var(&self, beta: f64, n: i64) -> f64 {
        if n < 2 {
            return 0.0;
        }
        let n = n as f64;
        let vx = self.var_x(n);
        let va = sample_cov(self.aa, self.a, self.a, n);
        let c = self.cov_xa(n);
        (1.0 - beta).powi(2) * vx + beta * beta * va + 2.0 * beta * (1.0 - beta) * c
    }

    pub fn se(&self, beta: f64, n: i64) -> f64 {
        (self.var(beta, n).max(0.0) / n.max(1) as f64).sqrt()
    }

    /// SE of Y + H (H: hp loss, sum `h`, squares `hh`), given the sums of
    /// (X + H)^2 and (A + H)^2.
    pub fn total_se(&self, beta: f64, h: f64, hh: f64, xh2: f64, ah2: f64, n: i64) -> f64 {
        if n < 2 {
            return 0.0;
        }
        let nf = n as f64;
        let vh = sample_cov(hh, h, h, nf);
        let cxh = sample_cov((xh2 - self.xx - hh) / 2.0, self.x, h, nf);
        let cah = sample_cov((ah2 - self.aa - hh) / 2.0, self.a, h, nf);
        let v = self.var(beta, n) + vh + 2.0 * ((1.0 - beta) * cxh + beta * cah);
        (v.max(0.0) / nf).sqrt()
    }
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

    fn pair(runs: &[(f64, f64)]) -> ExplodePair {
        let mut p = ExplodePair {
            x: 0.0,
            xx: 0.0,
            a: 0.0,
            aa: 0.0,
            dd: 0.0,
        };
        for &(x, a) in runs {
            p.x += x;
            p.xx += x * x;
            p.a += a;
            p.aa += a * a;
            p.dd += (x - a) * (x - a);
        }
        p
    }

    #[test]
    fn explode_control_variate() {
        // X constant, A noisy: Y should be X with zero variance.
        let p = pair(&[(300.0, 100.0), (300.0, 500.0), (300.0, 250.0), (300.0, 350.0)]);
        let b = p.beta(4);
        assert!(b.abs() < 1e-12, "{b}");
        assert!((p.mean(b, 4) - 300.0).abs() < 1e-9);
        assert!(p.se(b, 4) < 1e-9);
        // A constant, X noisy: Y should be A.
        let p = pair(&[(0.0, 30.0), (300.0, 30.0), (0.0, 30.0), (0.0, 30.0)]);
        let b = p.beta(4);
        assert!((b - 1.0).abs() < 1e-12, "{b}");
        assert!((p.mean(b, 4) - 30.0).abs() < 1e-9);
        // No run exploded, A small but positive: keep A, not X = 0.
        let p = pair(&[(0.0, 0.0), (0.0, 0.3), (0.0, 0.0), (0.0, 0.1)]);
        let b = p.beta(4);
        assert!(b > 0.99, "{b}");
        assert!((p.mean(b, 4) - 0.1).abs() < 1e-3);
        // The optimum is never worse than either input.
        let p = pair(&[(0.0, 10.0), (300.0, 200.0), (300.0, 120.0), (0.0, 60.0), (600.0, 400.0)]);
        let b = p.beta(5);
        assert!(p.var(b, 5) <= p.var(0.0, 5) + 1e-9);
        assert!(p.var(b, 5) <= p.var(1.0, 5) + 1e-9);
    }
}
