//! The built-in rules and tools, checked against trades worked out by hand
//! from the sample day's raw data.

use std::path::{Path, PathBuf};

use fno_replay_mcp::rules::{Rule, Settings};
use fno_replay_mcp::tools::{self, Access};

const DAY: &str = "fno-replay/examples/data/synthetic-2025-11-24.csv";

fn crates_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf()
}

fn access() -> Access {
    Access::new(vec![crates_dir()]).unwrap()
}

fn rule(json: &str) -> Rule {
    serde_json::from_str(json).unwrap()
}

fn day(json: &str) -> String {
    tools::run_day(&access(), DAY, &rule(json), &Settings::default()).unwrap()
}

#[test]
fn level_cross_matches_the_hand_written_example() {
    let out = day(
        r#"{"entry": {"type": "level_cross", "level": 26000, "direction": "above"},
            "quantity": 75, "stop_loss_pct": 20, "target_pct": 30}"#,
    );
    assert!(
        out.contains("09:21:00  BUY 75 x NIFTY 2025-11-25 26000 CE at 120.00"),
        "{out}"
    );
    assert!(
        out.contains("15:30:00  SELL 75 x NIFTY 2025-11-25 26000 CE at 108.20"),
        "{out}"
    );
    assert!(out.contains("Profit/loss after charges: -947.67"), "{out}");
    // Same trades as examples/breakout.rs, so the same fingerprint.
    assert!(out.contains("Fingerprint: 8a6293d31ebb8fc1"), "{out}");
    assert!(out.starts_with(
        "Rule: When a one-minute NIFTY bar closes above 26000, buy call: 75 unit(s), strike nearest to NIFTY, nearest expiry. Stop-loss 20%, target 30%."
    ));
}

#[test]
fn opening_range_buys_after_the_first_close_above_the_range_high() {
    // By hand: the 09:15-09:29 high is 26036.30; the 09:31 bar is the first
    // to close above it after closing at or below it, so the order is placed
    // at 09:32 and fills at the 09:32 bar's open, 136.05.
    let out = day(r#"{"entry": {"type": "opening_range", "breakout": "up"}, "quantity": 75}"#);
    assert!(
        out.contains("09:32:00  BUY 75 x NIFTY 2025-11-25 26000 CE at 136.05"),
        "{out}"
    );
    assert!(
        out.contains("15:30:00  SELL 75 x NIFTY 2025-11-25 26000 CE at 108.20"),
        "{out}"
    );
    assert!(
        out.contains("Profit/loss before charges: -2088.75"),
        "{out}"
    ); // (108.20 - 136.05) x 75
}

#[test]
fn time_entry_and_exit_time() {
    // By hand: order at 10:00 fills at the 10:00 bar's open (145.35); the
    // 11:00 exit fills at the 11:00 bar's open (113.10).
    let out = day(
        r#"{"entry": {"type": "time", "at": "10:00"}, "option": {"kind": "call"},
            "quantity": 75, "exit_time": "11:00"}"#,
    );
    assert!(
        out.contains("10:00:00  BUY 75 x NIFTY 2025-11-25 26000 CE at 145.35"),
        "{out}"
    );
    assert!(
        out.contains("11:00:00  SELL 75 x NIFTY 2025-11-25 26000 CE at 113.10"),
        "{out}"
    );
    assert!(
        out.contains("Profit/loss before charges: -2418.75"),
        "{out}"
    ); // (113.10 - 145.35) x 75
}

#[test]
fn missing_options_are_explained_not_guessed() {
    // The sample day has only the 26000 call.
    let out = day(
        r#"{"entry": {"type": "time", "at": "10:00"}, "option": {"kind": "both"}, "quantity": 75}"#,
    );
    assert!(
        out.contains("10:00:00  BUY 75 x NIFTY 2025-11-25 26000 CE"),
        "{out}"
    );
    assert!(
        out.contains("could not buy: no NIFTY put options in the data"),
        "{out}"
    );

    let out = day(r#"{"entry": {"type": "time", "at": "10:00"},
            "option": {"kind": "call", "strike": 26100}, "quantity": 75}"#);
    assert!(
        out.contains("no NIFTY 26100 call expiring 2025-11-25 in the data"),
        "{out}"
    );
    assert!(out.contains("Trades: none"), "{out}");

    let out = day(r#"{"entry": {"type": "time", "at": "10:00"},
            "option": {"kind": "call", "otm_steps": 1}, "quantity": 75}"#);
    assert!(out.contains("not enough call strikes"), "{out}");
}

#[test]
fn max_trades_allows_re_entry_after_an_exit() {
    let one = day(
        r#"{"entry": {"type": "level_cross", "level": 26000, "direction": "above"},
            "quantity": 75, "target_pct": 10}"#,
    );
    let two = day(
        r#"{"entry": {"type": "level_cross", "level": 26000, "direction": "above"},
            "quantity": 75, "target_pct": 10, "max_trades": 2}"#,
    );
    let buys = |s: &str| s.matches(" BUY ").count();
    assert_eq!(buys(&one), 1, "{one}");
    assert_eq!(buys(&two), 2, "{two}");
    assert!(
        two.contains("09:25:00  SELL 75 x NIFTY 2025-11-25 26000 CE at 132.00"),
        "{two}"
    );
}

#[test]
fn bad_rules_say_what_to_fix() {
    let err = |json: &str| rule(json).plan().unwrap_err();
    assert!(
        err(r#"{"entry": {"type": "time", "at": "10:00"}, "quantity": 75}"#)
            .contains("option.kind")
    );
    assert!(err(
        r#"{"entry": {"type": "time", "at": "9:00"}, "option": {"kind": "call"}, "quantity": 75}"#
    )
    .contains("like \"10:30\""));
    assert!(err(
        r#"{"entry": {"type": "time", "at": "09:15"}, "option": {"kind": "call"}, "quantity": 75}"#
    )
    .contains("between 09:16 and 15:29"));
    assert!(err(r#"{"entry": {"type": "time", "at": "10:00"}, "option": {"kind": "call"}, "quantity": 75, "exit_time": "09:59"}"#)
        .contains("after the entry time"));
    assert!(err(r#"{"entry": {"type": "opening_range", "breakout": "up", "minutes": 30}, "quantity": 75, "exit_time": "09:45"}"#)
        .contains("after the opening range"));
    assert!(err(
        r#"{"entry": {"type": "level_cross", "level": 26000, "direction": "above"}, "quantity": 0}"#
    )
    .contains("quantity"));
    assert!(err(r#"{"entry": {"type": "level_cross", "level": 26000, "direction": "above"}, "quantity": 75, "stop_loss_pct": 100}"#)
        .contains("stop_loss_pct"));
    // Unknown settings are refused rather than ignored.
    assert!(serde_json::from_str::<Rule>(
        r#"{"entry": {"type": "level_cross", "level": 26000, "direction": "above"}, "quantity": 75, "trailing_stop": 5}"#
    )
    .is_err());
    let bad: Settings = serde_json::from_str(r#"{"starting_cash": 0}"#).unwrap();
    assert!(bad.config().is_err());
}

#[test]
fn settings_change_cash_and_charges() {
    let r = rule(
        r#"{"entry": {"type": "level_cross", "level": 26000, "direction": "above"},
            "quantity": 75, "stop_loss_pct": 20, "target_pct": 30}"#,
    );
    let s: Settings = serde_json::from_str(r#"{"charges": false}"#).unwrap();
    let out = tools::run_day(&access(), DAY, &r, &s).unwrap();
    assert!(out.contains("Charges: NOT included"), "{out}");
    let s: Settings = serde_json::from_str(r#"{"starting_cash": 5000}"#).unwrap();
    let out = tools::run_day(&access(), DAY, &r, &s).unwrap();
    assert!(
        out.contains("cancelled: needed 9000.00 but only 5000.00 cash available"),
        "{out}"
    ); // 75 x 120.00
}

#[test]
fn check_data_summarises_without_price_rows() {
    let out = tools::check_data(&access(), DAY).unwrap();
    assert!(
        out.contains("Trading day 2025-11-24: 747 one-minute bars"),
        "{out}"
    );
    assert!(
        out.contains("NIFTY CE expiring 2025-11-25: 1 strike(s): 26000"),
        "{out}"
    );
    assert!(out.contains("3 bar(s) missing"), "{out}");
    assert!(!out.contains("118.00"), "no raw option prices: {out}");
}

#[test]
fn paths_outside_the_allowed_folders_are_refused() {
    let a = Access::new(vec![crates_dir().join("fno-replay/examples")]).unwrap();
    assert!(
        tools::check_data(&a, "data/synthetic-2025-11-24.csv").is_ok(),
        "relative to the folder"
    );
    let err = tools::check_data(&a, "../src/lib.rs").unwrap_err();
    assert!(err.contains("outside the folders"), "{err}");
    let err = tools::check_data(&a, "breakout.rs").unwrap_err();
    assert!(err.contains("not a .csv file"), "{err}");
    let err = tools::check_data(&a, "no-such-file.csv").unwrap_err();
    assert!(err.contains("not found"), "{err}");
}

/// Writes `n` copies of the sample day on weekdays ending 2025-11-24.
fn folder_of_days(name: &str, n: usize) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("fno-replay-mcp-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let text = std::fs::read_to_string(crates_dir().join(DAY)).unwrap();
    let mut date = fno_replay::Date::from_ymd(2025, 11, 24).unwrap();
    let mut written = 0;
    while written < n {
        if date.weekday() < 5 {
            let body = text.replace("2025-11-24 ", &format!("{date} "));
            std::fs::write(dir.join(format!("{date}.csv")), body).unwrap();
            written += 1;
        }
        date = date.plus_days(-1);
    }
    dir
}

#[test]
fn run_days_locks_test_days_and_counts_attempts() {
    let dir = folder_of_days("study", 13);
    let a = Access::new(vec![dir.clone()]).unwrap();
    let r = |q: u32| {
        rule(&format!(
            r#"{{"entry": {{"type": "level_cross", "level": 26000, "direction": "above"}},
                "quantity": {q}, "stop_loss_pct": 20, "target_pct": 30}}"#
        ))
    };
    let s = Settings::default();

    let check = tools::check_data(&a, ".").unwrap();
    assert!(
        check.contains("13 file(s): 13 valid, 0 with errors."),
        "{check}"
    );

    let out = tools::run_days(&a, ".", &r(75), &s, false).unwrap();
    assert!(out.contains("(10 days, 10 with trades)"), "{out}");
    assert!(out.contains("Won 0, lost 10"), "{out}");
    assert!(out.contains("Profit/loss after charges: -9476.70"), "{out}"); // 10 x -947.67
    assert!(out.contains("Attempt 1 of 1"), "{out}");
    assert!(out.contains("3 day(s) locked"), "{out}");
    assert!(tools::attempt_record(&dir).is_file());

    let out = tools::run_days(&a, ".", &r(75), &s, false).unwrap();
    assert!(out.contains("Attempt 1 of 1 different version(s) tried on these practice days (same as an earlier run)"), "{out}");
    let out = tools::run_days(&a, ".", &r(150), &s, false).unwrap();
    assert!(out.contains("Attempt 2 of 2"), "{out}");

    let out = tools::run_days(&a, ".", &r(150), &s, true).unwrap();
    assert!(out.contains("Test days: "), "{out}");
    assert!(out.contains("(3 days, 3 with trades)"), "{out}");

    let small = folder_of_days("small", 1);
    let a = Access::new(vec![small.clone()]).unwrap();
    let err = tools::run_days(&a, ".", &r(75), &s, false).unwrap_err();
    assert!(err.contains("no practice days"), "{err}");
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&small);
}
