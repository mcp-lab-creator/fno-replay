---
name: fno-replay-strategy
description: Write, run and change trading strategies with the fno-replay engine, replay a past NIFTY options session, or check a market data CSV for this project. Use whenever the user describes a trading rule to test (e.g. "buy the 26000 call when NIFTY crosses 26,000"), asks what a strategy would have done on a past day, or wants their CSV data checked.
---

# Writing and running fno-replay strategies

fno-replay replays one trading day minute by minute and calls a Rust strategy after each minute closes. Turn the user's rule, in their own words, into a Rust example file, run it, and explain the result in plain English.

## What the engine can and cannot do today (Phase 1)

- It **can** load and validate a day of CSV data, replay it without look-ahead, and record the orders a strategy submits, with the minute each was placed.
- It **cannot yet** fill orders at a price, or compute profit/loss, charges or account value. Those are later phases (see the README roadmap).
- **Never report a profit, loss, return or fill price.** Report which orders were placed and when. If the user asks "how much would I make", say plainly that P&L arrives in a later phase. You may show the option's closing prices at the order times as context, labelled as bar closes, not fills.

## Steps

### 1. Check the setup

Run commands from the repository root, the folder with the top-level `Cargo.toml` and `crates/fno-replay/`.

```bash
cargo --version
```

If cargo is missing, tell the user to install Rust from https://rustup.rs. Don't install it without asking.

### 2. Pick and check the data

- With no file named, use the bundled sample: `crates/fno-replay/examples/data/synthetic-2025-11-24.csv`. Say that its prices are synthetic.
- For the user's own file, check it first with the ready-made example:

  ```bash
  cargo run -q --example breakout -- path/to/day.csv
  ```

  If loading fails, show the user the errors (they include `file:line`). Explain them in plain words and stop until the data is fixed. Never edit the user's data file without asking.
- Warnings (missing minutes, rows outside market hours) don't stop the run. Mention them, because gaps are never filled.
- The CSV format is documented at the top of `crates/fno-replay/src/data.rs`.
- Market data is often licensed. Don't paste large amounts of the user's raw data into the conversation; summarise instead.

### 3. Write the strategy

1. Copy the template. Give the new file a short snake_case name that describes the rule:

   ```bash
   cp crates/fno-replay/examples/strategy_template.rs crates/fno-replay/examples/<name>.rs
   ```

2. Edit only the parts marked `EDIT`:
   - PART 1: the one-line rule comment, the struct fields and `on_bar` (and `on_session_end` if needed).
   - PART 3: the instruments. The expiry, strike and Call/Put must exist in the data. If unsure, run once and check the loaded instruments, or look at the CSV's option columns.
3. Keep PART 2 and PART 4 as they are.

### 4. Run it

```bash
cargo run -q --example <name>                     # bundled sample day
cargo run -q --example <name> -- path/to/day.csv  # user's data
```

If it doesn't compile, fix the code and run it again. Don't ask the user to fix compile errors.

### 5. Explain the result

Tell the user, in plain English:
- the date and how many bars and instruments were loaded, plus any warnings;
- each order: time, buy or sell, quantity and option, and **why** it fired (which part of the rule was true at that minute);
- that a bar is only seen once it has closed, so a signal on the 09:20 bar acts at 09:21;
- the fingerprint, if they compare runs (same data and same rule always give the same fingerprint).

Then offer one or two natural changes to try (level, quantity, direction, call or put).

### 6. Files and git

- New strategy files under `crates/fno-replay/examples/` are the user's experiments. Don't commit them unless asked.
- `main` is protected: changes go through a branch and a pull request, and the three CI checks must pass.

## API cheat sheet

Everything comes from `use fno_replay::{...};`.

**The strategy:** `impl Strategy for MyStrategy` with:
- `fn on_bar(&mut self, ctx: &mut Context<'_>)`: required. Runs once per minute after that minute's bars close, 375 times from 09:16 to 15:30, even when no bar closed.
- `fn on_session_start(&mut self, ctx: &mut Context<'_>)`: optional. Runs at 09:15, before any bar is visible.
- `fn on_session_end(&mut self, ctx: &mut Context<'_>)`: optional. Runs at 15:30, after the last `on_bar`. Use it to exit at the end of the day.

**Reading the market (`ctx`).** Everything here is in the past:

| Call | Returns |
|---|---|
| `ctx.now()` | current clock (`Timestamp`; `.time_of_day()` for HH:MM:SS) |
| `ctx.step()` | minute number, 1–375 |
| `ctx.latest(&inst)` | `Option<&Bar>`, the most recent closed bar (may be stale) |
| `ctx.bar_this_step(&inst)` | `Option<&Bar>`, only if a bar closed exactly now |
| `ctx.history(&inst)` | `&[Bar]`, all closed bars, oldest first |
| `ctx.crossed_above(&inst, level)` / `crossed_below` | `bool`, true only on the minute of the cross |
| `ctx.instruments()` | iterator of instruments with at least one closed bar |
| `ctx.orders()` | `&[Order]` submitted so far |

A `Bar` has `start`, `open`, `high`, `low`, `close` (`Price`), `volume` (`u64`) and `open_interest` (`Option<u64>`). `bar.start` is when the minute began.

**Placing orders:**

```rust
match ctx.submit(OrderRequest::buy(self.option.clone(), 75)) {   // or OrderRequest::sell
    Ok(_) => println!("{}  bought 75 x {}", ctx.now(), self.option),
    Err(problem) => println!("{}  order refused: {problem}", ctx.now()),
}
```

Quantity is in **units**, not lots. Orders are refused for a zero quantity, for an index (indices aren't tradable), or for an option with no closed bar yet. Always handle the `Err` as above; don't `unwrap()`.

**Instruments and prices:**

```rust
let nifty = Instrument::index("NIFTY");
let expiry = Date::from_ymd(2025, 11, 25).unwrap();
let ce = Instrument::option("NIFTY", expiry, Price::from_rupees(26_000), OptionKind::Call); // or OptionKind::Put
let level = Price::from_rupees(26_000);    // ₹26,000
let p = Price::from_paise(12_005);          // ₹120.05
```

## Rules that keep results honest

- **Integer maths only for prices.** `Price` is whole paise. For percentages use integers: 20% below entry is `Price::from_paise(entry.paise() * 80 / 100)`. Never use `f32`/`f64` for prices; the project's lints warn on float arithmetic.
- **No peeking.** Read market data only through `ctx`. Never open the CSV, keep a `SessionData`, or pass future bars into the strategy.
- **Remember your own state.** Phase 1 has no positions, so track entries and exits in struct fields (see the pattern below).
- `crossed_above`/`crossed_below` compare the last two **closed** bars and fire only on the minute the newer one closed. To trade a cross once, also check a flag or `ctx.orders().is_empty()`.
- `latest()` can be minutes old if an option hasn't traded. Use `bar_this_step()` when you need a fresh price.

## Pattern: stop-loss, target and end-of-day exit

The entry price here is the option's last close when the signal fired. That's an approximation until Phase 2 adds real fills, so say so when you report it.

```rust
struct StopTarget {
    nifty: Instrument,
    option: Instrument,
    entry: Option<Price>, // Some while we hold a position
    done: bool,           // trade once per day
}

impl Strategy for StopTarget {
    fn on_bar(&mut self, ctx: &mut Context<'_>) {
        let Some(last) = ctx.latest(&self.option).map(|b| b.close) else { return };
        match self.entry {
            None if !self.done => {
                if ctx.crossed_above(&self.nifty, Price::from_rupees(26_000))
                    && ctx.submit(OrderRequest::buy(self.option.clone(), 75)).is_ok()
                {
                    self.entry = Some(last);
                    println!("{}  BUY 75 x {} (last close {last})", ctx.now(), self.option);
                }
            }
            Some(entry) => {
                let stop = Price::from_paise(entry.paise() * 80 / 100);    // -20%
                let target = Price::from_paise(entry.paise() * 130 / 100); // +30%
                if (last <= stop || last >= target)
                    && ctx.submit(OrderRequest::sell(self.option.clone(), 75)).is_ok()
                {
                    let why = if last <= stop { "stop-loss" } else { "target" };
                    println!("{}  SELL 75 x {} ({why}, last close {last})", ctx.now(), self.option);
                    self.entry = None;
                    self.done = true;
                }
            }
            None => {}
        }
    }

    fn on_session_end(&mut self, ctx: &mut Context<'_>) {
        if self.entry.is_some() && ctx.submit(OrderRequest::sell(self.option.clone(), 75)).is_ok() {
            println!("{}  SELL 75 x {} (end of day)", ctx.now(), self.option);
        }
    }
}
```

When you construct it in PART 3, set `entry: None, done: false`.
