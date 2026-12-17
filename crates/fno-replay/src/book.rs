//! Orders, fills, positions and cash: the simulated trading account.
//!
//! # Fill rules
//!
//! All prices are whole paise; nothing is rounded silently.
//!
//! * **Market orders** fill at the **open of the next bar** of their option:
//!   an order placed when the 09:20 bar closes (clock 09:21) fills at the
//!   open of the 09:21 bar. The strategy sees the fill at its next `on_bar`.
//! * **Slippage** ([`ReplayConfig::slippage_ticks`]) moves market and
//!   stop-loss fills against you: buys pay more, sells receive less.
//!   Target fills get no slippage (they are limit orders).
//! * **Illiquid options:** if the option has no bar within
//!   [`ReplayConfig::max_wait_bars`] bars, the order is cancelled. A stale
//!   price is never used.
//! * **Stop-loss and target** are attached when the buy fills, measured from
//!   the actual fill price, and checked on every bar from the fill bar on:
//!   * bar opens at or below the stop: sell at the **open** (gap, worse than the stop);
//!   * bar opens at or above the target: sell at the **open** (gap, better than the target);
//!   * stop and target both inside one bar: the order of events inside a bar
//!     is unknown, so the **stop is assumed to come first**;
//!   * otherwise the stop or target fills at its own price.
//!
//!   Stop levels from a percentage are rounded **down** to the tick, and target
//!   levels **up**: both away from the entry, never in your favour.
//! * **End of day:** orders placed in `on_session_end` (or still waiting at
//!   the close) fill at the option's last close, if it traded within
//!   `max_wait_bars` bars of the close. Open stop-loss/target orders lapse.
//!   Positions still open are valued at the last close.
//! * **Charges** (brokerage, STT, exchange fee, SEBI fee, stamp duty, GST)
//!   are worked out from each fill's premium turnover, using the rates for
//!   the session date. See [`crate::charges`]. They build up during the day,
//!   count against the cash you can spend, and are taken from cash at the
//!   close.

use std::collections::BTreeMap;
use std::fmt;

use crate::bar::Bar;
use crate::charges::{ChargeMeter, ChargeModel, Charges};
use crate::instrument::{Instrument, InstrumentId};
use crate::price::Price;
use crate::strategy::{
    CancelReason, ExitLevel, Order, OrderError, OrderId, OrderRequest, OrderStatus, Side,
};
use crate::time::{Date, Timestamp};

/// How the simulated account behaves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReplayConfig {
    /// Cash at the start of the session. Default ₹1,00,000.
    pub starting_cash: Price,
    /// Ticks of adverse slippage on market and stop-loss fills. Default 0.
    pub slippage_ticks: u32,
    /// Bars an order may wait for its option to trade before it is cancelled,
    /// counting the first bar it could fill in. Default 5. Minimum 1.
    pub max_wait_bars: u32,
    /// Brokerage, taxes and fees. Default: NSE index option rates for the
    /// session date and ₹20 brokerage per executed order.
    pub charges: ChargeModel,
}

impl Default for ReplayConfig {
    fn default() -> ReplayConfig {
        ReplayConfig {
            starting_cash: Price::from_rupees(100_000),
            slippage_ticks: 0,
            max_wait_bars: 5,
            charges: ChargeModel::default(),
        }
    }
}

/// Why a fill happened at the price it did.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum FillReason {
    /// Market order, filled at the open of the next bar.
    NextBarOpen,
    /// The price traded at or below the stop-loss.
    StopLoss,
    /// The bar opened below the stop-loss, so it filled at the open.
    StopLossGap,
    /// Stop-loss and target were both inside one bar; the stop was assumed to come first.
    StopLossFirst,
    /// The price traded at or above the target.
    Target,
    /// The bar opened above the target, so it filled at the open.
    TargetGap,
    /// Placed at (or still waiting at) the close; filled at the last price of the day.
    SessionEnd,
}

impl FillReason {
    /// A short stable code, e.g. `"stop_loss_gap"`.
    pub fn code(self) -> &'static str {
        match self {
            FillReason::NextBarOpen => "next_bar_open",
            FillReason::StopLoss => "stop_loss",
            FillReason::StopLossGap => "stop_loss_gap",
            FillReason::StopLossFirst => "stop_loss_first",
            FillReason::Target => "target",
            FillReason::TargetGap => "target_gap",
            FillReason::SessionEnd => "session_end",
        }
    }

    /// A plain-English explanation of the rule that set the price.
    pub fn explanation(self) -> &'static str {
        match self {
            FillReason::NextBarOpen => "market order filled at the open of the next bar",
            FillReason::StopLoss => "price fell to the stop-loss; sold at the stop",
            FillReason::StopLossGap => {
                "bar opened below the stop-loss; sold at the open, worse than the stop"
            }
            FillReason::StopLossFirst => {
                "stop-loss and target were both hit in the same bar; the stop is assumed to come first"
            }
            FillReason::Target => "price rose to the target; sold at the target",
            FillReason::TargetGap => {
                "bar opened above the target; sold at the open, better than the target"
            }
            FillReason::SessionEnd => "filled at the option's last price of the day",
        }
    }
}

impl fmt::Display for FillReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.explanation())
    }
}

/// One executed trade.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fill {
    /// The order this fill belongs to. Stop-loss and target exits carry the
    /// id of the buy they protect.
    pub order: OrderId,
    /// The minute (bar opening time) in which it happened, or the close for end-of-day fills.
    pub time: Timestamp,
    /// The option.
    pub instrument: Instrument,
    /// Buy or sell.
    pub side: Side,
    /// Units.
    pub quantity: u32,
    /// Price paid or received per unit, including slippage.
    pub price: Price,
    /// The price before slippage (bar open, stop, target or last close).
    pub reference_price: Price,
    /// Per-unit slippage included in `price` (always against you).
    pub slippage: Price,
    /// Why this price.
    pub reason: FillReason,
    /// This fill's own share of charges, rounded to paise. The day's total
    /// is worked out on combined turnover and can differ by a few paise.
    pub charges: Price,
}

/// Units held in one option.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Position {
    /// The option.
    pub instrument: Instrument,
    /// Units held now.
    pub quantity: u32,
    /// Total amount paid for the units held now.
    pub cost: Price,
    /// Profit or loss already locked in by sells (before charges).
    pub realised_pnl: Price,
}

impl Position {
    /// Average price paid per unit held, rounded down to whole paise.
    pub fn average_price(&self) -> Price {
        if self.quantity == 0 {
            return Price::ZERO;
        }
        Price::from_paise(self.cost.paise().div_euclid(i64::from(self.quantity)))
    }
}

#[derive(Clone, Debug)]
struct Exit {
    entry: OrderId,
    instrument: InstrumentId,
    quantity: u32,
    stop: Option<Price>,
    target: Option<Price>,
}

pub(crate) struct Book {
    pub(crate) config: ReplayConfig,
    tick: Price,
    interval: u32,
    pub(crate) cash: Price,
    pub(crate) orders: Vec<Order>,
    order_ids: Vec<InstrumentId>,
    pub(crate) positions: BTreeMap<InstrumentId, Position>,
    exits: Vec<Exit>,
    pub(crate) fills: Vec<Fill>,
    pub(crate) session_over: bool,
    pub(crate) meter: ChargeMeter,
}

impl Book {
    pub(crate) fn new(config: ReplayConfig, date: Date, tick: Price, interval: u32) -> Book {
        Book {
            cash: config.starting_cash,
            config: ReplayConfig {
                max_wait_bars: config.max_wait_bars.max(1),
                ..config
            },
            tick,
            interval,
            orders: Vec::new(),
            order_ids: Vec::new(),
            positions: BTreeMap::new(),
            exits: Vec::new(),
            fills: Vec::new(),
            session_over: false,
            meter: ChargeMeter::new(config.charges, date),
        }
    }

    /// Charges built up today and not yet taken from cash.
    pub(crate) fn accrued_charges(&self) -> Price {
        if self.session_over {
            Price::ZERO
        } else {
            self.meter.total().total()
        }
    }

    /// The day's charges, rounded as on a contract note.
    pub(crate) fn charges(&self) -> Charges {
        self.meter.total()
    }

    fn slippage(&self) -> Price {
        self.tick.times(self.config.slippage_ticks)
    }

    fn held(&self, id: InstrumentId) -> u32 {
        self.positions.get(&id).map_or(0, |p| p.quantity)
    }

    fn pending_sells(&self, id: InstrumentId) -> u32 {
        self.orders
            .iter()
            .zip(&self.order_ids)
            .filter(|(o, i)| **i == id && o.side == Side::Sell && o.status == OrderStatus::Pending)
            .map(|(o, _)| o.quantity)
            .sum()
    }

    /// Validates and records an order. `id` is the instrument's id if it has
    /// at least one closed bar.
    pub(crate) fn submit(
        &mut self,
        req: OrderRequest,
        now: Timestamp,
        id: Option<InstrumentId>,
    ) -> Result<OrderId, OrderError> {
        if self.session_over {
            return Err(OrderError::SessionOver);
        }
        if req.quantity == 0 {
            return Err(OrderError::ZeroQuantity);
        }
        if !req.instrument.is_option() {
            return Err(OrderError::NotTradable);
        }
        let id = id.ok_or(OrderError::NoMarketData)?;
        match req.side {
            Side::Sell => {
                if req.stop_loss.is_some() || req.target.is_some() {
                    return Err(OrderError::ExitOnSell);
                }
                let available = self.held(id).saturating_sub(self.pending_sells(id));
                if req.quantity > available {
                    return Err(OrderError::InsufficientPosition { available });
                }
            }
            Side::Buy => {
                let stop_ok = match req.stop_loss {
                    Some(ExitLevel::Percent(p)) => (1..=99).contains(&p),
                    Some(ExitLevel::Price(p)) => p.paise() > 0,
                    None => true,
                };
                let target_ok = match req.target {
                    Some(ExitLevel::Percent(p)) => p >= 1,
                    Some(ExitLevel::Price(p)) => p.paise() > 0,
                    None => true,
                };
                if !stop_ok || !target_ok {
                    return Err(OrderError::InvalidExitLevel);
                }
            }
        }
        let order_id = OrderId(self.orders.len() as u64 + 1);
        self.orders.push(Order {
            id: order_id,
            submitted_at: now,
            instrument: req.instrument,
            side: req.side,
            quantity: req.quantity,
            stop_loss: req.stop_loss,
            target: req.target,
            status: OrderStatus::Pending,
        });
        self.order_ids.push(id);
        Ok(order_id)
    }

    /// Fills pending orders and checks stop-loss/target exits against a bar
    /// that has just closed.
    pub(crate) fn on_bar_closed(&mut self, bar: &Bar, instrument: &Instrument) {
        let id = bar.instrument;
        for i in 0..self.orders.len() {
            if self.order_ids[i] == id && self.orders[i].status == OrderStatus::Pending {
                self.fill_order(i, bar.open, bar.start, FillReason::NextBarOpen, instrument);
            }
        }
        self.check_exits(bar, instrument);
    }

    /// Cancels orders that have waited too long for their option to trade.
    pub(crate) fn expire(&mut self, now: Timestamp) {
        let limit = self.config.max_wait_bars * self.interval;
        let waited_bars = self.config.max_wait_bars;
        for o in &mut self.orders {
            if o.status == OrderStatus::Pending && o.submitted_at.plus_secs(limit) <= now {
                o.status = OrderStatus::Cancelled(CancelReason::NoTrade { waited_bars });
            }
        }
    }

    /// End of session: fill what can be filled at the last price; lapse exits.
    pub(crate) fn close_session<'b>(
        &mut self,
        now: Timestamp,
        latest: impl Fn(InstrumentId) -> Option<&'b Bar>,
        instrument: impl Fn(InstrumentId) -> &'b Instrument,
    ) {
        let recent_window = self.config.max_wait_bars * self.interval;
        for i in 0..self.orders.len() {
            if self.orders[i].status != OrderStatus::Pending {
                continue;
            }
            let id = self.order_ids[i];
            match latest(id) {
                Some(bar) if bar.start.plus_secs(recent_window) >= now => {
                    self.fill_order(i, bar.close, now, FillReason::SessionEnd, instrument(id));
                }
                _ => {
                    self.orders[i].status =
                        OrderStatus::Cancelled(CancelReason::SessionEndedWithoutPrice);
                }
            }
        }
        self.exits.clear();
        self.cash -= self.meter.total().total();
        self.session_over = true;
    }

    /// Cash plus every open position valued at its latest close, minus
    /// charges built up so far.
    pub(crate) fn equity<'b>(&self, latest: impl Fn(InstrumentId) -> Option<&'b Bar>) -> Price {
        self.cash - self.accrued_charges()
            + self
                .positions
                .iter()
                .filter(|(_, p)| p.quantity > 0)
                .map(|(id, p)| latest(*id).map_or(p.cost, |b| b.close.times(p.quantity)))
                .sum()
    }

    fn fill_order(
        &mut self,
        i: usize,
        reference: Price,
        time: Timestamp,
        reason: FillReason,
        instrument: &Instrument,
    ) {
        let id = self.order_ids[i];
        let (order_id, side, quantity) = {
            let o = &self.orders[i];
            (o.id, o.side, o.quantity)
        };
        match side {
            Side::Buy => {
                let slip = self.slippage();
                let price = reference + slip;
                let cost = price.times(quantity);
                let available = self.cash - self.accrued_charges();
                if cost > available {
                    self.orders[i].status =
                        OrderStatus::Cancelled(CancelReason::InsufficientCash {
                            needed: cost,
                            available,
                        });
                    return;
                }
                self.cash -= cost;
                let charges = self.meter.record(Side::Buy, cost);
                let pos = self.positions.entry(id).or_insert_with(|| Position {
                    instrument: instrument.clone(),
                    quantity: 0,
                    cost: Price::ZERO,
                    realised_pnl: Price::ZERO,
                });
                pos.quantity += quantity;
                pos.cost += cost;
                self.orders[i].status = OrderStatus::Filled;
                self.fills.push(Fill {
                    order: order_id,
                    time,
                    instrument: instrument.clone(),
                    side,
                    quantity,
                    price,
                    reference_price: reference,
                    slippage: slip,
                    reason,
                    charges,
                });
                let stop = self.orders[i].stop_loss.map(|l| match l {
                    ExitLevel::Percent(p) => price.percent_floor(100 - p).round_down_to(self.tick),
                    ExitLevel::Price(p) => p.round_down_to(self.tick),
                });
                let target = self.orders[i].target.map(|l| match l {
                    ExitLevel::Percent(p) => price.percent_ceil(100 + p).round_up_to(self.tick),
                    ExitLevel::Price(p) => p.round_up_to(self.tick),
                });
                if stop.is_some() || target.is_some() {
                    self.exits.push(Exit {
                        entry: order_id,
                        instrument: id,
                        quantity,
                        stop,
                        target,
                    });
                }
            }
            Side::Sell => {
                if self.held(id) < quantity {
                    self.orders[i].status = OrderStatus::Cancelled(CancelReason::PositionClosed);
                    return;
                }
                self.orders[i].status = OrderStatus::Filled;
                let slip = self.slippage();
                self.sell(
                    id, quantity, reference, slip, time, reason, order_id, instrument,
                );
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn sell(
        &mut self,
        id: InstrumentId,
        quantity: u32,
        reference: Price,
        slip: Price,
        time: Timestamp,
        reason: FillReason,
        order: OrderId,
        instrument: &Instrument,
    ) {
        let price = (reference - slip).max(self.tick);
        let pos = self
            .positions
            .get_mut(&id)
            .expect("selling a held position");
        let proceeds = price.times(quantity);
        let cost_out =
            Price::from_paise(pos.cost.paise() * i64::from(quantity) / i64::from(pos.quantity));
        pos.realised_pnl += proceeds - cost_out;
        pos.cost -= cost_out;
        pos.quantity -= quantity;
        let remaining = pos.quantity;
        self.cash += proceeds;
        let charges = self.meter.record(Side::Sell, proceeds);
        self.fills.push(Fill {
            order,
            time,
            instrument: instrument.clone(),
            side: Side::Sell,
            quantity,
            price,
            reference_price: reference,
            slippage: reference - price,
            reason,
            charges,
        });
        // Exits can never protect more units than are held: trim the newest first.
        let mut covered: u32 = self
            .exits
            .iter()
            .filter(|e| e.instrument == id)
            .map(|e| e.quantity)
            .sum();
        for e in self.exits.iter_mut().rev().filter(|e| e.instrument == id) {
            if covered <= remaining {
                break;
            }
            let cut = (covered - remaining).min(e.quantity);
            e.quantity -= cut;
            covered -= cut;
        }
        self.exits.retain(|e| e.quantity > 0);
    }

    fn check_exits(&mut self, bar: &Bar, instrument: &Instrument) {
        let id = bar.instrument;
        let mut k = 0;
        while k < self.exits.len() {
            if self.exits[k].instrument != id {
                k += 1;
                continue;
            }
            let e = self.exits[k].clone();
            let hit = if e.stop.is_some_and(|s| bar.open <= s) {
                Some((bar.open, FillReason::StopLossGap))
            } else if e.target.is_some_and(|t| bar.open >= t) {
                Some((bar.open, FillReason::TargetGap))
            } else {
                let stop_hit = e.stop.filter(|s| bar.low <= *s);
                let target_hit = e.target.filter(|t| bar.high >= *t);
                match (stop_hit, target_hit) {
                    (Some(s), Some(_)) => Some((s, FillReason::StopLossFirst)),
                    (Some(s), None) => Some((s, FillReason::StopLoss)),
                    (None, Some(t)) => Some((t, FillReason::Target)),
                    (None, None) => None,
                }
            };
            let Some((reference, reason)) = hit else {
                k += 1;
                continue;
            };
            let slip = match reason {
                FillReason::Target | FillReason::TargetGap => Price::ZERO,
                _ => self.slippage(),
            };
            let quantity = e.quantity.min(self.held(id));
            self.exits.remove(k);
            if quantity > 0 {
                self.sell(
                    id, quantity, reference, slip, bar.start, reason, e.entry, instrument,
                );
            }
            // `sell` may have trimmed or removed other exits, shifting indices.
            // Rescan this bar from the start: exits that did not fire will not
            // fire on a second look, and fired ones are gone, so this ends.
            k = 0;
        }
    }
}
