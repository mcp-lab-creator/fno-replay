//! Starting point for a new strategy. Copy this file, rename it, and edit
//! the parts marked EDIT.
//!
//! ```text
//! cp crates/fno-replay/examples/strategy_template.rs crates/fno-replay/examples/my_rule.rs
//! cargo run -q --example my_rule                 # bundled synthetic day
//! cargo run -q --example my_rule -- day.csv      # your own data
//! ```
//!
//! CI compiles this file, so it always matches the current API.

use fno_replay::{
    Context, Date, Instrument, OptionKind, OrderRequest, Price, Replay, SessionConfig,
    SessionLoader, Strategy,
};

// PART 1: Your trading rules.
// EDIT: describe the rule in one line, then change `on_bar` to match.
// Rule: when NIFTY goes above 26,000, buy 75 units of the 26000 call option. Only once.
struct MyStrategy {
    nifty: Instrument,  // what we watch
    option: Instrument, // what we buy
}

impl Strategy for MyStrategy {
    // Runs once every minute, right after that minute ends.
    // Only bars that have already closed are visible here.
    fn on_bar(&mut self, ctx: &mut Context<'_>) {
        let nifty_crossed_26000 = ctx.crossed_above(&self.nifty, Price::from_rupees(26_000));
        let no_orders_yet = ctx.orders().is_empty();

        if nifty_crossed_26000 && no_orders_yet {
            match ctx.submit(OrderRequest::buy(self.option.clone(), 75)) {
                Ok(_) => println!("{}  bought 75 x {}", ctx.now(), self.option),
                Err(problem) => println!("{}  order refused: {problem}", ctx.now()),
            }
        }
    }

    // Optional: runs once at 15:30, after the last minute.
    fn on_session_end(&mut self, ctx: &mut Context<'_>) {
        println!("{}  session ended", ctx.now());
    }
}

fn main() {
    // PART 2: Load one day of market data. Pass a CSV path to use your own file.
    let data_file = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "crates/fno-replay/examples/data/synthetic-2025-11-24.csv".to_owned());
    let data = match SessionLoader::new(SessionConfig::default())
        .csv_file(&data_file)
        .load()
    {
        Ok(data) => data,
        Err(problems) => {
            println!("Could not load {data_file}:\n{problems}");
            return;
        }
    };
    println!(
        "Loaded {} bars for {} instrument(s) on {}",
        data.bar_count(),
        data.instruments().len(),
        data.date()
    );
    for warning in data.warnings() {
        println!("  {warning}");
    }

    // PART 3: Which index to watch and which option to trade.
    // EDIT: the expiry, strike and Call/Put must match an option in your data.
    let expiry = Date::from_ymd(2025, 11, 25).unwrap();
    let mut strategy = MyStrategy {
        nifty: Instrument::index("NIFTY"),
        option: Instrument::option(
            "NIFTY",
            expiry,
            Price::from_rupees(26_000),
            OptionKind::Call,
        ),
    };

    // PART 4: Replay the whole day and show the result.
    let result = Replay::new(data).run(&mut strategy);
    println!(
        "Finished: {} steps, {} order(s), fingerprint {}",
        result.steps,
        result.orders.len(),
        result.fingerprint()
    );
    for order in &result.orders {
        println!(
            "  #{} {} {} {} x {}",
            order.id.0,
            order.submitted_at.time_of_day(),
            order.side,
            order.quantity,
            order.instrument
        );
    }
}
