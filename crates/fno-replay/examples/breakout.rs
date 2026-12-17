//! Replays one session and buys a NIFTY call when NIFTY crosses above 26,000.
//!
//! ```text
//! cargo run --example breakout                 # bundled synthetic data
//! cargo run --example breakout -- my-day.csv   # your own data
//! ```
//!
//! Phase 1 records orders; fills, charges and P&L arrive in later phases.

use std::path::PathBuf;
use std::process::ExitCode;

use fno_replay::{
    Context, Date, Instrument, OptionKind, OrderRequest, Price, Replay, SessionConfig,
    SessionLoader, Strategy,
};

struct Breakout {
    nifty: Instrument,
    call: Instrument,
    level: Price,
    quantity: u32,
}

impl Strategy for Breakout {
    fn on_bar(&mut self, ctx: &mut Context<'_>) {
        if !ctx.orders().is_empty() || !ctx.crossed_above(&self.nifty, self.level) {
            return;
        }
        let nifty = ctx.latest(&self.nifty).expect("crossed, so a bar exists");
        println!(
            "{}  NIFTY bar {} closed at {} (above {}): buying {} x {}",
            ctx.now().time_of_day(),
            nifty.start.time_of_day(),
            nifty.close,
            self.level,
            self.quantity,
            self.call
        );
        match ctx.submit(OrderRequest::buy(self.call.clone(), self.quantity)) {
            Ok(id) => println!("          order #{} recorded", id.0),
            Err(e) => println!("          order refused: {e}"),
        }
    }
}

fn main() -> ExitCode {
    let path = std::env::args_os().nth(1).map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/data/synthetic-2025-11-24.csv"),
        PathBuf::from,
    );

    let data = match SessionLoader::new(SessionConfig::default())
        .csv_file(&path)
        .load()
    {
        Ok(d) => d,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };

    println!(
        "Loaded {} bars for {} instrument(s) on {} from {}",
        data.bar_count(),
        data.instruments().len(),
        data.date(),
        path.display()
    );
    for w in data.warnings() {
        println!("  {w}");
    }
    println!();

    let expiry = Date::from_ymd(2025, 11, 25).expect("valid date");
    let mut strategy = Breakout {
        nifty: Instrument::index("NIFTY"),
        call: Instrument::option(
            "NIFTY",
            expiry,
            Price::from_rupees(26_000),
            OptionKind::Call,
        ),
        level: Price::from_rupees(26_000),
        quantity: 75,
    };
    let result = Replay::new(data).run(&mut strategy);

    println!();
    println!(
        "Replayed {} steps; {} order(s); fingerprint {}",
        result.steps,
        result.orders.len(),
        result.fingerprint()
    );
    ExitCode::SUCCESS
}
