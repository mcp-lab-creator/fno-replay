//! What each tool does, as plain functions that return text. The MCP
//! wiring in [`crate::server`] only passes arguments in and text out.
//!
//! Tools return results and summaries, never raw price rows: anything a tool
//! returns is sent to the AI assistant, and market data is usually licensed.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use fno_replay::{
    Date, Holdout, Instrument, OptionKind, OrderStatus, Price, Replay, SessionConfig, SessionData,
    SessionLoader, Study,
};

use crate::rules::{whole, Rule, RuleStrategy, Settings};

/// The folders this server may read. Every path a tool is given must be
/// inside one of them.
#[derive(Clone, Debug)]
pub struct Access {
    roots: Vec<PathBuf>,
}

impl Access {
    /// Allows reading inside these folders. Each must exist.
    pub fn new(roots: Vec<PathBuf>) -> Result<Access, String> {
        if roots.is_empty() {
            return Err("give at least one folder".into());
        }
        let roots = roots
            .into_iter()
            .map(|r| {
                let c = fs::canonicalize(&r).map_err(|e| format!("{}: {e}", r.display()))?;
                if c.is_dir() {
                    Ok(c)
                } else {
                    Err(format!("{} is not a folder", r.display()))
                }
            })
            .collect::<Result<Vec<_>, String>>()?;
        Ok(Access { roots })
    }

    /// The allowed folders.
    pub fn roots(&self) -> &[PathBuf] {
        &self.roots
    }

    /// Resolves a path from a tool call. Relative paths start from the first
    /// allowed folder.
    pub fn resolve(&self, path: &str) -> Result<PathBuf, String> {
        let raw = Path::new(path.trim());
        let joined = if raw.is_absolute() {
            raw.to_path_buf()
        } else {
            self.roots[0].join(raw)
        };
        let real = fs::canonicalize(&joined).map_err(|_| format!("{path}: not found"))?;
        if self.roots.iter().any(|r| real.starts_with(r)) {
            Ok(real)
        } else {
            Err(format!(
                "{path} is outside the folders this server may read ({}). Start the server with that folder to allow it.",
                self.roots
                    .iter()
                    .map(|r| r.display().to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            ))
        }
    }

    fn csv_file(&self, path: &str) -> Result<PathBuf, String> {
        let p = self.resolve(path)?;
        if !p.is_file() || !is_csv(&p) {
            return Err(format!("{path} is not a .csv file"));
        }
        Ok(p)
    }

    fn folder(&self, path: &str) -> Result<PathBuf, String> {
        let p = self.resolve(path)?;
        if !p.is_dir() {
            return Err(format!("{path} is not a folder"));
        }
        Ok(p)
    }
}

fn is_csv(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("csv"))
}

fn load(path: &Path) -> Result<SessionData, String> {
    SessionLoader::new(SessionConfig::default())
        .csv_file(path)
        .load()
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// Summarises a CSV file or a folder of them: dates, instruments, warnings
/// and errors.
pub fn check_data(access: &Access, path: &str) -> Result<String, String> {
    let p = access.resolve(path)?;
    if p.is_dir() {
        return check_folder(&p);
    }
    if !is_csv(&p) {
        return Err(format!("{path} is not a .csv file or a folder"));
    }
    let data = load(&p)?;
    Ok(describe_day(&data))
}

fn describe_day(data: &SessionData) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "Trading day {}: {} one-minute bars, {} instrument(s). The file is valid.",
        data.date(),
        data.bar_count(),
        data.instruments().len()
    );
    let mut options: BTreeMap<(Date, &'static str), Vec<Price>> = BTreeMap::new();
    for i in data.instruments() {
        match i {
            Instrument::Index { symbol } => {
                let bars = data.bars(i);
                if let (Some(first), Some(last)) = (bars.first(), bars.last()) {
                    let high = bars.iter().map(|b| b.high).max().unwrap_or(first.high);
                    let low = bars.iter().map(|b| b.low).min().unwrap_or(first.low);
                    let _ = writeln!(
                        out,
                        "{symbol}: {} bars from {} to {}; day open {}, high {high}, low {low}, close {}",
                        bars.len(),
                        first.start.time_of_day(),
                        last.start.time_of_day(),
                        first.open,
                        last.close
                    );
                }
            }
            Instrument::Option {
                expiry,
                strike,
                kind,
                ..
            } => {
                let k = if *kind == OptionKind::Call {
                    "CE"
                } else {
                    "PE"
                };
                options.entry((*expiry, k)).or_default().push(*strike);
            }
        }
    }
    if options.is_empty() {
        let _ = writeln!(out, "No options in this file.");
    }
    for ((expiry, kind), mut strikes) in options {
        strikes.sort();
        let list: Vec<String> = strikes.iter().map(|s| whole(*s)).collect();
        let _ = writeln!(
            out,
            "NIFTY {kind} expiring {expiry}: {} strike(s): {}",
            strikes.len(),
            list.join(", ")
        );
    }
    if data.warnings().is_empty() {
        let _ = writeln!(out, "No warnings.");
    } else {
        let _ = writeln!(out, "Warnings:");
        for w in data.warnings() {
            let _ = writeln!(out, "  {w}");
        }
    }
    out
}

fn check_folder(dir: &Path) -> Result<String, String> {
    let mut files: Vec<PathBuf> = fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_file() && is_csv(p))
        .collect();
    files.sort();
    if files.is_empty() {
        return Err(format!("{} has no .csv files", dir.display()));
    }
    let mut days = Vec::new();
    let mut problems = Vec::new();
    for f in &files {
        let name = f
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        match load(f) {
            Ok(d) => days.push((
                d.date(),
                name,
                d.bar_count(),
                d.instruments().len(),
                d.warnings().len(),
            )),
            Err(e) => problems.push(e),
        }
    }
    days.sort();
    let mut out = String::new();
    let _ = writeln!(
        out,
        "{} file(s): {} valid, {} with errors.",
        files.len(),
        days.len(),
        problems.len()
    );
    for w in days.windows(2) {
        if w[0].0 == w[1].0 {
            let _ = writeln!(
                out,
                "PROBLEM: {} and {} are both {}. Each day must be in exactly one file.",
                w[0].1, w[1].1, w[0].0
            );
        }
    }
    for (date, name, bars, instruments, warnings) in &days {
        let _ = writeln!(
            out,
            "  {date}  {name}: {bars} bars, {instruments} instrument(s), {warnings} warning(s)"
        );
    }
    for p in &problems {
        let _ = writeln!(out, "ERRORS in {p}");
    }
    if days.len() < 2 {
        let _ = writeln!(out, "run_days needs at least 2 valid days.");
    } else if days.len() < 13 {
        let _ = writeln!(
            out,
            "Note: the luck check needs at least 10 practice days (about 13 days in all)."
        );
    }
    Ok(out)
}

/// Runs a rule on one day and reports every trade and the profit or loss.
pub fn run_day(
    access: &Access,
    path: &str,
    rule: &Rule,
    settings: &Settings,
) -> Result<String, String> {
    let plan = rule.plan()?;
    let config = settings.config()?;
    let file = access.csv_file(path)?;
    let data = load(&file)?;
    let mut out = String::new();
    let _ = writeln!(out, "Rule: {plan}");
    let _ = writeln!(
        out,
        "Day: {} ({} bars{})",
        data.date(),
        data.bar_count(),
        if data.warnings().is_empty() {
            String::new()
        } else {
            format!(", {} data warning(s)", data.warnings().len())
        }
    );
    for w in data.warnings() {
        let _ = writeln!(out, "  {w}");
    }
    let mut strategy = RuleStrategy::new(plan);
    let result = Replay::with_config(data, config).run(&mut strategy);

    let _ = writeln!(out);
    if result.fills.is_empty() {
        let _ = writeln!(
            out,
            "Trades: none. The rule did not buy anything on this day."
        );
    } else {
        let _ = writeln!(out, "Trades:");
        for f in &result.fills {
            let _ = writeln!(
                out,
                "  {}  {} {} x {} at {}  ({}; charges {})",
                f.time.time_of_day(),
                f.side,
                f.quantity,
                f.instrument,
                f.price,
                f.reason,
                f.charges
            );
        }
    }
    for o in &result.orders {
        if let OrderStatus::Cancelled(why) = &o.status {
            let _ = writeln!(
                out,
                "  {}  order to {} {} x {} cancelled: {why}",
                o.submitted_at.time_of_day(),
                o.side,
                o.quantity,
                o.instrument
            );
        }
    }
    for n in &strategy.notes {
        let _ = writeln!(out, "  {n}");
    }
    let s = &result.summary;
    let _ = writeln!(out);
    let _ = writeln!(out, "Profit/loss before charges: {}", s.gross_pnl);
    if s.charges_included {
        let _ = writeln!(out, "Charges: {}", s.charges);
        let _ = writeln!(out, "Profit/loss after charges: {}", s.net_pnl);
    } else {
        let _ = writeln!(
            out,
            "Charges: NOT included (switched off, or no rate table for this date). Call this result \"before charges\"."
        );
    }
    if s.unrealised_pnl != Price::ZERO {
        let _ = writeln!(
            out,
            "Still held at the close (valued at the last price): {}",
            s.unrealised_pnl
        );
    }
    let _ = writeln!(out, "Account: {} -> {}", s.starting_cash, s.ending_equity);
    let _ = writeln!(
        out,
        "Largest fall from a high during the day: {}",
        s.max_drawdown
    );
    let _ = writeln!(out, "Fingerprint: {}", result.fingerprint());
    let _ = write!(
        out,
        "\nOne day proves nothing about a rule. Use run_days on a folder of days to test it properly."
    );
    Ok(out)
}

/// Where a folder's attempt record lives.
pub fn attempt_record(folder: &Path) -> PathBuf {
    folder.join(".fno-replay").join("attempts.txt")
}

/// Runs a rule on every day in a folder, with locked test days, attempt
/// counting and the luck check.
pub fn run_days(
    access: &Access,
    folder: &str,
    rule: &Rule,
    settings: &Settings,
    open_test_days: bool,
) -> Result<String, String> {
    let plan = rule.plan()?;
    let config = settings.config()?;
    let dir = access.folder(folder)?;
    let mut study = Study::load_dir(&dir, SessionConfig::default())
        .map_err(|e| e.to_string())?
        .config(config)
        .holdout(Holdout::LastPercent(20))
        .attempt_record(attempt_record(&dir));
    if open_test_days {
        study = study.open_test_days();
    }
    let report = study
        .run(|_| RuleStrategy::new(plan.clone()))
        .map_err(|e| e.to_string())?;
    let mut out = String::new();
    let _ = writeln!(out, "Rule: {plan}");
    let _ = writeln!(out);
    let _ = writeln!(out, "{report}");
    let _ = writeln!(out);
    let _ = write!(
        out,
        "Report this honestly: lead with the profit/loss after charges on practice days, \
         say which attempt this is, and quote the luck check's verdict. \
         Do not open the test days unless the user says the rule is finished."
    );
    Ok(out)
}
