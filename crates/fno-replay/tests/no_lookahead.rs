//! The strategy must never see the future.

mod common;

use fno_replay::{Context, Instrument, OrderRequest, Replay, Strategy, Timestamp};

/// Records everything it can observe at each step and trades on it, so any
/// leak of future data would change its log or its orders.
#[derive(Default)]
struct Observer {
    log: Vec<(Timestamp, String)>,
}

impl Observer {
    fn observe(&mut self, ctx: &Context<'_>, phase: &str) {
        let mut seen = format!("{phase} step={} instruments=[", ctx.step());
        for inst in ctx.instruments() {
            let h = ctx.history(inst);
            let last = h.last().unwrap();
            seen.push_str(&format!(
                "{inst}: n={} last={} c={} v={}; ",
                h.len(),
                last.start,
                last.close,
                last.volume
            ));
        }
        seen.push_str("] closed=[");
        for b in ctx.closed_this_step() {
            seen.push_str(&format!("{} {}; ", ctx.instrument(b.instrument), b.close));
        }
        seen.push(']');
        // The account is part of what the strategy can see: fills, cash,
        // positions and order statuses must not depend on the future either.
        seen.push_str(&format!(
            " cash={} equity={} fills=[",
            ctx.cash(),
            ctx.equity()
        ));
        for f in ctx.fills() {
            seen.push_str(&format!(
                "#{} {} {} {} @{} {}; ",
                f.order.0,
                f.time,
                f.side,
                f.quantity,
                f.price,
                f.reason.code()
            ));
        }
        seen.push_str("] positions=[");
        for p in ctx.positions() {
            seen.push_str(&format!("{} {} {}; ", p.instrument, p.quantity, p.cost));
        }
        seen.push_str("] orders=[");
        for o in ctx.orders() {
            seen.push_str(&format!("#{} {:?}; ", o.id.0, o.status));
        }
        seen.push(']');
        self.log.push((ctx.now(), seen));
    }
}

impl Strategy for Observer {
    fn on_session_start(&mut self, ctx: &mut Context<'_>) {
        self.observe(ctx, "start");
    }

    fn on_bar(&mut self, ctx: &mut Context<'_>) {
        self.observe(ctx, "bar");
        // A data-dependent trading rule.
        let trade = ctx
            .latest(&Instrument::index("NIFTY"))
            .is_some_and(|b| b.close.paise() % 7 == 0);
        if trade {
            let call = ctx.instruments().find(|i| i.is_option()).cloned().unwrap();
            ctx.submit(OrderRequest::buy(call, 75).stop_loss_pct(5).target_pct(5))
                .unwrap();
        }
    }

    fn on_session_end(&mut self, ctx: &mut Context<'_>) {
        self.observe(ctx, "end");
    }
}

/// Checks, at every step, that the visible bars are exactly the closed ones.
struct ExactlyClosed {
    /// The whole day, held by the test (never by a real strategy).
    full: fno_replay::SessionData,
    steps: u32,
}

impl ExactlyClosed {
    fn check(&self, ctx: &Context<'_>) {
        let interval = ctx.bar_interval_secs();
        for inst in self.full.instruments() {
            let closed: Vec<_> = self
                .full
                .bars(inst)
                .iter()
                .filter(|b| b.start.plus_secs(interval) <= ctx.now())
                .collect();
            let visible = ctx.history(inst);
            assert_eq!(visible.len(), closed.len(), "{inst} at {}", ctx.now());
            assert!(visible.iter().zip(&closed).all(|(v, c)| v == *c));
        }
    }
}

impl Strategy for ExactlyClosed {
    fn on_session_start(&mut self, ctx: &mut Context<'_>) {
        assert_eq!(ctx.instruments().count(), 0, "nothing visible at the open");
        self.check(ctx);
    }
    fn on_bar(&mut self, ctx: &mut Context<'_>) {
        self.check(ctx);
        self.steps += 1;
    }
    fn on_session_end(&mut self, ctx: &mut Context<'_>) {
        self.check(ctx);
        assert_eq!(ctx.closed_this_step().count(), 0);
    }
}

#[test]
fn only_closed_bars_are_visible() {
    let data = common::session(11);
    let mut s = ExactlyClosed {
        full: data.clone(),
        steps: 0,
    };
    let result = Replay::new(data).run(&mut s);
    assert_eq!(s.steps, 375, "09:15 to 15:30 is 375 one-minute steps");
    assert_eq!(result.steps, 375);
    assert!(result.completed);
}

#[test]
fn step_by_step_matches_run() {
    let mut a = Observer::default();
    let mut replay = Replay::new(common::session(5));
    let mut last = None;
    while let Some(info) = replay.step(&mut a) {
        assert_eq!(
            info.bars_closed, 4,
            "every instrument has a bar each minute here"
        );
        last = Some(info.now);
    }
    assert_eq!(last.unwrap().to_string(), "2025-11-24 15:30:00");
    assert!(
        replay.step(&mut a).is_none(),
        "finished replays stay finished"
    );
    let stepped = replay.finish();

    let mut b = Observer::default();
    let ran = Replay::new(common::session(5)).run(&mut b);
    assert_eq!(a.log, b.log);
    assert_eq!(stepped, ran);
}

#[test]
fn first_bar_becomes_visible_when_it_closes() {
    struct First(Vec<String>);
    impl Strategy for First {
        fn on_bar(&mut self, ctx: &mut Context<'_>) {
            if ctx.step() <= 2 {
                let h = ctx.history(&Instrument::index("NIFTY"));
                self.0.push(format!(
                    "{} sees {} bar(s), last opened {}",
                    ctx.now().time_of_day(),
                    h.len(),
                    h.last().unwrap().start.time_of_day()
                ));
            }
        }
    }
    let mut s = First(Vec::new());
    Replay::new(common::session(1)).run(&mut s);
    assert_eq!(
        s.0,
        [
            "09:16:00 sees 1 bar(s), last opened 09:15:00",
            "09:17:00 sees 2 bar(s), last opened 09:16:00",
        ]
    );
}

#[test]
fn corrupting_the_future_does_not_change_the_past() {
    // Cut-offs as minutes after 09:15: early, mid-day and the very last bar.
    for cutoff_minute in [1u32, 45, 165, 374] {
        let clean = common::load_str(&common::to_csv(&common::session_rows(42, None)));
        let corrupted = common::load_str(&common::to_csv(&common::session_rows(
            42,
            Some((cutoff_minute, 999)),
        )));
        assert_ne!(
            clean.fingerprint(),
            corrupted.fingerprint(),
            "the corruption must actually change the data"
        );

        let cutoff = Timestamp::new(
            clean.date(),
            fno_replay::TimeOfDay::from_hms(9, 15, 0).unwrap(),
        )
        .plus_secs(cutoff_minute * 60);

        let mut a = Observer::default();
        let ra = Replay::new(clean).run(&mut a);
        let mut b = Observer::default();
        let rb = Replay::new(corrupted).run(&mut b);

        // Everything observed up to and including the cut-off is identical:
        // the first corrupted bar opens at `cutoff` and only closes after it.
        let upto = |log: &[(Timestamp, String)]| -> Vec<String> {
            log.iter()
                .filter(|(t, _)| *t <= cutoff)
                .map(|(_, s)| s.clone())
                .collect()
        };
        assert_eq!(
            upto(&a.log),
            upto(&b.log),
            "observations diverged before {cutoff}"
        );
        assert!(!upto(&a.log).is_empty());

        let orders_upto = |r: &fno_replay::ReplayResult| -> Vec<fno_replay::Order> {
            r.orders
                .iter()
                .filter(|o| o.submitted_at <= cutoff)
                .cloned()
                .collect()
        };
        assert_eq!(
            orders_upto(&ra),
            orders_upto(&rb),
            "orders diverged before {cutoff}"
        );

        // And the corruption is visible right after the cut-off, so the test has teeth.
        assert_ne!(a.log, b.log, "logs should differ after {cutoff}");
    }
}
