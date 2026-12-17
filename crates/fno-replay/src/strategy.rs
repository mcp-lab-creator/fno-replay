//! The interface user strategies implement, and the orders they emit.

use std::fmt;

use crate::instrument::Instrument;
use crate::replay::Context;
use crate::time::Timestamp;

/// A trading strategy, written in Rust.
///
/// The replay calls these methods in a fixed order:
///
/// 1. [`on_session_start`](Strategy::on_session_start) once, at market open, before any bar has closed.
/// 2. [`on_bar`](Strategy::on_bar) once per bar interval (every minute by
///    default), right after that interval's bars close, **even if no bar closed**.
/// 3. [`on_session_end`](Strategy::on_session_end) once, at market close.
///
/// Through the [`Context`] a strategy can only see bars that have already
/// closed. There is no way to reach future data through it.
pub trait Strategy {
    /// Called once at market open. No bars are visible yet.
    fn on_session_start(&mut self, _ctx: &mut Context<'_>) {}

    /// Called after each bar interval closes.
    fn on_bar(&mut self, ctx: &mut Context<'_>);

    /// Called once at market close, after the last `on_bar`.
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

/// What a strategy asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrderRequest {
    /// The option to trade.
    pub instrument: Instrument,
    /// Buy or sell.
    pub side: Side,
    /// Number of units (not lots).
    pub quantity: u32,
}

impl OrderRequest {
    /// A market buy.
    pub fn buy(instrument: Instrument, quantity: u32) -> OrderRequest {
        OrderRequest {
            instrument,
            side: Side::Buy,
            quantity,
        }
    }

    /// A market sell.
    pub fn sell(instrument: Instrument, quantity: u32) -> OrderRequest {
        OrderRequest {
            instrument,
            side: Side::Sell,
            quantity,
        }
    }
}

/// Sequential order number within a replay, starting at 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct OrderId(pub u64);

/// An order accepted by the replay.
///
/// Phase 1 records orders only. Filling them (fill models, slippage, charges)
/// comes in Phase 2.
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
}

/// Why an order was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum OrderError {
    /// Quantity was zero.
    ZeroQuantity,
    /// Indices cannot be traded.
    NotTradable,
    /// No bar for this instrument has closed yet, so there is no price.
    NoMarketData,
}

impl fmt::Display for OrderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            OrderError::ZeroQuantity => "quantity must be positive",
            OrderError::NotTradable => "indices cannot be traded",
            OrderError::NoMarketData => "no closed bar for this instrument yet",
        })
    }
}

impl std::error::Error for OrderError {}
