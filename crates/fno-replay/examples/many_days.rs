//! Runs one strategy over many days, with locked test days, attempt
//! counting and a luck check.
//!
//! ```text
//! cargo run --example many_days                       # 30 made-up days
//! cargo run --example many_days -- my-days/           # a folder of daily CSV files
//! cargo run --example many_days -- my-days/ --open-test-days
//! cargo run --example many_days -- my-days/ --json
//! ```
//!
//! The rule: after the first 15 minutes, if NIFTY closes above the high of
//! those 15 minutes, buy 75 of the call nearest to NIFTY (nearest expiry),
//! with a 20% stop-loss and a 30% target. Sell anything left at the close.
//!
//! Attempts are counted in `.fno-replay/attempts.txt` in the folder you run
//! from. Change the rule and run again to see the count go up.

use std::process::ExitCode;

use fno_replay::{
    Context, Date, Instrument, OptionKind, OrderRequest, Price, SessionConfig, SessionData,
    SessionLoader, Strategy, Study,
};

// PART 1: the rule. Each day gets a fresh copy of this struct.
struct OpeningRangeBreakout {
    nifty: Instrument,
    range_high: Option<Price>,
    option: Option<Instrument>,
}

impl Strategy for OpeningRangeBreakout {
    fn on_bar(&mut self, ctx: &mut Context<'_>) {
        // At 09:30, remember the highest NIFTY price of the first 15 minutes.
        if ctx.step() == 15 {
            self.range_high = ctx.history(&self.nifty).iter().map(|b| b.high).max();
        }
        let Some(high) = self.range_high else { return };
        if self.option.is_some() || !ctx.crossed_above(&self.nifty, high) {
            return;
        }
        let Some(nifty) = ctx.latest(&self.nifty).map(|b| b.close) else {
            return;
        };
        // The call with the strike nearest to NIFTY, nearest expiry first.
        let call = ctx
            .instruments()
            .filter_map(|i| match i {
                Instrument::Option {
                    strike,
                    expiry,
                    kind: OptionKind::Call,
                    ..
                } => Some(((*strike - nifty).paise().abs(), *expiry, i.clone())),
                _ => None,
            })
            .min_by_key(|(distance, expiry, _)| (*distance, *expiry))
            .map(|(_, _, i)| i);
        if let Some(call) = call {
            let order = OrderRequest::buy(call.clone(), 75)
                .stop_loss_pct(20)
                .target_pct(30);
            if ctx.submit(order).is_ok() {
                self.option = Some(call);
            }
        }
    }

    fn on_session_end(&mut self, ctx: &mut Context<'_>) {
        if let Some(option) = &self.option {
            if let Some(units) = ctx.position(option).map(|p| p.quantity) {
                let _ = ctx.submit(OrderRequest::sell(option.clone(), units));
            }
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let json = args.iter().any(|a| a == "--json");
    let open_test_days = args.iter().any(|a| a == "--open-test-days");
    let folder = args.iter().find(|a| !a.starts_with("--"));

    // PART 2: the days. A folder of daily CSV files, or made-up days.
    let study = match folder {
        Some(dir) => Study::load_dir(dir, SessionConfig::default()),
        None => {
            if !json {
                println!("No folder given: using 30 MADE-UP days. Prices are random, not real.\n");
            }
            Study::new(synthetic_days(30))
        }
    };
    let study = match study {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };

    // PART 3: run it. The last 20% of days are locked test days.
    let mut study = study.attempt_record(".fno-replay/attempts.txt");
    if open_test_days {
        study = study.open_test_days();
    }
    let report = study.run(|_date| OpeningRangeBreakout {
        nifty: Instrument::index("NIFTY"),
        range_high: None,
        option: None,
    });
    match report {
        Ok(r) if json => println!("{}", r.to_json()),
        Ok(r) => println!("{r}"),
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}

/// Made-up weekdays from 2026-01-05: NIFTY as a random walk, and calls and
/// puts at five strikes priced from it. Deterministic: same days every run.
fn synthetic_days(count: usize) -> Vec<SessionData> {
    let mut days = Vec::new();
    let mut date = Date::from_ymd(2026, 1, 5).expect("valid date");
    while days.len() < count {
        if date.weekday() < 5 {
            days.push(synthetic_day(date));
        }
        date = date.plus_days(1);
    }
    days
}

fn synthetic_day(date: Date) -> SessionData {
    let mut rng = 0x2545_F491_4F6C_DD1D_u64 ^ u64::from(date.days_since_epoch().unsigned_abs());
    let mut next = move |span: i64| -> i64 {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        let width = u64::try_from(2 * span + 1).expect("positive");
        i64::try_from(rng % width).expect("small") - span
    };
    let tick = |p: i64| p - p.rem_euclid(5);
    // Weekly expiry: the next Tuesday on or after the date.
    let expiry = date.plus_days(i32::try_from((8 - date.weekday()) % 7).expect("small"));
    let money = |p: i64| Price::from_paise(p).to_string();

    let mut csv =
        String::from("timestamp,underlying,expiry,strike,option_type,open,high,low,close\n");
    let mut close = tick(2_600_000 + next(15_000));
    for minute in 0..375i64 {
        let t = 9 * 60 + 15 + minute;
        let stamp = format!("{date} {:02}:{:02}:00", t / 60, t % 60);
        let open = close;
        close = tick(open + next(800));
        let high = tick(open.max(close) + next(300).abs());
        let low = tick(open.min(close) - next(300).abs());
        csv.push_str(&format!(
            "{stamp},NIFTY,,,,{},{},{},{}\n",
            money(open),
            money(high),
            money(low),
            money(close)
        ));
        // Option = intrinsic value + time value that shrinks through the day.
        let time_value = 6_000 + 4_000 * (375 - minute) / 375;
        for strike in (25_800..=26_200).step_by(100) {
            let k = strike * 100;
            for (kind, sign) in [("CE", 1i64), ("PE", -1i64)] {
                let price = |n: i64| tick(((n - k) * sign).max(0) + time_value).max(5);
                let (hi, lo) = if sign > 0 { (high, low) } else { (low, high) };
                csv.push_str(&format!(
                    "{stamp},NIFTY,{expiry},{strike},{kind},{},{},{},{}\n",
                    money(price(open)),
                    money(price(hi)),
                    money(price(lo)),
                    money(price(close))
                ));
            }
        }
    }
    SessionLoader::new(SessionConfig::default())
        .csv_reader(format!("synthetic-{date}.csv"), std::io::Cursor::new(csv))
        .load()
        .expect("synthetic data is valid")
}
