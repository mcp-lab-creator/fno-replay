//! Reading and validating CSV data.

mod common;

use fno_replay::{
    Date, Instrument, IssueKind, LoadError, OptionKind, Price, SessionConfig, SessionData,
    SessionLoader, Severity,
};

fn load(csv: &str) -> Result<SessionData, LoadError> {
    SessionLoader::new(SessionConfig::default())
        .csv_reader("test.csv", std::io::Cursor::new(csv.to_owned()))
        .load()
}

fn errors(csv: &str) -> Vec<(u64, IssueKind)> {
    let err = load(csv).expect_err("expected the file to be rejected");
    err.errors()
        .map(|i| (i.line.unwrap_or(0), i.kind.clone()))
        .collect()
}

const H: &str = "timestamp,underlying,expiry,strike,option_type,open,high,low,close,volume,oi\n";

#[test]
fn loads_index_and_options() {
    let data = common::session(7);
    assert_eq!(data.date(), Date::from_ymd(2025, 11, 24).unwrap());
    assert_eq!(data.instruments().len(), 4);
    assert_eq!(data.bar_count(), 4 * 375);
    assert!(data.warnings().is_empty(), "{:?}", data.warnings());

    let exp = Date::from_ymd(2025, 11, 25).unwrap();
    let ce = Instrument::option("NIFTY", exp, Price::from_rupees(26_000), OptionKind::Call);
    assert_eq!(data.bars(&ce).len(), 375);
    assert_eq!(
        data.instruments()[0],
        Instrument::index("NIFTY"),
        "index sorts first"
    );
}

#[test]
fn index_and_options_can_come_from_separate_files() {
    let rows = common::session_rows(3, None);
    let (index, options): (Vec<_>, Vec<_>) = rows.into_iter().partition(|r| r.contains("NIFTY,,,"));
    let data = SessionLoader::new(SessionConfig::default())
        .csv_reader("index.csv", std::io::Cursor::new(common::to_csv(&index)))
        .csv_reader(
            "options.csv",
            std::io::Cursor::new(common::to_csv(&options)),
        )
        .load()
        .unwrap();
    assert_eq!(data.fingerprint(), common::session(3).fingerprint());
}

#[test]
fn header_aliases_order_and_extra_columns() {
    let csv = "\
Symbol,Close,Low,High,Open,DateTime,Strike_Price,Expiry_Date,Right,Notes
NIFTY,26004,25990,26008,25992,2025-11-24 09:15:00,,,,hello
NIFTY,120.05,116,121,117,2025-11-24T09:15:00+05:30,26000,25-Nov-2025,ce,
";
    let data = load(csv).unwrap();
    assert_eq!(data.instruments().len(), 2);
    let exp = Date::from_ymd(2025, 11, 25).unwrap();
    let ce = Instrument::option("NIFTY", exp, Price::from_rupees(26_000), OptionKind::Call);
    assert_eq!(data.bars(&ce)[0].close, Price::from_paise(12_005));
    assert_eq!(data.bars(&ce)[0].volume, 0, "missing volume is zero");
}

#[test]
fn reports_every_bad_row_with_its_line() {
    let csv = format!(
        "{H}\
2025-11-24 09:15:00,NIFTY,,,,25990,25999,25985,25996,,
2025-11-24 9:16,NIFTY,,,,25990,25999,25985,25996,,
2025-11-24 09:17:00,NIFTY,,,,25990,25980,25985,25996,,
2025-11-24 09:15:00,NIFTY,2025-11-25,26000,CE,117,120.03,116,119,,
2025-11-24 09:15:00,NIFTY,2025-11-25,26000,,117,120,116,119,,
2025-11-24 09:15:00,NIFTY,2025-11-21,26000,CE,117,120,116,119,,
2025-11-24 09:15:00,NIFTY,,,,25990,25999,25985,25996,,
2025-11-24 09:15:30,NIFTY,2025-11-25,26000,PE,117,120,116,119,,
2025-11-25 09:15:00,NIFTY,2025-11-25,26000,PE,117,120,116,119,,
2025-11-24 09:18:00,NIFTY,,,,0,25999,25985,25996,,
2025-11-24 09:19:00,NIFTY,,,,abc,25999,25985,25996,-5,
"
    );
    let errs = errors(&csv);
    let at = |line: u64| -> Vec<&IssueKind> {
        errs.iter()
            .filter(|(l, _)| *l == line)
            .map(|(_, k)| k)
            .collect()
    };
    assert!(
        matches!(at(3)[..], [IssueKind::BadTimestamp(_)]),
        "{:?}",
        at(3)
    );
    assert!(
        matches!(at(4)[..], [IssueKind::InconsistentOhlc]),
        "{:?}",
        at(4)
    );
    assert!(
        matches!(at(5)[..], [IssueKind::OffTick { field: "high", .. }]),
        "{:?}",
        at(5)
    );
    assert!(
        matches!(at(6)[..], [IssueKind::BadInstrument(_)]),
        "{:?}",
        at(6)
    );
    assert!(
        matches!(at(7)[..], [IssueKind::ExpiredContract { .. }]),
        "{:?}",
        at(7)
    );
    assert!(
        matches!(at(8)[..], [IssueKind::Duplicate { first }] if first == "test.csv:2"),
        "{:?}",
        at(8)
    );
    assert!(
        matches!(at(9)[..], [IssueKind::MisalignedTimestamp { .. }]),
        "{:?}",
        at(9)
    );
    assert!(
        matches!(at(10)[..], [IssueKind::WrongDate { .. }]),
        "{:?}",
        at(10)
    );
    assert!(
        matches!(at(11)[..], [IssueKind::NonPositivePrice { field: "open" }]),
        "{:?}",
        at(11)
    );
    assert!(
        matches!(
            at(12)[..],
            [
                IssueKind::BadPrice { field: "open", .. },
                IssueKind::BadCount {
                    field: "volume",
                    ..
                }
            ]
        ),
        "{:?}",
        at(12)
    );
    assert!(at(2).is_empty(), "the good row has no errors");
}

#[test]
fn error_message_names_file_and_line() {
    let csv = format!("{H}2025-11-24 09:15:00,NIFTY,,,,25990,25980,25985,25996,,\n");
    let msg = load(&csv).unwrap_err().to_string();
    assert!(msg.contains("test.csv:2: error: high/low"), "{msg}");
}

#[test]
fn missing_columns_are_reported() {
    let errs = errors("timestamp,symbol,open,close\n2025-11-24 09:15,NIFTY,1,1\n");
    let missing: Vec<_> = errs
        .iter()
        .filter_map(|(_, k)| match k {
            IssueKind::MissingColumn(c) => Some(*c),
            _ => None,
        })
        .collect();
    assert_eq!(missing, ["high", "low"]);
}

#[test]
fn rows_outside_market_hours_are_dropped_with_a_warning() {
    let csv = format!(
        "{H}\
2025-11-24 09:08:00,NIFTY,,,,25990,25999,25985,25996,,
2025-11-24 09:15:00,NIFTY,,,,25990,25999,25985,25996,,
2025-11-24 15:30:00,NIFTY,,,,25990,25999,25985,25996,,
"
    );
    let data = load(&csv).unwrap();
    assert_eq!(data.bar_count(), 1);
    let w: Vec<_> = data
        .warnings()
        .iter()
        .map(|i| (i.line, i.severity()))
        .collect();
    assert_eq!(
        w,
        [(Some(2), Severity::Warning), (Some(4), Severity::Warning)]
    );
}

#[test]
fn gaps_are_reported_and_never_filled() {
    let csv = format!(
        "{H}\
2025-11-24 09:15:00,NIFTY,2025-11-25,26000,CE,117,120,116,119,,
2025-11-24 09:16:00,NIFTY,2025-11-25,26000,CE,117,120,116,119,,
2025-11-24 09:20:00,NIFTY,2025-11-25,26000,CE,117,120,116,119,,
2025-11-24 09:22:00,NIFTY,2025-11-25,26000,CE,117,120,116,119,,
"
    );
    let data = load(&csv).unwrap();
    assert_eq!(data.bar_count(), 4, "no bars invented");
    match data.warnings() {
        [w] => match &w.kind {
            IssueKind::MissingBars {
                missing,
                first_missing,
                ..
            } => {
                assert_eq!(*missing, 4);
                assert_eq!(first_missing.to_string(), "2025-11-24 09:17:00");
            }
            other => panic!("unexpected warning {other:?}"),
        },
        other => panic!("expected one warning, got {other:?}"),
    }
}

#[test]
fn empty_and_unreadable_sources_fail() {
    let errs = errors(H);
    assert!(matches!(errs[..], [(_, IssueKind::NoData)]));

    let err = SessionLoader::new(SessionConfig::default())
        .csv_file("/definitely/not/here.csv")
        .load()
        .unwrap_err();
    assert!(matches!(err.issues[0].kind, IssueKind::Io(_)));
}

#[test]
fn explicit_date_is_enforced() {
    let csv = format!("{H}2025-11-24 09:15:00,NIFTY,,,,25990,25999,25985,25996,,\n");
    let err = SessionLoader::new(SessionConfig::default())
        .date(Date::from_ymd(2025, 11, 25).unwrap())
        .csv_reader("test.csv", std::io::Cursor::new(csv))
        .load()
        .unwrap_err();
    assert!(matches!(err.issues[0].kind, IssueKind::WrongDate { .. }));
}

#[test]
fn invalid_config_is_rejected() {
    let config = SessionConfig {
        bar_interval_secs: 7 * 60,
        ..SessionConfig::default()
    };
    let err = SessionLoader::new(config).load().unwrap_err();
    assert!(matches!(err.issues[0].kind, IssueKind::InvalidConfig(_)));
}

#[test]
fn error_list_is_capped() {
    let mut csv = String::from(H);
    for _ in 0..500 {
        csv.push_str("bad,NIFTY,,,,1,1,1,1,,\n");
    }
    let err = load(&csv).unwrap_err();
    assert_eq!(err.error_count, 500);
    assert_eq!(err.errors().count(), LoadError::MAX_STORED);
    assert!(err.to_string().contains("and 300 more"));
}

#[test]
fn comment_lines_are_skipped() {
    let csv = format!(
        "# synthetic data\n{H}# a note between rows\n2025-11-24 09:15:00,NIFTY,,,,25990,25999,25985,25996,,\n"
    );
    assert_eq!(load(&csv).unwrap().bar_count(), 1);
}

#[test]
fn bundled_example_data_is_valid() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/examples/data/synthetic-2025-11-24.csv"
    );
    let data = SessionLoader::new(SessionConfig::default())
        .csv_file(path)
        .load()
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(data.bar_count(), 747);
    assert_eq!(data.warnings().len(), 1, "the 13:00 gap is deliberate");
}
