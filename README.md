# fno-replay

A deterministic historical replay engine for Indian index options, written in Rust.

You give it past market data, your strategy (written in Rust) and starting capital. It replays the trading day minute by minute, runs your strategy without letting it see the future, simulates fills under rules you can read, and tells you what you would really have kept after charges.

This is an **engine**, not an app. There is no UI. Other programs build on it.

> **Status: pre-alpha.** Phase 1 (core replay) works: loading, validation, replay and the strategy interface. Orders are recorded but not yet filled. APIs will change.

## Try it

```bash
git clone https://github.com/mcp-lab-creator/fno-replay
cd fno-replay
cargo run --example breakout              # replays the bundled synthetic session
cargo run --example breakout -- day.csv   # or your own data
```

```text
09:21:00  NIFTY bar 09:20:00 closed at 26004.00 (above 26000.00): buying 75 x NIFTY 2025-11-25 26000 CE
          order #1 recorded
```

## Writing a strategy

```rust
use fno_replay::{Context, Instrument, OrderRequest, Price, Strategy};

struct Breakout { nifty: Instrument, call: Instrument }

impl Strategy for Breakout {
    fn on_bar(&mut self, ctx: &mut Context<'_>) {
        if ctx.crossed_above(&self.nifty, Price::from_rupees(26_000)) && ctx.orders().is_empty() {
            ctx.submit(OrderRequest::buy(self.call.clone(), 75)).unwrap();
        }
    }
}
```

`on_bar` runs once per minute, after that minute's bars close. Through `Context` the strategy can only see closed bars. See the [crate docs](crates/fno-replay/src/lib.rs) and [CSV format](crates/fno-replay/src/data.rs).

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
