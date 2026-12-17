# fno-replay

A deterministic historical replay engine for Indian index options, written in Rust.

You give it past market data, your strategy (written in Rust) and starting capital. It replays the trading day minute by minute, runs your strategy without letting it see the future, simulates fills under rules you can read, and tells you what you would really have kept after charges.

This is an **engine**, not an app. There is no UI. Other programs build on it.

> **Status: pre-alpha.** Phase 1 (core replay) works: loading, validation, replay and the strategy interface. Orders are recorded but not yet filled. APIs will change.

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
09:21:00  NIFTY bar 09:20:00 closed at 26004.00 (above 26000.00): buying 75 x NIFTY 2025-11-25 26000 CE
          order #1 recorded

Replayed 375 steps; 1 order(s); fingerprint 813041ce87195ca5
```

What this means:

- The program replayed one full trading day (375 minutes) from a sample data file. The prices in it are made up.
- At 09:20 NIFTY went above 26,000. The program saw this at 09:21, when that minute had finished, and bought the option.
- The fingerprint is a short code for the whole result. The same data always gives the same fingerprint, on any computer.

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
            match ctx.submit(OrderRequest::buy(self.option.clone(), 75)) {
                Ok(_) => println!("{}  bought 75 x {}", ctx.now(), self.option),
                Err(problem) => println!("{}  order refused: {problem}", ctx.now()),
            }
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

    // PART 4: Replay the whole day and show the result.
    let result = Replay::new(data).run(&mut strategy);
    println!("Finished. Orders placed: {}", result.orders.len());
}
```

**3. Run it** (from inside the `fno-replay` folder):

```bash
cargo run --example my_strategy
```

**4. You should see:**

```text
2025-11-24 09:21:00  bought 75 x NIFTY 2025-11-25 26000 CE
Finished. Orders placed: 1
```

**5. Now change the rule and run it again.** Some easy changes to try:

- Change `26_000` in PART 1 to another level, like `26_020`.
- Change `75` to buy a different quantity.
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

- **PART 1, your rules:** `on_bar` runs once every minute, right after that minute ends. It can only see what has already happened, never the future. If your rule is true, it places an order.
- **PART 2, the data:** loads one trading day from a CSV file. If the file has mistakes, it tells you the line number and stops.
- **PART 3, the instruments:** says which index to watch and which option to buy (expiry date, strike price, call or put).
- If an order can't be placed, the program prints `order refused` and the reason, instead of crashing.
- **PART 4, the replay:** plays the whole day minute by minute and prints how many orders were placed.

Right now orders are only recorded. Buying at a real price, profit and loss, and charges come in the next phases (see the roadmap below).

## Using with Claude Code

This repo includes a [Claude Code](https://claude.com/claude-code) skill at [`.claude/skills/fno-replay-strategy/`](.claude/skills/fno-replay-strategy/SKILL.md). Open the `fno-replay` folder in Claude Code and describe your rule in plain English, for example:

> Buy the 26000 call when NIFTY crosses above 26,000, with a 20% stop-loss and a 30% target. What would it have done on the sample day?

Claude copies [`strategy_template.rs`](crates/fno-replay/examples/strategy_template.rs), writes your rule into it, runs it and explains each order. Your data stays on your computer, but anything Claude reads or prints is sent to Claude, so check your data vendor's licence before using real data.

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
- **Nothing hidden** (from Phase 2). Every fill will record why it happened and which fill rule was applied.

## Roadmap

**Phase 1: core replay engine**
- [x] Read NIFTY index and options OHLC data from CSV
- [x] Validate timestamps, prices and instruments
- [x] Replay a session in strict time order
- [x] Rust `Strategy` trait
- [x] Prevent future-data leakage (with tests)
- [x] Deterministic results (with tests)

**Later phases**
- Order simulation and documented fill models (next-bar open, pessimistic intrabar, gap-through stops, stale-price rejection)
- Exact Indian F&O charges with rates by date (brokerage, STT, exchange charges, SEBI fee, stamp duty, GST), tested against real contract notes
- Virtual account, session reports, multi-session runs
- Contract metadata by date (lot sizes, expiries, holidays)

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
