//! `banc-session bridge-check`: what Banc assumes about Resolve, tried on
//! the open one. A person runs it once per system and per Resolve version,
//! and the report goes in `docs/resolve-behavior.md`.

use std::io::Write;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::Context;
use banc_platform::logging::capture;
use banc_platform::machine;
use banc_resolve::bridge::BridgeError;
use banc_resolve::script::ScriptBridge;
use serde_json::{json, Value};

/// Time given to the agent to take the events before this program ends.
const REPORT_TIME: Duration = Duration::from_secs(2);

/// Prints the report, or why there is none. False if there is none.
pub fn run(events: capture::Receiver, socket: PathBuf) -> anyhow::Result<bool> {
    let start = Instant::now();
    tracing::info!(name: "bridge_check_started", "trying the bridge in a temporary Resolve project");
    let result = ScriptBridge::new()?.check();
    let elapsed_ms = start.elapsed().as_millis() as u64;
    match &result {
        Ok(_) => {
            tracing::info!(name: "bridge_check_finished", elapsed_ms, "bridge check finished");
        }
        Err(error) => {
            tracing::warn!(name: "bridge_check_failed", elapsed_ms, "bridge check: {error}");
        }
    }
    let succeeded = result.is_ok();
    let text = serde_json::to_string_pretty(&report(result))?;
    writeln!(std::io::stdout(), "{text}").context("writing the report")?;

    // `forward` only returns when the program ends.
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("starting the runtime")?;
    let _ = runtime.block_on(async {
        tokio::time::timeout(REPORT_TIME, capture::forward(events, socket)).await
    });
    Ok(succeeded)
}

fn report(result: Result<Value, BridgeError>) -> Value {
    let mut report = match result {
        Ok(report) => report,
        Err(error) => json!({ "error": error.code(), "message": error.to_string() }),
    };
    report["banc"] = json!(banc_proto::VERSION);
    report["system"] = json!({
        "os": machine::OS,
        "version": machine::os_version(),
        "arch": machine::ARCH,
    });
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failure_is_a_report_too() {
        let failed = report(Err(BridgeError::ResolveClosed));
        assert_eq!(failed["error"], "resolve_closed");
        assert_eq!(failed["system"]["os"], machine::OS);
        let done = report(Ok(json!({ "checks": [] })));
        assert_eq!(done["checks"], json!([]));
        assert!(done.get("error").is_none());
    }
}
