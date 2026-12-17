# fno-replay

A deterministic historical replay engine for Indian index options, written in Rust.

You give it past market data, your strategy (written in Rust) and starting capital. It replays the trading day minute by minute, runs your strategy without letting it see the future, simulates fills under rules you can read, and tells you what you would really have kept after charges.

This is an **engine**, not an app. There is no UI. Other programs build on it.

> **Status: pre-alpha.** Phases 1–4 work: loading, validation, replay, the strategy interface, fills (with stop-loss and target), positions, profit/loss, charges (brokerage, STT, exchange fee, SEBI fee, stamp duty, GST) using the rates for each date, and testing over many days with locked test days, attempt counting and a luck check. The current charge rates are checked against NSE's circulars but **not yet against a real contract note**, so treat them as close estimates for now. APIs will change.

## Getting started (step by step)

### Step 1: Install Rust

Rust is the programming language this project is written in. Install it once.

- **Mac or Linux:** open the Terminal app and run:

  ```bash
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
  ```

- **Windows:** download and run the installer from [rustup.rs](https://rustup.rs).

Then close the terminal, open a new one, and check that it worked:

```bash
cargo --version
```

If you see a version number, Rust is ready.

### Step 2: Download this project

```bash
git clone https://github.com/mcp-lab-creator/fno-replay
cd fno-replay
```

You are now inside the `fno-replay` folder. **Type every command below from inside this folder.**

### Step 3: Run the ready-made example

```bash
cargo run --example breakout
```

The first run takes a minute while Rust builds everything. At the end you should see:

```text
09:21:00  NIFTY bar 09:20:00 closed at 26004.00 (above 26000.00): buying 75 x NIFTY 2025-11-25 26000 CE with 20% stop-loss, 30% target
09:21:00  bought 75 x NIFTY 2025-11-25 26000 CE at 120.00 (market order filled at the open of the next bar)
15:30:00  sold 75 x NIFTY 2025-11-25 26000 CE at 108.20 (filled at the option's last price of the day)

Profit/loss before charges: -885.00
Charges:                    62.67 (brokerage 40.00, exchange 6.08, SEBI 0.02, STT 8.00, stamp 0.27, GST 8.30)
Profit/loss after charges:  -947.67
Account: 100000.00 -> 99052.33
Largest fall from a high:  3195.00
Fingerprint: 8a6293d31ebb8fc1
```

What this means:

- The program replayed one full trading day (375 minutes) from a sample data file. The prices in it are made up.
- At 09:20 NIFTY went above 26,000. The program saw this at 09:21, when that minute had finished, and placed a buy order.
- The order filled at **120.00**, the opening price of the next minute. It never fills at a price the strategy could not have got.
- The option never fell 20% (to 96.00) or rose 30% (to 156.10), so neither the stop-loss nor the target was hit. It was sold at the day's last price, 108.20.
- (108.20 − 120.00) × 75 = **−885.00** before charges.
- Charges for the two trades come to **62.67**, so you would really have lost **947.67**. The biggest parts are brokerage (₹20 per order), STT (the tax on selling) and GST. See [Charges](#charges) below.
- "Largest fall from a high" is the biggest drop in the account's value during the day.
- The fingerprint is a short code for the whole result. The same data always gives the same fingerprint, on any computer.

To get the whole result as JSON (for other programs or AI tools), run `cargo run --example breakout -- --json`.

## Write your own strategy

A **strategy** is your trading rules written as code. For example: "When NIFTY goes above 26,000, buy the 26000 call option."

There are two ways to do it. **Way 1 is the easiest.**

### Way 1: Inside this project (easiest)

**1. Make a new file in exactly this place:**

```text
fno-replay/
└── crates/
    └── fno-replay/
        └── examples/
            ├── breakout.rs        <- the example you already ran
            └── my_strategy.rs     <- make this new, empty file here
```

So: open the `fno-replay` folder, then `crates`, then `fno-replay`, then `examples`. Make a new file there named `my_strategy.rs`.

**2. Copy all of this code into `my_strategy.rs` and save it:**

```rust
use fno_replay::{
    Context, Date, Instrument, OptionKind, OrderRequest, Price, Replay, SessionConfig,
    SessionLoader, Strategy,
};

// PART 1: Your trading rules.
// Rule: when NIFTY goes above 26,000, buy 75 units of the 26000 call option. Only once.
// Sell by itself if the price falls 20% (stop-loss) or rises 30% (target).
// Sell whatever is still held at the end of the day.
struct MyStrategy {
    nifty: Instrument,  // what we watch
    option: Instrument, // what we buy
}

impl Strategy for MyStrategy {
    // This runs once every minute, right after that minute ends.
    fn on_bar(&mut self, ctx: &mut Context<'_>) {
        let nifty_crossed_26000 = ctx.crossed_above(&self.nifty, Price::from_rupees(26_000));
        let no_orders_yet = ctx.orders().is_empty();

        if nifty_crossed_26000 && no_orders_yet {
            let order = OrderRequest::buy(self.option.clone(), 75)
                .stop_loss_pct(20)
                .target_pct(30);
            if let Err(problem) = ctx.submit(order) {
                println!("{}  order refused: {problem}", ctx.now());
            }
        }
    }

    // This runs once at 15:30, after the last minute.
    fn on_session_end(&mut self, ctx: &mut Context<'_>) {
        if let Some(units) = ctx.position(&self.option).map(|p| p.quantity) {
            let _ = ctx.submit(OrderRequest::sell(self.option.clone(), units));
        }
    }
}

fn main() {
    // PART 2: Load one day of market data from a CSV file.
    let data_file = "crates/fno-replay/examples/data/synthetic-2025-11-24.csv";
    let data = match SessionLoader::new(SessionConfig::default())
        .csv_file(data_file)
        .load()
    {
        Ok(data) => data,
        Err(problems) => {
            println!("Could not load {data_file}:\n{problems}");
            return;
        }
    };

    // PART 3: Tell the strategy which index and which option to use.
    let expiry = Date::from_ymd(2025, 11, 25).unwrap();
    let mut strategy = MyStrategy {
        nifty: Instrument::index("NIFTY"),
        option: Instrument::option(
            "NIFTY",
            expiry,
            Price::from_rupees(26_000),
            OptionKind::Call,
        ),
    };

    // PART 4: Replay the whole day and show every trade, the charges and the profit or loss.
    let result = Replay::new(data).run(&mut strategy);
    for fill in &result.fills {
        println!(
            "{}  {} {} x {} at {}  ({})",
            fill.time.time_of_day(),
            fill.side,
            fill.quantity,
            fill.instrument,
            fill.price,
            fill.reason
        );
    }
    let summary = &result.summary;
    println!("Profit/loss before charges: {}", summary.gross_pnl);
    println!("Charges: {}", summary.charges);
    println!("Profit/loss after charges: {}", summary.net_pnl);
}
```

**3. Run it** (from inside the `fno-replay` folder):

```bash
cargo run --example my_strategy
```

**4. You should see:**

```text
09:21:00  BUY 75 x NIFTY 2025-11-25 26000 CE at 120.00  (market order filled at the open of the next bar)
15:30:00  SELL 75 x NIFTY 2025-11-25 26000 CE at 108.20  (filled at the option's last price of the day)
Profit/loss before charges: -885.00
Charges: 62.67 (brokerage 40.00, exchange 6.08, SEBI 0.02, STT 8.00, stamp 0.27, GST 8.30)
Profit/loss after charges: -947.67
```

**5. Now change the rule and run it again.** Some easy changes to try:

- Change `26_000` in PART 1 to another level, like `26_020`.
- Change `75` to buy a different quantity.
- Change `target_pct(30)` to `target_pct(10)`. The price reaches 132.00 at 09:25, so it sells there: 900.00 profit before charges, 834.58 after.
- Delete the `.stop_loss_pct(20)` and `.target_pct(30)` lines to buy without them.
- Change `crossed_above` to `crossed_below` to buy when NIFTY falls below the level.
- Change `OptionKind::Call` in PART 3 to `OptionKind::Put` to use a put option. Your data file must contain that option; if it doesn't, you'll see `order refused: no closed bar for this instrument yet`. The sample file only has the call.

After each change, save the file and run step 3 again.

### Way 2: In your own new project

Use this if you want your strategy in its own folder, outside this project.

**1. Make a new Rust project and go into it:**

```bash
cargo new my-strategy
cd my-strategy
```

**2. Add this library to it:**

```bash
cargo add fno-replay --git https://github.com/mcp-lab-creator/fno-replay
```

**3. Get a data file.** Download the sample day and save it as `day.csv` in this folder:

```bash
curl -o day.csv https://raw.githubusercontent.com/mcp-lab-creator/fno-replay/main/crates/fno-replay/examples/data/synthetic-2025-11-24.csv
```

Or put your own CSV file in this folder and name it `day.csv`.

**4. Open the file `src/main.rs`.** Delete everything in it and paste in the code from Way 1, step 2.

**5. Change one line** in PART 2, so it points to your data file:

```rust
let data_file = "day.csv";
```

**6. Run it:**

```bash
cargo run
```

You should see the same output as in Way 1.

### What each part of the code does

- **PART 1, your rules:** `on_bar` runs once every minute, right after that minute ends. It can only see what has already happened, never the future. If your rule is true, it places an order. `on_session_end` runs once at 15:30; here it sells anything still held.
- **PART 2, the data:** loads one trading day from a CSV file. If the file has mistakes, it tells you the line number and stops.
- **PART 3, the instruments:** says which index to watch and which option to buy (expiry date, strike price, call or put).
- If an order can't be placed, the program prints `order refused` and the reason, instead of crashing.
- **PART 4, the replay:** plays the whole day minute by minute, then prints every trade, the charges and the profit or loss.

### How orders are filled

These rules decide the price of every trade. They are strict on purpose, so results are not better than real life.

- **A buy or sell fills at the opening price of the next minute**, never at the price the strategy just saw.
- **Stop-loss and target** are measured from the price you actually paid. A 20% stop-loss on 120.05 is 96.00 (rounded down to a valid price); a 30% target is 156.10 (rounded up).
- **If the price jumps past your stop-loss** (opens below it), you sell at that worse opening price, not at the stop.
- **If the stop-loss and the target are both hit in the same minute**, we can't know which came first, so the stop-loss is assumed to come first.
- **If an option doesn't trade for 5 minutes** after your order, the order is cancelled. An old price is never used.
- **You can't spend more cash than you have** (₹1,00,000 by default), and you can only sell what you hold.
- **At 15:30**, orders placed in `on_session_end` fill at the option's last price of the day. Anything still held is valued at that price.
- **Slippage** (paying a little more, receiving a little less) is off by default. Turn it on with `Replay::with_config`.
- **Charges** build up with each trade. They count against the cash you can spend, and are taken from your cash at the end of the day.

Every trade records which of these rules set its price. The full rules are in [`book.rs`](crates/fno-replay/src/book.rs).

### Charges

Every trade pays these, worked out on the premium (price × quantity):

- **Brokerage:** ₹20 per executed order. Change it if your broker charges differently.
- **STT** (securities transaction tax): on sells only. 0.1% of the premium until 31 March 2026, 0.15% from 1 April 2026.
- **Exchange transaction charge:** on buys and sells. 0.03553% (₹3,553 per crore) since 1 October 2024, including NSE's investor-protection (IPFT) contribution.
- **SEBI fee:** ₹10 per crore, on buys and sells.
- **Stamp duty:** 0.003%, on buys only.
- **GST:** 18% of brokerage + exchange charge + SEBI fee.

The engine picks the rates that applied on the date of your data, back to 1 April 2023. For older dates it says charges are not included rather than guess. STT is rounded to the nearest rupee for the whole day, as on a contract note. Everything else is rounded to the nearest paisa. Options held to expiry are not settled, so STT on exercise isn't charged.

**Where the rates come from:** the current exchange charge and STT are checked against NSE's own circulars (NSE/FA/73061 and NSE/FATAX/73524). Before October 2024, NSE charged brokers by volume slab, so for those dates the engine uses the rate brokers commonly passed on. **The rates have not yet been checked against a real contract note.** If your broker's figures are different, you can use your own:

```rust
use fno_replay::{ChargeModel, ChargeRates, Date, Price, ReplayConfig};

let config = ReplayConfig {
    charges: ChargeModel::Custom {
        rates: ChargeRates {
            effective_from: Date::from_ymd(2026, 4, 1).unwrap(),
            exchange_ppb: 355_300, // 0.03553% written as parts per billion
            sebi_ppb: 1_000,       // ₹10 per crore
            stt_sell_ppb: 1_500_000, // 0.15%
            stamp_buy_ppb: 30_000, // 0.003%
            gst_percent: 18,
        },
        brokerage_per_order: Price::from_rupees(20),
    },
    ..ReplayConfig::default()
};
// Then: Replay::with_config(data, config).run(&mut strategy)
```

To turn charges off, use `charges: ChargeModel::None`. The full rate table and its sources are in [`charges.rs`](crates/fno-replay/src/charges.rs).

## Testing over many days

One good day proves nothing. If you keep changing a rule until one day looks good, you have only matched that day's random ups and downs. So fno-replay can run the same strategy over many days and helps you stay honest in three ways.

**1. Practice days and test days.** The days are split by date. The older days (80% by default) are **practice days**: change your rule as often as you like and look at the results. The newest days are **test days**. They are locked: the strategy is not even run on them. When your rule is finished, open them **once**. If the rule did well on practice days but badly on test days, it was matched to noise.

**2. Counting attempts.** Every different version of your rule that you run is written to a small file, `.fno-replay/attempts.txt`. The report tells you which attempt you are on, for example "Attempt 7 of 7". Running the same rule again does not count again. A good result after 40 tries means much less than the same result on your first try. (Deleting the file resets the count, so it only helps if you leave it alone.)

**3. A luck check.** It asks: if every day's profit or loss had a random plus or minus sign, how often would the total be at least this good? That chance is multiplied by your number of attempts. At 5% or less the result **passes**. Otherwise it **could easily be luck**. Passing is not proof; it only means luck is not the easiest explanation. It needs at least 10 days.

Try it on 30 made-up days:

```bash
cargo run --example many_days
```

You will see something like this:

```text
Practice days: 2026-01-05 to 2026-02-05 (24 days, 20 with trades)
  Won 9, lost 11, flat 4
  Profit/loss after charges: 1929.67 (before charges 3183.75, charges 1254.08)
  Average day: 80.40
  Best day 2026-01-28: 3197.93   Worst day 2026-01-16: -2186.04
  Largest fall from a high, day by day: 6331.47 (low on 2026-01-08)
  Luck check: COULD EASILY BE LUCK
    With random wins and losses, a total this good turns up 41.9% of the time;
    allowing for 1 attempt(s): 41.9% (passes at 5.0% or less)
  Attempt 1 of 1 different version(s) tried on these practice days

Test days: 6 day(s) locked (2026-02-06 to 2026-02-13). Open them once, when the strategy is finished.
```

The rule made ₹1,929.67 over 24 days, but it lost on more days than it won, and random results do this well about 4 times in 10. So this is no evidence of a good rule.

To use your own data, put one CSV file per trading day in a folder (any file names; the date comes from inside the file) and give the folder's name:

```bash
cargo run --example many_days -- my-days/
```

When your rule is finished, open the test days:

```bash
cargo run --example many_days -- my-days/ --open-test-days
```

Add `--json` to get the report as JSON. The rule is in PART 1 of [`many_days.rs`](crates/fno-replay/examples/many_days.rs); change it there. Each day starts with fresh cash, and nothing is carried overnight.

In your own code:

```rust
let study = Study::load_dir("my-days", SessionConfig::default())?
    .attempt_record(".fno-replay/attempts.txt");
let report = study.run(|_date| MyStrategy::default())?;
println!("{report}");
```

## Using with Claude Code

This repo includes a [Claude Code](https://claude.com/claude-code) skill at [`.claude/skills/fno-replay-strategy/`](.claude/skills/fno-replay-strategy/SKILL.md). Open the `fno-replay` folder in Claude Code and describe your rule in plain English, for example:

> Buy the 26000 call when NIFTY crosses above 26,000, with a 20% stop-loss and a 30% target. What would it have made on the sample day?

Claude copies [`strategy_template.rs`](crates/fno-replay/examples/strategy_template.rs), writes your rule into it, runs it and explains each trade, the charges and the profit or loss. Your data stays on your computer, but anything Claude reads or prints is sent to Claude, so check your data vendor's licence before using real data.

## Using your own market data

Your file must be a CSV file with one trading day in it. The first line names the columns:

```text
timestamp,underlying,expiry,strike,option_type,open,high,low,close,volume,oi
2025-11-24 09:15:00,NIFTY,,,,25975.00,25982.35,25973.15,25980.00,,
2025-11-24 09:15:00,NIFTY,2025-11-25,26000,CE,118.00,118.60,107.55,108.00,150000,4800000
```

- **timestamp:** the minute the bar **starts**, in Indian time. `09:15:00` means the minute from 09:15 to 09:16.
- **Index rows** (like NIFTY) leave `expiry`, `strike` and `option_type` empty.
- **Option rows** fill in all three. `option_type` is `CE` (call) or `PE` (put).
- **Prices** are in rupees, like `118.05`.
- `volume` and `oi` can be left empty.

To use your file, change `data_file` in PART 2 to its name. Then change the expiry date and strike in PART 3 so they match an option that is in your file. You can also run the ready-made example on your own file:

```bash
cargo run --example breakout -- path/to/your-day.csv
```

More details: [CSV format](crates/fno-replay/src/data.rs) and [library docs](crates/fno-replay/src/lib.rs).


## Guarantees

- **No look-ahead.** A strategy only sees bars that have closed. This is tested: replacing every bar after time T with random data must not change any decision made before T.
- **Deterministic.** The same inputs give byte-identical results on every run and every machine. Prices and money are integers (ticks and paise), never floating point.
- **Nothing hidden.** Every fill records why it happened, which fill rule set its price, and its charges. Results are also available as JSON with exact money values and the charge rates used.

## Roadmap

**Phase 1: core replay engine**
- [x] Read NIFTY index and options OHLC data from CSV
- [x] Validate timestamps, prices and instruments
- [x] Replay a session in strict time order
- [x] Rust `Strategy` trait
- [x] Prevent future-data leakage (with tests)
- [x] Deterministic results (with tests)

**Phase 2: fills, positions and reports**
- [x] Orders fill at the next bar's open, with optional slippage
- [x] Stop-loss and target, with pessimistic same-bar and gap rules
- [x] Cancel orders for options that stop trading (no stale prices)
- [x] Cash, positions, profit/loss (realised and unrealised) and largest drawdown
- [x] Every fill records why it happened
- [x] JSON report for other programs and AI tools

**Phase 3: charges**
- [x] Brokerage, STT, exchange charge, SEBI fee, stamp duty and GST on every trade
- [x] Rates chosen by date (from April 2023), including the October 2024 and April 2026 changes
- [x] Contract-note rounding; profit/loss before and after charges
- [x] Your own rates and brokerage, or charges off
- [ ] Checked against real contract notes

**Phase 4: many days, honestly**
- [x] Run one strategy over a folder of days, with totals, best and worst day, and drawdown across days
- [x] Locked test days the strategy is not tuned on
- [x] A count of how many versions were tried
- [x] A luck check that allows for the number of attempts
- [ ] Contract details by date (lot sizes, expiries, holidays)

**Next: an MCP server**, so AI tools such as Claude can run strategies through the engine directly.

**Out of scope for v1:** option selling and margin (SPAN), live data, broker connectivity, a strategy language, any UI.

## Data

No market data is included, and none will be. Market data is licensed by exchanges and vendors. Use your own CSV files. The repo ships small **synthetic** fixtures for tests and examples only.

## Disclaimer

For education and research only. Not investment advice. Simulated results are estimates and do not guarantee future returns. Not affiliated with NSE, BSE, SEBI or any broker.

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in the work by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.
