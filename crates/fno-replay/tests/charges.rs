//! Charges on real replays, with every figure worked out by hand.

use fno_replay::{
    ChargeModel, ChargeRates, Charges, Context, Date, Instrument, OptionKind, OrderRequest, Price,
    Replay, ReplayConfig, ReplayResult, SessionConfig, SessionLoader, Strategy,
};

fn rs(r: &str) -> Price {
    Price::parse(r).unwrap()
}

fn option(expiry: (i32, u32, u32)) -> Instrument {
    Instrument::option(
        "NIFTY",
        Date::from_ymd(expiry.0, expiry.1, expiry.2).unwrap(),
        Price::from_rupees(26_000),
        OptionKind::Call,
    )
}

/// Buys 75 when the 09:15 bar closes and sells 75 when the next one closes:
/// the buy fills at the 09:16 open and the sell at the 09:17 open.
struct BuyThenSell(Instrument);

impl Strategy for BuyThenSell {
    fn on_bar(&mut self, ctx: &mut Context<'_>) {
        match ctx.step() {
            1 => {
                ctx.submit(OrderRequest::buy(self.0.clone(), 75)).unwrap();
            }
            2 => {
                ctx.submit(OrderRequest::sell(self.0.clone(), 75)).unwrap();
            }
            _ => {}
        }
    }
}

/// Three option bars on `date`: 09:15 at 100, 09:16 opening at `buy`,
/// 09:17 opening at `sell`.
fn round_trip(
    date: &str,
    expiry: &str,
    buy: &str,
    sell: &str,
    config: ReplayConfig,
) -> ReplayResult {
    let mut csv =
        String::from("timestamp,underlying,expiry,strike,option_type,open,high,low,close\n");
    for (t, px) in [("09:15", "100"), ("09:16", buy), ("09:17", sell)] {
        csv.push_str(&format!(
            "{date} {t}:00,NIFTY,{expiry},26000,CE,{px},{px},{px},{px}\n"
        ));
    }
    let data = SessionLoader::new(SessionConfig::default())
        .csv_reader("t.csv", std::io::Cursor::new(csv))
        .load()
        .unwrap_or_else(|e| panic!("{e}"));
    let (y, m, d) = (
        expiry[0..4].parse().unwrap(),
        expiry[5..7].parse().unwrap(),
        expiry[8..10].parse().unwrap(),
    );
    Replay::with_config(data, config).run(&mut BuyThenSell(option((y, m, d))))
}

#[test]
fn sample_day_matches_the_worked_example() {
    // The README trade: buy 75 @ 120.00 at 09:21, sell 75 @ 108.20 at 15:30.
    struct Breakout(Instrument);
    impl Strategy for Breakout {
        fn on_bar(&mut self, ctx: &mut Context<'_>) {
            if ctx.orders().is_empty()
                && ctx.crossed_above(&Instrument::index("NIFTY"), Price::from_rupees(26_000))
            {
                ctx.submit(OrderRequest::buy(self.0.clone(), 75)).unwrap();
            }
        }
        fn on_session_end(&mut self, ctx: &mut Context<'_>) {
            if let Some(q) = ctx.position(&self.0).map(|p| p.quantity) {
                ctx.submit(OrderRequest::sell(self.0.clone(), q)).unwrap();
            }
        }
    }
    let path = format!(
        "{}/examples/data/synthetic-2025-11-24.csv",
        env!("CARGO_MANIFEST_DIR")
    );
    let data = SessionLoader::new(SessionConfig::default())
        .csv_file(&path)
        .load()
        .unwrap();
    let r = Replay::new(data).run(&mut Breakout(option((2025, 11, 25))));
    let s = &r.summary;

    // Turnover: buy 9,000.00 + sell 8,115.00 = 17,115.00. Rates from 2024-10-01.
    assert_eq!(
        s.charges,
        Charges {
            brokerage: rs("40"),  // 2 orders x 20
            exchange: rs("6.00"), // 17,115 x 0.03503% = 5.9954
            sebi: rs("0.02"),     // 17,115 x 0.0001% = 0.0171
            stt: rs("8"),         // 8,115 x 0.1% = 8.115, nearest rupee
            stamp: rs("0.27"),    // 9,000 x 0.003%
            gst: rs("8.28"),      // 18% of (40 + 6.00 + 0.02) = 8.2836
        }
    );
    assert_eq!(s.charges.total(), rs("62.57"));
    assert_eq!(s.gross_pnl, rs("-885"));
    assert_eq!(s.net_pnl, rs("-947.57"));
    assert_eq!(s.ending_cash, rs("99052.43"));
    assert_eq!(s.ending_equity, rs("99052.43"));
    assert!(s.charges_included);

    // Each fill's own share, rounded to paise (STT not rounded to the rupee).
    // Buy: 20 + 3.15 + 0.01 + 0.27 stamp + GST 18% of 23.16 = 4.17 -> 27.60.
    // Sell: 20 + 2.84 + 0.01 + 8.12 STT + GST 18% of 22.85 = 4.11 -> 35.08.
    assert_eq!(r.fills[0].charges, rs("27.60"));
    assert_eq!(r.fills[1].charges, rs("35.08"));
}

#[test]
fn rates_follow_the_session_date() {
    // Same trade under the April 2026 rates: STT 0.15%, exchange 0.03553%.
    let r = round_trip(
        "2026-04-15",
        "2026-04-21",
        "100",
        "110",
        ReplayConfig::default(),
    );
    let s = &r.summary;
    // Turnover: 7,500 + 8,250 = 15,750.
    assert_eq!(
        s.charges,
        Charges {
            brokerage: rs("40"),
            exchange: rs("5.60"), // 15,750 x 0.03553% = 5.5960
            sebi: rs("0.02"),     // 0.01575
            stt: rs("12"),        // 8,250 x 0.15% = 12.375 -> 12
            stamp: rs("0.23"),    // 7,500 x 0.003% = 0.225 -> 0.23 (halves up)
            gst: rs("8.21"),      // 18% of 45.62 = 8.2116
        }
    );
    assert_eq!(s.gross_pnl, rs("750"));
    assert_eq!(s.net_pnl, rs("683.94"));
    assert_eq!(
        r.charge_rates.unwrap().effective_from,
        Date::from_ymd(2026, 4, 1).unwrap()
    );

    // A day earlier in the year: STT was 0.1% until 2026-03-31.
    let r = round_trip(
        "2026-03-30",
        "2026-03-31",
        "100",
        "110",
        ReplayConfig::default(),
    );
    assert_eq!(r.summary.charges.stt, rs("8")); // 8.25 -> 8
}

#[test]
fn dates_without_a_rate_table_are_reported_not_guessed() {
    let r = round_trip(
        "2022-06-01",
        "2022-06-02",
        "100",
        "110",
        ReplayConfig::default(),
    );
    assert!(!r.summary.charges_included);
    assert_eq!(r.summary.charges, Charges::default());
    assert_eq!(r.summary.net_pnl, r.summary.gross_pnl);
    assert_eq!(r.charge_rates, None);
}

#[test]
fn charges_can_be_switched_off_or_replaced() {
    let off = ReplayConfig {
        charges: ChargeModel::None,
        ..ReplayConfig::default()
    };
    let r = round_trip("2025-11-24", "2025-11-25", "100", "110", off);
    assert!(!r.summary.charges_included);
    assert_eq!(r.summary.net_pnl, rs("750"));

    // Your own figures, e.g. from a contract note: zero brokerage, STT only.
    let custom = ReplayConfig {
        charges: ChargeModel::Custom {
            rates: ChargeRates {
                effective_from: Date::from_ymd(2000, 1, 1).unwrap(),
                exchange_ppb: 0,
                sebi_ppb: 0,
                stt_sell_ppb: 1_000_000,
                stamp_buy_ppb: 0,
                gst_percent: 18,
            },
            brokerage_per_order: Price::ZERO,
        },
        ..ReplayConfig::default()
    };
    let r = round_trip("2025-11-24", "2025-11-25", "100", "110", custom);
    assert_eq!(r.summary.charges.total(), rs("8")); // 8,250 x 0.1% = 8.25 -> 8
    assert_eq!(r.brokerage_per_order, Some(Price::ZERO));
}

#[test]
fn charges_build_up_during_the_day_and_reduce_spendable_cash() {
    struct Watch(Instrument, Vec<(Price, Price, Price)>);
    impl Strategy for Watch {
        fn on_bar(&mut self, ctx: &mut Context<'_>) {
            if ctx.step() == 1 {
                ctx.submit(OrderRequest::buy(self.0.clone(), 75)).unwrap();
            }
            self.1
                .push((ctx.cash(), ctx.charges().total(), ctx.equity()));
        }
    }
    let csv = "timestamp,underlying,expiry,strike,option_type,open,high,low,close\n\
        2025-11-24 09:15:00,NIFTY,2025-11-25,26000,CE,100,100,100,100\n\
        2025-11-24 09:16:00,NIFTY,2025-11-25,26000,CE,100,100,100,100\n";
    let data = SessionLoader::new(SessionConfig::default())
        .csv_reader("t.csv", csv.as_bytes())
        .load()
        .unwrap();
    let mut w = Watch(option((2025, 11, 25)), Vec::new());
    let r = Replay::new(data).run(&mut w);
    // Before the fill: nothing charged.
    assert_eq!(w.1[0], (rs("100000"), Price::ZERO, rs("100000")));
    // After buying 75 @ 100: 20 + 2.63 + 0.01 + 0.23 stamp + GST 18% of 22.64 = 4.08 -> 26.95.
    assert_eq!(w.1[1], (rs("92473.05"), rs("26.95"), rs("99973.05")));
    // Held to the close, valued at 100: only the charges are lost.
    assert_eq!(r.summary.net_pnl, rs("-26.95"));
    assert_eq!(r.summary.ending_equity, rs("99973.05"));
}

#[test]
fn a_buy_must_leave_room_for_charges_already_owed() {
    // 7,526.95 is exactly enough for one buy of 75 @ 100 plus its charges
    // (26.95), but those charges then leave too little for a second buy.
    struct TwoBuys(Instrument);
    impl Strategy for TwoBuys {
        fn on_bar(&mut self, ctx: &mut Context<'_>) {
            if ctx.step() == 1 {
                ctx.submit(OrderRequest::buy(self.0.clone(), 75)).unwrap();
            }
            if ctx.step() == 2 {
                ctx.submit(OrderRequest::buy(self.0.clone(), 1)).unwrap();
            }
        }
    }
    let csv = "timestamp,underlying,expiry,strike,option_type,open,high,low,close\n\
        2025-11-24 09:15:00,NIFTY,2025-11-25,26000,CE,100,100,100,100\n\
        2025-11-24 09:16:00,NIFTY,2025-11-25,26000,CE,100,100,100,100\n\
        2025-11-24 09:17:00,NIFTY,2025-11-25,26000,CE,1,1,1,1\n";
    let data = SessionLoader::new(SessionConfig::default())
        .csv_reader("t.csv", csv.as_bytes())
        .load()
        .unwrap();
    let config = ReplayConfig {
        starting_cash: rs("7526.95"),
        ..ReplayConfig::default()
    };
    let r = Replay::with_config(data, config).run(&mut TwoBuys(option((2025, 11, 25))));
    assert_eq!(
        r.fills.len(),
        1,
        "second buy refused: 0.00 left after charges"
    );
    assert!(matches!(
        r.orders[1].status,
        fno_replay::OrderStatus::Cancelled(fno_replay::CancelReason::InsufficientCash { .. })
    ));
}

#[test]
fn json_reports_rates_charges_and_net() {
    let r = round_trip(
        "2025-11-24",
        "2025-11-25",
        "120",
        "108.20",
        ReplayConfig::default(),
    );
    let v: serde_json::Value = serde_json::from_str(&r.to_json()).unwrap();
    assert_eq!(v["charge_rates"]["effective_from"], "2024-10-01");
    assert_eq!(v["charge_rates"]["stt_sell_pct"], "0.1");
    assert_eq!(v["charge_rates"]["exchange_pct"], "0.03503");
    assert_eq!(v["charge_rates"]["brokerage_per_order"], "20.00");
    assert_eq!(v["summary"]["gross_pnl"], "-885.00");
    assert_eq!(v["summary"]["charges"]["total"], "62.57");
    assert_eq!(v["summary"]["charges"]["stt"], "8.00");
    assert_eq!(v["summary"]["net_pnl"], "-947.57");
    assert_eq!(v["summary"]["charges_included"], true);
    assert_eq!(v["fills"][0]["charges"], "27.60");

    let off = ReplayConfig {
        charges: ChargeModel::None,
        ..ReplayConfig::default()
    };
    let r = round_trip("2025-11-24", "2025-11-25", "120", "108.20", off);
    let v: serde_json::Value = serde_json::from_str(&r.to_json()).unwrap();
    assert!(v["charge_rates"].is_null());
}
