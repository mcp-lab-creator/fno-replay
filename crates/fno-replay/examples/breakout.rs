//! Replays one session: buy the NIFTY 26000 call when NIFTY crosses above
//! 26,000, with a 20% stop-loss and 30% target, and sell anything still held
//! at the close.
//!
//! ```text
//! cargo run --example breakout                    # bundled synthetic data
//! cargo run --example breakout -- my-day.csv      # your own data
//! cargo run --example breakout -- --json          # full report as JSON
//! ```
//!
//! Charges (brokerage, STT, exchange fee, SEBI fee, stamp duty, GST) use the
//! published rates for the session date; see `src/charges.rs`.

use std::process::ExitCode;

use fno_replay::{
    Context, Date, Instrument, OptionKind, OrderRequest, Price, Replay, SessionConfig,
    SessionLoader, Side, Strategy,
};

struct Breakout {
    nifty: Instrument,
    call: Instrument,
    level: Price,
    quantity: u32,
    log: bool,
}

impl Strategy for Breakout {
    fn on_bar(&mut self, ctx: &mut Context<'_>) {
        if !ctx.orders().is_empty() || !ctx.crossed_above(&self.nifty, self.level) {
            return;
        }
        let nifty = ctx.latest(&self.nifty).expect("crossed, so a bar exists");
        if self.log {
            println!(
                "{}  NIFTY bar {} closed at {} (above {}): buying {} x {} with 20% stop-loss, 30% target",
                ctx.now().time_of_day(),
                nifty.start.time_of_day(),
                nifty.close,
                self.level,
                self.quantity,
                self.call
            );
        }
        let order = OrderRequest::buy(self.call.clone(), self.quantity)
            .stop_loss_pct(20)
            .target_pct(30);
        if let Err(e) = ctx.submit(order) {
            println!("          order refused: {e}");
        }
    }

    fn on_session_end(&mut self, ctx: &mut Context<'_>) {
        if let Some(q) = ctx.position(&self.call).map(|p| p.quantity) {
            let _ = ctx.submit(OrderRequest::sell(self.call.clone(), q));
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let json = args.iter().any(|a| a == "--json");
    let path = args
        .iter()
        .find(|a| !a.starts_with("--"))
        .cloned()
        .unwrap_or_else(|| {
            format!(
                "{}/examples/data/synthetic-2025-11-24.csv",
                env!("CARGO_MANIFEST_DIR")
            )
        });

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

    if !json {
        println!(
            "Loaded {} bars for {} instrument(s) on {}",
            data.bar_count(),
            data.instruments().len(),
            data.date()
        );
        for w in data.warnings() {
            println!("  {w}");
        }
        println!();
    }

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
        log: !json,
    };
    let result = Replay::new(data).run(&mut strategy);

    if json {
        println!("{}", result.to_json());
        return ExitCode::SUCCESS;
    }

    for f in &result.fills {
        let verb = if f.side == Side::Buy {
            "bought"
        } else {
            "sold"
        };
        println!(
            "{}  {verb} {} x {} at {} ({})",
            f.time.time_of_day(),
            f.quantity,
            f.instrument,
            f.price,
            f.reason
        );
    }
    let s = &result.summary;
    println!();
    println!("Profit/loss before charges: {}", s.gross_pnl);
    if s.charges_included {
        println!("Charges:                    {}", s.charges);
        println!("Profit/loss after charges:  {}", s.net_pnl);
    } else {
        println!("Charges: not included (no rate table for this date)");
    }
    println!("Account: {} -> {}", s.starting_cash, s.ending_equity);
    println!("Largest fall from a high:  {}", s.max_drawdown);
    println!("Fingerprint: {}", result.fingerprint());
    ExitCode::SUCCESS
}
