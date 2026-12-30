//! How much of a plan is used, asked of the program that uses it. It costs nothing: no model answers.

use std::process::Stdio;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

use crate::ai::program::{Plan, Program};
use crate::tools::process::{Running, quiet};

const LONGEST: Duration = Duration::from_secs(45);

#[derive(Debug, Clone, PartialEq)]
pub struct Meter {
    /// "5 horas", "Semana".
    pub name: String,
    /// 0 to 100.
    pub used: f32,
    /// In seconds since 1970.
    pub resets: Option<i64>,
}

/// Nothing when the program does not say: signed out, a key instead of a plan, an older version.
pub async fn of(plan: &Plan) -> Vec<Meter> {
    let asking = async {
        match plan.program {
            Program::ClaudeCode => claude(plan).await,
            Program::Codex => codex(plan).await,
        }
    };
    tokio::time::timeout(LONGEST, asking).await.ok().flatten().unwrap_or_default()
}

async fn claude(plan: &Plan) -> Option<Vec<Meter>> {
    std::fs::create_dir_all(&plan.folder).ok()?;
    let mut command = quiet(&plan.path);
    command.args(["-p", "/usage", "--output-format", "stream-json", "--verbose", "--strict-mcp-config"]);
    command.args(["--no-session-persistence"]).current_dir(&plan.folder);
    command.env_remove("ANTHROPIC_AUTH_TOKEN").stdin(Stdio::null());
    let output = command.output().await.ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    let lines = text.lines().filter_map(|line| serde_json::from_str::<Value>(line).ok());
    lines.filter_map(|line| of_claude(&line)).next_back()
}

fn of_claude(line: &Value) -> Option<Vec<Meter>> {
    let rows = line["usage_report"]["rate_limits"]["limits"].as_array()?;
    let meter = |row: &Value| {
        let what = row["scope"]["model"]["display_name"].as_str().or(row["scope"]["surface"]["display_name"].as_str());
        let name = match row["group"].as_str().unwrap_or_default() {
            "session" => "5 horas",
            "weekly" => "Semana",
            other => other,
        };
        Some(Meter {
            name: what.map_or_else(|| name.to_owned(), |what| format!("{name}, {what}")),
            used: row["percent"].as_f64()? as f32,
            resets: row["resets_at"]
                .as_str()
                .and_then(|when| when.parse::<jiff::Timestamp>().ok())
                .map(jiff::Timestamp::as_second),
        })
    };
    Some(rows.iter().filter_map(meter).collect())
}

async fn codex(plan: &Plan) -> Option<Vec<Meter>> {
    let mut command = quiet(&plan.path);
    command.arg("app-server").env_remove("CODEX_API_KEY");
    let mut running = Running::start(command).ok()?;
    let mut to = running.0.stdin.take()?;
    let mut from = BufReader::new(running.0.stdout.take()?).lines();
    let version = env!("CARGO_PKG_VERSION");
    let hello = json!({"method": "initialize", "id": 1, "params": {"clientInfo": {"name": "navi", "title": "Navi", "version": version}}});
    to.write_all(format!("{hello}\n").as_bytes()).await.ok()?;
    while let Some(line) = from.next_line().await.ok()? {
        let Ok(said) = serde_json::from_str::<Value>(&line) else { continue };
        if said["id"] == 1 {
            let ask = json!({"method": "account/rateLimits/read", "id": 2});
            to.write_all(format!("{}\n{ask}\n", json!({"method": "initialized", "params": {}})).as_bytes())
                .await
                .ok()?;
        } else if said["id"] == 2 {
            return Some(of_codex(&said["result"]["rateLimits"]));
        }
    }
    None
}

fn of_codex(limits: &Value) -> Vec<Meter> {
    let meter = |name: &str| {
        let window = &limits[name];
        let used = window["usedPercent"].as_f64()? as f32;
        let minutes = window["windowDurationMins"].as_i64().unwrap_or(0);
        let name = match minutes {
            0 => "Uso".to_owned(),
            10_080 => "Semana".to_owned(),
            minutes if minutes % 1440 == 0 => format!("{} dias", minutes / 1440),
            minutes if minutes % 60 == 0 => format!("{} horas", minutes / 60),
            minutes => format!("{minutes} min"),
        };
        Some(Meter { name, used, resets: window["resetsAt"].as_i64() })
    };
    ["primary", "secondary"].into_iter().filter_map(meter).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_programs_say_how_much_is_used() {
        let line = json!({"type": "assistant", "usage_report": {"session": {}, "rate_limits": {"limits": [
            {"kind": "session", "group": "session", "percent": 42.5, "resets_at": "2026-12-30T18:00:00Z", "severity": "normal", "is_active": true},
            {"kind": "weekly_all", "group": "weekly", "percent": 10, "resets_at": null, "scope": null, "severity": "normal", "is_active": false},
            {"kind": "weekly_scoped", "group": "weekly", "percent": 91, "resets_at": "2027-01-02T00:00:00+00:00",
             "scope": {"model": {"display_name": "Opus"}}, "severity": "warning", "is_active": true},
        ]}}});
        let meters = of_claude(&line).expect("the report");
        let names: Vec<&str> = meters.iter().map(|meter| meter.name.as_str()).collect();
        assert_eq!(names, ["5 horas", "Semana", "Semana, Opus"]);
        assert_eq!((meters[0].used, meters[0].resets, meters[1].resets), (42.5, Some(1_798_653_600), None));
        assert!(of_claude(&json!({"type": "assistant", "usage_report": {"rate_limits": null}})).is_none());

        let limits = json!({"primary": {"usedPercent": 25, "windowDurationMins": 300, "resetsAt": 1_730_947_200},
            "secondary": {"usedPercent": 3, "windowDurationMins": 10_080, "resetsAt": 1}});
        let meters = of_codex(&limits);
        assert_eq!(meters[0], Meter { name: "5 horas".into(), used: 25.0, resets: Some(1_730_947_200) });
        assert_eq!(meters[1].name, "Semana");
    }
}
