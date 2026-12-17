//! Every fill rule, on small hand-made bars where the right answer is known.
//! Charges are switched off here; `tests/charges.rs` covers them.

use fno_replay::{
    CancelReason, ChargeModel, Context, Date, FillReason, Instrument, OptionKind, OrderError,
    OrderRequest, OrderStatus, Price, Replay, ReplayConfig, ReplayResult, SessionConfig,
    SessionLoader, Side, Strategy,
};

const OPEN: u32 = 9 * 60 + 15;

/// These tests check fill prices only; charges have their own tests.
fn no_charges() -> ReplayConfig {
    ReplayConfig {
        charges: ChargeModel::None,
        ..ReplayConfig::default()
    }
}

fn ce() -> Instrument {
    Instrument::option(
        "NIFTY",
        Date::from_ymd(2025, 11, 25).unwrap(),
        Price::from_rupees(26_000),
        OptionKind::Call,
    )
}

fn rs(r: &str) -> Price {
    Price::parse(r).unwrap()
}

/// Option bars as `(minutes after 09:15, open, high, low, close)`.
fn csv(bars: &[(u32, &str, &str, &str, &str)]) -> String {
    let mut s =
        String::from("timestamp,underlying,expiry,strike,option_type,open,high,low,close\n");
    for (m, o, h, l, c) in bars {
        let t = OPEN + m;
        s.push_str(&format!(
            "2025-11-24 {:02}:{:02}:00,NIFTY,2025-11-25,26000,CE,{o},{h},{l},{c}\n",
            t / 60,
            t % 60
        ));
    }
    s
}

/// Runs `on_bar(step, ctx)` and `on_end(ctx)` closures over the bars.
fn run_with(
    bars: &[(u32, &str, &str, &str, &str)],
    config: ReplayConfig,
    on_bar: impl FnMut(u32, &mut Context<'_>),
    on_end: impl FnMut(&mut Context<'_>),
) -> ReplayResult {
    struct Script<B, E>(B, E);
    impl<B: FnMut(u32, &mut Context<'_>), E: FnMut(&mut Context<'_>)> Strategy for Script<B, E> {
        fn on_bar(&mut self, ctx: &mut Context<'_>) {
            (self.0)(ctx.step(), ctx);
        }
        fn on_session_end(&mut self, ctx: &mut Context<'_>) {
            (self.1)(ctx);
        }
    }
    let data = SessionLoader::new(SessionConfig::default())
        .csv_reader("t.csv", std::io::Cursor::new(csv(bars)))
        .load()
        .unwrap_or_else(|e| panic!("{e}"));
    Replay::with_config(data, config).run(&mut Script(on_bar, on_end))
}

fn run(
    bars: &[(u32, &str, &str, &str, &str)],
    on_bar: impl FnMut(u32, &mut Context<'_>),
) -> ReplayResult {
    run_with(bars, no_charges(), on_bar, |_| {})
}

/// Buys at step 1 (clock 09:16, after the 09:15 bar), so the entry fills at
/// the open of the 09:16 bar.
fn buy_at_step_1(req: OrderRequest) -> impl FnMut(u32, &mut Context<'_>) {
    let mut req = Some(req);
    move |step, ctx| {
        if step == 1 {
            ctx.submit(req.take().unwrap()).unwrap();
        }
    }
}

#[test]
fn market_buy_fills_at_the_next_bar_open() {
    let bars = [
        (0, "100", "101", "99", "100"),
        (1, "102", "104", "101", "103"),
        (2, "103", "105", "102", "104"),
    ];
    let mut seen = Vec::new();
    let r = run(&bars, |step, ctx| {
        if step == 1 {
            ctx.submit(OrderRequest::buy(ce(), 75)).unwrap();
            assert!(ctx.position(&ce()).is_none(), "not filled yet");
        }
        seen.push((step, ctx.position(&ce()).map(|p| (p.quantity, p.cost))));
    });
    let f = &r.fills[0];
    assert_eq!(f.price, rs("102"), "open of the 09:16 bar");
    assert_eq!(f.time.to_string(), "2025-11-24 09:16:00");
    assert_eq!(f.reason, FillReason::NextBarOpen);
    // The strategy learns about the fill once the 09:16 bar has closed (step 2).
    assert_eq!(seen[0], (1, None));
    assert_eq!(seen[1], (2, Some((75, rs("7650")))));
    assert_eq!(r.orders[0].status, OrderStatus::Filled);
    assert_eq!(r.summary.ending_cash, rs("100000") - rs("7650"));
    // Still held at the close: valued at the last close (104).
    assert_eq!(r.summary.unrealised_pnl, rs("150"));
    assert_eq!(r.summary.ending_equity, rs("100150"));
    assert!(!r.summary.charges_included);
}

#[test]
fn slippage_moves_fills_against_you() {
    let bars = [
        (0, "100", "101", "99", "100"),
        (1, "102", "104", "101", "103"),
        (2, "110", "111", "109", "110"),
        (3, "110", "111", "109", "110"),
    ];
    let config = ReplayConfig {
        slippage_ticks: 2,
        ..no_charges()
    };
    let r = run_with(
        &bars,
        config,
        |step, ctx| match step {
            1 => {
                ctx.submit(OrderRequest::buy(ce(), 75)).unwrap();
            }
            2 => {
                ctx.submit(OrderRequest::sell(ce(), 75)).unwrap();
            }
            _ => {}
        },
        |_| {},
    );
    assert_eq!(r.fills[0].price, rs("102.10"));
    assert_eq!(r.fills[0].slippage, rs("0.10"));
    assert_eq!(r.fills[1].price, rs("109.90"));
    assert_eq!(r.fills[1].reference_price, rs("110"));
    assert_eq!(
        r.summary.realised_pnl,
        (rs("109.90") - rs("102.10")).times(75)
    );
}

#[test]
fn target_fills_at_the_target() {
    let bars = [
        (0, "100", "100", "100", "100"),
        (1, "100", "110", "95", "105"),
        (2, "105", "131", "104", "125"),
        (3, "125", "126", "124", "125"),
    ];
    let r = run(
        &bars,
        buy_at_step_1(OrderRequest::buy(ce(), 75).stop_loss_pct(20).target_pct(30)),
    );
    let exit = &r.fills[1];
    assert_eq!(exit.side, Side::Sell);
    assert_eq!(exit.price, rs("130"));
    assert_eq!(exit.reason, FillReason::Target);
    assert_eq!(exit.time.to_string(), "2025-11-24 09:17:00");
    assert_eq!(
        exit.order, r.fills[0].order,
        "exit carries the entry's order id"
    );
    assert_eq!(r.summary.realised_pnl, rs("2250"));
    assert_eq!(r.positions[0].quantity, 0);
}

#[test]
fn stop_loss_fills_at_the_stop() {
    let bars = [
        (0, "100", "100", "100", "100"),
        (1, "100", "102", "95", "96"),
        (2, "96", "97", "79", "85"),
    ];
    let r = run(
        &bars,
        buy_at_step_1(OrderRequest::buy(ce(), 75).stop_loss_pct(20).target_pct(30)),
    );
    assert_eq!(r.fills[1].price, rs("80"));
    assert_eq!(r.fills[1].reason, FillReason::StopLoss);
    assert_eq!(r.summary.realised_pnl, rs("-1500"));
}

#[test]
fn stop_and_target_in_one_bar_assumes_the_stop_came_first() {
    let bars = [
        (0, "100", "100", "100", "100"),
        (1, "100", "101", "99", "100"),
        (2, "100", "135", "75", "110"),
    ];
    let r = run(
        &bars,
        buy_at_step_1(OrderRequest::buy(ce(), 75).stop_loss_pct(20).target_pct(30)),
    );
    assert_eq!(r.fills[1].price, rs("80"));
    assert_eq!(r.fills[1].reason, FillReason::StopLossFirst);
}

#[test]
fn gap_below_the_stop_fills_at_the_worse_open() {
    let bars = [
        (0, "100", "100", "100", "100"),
        (1, "100", "101", "99", "100"),
        (2, "70", "75", "65", "72"),
    ];
    let r = run(
        &bars,
        buy_at_step_1(OrderRequest::buy(ce(), 75).stop_loss_pct(20)),
    );
    assert_eq!(r.fills[1].price, rs("70"), "not the 80 stop");
    assert_eq!(r.fills[1].reason, FillReason::StopLossGap);
    assert_eq!(r.summary.realised_pnl, rs("-2250"));
}

#[test]
fn gap_above_the_target_fills_at_the_better_open() {
    let bars = [
        (0, "100", "100", "100", "100"),
        (1, "100", "101", "99", "100"),
        (2, "140", "145", "138", "142"),
    ];
    let r = run(
        &bars,
        buy_at_step_1(OrderRequest::buy(ce(), 75).target_pct(30)),
    );
    assert_eq!(r.fills[1].price, rs("140"));
    assert_eq!(r.fills[1].reason, FillReason::TargetGap);
}

#[test]
fn exits_are_checked_inside_the_fill_bar() {
    // Entry at the 09:16 open (100); the same bar later trades at 131.
    let bars = [
        (0, "100", "100", "100", "100"),
        (1, "100", "131", "99", "120"),
        (2, "120", "121", "119", "120"),
    ];
    let r = run(
        &bars,
        buy_at_step_1(OrderRequest::buy(ce(), 75).target_pct(30)),
    );
    assert_eq!(r.fills[1].price, rs("130"));
    assert_eq!(r.fills[1].time.to_string(), "2025-11-24 09:16:00");
}

#[test]
fn percent_levels_round_away_from_the_entry() {
    // Entry 120.05: stop 20% = 96.04 -> 96.00 (down); target 30% = 156.065 -> 156.10 (up).
    let bars = [
        (0, "120", "121", "119", "120"),
        (1, "120.05", "121", "119", "120"),
        (2, "120", "156.05", "96.05", "120"), // touches neither rounded level
        (3, "120", "121", "96", "100"),       // touches the stop exactly
    ];
    let r = run(
        &bars,
        buy_at_step_1(OrderRequest::buy(ce(), 75).stop_loss_pct(20).target_pct(30)),
    );
    assert_eq!(r.fills.len(), 2);
    assert_eq!(r.fills[1].price, rs("96.00"));
    assert_eq!(r.fills[1].time.to_string(), "2025-11-24 09:18:00");
}

#[test]
fn fixed_price_exits() {
    let bars = [
        (0, "100", "100", "100", "100"),
        (1, "100", "101", "99", "100"),
        (2, "100", "112.50", "99", "110"),
    ];
    let r = run(
        &bars,
        buy_at_step_1(
            OrderRequest::buy(ce(), 75)
                .stop_loss_at(rs("90"))
                .target_at(rs("112.50")),
        ),
    );
    assert_eq!(r.fills[1].price, rs("112.50"));
    assert_eq!(r.fills[1].reason, FillReason::Target);
}

#[test]
fn illiquid_option_fills_late_or_is_cancelled() {
    // Bars at 09:15, then nothing until 09:19 (the 4th bar an order from 09:16 may use).
    let late = [
        (0, "100", "100", "100", "100"),
        (4, "105", "106", "104", "105"),
    ];
    let r = run(&late, buy_at_step_1(OrderRequest::buy(ce(), 75)));
    assert_eq!(r.fills[0].price, rs("105"));
    assert_eq!(r.fills[0].time.to_string(), "2025-11-24 09:19:00");

    // Next bar only at 09:21: beyond the 5-bar wait (09:16..09:20), so cancelled.
    let too_late = [
        (0, "100", "100", "100", "100"),
        (6, "105", "106", "104", "105"),
    ];
    let r = run(&too_late, buy_at_step_1(OrderRequest::buy(ce(), 75)));
    assert!(r.fills.is_empty());
    assert_eq!(
        r.orders[0].status,
        OrderStatus::Cancelled(CancelReason::NoTrade { waited_bars: 5 })
    );
}

#[test]
fn not_enough_cash_cancels_the_buy() {
    let bars = [
        (0, "100", "100", "100", "100"),
        (1, "100", "100", "100", "100"),
    ];
    let config = ReplayConfig {
        starting_cash: rs("1000"),
        ..no_charges()
    };
    let r = run_with(
        &bars,
        config,
        buy_at_step_1(OrderRequest::buy(ce(), 75)),
        |_| {},
    );
    assert_eq!(
        r.orders[0].status,
        OrderStatus::Cancelled(CancelReason::InsufficientCash {
            needed: rs("7500"),
            available: rs("1000"),
        })
    );
    assert_eq!(r.summary.ending_equity, rs("1000"));
}

#[test]
fn submission_checks() {
    let bars = [
        (0, "100", "100", "100", "100"),
        (1, "100", "100", "100", "100"),
        (2, "100", "100", "100", "100"),
    ];
    let _ = run(&bars, |step, ctx| match step {
        1 => {
            assert_eq!(
                ctx.submit(OrderRequest::sell(ce(), 1)),
                Err(OrderError::InsufficientPosition { available: 0 })
            );
            assert_eq!(
                ctx.submit(OrderRequest::buy(ce(), 1).stop_loss_pct(0)),
                Err(OrderError::InvalidExitLevel)
            );
            assert_eq!(
                ctx.submit(OrderRequest::buy(ce(), 1).stop_loss_pct(100)),
                Err(OrderError::InvalidExitLevel)
            );
            assert_eq!(
                ctx.submit(OrderRequest::buy(ce(), 0)),
                Err(OrderError::ZeroQuantity)
            );
            ctx.submit(OrderRequest::buy(ce(), 75)).unwrap();
        }
        2 => {
            assert_eq!(
                ctx.submit(OrderRequest::sell(ce(), 75).stop_loss_pct(10)),
                Err(OrderError::ExitOnSell)
            );
            ctx.submit(OrderRequest::sell(ce(), 50)).unwrap();
            // 50 already being sold: only 25 left to sell.
            assert_eq!(
                ctx.submit(OrderRequest::sell(ce(), 30)),
                Err(OrderError::InsufficientPosition { available: 25 })
            );
        }
        _ => {}
    });
}

#[test]
fn average_cost_and_partial_sells() {
    let bars = [
        (0, "100", "100", "100", "100"),
        (1, "100", "100", "100", "100"),
        (2, "110", "110", "110", "110"),
        (3, "120", "120", "120", "120"),
        (4, "120", "120", "120", "120"),
    ];
    let r = run(&bars, |step, ctx| match step {
        1 => {
            ctx.submit(OrderRequest::buy(ce(), 75)).unwrap(); // @100
        }
        2 => {
            ctx.submit(OrderRequest::buy(ce(), 75)).unwrap(); // @110
        }
        3 => {
            let p = ctx.position(&ce()).unwrap();
            assert_eq!(
                (p.quantity, p.cost, p.average_price()),
                (150, rs("15750"), rs("105"))
            );
            ctx.submit(OrderRequest::sell(ce(), 50)).unwrap(); // @120
        }
        _ => {}
    });
    // 50 units cost 15750 * 50 / 150 = 5250; sold for 6000.
    assert_eq!(r.positions[0].realised_pnl, rs("750"));
    assert_eq!(r.positions[0].quantity, 100);
    assert_eq!(r.positions[0].cost, rs("10500"));
}

#[test]
fn manual_sell_trims_the_protected_quantity() {
    let bars = [
        (0, "100", "100", "100", "100"),
        (1, "100", "101", "99", "100"),
        (2, "100", "101", "99", "100"),
        (3, "100", "131", "99", "125"),
    ];
    let r = run(&bars, |step, ctx| match step {
        1 => {
            ctx.submit(OrderRequest::buy(ce(), 150).target_pct(30))
                .unwrap();
        }
        2 => {
            ctx.submit(OrderRequest::sell(ce(), 100)).unwrap();
        }
        _ => {}
    });
    let sells: Vec<_> = r
        .fills
        .iter()
        .filter(|f| f.side == Side::Sell)
        .map(|f| (f.quantity, f.reason))
        .collect();
    assert_eq!(
        sells,
        [(100, FillReason::NextBarOpen), (50, FillReason::Target)]
    );
}

#[test]
fn market_sell_fills_before_the_stop_in_the_same_bar() {
    let bars = [
        (0, "100", "100", "100", "100"),
        (1, "100", "101", "99", "100"),
        (2, "95", "96", "70", "75"),
    ];
    let r = run(&bars, |step, ctx| match step {
        1 => {
            ctx.submit(OrderRequest::buy(ce(), 75).stop_loss_pct(20))
                .unwrap();
        }
        2 => {
            ctx.submit(OrderRequest::sell(ce(), 75)).unwrap();
        }
        _ => {}
    });
    assert_eq!(r.fills.len(), 2, "the stop finds nothing left to sell");
    assert_eq!(r.fills[1].price, rs("95"));
    assert_eq!(r.fills[1].reason, FillReason::NextBarOpen);
}

#[test]
fn end_of_day_sells_at_the_last_close_and_exits_lapse() {
    let last = 374; // the 15:29 bar
    let bars = [
        (0, "100", "100", "100", "100"),
        (1, "100", "101", "99", "100"),
        (last, "110", "112", "108", "111"),
    ];
    // Square off in on_session_end.
    let r = run_with(
        &bars,
        no_charges(),
        buy_at_step_1(OrderRequest::buy(ce(), 75).stop_loss_pct(50)),
        |ctx| {
            let q = ctx.position(&ce()).unwrap().quantity;
            ctx.submit(OrderRequest::sell(ce(), q)).unwrap();
        },
    );
    let exit = r.fills.last().unwrap();
    assert_eq!(exit.price, rs("111"));
    assert_eq!(exit.reason, FillReason::SessionEnd);
    assert_eq!(exit.time.to_string(), "2025-11-24 15:30:00");
    assert_eq!(r.summary.realised_pnl, rs("825"));
    assert_eq!(r.summary.unrealised_pnl, Price::ZERO);

    // Without squaring off, the position stays open and is valued at the last close.
    let r = run(&bars, buy_at_step_1(OrderRequest::buy(ce(), 75)));
    assert_eq!(r.positions[0].quantity, 75);
    assert_eq!(r.positions[0].mark_price, rs("111"));
    assert_eq!(r.summary.unrealised_pnl, rs("825"));
    assert_eq!(r.summary.ending_equity, rs("100825"));
}

#[test]
fn stale_option_at_the_close_is_not_filled() {
    let bars = [
        (0, "100", "100", "100", "100"),
        (1, "100", "101", "99", "100"),
    ];
    let r = run_with(
        &bars,
        no_charges(),
        buy_at_step_1(OrderRequest::buy(ce(), 75)),
        |ctx| {
            ctx.submit(OrderRequest::sell(ce(), 75)).unwrap();
        },
    );
    assert_eq!(
        r.orders[1].status,
        OrderStatus::Cancelled(CancelReason::SessionEndedWithoutPrice)
    );
    assert_eq!(r.positions[0].quantity, 75);
}

#[test]
fn drawdown_is_measured_minute_by_minute() {
    let bars = [
        (0, "100", "100", "100", "100"),
        (1, "100", "100", "100", "100"),
        (2, "100", "120", "100", "120"), // equity +1500
        (3, "120", "120", "90", "90"),   // equity -750 vs start: drawdown 2250 from the high
        (4, "90", "110", "90", "110"),
    ];
    let r = run(&bars, buy_at_step_1(OrderRequest::buy(ce(), 75)));
    assert_eq!(r.summary.max_drawdown, rs("2250"));
    assert_eq!(
        r.summary.max_drawdown_at.unwrap().to_string(),
        "2025-11-24 09:19:00"
    );
}

#[test]
fn json_report_is_valid_and_exact() {
    let bars = [
        (0, "100", "100", "100", "100"),
        (1, "100", "110", "95", "105"),
        (2, "105", "131", "104", "125"),
    ];
    let r = run(
        &bars,
        buy_at_step_1(OrderRequest::buy(ce(), 75).stop_loss_pct(20).target_pct(30)),
    );
    let json = r.to_json();
    let v: serde_json::Value = serde_json::from_str(&json).expect("valid JSON");
    assert_eq!(v["engine"], "fno-replay");
    assert_eq!(v["session_date"], "2025-11-24");
    assert_eq!(v["fingerprint"], r.fingerprint().to_string());
    assert_eq!(v["summary"]["realised_pnl"], "2250.00");
    assert_eq!(v["summary"]["charges_included"], false);
    assert_eq!(v["orders"][0]["stop_loss"], "20%");
    assert_eq!(v["orders"][0]["status"], "filled");
    assert_eq!(v["fills"][1]["price"], "130.00");
    assert_eq!(v["fills"][1]["reason"], "target");
    assert_eq!(v["positions"][0]["quantity"], 0);
    assert_eq!(v["equity_curve"].as_array().unwrap().len(), 376);
    assert_eq!(
        v["warnings"],
        serde_json::json!([]),
        "no gaps in these bars"
    );
}
