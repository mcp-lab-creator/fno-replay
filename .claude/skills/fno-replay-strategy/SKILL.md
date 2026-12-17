---
name: fno-replay-strategy
description: Write, run and change trading strategies with the fno-replay engine, replay a past NIFTY options session, or check a market data CSV for this project. Use whenever the user describes a trading rule to test (e.g. "buy the 26000 call when NIFTY crosses 26,000"), asks what a strategy would have done or made on a past day, or wants their CSV data checked.
---

# Writing and running fno-replay strategies

fno-replay replays trading days minute by minute and calls a Rust strategy after each minute closes. It fills the strategy's orders under strict, documented rules, applies Indian F&O charges for that date, and reports every trade and the profit or loss before and after charges. Turn the user's rule, in their own words, into a Rust example file, run it, and explain the result in plain English.

## What the engine can and cannot do today (Phase 4)

- It **can** load and validate one day of CSV data, replay it without look-ahead, fill orders (next-minute open, stop-loss and target), track cash and positions, apply charges (brokerage, STT, exchange fee, SEBI fee, stamp duty, GST) using the rates for the data's date, and report profit/loss and the largest drawdown.
- **Lead with profit/loss after charges** (`net_pnl`), and show before-charges (`gross_pnl`) and the charges next to it. On small option trades, charges often turn a small profit into a loss; point that out when it happens.
- **The charge rates are checked against NSE circulars but not yet against a real contract note.** Call them close estimates, not exact; for dates before October 2024 they are a typical broker rate. If the user has their broker's contract note, suggest comparing, and use `ChargeModel::Custom` with their figures if they differ.
- If `summary.charges_included` is `false` (data before 2023-04-01, or charges switched off), say plainly that the result is **before charges** and must not be called "net".
- Options held to expiry are not settled (no STT on exercise), and positions still open at the end carry no exit charges. Mention this if the strategy holds to the close without selling.
- It can also run one strategy over **many days** (a folder with one CSV per day) with locked test days, attempt counting and a luck check. See "Many days" below. One good day proves nothing about a strategy: if the user is pleased with a single-day result, say so plainly and offer a many-day run.

## If the fno-replay MCP tools are connected

If the tools `check_data`, `run_day` and `run_days` from the `fno-replay` MCP server are available, and the user's rule fits their menu (level cross, opening range breakout, or a fixed time; with quantity, stop-loss, target, exit time, strike choice and trades per day), use them instead of writing Rust: call `check_data` first, say the rule back in plain words, then run it. The same honesty rules apply. If the rule does not fit the menu, say so and write it in Rust as below.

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
   - PART 1: the one-line rule comment, the struct fields, `on_bar` and `on_session_end`.
   - PART 3: the instruments. The expiry, strike and Call/Put must exist in the data. If unsure, run once and check the loaded instruments, or look at the CSV's option columns.
   - PART 4 (optional): starting cash, slippage or brokerage per order, if the user asks.
3. Keep PART 2 and the printing in PART 4 as they are.

### 4. Run it

```bash
cargo run -q --example <name>                     # bundled sample day
cargo run -q --example <name> -- path/to/day.csv  # user's data
```

If it doesn't compile, fix the code and run it again. Don't ask the user to fix compile errors.

For exact numbers to work with, add `println!("{}", result.to_json());` at the end of `main` and read the JSON. Money in it is written as strings like `"120.05"`; don't convert it to floating point.

### 5. Explain the result

Tell the user, in plain English:
- the date and how many bars and instruments were loaded, plus any warnings;
- each **trade**: time, buy or sell, quantity, option, the price, and the reason the engine gives (next-minute open, stop-loss, target, gap, end of day). Also say **why the strategy placed the order** (which part of the rule was true at that minute);
- that a bar is only seen once it has closed and an order fills at the **next** minute's open, so a signal on the 09:20 bar is placed at 09:21 and fills at the 09:21 open;
- any cancelled orders and their reason;
- profit/loss **after charges**, then before charges and the charges breakdown (brokerage, STT, exchange, SEBI, stamp, GST); split realised (sold) and unrealised (still held, valued at the last close) when both are non-zero; and the largest fall from a high;
- the fingerprint, if they compare runs (same data and same rule always give the same fingerprint).

Check the arithmetic you show: (sell price − buy price) × quantity must match the gross figure, and gross − charges must match the net figure. If it doesn't, say so rather than smoothing it over.

Then offer one or two natural changes to try (level, quantity, direction, call or put, stop-loss or target size).

### 6. Files and git

- New strategy files under `crates/fno-replay/examples/` are the user's experiments. Don't commit them unless asked.
- `main` is protected: changes go through a branch and a pull request, and the three CI checks must pass.

## Many days

Use this when the user has more than one day of data, or asks whether a rule "works". Copy `crates/fno-replay/examples/many_days.rs` to a new example file, put the rule in PART 1 (the struct is made fresh each day; anything it remembers is for that day only), and run it with the folder:

```bash
cargo run -q --example my_rule -- path/to/days/
```

Report it honestly:

- **Lead with the practice-day total after charges**, then won/lost days, the worst day and the largest fall day by day. An average that comes from one big day is fragile; say so.
- **Always state the attempt number** ("this is attempt 6 on these days"). The more attempts, the less a good result means. Never delete or edit `.fno-replay/attempts.txt` and never point the record somewhere else to reset the count.
- **Quote the luck check's verdict.** "Could easily be luck" means no evidence of a good rule, even if the total is positive. "Passes" means luck is not the easiest explanation, not that the rule will make money. Fewer than 10 days: say there are too few days to tell.
- **Do not open the test days** (`--open-test-days`) unless the user says the rule is finished and asks for it. Explain they should be opened once. When they are open, compare test with practice: much worse on test days means the rule was fitted to noise. If the report warns that several versions have been run on the test days, tell the user they are no longer a clean test.
- Each day starts with fresh cash and nothing is carried overnight.

## How orders are filled

Know these, so you can explain every trade:

- **Market orders** fill at the **open of the option's next bar**, never at the price the strategy just saw. The fill time is that bar's start. The strategy sees the fill (`ctx.position`, `ctx.fills`) at its next `on_bar`.
- **Stop-loss and target** are attached to a buy and start working when it fills, measured from the actual fill price. Percent levels round away from the entry: stop down, target up, to the 0.05 tick. They are checked on every bar from the fill bar on:
  - bar opens at or below the stop → sold at the **open** (worse than the stop), reason `stop_loss_gap`;
  - bar opens at or above the target → sold at the **open**, reason `target_gap`;
  - stop and target both inside one bar → the **stop is assumed first**, reason `stop_loss_first`;
  - otherwise the stop (`stop_loss`) or target (`target`) fills at its own price.
- **Illiquid options:** an order whose option has no bar within 5 bars is cancelled (`NoTrade`). Stale prices are never used.
- **Cash:** a buy that costs more than the cash available when it fills is cancelled. Default starting cash is ₹1,00,000.
- **Sells** only close what is held (no short selling). A sell for more than you hold, minus sells already waiting, is refused. A manual sell reduces the quantity the stop-loss/target protects.
- **End of day:** orders placed in `on_session_end` fill at the option's last close of the day (reason `session_end`), if it traded in the last 5 minutes. Stop-loss/target orders lapse at the close. Positions still held stay open and are valued at the last close.
- **Slippage** is 0 by default. `ReplayConfig { slippage_ticks: n, .. }` makes market and stop fills n × 0.05 worse. Targets get none.

## How charges work

Worked out on premium turnover (price × quantity) for the whole day, as on a contract note:

- Brokerage: flat per executed order, default ₹20. Every fill is one order, including stop-loss, target and end-of-day sells.
- STT: sells only. 0.0625% from 2023-04-01, 0.1% from 2024-10-01, 0.15% from 2026-04-01. Rounded to the nearest rupee for the day.
- Exchange charge (including NSE's IPFT contribution): both sides. 0.03553% from 2024-10-01 (checked against NSE circulars). Before that NSE charged brokers by volume slab, so the table uses common broker rates: 0.0505% from 2023-04-01, 0.05% from 2024-04-01.
- SEBI fee ₹10 per crore, both sides. Stamp duty 0.003%, buys only. GST 18% of brokerage + exchange + SEBI.
- Everything except STT is rounded to the nearest paisa. Each fill also shows its own share (`fill.charges`); shares can differ from the day total by a few paise because of rounding.
- Charges build up during the day, reduce the cash you can spend (`ctx.cash()`), and are taken from cash at the close.

Change brokerage with `ReplayConfig { charges: ChargeModel::NseIndexOptions { brokerage_per_order: Price::from_rupees(0) }, .. }`; use your own rates with `ChargeModel::Custom { rates, brokerage_per_order }`; turn them off with `ChargeModel::None`. The rate table and sources are in `crates/fno-replay/src/charges.rs`.

## API cheat sheet

Everything comes from `use fno_replay::{...};`.

**The strategy:** `impl Strategy for MyStrategy` with:
- `fn on_bar(&mut self, ctx: &mut Context<'_>)`: required. Runs once per minute after that minute's bars close and after fills for those bars, 375 times from 09:16 to 15:30, even when no bar closed.
- `fn on_session_start(&mut self, ctx: &mut Context<'_>)`: optional. Runs at 09:15, before any bar is visible (orders placed here are refused).
- `fn on_session_end(&mut self, ctx: &mut Context<'_>)`: optional. Runs at 15:30, after the last `on_bar`. Use it to sell what is left.

**Reading the market (`ctx`).** Everything here is in the past:

- `ctx.now()`: current clock (`Timestamp`; `.time_of_day()` for HH:MM:SS)
- `ctx.step()`: minute number, 1–375
- `ctx.latest(&inst)`: `Option<&Bar>`, the most recent closed bar (may be stale)
- `ctx.bar_this_step(&inst)`: `Option<&Bar>`, only if a bar closed exactly now
- `ctx.history(&inst)`: `&[Bar]`, all closed bars, oldest first
- `ctx.crossed_above(&inst, level)` / `crossed_below`: `bool`, true only on the minute of the cross
- `ctx.instruments()`: iterator of instruments with at least one closed bar

A `Bar` has `start`, `open`, `high`, `low`, `close` (`Price`), `volume` (`u64`) and `open_interest` (`Option<u64>`). `bar.start` is when the minute began.

**Reading the account (`ctx`):**

- `ctx.position(&inst)`: `Option<&Position>` if you hold at least one unit; `Position` has `quantity`, `cost` (total paid), `average_price()`, `realised_pnl`
- `ctx.positions()`: every option held
- `ctx.cash()` (spendable: cash minus today's charges so far), `ctx.equity()` (cash + holdings at their latest close − charges so far), `ctx.charges()` (today's charges so far)
- `ctx.orders()`: `&[Order]` with `status`: `Pending`, `Filled` or `Cancelled(reason)`
- `ctx.fills()`: `&[Fill]` so far

**Placing orders:**

```rust
let order = OrderRequest::buy(self.option.clone(), 75)
    .stop_loss_pct(20)   // optional: sell if it falls 20% from the fill price
    .target_pct(30);     // optional: sell if it rises 30%
// or .stop_loss_at(Price::from_rupees(95)) / .target_at(Price::from_rupees(150))
match ctx.submit(order) {
    Ok(id) => println!("{}  order #{} placed", ctx.now(), id.0),
    Err(problem) => println!("{}  order refused: {problem}", ctx.now()),
}

// Selling everything you hold:
if let Some(units) = ctx.position(&self.option).map(|p| p.quantity) {
    let _ = ctx.submit(OrderRequest::sell(self.option.clone(), units));
}
```

Quantity is in **units**, not lots. `submit` refuses: zero quantity; an index (not tradable); an option with no closed bar yet; a sell for more than you hold; stop-loss/target on a sell; a stop percent outside 1–99; anything after the session ended. Always handle the `Err`; don't `unwrap()`.

`submit` returning `Ok` means the order was **accepted**, not filled. It may still be cancelled (no cash, option stopped trading). Report trades from `result.fills`, not from accepted orders.

**After the run:** `let result = Replay::new(data).run(&mut strategy);`
- `result.fills`: each has `time`, `side`, `quantity`, `instrument`, `price`, `reference_price`, `slippage`, `charges` (this fill's share), `reason` (`.code()`, `.explanation()`; `Display` prints the explanation)
- `result.orders`: final status of every order
- `result.positions`: each option traded, with `quantity` still held, `mark_price` (last close), `realised_pnl`, `unrealised_pnl`
- `result.summary`: `starting_cash`, `ending_cash`, `realised_pnl`, `unrealised_pnl`, `gross_pnl`, `charges` (`.brokerage`, `.exchange`, `.sebi`, `.stt`, `.stamp`, `.gst`, `.total()`; `Display` prints the breakdown), `net_pnl`, `ending_equity` (after charges), `max_drawdown`, `max_drawdown_at`, `charges_included`
- `result.charge_rates` (`Option<ChargeRates>`, with `effective_from`) and `result.brokerage_per_order`
- `result.to_json()`, `result.fingerprint()`

**Instruments and prices:**

```rust
let nifty = Instrument::index("NIFTY");
let expiry = Date::from_ymd(2025, 11, 25).unwrap();
let ce = Instrument::option("NIFTY", expiry, Price::from_rupees(26_000), OptionKind::Call); // or OptionKind::Put
let level = Price::from_rupees(26_000);    // ₹26,000
let p = Price::from_paise(12_005);          // ₹120.05
```

`Price` supports `+`, `-`, `.times(qty)`, `.percent_floor(pct)` and comparisons.

**Many days:** `Study::load_dir(folder, SessionConfig::default())?` (or `Study::new(vec_of_session_data)?`), then `.config(replay_config)`, `.holdout(Holdout::LastPercent(20))` (default; also `LastDays(n)`, `From(date)`, `None`), `.attempt_record(".fno-replay/attempts.txt")`, `.open_test_days()`, and `.run(|date| MyStrategy { .. })?`. The report: `report.practice.summary` (`net_pnl`, `gross_pnl`, `charges`, `winning_days`, `losing_days`, `worst_day`, `max_drawdown`, `luck.verdict`), `report.practice.days` (one `DayResult` per day), `report.test` (`TestDays::Locked { .. }` or `TestDays::Open(period)`), `report.attempts` (`number`, `distinct`, `test_openings`), `println!("{report}")` and `report.to_json()`.

## Rules that keep results honest

- **Integer maths only for prices.** `Price` is whole paise. Never use `f32`/`f64` for prices; the project's lints warn on float arithmetic.
- **No peeking.** Read market data only through `ctx`. Never open the CSV, keep a `SessionData`, or pass future bars into the strategy.
- **Use the engine's stop-loss and target** (`stop_loss_pct`, `target_pct`) instead of checking prices yourself in `on_bar`. Hand-written exits only see closed bars, so they act a minute late and miss levels touched inside a bar.
- `crossed_above`/`crossed_below` compare the last two **closed** bars and fire only on the minute the newer one closed. To trade a cross once, also check `ctx.orders().is_empty()` or a flag.
- `latest()` can be minutes old if an option hasn't traded. Use `bar_this_step()` when you need a fresh price.
- **Don't tune a rule until one day looks good.** Changing levels until the sample day shows a profit just fits the noise of that day. If the user does this, point it out kindly and suggest a many-day run, where the attempt count and luck check make this visible.
