//! Deterministic historical replay engine for Indian index options.
//!
//! Give it past market data, a strategy written in Rust and it replays the
//! session minute by minute. The strategy only ever sees bars that have
//! already closed.
//!
//! **Status: pre-alpha, Phase 4.** Data loading, validation, replay, the
//! strategy interface, fills (with stop-loss and target), positions, cash,
//! charges (brokerage, STT, exchange fee, SEBI fee, stamp duty, GST, by date)
//! and P&L work, for one day or for many days with locked test days, attempt
//! counting and a luck check. See [`book`] for every fill rule, [`charges`]
//! for the rates and [`study`] for many-day runs. The charge rates have not
//! yet been checked against a real contract note.
//!
//! # Example
//!
//! ```
//! use fno_replay::{
//!     Context, Date, Instrument, OptionKind, OrderRequest, Price, Replay, SessionConfig,
//!     SessionLoader, Strategy,
//! };
//!
//! let csv = "\
//! timestamp,underlying,expiry,strike,option_type,open,high,low,close
//! 2025-11-24 09:15,NIFTY,,,,25990,25999,25985,25996
//! 2025-11-24 09:16,NIFTY,,,,25996,26010,25994,26004
//! 2025-11-24 09:15,NIFTY,2025-11-25,26000,CE,117,120,116,119
//! 2025-11-24 09:16,NIFTY,2025-11-25,26000,CE,119,123,118,122
//! ";
//! let data = SessionLoader::new(SessionConfig::default())
//!     .csv_reader("inline.csv", csv.as_bytes())
//!     .load()?;
//!
//! struct Breakout {
//!     nifty: Instrument,
//!     call: Instrument,
//! }
//!
//! impl Strategy for Breakout {
//!     fn on_bar(&mut self, ctx: &mut Context<'_>) {
//!         if ctx.crossed_above(&self.nifty, Price::from_rupees(26_000)) && ctx.orders().is_empty() {
//!             ctx.submit(OrderRequest::buy(self.call.clone(), 75)).unwrap();
//!         }
//!     }
//! }
//!
//! let expiry = Date::from_ymd(2025, 11, 25).unwrap();
//! let mut strategy = Breakout {
//!     nifty: Instrument::index("NIFTY"),
//!     call: Instrument::option("NIFTY", expiry, Price::from_rupees(26_000), OptionKind::Call),
//! };
//! let result = Replay::new(data).run(&mut strategy);
//!
//! // The 09:16 bar closes at 09:17, so that is when the strategy sees the cross.
//! assert_eq!(result.orders.len(), 1);
//! assert_eq!(result.orders[0].submitted_at.to_string(), "2025-11-24 09:17:00");
//! // It would fill at the open of the option's next bar, but this data has no
//! // later bar, so it is cancelled rather than filled at an old price.
//! assert!(result.fills.is_empty());
//! # Ok::<(), fno_replay::LoadError>(())
//! ```
//!
//! # Guarantees
//!
//! * **No look-ahead.** [`Context`] exposes only closed bars. The test suite
//!   replaces every bar after a cut-off with random data and checks that
//!   nothing the strategy saw or did before the cut-off changes.
//! * **Deterministic.** Prices are integer paise, ordering is fixed, and no
//!   hash-map iteration, threads or system clock are involved. The same input
//!   gives the same [`ReplayResult::fingerprint`] on every machine, whatever
//!   the row order of the CSV files.

#![warn(missing_docs)]

mod bar;
pub mod book;
pub mod charges;
mod data;
mod fingerprint;
mod instrument;
mod price;
mod replay;
mod report;
mod strategy;
pub mod study;
mod time;

pub use bar::{Bar, SessionConfig};
pub use book::{Fill, FillReason, Position, ReplayConfig};
pub use charges::{ChargeModel, ChargeRates, Charges};
pub use data::{Issue, IssueKind, LoadError, SessionData, SessionLoader, Severity};
pub use fingerprint::Fingerprint;
pub use instrument::{Instrument, InstrumentId, OptionKind};
pub use price::{ParsePriceError, Price};
pub use replay::{Context, PositionReport, Replay, ReplayResult, StepInfo, Summary};
pub use strategy::{
    CancelReason, ExitLevel, Order, OrderError, OrderId, OrderRequest, OrderStatus, Side, Strategy,
};
pub use study::{
    Attempts, DayResult, Holdout, LuckCheck, Period, PeriodSummary, Study, StudyError, StudyReport,
    TestDays, Verdict,
};
pub use time::{Date, TimeOfDay, Timestamp};
