//! Prices and money as whole paise. Never floating point.

use std::fmt;
use std::str::FromStr;

/// A price or amount of money in paise (1 rupee = 100 paise).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Price(i64);

/// Why a price string could not be parsed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParsePriceError {
    /// Not a decimal number.
    Invalid,
    /// Has non-zero digits beyond two decimal places.
    SubPaisa,
    /// Too large to represent.
    Overflow,
}

impl fmt::Display for ParsePriceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            ParsePriceError::Invalid => "not a decimal number",
            ParsePriceError::SubPaisa => "more precise than one paisa",
            ParsePriceError::Overflow => "too large",
        })
    }
}

impl std::error::Error for ParsePriceError {}

impl Price {
    /// Zero.
    pub const ZERO: Price = Price(0);

    /// From paise.
    pub const fn from_paise(paise: i64) -> Price {
        Price(paise)
    }

    /// From whole rupees.
    pub const fn from_rupees(rupees: i64) -> Price {
        Price(rupees * 100)
    }

    /// The value in paise.
    pub const fn paise(self) -> i64 {
        self.0
    }

    /// True if this is a whole multiple of `tick`. A zero tick matches everything.
    pub fn is_multiple_of(self, tick: Price) -> bool {
        tick.0 == 0 || self.0 % tick.0 == 0
    }

    /// Rounds down to a multiple of `tick` (towards minus infinity).
    pub fn round_down_to(self, tick: Price) -> Price {
        if tick.0 <= 0 {
            return self;
        }
        Price(self.0.div_euclid(tick.0) * tick.0)
    }

    /// Rounds up to a multiple of `tick` (towards plus infinity).
    pub fn round_up_to(self, tick: Price) -> Price {
        if tick.0 <= 0 {
            return self;
        }
        let down = self.round_down_to(tick);
        if down == self {
            self
        } else {
            Price(down.0 + tick.0)
        }
    }

    /// This price times a quantity: the value of `quantity` units.
    pub fn times(self, quantity: u32) -> Price {
        Price(self.0 * i64::from(quantity))
    }

    /// `percent` per cent of this price, rounded down to whole paise.
    /// `percent` is in whole per cent, so `percent_floor(80)` is 80%.
    pub fn percent_floor(self, percent: u32) -> Price {
        Price((self.0 * i64::from(percent)).div_euclid(100))
    }

    /// `percent` per cent of this price, rounded up to whole paise.
    pub fn percent_ceil(self, percent: u32) -> Price {
        let n = self.0 * i64::from(percent);
        Price(n.div_euclid(100) + i64::from(n.rem_euclid(100) != 0))
    }
}

impl std::ops::Add for Price {
    type Output = Price;
    fn add(self, rhs: Price) -> Price {
        Price(self.0 + rhs.0)
    }
}

impl std::ops::Sub for Price {
    type Output = Price;
    fn sub(self, rhs: Price) -> Price {
        Price(self.0 - rhs.0)
    }
}

impl std::ops::AddAssign for Price {
    fn add_assign(&mut self, rhs: Price) {
        self.0 += rhs.0;
    }
}

impl std::ops::SubAssign for Price {
    fn sub_assign(&mut self, rhs: Price) {
        self.0 -= rhs.0;
    }
}

impl std::iter::Sum for Price {
    fn sum<I: Iterator<Item = Price>>(iter: I) -> Price {
        Price(iter.map(|p| p.0).sum())
    }
}

impl Price {
    /// Parses a decimal rupee amount such as `120`, `120.5` or `120.05`.
    ///
    /// Trailing zeros beyond two decimals are accepted (`120.0500`); any other
    /// digit beyond two decimals is rejected rather than rounded.
    pub fn parse(s: &str) -> Result<Price, ParsePriceError> {
        let s = s.trim();
        let (negative, body) = match s.strip_prefix('-') {
            Some(b) => (true, b),
            None => (false, s.strip_prefix('+').unwrap_or(s)),
        };
        let (int_part, frac_part) = body.split_once('.').unwrap_or((body, ""));
        if int_part.is_empty() && frac_part.is_empty() {
            return Err(ParsePriceError::Invalid);
        }
        if !int_part.bytes().all(|b| b.is_ascii_digit())
            || !frac_part.bytes().all(|b| b.is_ascii_digit())
        {
            return Err(ParsePriceError::Invalid);
        }

        let mut rupees: i64 = 0;
        for b in int_part.bytes() {
            rupees = rupees
                .checked_mul(10)
                .and_then(|r| r.checked_add(i64::from(b - b'0')))
                .ok_or(ParsePriceError::Overflow)?;
        }

        let frac = frac_part.as_bytes();
        let digit = |i: usize| frac.get(i).map_or(0, |b| i64::from(b - b'0'));
        if frac.iter().skip(2).any(|&b| b != b'0') {
            return Err(ParsePriceError::SubPaisa);
        }
        let paise = rupees
            .checked_mul(100)
            .and_then(|p| p.checked_add(digit(0) * 10 + digit(1)))
            .ok_or(ParsePriceError::Overflow)?;
        Ok(Price(if negative { -paise } else { paise }))
    }
}

impl FromStr for Price {
    type Err = ParsePriceError;
    fn from_str(s: &str) -> Result<Price, ParsePriceError> {
        Price::parse(s)
    }
}

impl fmt::Display for Price {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let sign = if self.0 < 0 { "-" } else { "" };
        let abs = self.0.unsigned_abs();
        write!(f, "{sign}{}.{:02}", abs / 100, abs % 100)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_exactly() {
        assert_eq!(Price::parse("120"), Ok(Price::from_paise(12_000)));
        assert_eq!(Price::parse("120.5"), Ok(Price::from_paise(12_050)));
        assert_eq!(Price::parse("120.05"), Ok(Price::from_paise(12_005)));
        assert_eq!(Price::parse(" 120.0500 "), Ok(Price::from_paise(12_005)));
        assert_eq!(Price::parse(".5"), Ok(Price::from_paise(50)));
        assert_eq!(Price::parse("-1.25"), Ok(Price::from_paise(-125)));
        assert_eq!(Price::parse("26004.10"), Ok(Price::from_paise(2_600_410)));
    }

    #[test]
    fn rejects_bad_input() {
        assert_eq!(Price::parse(""), Err(ParsePriceError::Invalid));
        assert_eq!(Price::parse("."), Err(ParsePriceError::Invalid));
        assert_eq!(Price::parse("1e3"), Err(ParsePriceError::Invalid));
        assert_eq!(Price::parse("12,000"), Err(ParsePriceError::Invalid));
        assert_eq!(Price::parse("120.051"), Err(ParsePriceError::SubPaisa));
        assert_eq!(
            Price::parse("99999999999999999999"),
            Err(ParsePriceError::Overflow)
        );
    }

    #[test]
    fn displays_two_decimals() {
        assert_eq!(Price::from_paise(12_005).to_string(), "120.05");
        assert_eq!(Price::from_paise(-125).to_string(), "-1.25");
        assert_eq!(Price::from_paise(7).to_string(), "0.07");
    }

    #[test]
    fn tick_check() {
        let tick = Price::from_paise(5);
        assert!(Price::from_paise(12_005).is_multiple_of(tick));
        assert!(!Price::from_paise(12_003).is_multiple_of(tick));
    }

    #[test]
    fn rounding_and_percent() {
        let tick = Price::from_paise(5);
        assert_eq!(
            Price::from_paise(9_603).round_down_to(tick),
            Price::from_paise(9_600)
        );
        assert_eq!(
            Price::from_paise(9_603).round_up_to(tick),
            Price::from_paise(9_605)
        );
        assert_eq!(
            Price::from_paise(9_600).round_up_to(tick),
            Price::from_paise(9_600)
        );
        let entry = Price::from_paise(12_005); // 120.05
        assert_eq!(entry.percent_floor(80), Price::from_paise(9_604)); // 96.04
        assert_eq!(entry.percent_ceil(130), Price::from_paise(15_607)); // 156.065 -> 156.07
        assert_eq!(
            Price::from_paise(12_000).percent_ceil(130),
            Price::from_paise(15_600)
        );
        assert_eq!(Price::from_rupees(120).times(75), Price::from_rupees(9_000));
        assert_eq!(
            Price::from_rupees(3) - Price::from_rupees(5),
            Price::from_rupees(-2)
        );
    }
}
