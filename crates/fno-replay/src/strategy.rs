//! The interface user strategies implement, and the orders they emit.

use std::fmt;

use crate::instrument::Instrument;
use crate::price::Price;
use crate::replay::Context;
use crate::time::Timestamp;

/// A trading strategy, written in Rust.
///
/// The replay calls these methods in a fixed order:
///
/// 1. [`on_session_start`](Strategy::on_session_start) once, at market open, before any bar has closed.
/// 2. [`on_bar`](Strategy::on_bar) once per bar interval (every minute by
///    default), right after that interval's bars close and any orders were
///    filled, **even if no bar closed**.
/// 3. [`on_session_end`](Strategy::on_session_end) once, at market close.
///
/// Through the [`Context`] a strategy can only see bars that have already
/// closed. There is no way to reach future data through it.
pub trait Strategy {
    /// Called once at market open. No bars are visible yet.
    fn on_session_start(&mut self, _ctx: &mut Context<'_>) {}

    /// Called after each bar interval closes.
    fn on_bar(&mut self, ctx: &mut Context<'_>);

    /// Called once at market close, after the last `on_bar`. Orders placed
    /// here fill at each option's last price of the day.
    fn on_session_end(&mut self, _ctx: &mut Context<'_>) {}
}

/// Buy or sell.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Side {
    /// Buy.
    Buy,
    /// Sell.
    Sell,
}

impl fmt::Display for Side {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Side::Buy => "BUY",
            Side::Sell => "SELL",
        })
    }
}

/// Where an automatic exit sits, relative to the entry fill price.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExitLevel {
    /// Whole per cent away from the entry fill price.
    Percent(u32),
    /// A fixed price.
    Price(Price),
}

/// What a strategy asks for: a market order, optionally with an automatic
/// stop-loss and/or target that are attached once the buy fills.
///
/// ```
/// # use fno_replay::{Date, Instrument, OptionKind, OrderRequest, Price};
/// # let ce = Instrument::option("NIFTY", Date::from_ymd(2025, 11, 25).unwrap(), Price::from_rupees(26_000), OptionKind::Call);
/// let order = OrderRequest::buy(ce, 75).stop_loss_pct(20).target_pct(30);
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrderRequest {
    /// The option to trade.
    pub instrument: Instrument,
    /// Buy or sell.
    pub side: Side,
    /// Number of units (not lots).
    pub quantity: u32,
    /// Automatic stop-loss for a buy.
    pub stop_loss: Option<ExitLevel>,
    /// Automatic target for a buy.
    pub target: Option<ExitLevel>,
}

impl OrderRequest {
    /// A market buy.
    pub fn buy(instrument: Instrument, quantity: u32) -> OrderRequest {
        OrderRequest {
            instrument,
            side: Side::Buy,
            quantity,
            stop_loss: None,
            target: None,
        }
    }

    /// A market sell, closing (part of) a position you hold.
    pub fn sell(instrument: Instrument, quantity: u32) -> OrderRequest {
        OrderRequest {
            instrument,
            side: Side::Sell,
            quantity,
            stop_loss: None,
            target: None,
        }
    }

    /// Sell automatically if the price falls `percent`% below the entry fill.
    pub fn stop_loss_pct(mut self, percent: u32) -> OrderRequest {
        self.stop_loss = Some(ExitLevel::Percent(percent));
        self
    }

    /// Sell automatically if the price falls to `price` or below.
    pub fn stop_loss_at(mut self, price: Price) -> OrderRequest {
        self.stop_loss = Some(ExitLevel::Price(price));
        self
    }

    /// Sell automatically if the price rises `percent`% above the entry fill.
    pub fn target_pct(mut self, percent: u32) -> OrderRequest {
        self.target = Some(ExitLevel::Percent(percent));
        self
    }

    /// Sell automatically if the price rises to `price` or above.
    pub fn target_at(mut self, price: Price) -> OrderRequest {
        self.target = Some(ExitLevel::Price(price));
        self
    }
}

/// Sequential order number within a replay, starting at 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct OrderId(pub u64);

/// Where an order is in its life.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OrderStatus {
    /// Waiting for the next bar of its instrument.
    Pending,
    /// Filled. See the replay's fills for price and reason.
    Filled,
    /// Will never fill.
    Cancelled(CancelReason),
}

/// Why an order was cancelled after it was accepted.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum CancelReason {
    /// The option did not trade within the allowed wait.
    NoTrade {
        /// The allowed wait, in bars.
        waited_bars: u32,
    },
    /// Not enough cash when the order came to fill.
    InsufficientCash {
        /// Cost of the fill.
        needed: Price,
        /// Cash available.
        available: Price,
    },
    /// The position to sell was already closed (e.g. by a stop-loss).
    PositionClosed,
    /// The session ended and the option had no recent price.
    SessionEndedWithoutPrice,
}

impl fmt::Display for CancelReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CancelReason::NoTrade { waited_bars } => {
                write!(f, "no trade in this option within {waited_bars} bar(s)")
            }
            CancelReason::InsufficientCash { needed, available } => {
                write!(f, "needed {needed} but only {available} cash available")
            }
            CancelReason::PositionClosed => f.write_str("the position was already closed"),
            CancelReason::SessionEndedWithoutPrice => {
                f.write_str("session ended and the option had no recent price")
            }
        }
    }
}

/// An order accepted by the replay.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Order {
    /// Order number.
    pub id: OrderId,
    /// Replay clock time when the strategy submitted it.
    pub submitted_at: Timestamp,
    /// The option to trade.
    pub instrument: Instrument,
    /// Buy or sell.
    pub side: Side,
    /// Number of units.
    pub quantity: u32,
    /// Requested stop-loss, if any.
    pub stop_loss: Option<ExitLevel>,
    /// Requested target, if any.
    pub target: Option<ExitLevel>,
    /// Current status.
    pub status: OrderStatus,
}

/// Why an order was refused at submission.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum OrderError {
    /// Quantity was zero.
    ZeroQuantity,
    /// Indices cannot be traded.
    NotTradable,
    /// No bar for this instrument has closed yet, so there is no price.
    NoMarketData,
    /// Selling more than you hold (after pending sells). Short selling is not supported.
    InsufficientPosition {
        /// Units held and not already being sold.
        available: u32,
    },
    /// Stop-loss/target are only allowed on buys.
    ExitOnSell,
    /// A stop-loss percent must be 1–99 and a target percent at least 1.
    InvalidExitLevel,
    /// The session has ended.
    SessionOver,
}

impl fmt::Display for OrderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            OrderError::ZeroQuantity => f.write_str("quantity must be positive"),
            OrderError::NotTradable => f.write_str("indices cannot be traded"),
            OrderError::NoMarketData => f.write_str("no closed bar for this instrument yet"),
            OrderError::InsufficientPosition { available } => write!(
                f,
                "cannot sell more than you hold ({available} available); short selling is not supported"
            ),
            OrderError::ExitOnSell => f.write_str("stop-loss and target are only allowed on buys"),
            OrderError::InvalidExitLevel => f.write_str(
                "stop-loss percent must be 1-99 and target percent at least 1",
            ),
            OrderError::SessionOver => f.write_str("the session has ended"),
        }
    }
}

impl std::error::Error for OrderError {}
