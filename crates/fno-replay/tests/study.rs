//! Many-day studies: practice and test days, attempt counting, the luck
//! check and the totals, on hand-made days with known results.

use std::cell::RefCell;
use std::path::PathBuf;

use fno_replay::{
    ChargeModel, Context, Date, Holdout, Instrument, LuckCheck, OptionKind, OrderRequest, Price,
    ReplayConfig, SessionConfig, SessionData, SessionLoader, Strategy, Study, StudyError, TestDays,
    Verdict,
};

fn rs(r: &str) -> Price {
    Price::parse(r).unwrap()
}

fn ce() -> Instrument {
    Instrument::option(
        "NIFTY",
        Date::from_ymd(2030, 12, 26).unwrap(),
        Price::from_rupees(26_000),
        OptionKind::Call,
    )
}

/// Day `n` (from 0) counted from 2026-01-01, as YYYY-MM-DD.
fn date(n: u32) -> String {
    Date::from_ymd(2026, 1, 1)
        .unwrap()
        .plus_days(i32::try_from(n).unwrap())
        .to_string()
}

/// A day whose option opens at `buy` at 09:16 and at `sell` at 09:17.
/// Buying 75 at step 1 and selling at step 2 makes (sell - buy) x 75.
fn day_csv(date: &str, buy: &str, sell: &str) -> String {
    let mut csv =
        String::from("timestamp,underlying,expiry,strike,option_type,open,high,low,close\n");
    for (t, px) in [("09:15", "100"), ("09:16", buy), ("09:17", sell)] {
        csv.push_str(&format!(
            "{date} {t}:00,NIFTY,2030-12-26,26000,CE,{px},{px},{px},{px}\n"
        ));
    }
    csv
}

fn day(n: u32, buy: &str, sell: &str) -> SessionData {
    SessionLoader::new(SessionConfig::default())
        .csv_reader("d.csv", std::io::Cursor::new(day_csv(&date(n), buy, sell)))
        .load()
        .unwrap()
}

/// Days with these profits (in rupees per unit, bought at 100), from day 0.
fn days(moves: &[i64]) -> Vec<SessionData> {
    moves
        .iter()
        .enumerate()
        .map(|(i, m)| day(u32::try_from(i).unwrap(), "100", &(100 + m).to_string()))
        .collect()
}

fn no_charges() -> ReplayConfig {
    ReplayConfig {
        charges: ChargeModel::None,
        ..ReplayConfig::default()
    }
}

/// Buys 75 at step 1 and sells at step 2, unless told to sit out.
struct RoundTrip {
    trade: bool,
    quantity: u32,
}

impl Strategy for RoundTrip {
    fn on_bar(&mut self, ctx: &mut Context<'_>) {
        if !self.trade {
            return;
        }
        match ctx.step() {
            1 => {
                ctx.submit(OrderRequest::buy(ce(), self.quantity)).unwrap();
            }
            2 => {
                ctx.submit(OrderRequest::sell(ce(), self.quantity)).unwrap();
            }
            _ => {}
        }
    }
}

fn trade(_: Date) -> RoundTrip {
    RoundTrip {
        trade: true,
        quantity: 75,
    }
}

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("fno-replay-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn days_are_split_by_date_into_practice_and_test() {
    let ten = || Study::new(days(&[1; 10])).unwrap();
    let count = |s: Study| {
        (
            s.practice_days().unwrap().len(),
            s.test_days().unwrap().len(),
        )
    };
    assert_eq!(count(ten()), (8, 2), "default: last 20%");
    assert_eq!(
        count(ten().holdout(Holdout::LastPercent(25))),
        (7, 3),
        "2.5 rounds up"
    );
    assert_eq!(count(ten().holdout(Holdout::LastDays(4))), (6, 4));
    assert_eq!(count(ten().holdout(Holdout::None)), (10, 0));
    let from = Date::parse(&date(7)).unwrap();
    assert_eq!(count(ten().holdout(Holdout::From(from))), (7, 3));
    // The test days are always the most recent ones.
    let s = ten();
    assert!(s.practice_days().unwrap().last() < s.test_days().unwrap().first());

    assert!(matches!(
        ten().holdout(Holdout::LastDays(10)).practice_days(),
        Err(StudyError::NoPracticeDays)
    ));
    assert!(matches!(Study::new(Vec::new()), Err(StudyError::NoDays)));
    let mut dup = days(&[1, 2]);
    dup.push(day(1, "100", "101"));
    assert!(matches!(
        Study::new(dup),
        Err(StudyError::DuplicateDate { .. })
    ));
}

#[test]
fn locked_test_days_are_never_run() {
    let seen = RefCell::new(Vec::new());
    let report = Study::new(days(&[1; 10]))
        .unwrap()
        .config(no_charges())
        .run(|d| {
            seen.borrow_mut().push(d);
            trade(d)
        })
        .unwrap();
    assert_eq!(seen.borrow().len(), 8, "only practice days ran");
    assert!(seen.borrow().iter().all(|d| d.to_string() < date(8)));
    assert_eq!(
        report.test,
        TestDays::Locked {
            days: 2,
            first: Date::parse(&date(8)).unwrap(),
            last: Date::parse(&date(9)).unwrap(),
        }
    );
    assert!(report.to_string().contains("2 day(s) locked"));
}

#[test]
fn opened_test_days_are_reported_separately() {
    // Practice days win; the last two (test) days lose.
    let report = Study::new(days(&[2, 2, 2, 2, 2, 2, 2, 2, -4, -4]))
        .unwrap()
        .config(no_charges())
        .open_test_days()
        .run(trade)
        .unwrap();
    assert_eq!(report.practice.summary.net_pnl, rs("1200")); // 8 x 2 x 75
    let TestDays::Open(test) = &report.test else {
        panic!("test days should be open")
    };
    assert_eq!(test.days.len(), 2);
    assert_eq!(test.summary.net_pnl, rs("-600")); // 2 x -4 x 75
}

#[test]
fn totals_are_exact() {
    // Per day x 75: +150, -75, sit out, +300, -225, -150, +75, 0 (trades, flat)
    let moves = [2, -1, 5, 4, -3, -2, 1, 0];
    let report = Study::new(days(&moves))
        .unwrap()
        .config(no_charges())
        .holdout(Holdout::None)
        .run(|d| RoundTrip {
            trade: d.to_string() != date(2),
            quantity: 75,
        })
        .unwrap();
    let s = &report.practice.summary;
    assert_eq!(s.days, 8);
    assert_eq!((s.winning_days, s.losing_days, s.flat_days), (3, 3, 2));
    assert_eq!(s.trading_days, 7);
    assert_eq!(s.net_pnl, rs("75")); // 150 - 75 + 300 - 225 - 150 + 75
    assert_eq!(s.gross_pnl, rs("75"));
    assert_eq!(s.average_day, rs("9.37")); // 75 / 8 = 9.375, toward zero
    assert_eq!(s.best_day, (Date::parse(&date(3)).unwrap(), rs("300")));
    assert_eq!(s.worst_day, (Date::parse(&date(4)).unwrap(), rs("-225")));
    // Running total: 150, 75, 75, 375, 150, 0, 75, 75. High 375, low after it 0.
    assert_eq!(s.max_drawdown, rs("375"));
    assert_eq!(s.max_drawdown_on, Some(Date::parse(&date(5)).unwrap()));
    assert_eq!(s.luck.verdict, Verdict::TooFewDays);
    assert_eq!(report.test, TestDays::NotSetAside);
}

#[test]
fn charges_are_included_per_day() {
    // Buy 75 @ 100, sell @ 102 on a 2026 date: same charges every day.
    let report = Study::new(days(&[2, 2]))
        .unwrap()
        .holdout(Holdout::None)
        .run(trade)
        .unwrap();
    let d = &report.practice.days[0];
    assert_eq!(d.gross_pnl, rs("150"));
    assert!(d.charges > Price::ZERO);
    assert_eq!(d.net_pnl, d.gross_pnl - d.charges);
    let s = &report.practice.summary;
    assert_eq!(s.charges, d.charges.times(2));
    assert_eq!(s.net_pnl, rs("300") - s.charges);
    assert!(s.charges_included);
}

#[test]
fn luck_check_answers() {
    let p = |v: &[i64]| v.iter().map(|x| Price::from_rupees(*x)).collect::<Vec<_>>();

    // Too few days.
    let l = LuckCheck::of(&p(&[100; 9]), 1);
    assert_eq!(l.verdict, Verdict::TooFewDays);

    // Nothing to explain.
    let l = LuckCheck::of(
        &p(&[100, -100, 100, -100, 100, -100, 100, -100, 100, -100]),
        1,
    );
    assert_eq!(l.verdict, Verdict::NoProfit);

    // 6 wins, 4 equal losses: random signs do this well 386/1024 = 37.7% of the time.
    let l = LuckCheck::of(
        &p(&[100, 100, -100, 100, 100, -100, 100, -100, 100, -100]),
        1,
    );
    assert_eq!(l.verdict, Verdict::CouldBeLuck);
    assert!(
        (350..=405).contains(&l.chance_permille),
        "{}",
        l.chance_permille
    );

    // 9 wins, 1 loss: 11/1024 = 1.1%, passes alone ...
    let nine = p(&[100, 100, 100, 100, -100, 100, 100, 100, 100, 100]);
    let l = LuckCheck::of(&nine, 1);
    assert_eq!(l.verdict, Verdict::PassesCheck);
    assert!(
        (5..=18).contains(&l.chance_permille),
        "{}",
        l.chance_permille
    );
    // ... but not after 10 attempts.
    let l10 = LuckCheck::of(&nine, 10);
    assert_eq!(l10.adjusted_permille, (l.chance_permille * 10).min(1000));
    assert_eq!(l10.verdict, Verdict::CouldBeLuck);

    // One huge day among small losses is fragile: flipping that one sign
    // loses, so about half of all random patterns do as well.
    let l = LuckCheck::of(&p(&[5000, -10, -10, -10, -10, -10, -10, -10, -10, -10]), 1);
    assert_eq!(l.verdict, Verdict::CouldBeLuck);
    assert!(
        (450..=550).contains(&l.chance_permille),
        "{}",
        l.chance_permille
    );

    // Fixed seed: same answer every time.
    assert_eq!(LuckCheck::of(&nine, 1), LuckCheck::of(&nine, 1));
}

#[test]
fn attempts_are_counted_per_strategy_version() {
    let dir = temp("attempts");
    let record = dir.join("record").join("attempts.txt");
    let study = || {
        Study::new(days(&[2, -1, 3, 1, 2, -1, 1, 2, 3, -2]))
            .unwrap()
            .config(no_charges())
            .attempt_record(&record)
    };
    let a = |q: u32| {
        move |_: Date| RoundTrip {
            trade: true,
            quantity: q,
        }
    };

    let r = study().run(a(75)).unwrap().attempts.unwrap();
    assert_eq!(
        (r.number, r.distinct, r.repeat, r.test_openings),
        (1, 1, false, 0)
    );
    // The same strategy again is not a new attempt.
    let r = study().run(a(75)).unwrap().attempts.unwrap();
    assert_eq!((r.number, r.distinct, r.repeat), (1, 1, true));
    // A changed strategy is.
    let report = study().run(a(150)).unwrap();
    let r = report.attempts.as_ref().unwrap();
    assert_eq!((r.number, r.distinct, r.repeat), (2, 2, false));
    assert_eq!(report.practice.summary.luck.attempts, 2);
    assert!(report.to_string().contains("Attempt 2 of 2"));

    // Opening the test days is recorded; a second version opening them warns.
    let r = study().open_test_days().run(a(150)).unwrap();
    assert_eq!(r.attempts.as_ref().unwrap().test_openings, 1);
    assert!(!r.to_string().contains("no longer a clean test"));
    let r = study().open_test_days().run(a(75)).unwrap();
    assert_eq!(r.attempts.as_ref().unwrap().test_openings, 2);
    assert!(r.to_string().contains("no longer a clean test"));

    // Different practice days are counted separately.
    let r = study()
        .holdout(Holdout::LastDays(5))
        .run(a(75))
        .unwrap()
        .attempts
        .unwrap();
    assert_eq!((r.number, r.distinct), (1, 1));

    let text = std::fs::read_to_string(&record).unwrap();
    assert!(text.starts_with("# fno-replay attempt record"));
    assert_eq!(
        text.lines()
            .filter(|l| l.starts_with("attempt v1 "))
            .count(),
        5
    );

    std::fs::write(&record, "attempt v2 nonsense\n").unwrap();
    assert!(matches!(
        study().run(a(75)),
        Err(StudyError::BadAttemptRecord { line: 1, .. })
    ));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn folders_load_one_day_per_file_in_date_order() {
    let dir = temp("folder");
    // File names deliberately out of date order; a non-CSV file is ignored.
    for (name, n, sell) in [
        ("b.csv", 2, "103"),
        ("a.csv", 1, "101"),
        ("c.CSV", 0, "102"),
    ] {
        std::fs::write(dir.join(name), day_csv(&date(n), "100", sell)).unwrap();
    }
    std::fs::write(dir.join("notes.txt"), "not data").unwrap();
    let study = Study::load_dir(&dir, SessionConfig::default())
        .unwrap()
        .config(no_charges())
        .holdout(Holdout::None);
    let report = study.run(trade).unwrap();
    let got: Vec<(String, Price)> = report
        .practice
        .days
        .iter()
        .map(|d| (d.date.to_string(), d.net_pnl))
        .collect();
    assert_eq!(
        got,
        [
            (date(0), rs("150")),
            (date(1), rs("75")),
            (date(2), rs("225"))
        ]
    );

    // Same result as the in-memory study of the same days.
    let memory = Study::new(vec![
        day(2, "100", "103"),
        day(0, "100", "102"),
        day(1, "100", "101"),
    ])
    .unwrap()
    .config(no_charges())
    .holdout(Holdout::None)
    .run(trade)
    .unwrap();
    assert_eq!(memory.fingerprint(), report.fingerprint());

    // Editing a file after setup is caught.
    std::fs::write(dir.join("a.csv"), day_csv(&date(1), "100", "150")).unwrap();
    assert!(matches!(
        study.run(trade),
        Err(StudyError::DataChanged { .. })
    ));

    // A broken file names itself.
    std::fs::write(dir.join("a.csv"), "timestamp,open\nnonsense,1\n").unwrap();
    let err = Study::load_dir(&dir, SessionConfig::default()).unwrap_err();
    assert!(err.to_string().contains("a.csv"), "{err}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn studies_are_deterministic_and_report_json() {
    let run = || {
        Study::new(days(&[2, -1, 3, 1, 2, -1, 1, 2, 3, -2, 1, 1]))
            .unwrap()
            .run(trade)
            .unwrap()
    };
    let (a, b) = (run(), run());
    assert_eq!(a, b);
    assert_eq!(a.fingerprint(), b.fingerprint());
    assert_eq!(a.to_json(), b.to_json());

    let v: serde_json::Value = serde_json::from_str(&a.to_json()).expect("valid JSON");
    assert_eq!(v["kind"], "study");
    assert_eq!(v["practice"]["summary"]["days"], 9);
    assert_eq!(v["practice"]["days"].as_array().unwrap().len(), 9);
    assert_eq!(v["test"]["status"], "locked");
    assert_eq!(v["test"]["days"], 3);
    assert!(v["attempts"].is_null());
    assert_eq!(v["practice"]["summary"]["luck"]["verdict"], "too_few_days");
    assert_eq!(v["fingerprint"], a.fingerprint().to_string());
}
