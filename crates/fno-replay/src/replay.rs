//! The replay clock and the strategy's view of the market.

use crate::bar::Bar;
use crate::book::{Book, Fill, Position, ReplayConfig};
use crate::charges::{ChargeRates, Charges};
use crate::data::{Issue, SessionData};
use crate::instrument::{Instrument, InstrumentId};
use crate::price::Price;
use crate::strategy::{Order, OrderError, OrderId, OrderRequest, Strategy};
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
/// Each [`step`](Replay::step) moves the clock forward one bar interval, then:
///
/// 1. makes the bars that just closed visible;
/// 2. fills waiting orders and checks stop-loss/target exits against those
///    bars (see [`crate::book`] for the fill rules), and cancels orders that
///    waited too long;
/// 3. records the account value;
/// 4. calls the strategy's `on_bar`.
///
/// The library never sleeps; to replay at watching speed, call `step` on
/// your own timer. To run as fast as possible, call [`run`](Replay::run).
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
    book: Book,
    curve: Vec<(Timestamp, Price)>,
}

impl Replay {
    /// Prepares a replay with the default [`ReplayConfig`] (₹1,00,000 cash,
    /// no slippage).
    pub fn new(data: SessionData) -> Replay {
        Replay::with_config(data, ReplayConfig::default())
    }

    /// Prepares a replay with your own account settings.
    pub fn with_config(data: SessionData, config: ReplayConfig) -> Replay {
        let now = Timestamp::new(data.date, data.config.market_open);
        let end = Timestamp::new(data.date, data.config.market_close);
        let book = Book::new(
            config,
            data.date,
            data.config.option_tick,
            data.config.bar_interval_secs,
        );
        Replay {
            visible: vec![0; data.instruments.len()],
            closed: Vec::new(),
            now,
            end,
            step: 0,
            state: State::NotStarted,
            curve: vec![(now, book.cash)],
            book,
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
        &self.book.orders
    }

    /// Fills so far.
    pub fn fills(&self) -> &[Fill] {
        &self.book.fills
    }

    fn context(&mut self) -> Context<'_> {
        Context {
            now: self.now,
            step: self.step,
            data: &self.data,
            visible: &self.visible,
            closed: &self.closed,
            book: &mut self.book,
        }
    }

    fn record_equity(&mut self) {
        let (data, visible) = (&self.data, &self.visible);
        let latest = |id: InstrumentId| -> Option<&Bar> {
            let n = visible[id.idx()];
            n.checked_sub(1).map(|i| &data.bars[id.idx()][i])
        };
        let equity = self.book.equity(latest);
        self.curve.push((self.now, equity));
    }

    /// Advances the clock by one bar interval and calls the strategy.
    ///
    /// The first call also runs `on_session_start`; the call that reaches
    /// market close also runs `on_session_end` and settles the day. Returns
    /// `None` once finished.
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

        // Fills happen against bars that have closed, in instrument order.
        for &id in &self.closed {
            let bar = &self.data.bars[id.idx()][self.visible[id.idx()] - 1];
            let instrument = &self.data.instruments[id.idx()];
            self.book.on_bar_closed(bar, instrument);
        }
        self.book.expire(self.now);
        self.record_equity();

        let info = StepInfo {
            step: self.step,
            now: self.now,
            bars_closed: self.closed.len(),
        };
        strategy.on_bar(&mut self.context());

        if self.now >= self.end {
            self.closed.clear();
            strategy.on_session_end(&mut self.context());
            let (data, visible) = (&self.data, &self.visible);
            self.book.close_session(
                self.now,
                |id| {
                    let n = visible[id.idx()];
                    n.checked_sub(1).map(|i| &data.bars[id.idx()][i])
                },
                |id| &data.instruments[id.idx()],
            );
            self.curve.pop();
            self.record_equity();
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
        let (data, visible) = (&self.data, &self.visible);
        let latest = |id: InstrumentId| -> Option<&Bar> {
            let n = visible[id.idx()];
            n.checked_sub(1).map(|i| &data.bars[id.idx()][i])
        };
        let positions: Vec<PositionReport> = self
            .book
            .positions
            .iter()
            .map(|(id, p)| {
                let mark = latest(*id).map_or(p.average_price(), |b| b.close);
                PositionReport {
                    instrument: p.instrument.clone(),
                    quantity: p.quantity,
                    average_price: p.average_price(),
                    cost: p.cost,
                    mark_price: mark,
                    unrealised_pnl: mark.times(p.quantity) - p.cost,
                    realised_pnl: p.realised_pnl,
                }
            })
            .collect();

        let starting_cash = self.book.config.starting_cash;
        let realised_pnl: Price = positions.iter().map(|p| p.realised_pnl).sum();
        let unrealised_pnl: Price = positions.iter().map(|p| p.unrealised_pnl).sum();
        // If the replay stopped early, today's charges are not yet taken from
        // cash; take them now so the numbers are comparable.
        let ending_cash = self.book.cash - self.book.accrued_charges();
        let charges = self.book.charges();
        let gross_pnl = realised_pnl + unrealised_pnl;
        let ending_equity = ending_cash
            + positions
                .iter()
                .map(|p| p.mark_price.times(p.quantity))
                .sum();

        let mut peak = starting_cash;
        let mut max_drawdown = Price::ZERO;
        let mut max_drawdown_at = None;
        for &(t, e) in &self.curve {
            peak = peak.max(e);
            if peak - e > max_drawdown {
                max_drawdown = peak - e;
                max_drawdown_at = Some(t);
            }
        }

        let summary = Summary {
            starting_cash,
            ending_cash,
            realised_pnl,
            unrealised_pnl,
            gross_pnl,
            charges,
            net_pnl: gross_pnl - charges.total(),
            ending_equity,
            max_drawdown,
            max_drawdown_at,
            orders: self.book.orders.len(),
            fills: self.book.fills.len(),
            charges_included: self.book.meter.rates().is_some(),
        };

        ReplayResult {
            session_date: self.data.date,
            steps: self.step,
            completed: self.state == State::Finished,
            config: self.book.config,
            charge_rates: self.book.meter.rates(),
            brokerage_per_order: self.book.meter.brokerage_per_order(),
            orders: self.book.orders,
            fills: self.book.fills,
            positions,
            summary,
            equity_curve: self.curve,
            warnings: self.data.warnings,
        }
    }
}

/// A position at the end of the replay, valued at the last close.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PositionReport {
    /// The option.
    pub instrument: Instrument,
    /// Units still held (0 if closed during the day).
    pub quantity: u32,
    /// Average price paid per unit still held.
    pub average_price: Price,
    /// Total paid for the units still held.
    pub cost: Price,
    /// Last close of the day, used to value what is still held.
    pub mark_price: Price,
    /// Value of units still held at `mark_price`, minus `cost`.
    pub unrealised_pnl: Price,
    /// Profit or loss locked in by sells.
    pub realised_pnl: Price,
}

/// Headline numbers for a replay.
///
/// `realised_pnl`, `unrealised_pnl` and `gross_pnl` are before charges;
/// `net_pnl` and `ending_equity` are after them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Summary {
    /// Cash at the start.
    pub starting_cash: Price,
    /// Cash at the end, after charges.
    pub ending_cash: Price,
    /// Profit or loss from completed sells, before charges.
    pub realised_pnl: Price,
    /// Profit or loss on positions still open, at the last close, before charges.
    pub unrealised_pnl: Price,
    /// `realised_pnl + unrealised_pnl`: before charges.
    pub gross_pnl: Price,
    /// The day's charges, rounded as on a contract note.
    pub charges: Charges,
    /// `gross_pnl - charges`: what you would have kept. Open positions carry
    /// no exit charges, so this is slightly better than closing them would be.
    pub net_pnl: Price,
    /// Cash plus open positions at the last close, after charges.
    pub ending_equity: Price,
    /// Largest fall in account value from a previous high, minute by minute.
    pub max_drawdown: Price,
    /// When that largest fall reached its low.
    pub max_drawdown_at: Option<Timestamp>,
    /// Orders accepted.
    pub orders: usize,
    /// Fills executed.
    pub fills: usize,
    /// `false` if no charges were applied: [`crate::ChargeModel::None`], or a
    /// session date with no rate table (before 2023-04-01).
    pub charges_included: bool,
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
    /// Account settings used.
    pub config: ReplayConfig,
    /// The charge rates applied, if any.
    pub charge_rates: Option<ChargeRates>,
    /// Brokerage per executed order, if charges were applied.
    pub brokerage_per_order: Option<Price>,
    /// Orders the strategy submitted, with their final status.
    pub orders: Vec<Order>,
    /// Every fill, in the order it happened.
    pub fills: Vec<Fill>,
    /// Every option traded, valued at the last close.
    pub positions: Vec<PositionReport>,
    /// Headline numbers.
    pub summary: Summary,
    /// Account value (after charges so far) at the open and after each step.
    pub equity_curve: Vec<(Timestamp, Price)>,
    /// Data warnings from loading.
    pub warnings: Vec<Issue>,
}

/// A strategy's view of the market and its account at the current clock.
///
/// Everything reachable from here is in the past: only bars whose interval
/// has fully closed are visible, and fills appear once their bar has closed.
pub struct Context<'a> {
    now: Timestamp,
    step: u32,
    data: &'a SessionData,
    visible: &'a [usize],
    closed: &'a [InstrumentId],
    book: &'a mut Book,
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

    /// Submits an order. Market orders fill at the open of the option's next
    /// bar; see [`crate::book`] for every fill rule.
    pub fn submit(&mut self, request: OrderRequest) -> Result<OrderId, OrderError> {
        let id = self
            .data
            .id_of(&request.instrument)
            .filter(|id| self.visible[id.idx()] > 0);
        self.book.submit(request, self.now, id)
    }

    /// Orders accepted so far in this replay, with their current status.
    pub fn orders(&self) -> &[Order] {
        &self.book.orders
    }

    /// Fills so far, oldest first.
    pub fn fills(&self) -> &[Fill] {
        &self.book.fills
    }

    /// Cash you can spend now: cash minus today's charges so far.
    pub fn cash(&self) -> Price {
        self.book.cash - self.book.accrued_charges()
    }

    /// Today's charges so far, rounded as on a contract note.
    pub fn charges(&self) -> Charges {
        self.book.charges()
    }

    /// Your position in an option, if you hold at least one unit.
    pub fn position(&self, instrument: &Instrument) -> Option<&Position> {
        let id = self.data.id_of(instrument)?;
        self.book.positions.get(&id).filter(|p| p.quantity > 0)
    }

    /// Every option you currently hold.
    pub fn positions(&self) -> impl Iterator<Item = &Position> + '_ {
        self.book.positions.values().filter(|p| p.quantity > 0)
    }

    /// Cash plus open positions valued at their latest close, after charges so far.
    pub fn equity(&self) -> Price {
        let (data, visible) = (self.data, self.visible);
        self.book.equity(|id| {
            let n = visible[id.idx()];
            n.checked_sub(1).map(|i| &data.bars[id.idx()][i])
        })
    }
}
