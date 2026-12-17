//! The replay clock and the strategy's view of the market.

use crate::bar::Bar;
use crate::data::{Issue, SessionData};
use crate::fingerprint::{Fingerprint, Fnv};
use crate::instrument::{Instrument, InstrumentId};
use crate::price::Price;
use crate::strategy::{Order, OrderError, OrderId, OrderRequest, Side, Strategy};
use crate::time::{Date, Timestamp};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    NotStarted,
    Running,
    Finished,
}

/// What one call to [`Replay::step`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StepInfo {
    /// Step number, starting at 1.
    pub step: u32,
    /// The clock after this step. Bars that opened at or before
    /// `now - interval` are visible.
    pub now: Timestamp,
    /// How many instruments had a bar close at `now`.
    pub bars_closed: usize,
}

/// Replays one session against a strategy.
///
/// The clock starts at market open and moves forward one bar interval per
/// [`step`](Replay::step). A bar becomes visible when it closes: the 09:15
/// one-minute bar is visible from 09:16:00. The library never sleeps; to
/// replay at watching speed, call `step` on your own timer. To run as fast as
/// possible, call [`run`](Replay::run).
pub struct Replay {
    data: SessionData,
    /// Per instrument: how many of its bars are visible.
    visible: Vec<usize>,
    /// Instruments whose bar closed at `now`, in id order.
    closed: Vec<InstrumentId>,
    now: Timestamp,
    end: Timestamp,
    step: u32,
    state: State,
    orders: Vec<Order>,
}

impl Replay {
    /// Prepares a replay. Nothing runs until [`step`](Replay::step) or [`run`](Replay::run).
    pub fn new(data: SessionData) -> Replay {
        let now = Timestamp::new(data.date, data.config.market_open);
        let end = Timestamp::new(data.date, data.config.market_close);
        Replay {
            visible: vec![0; data.instruments.len()],
            closed: Vec::new(),
            now,
            end,
            step: 0,
            state: State::NotStarted,
            orders: Vec::new(),
            data,
        }
    }

    /// The current clock.
    pub fn now(&self) -> Timestamp {
        self.now
    }

    /// True once the session has ended.
    pub fn is_finished(&self) -> bool {
        self.state == State::Finished
    }

    /// Orders accepted so far.
    pub fn orders(&self) -> &[Order] {
        &self.orders
    }

    fn context(&mut self) -> Context<'_> {
        Context {
            now: self.now,
            step: self.step,
            data: &self.data,
            visible: &self.visible,
            closed: &self.closed,
            orders: &mut self.orders,
        }
    }

    /// Advances the clock by one bar interval and calls the strategy.
    ///
    /// The first call also runs `on_session_start`; the call that reaches
    /// market close also runs `on_session_end`. Returns `None` once finished.
    pub fn step<S: Strategy + ?Sized>(&mut self, strategy: &mut S) -> Option<StepInfo> {
        match self.state {
            State::Finished => return None,
            State::NotStarted => {
                self.state = State::Running;
                strategy.on_session_start(&mut self.context());
            }
            State::Running => {}
        }

        let interval = self.data.config.bar_interval_secs;
        self.step += 1;
        self.now = self.now.plus_secs(interval);
        self.closed.clear();
        for (i, series) in self.data.bars.iter().enumerate() {
            let v = &mut self.visible[i];
            while *v < series.len() && series[*v].start.plus_secs(interval) <= self.now {
                *v += 1;
            }
            if *v > 0 && series[*v - 1].start.plus_secs(interval) == self.now {
                self.closed.push(series[*v - 1].instrument);
            }
        }

        let info = StepInfo {
            step: self.step,
            now: self.now,
            bars_closed: self.closed.len(),
        };
        strategy.on_bar(&mut self.context());

        if self.now >= self.end {
            self.closed.clear();
            strategy.on_session_end(&mut self.context());
            self.state = State::Finished;
        }
        Some(info)
    }

    /// Runs the whole session as fast as possible.
    pub fn run<S: Strategy + ?Sized>(mut self, strategy: &mut S) -> ReplayResult {
        while self.step(strategy).is_some() {}
        self.finish()
    }

    /// Ends the replay and returns what happened so far.
    pub fn finish(self) -> ReplayResult {
        ReplayResult {
            session_date: self.data.date,
            steps: self.step,
            completed: self.state == State::Finished,
            orders: self.orders,
            warnings: self.data.warnings,
        }
    }
}

/// The outcome of a replay.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReplayResult {
    /// The trading date.
    pub session_date: Date,
    /// How many bar intervals were replayed.
    pub steps: u32,
    /// True if the session ran to market close.
    pub completed: bool,
    /// Orders the strategy submitted, in order.
    pub orders: Vec<Order>,
    /// Data warnings from loading.
    pub warnings: Vec<Issue>,
}

impl ReplayResult {
    /// A stable digest of the outcome (date, steps, completion and every order).
    /// Identical inputs give an identical fingerprint on every machine.
    pub fn fingerprint(&self) -> Fingerprint {
        let mut h = Fnv::new();
        h.i64(i64::from(self.session_date.days_since_epoch()));
        h.u64(u64::from(self.steps));
        h.u64(u64::from(self.completed));
        h.u64(self.orders.len() as u64);
        for o in &self.orders {
            h.u64(o.id.0);
            h.i64(o.submitted_at.secs_since_epoch_ist());
            h.str(&o.instrument.to_string());
            h.u64(match o.side {
                Side::Buy => 0,
                Side::Sell => 1,
            });
            h.u64(u64::from(o.quantity));
        }
        h.finish()
    }
}

/// A strategy's view of the market at the current clock.
///
/// Everything reachable from here is in the past: only bars whose interval
/// has fully closed are visible.
pub struct Context<'a> {
    now: Timestamp,
    step: u32,
    data: &'a SessionData,
    visible: &'a [usize],
    closed: &'a [InstrumentId],
    orders: &'a mut Vec<Order>,
}

impl Context<'_> {
    /// The replay clock.
    pub fn now(&self) -> Timestamp {
        self.now
    }

    /// Step number (0 in `on_session_start`).
    pub fn step(&self) -> u32 {
        self.step
    }

    /// The trading date.
    pub fn session_date(&self) -> Date {
        self.data.date
    }

    /// Bar length in seconds.
    pub fn bar_interval_secs(&self) -> u32 {
        self.data.config.bar_interval_secs
    }

    /// Looks up the instrument for a bar's id.
    pub fn instrument(&self, id: InstrumentId) -> &Instrument {
        &self.data.instruments[id.idx()]
    }

    /// Instruments that have at least one closed bar, in id order.
    pub fn instruments(&self) -> impl Iterator<Item = &Instrument> + '_ {
        self.data
            .instruments
            .iter()
            .zip(self.visible)
            .filter(|(_, &v)| v > 0)
            .map(|(i, _)| i)
    }

    /// All closed bars for an instrument, oldest first. Empty if unknown.
    pub fn history(&self, instrument: &Instrument) -> &[Bar] {
        match self.data.id_of(instrument) {
            Some(id) => &self.data.bars[id.idx()][..self.visible[id.idx()]],
            None => &[],
        }
    }

    /// The most recent closed bar. May be stale if the instrument has not
    /// traded recently: check `bar.start`, or use [`Context::bar_this_step`].
    pub fn latest(&self, instrument: &Instrument) -> Option<&Bar> {
        self.history(instrument).last()
    }

    /// The bar that closed at exactly `now`, if this instrument had one.
    pub fn bar_this_step(&self, instrument: &Instrument) -> Option<&Bar> {
        let interval = self.bar_interval_secs();
        self.latest(instrument)
            .filter(|b| b.start.plus_secs(interval) == self.now)
    }

    /// Every bar that closed at `now`, in instrument order.
    pub fn closed_this_step(&self) -> impl Iterator<Item = &Bar> + '_ {
        self.closed
            .iter()
            .map(|id| &self.data.bars[id.idx()][self.visible[id.idx()] - 1])
    }

    /// True if the bar that just closed ended above `level` and the previous
    /// closed bar ended at or below it.
    ///
    /// Fires once per crossing: it is false when the instrument had no bar
    /// close at `now`.
    pub fn crossed_above(&self, instrument: &Instrument, level: Price) -> bool {
        self.last_two(instrument)
            .is_some_and(|(prev, last)| prev.close <= level && last.close > level)
    }

    /// True if the bar that just closed ended below `level` and the previous
    /// closed bar ended at or above it.
    pub fn crossed_below(&self, instrument: &Instrument, level: Price) -> bool {
        self.last_two(instrument)
            .is_some_and(|(prev, last)| prev.close >= level && last.close < level)
    }

    fn last_two(&self, instrument: &Instrument) -> Option<(&Bar, &Bar)> {
        self.bar_this_step(instrument)?;
        match self.history(instrument) {
            [.., prev, last] => Some((prev, last)),
            _ => None,
        }
    }

    /// Submits an order. Phase 1 records it; fills come in Phase 2.
    pub fn submit(&mut self, request: OrderRequest) -> Result<OrderId, OrderError> {
        if request.quantity == 0 {
            return Err(OrderError::ZeroQuantity);
        }
        if !request.instrument.is_option() {
            return Err(OrderError::NotTradable);
        }
        if self.latest(&request.instrument).is_none() {
            return Err(OrderError::NoMarketData);
        }
        let id = OrderId(self.orders.len() as u64 + 1);
        self.orders.push(Order {
            id,
            submitted_at: self.now,
            instrument: request.instrument,
            side: request.side,
            quantity: request.quantity,
        });
        Ok(id)
    }

    /// Orders accepted so far in this replay.
    pub fn orders(&self) -> &[Order] {
        self.orders
    }
}
