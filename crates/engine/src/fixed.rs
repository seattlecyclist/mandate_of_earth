//! Fixed-point numbers. All simulation state uses [`Fx`], so native and WASM
//! builds produce bit-identical results. Floats appear only at map load
//! ([`Fx::from_f64`]) and for display ([`Fx::to_f64`]).

use std::fmt;
use std::ops::{Add, AddAssign, Div, Mul, Neg, Sub, SubAssign};

/// Fractional bits.
pub const FRAC: u32 = 20;
const ONE_RAW: i64 = 1 << FRAC;

/// A signed fixed-point number with 20 fractional bits (about 1e-6 resolution,
/// range about ±8.8e12). Arithmetic saturates instead of overflowing, and
/// division by zero yields zero, so no input can make the engine panic.
#[derive(
    Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, serde::Serialize, serde::Deserialize,
)]
#[serde(transparent)]
pub struct Fx(pub i64);

impl Fx {
    /// 0.
    pub const ZERO: Fx = Fx(0);
    /// 1.
    pub const ONE: Fx = Fx(ONE_RAW);
    /// Largest value.
    pub const MAX: Fx = Fx(i64::MAX);

    /// An integer.
    pub const fn int(i: i64) -> Fx {
        Fx(i.saturating_mul(ONE_RAW))
    }

    /// `n / d` exactly rounded toward negative infinity; zero if `d == 0`.
    pub const fn ratio(n: i64, d: i64) -> Fx {
        if d == 0 {
            return Fx::ZERO;
        }
        Fx(sat(((n as i128) << FRAC).div_euclid(d as i128)))
    }

    /// Quantize a float from real data. Non-finite input becomes zero.
    pub fn from_f64(x: f64) -> Fx {
        if !x.is_finite() {
            return Fx::ZERO;
        }
        let v = (x * ONE_RAW as f64).round();
        if v >= i64::MAX as f64 {
            Fx::MAX
        } else if v <= i64::MIN as f64 {
            Fx(i64::MIN)
        } else {
            Fx(v as i64)
        }
    }

    /// Float value, for display and reports only. Never feed it back into state.
    pub fn to_f64(self) -> f64 {
        self.0 as f64 / ONE_RAW as f64
    }

    /// Integer part, rounded toward negative infinity.
    pub const fn floor(self) -> i64 {
        self.0 >> FRAC
    }

    /// Square root; zero for negative input.
    pub fn sqrt(self) -> Fx {
        if self.0 <= 0 {
            return Fx::ZERO;
        }
        Fx(sat(isqrt((self.0 as u128) << FRAC) as i128))
    }

    /// `self^1.5`, used by the gravity model.
    pub fn pow_1_5(self) -> Fx {
        self * self.sqrt()
    }

    /// Clamp into `[lo, hi]`.
    pub fn clamp(self, lo: Fx, hi: Fx) -> Fx {
        if self < lo {
            lo
        } else if self > hi {
            hi
        } else {
            self
        }
    }

    /// Absolute value (saturating).
    pub fn abs(self) -> Fx {
        Fx(self.0.saturating_abs())
    }

    /// True when the value is above zero.
    pub const fn is_pos(self) -> bool {
        self.0 > 0
    }
}

const fn sat(v: i128) -> i64 {
    if v > i64::MAX as i128 {
        i64::MAX
    } else if v < i64::MIN as i128 {
        i64::MIN
    } else {
        v as i64
    }
}

fn isqrt(n: u128) -> u128 {
    if n < 2 {
        return n;
    }
    // Newton's method from an over-estimate; monotone decreasing, so it terminates.
    let mut x = 1u128 << (128 - n.leading_zeros()).div_ceil(2);
    loop {
        let y = (x + n / x) >> 1;
        if y >= x {
            return x;
        }
        x = y;
    }
}

impl Add for Fx {
    type Output = Fx;
    fn add(self, o: Fx) -> Fx {
        Fx(self.0.saturating_add(o.0))
    }
}
impl Sub for Fx {
    type Output = Fx;
    fn sub(self, o: Fx) -> Fx {
        Fx(self.0.saturating_sub(o.0))
    }
}
impl Neg for Fx {
    type Output = Fx;
    fn neg(self) -> Fx {
        Fx(self.0.saturating_neg())
    }
}
impl Mul for Fx {
    type Output = Fx;
    fn mul(self, o: Fx) -> Fx {
        Fx(sat((self.0 as i128 * o.0 as i128) >> FRAC))
    }
}
impl Div for Fx {
    type Output = Fx;
    fn div(self, o: Fx) -> Fx {
        if o.0 == 0 {
            return Fx::ZERO;
        }
        // Fast path: the shifted numerator fits in i64. Same result as the i128 path.
        const LIM: i64 = 1 << (63 - FRAC);
        if self.0 > -LIM && self.0 < LIM {
            return Fx((self.0 << FRAC).div_euclid(o.0));
        }
        Fx(sat(((self.0 as i128) << FRAC).div_euclid(o.0 as i128)))
    }
}
impl AddAssign for Fx {
    fn add_assign(&mut self, o: Fx) {
        *self = *self + o;
    }
}
impl SubAssign for Fx {
    fn sub_assign(&mut self, o: Fx) {
        *self = *self - o;
    }
}
impl std::iter::Sum for Fx {
    fn sum<I: Iterator<Item = Fx>>(it: I) -> Fx {
        it.fold(Fx::ZERO, |a, b| a + b)
    }
}
impl fmt::Debug for Fx {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:.6}", self.to_f64())
    }
}
impl fmt::Display for Fx {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:.3}", self.to_f64())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arithmetic() {
        let a = Fx::ratio(3, 2);
        assert_eq!(a * Fx::int(2), Fx::int(3));
        assert_eq!(Fx::int(3) / Fx::int(2), a);
        assert_eq!(Fx::int(7) / Fx::ZERO, Fx::ZERO);
        assert_eq!(Fx::MAX + Fx::ONE, Fx::MAX);
        assert_eq!(Fx::MAX * Fx::int(4), Fx::MAX);
        // Both division paths agree, including negative and huge values.
        for (a, b) in [
            (7i64, 3i64),
            (-7, 3),
            (7, -3),
            (-7, -3),
            (1 << 50, 3),
            (-(1 << 50), 7),
            (i64::MAX, 5),
        ] {
            let slow = Fx(sat(((a as i128) << FRAC).div_euclid(b as i128)));
            assert_eq!(Fx(a) / Fx(b), slow, "{a}/{b}");
        }
        assert_eq!(Fx::from_f64(0.25), Fx::ratio(1, 4));
        assert_eq!(Fx::from_f64(f64::NAN), Fx::ZERO);
        assert_eq!(Fx::from_f64(1e300), Fx::MAX);
    }

    #[test]
    fn sqrt_is_exact_on_squares_and_floor_otherwise() {
        assert_eq!(Fx::int(81).sqrt(), Fx::int(9));
        assert_eq!(Fx::ratio(1, 4).sqrt(), Fx::ratio(1, 2));
        assert_eq!(Fx::int(-4).sqrt(), Fx::ZERO);
        let r = Fx::int(2).sqrt();
        assert!(r * r <= Fx::int(2) && (r + Fx(1)) * (r + Fx(1)) > Fx::int(2));
        assert_eq!(Fx::int(4).pow_1_5(), Fx::int(8));
        assert!(Fx::MAX.sqrt().is_pos());
    }
}
