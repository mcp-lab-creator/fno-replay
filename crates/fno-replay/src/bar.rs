//! OHLC bars and session configuration.

use crate::instrument::InstrumentId;
use crate::price::Price;
use crate::time::{TimeOfDay, Timestamp};

/// One OHLC bar.
///
/// `start` is the bar's **opening** time: the 09:15 one-minute bar covers
/// 09:15:00 to 09:15:59 and becomes visible to strategies at 09:16:00.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bar {
    /// Which instrument this bar belongs to.
    pub instrument: InstrumentId,
    /// Opening time of the bar (IST).
    pub start: Timestamp,
    /// First traded price in the bar.
    pub open: Price,
    /// Highest price in the bar.
    pub high: Price,
    /// Lowest price in the bar.
    pub low: Price,
    /// Last traded price in the bar.
    pub close: Price,
    /// Traded quantity (0 if not supplied).
    pub volume: u64,
    /// Open interest, if supplied.
    pub open_interest: Option<u64>,
}

/// Session timing and validation rules.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SessionConfig {
    /// Bar length in seconds. Default 60.
    pub bar_interval_secs: u32,
    /// Opening time of the first bar. Default 09:15.
    pub market_open: TimeOfDay,
    /// Session close: the last bar starts one interval before this. Default 15:30.
    pub market_close: TimeOfDay,
    /// Minimum price step for options. Default ₹0.05.
    pub option_tick: Price,
}

impl Default for SessionConfig {
    fn default() -> SessionConfig {
        SessionConfig {
            bar_interval_secs: 60,
            market_open: TimeOfDay::hms(9, 15, 0),
            market_close: TimeOfDay::hms(15, 30, 0),
            option_tick: Price::from_paise(5),
        }
    }
}

impl SessionConfig {
    pub(crate) fn check(&self) -> Result<(), String> {
        if self.bar_interval_secs == 0 {
            return Err("bar_interval_secs must be positive".into());
        }
        if self.market_open >= self.market_close {
            return Err("market_open must be before market_close".into());
        }
        let span = self.market_close.secs() - self.market_open.secs();
        if span % self.bar_interval_secs != 0 {
            return Err(format!(
                "session length ({span}s) is not a whole number of bars of {}s",
                self.bar_interval_secs
            ));
        }
        if self.option_tick.paise() <= 0 {
            return Err("option_tick must be positive".into());
        }
        Ok(())
    }
}
