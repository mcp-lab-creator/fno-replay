//! An MCP server for [fno-replay](https://github.com/mcp-lab-creator/fno-replay).
//!
//! It lets AI assistants such as Claude replay past NIFTY options trading
//! days on the user's own data. Rust code cannot be run through a connector,
//! so the server offers a fixed menu of common intraday rules ([`rules`])
//! whose settings the assistant fills in, and three tools ([`tools`]):
//! `check_data`, `run_day` and `run_days`.
//!
//! The server runs on the user's computer over stdio. It reads only inside
//! the folders it was started with, and its tools return results and
//! summaries, never raw price rows.

pub mod rules;
pub mod server;
pub mod tools;

pub use server::FnoReplayServer;
