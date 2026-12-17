//! Synthetic data generation for tests. Integers only; fully deterministic.
#![allow(dead_code)]

use fno_replay::{Price, SessionConfig, SessionData, SessionLoader};

pub const HEADER: &str =
    "timestamp,underlying,expiry,strike,option_type,open,high,low,close,volume,oi";
pub const DATE: &str = "2025-11-24";
pub const EXPIRY: &str = "2025-11-25";

/// Small deterministic PRNG (xorshift64*).
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }
    pub fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    /// Uniform in `-span..=span`.
    pub fn signed(&mut self, span: i64) -> i64 {
        let width = u64::try_from(2 * span + 1).unwrap();
        i64::try_from(self.next() % width).unwrap() - span
    }
    pub fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

fn hhmm(minute: u32) -> String {
    let t = 9 * 60 + 15 + minute;
    format!("{:02}:{:02}", t / 60, t % 60)
}

/// One synthetic instrument's rows for a full session (375 one-minute bars).
///
/// `tick` is the price step in paise; `step` the max move per bar in ticks.
/// From minute `corrupt_from` on, prices come from `corrupt_seed` instead.
fn series(
    rows: &mut Vec<String>,
    id_cols: &str,
    start_paise: i64,
    tick: i64,
    step: i64,
    seed: u64,
    corrupt: Option<(u32, u64)>,
) {
    let mut rng = Rng::new(seed);
    let mut close = start_paise / tick;
    for minute in 0..375u32 {
        if let Some((from, cseed)) = corrupt {
            if minute == from {
                rng = Rng::new(cseed);
                close = (start_paise / tick) + rng.signed(step * 20);
            }
        }
        let open = close;
        close = (open + rng.signed(step)).max(4);
        let high = open.max(close) + i64::try_from(rng.below(3)).unwrap();
        let low = (open.min(close) - i64::try_from(rng.below(3)).unwrap()).max(1);
        let vol = 1000 + rng.below(100_000);
        let p = |t: i64| Price::from_paise(t * tick).to_string();
        rows.push(format!(
            "{DATE} {},{id_cols},{},{},{},{},{vol},",
            hhmm(minute),
            p(open),
            p(high),
            p(low),
            p(close)
        ));
    }
}

/// CSV rows (without header) for NIFTY plus three options, in a fixed order.
///
/// With `corrupt = Some((minute, seed))`, every bar opening at or after
/// `minute` (minutes since 09:15) is replaced with unrelated random data.
pub fn session_rows(seed: u64, corrupt: Option<(u32, u64)>) -> Vec<String> {
    let mut rows = Vec::new();
    let c = |k: u64| corrupt.map(|(m, s)| (m, s.wrapping_add(k)));
    series(&mut rows, "NIFTY,,,", 2_598_000, 5, 300, seed, c(0));
    series(
        &mut rows,
        &format!("NIFTY,{EXPIRY},25900,CE"),
        15_000,
        5,
        40,
        seed + 1,
        c(1),
    );
    series(
        &mut rows,
        &format!("NIFTY,{EXPIRY},26000,CE"),
        12_000,
        5,
        40,
        seed + 2,
        c(2),
    );
    series(
        &mut rows,
        &format!("NIFTY,{EXPIRY},26000,PE"),
        11_000,
        5,
        40,
        seed + 3,
        c(3),
    );
    rows
}

pub fn to_csv(rows: &[String]) -> String {
    let mut s = String::from(HEADER);
    s.push('\n');
    for r in rows {
        s.push_str(r);
        s.push('\n');
    }
    s
}

pub fn load_str(csv: &str) -> SessionData {
    SessionLoader::new(SessionConfig::default())
        .csv_reader("synthetic.csv", std::io::Cursor::new(csv.to_owned()))
        .load()
        .unwrap_or_else(|e| panic!("{e}"))
}

pub fn session(seed: u64) -> SessionData {
    load_str(&to_csv(&session_rows(seed, None)))
}

/// Deterministic Fisher–Yates shuffle.
pub fn shuffle<T>(items: &mut [T], seed: u64) {
    let mut rng = Rng::new(seed);
    for i in (1..items.len()).rev() {
        let j = usize::try_from(rng.below(i as u64 + 1)).unwrap();
        items.swap(i, j);
    }
}
