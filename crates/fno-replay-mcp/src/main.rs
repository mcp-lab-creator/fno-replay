//! `fno-replay-mcp [FOLDER...]`: serve fno-replay over MCP on stdio.
//!
//! The server may read only inside the given folders (default: the folder
//! it is started in). Nothing is printed to stdout except MCP messages.

use std::path::PathBuf;
use std::process::ExitCode;

use fno_replay_mcp::tools::Access;
use fno_replay_mcp::FnoReplayServer;
use rmcp::ServiceExt;

const USAGE: &str = "\
fno-replay-mcp: an MCP server that lets AI assistants run fno-replay on your data.

Usage: fno-replay-mcp [FOLDER...]

The server may read only inside the given folders (default: the current folder).
It talks MCP over stdin/stdout, so it is started by an MCP client, for example:

  claude mcp add --scope user fno-replay -- fno-replay-mcp /path/to/your/data
";

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        eprint!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    if args.iter().any(|a| a == "-V" || a == "--version") {
        eprintln!("fno-replay-mcp {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    let roots: Vec<PathBuf> = if args.is_empty() {
        match std::env::current_dir() {
            Ok(d) => vec![d],
            Err(e) => {
                eprintln!("fno-replay-mcp: cannot read the current folder: {e}");
                return ExitCode::FAILURE;
            }
        }
    } else {
        args.iter().map(PathBuf::from).collect()
    };
    let access = match Access::new(roots) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("fno-replay-mcp: {e}");
            return ExitCode::FAILURE;
        }
    };
    let service = match FnoReplayServer::new(access)
        .serve(rmcp::transport::stdio())
        .await
    {
        Ok(s) => s,
        Err(e) => {
            eprintln!("fno-replay-mcp: could not start: {e}");
            return ExitCode::FAILURE;
        }
    };
    if let Err(e) = service.waiting().await {
        eprintln!("fno-replay-mcp: stopped with an error: {e}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
