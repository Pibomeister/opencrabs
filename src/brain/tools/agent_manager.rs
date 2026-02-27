//! Agent Manager Tool
//!
//! Lets the LLM agent manage sibling AI services (NanoClaw, TinyClaw, OpenCrabs)
//! by resetting their message history, restarting them, or checking their status.

use super::error::Result;
use super::r#trait::{Tool, ToolCapability, ToolExecutionContext, ToolResult};
use async_trait::async_trait;
use serde_json::Value;
use tokio::process::Command;

pub struct AgentManagerTool;

// --- service descriptors ---------------------------------------------------

struct ServiceInfo {
    name: &'static str,
    label: Option<&'static str>,
    plist: Option<String>,
    process_pattern: Option<&'static str>,
}

fn home() -> String {
    std::env::var("HOME").unwrap_or_else(|_| "/Users/picazosmacmini".into())
}

fn nanoclaw() -> ServiceInfo {
    let h = home();
    ServiceInfo {
        name: "NanoClaw",
        label: Some("com.nanoclaw"),
        plist: Some(format!("{h}/Library/LaunchAgents/com.nanoclaw.plist")),
        process_pattern: None,
    }
}

fn tinyclaw() -> ServiceInfo {
    ServiceInfo {
        name: "TinyClaw",
        label: None,
        plist: None,
        process_pattern: Some("queue-processor.js"),
    }
}

fn opencrabs() -> ServiceInfo {
    let h = home();
    ServiceInfo {
        name: "OpenCrabs",
        label: Some("com.opencrabs.agent"),
        plist: Some(format!(
            "{h}/Library/LaunchAgents/com.opencrabs.agent.plist"
        )),
        process_pattern: None,
    }
}

fn resolve_targets(target: &str) -> Vec<String> {
    match target {
        "all" => vec!["nanoclaw".into(), "tinyclaw".into(), "opencrabs".into()],
        other => vec![other.into()],
    }
}

// --- operations ------------------------------------------------------------

async fn run_cmd(program: &str, args: &[&str]) -> std::result::Result<String, String> {
    let output = Command::new(program)
        .args(args)
        .output()
        .await
        .map_err(|e| format!("Failed to run {program}: {e}"))?;
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    if output.status.success() {
        Ok(stdout)
    } else {
        Err(format!("{stdout}{stderr}"))
    }
}

async fn is_launchd_running(label: &str) -> bool {
    run_cmd("launchctl", &["list"])
        .await
        .map(|out| out.contains(label))
        .unwrap_or(false)
}

async fn is_process_running(pattern: &str) -> bool {
    run_cmd("pgrep", &["-f", pattern]).await.is_ok()
}

async fn service_status(svc: &ServiceInfo) -> String {
    let running = if let Some(label) = svc.label {
        is_launchd_running(label).await
    } else if let Some(pat) = svc.process_pattern {
        is_process_running(pat).await
    } else {
        false
    };
    let state = if running { "running" } else { "stopped" };
    format!("{}: {state}", svc.name)
}

async fn restart_launchd(svc: &ServiceInfo) -> String {
    let plist = match &svc.plist {
        Some(p) => p,
        None => return format!("{}: no plist configured", svc.name),
    };
    if is_launchd_running(svc.label.unwrap_or("")).await {
        let _ = run_cmd("launchctl", &["unload", plist]).await;
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    }
    match run_cmd("launchctl", &["load", plist]).await {
        Ok(_) => format!("{}: restarted", svc.name),
        Err(e) => format!("{}: restart failed — {e}", svc.name),
    }
}

async fn restart_tinyclaw_process() -> String {
    let _ = run_cmd("pkill", &["-f", "queue-processor.js"]).await;
    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    let h = home();
    let log = format!("{h}/.tinyclaw/logs/queue.log");
    let script = format!("cd {h}/.tinyclaw && nohup node dist/queue-processor.js >> {log} 2>&1 &");
    match run_cmd("bash", &["-c", &script]).await {
        Ok(_) => "TinyClaw: restarted".into(),
        Err(e) => format!("TinyClaw: restart failed — {e}"),
    }
}

async fn do_restart(target: &str) -> String {
    match target {
        "nanoclaw" => restart_launchd(&nanoclaw()).await,
        "tinyclaw" => restart_tinyclaw_process().await,
        "opencrabs" => restart_launchd(&opencrabs()).await,
        other => format!("Unknown target: {other}"),
    }
}

async fn reset_sqlite(db_path: &str, db_name: &str) -> String {
    if !std::path::Path::new(db_path).exists() {
        return format!("  {db_name}: not found, skipped");
    }
    match run_cmd("sqlite3", &[db_path, "DELETE FROM messages; VACUUM;"]).await {
        Ok(_) => format!("  {db_name}: cleared"),
        Err(e) => format!("  {db_name}: error — {e}"),
    }
}

async fn do_reset(target: &str) -> String {
    let h = home();
    match target {
        "nanoclaw" => {
            // Stop, clear DB, restart
            let svc = nanoclaw();
            if let Some(plist) = &svc.plist {
                if is_launchd_running(svc.label.unwrap_or("")).await {
                    let _ = run_cmd("launchctl", &["unload", plist]).await;
                    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                }
            }
            let db = format!("{h}/nanoclaw/store/messages.db");
            let mut out = format!(
                "NanoClaw: reset\n{}",
                reset_sqlite(&db, "messages.db").await
            );
            out.push('\n');
            out.push_str(&restart_launchd(&nanoclaw()).await);
            out
        }
        "tinyclaw" => {
            let _ = run_cmd("pkill", &["-f", "queue-processor.js"]).await;
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            let queue_dir = format!("{h}/.tinyclaw/queue/incoming");
            let count = std::fs::read_dir(&queue_dir)
                .map(|rd| {
                    rd.filter(|e| {
                        e.as_ref().ok().map_or(false, |e| {
                            e.path().extension().map_or(false, |ext| ext == "json")
                        })
                    })
                    .count()
                })
                .unwrap_or(0);
            let _ = run_cmd("bash", &["-c", &format!("rm -f {queue_dir}/*.json")]).await;
            let mut out = format!("TinyClaw: reset (removed {count} queued messages)");
            out.push('\n');
            out.push_str(&restart_tinyclaw_process().await);
            out
        }
        "opencrabs" => {
            let svc = opencrabs();
            if let Some(plist) = &svc.plist {
                if is_launchd_running(svc.label.unwrap_or("")).await {
                    let _ = run_cmd("launchctl", &["unload", plist]).await;
                    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                }
            }
            let db1 = format!("{h}/.opencrabs/opencrabs.db");
            let db2 = format!("{h}/.opencrabs/memory/memory.db");
            let mut out = "OpenCrabs: reset\n".to_string();
            out.push_str(&reset_sqlite(&db1, "opencrabs.db").await);
            out.push('\n');
            out.push_str(&reset_sqlite(&db2, "memory.db").await);
            out.push('\n');
            out.push_str(&restart_launchd(&opencrabs()).await);
            out
        }
        other => format!("Unknown target: {other}"),
    }
}

// --- Tool trait -------------------------------------------------------------

#[async_trait]
impl Tool for AgentManagerTool {
    fn name(&self) -> &str {
        "agent_manager"
    }

    fn description(&self) -> &str {
        "Manage AI agent services running on this machine (NanoClaw, TinyClaw, OpenCrabs). \
         Actions: status (check running state), restart (stop and start a service), \
         reset_messages (clear message history/queue and restart). \
         Targets: nanoclaw, tinyclaw, opencrabs, all."
    }

    fn input_schema(&self) -> Value {
        serde_json::json!({
            "type": "object",
            "properties": {
                "action": {
                    "type": "string",
                    "enum": ["status", "restart", "reset_messages"],
                    "description": "The action to perform"
                },
                "target": {
                    "type": "string",
                    "enum": ["nanoclaw", "tinyclaw", "opencrabs", "all"],
                    "description": "Which service to target (default: all)"
                }
            },
            "required": ["action"]
        })
    }

    fn capabilities(&self) -> Vec<ToolCapability> {
        vec![ToolCapability::SystemModification]
    }

    async fn execute(&self, input: Value, _context: &ToolExecutionContext) -> Result<ToolResult> {
        let action = input.get("action").and_then(|v| v.as_str()).unwrap_or("");
        let target = input
            .get("target")
            .and_then(|v| v.as_str())
            .unwrap_or("all");

        let targets = resolve_targets(target);
        let mut results = Vec::new();

        match action {
            "status" => {
                for t in &targets {
                    let svc = match t.as_str() {
                        "nanoclaw" => nanoclaw(),
                        "tinyclaw" => tinyclaw(),
                        "opencrabs" => opencrabs(),
                        other => {
                            results.push(format!("Unknown: {other}"));
                            continue;
                        }
                    };
                    results.push(service_status(&svc).await);
                }
            }
            "restart" => {
                for t in &targets {
                    results.push(do_restart(t).await);
                }
            }
            "reset_messages" => {
                for t in &targets {
                    results.push(do_reset(t).await);
                }
            }
            other => {
                return Ok(ToolResult::error(format!(
                    "Unknown action: {other}. Use status, restart, or reset_messages."
                )));
            }
        }

        Ok(ToolResult::success(results.join("\n")))
    }
}
