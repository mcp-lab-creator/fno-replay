//! Same input, same output: every run, any row order, any file split.

mod common;

use fno_replay::{
    Context, Instrument, OrderError, OrderRequest, OrderStatus, Replay, ReplayResult,
    SessionConfig, SessionLoader, Side, Strategy,
};

/// Trades on crossings of a moving level, in and out, across all options,
/// with stop-loss/target exits on some entries.
struct Swinger;

impl Strategy for Swinger {
    fn on_bar(&mut self, ctx: &mut Context<'_>) {
        let nifty = Instrument::index("NIFTY");
        let Some(prev) = ctx.history(&nifty).iter().rev().nth(5).map(|b| b.close) else {
            return;
        };
        let options: Vec<Instrument> = ctx
            .instruments()
            .filter(|i| i.is_option())
            .cloned()
            .collect();
        if ctx.crossed_above(&nifty, prev) {
            for (k, o) in options.iter().enumerate() {
                if ctx.position(o).is_none() {
                    let mut req = OrderRequest::buy(o.clone(), 75);
                    if k % 2 == 0 {
                        req = req.stop_loss_pct(10).target_pct(15);
                    }
                    ctx.submit(req).unwrap();
                }
            }
        } else if ctx.crossed_below(&nifty, prev) {
            for o in &options {
                let held = ctx.position(o).map_or(0, |p| p.quantity);
                let selling: u32 = ctx
                    .orders()
                    .iter()
                    .filter(|x| {
                        x.instrument == *o
                            && x.side == Side::Sell
                            && x.status == OrderStatus::Pending
                    })
                    .map(|x| x.quantity)
                    .sum();
                if held > selling {
                    ctx.submit(OrderRequest::sell(o.clone(), held - selling))
                        .unwrap();
                }
            }
        }
    }

    fn on_session_end(&mut self, ctx: &mut Context<'_>) {
        // Rejections are deterministic too.
        let nifty = Instrument::index("NIFTY");
        assert_eq!(
            ctx.submit(OrderRequest::buy(nifty, 1)),
            Err(OrderError::NotTradable)
        );
        // Square off everything at the close.
        let held: Vec<(Instrument, u32)> = ctx
            .positions()
            .map(|p| (p.instrument.clone(), p.quantity))
            .collect();
        for (inst, qty) in held {
            let _ = ctx.submit(OrderRequest::sell(inst, qty));
        }
    }
}

fn run_csvs(parts: &[String]) -> ReplayResult {
    let mut loader = SessionLoader::new(SessionConfig::default());
    for (i, p) in parts.iter().enumerate() {
        loader = loader.csv_reader(format!("part{i}.csv"), std::io::Cursor::new(p.clone()));
    }
    Replay::new(loader.load().unwrap()).run(&mut Swinger)
}

#[test]
fn identical_runs_give_identical_results() {
    let csv = common::to_csv(&common::session_rows(2024, None));
    let first = run_csvs(std::slice::from_ref(&csv));
    assert!(
        first.orders.len() > 10,
        "the strategy should trade: {}",
        first.orders.len()
    );
    for _ in 0..5 {
        let again = run_csvs(std::slice::from_ref(&csv));
        assert_eq!(again, first);
        assert_eq!(again.fingerprint(), first.fingerprint());
    }
}

#[test]
fn row_order_and_file_split_do_not_matter() {
    let rows = common::session_rows(77, None);
    let baseline = run_csvs(&[common::to_csv(&rows)]);

    for seed in 1..=5u64 {
        let mut shuffled = rows.clone();
        common::shuffle(&mut shuffled, seed);
        let mid = shuffled.len() / 3;
        let (a, b) = shuffled.split_at(mid);
        let result = run_csvs(&[common::to_csv(b), common::to_csv(a)]);
        assert_eq!(result.orders, baseline.orders, "shuffle seed {seed}");
        assert_eq!(result.fills, baseline.fills, "shuffle seed {seed}");
        assert_eq!(result.to_json(), baseline.to_json(), "shuffle seed {seed}");
        assert_eq!(
            result.fingerprint(),
            baseline.fingerprint(),
            "shuffle seed {seed}"
        );
    }
}

#[test]
fn different_data_gives_a_different_fingerprint() {
    let a = run_csvs(&[common::to_csv(&common::session_rows(1, None))]);
    let b = run_csvs(&[common::to_csv(&common::session_rows(2, None))]);
    assert_ne!(a.fingerprint(), b.fingerprint());
}

#[test]
fn fingerprint_is_pinned() {
    // If this changes, results are no longer reproducible across versions.
    // Only update it deliberately, with a note in the changelog.
    let data = common::session(9);
    assert_eq!(data.fingerprint().to_string(), "7b6503f42920ea1d");
    let result = run_csvs(&[common::to_csv(&common::session_rows(9, None))]);
    assert_eq!(result.fingerprint().to_string(), "b906744b0ff6c4d0");
}
