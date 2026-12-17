//! Running one strategy over many days, honestly.
//!
//! A single day proves nothing: tune a rule until one day looks good and you
//! have only fitted that day's noise. A [`Study`] guards against that in
//! three ways.
//!
//! 1. **Practice and test days.** The days are split by date. The **practice
//!    days** come first; tune on them as much as you like. The **test days**
//!    are the most recent days and stay **locked**: the strategy is not even
//!    run on them until you call [`Study::open_test_days`]. Open them once,
//!    when the strategy is finished. If it does well on practice days and
//!    badly on test days, it was tuned to noise.
//! 2. **Counting attempts.** With [`Study::attempt_record`], every different
//!    strategy version run on the same practice days is written to a small
//!    text file. The report says which attempt this is. A good result after
//!    40 tries means far less than the same result on the first try.
//!    Re-running an unchanged strategy does not count again. The record is an
//!    honesty aid, not a lock: deleting the file resets the count.
//! 3. **A luck check.** It asks: if each day's win or loss had a random sign,
//!    how often would the total be at least this good? That chance is
//!    multiplied by the number of attempts. Below 5% the result *passes*;
//!    otherwise it *could easily be luck*. Passing is not proof: it only
//!    means luck is not the easiest explanation. See [`LuckCheck`].
//!
//! # Rules
//!
//! * Every day starts with fresh cash ([`crate::ReplayConfig::starting_cash`]).
//!   Positions are **not** carried overnight; anything still held at the
//!   close is valued at the last price, as in a single-day replay. Square off
//!   in `on_session_end` for clean numbers.
//! * A new strategy value is made for each day, so nothing a strategy
//!   remembers leaks from one day into the next.
//! * Results are deterministic: the same days, strategy and settings give
//!   the same [`StudyReport::fingerprint`] on every machine.

use std::fmt;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use crate::bar::SessionConfig;
use crate::book::ReplayConfig;
use crate::data::{LoadError, SessionData, SessionLoader};
use crate::fingerprint::{Fingerprint, Fnv};
use crate::price::Price;
use crate::replay::Replay;
use crate::report::{bool_text, end_arr, end_obj, key, kv_money, kv_raw, kv_str};
use crate::strategy::Strategy;
use crate::time::Date;

/// Which days are set aside as locked test days.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Holdout {
    /// No test days: every day is a practice day.
    None,
    /// The last `n` days.
    LastDays(u32),
    /// The last `p` percent of days, rounded up. Default: 20%.
    LastPercent(u32),
    /// Every day on or after this date.
    From(Date),
}

impl Default for Holdout {
    fn default() -> Holdout {
        Holdout::LastPercent(20)
    }
}

/// Something that stopped a study.
#[derive(Debug)]
#[non_exhaustive]
pub enum StudyError {
    /// No days were given, or the folder has no `.csv` files.
    NoDays,
    /// Two days have the same date.
    DuplicateDate {
        /// The repeated date.
        date: Date,
    },
    /// The test days would leave no practice days.
    NoPracticeDays,
    /// A day's file could not be loaded.
    Load {
        /// The file.
        path: PathBuf,
        /// What was wrong with it.
        error: LoadError,
    },
    /// A day's file changed after the study was set up.
    DataChanged {
        /// The file.
        path: PathBuf,
    },
    /// Reading a folder or the attempt record failed.
    Io {
        /// The path involved.
        path: PathBuf,
        /// The system's message.
        message: String,
    },
    /// The attempt record has a line this version cannot read.
    BadAttemptRecord {
        /// The record file.
        path: PathBuf,
        /// Line number, from 1.
        line: usize,
    },
}

impl fmt::Display for StudyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StudyError::NoDays => f.write_str("no trading days to study"),
            StudyError::DuplicateDate { date } => write!(f, "two days have the date {date}"),
            StudyError::NoPracticeDays => {
                f.write_str("the test days would leave no practice days; set aside fewer")
            }
            StudyError::Load { path, error } => write!(f, "{}: {error}", path.display()),
            StudyError::DataChanged { path } => write!(
                f,
                "{} changed after the study was set up; set it up again",
                path.display()
            ),
            StudyError::Io { path, message } => write!(f, "{}: {message}", path.display()),
            StudyError::BadAttemptRecord { path, line } => write!(
                f,
                "{}:{line}: not an fno-replay attempt record line",
                path.display()
            ),
        }
    }
}

impl std::error::Error for StudyError {}

fn io_error(path: &Path, e: std::io::Error) -> StudyError {
    StudyError::Io {
        path: path.to_path_buf(),
        message: e.to_string(),
    }
}

#[derive(Clone, Debug)]
enum Source {
    Memory(Box<SessionData>),
    File(PathBuf, SessionConfig),
}

#[derive(Clone, Debug)]
struct Day {
    date: Date,
    data: Fingerprint,
    source: Source,
}

impl Day {
    fn load(&self) -> Result<SessionData, StudyError> {
        match &self.source {
            Source::Memory(d) => Ok((**d).clone()),
            Source::File(path, config) => {
                let data = load_file(path, *config)?;
                if data.fingerprint() != self.data {
                    return Err(StudyError::DataChanged { path: path.clone() });
                }
                Ok(data)
            }
        }
    }
}

fn load_file(path: &Path, config: SessionConfig) -> Result<SessionData, StudyError> {
    SessionLoader::new(config)
        .csv_file(path)
        .load()
        .map_err(|error| StudyError::Load {
            path: path.to_path_buf(),
            error,
        })
}

/// One strategy, many days. See the [module docs](self).
#[derive(Clone, Debug)]
pub struct Study {
    days: Vec<Day>,
    config: ReplayConfig,
    holdout: Holdout,
    record: Option<PathBuf>,
    open_test_days: bool,
}

impl Study {
    /// A study over days already loaded. Order does not matter; days are
    /// sorted by date.
    pub fn new(days: Vec<SessionData>) -> Result<Study, StudyError> {
        Study::from_days(
            days.into_iter()
                .map(|d| Day {
                    date: d.date(),
                    data: d.fingerprint(),
                    source: Source::Memory(Box::new(d)),
                })
                .collect(),
        )
    }

    /// A study over every `.csv` file in a folder, one trading day per file.
    ///
    /// Every file is loaded and checked now, so data errors show up before
    /// anything runs. Days are loaded again, one at a time, when the study
    /// runs, so memory use stays at one day.
    pub fn load_dir(dir: impl AsRef<Path>, config: SessionConfig) -> Result<Study, StudyError> {
        let dir = dir.as_ref();
        let mut paths: Vec<PathBuf> = fs::read_dir(dir)
            .map_err(|e| io_error(dir, e))?
            .map(|entry| entry.map(|e| e.path()).map_err(|e| io_error(dir, e)))
            .collect::<Result<_, _>>()?;
        paths.retain(|p| {
            p.is_file() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("csv"))
        });
        paths.sort();
        let mut days = Vec::with_capacity(paths.len());
        for path in paths {
            let data = load_file(&path, config)?;
            days.push(Day {
                date: data.date(),
                data: data.fingerprint(),
                source: Source::File(path, config),
            });
        }
        Study::from_days(days)
    }

    fn from_days(mut days: Vec<Day>) -> Result<Study, StudyError> {
        if days.is_empty() {
            return Err(StudyError::NoDays);
        }
        days.sort_by_key(|d| d.date);
        if let Some(w) = days.windows(2).find(|w| w[0].date == w[1].date) {
            return Err(StudyError::DuplicateDate { date: w[0].date });
        }
        Ok(Study {
            days,
            config: ReplayConfig::default(),
            holdout: Holdout::default(),
            record: None,
            open_test_days: false,
        })
    }

    /// Account and charge settings for every day.
    pub fn config(mut self, config: ReplayConfig) -> Study {
        self.config = config;
        self
    }

    /// Which days to lock away as test days. Default: the last 20%.
    pub fn holdout(mut self, holdout: Holdout) -> Study {
        self.holdout = holdout;
        self
    }

    /// Count attempts in this file. It is created if missing, and one line
    /// is added for each new strategy version.
    pub fn attempt_record(mut self, path: impl Into<PathBuf>) -> Study {
        self.record = Some(path.into());
        self
    }

    /// Also run the strategy on the test days and report them. Do this once,
    /// when the strategy is finished: every opening is written to the
    /// attempt record, and the report warns when test days have been looked
    /// at by more than one version.
    pub fn open_test_days(mut self) -> Study {
        self.open_test_days = true;
        self
    }

    /// Index of the first test day.
    fn split(&self) -> Result<usize, StudyError> {
        let n = self.days.len();
        let test = match self.holdout {
            Holdout::None => 0,
            Holdout::LastDays(k) => usize::try_from(k).unwrap_or(usize::MAX).min(n),
            Holdout::LastPercent(p) => (n * p.min(100) as usize).div_ceil(100),
            Holdout::From(date) => self.days.iter().filter(|d| d.date >= date).count(),
        };
        if test >= n {
            return Err(StudyError::NoPracticeDays);
        }
        Ok(n - test)
    }

    /// Dates of the practice days, oldest first.
    pub fn practice_days(&self) -> Result<Vec<Date>, StudyError> {
        Ok(self.days[..self.split()?].iter().map(|d| d.date).collect())
    }

    /// Dates of the test days, oldest first.
    pub fn test_days(&self) -> Result<Vec<Date>, StudyError> {
        Ok(self.days[self.split()?..].iter().map(|d| d.date).collect())
    }

    /// Runs the strategy on every practice day, and on the test days if they
    /// are open. `make` is called once per day for a fresh strategy.
    pub fn run<S, F>(&self, mut make: F) -> Result<StudyReport, StudyError>
    where
        S: Strategy,
        F: FnMut(Date) -> S,
    {
        let split = self.split()?;
        let mut run_days = |days: &[Day]| -> Result<Vec<DayResult>, StudyError> {
            days.iter()
                .map(|day| {
                    let data = day.load()?;
                    let result = Replay::with_config(data, self.config).run(&mut make(day.date));
                    let s = &result.summary;
                    Ok(DayResult {
                        date: day.date,
                        completed: result.completed,
                        fills: result.fills.len(),
                        gross_pnl: s.gross_pnl,
                        charges: s.charges.total(),
                        net_pnl: s.net_pnl,
                        max_drawdown: s.max_drawdown,
                        charges_included: s.charges_included,
                        warnings: result.warnings.len(),
                        fingerprint: result.fingerprint(),
                    })
                })
                .collect()
        };

        let practice_days = run_days(&self.days[..split])?;
        let test_days = if self.open_test_days && split < self.days.len() {
            Some(run_days(&self.days[split..])?)
        } else {
            None
        };

        let mut h = Fnv::new();
        for d in &self.days[..split] {
            h.u64(d.data.0);
        }
        let dataset = h.finish();
        let mut h = Fnv::new();
        for d in &practice_days {
            h.u64(d.fingerprint.0);
        }
        let strategy = h.finish();

        let attempts = match &self.record {
            Some(path) => Some(record_attempt(
                path,
                dataset,
                strategy,
                test_days.is_some(),
            )?),
            None => None,
        };
        let tries = attempts.as_ref().map_or(1, |a| a.number);
        let openings = attempts.as_ref().map_or(1, |a| a.test_openings.max(1));

        let practice = Period::new(practice_days, tries);
        let test = match test_days {
            Some(days) => TestDays::Open(Period::new(days, openings)),
            None if split < self.days.len() => TestDays::Locked {
                days: self.days.len() - split,
                first: self.days[split].date,
                last: self.days[self.days.len() - 1].date,
            },
            None => TestDays::NotSetAside,
        };
        Ok(StudyReport {
            config: self.config,
            practice,
            test,
            attempts,
            dataset,
            strategy,
        })
    }
}

/// One day of a study.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DayResult {
    /// The trading date.
    pub date: Date,
    /// True if the day ran to the close.
    pub completed: bool,
    /// Trades made.
    pub fills: usize,
    /// Profit or loss before charges.
    pub gross_pnl: Price,
    /// Total charges.
    pub charges: Price,
    /// Profit or loss after charges.
    pub net_pnl: Price,
    /// Largest fall in account value during the day.
    pub max_drawdown: Price,
    /// False if no charge rates apply to this date.
    pub charges_included: bool,
    /// Data warnings for the day (for example, missing minutes).
    pub warnings: usize,
    /// The day's [`crate::ReplayResult::fingerprint`].
    pub fingerprint: Fingerprint,
}

/// A run of days and its totals.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Period {
    /// Each day, oldest first.
    pub days: Vec<DayResult>,
    /// Totals over those days.
    pub summary: PeriodSummary,
}

impl Period {
    fn new(days: Vec<DayResult>, attempts: u32) -> Period {
        let summary = PeriodSummary::new(&days, attempts);
        Period { days, summary }
    }
}

/// Totals over a run of days.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PeriodSummary {
    /// Number of days.
    pub days: usize,
    /// Days with a profit after charges.
    pub winning_days: usize,
    /// Days with a loss after charges.
    pub losing_days: usize,
    /// Days with exactly zero (usually: no trades).
    pub flat_days: usize,
    /// Days that made at least one trade.
    pub trading_days: usize,
    /// Profit or loss before charges.
    pub gross_pnl: Price,
    /// Total charges.
    pub charges: Price,
    /// Profit or loss after charges.
    pub net_pnl: Price,
    /// Average profit or loss after charges per day, rounded toward zero.
    pub average_day: Price,
    /// Best day after charges (the earliest, if tied).
    pub best_day: (Date, Price),
    /// Worst day after charges (the earliest, if tied).
    pub worst_day: (Date, Price),
    /// Largest fall in total profit from a previous high, day by day.
    pub max_drawdown: Price,
    /// The day that fall reached its low.
    pub max_drawdown_on: Option<Date>,
    /// Largest fall inside any single day.
    pub worst_intraday_drawdown: Price,
    /// False if any day had no charge rates.
    pub charges_included: bool,
    /// Could this be luck?
    pub luck: LuckCheck,
}

impl PeriodSummary {
    fn new(days: &[DayResult], attempts: u32) -> PeriodSummary {
        let first = &days[0];
        let mut s = PeriodSummary {
            days: days.len(),
            winning_days: 0,
            losing_days: 0,
            flat_days: 0,
            trading_days: 0,
            gross_pnl: Price::ZERO,
            charges: Price::ZERO,
            net_pnl: Price::ZERO,
            average_day: Price::ZERO,
            best_day: (first.date, first.net_pnl),
            worst_day: (first.date, first.net_pnl),
            max_drawdown: Price::ZERO,
            max_drawdown_on: None,
            worst_intraday_drawdown: Price::ZERO,
            charges_included: days.iter().all(|d| d.charges_included),
            luck: LuckCheck::of(
                &days.iter().map(|d| d.net_pnl).collect::<Vec<_>>(),
                attempts,
            ),
        };
        let mut peak = Price::ZERO;
        for d in days {
            match d.net_pnl.paise() {
                x if x > 0 => s.winning_days += 1,
                x if x < 0 => s.losing_days += 1,
                _ => s.flat_days += 1,
            }
            if d.fills > 0 {
                s.trading_days += 1;
            }
            s.gross_pnl += d.gross_pnl;
            s.charges += d.charges;
            s.net_pnl += d.net_pnl;
            if d.net_pnl > s.best_day.1 {
                s.best_day = (d.date, d.net_pnl);
            }
            if d.net_pnl < s.worst_day.1 {
                s.worst_day = (d.date, d.net_pnl);
            }
            peak = peak.max(s.net_pnl);
            if peak - s.net_pnl > s.max_drawdown {
                s.max_drawdown = peak - s.net_pnl;
                s.max_drawdown_on = Some(d.date);
            }
            s.worst_intraday_drawdown = s.worst_intraday_drawdown.max(d.max_drawdown);
        }
        let n = i64::try_from(days.len()).expect("day count fits");
        s.average_day = Price::from_paise(s.net_pnl.paise() / n);
        s
    }
}

/// The answer of a [`LuckCheck`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Verdict {
    /// Fewer than [`LuckCheck::MIN_DAYS`] days: too few to say anything.
    TooFewDays,
    /// No profit after charges, so there is nothing to explain.
    NoProfit,
    /// A random pattern of wins and losses does this well too often.
    CouldBeLuck,
    /// A random pattern rarely does this well, even allowing for attempts.
    PassesCheck,
}

impl Verdict {
    /// A short stable code, e.g. `"could_be_luck"`.
    pub fn code(self) -> &'static str {
        match self {
            Verdict::TooFewDays => "too_few_days",
            Verdict::NoProfit => "no_profit",
            Verdict::CouldBeLuck => "could_be_luck",
            Verdict::PassesCheck => "passes_check",
        }
    }
}

/// Could the total profit be luck?
///
/// Each day's profit or loss after charges is kept, but its sign is flipped
/// at random, 10,000 times, with a fixed seed. `chance_permille` is how often
/// (per thousand) the flipped total is at least the real total.
/// `adjusted_permille` multiplies that by the number of attempts (capped at
/// 1000), because trying many versions makes a lucky one likely.
///
/// The test assumes days are independent. It says nothing about whether the
/// future will look like the past.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LuckCheck {
    /// Days tested.
    pub days: usize,
    /// Chance per thousand that random signs do at least as well.
    pub chance_permille: u32,
    /// Attempts allowed for.
    pub attempts: u32,
    /// `chance_permille × attempts`, at most 1000.
    pub adjusted_permille: u32,
    /// The answer.
    pub verdict: Verdict,
}

impl LuckCheck {
    /// Fewest days for a verdict.
    pub const MIN_DAYS: usize = 10;
    /// Random sign patterns tried.
    pub const TRIALS: u32 = 10_000;
    /// Highest adjusted chance (per thousand) that still passes: 5%.
    pub const PASS_PERMILLE: u32 = 50;

    /// Runs the check on daily profits after charges, allowing for
    /// `attempts` strategy versions tried.
    pub fn of(daily: &[Price], attempts: u32) -> LuckCheck {
        let attempts = attempts.max(1);
        let total: i64 = daily.iter().map(|p| p.paise()).sum();
        let mut check = LuckCheck {
            days: daily.len(),
            chance_permille: 1000,
            attempts,
            adjusted_permille: 1000,
            verdict: Verdict::TooFewDays,
        };
        if daily.len() < LuckCheck::MIN_DAYS {
            return check;
        }
        if total <= 0 {
            check.verdict = Verdict::NoProfit;
            return check;
        }
        let mut rng = SplitMix(0x5EED_F00D_CAFE_D00D);
        let mut at_least = 0u64;
        for _ in 0..LuckCheck::TRIALS {
            let mut sum = 0i64;
            let mut bits = 0u64;
            for (i, p) in daily.iter().enumerate() {
                if i % 64 == 0 {
                    bits = rng.next();
                }
                let x = p.paise().abs();
                sum += if bits & 1 == 1 { x } else { -x };
                bits >>= 1;
            }
            if sum >= total {
                at_least += 1;
            }
        }
        // (count + 1) / (trials + 1), so the chance is never exactly zero;
        // per thousand, rounded half up.
        let trials = u64::from(LuckCheck::TRIALS) + 1;
        let permille = ((at_least + 1) * 1000 * 2 + trials) / (trials * 2);
        check.chance_permille = u32::try_from(permille).expect("at most 1000");
        check.adjusted_permille = check.chance_permille.saturating_mul(attempts).min(1000);
        check.verdict = if check.adjusted_permille <= LuckCheck::PASS_PERMILLE {
            Verdict::PassesCheck
        } else {
            Verdict::CouldBeLuck
        };
        check
    }
}

/// A small fixed random sequence (SplitMix64), so the luck check gives the
/// same answer everywhere.
struct SplitMix(u64);

impl SplitMix {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
}

/// What the attempt record says about this run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attempts {
    /// The record file.
    pub path: PathBuf,
    /// Which attempt this strategy version is on these practice days (from 1).
    pub number: u32,
    /// Different versions tried on these practice days so far.
    pub distinct: u32,
    /// True if this exact version was run before (it was not counted again).
    pub repeat: bool,
    /// Different versions that have been run on the test days, including
    /// this one if the test days are open.
    pub test_openings: u32,
}

const RECORD_HEADER: &str = "\
# fno-replay attempt record. One line per strategy version tried on a set of
# practice days. Deleting this file hides how many versions were tried.
";

fn record_attempt(
    path: &Path,
    dataset: Fingerprint,
    strategy: Fingerprint,
    opened: bool,
) -> Result<Attempts, StudyError> {
    let text = match fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(io_error(path, e)),
    };
    let mut seen: Vec<Fingerprint> = Vec::new();
    let mut opened_by: Vec<Fingerprint> = Vec::new();
    for (i, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let bad = || StudyError::BadAttemptRecord {
            path: path.to_path_buf(),
            line: i + 1,
        };
        let (d, s, t) = parse_record_line(line).ok_or_else(bad)?;
        if d != dataset {
            continue;
        }
        if !seen.contains(&s) {
            seen.push(s);
        }
        if t && !opened_by.contains(&s) {
            opened_by.push(s);
        }
    }
    let position = seen.iter().position(|s| *s == strategy);
    let repeat = position.is_some();
    let number = position.unwrap_or(seen.len()) + 1;
    let distinct = seen.len() + usize::from(!repeat);
    let newly_opened = opened && !opened_by.contains(&strategy);
    if !repeat || newly_opened {
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            fs::create_dir_all(dir).map_err(|e| io_error(dir, e))?;
        }
        let mut file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .map_err(|e| io_error(path, e))?;
        let mut line = String::new();
        if text.is_empty() {
            line.push_str(RECORD_HEADER);
        }
        line.push_str(&format!(
            "attempt v1 data={dataset} strategy={strategy} test_days={}\n",
            u8::from(opened)
        ));
        file.write_all(line.as_bytes())
            .map_err(|e| io_error(path, e))?;
    }
    if newly_opened {
        opened_by.push(strategy);
    }
    let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
    Ok(Attempts {
        path: path.to_path_buf(),
        number: count(number),
        distinct: count(distinct),
        repeat,
        test_openings: count(opened_by.len()),
    })
}

fn parse_record_line(line: &str) -> Option<(Fingerprint, Fingerprint, bool)> {
    let mut parts = line.split_whitespace();
    if parts.next()? != "attempt" || parts.next()? != "v1" {
        return None;
    }
    let hex = |p: Option<&str>, key: &str| -> Option<Fingerprint> {
        let v = p?.strip_prefix(key)?;
        (v.len() == 16)
            .then(|| u64::from_str_radix(v, 16).ok())
            .flatten()
            .map(Fingerprint)
    };
    let data = hex(parts.next(), "data=")?;
    let strategy = hex(parts.next(), "strategy=")?;
    let test = match parts.next()? {
        "test_days=0" => false,
        "test_days=1" => true,
        _ => return None,
    };
    parts.next().is_none().then_some((data, strategy, test))
}

/// What happened to the test days.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TestDays {
    /// [`Holdout::None`]: every day was a practice day.
    NotSetAside,
    /// Set aside and not run.
    Locked {
        /// How many.
        days: usize,
        /// The first test day.
        first: Date,
        /// The last test day.
        last: Date,
    },
    /// Opened with [`Study::open_test_days`].
    Open(Period),
}

/// The outcome of a [`Study`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StudyReport {
    /// Settings used for every day.
    pub config: ReplayConfig,
    /// Results on the practice days.
    pub practice: Period,
    /// Results on the test days, if opened.
    pub test: TestDays,
    /// What the attempt record says, if one was used.
    pub attempts: Option<Attempts>,
    /// Identifies the practice days' data.
    pub dataset: Fingerprint,
    /// Identifies this strategy's behaviour on the practice days.
    pub strategy: Fingerprint,
}

impl StudyReport {
    /// A stable digest of every day's result. Identical inputs give the same
    /// fingerprint on every machine.
    pub fn fingerprint(&self) -> Fingerprint {
        let mut h = Fnv::new();
        h.u64(self.dataset.0);
        h.u64(self.strategy.0);
        match &self.test {
            TestDays::NotSetAside => h.u64(0),
            TestDays::Locked { days, .. } => {
                h.u64(1);
                h.u64(*days as u64);
            }
            TestDays::Open(p) => {
                h.u64(2);
                for d in &p.days {
                    h.u64(d.fingerprint.0);
                }
            }
        }
        h.finish()
    }

    /// The report as JSON, for tools and AI agents. Money is written as
    /// strings in rupees with two decimals.
    pub fn to_json(&self) -> String {
        let mut j = String::from("{");
        kv_str(&mut j, "engine", "fno-replay");
        kv_str(&mut j, "engine_version", env!("CARGO_PKG_VERSION"));
        kv_str(&mut j, "kind", "study");
        kv_str(&mut j, "fingerprint", &self.fingerprint().to_string());
        kv_str(&mut j, "dataset", &self.dataset.to_string());
        kv_str(&mut j, "strategy", &self.strategy.to_string());
        key(&mut j, "attempts");
        match &self.attempts {
            Some(a) => {
                j.push('{');
                kv_raw(&mut j, "number", &a.number.to_string());
                kv_raw(&mut j, "distinct", &a.distinct.to_string());
                kv_raw(&mut j, "repeat", bool_text(a.repeat));
                kv_raw(&mut j, "test_openings", &a.test_openings.to_string());
                end_obj(&mut j);
            }
            None => j.push_str("null,"),
        }
        key(&mut j, "practice");
        period_json(&mut j, &self.practice);
        key(&mut j, "test");
        match &self.test {
            TestDays::NotSetAside => {
                j.push('{');
                kv_str(&mut j, "status", "not_set_aside");
                end_obj(&mut j);
            }
            TestDays::Locked { days, first, last } => {
                j.push('{');
                kv_str(&mut j, "status", "locked");
                kv_raw(&mut j, "days", &days.to_string());
                kv_str(&mut j, "first", &first.to_string());
                kv_str(&mut j, "last", &last.to_string());
                end_obj(&mut j);
            }
            TestDays::Open(p) => {
                j.push('{');
                kv_str(&mut j, "status", "open");
                key(&mut j, "results");
                period_json(&mut j, p);
                end_obj(&mut j);
            }
        }
        end_obj(&mut j);
        j.pop();
        j
    }
}

fn period_json(j: &mut String, p: &Period) {
    let s = &p.summary;
    j.push('{');
    key(j, "summary");
    j.push('{');
    kv_raw(j, "days", &s.days.to_string());
    kv_raw(j, "winning_days", &s.winning_days.to_string());
    kv_raw(j, "losing_days", &s.losing_days.to_string());
    kv_raw(j, "flat_days", &s.flat_days.to_string());
    kv_raw(j, "trading_days", &s.trading_days.to_string());
    kv_money(j, "gross_pnl", s.gross_pnl);
    kv_money(j, "charges", s.charges);
    kv_money(j, "net_pnl", s.net_pnl);
    kv_money(j, "average_day", s.average_day);
    kv_str(j, "best_day", &s.best_day.0.to_string());
    kv_money(j, "best_day_net_pnl", s.best_day.1);
    kv_str(j, "worst_day", &s.worst_day.0.to_string());
    kv_money(j, "worst_day_net_pnl", s.worst_day.1);
    kv_money(j, "max_drawdown", s.max_drawdown);
    match s.max_drawdown_on {
        Some(d) => kv_str(j, "max_drawdown_on", &d.to_string()),
        None => kv_raw(j, "max_drawdown_on", "null"),
    }
    kv_money(j, "worst_intraday_drawdown", s.worst_intraday_drawdown);
    kv_raw(j, "charges_included", bool_text(s.charges_included));
    key(j, "luck");
    j.push('{');
    kv_raw(j, "days", &s.luck.days.to_string());
    kv_raw(j, "chance_permille", &s.luck.chance_permille.to_string());
    kv_raw(j, "attempts", &s.luck.attempts.to_string());
    kv_raw(
        j,
        "adjusted_permille",
        &s.luck.adjusted_permille.to_string(),
    );
    kv_str(j, "verdict", s.luck.verdict.code());
    end_obj(j);
    end_obj(j);
    key(j, "days");
    j.push('[');
    for d in &p.days {
        j.push('{');
        kv_str(j, "date", &d.date.to_string());
        kv_raw(j, "fills", &d.fills.to_string());
        kv_money(j, "gross_pnl", d.gross_pnl);
        kv_money(j, "charges", d.charges);
        kv_money(j, "net_pnl", d.net_pnl);
        kv_money(j, "max_drawdown", d.max_drawdown);
        kv_raw(j, "warnings", &d.warnings.to_string());
        kv_str(j, "fingerprint", &d.fingerprint.to_string());
        end_obj(j);
    }
    end_arr(j);
    end_obj(j);
}

fn percent(permille: u32) -> String {
    format!("{}.{}%", permille / 10, permille % 10)
}

fn write_period(f: &mut fmt::Formatter<'_>, p: &Period, what: &str) -> fmt::Result {
    let s = &p.summary;
    writeln!(
        f,
        "{what}: {} to {} ({} days, {} with trades)",
        p.days[0].date,
        p.days[p.days.len() - 1].date,
        s.days,
        s.trading_days
    )?;
    writeln!(
        f,
        "  Won {}, lost {}, flat {}",
        s.winning_days, s.losing_days, s.flat_days
    )?;
    if s.charges_included {
        writeln!(
            f,
            "  Profit/loss after charges: {} (before charges {}, charges {})",
            s.net_pnl, s.gross_pnl, s.charges
        )?;
    } else {
        writeln!(
            f,
            "  Profit/loss: {} (charges NOT included on some days)",
            s.net_pnl
        )?;
    }
    writeln!(f, "  Average day: {}", s.average_day)?;
    writeln!(
        f,
        "  Best day {}: {}   Worst day {}: {}",
        s.best_day.0, s.best_day.1, s.worst_day.0, s.worst_day.1
    )?;
    match s.max_drawdown_on {
        Some(d) => writeln!(
            f,
            "  Largest fall from a high, day by day: {} (low on {d})",
            s.max_drawdown
        )?,
        None => writeln!(f, "  Largest fall from a high, day by day: 0.00")?,
    }
    let l = &s.luck;
    match l.verdict {
        Verdict::TooFewDays => writeln!(
            f,
            "  Luck check: too few days ({} of at least {}) to tell skill from luck",
            l.days,
            LuckCheck::MIN_DAYS
        ),
        Verdict::NoProfit => writeln!(f, "  Luck check: no profit after charges to explain"),
        Verdict::CouldBeLuck | Verdict::PassesCheck => {
            let head = if l.verdict == Verdict::PassesCheck {
                "passes (luck is not the easiest explanation, but this is not proof)"
            } else {
                "COULD EASILY BE LUCK"
            };
            writeln!(f, "  Luck check: {head}")?;
            writeln!(
                f,
                "    With random wins and losses, a total this good turns up {} of the time;",
                percent(l.chance_permille)
            )?;
            writeln!(
                f,
                "    allowing for {} attempt(s): {} (passes at {} or less)",
                l.attempts,
                percent(l.adjusted_permille),
                percent(LuckCheck::PASS_PERMILLE)
            )
        }
    }
}

impl fmt::Display for StudyReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write_period(f, &self.practice, "Practice days")?;
        match &self.attempts {
            Some(a) => writeln!(
                f,
                "  Attempt {} of {} different version(s) tried on these practice days{}",
                a.number,
                a.distinct,
                if a.repeat {
                    " (same as an earlier run)"
                } else {
                    ""
                }
            )?,
            None => writeln!(f, "  Attempts: not counted (no attempt record)")?,
        }
        writeln!(f)?;
        match &self.test {
            TestDays::NotSetAside => writeln!(f, "Test days: none set aside")?,
            TestDays::Locked { days, first, last } => writeln!(
                f,
                "Test days: {days} day(s) locked ({first} to {last}). Open them once, when the strategy is finished."
            )?,
            TestDays::Open(p) => {
                write_period(f, p, "Test days")?;
                if let Some(a) = &self.attempts {
                    if a.test_openings > 1 {
                        writeln!(
                            f,
                            "  WARNING: {} different versions have now been run on the test days, \
                             so they are no longer a clean test.",
                            a.test_openings
                        )?;
                    }
                }
            }
        }
        writeln!(f)?;
        write!(f, "Fingerprint: {}", self.fingerprint())
    }
}
