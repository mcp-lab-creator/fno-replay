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
    ChargeModel, Context, Date, Instrument, OptionKind, OrderRequest, Price, Replay, ReplayConfig,
    SessionConfig, SessionLoader, Strategy,
};

// PART 1: Your trading rules.
// EDIT: describe the rule in one line, then change `on_bar` to match.
// Rule: when NIFTY goes above 26,000, buy 75 units of the 26000 call option. Only once.
// Sell by itself at a 20% stop-loss or a 30% target. Sell what is left at the close.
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
            // A buy fills at the open of the NEXT minute, not at the price seen now.
            // Stop-loss/target are optional; remove those two lines to buy without them.
            let order = OrderRequest::buy(self.option.clone(), 75)
                .stop_loss_pct(20)
                .target_pct(30);
            match ctx.submit(order) {
                Ok(id) => println!(
                    "{}  order #{} placed: buy 75 x {}",
                    ctx.now(),
                    id.0,
                    self.option
                ),
                Err(problem) => println!("{}  order refused: {problem}", ctx.now()),
            }
        }
    }

    // Optional: runs once at 15:30, after the last minute.
    // Orders placed here fill at the option's last price of the day.
    fn on_session_end(&mut self, ctx: &mut Context<'_>) {
        if let Some(units) = ctx.position(&self.option).map(|p| p.quantity) {
            let _ = ctx.submit(OrderRequest::sell(self.option.clone(), units));
        }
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
    // EDIT (optional): starting cash, slippage (ticks of 0.05 against you per
    // fill) and brokerage per executed order. Taxes and exchange fees use the
    // published rates for the data's date.
    let config = ReplayConfig {
        starting_cash: Price::from_rupees(100_000),
        slippage_ticks: 0,
        charges: ChargeModel::NseIndexOptions {
            brokerage_per_order: Price::from_rupees(20),
        },
        ..ReplayConfig::default()
    };
    let result = Replay::with_config(data, config).run(&mut strategy);

    println!();
    println!("Trades:");
    for fill in &result.fills {
        println!(
            "  {}  {} {} x {} at {}  ({})",
            fill.time.time_of_day(),
            fill.side,
            fill.quantity,
            fill.instrument,
            fill.price,
            fill.reason
        );
    }
    for order in &result.orders {
        if let fno_replay::OrderStatus::Cancelled(why) = &order.status {
            println!("  order #{} cancelled: {why}", order.id.0);
        }
    }
    let s = &result.summary;
    println!();
    println!("Profit/loss before charges: {}", s.gross_pnl);
    println!(
        "  realised (sold): {}   unrealised (still held): {}",
        s.realised_pnl, s.unrealised_pnl
    );
    if s.charges_included {
        println!("Charges: {}", s.charges);
        println!("Profit/loss after charges: {}", s.net_pnl);
    } else {
        println!("Charges: not included (no rate table for this date)");
    }
    println!("Account: {} -> {}", s.starting_cash, s.ending_equity);
    println!("Largest fall from a high: {}", s.max_drawdown);
    println!("Fingerprint: {}", result.fingerprint());
    // For other programs or AI tools: println!("{}", result.to_json());
}
