//! The MCP server: three tools over stdio.

use std::sync::Arc;

use rmcp::{
    handler::server::{router::tool::ToolRouter, wrapper::Parameters},
    model::{Implementation, ServerCapabilities, ServerConfig},
    tool, tool_handler, tool_router, ServerHandler,
};
use schemars::JsonSchema;
use serde::Deserialize;

use crate::rules::{Rule, Settings};
use crate::tools::{self, Access};

/// Instructions sent to the AI assistant when it connects.
pub const INSTRUCTIONS: &str = "\
fno-replay replays past NIFTY options trading days minute by minute and reports \
what a rule would have made after brokerage, taxes and fees. It only buys options \
(no option selling), within one day, from the user's own CSV data.

How to work:
1. Call check_data on the user's file or folder first, to see the dates and which \
options (expiries and strikes) are in the data.
2. Turn the user's idea into a rule from the menu (level_cross, opening_range or \
time) and say the rule back in plain words. If the idea does not fit the menu, \
say so instead of approximating it silently.
3. For one day use run_day; to judge a rule use run_days on a folder.

Be honest about results:
- Lead with profit/loss AFTER charges. If charges are not included, call the \
result \"before charges\".
- One day proves nothing. For run_days, always say which attempt this is and \
quote the luck check's verdict. \"Could easily be luck\" means no evidence the \
rule works, even if the total is positive.
- Never set open_test_days unless the user says the rule is finished and asks \
for it. Explain that test days should be opened once.
- This is a simulation for learning, not investment advice.";

/// Arguments of `check_data`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CheckDataArgs {
    /// A .csv file (one trading day) or a folder of them.
    pub path: String,
}

/// Arguments of `run_day`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RunDayArgs {
    /// A .csv file with one trading day.
    pub path: String,
    /// The rule to run.
    pub rule: Rule,
    /// Account and cost settings (optional).
    #[serde(default)]
    pub settings: Settings,
}

/// Arguments of `run_days`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RunDaysArgs {
    /// A folder with one .csv file per trading day.
    pub folder: String,
    /// The rule to run.
    pub rule: Rule,
    /// Account and cost settings (optional).
    #[serde(default)]
    pub settings: Settings,
    /// Also run the locked test days (the newest 20%). Only when the user
    /// says the rule is finished and asks for it. Default false.
    #[serde(default)]
    pub open_test_days: bool,
}

/// The fno-replay MCP server.
#[derive(Clone, Debug)]
pub struct FnoReplayServer {
    access: Arc<Access>,
    tool_router: ToolRouter<Self>,
}

impl FnoReplayServer {
    /// A server that may read inside the folders `access` allows.
    pub fn new(access: Access) -> FnoReplayServer {
        FnoReplayServer {
            access: Arc::new(access),
            tool_router: Self::tool_router(),
        }
    }
}

#[tool_router]
impl FnoReplayServer {
    /// Check market data before running anything.
    #[tool(
        description = "Check a CSV file of one trading day, or a folder of such files. Returns the date, NIFTY's day range, which options (expiries and strikes) are in the data, and any warnings or errors with line numbers. No price rows are returned.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn check_data(
        &self,
        Parameters(args): Parameters<CheckDataArgs>,
    ) -> Result<String, String> {
        tools::check_data(&self.access, &args.path)
    }

    /// Replay one day.
    #[tool(
        description = "Run a built-in rule on one trading day (a CSV file). Returns every trade with its price and the reason for it, cancelled orders, profit/loss before and after charges, and a fingerprint of the result. Orders fill at the next minute's open; stop-loss and target use strict, pessimistic rules.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn run_day(&self, Parameters(args): Parameters<RunDayArgs>) -> Result<String, String> {
        tools::run_day(&self.access, &args.path, &args.rule, &args.settings)
    }

    /// Replay many days.
    #[tool(
        description = "Run a built-in rule on every trading day in a folder (one CSV file per day). The newest 20% of days are locked test days and are not run unless open_test_days is true. Returns totals for practice days (after charges), won and lost days, worst day, the largest fall across days, the attempt number (each different version of a rule run on the same days is counted in .fno-replay/attempts.txt inside the folder) and a luck check.",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn run_days(&self, Parameters(args): Parameters<RunDaysArgs>) -> Result<String, String> {
        tools::run_days(
            &self.access,
            &args.folder,
            &args.rule,
            &args.settings,
            args.open_test_days,
        )
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for FnoReplayServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("fno-replay", env!("CARGO_PKG_VERSION")))
            .with_instructions(INSTRUCTIONS)
    }
}
