//! Loading and validating one session of historical data from CSV.
//!
//! # CSV format
//!
//! One header row, then one row per bar. Column order does not matter and
//! extra columns are ignored. Header names are case-insensitive. Lines starting
//! with `#` are comments and are skipped.
//!
//! | Column | Required | Aliases | Example |
//! |---|---|---|---|
//! | `timestamp` | yes | `datetime`, `date_time` | `2025-11-24 09:15:00` (bar **opening** time, IST) |
//! | `underlying` | yes | `symbol` | `NIFTY` |
//! | `open`, `high`, `low`, `close` | yes | | `120.05` |
//! | `expiry` | options | `expiry_date` | `2025-11-25` or `25-Nov-2025` |
//! | `strike` | options | `strike_price` | `26000` |
//! | `option_type` | options | `right`, `opt_type` | `CE` / `PE` |
//! | `volume` | no | `vol` | `184000` |
//! | `oi` | no | `open_interest` | `5230000` |
//!
//! A row with empty `expiry`, `strike` and `option_type` is an index row.
//! A row with all three is an option row. Anything in between is an error.
//!
//! # What happens when a check fails
//!
//! * **Errors** (bad timestamps, impossible prices, unknown instruments,
//!   duplicates, expired contracts, rows from another date): loading fails and
//!   every problem is reported with its file and line.
//! * **Warnings** (rows outside market hours, missing minutes): loading
//!   succeeds, the rows outside hours are dropped, and nothing is invented to
//!   fill gaps. Warnings are kept on [`SessionData::warnings`].

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::bar::{Bar, SessionConfig};
use crate::fingerprint::{Fingerprint, Fnv};
use crate::instrument::{Instrument, InstrumentId, OptionKind};
use crate::price::Price;
use crate::time::{Date, Timestamp};

/// How serious an [`Issue`] is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    /// Loading continues; the problem is reported.
    Warning,
    /// Loading fails.
    Error,
}

impl fmt::Display for Severity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Severity::Warning => "warning",
            Severity::Error => "error",
        })
    }
}

/// What is wrong with the data.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum IssueKind {
    /// The session configuration is invalid.
    InvalidConfig(String),
    /// A file could not be opened or read.
    Io(String),
    /// The CSV itself is malformed.
    Csv(String),
    /// A required column is absent.
    MissingColumn(&'static str),
    /// The timestamp could not be parsed.
    BadTimestamp(String),
    /// A price could not be parsed.
    BadPrice {
        /// Column name.
        field: &'static str,
        /// The raw value.
        value: String,
    },
    /// A price is zero or negative.
    NonPositivePrice {
        /// Column name.
        field: &'static str,
    },
    /// High/low do not contain open/close.
    InconsistentOhlc,
    /// An option price is not a multiple of the tick size.
    OffTick {
        /// Column name.
        field: &'static str,
        /// The price.
        price: Price,
        /// The tick size.
        tick: Price,
    },
    /// Volume or open interest is not a whole non-negative number.
    BadCount {
        /// Column name.
        field: &'static str,
        /// The raw value.
        value: String,
    },
    /// The instrument could not be identified.
    BadInstrument(String),
    /// The option expired before the session date.
    ExpiredContract {
        /// The expiry date.
        expiry: Date,
    },
    /// The timestamp is not on a bar boundary.
    MisalignedTimestamp {
        /// The timestamp.
        time: Timestamp,
    },
    /// The row belongs to a different date from the session.
    WrongDate {
        /// The session date.
        expected: Date,
        /// The row's date.
        found: Date,
    },
    /// Another row already has this instrument and timestamp.
    Duplicate {
        /// Where the first row was.
        first: String,
    },
    /// No usable rows were found.
    NoData,
    /// The row is outside market hours and was dropped.
    OutsideMarketHours {
        /// The timestamp.
        time: Timestamp,
    },
    /// Some minutes have no bar for this instrument. Nothing was filled in.
    MissingBars {
        /// The instrument.
        instrument: String,
        /// How many bars are missing between the instrument's first and last bar.
        missing: u32,
        /// The first missing bar's opening time.
        first_missing: Timestamp,
    },
}

impl IssueKind {
    /// Whether this is an error or a warning.
    pub fn severity(&self) -> Severity {
        match self {
            IssueKind::OutsideMarketHours { .. } | IssueKind::MissingBars { .. } => {
                Severity::Warning
            }
            _ => Severity::Error,
        }
    }
}

impl fmt::Display for IssueKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            IssueKind::InvalidConfig(m) => write!(f, "invalid session config: {m}"),
            IssueKind::Io(m) => write!(f, "cannot read file: {m}"),
            IssueKind::Csv(m) => write!(f, "malformed CSV: {m}"),
            IssueKind::MissingColumn(c) => write!(f, "missing required column '{c}'"),
            IssueKind::BadTimestamp(v) => write!(f, "cannot parse timestamp '{v}'"),
            IssueKind::BadPrice { field, value } => write!(f, "cannot parse {field} '{value}'"),
            IssueKind::NonPositivePrice { field } => write!(f, "{field} must be positive"),
            IssueKind::InconsistentOhlc => {
                f.write_str("high/low do not contain open and close (need low <= open, close <= high)")
            }
            IssueKind::OffTick { field, price, tick } => {
                write!(f, "{field} {price} is not a multiple of the tick size {tick}")
            }
            IssueKind::BadCount { field, value } => {
                write!(f, "{field} '{value}' is not a whole non-negative number")
            }
            IssueKind::BadInstrument(m) => write!(f, "cannot identify instrument: {m}"),
            IssueKind::ExpiredContract { expiry } => {
                write!(f, "option expired on {expiry}, before the session date")
            }
            IssueKind::MisalignedTimestamp { time } => {
                write!(f, "timestamp {time} is not on a bar boundary")
            }
            IssueKind::WrongDate { expected, found } => {
                write!(f, "row is dated {found} but the session is {expected}")
            }
            IssueKind::Duplicate { first } => {
                write!(f, "duplicate bar for this instrument and time (first seen at {first})")
            }
            IssueKind::NoData => f.write_str("no bars inside market hours"),
            IssueKind::OutsideMarketHours { time } => {
                write!(f, "{time} is outside market hours; row dropped")
            }
            IssueKind::MissingBars {
                instrument,
                missing,
                first_missing,
            } => write!(
                f,
                "{instrument}: {missing} bar(s) missing, first at {first_missing}; gaps are not filled"
            ),
        }
    }
}

/// A problem found while loading, with where it was found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Issue {
    /// What is wrong.
    pub kind: IssueKind,
    /// The source name (usually a file path), if any.
    pub source: Option<String>,
    /// The 1-based line number in the source, if any.
    pub line: Option<u64>,
}

impl Issue {
    /// Whether this is an error or a warning.
    pub fn severity(&self) -> Severity {
        self.kind.severity()
    }
}

impl fmt::Display for Issue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (&self.source, self.line) {
            (Some(s), Some(l)) => write!(f, "{s}:{l}: ")?,
            (Some(s), None) => write!(f, "{s}: ")?,
            _ => {}
        }
        write!(f, "{}: {}", self.severity(), self.kind)
    }
}

/// Loading failed. Lists every error found (up to a cap) and any warnings.
#[derive(Clone, Debug)]
pub struct LoadError {
    /// Errors and warnings, in the order found. At most [`LoadError::MAX_STORED`] errors are kept.
    pub issues: Vec<Issue>,
    /// Total number of errors found, including any not stored.
    pub error_count: usize,
}

impl LoadError {
    /// The most errors kept in [`LoadError::issues`].
    pub const MAX_STORED: usize = 200;

    /// Only the errors.
    pub fn errors(&self) -> impl Iterator<Item = &Issue> {
        self.issues
            .iter()
            .filter(|i| i.severity() == Severity::Error)
    }
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "market data rejected: {} error(s)", self.error_count)?;
        for issue in self.errors() {
            write!(f, "\n  {issue}")?;
        }
        let stored = self.errors().count();
        if self.error_count > stored {
            write!(f, "\n  ... and {} more", self.error_count - stored)?;
        }
        Ok(())
    }
}

impl std::error::Error for LoadError {}

/// A validated, sorted session of bars, ready to replay.
#[derive(Clone, Debug)]
pub struct SessionData {
    pub(crate) date: Date,
    pub(crate) config: SessionConfig,
    pub(crate) instruments: Vec<Instrument>,
    pub(crate) ids: BTreeMap<Instrument, InstrumentId>,
    /// Bars per instrument (indexed by id), sorted by start time.
    pub(crate) bars: Vec<Vec<Bar>>,
    pub(crate) warnings: Vec<Issue>,
}

impl SessionData {
    /// The trading date.
    pub fn date(&self) -> Date {
        self.date
    }

    /// The configuration the data was validated against.
    pub fn config(&self) -> &SessionConfig {
        &self.config
    }

    /// Every instrument in the session, in id order.
    pub fn instruments(&self) -> &[Instrument] {
        &self.instruments
    }

    /// The id of an instrument, if it is in the session.
    pub fn id_of(&self, instrument: &Instrument) -> Option<InstrumentId> {
        self.ids.get(instrument).copied()
    }

    /// All of the day's bars for an instrument.
    ///
    /// This is the **whole day**, including the future relative to any replay
    /// clock. Strategies never get this; they see only closed bars through
    /// [`crate::Context`].
    pub fn bars(&self, instrument: &Instrument) -> &[Bar] {
        self.id_of(instrument)
            .map_or(&[], |id| self.bars[id.idx()].as_slice())
    }

    /// Total number of bars.
    pub fn bar_count(&self) -> usize {
        self.bars.iter().map(Vec::len).sum()
    }

    /// Warnings found while loading.
    pub fn warnings(&self) -> &[Issue] {
        &self.warnings
    }

    /// A stable digest of the data. Independent of row order and of how the
    /// rows were split across files.
    pub fn fingerprint(&self) -> Fingerprint {
        let mut h = Fnv::new();
        h.i64(i64::from(self.date.days_since_epoch()));
        for (inst, bars) in self.instruments.iter().zip(&self.bars) {
            h.str(&inst.to_string());
            h.u64(bars.len() as u64);
            for b in bars {
                h.i64(b.start.secs_since_epoch_ist());
                for p in [b.open, b.high, b.low, b.close] {
                    h.i64(p.paise());
                }
                h.u64(b.volume);
                h.u64(u64::from(b.open_interest.is_some()));
                h.u64(b.open_interest.unwrap_or(0));
            }
        }
        h.finish()
    }
}

enum SourceKind {
    File(PathBuf),
    Reader(Box<dyn Read>),
}

struct Source {
    name: String,
    kind: SourceKind,
}

/// Builds a [`SessionData`] from one or more CSV sources.
///
/// ```no_run
/// use fno_replay::{SessionConfig, SessionLoader};
///
/// let data = SessionLoader::new(SessionConfig::default())
///     .csv_file("data/nifty-index.csv")
///     .csv_file("data/nifty-options.csv")
///     .load()?;
/// println!("{} bars on {}", data.bar_count(), data.date());
/// # Ok::<(), fno_replay::LoadError>(())
/// ```
pub struct SessionLoader {
    config: SessionConfig,
    date: Option<Date>,
    sources: Vec<Source>,
}

impl SessionLoader {
    /// A loader with the given configuration.
    pub fn new(config: SessionConfig) -> SessionLoader {
        SessionLoader {
            config,
            date: None,
            sources: Vec::new(),
        }
    }

    /// Requires every row to be on this date. Without it, the date of the
    /// first row read is used.
    pub fn date(mut self, date: Date) -> SessionLoader {
        self.date = Some(date);
        self
    }

    /// Adds a CSV file.
    pub fn csv_file(mut self, path: impl AsRef<Path>) -> SessionLoader {
        let path = path.as_ref();
        self.sources.push(Source {
            name: path.display().to_string(),
            kind: SourceKind::File(path.to_path_buf()),
        });
        self
    }

    /// Adds CSV from any reader. `name` is used in error messages.
    pub fn csv_reader(
        mut self,
        name: impl Into<String>,
        reader: impl Read + 'static,
    ) -> SessionLoader {
        self.sources.push(Source {
            name: name.into(),
            kind: SourceKind::Reader(Box::new(reader)),
        });
        self
    }

    /// Reads and validates every source.
    pub fn load(self) -> Result<SessionData, LoadError> {
        let mut st = LoadState::new(self.config, self.date);
        if let Err(m) = self.config.check() {
            st.report(IssueKind::InvalidConfig(m), None, None);
            return Err(st.into_error());
        }
        for source in self.sources {
            st.read_source(source);
        }
        st.finish()
    }
}

struct Columns {
    timestamp: usize,
    underlying: usize,
    open: usize,
    high: usize,
    low: usize,
    close: usize,
    expiry: Option<usize>,
    strike: Option<usize>,
    option_type: Option<usize>,
    volume: Option<usize>,
    oi: Option<usize>,
}

impl Columns {
    fn find(headers: &csv::StringRecord) -> Result<Columns, Vec<&'static str>> {
        let names: Vec<String> = headers
            .iter()
            .map(|h| h.trim().trim_start_matches('\u{feff}').to_ascii_lowercase())
            .collect();
        let find = |aliases: &[&str]| names.iter().position(|n| aliases.contains(&n.as_str()));
        let mut missing = Vec::new();
        let mut req = |canonical: &'static str, aliases: &[&str]| {
            let found = find(aliases);
            if found.is_none() {
                missing.push(canonical);
            }
            found.unwrap_or(0)
        };
        let cols = Columns {
            timestamp: req("timestamp", &["timestamp", "datetime", "date_time"]),
            underlying: req("underlying", &["underlying", "symbol"]),
            open: req("open", &["open"]),
            high: req("high", &["high"]),
            low: req("low", &["low"]),
            close: req("close", &["close"]),
            expiry: find(&["expiry", "expiry_date"]),
            strike: find(&["strike", "strike_price"]),
            option_type: find(&["option_type", "right", "opt_type"]),
            volume: find(&["volume", "vol"]),
            oi: find(&["oi", "open_interest"]),
        };
        if missing.is_empty() {
            Ok(cols)
        } else {
            Err(missing)
        }
    }
}

struct Row {
    instrument: Instrument,
    start: Timestamp,
    open: Price,
    high: Price,
    low: Price,
    close: Price,
    volume: u64,
    oi: Option<u64>,
    location: String,
}

struct LoadState {
    config: SessionConfig,
    date: Option<Date>,
    rows: Vec<Row>,
    seen: HashMap<(Instrument, Timestamp), String>,
    issues: Vec<Issue>,
    warnings: Vec<Issue>,
    error_count: usize,
}

impl LoadState {
    fn new(config: SessionConfig, date: Option<Date>) -> LoadState {
        LoadState {
            config,
            date,
            rows: Vec::new(),
            seen: HashMap::new(),
            issues: Vec::new(),
            warnings: Vec::new(),
            error_count: 0,
        }
    }

    fn report(&mut self, kind: IssueKind, source: Option<&str>, line: Option<u64>) {
        let issue = Issue {
            kind,
            source: source.map(str::to_owned),
            line,
        };
        if issue.severity() == Severity::Error {
            self.error_count += 1;
            if self.error_count <= LoadError::MAX_STORED {
                self.issues.push(issue);
            }
        } else {
            self.warnings.push(issue);
        }
    }

    fn read_source(&mut self, source: Source) {
        let name = source.name;
        let reader: Box<dyn Read> = match source.kind {
            SourceKind::File(path) => match File::open(&path) {
                Ok(f) => Box::new(f),
                Err(e) => {
                    self.report(IssueKind::Io(e.to_string()), Some(&name), None);
                    return;
                }
            },
            SourceKind::Reader(r) => r,
        };
        let mut rdr = csv::ReaderBuilder::new()
            .trim(csv::Trim::All)
            .comment(Some(b'#'))
            .from_reader(reader);
        let headers = match rdr.headers() {
            Ok(h) => h.clone(),
            Err(e) => {
                self.report(IssueKind::Csv(e.to_string()), Some(&name), Some(1));
                return;
            }
        };
        let cols = match Columns::find(&headers) {
            Ok(c) => c,
            Err(missing) => {
                for m in missing {
                    self.report(IssueKind::MissingColumn(m), Some(&name), Some(1));
                }
                return;
            }
        };
        for result in rdr.records() {
            let record = match result {
                Ok(r) => r,
                Err(e) => {
                    let line = e.position().map(csv::Position::line);
                    self.report(IssueKind::Csv(e.to_string()), Some(&name), line);
                    continue;
                }
            };
            let line = record.position().map_or(0, csv::Position::line);
            match parse_row(&record, &cols, &self.config) {
                Ok(mut row) => {
                    row.location = format!("{name}:{line}");
                    self.accept(row, &name, line);
                }
                Err(kinds) => {
                    for k in kinds {
                        self.report(k, Some(&name), Some(line));
                    }
                }
            }
        }
    }

    fn accept(&mut self, row: Row, name: &str, line: u64) {
        let here = (Some(name), Some(line));
        let row_date = row.start.date();
        let date = *self.date.get_or_insert(row_date);
        if row_date != date {
            self.report(
                IssueKind::WrongDate {
                    expected: date,
                    found: row_date,
                },
                here.0,
                here.1,
            );
            return;
        }
        let tod = row.start.time_of_day();
        if tod < self.config.market_open || tod >= self.config.market_close {
            self.report(
                IssueKind::OutsideMarketHours { time: row.start },
                here.0,
                here.1,
            );
            return;
        }
        if (tod.secs() - self.config.market_open.secs()) % self.config.bar_interval_secs != 0 {
            self.report(
                IssueKind::MisalignedTimestamp { time: row.start },
                here.0,
                here.1,
            );
            return;
        }
        if let Instrument::Option { expiry, .. } = &row.instrument {
            if *expiry < date {
                self.report(
                    IssueKind::ExpiredContract { expiry: *expiry },
                    here.0,
                    here.1,
                );
                return;
            }
        }
        let key = (row.instrument.clone(), row.start);
        if let Some(first) = self.seen.get(&key) {
            let first = first.clone();
            self.report(IssueKind::Duplicate { first }, here.0, here.1);
            return;
        }
        self.seen.insert(key, row.location.clone());
        self.rows.push(row);
    }

    fn into_error(self) -> LoadError {
        let mut issues = self.issues;
        issues.extend(self.warnings);
        LoadError {
            issues,
            error_count: self.error_count,
        }
    }

    fn finish(mut self) -> Result<SessionData, LoadError> {
        if self.error_count == 0 && self.rows.is_empty() {
            self.report(IssueKind::NoData, None, None);
        }
        if self.error_count > 0 {
            return Err(self.into_error());
        }
        let date = self.date.expect("a date is set once any row is accepted");

        let set: BTreeSet<Instrument> = self.rows.iter().map(|r| r.instrument.clone()).collect();
        let instruments: Vec<Instrument> = set.into_iter().collect();
        let ids: BTreeMap<Instrument, InstrumentId> = instruments
            .iter()
            .enumerate()
            .map(|(i, inst)| {
                let id = u32::try_from(i).expect("fewer than 2^32 instruments");
                (inst.clone(), InstrumentId(id))
            })
            .collect();

        let mut bars: Vec<Vec<Bar>> = vec![Vec::new(); instruments.len()];
        for r in self.rows {
            let id = ids[&r.instrument];
            bars[id.idx()].push(Bar {
                instrument: id,
                start: r.start,
                open: r.open,
                high: r.high,
                low: r.low,
                close: r.close,
                volume: r.volume,
                open_interest: r.oi,
            });
        }
        let interval = i64::from(self.config.bar_interval_secs);
        for (inst, series) in instruments.iter().zip(bars.iter_mut()) {
            series.sort_by_key(|b| b.start);
            let mut missing: u32 = 0;
            let mut first_missing = None;
            for pair in series.windows(2) {
                let gap = (pair[1].start.secs_since_epoch_ist()
                    - pair[0].start.secs_since_epoch_ist())
                    / interval
                    - 1;
                if gap > 0 {
                    missing += u32::try_from(gap).unwrap_or(u32::MAX);
                    first_missing
                        .get_or_insert(pair[0].start.plus_secs(self.config.bar_interval_secs));
                }
            }
            if let Some(first_missing) = first_missing {
                self.warnings.push(Issue {
                    kind: IssueKind::MissingBars {
                        instrument: inst.to_string(),
                        missing,
                        first_missing,
                    },
                    source: None,
                    line: None,
                });
            }
        }

        Ok(SessionData {
            date,
            config: self.config,
            instruments,
            ids,
            bars,
            warnings: self.warnings,
        })
    }
}

fn parse_row(
    rec: &csv::StringRecord,
    cols: &Columns,
    config: &SessionConfig,
) -> Result<Row, Vec<IssueKind>> {
    let get = |i: usize| rec.get(i).unwrap_or("");
    let opt = |i: Option<usize>| i.map_or("", get);
    let mut errs = Vec::new();

    let ts_raw = get(cols.timestamp);
    let start = Timestamp::parse(ts_raw);
    if start.is_none() {
        errs.push(IssueKind::BadTimestamp(ts_raw.to_owned()));
    }

    let mut price = |field: &'static str, idx: usize| {
        let raw = get(idx);
        match Price::parse(raw) {
            Ok(p) if p.paise() > 0 => Some(p),
            Ok(_) => {
                errs.push(IssueKind::NonPositivePrice { field });
                None
            }
            Err(_) => {
                errs.push(IssueKind::BadPrice {
                    field,
                    value: raw.to_owned(),
                });
                None
            }
        }
    };
    let open = price("open", cols.open);
    let high = price("high", cols.high);
    let low = price("low", cols.low);
    let close = price("close", cols.close);

    if let (Some(o), Some(h), Some(l), Some(c)) = (open, high, low, close) {
        if l > h || h < o.max(c) || l > o.min(c) {
            errs.push(IssueKind::InconsistentOhlc);
        }
    }

    let instrument = match parse_instrument(
        get(cols.underlying),
        opt(cols.expiry),
        opt(cols.strike),
        opt(cols.option_type),
    ) {
        Ok(i) => Some(i),
        Err(m) => {
            errs.push(IssueKind::BadInstrument(m));
            None
        }
    };

    if instrument.as_ref().is_some_and(Instrument::is_option) {
        let tick = config.option_tick;
        for (field, p) in [
            ("open", open),
            ("high", high),
            ("low", low),
            ("close", close),
        ] {
            if let Some(p) = p {
                if !p.is_multiple_of(tick) {
                    errs.push(IssueKind::OffTick {
                        field,
                        price: p,
                        tick,
                    });
                }
            }
        }
    }

    let mut count = |field: &'static str, raw: &str| -> Option<u64> {
        if raw.is_empty() {
            return None;
        }
        match raw.parse::<u64>() {
            Ok(v) => Some(v),
            Err(_) => {
                errs.push(IssueKind::BadCount {
                    field,
                    value: raw.to_owned(),
                });
                None
            }
        }
    };
    let volume = count("volume", opt(cols.volume)).unwrap_or(0);
    let oi = count("oi", opt(cols.oi));

    match (start, instrument, open, high, low, close) {
        (Some(start), Some(instrument), Some(open), Some(high), Some(low), Some(close))
            if errs.is_empty() =>
        {
            Ok(Row {
                instrument,
                start,
                open,
                high,
                low,
                close,
                volume,
                oi,
                location: String::new(),
            })
        }
        _ => Err(errs),
    }
}

fn parse_instrument(
    underlying: &str,
    expiry: &str,
    strike: &str,
    option_type: &str,
) -> Result<Instrument, String> {
    if underlying.is_empty() {
        return Err("empty underlying/symbol".into());
    }
    let present = [
        !expiry.is_empty(),
        !strike.is_empty(),
        !option_type.is_empty(),
    ];
    if present == [false; 3] {
        return Ok(Instrument::index(underlying));
    }
    if present != [true; 3] {
        return Err("option rows need expiry, strike and option_type; some are empty".into());
    }
    let expiry = Date::parse(expiry).ok_or_else(|| format!("bad expiry '{expiry}'"))?;
    let strike_p = Price::parse(strike).map_err(|_| format!("bad strike '{strike}'"))?;
    if strike_p.paise() <= 0 {
        return Err(format!("strike must be positive, got '{strike}'"));
    }
    let kind = OptionKind::parse(option_type)
        .ok_or_else(|| format!("bad option_type '{option_type}' (expected CE or PE)"))?;
    Ok(Instrument::option(underlying, expiry, strike_p, kind))
}
