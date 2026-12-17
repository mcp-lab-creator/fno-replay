//! Starts the real server program and talks MCP to it over stdin/stdout,
//! the way Claude Code and the Claude desktop app do.

use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Command, Stdio};

use serde_json::{json, Value};

struct Client {
    child: std::process::Child,
    out: BufReader<std::process::ChildStdout>,
}

impl Client {
    fn start(root: &Path) -> Client {
        let mut child = Command::new(env!("CARGO_BIN_EXE_fno-replay-mcp"))
            .arg(root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("server starts");
        let out = BufReader::new(child.stdout.take().unwrap());
        Client { child, out }
    }

    fn send(&mut self, message: &Value) {
        let stdin = self.child.stdin.as_mut().unwrap();
        writeln!(stdin, "{message}").unwrap();
        stdin.flush().unwrap();
    }

    fn request(&mut self, id: u64, method: &str, params: Value) -> Value {
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        let mut line = String::new();
        loop {
            line.clear();
            assert!(
                self.out.read_line(&mut line).unwrap() > 0,
                "server closed stdout"
            );
            let v: Value = serde_json::from_str(&line).expect("every stdout line is JSON");
            if v["id"] == json!(id) {
                return v;
            }
        }
    }

    fn call(&mut self, id: u64, tool: &str, arguments: Value) -> (bool, String) {
        let r = self.request(
            id,
            "tools/call",
            json!({"name": tool, "arguments": arguments}),
        );
        let result = &r["result"];
        let text = result["content"][0]["text"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        (result["isError"] == json!(true), text)
    }
}

#[test]
fn a_client_can_list_and_call_the_tools() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut c = Client::start(root);

    let init = c.request(
        1,
        "initialize",
        json!({
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": {"name": "test", "version": "0"}
        }),
    );
    let info = &init["result"];
    assert_eq!(info["serverInfo"]["name"], "fno-replay");
    assert!(info["capabilities"]["tools"].is_object());
    assert!(info["instructions"]
        .as_str()
        .unwrap()
        .contains("Lead with profit/loss AFTER charges"));
    c.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));

    let list = c.request(2, "tools/list", json!({}));
    let mut names: Vec<&str> = list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    names.sort_unstable();
    assert_eq!(names, ["check_data", "run_day", "run_days"]);
    let run_day = list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "run_day")
        .unwrap();
    let schema = run_day["inputSchema"].to_string();
    for word in [
        "level_cross",
        "opening_range",
        "stop_loss_pct",
        "otm_steps",
        "exit_time",
    ] {
        assert!(schema.contains(word), "run_day schema mentions {word}");
    }

    let day = "fno-replay/examples/data/synthetic-2025-11-24.csv";
    let (err, text) = c.call(3, "check_data", json!({"path": day}));
    assert!(!err, "{text}");
    assert!(text.contains("Trading day 2025-11-24"), "{text}");

    let (err, text) = c.call(
        4,
        "run_day",
        json!({
            "path": day,
            "rule": {
                "entry": {"type": "level_cross", "level": 26000, "direction": "above"},
                "quantity": 75, "stop_loss_pct": 20, "target_pct": 30
            }
        }),
    );
    assert!(!err, "{text}");
    assert!(
        text.contains("Profit/loss after charges: -947.67"),
        "{text}"
    );
    assert!(text.contains("Fingerprint: 8a6293d31ebb8fc1"), "{text}");

    // Mistakes come back as tool errors the assistant can read and fix.
    let (err, text) = c.call(
        5,
        "run_day",
        json!({"path": day, "rule": {"entry": {"type": "time", "at": "10:00"}, "quantity": 75}}),
    );
    assert!(err);
    assert!(text.contains("option.kind"), "{text}");
    let (err, text) = c.call(6, "check_data", json!({"path": "../Cargo.toml"}));
    assert!(err);
    assert!(text.contains("outside the folders"), "{text}");

    drop(c.child.stdin.take());
    let status = c.child.wait().unwrap();
    assert!(status.success(), "server exits cleanly when stdin closes");
}
