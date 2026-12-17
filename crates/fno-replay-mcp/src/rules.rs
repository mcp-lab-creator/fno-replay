//! The fixed menu of built-in rules an AI assistant can fill in.
//!
//! A connector cannot run new Rust code, so instead of a strategy language
//! the server offers a few common intraday rules with settings. Each rule
//! buys NIFTY options (never sells them short), at most a set number of
//! times a day, and sells everything by the close.

use std::fmt;

use fno_replay::{
    ChargeModel, Context, Date, Instrument, OptionKind, OrderRequest, OrderStatus, Price,
    ReplayConfig, Side, Strategy, TimeOfDay,
};
use schemars::JsonSchema;
use serde::Deserialize;

/// A trading rule built from the server's fixed menu.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    /// When to buy.
    pub entry: Entry,
    /// Which option to buy. Default: the strike nearest to NIFTY, nearest
    /// expiry, call or put chosen by the entry.
    #[serde(default)]
    pub option: OptionChoice,
    /// Units to buy each time, per option. For NIFTY use a multiple of the
    /// lot size for the period (for example 75).
    pub quantity: u32,
    /// Sell automatically if the option falls this many percent below the
    /// price paid (1 to 99).
    #[serde(default)]
    pub stop_loss_pct: Option<u32>,
    /// Sell automatically if the option rises this many percent above the
    /// price paid (at least 1).
    #[serde(default)]
    pub target_pct: Option<u32>,
    /// "HH:MM" (Indian time). At this minute sell everything still held and
    /// stop buying. Default: hold until the close at 15:30.
    #[serde(default)]
    pub exit_time: Option<String>,
    /// Most entries in one day, counting re-entries after an exit. Default 1.
    #[serde(default)]
    pub max_trades: Option<u32>,
}

/// When to buy.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Entry {
    /// Buy when a closed one-minute NIFTY bar crosses a level.
    LevelCross {
        /// The NIFTY level, in whole rupees (for example 26000).
        level: i64,
        /// "above": NIFTY closes above the level after being at or below it
        /// (default option: call). "below": the opposite (default: put).
        direction: Direction,
    },
    /// Watch the first minutes of the day, then buy when NIFTY breaks out of
    /// that range: above its high buys a call, below its low buys a put.
    OpeningRange {
        /// Minutes from 09:15 that make up the range. Default 15.
        #[serde(default = "default_minutes")]
        minutes: u32,
        /// "up" (calls only), "down" (puts only) or "both".
        breakout: Breakout,
    },
    /// Buy once, at a fixed time.
    Time {
        /// "HH:MM" (Indian time), from 09:16 to 15:29. Choose the option
        /// kind ("call", "put" or "both") in `option.kind`.
        at: String,
    },
}

fn default_minutes() -> u32 {
    15
}

/// Direction of a level cross.
#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    /// NIFTY closes above the level.
    Above,
    /// NIFTY closes below the level.
    Below,
}

/// Which side of the opening range to trade.
#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Breakout {
    /// Above the range high: buy a call.
    Up,
    /// Below the range low: buy a put.
    Down,
    /// Either.
    Both,
}

/// Which option to buy.
#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OptionChoice {
    /// "auto" (default: chosen by the entry), "call", "put", or "both" (buy
    /// a call and a put together).
    #[serde(default)]
    pub kind: Kind,
    /// A fixed strike in whole rupees (for example 26000). Default: the
    /// strike nearest to NIFTY's last price when the order is placed.
    #[serde(default)]
    pub strike: Option<i64>,
    /// Move this many strikes out of the money from the chosen strike:
    /// higher for calls, lower for puts. Default 0.
    #[serde(default)]
    pub otm_steps: u32,
    /// Expiry date "YYYY-MM-DD". Default: the nearest expiry in the data on
    /// or after the trading day.
    #[serde(default)]
    pub expiry: Option<String>,
}

/// Call, put, both, or decided by the entry.
#[derive(Clone, Copy, Debug, Default, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Level cross above and breakouts up buy calls; level cross below and
    /// breakouts down buy puts. Not allowed with a time entry.
    #[default]
    Auto,
    /// Call options.
    Call,
    /// Put options.
    Put,
    /// A call and a put together.
    Both,
}

/// Account and cost settings. Every field is optional.
#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    /// Starting cash in whole rupees. Default 100000.
    #[serde(default)]
    pub starting_cash: Option<i64>,
    /// Brokerage per executed order, in whole rupees. Default 20.
    #[serde(default)]
    pub brokerage_per_order: Option<i64>,
    /// Ticks (0.05 each) of slippage against every fill. Default 0.
    #[serde(default)]
    pub slippage_ticks: Option<u32>,
    /// Include brokerage, taxes and fees. Default true.
    #[serde(default)]
    pub charges: Option<bool>,
}

impl Settings {
    /// The engine configuration these settings describe.
    pub fn config(&self) -> Result<ReplayConfig, String> {
        let mut config = ReplayConfig::default();
        if let Some(cash) = self.starting_cash {
            if cash <= 0 {
                return Err("starting_cash must be more than 0".into());
            }
            config.starting_cash = rupees(cash, "starting_cash")?;
        }
        config.slippage_ticks = self.slippage_ticks.unwrap_or(0);
        let brokerage = match self.brokerage_per_order {
            Some(b) if b < 0 => return Err("brokerage_per_order cannot be negative".into()),
            Some(b) => rupees(b, "brokerage_per_order")?,
            None => Price::from_rupees(20),
        };
        config.charges = if self.charges.unwrap_or(true) {
            ChargeModel::NseIndexOptions {
                brokerage_per_order: brokerage,
            }
        } else {
            ChargeModel::None
        };
        Ok(config)
    }
}

/// A price as whole rupees when it has no paise (26000), else with paise.
pub(crate) fn whole(p: Price) -> String {
    if p.paise() % 100 == 0 {
        (p.paise() / 100).to_string()
    } else {
        p.to_string()
    }
}

fn rupees(value: i64, what: &str) -> Result<Price, String> {
    value
        .checked_mul(100)
        .map(Price::from_paise)
        .ok_or_else(|| format!("{what} is too large"))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EntryPlan {
    Level { level: Price, above: bool },
    Opening { minutes: u32, up: bool, down: bool },
    Time(TimeOfDay),
}

/// A checked [`Rule`], ready to run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    entry: EntryPlan,
    kind: Kind,
    strike: Option<Price>,
    otm_steps: u32,
    expiry: Option<Date>,
    quantity: u32,
    stop_loss_pct: Option<u32>,
    target_pct: Option<u32>,
    exit_time: Option<TimeOfDay>,
    max_trades: u32,
}

const FIRST_DECISION: TimeOfDay = TimeOfDay::hms(9, 16, 0);
const CLOSE: TimeOfDay = TimeOfDay::hms(15, 30, 0);

fn parse_time(s: &str, what: &str) -> Result<TimeOfDay, String> {
    let t = TimeOfDay::parse(s.trim())
        .ok_or_else(|| format!("{what} must be a time like \"10:30\", not {s:?}"))?;
    if t < FIRST_DECISION || t >= CLOSE {
        return Err(format!(
            "{what} must be between 09:16 and 15:29 (the first decision is at 09:16, after the 09:15 minute closes)"
        ));
    }
    Ok(t)
}

impl Rule {
    /// Checks every setting and returns the plan, or a message saying what
    /// to fix.
    pub fn plan(&self) -> Result<Plan, String> {
        if self.quantity == 0 {
            return Err("quantity must be at least 1".into());
        }
        if let Some(p) = self.stop_loss_pct {
            if !(1..=99).contains(&p) {
                return Err("stop_loss_pct must be from 1 to 99".into());
            }
        }
        if self.target_pct == Some(0) {
            return Err("target_pct must be at least 1".into());
        }
        let exit_time = self
            .exit_time
            .as_deref()
            .map(|s| parse_time(s, "exit_time"))
            .transpose()?;
        let max_trades = self.max_trades.unwrap_or(1);
        if max_trades == 0 {
            return Err("max_trades must be at least 1".into());
        }
        let entry = match &self.entry {
            Entry::LevelCross { level, direction } => {
                if *level <= 0 {
                    return Err("level must be a positive NIFTY level, like 26000".into());
                }
                EntryPlan::Level {
                    level: rupees(*level, "level")?,
                    above: *direction == Direction::Above,
                }
            }
            Entry::OpeningRange { minutes, breakout } => {
                if !(1..=180).contains(minutes) {
                    return Err("minutes must be from 1 to 180".into());
                }
                EntryPlan::Opening {
                    minutes: *minutes,
                    up: *breakout != Breakout::Down,
                    down: *breakout != Breakout::Up,
                }
            }
            Entry::Time { at } => {
                if self.option.kind == Kind::Auto {
                    return Err(
                        "a time entry needs option.kind set to \"call\", \"put\" or \"both\""
                            .into(),
                    );
                }
                if max_trades > 1 {
                    return Err("a time entry buys once a day; leave max_trades out".into());
                }
                EntryPlan::Time(parse_time(at, "at")?)
            }
        };
        if let (EntryPlan::Time(at), Some(exit)) = (entry, exit_time) {
            if exit <= at {
                return Err("exit_time must be after the entry time".into());
            }
        }
        if let EntryPlan::Opening { minutes, .. } = entry {
            if exit_time.is_some_and(|t| t.secs() <= FIRST_DECISION.secs() + 60 * (minutes - 1)) {
                return Err("exit_time must be after the opening range has formed".into());
            }
        }
        let strike = match self.option.strike {
            Some(s) if s <= 0 => return Err("strike must be positive, like 26000".into()),
            Some(s) => Some(rupees(s, "strike")?),
            None => None,
        };
        let expiry = match self.option.expiry.as_deref() {
            Some(s) => Some(Date::parse(s).ok_or_else(|| {
                format!("option.expiry must be a date like \"2025-11-25\", not {s:?}")
            })?),
            None => None,
        };
        Ok(Plan {
            entry,
            kind: self.option.kind,
            strike,
            otm_steps: self.option.otm_steps,
            expiry,
            quantity: self.quantity,
            stop_loss_pct: self.stop_loss_pct,
            target_pct: self.target_pct,
            exit_time,
            max_trades,
        })
    }
}

impl fmt::Display for Plan {
    /// The rule in plain English, so the user can check it is what they meant.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let what = |default: &str| -> String {
            match self.kind {
                Kind::Auto => default.to_owned(),
                Kind::Call => "call".to_owned(),
                Kind::Put => "put".to_owned(),
                Kind::Both => "call and put".to_owned(),
            }
        };
        match self.entry {
            EntryPlan::Level { level, above } => write!(
                f,
                "When a one-minute NIFTY bar closes {} {}, buy {}",
                if above { "above" } else { "below" },
                whole(level),
                what(if above { "call" } else { "put" })
            )?,
            EntryPlan::Opening { minutes, up, down } => {
                write!(f, "After the first {minutes} minute(s), ")?;
                match (up, down) {
                    (true, true) => write!(
                        f,
                        "when NIFTY closes above that range's high buy {}; below its low buy {}",
                        what("call"),
                        what("put")
                    )?,
                    (true, false) => write!(
                        f,
                        "when NIFTY closes above that range's high buy {}",
                        what("call")
                    )?,
                    _ => write!(
                        f,
                        "when NIFTY closes below that range's low buy {}",
                        what("put")
                    )?,
                }
            }
            EntryPlan::Time(t) => write!(f, "At {t}, buy {}", what(""))?,
        }
        write!(f, ": {} unit(s), ", self.quantity)?;
        match self.strike {
            Some(s) => write!(f, "strike {}", whole(s))?,
            None => write!(f, "strike nearest to NIFTY")?,
        }
        if self.otm_steps > 0 {
            write!(f, " moved {} strike(s) out of the money", self.otm_steps)?;
        }
        match self.expiry {
            Some(d) => write!(f, ", expiry {d}")?,
            None => write!(f, ", nearest expiry")?,
        }
        write!(f, ". ")?;
        match (self.stop_loss_pct, self.target_pct) {
            (Some(s), Some(t)) => write!(f, "Stop-loss {s}%, target {t}%. ")?,
            (Some(s), None) => write!(f, "Stop-loss {s}%, no target. ")?,
            (None, Some(t)) => write!(f, "No stop-loss, target {t}%. ")?,
            (None, None) => write!(f, "No stop-loss or target. ")?,
        }
        match self.exit_time {
            Some(t) => write!(f, "Sell anything held at {t}. ")?,
            None => write!(f, "Sell anything held at the close. ")?,
        }
        write!(
            f,
            "At most {} entr{} a day.",
            self.max_trades,
            if self.max_trades == 1 { "y" } else { "ies" }
        )
    }
}

/// Runs a [`Plan`] as an engine [`Strategy`].
#[derive(Clone, Debug)]
pub struct RuleStrategy {
    plan: Plan,
    nifty: Instrument,
    range: Option<(Price, Price)>,
    entries: u32,
    stopped: bool,
    /// Things the user should know: refused orders, missing options.
    pub notes: Vec<String>,
}

impl RuleStrategy {
    /// A fresh strategy for one day.
    pub fn new(plan: Plan) -> RuleStrategy {
        RuleStrategy {
            plan,
            nifty: Instrument::index("NIFTY"),
            range: None,
            entries: 0,
            stopped: false,
            notes: Vec::new(),
        }
    }

    fn note(&mut self, ctx: &Context<'_>, text: String) {
        self.notes
            .push(format!("{}  {text}", ctx.now().time_of_day()));
    }

    /// True while an order is waiting or an option is still held.
    fn busy(ctx: &Context<'_>) -> bool {
        ctx.orders()
            .iter()
            .any(|o| o.status == OrderStatus::Pending)
            || ctx.positions().any(|p| p.quantity > 0)
    }

    fn sell_all(ctx: &mut Context<'_>) {
        let held: Vec<(Instrument, u32)> = ctx
            .positions()
            .filter(|p| p.quantity > 0)
            .map(|p| (p.instrument.clone(), p.quantity))
            .collect();
        for (instrument, quantity) in held {
            let pending: u32 = ctx
                .orders()
                .iter()
                .filter(|o| {
                    o.status == OrderStatus::Pending
                        && o.side == Side::Sell
                        && o.instrument == instrument
                })
                .map(|o| o.quantity)
                .sum();
            if quantity > pending {
                let _ = ctx.submit(OrderRequest::sell(instrument, quantity - pending));
            }
        }
    }

    /// Picks the option to buy, or says why there is none.
    fn select(&self, ctx: &Context<'_>, kind: OptionKind) -> Result<Instrument, String> {
        let today = ctx.session_date();
        let mut options: Vec<(Date, Price)> = ctx
            .instruments()
            .filter_map(|i| match i {
                Instrument::Option {
                    underlying,
                    expiry,
                    strike,
                    kind: k,
                } if underlying == "NIFTY" && *k == kind && *expiry >= today => {
                    Some((*expiry, *strike))
                }
                _ => None,
            })
            .collect();
        let name = if kind == OptionKind::Call {
            "call"
        } else {
            "put"
        };
        let expiry = match self.plan.expiry {
            Some(e) => e,
            None => options
                .iter()
                .map(|(e, _)| *e)
                .min()
                .ok_or_else(|| format!("no NIFTY {name} options in the data"))?,
        };
        options.retain(|(e, _)| *e == expiry);
        let mut strikes: Vec<Price> = options.into_iter().map(|(_, s)| s).collect();
        strikes.sort();
        strikes.dedup();
        if strikes.is_empty() {
            return Err(format!(
                "no NIFTY {name} options expiring {expiry} in the data"
            ));
        }
        let base = match self.plan.strike {
            Some(s) => strikes.iter().position(|x| *x == s).ok_or_else(|| {
                format!("no NIFTY {} {name} expiring {expiry} in the data", whole(s))
            })?,
            None => {
                let spot = ctx
                    .latest(&self.nifty)
                    .map(|b| b.close)
                    .ok_or_else(|| "no NIFTY price yet".to_owned())?;
                let mut best = 0;
                for (i, s) in strikes.iter().enumerate() {
                    if (*s - spot).paise().abs() < (strikes[best] - spot).paise().abs() {
                        best = i;
                    }
                }
                best
            }
        };
        let steps = self.plan.otm_steps as usize;
        let index = if kind == OptionKind::Call {
            base.checked_add(steps).filter(|i| *i < strikes.len())
        } else {
            base.checked_sub(steps)
        }
        .ok_or_else(|| {
            format!(
                "not enough {name} strikes expiring {expiry} in the data to move {steps} strike(s) out of the money"
            )
        })?;
        Ok(Instrument::option("NIFTY", expiry, strikes[index], kind))
    }

    fn buy(&mut self, ctx: &mut Context<'_>, default: OptionKind) {
        self.entries += 1;
        let kinds: &[OptionKind] = match self.plan.kind {
            Kind::Auto => {
                if default == OptionKind::Call {
                    &[OptionKind::Call]
                } else {
                    &[OptionKind::Put]
                }
            }
            Kind::Call => &[OptionKind::Call],
            Kind::Put => &[OptionKind::Put],
            Kind::Both => &[OptionKind::Call, OptionKind::Put],
        };
        for &kind in kinds {
            let option = match self.select(ctx, kind) {
                Ok(o) => o,
                Err(why) => {
                    self.note(ctx, format!("could not buy: {why}"));
                    continue;
                }
            };
            let mut order = OrderRequest::buy(option.clone(), self.plan.quantity);
            if let Some(p) = self.plan.stop_loss_pct {
                order = order.stop_loss_pct(p);
            }
            if let Some(p) = self.plan.target_pct {
                order = order.target_pct(p);
            }
            if let Err(why) = ctx.submit(order) {
                self.note(ctx, format!("order to buy {option} refused: {why}"));
            }
        }
    }
}

impl Strategy for RuleStrategy {
    fn on_bar(&mut self, ctx: &mut Context<'_>) {
        let now = ctx.now().time_of_day();
        if let Some(exit) = self.plan.exit_time {
            if now >= exit {
                if !self.stopped {
                    self.stopped = true;
                    Self::sell_all(ctx);
                }
                return;
            }
        }
        if self.stopped || self.entries >= self.plan.max_trades || Self::busy(ctx) {
            return;
        }
        match self.plan.entry {
            EntryPlan::Level { level, above } => {
                let crossed = if above {
                    ctx.crossed_above(&self.nifty, level)
                } else {
                    ctx.crossed_below(&self.nifty, level)
                };
                if crossed {
                    let kind = if above {
                        OptionKind::Call
                    } else {
                        OptionKind::Put
                    };
                    self.buy(ctx, kind);
                }
            }
            EntryPlan::Opening { minutes, up, down } => {
                if ctx.step() < minutes {
                    return;
                }
                if self.range.is_none() {
                    let bars = ctx.history(&self.nifty);
                    let high = bars.iter().map(|b| b.high).max();
                    let low = bars.iter().map(|b| b.low).min();
                    match high.zip(low) {
                        Some(r) => self.range = Some(r),
                        None => {
                            self.stopped = true;
                            self.note(ctx, "no NIFTY prices in the opening range".into());
                        }
                    }
                    return;
                }
                let Some((high, low)) = self.range else {
                    return;
                };
                if up && ctx.crossed_above(&self.nifty, high) {
                    self.buy(ctx, OptionKind::Call);
                } else if down && ctx.crossed_below(&self.nifty, low) {
                    self.buy(ctx, OptionKind::Put);
                }
            }
            EntryPlan::Time(at) => {
                if now >= at {
                    self.buy(ctx, OptionKind::Call);
                }
            }
        }
    }

    fn on_session_end(&mut self, ctx: &mut Context<'_>) {
        Self::sell_all(ctx);
    }
}
