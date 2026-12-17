//! Instruments: an index (watched, not traded) or an index option.

use std::fmt;

use crate::price::Price;
use crate::time::Date;

/// Call or put.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum OptionKind {
    /// Call option (CE).
    Call,
    /// Put option (PE).
    Put,
}

impl OptionKind {
    /// Parses `CE`/`PE`, `C`/`P` or `CALL`/`PUT`, case-insensitively.
    pub fn parse(s: &str) -> Option<OptionKind> {
        match s.trim().to_ascii_uppercase().as_str() {
            "CE" | "C" | "CALL" => Some(OptionKind::Call),
            "PE" | "P" | "PUT" => Some(OptionKind::Put),
            _ => None,
        }
    }
}

impl fmt::Display for OptionKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            OptionKind::Call => "CE",
            OptionKind::Put => "PE",
        })
    }
}

/// Something with a price series in a session.
///
/// The derived ordering (indices first, then options by underlying, expiry,
/// strike, kind) is used everywhere a deterministic order is needed.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Instrument {
    /// An index such as NIFTY. Indices are not tradable.
    Index {
        /// Upper-case symbol, e.g. `NIFTY`.
        symbol: String,
    },
    /// An index option contract.
    Option {
        /// Upper-case underlying symbol, e.g. `NIFTY`.
        underlying: String,
        /// Expiry date.
        expiry: Date,
        /// Strike price.
        strike: Price,
        /// Call or put.
        kind: OptionKind,
    },
}

impl Instrument {
    /// An index. The symbol is upper-cased.
    pub fn index(symbol: impl AsRef<str>) -> Instrument {
        Instrument::Index {
            symbol: symbol.as_ref().trim().to_ascii_uppercase(),
        }
    }

    /// An option. The underlying is upper-cased.
    pub fn option(
        underlying: impl AsRef<str>,
        expiry: Date,
        strike: Price,
        kind: OptionKind,
    ) -> Instrument {
        Instrument::Option {
            underlying: underlying.as_ref().trim().to_ascii_uppercase(),
            expiry,
            strike,
            kind,
        }
    }

    /// True for option contracts.
    pub fn is_option(&self) -> bool {
        matches!(self, Instrument::Option { .. })
    }
}

impl fmt::Display for Instrument {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Instrument::Index { symbol } => f.write_str(symbol),
            Instrument::Option {
                underlying,
                expiry,
                strike,
                kind,
            } => {
                // Whole-rupee strikes print without decimals: "NIFTY 2025-11-25 26000 CE".
                if strike.paise() % 100 == 0 {
                    write!(f, "{underlying} {expiry} {} {kind}", strike.paise() / 100)
                } else {
                    write!(f, "{underlying} {expiry} {strike} {kind}")
                }
            }
        }
    }
}

/// A compact handle for an instrument within one session.
///
/// Ids follow the instrument ordering, so they are the same on every run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct InstrumentId(pub(crate) u32);

impl InstrumentId {
    pub(crate) fn idx(self) -> usize {
        self.0 as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_and_order() {
        let exp = Date::from_ymd(2025, 11, 25).unwrap();
        let ce = Instrument::option("nifty", exp, Price::from_rupees(26_000), OptionKind::Call);
        assert_eq!(ce.to_string(), "NIFTY 2025-11-25 26000 CE");
        let idx = Instrument::index("nifty");
        assert_eq!(idx.to_string(), "NIFTY");
        assert!(idx < ce, "indices sort before options");
    }

    #[test]
    fn option_kind_parse() {
        assert_eq!(OptionKind::parse("ce"), Some(OptionKind::Call));
        assert_eq!(OptionKind::parse("PUT"), Some(OptionKind::Put));
        assert_eq!(OptionKind::parse("FUT"), None);
    }
}
