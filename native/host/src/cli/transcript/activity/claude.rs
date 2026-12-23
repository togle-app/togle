//! The steps in the records of Claude Code. Each part of an answer has a
//! record of its own, and so has each result. The rules follow
//! claude-sessions.ts.
use super::{
    Scan,
    detail::{Holds, Place, clean, marked},
    facts::{Waits, items},
    records::stamp,
    turn::{Call, name, span},
};
use crate::cli::{
    ResumeRecord,
    transcript::{claude as rules, turn::Phase},
};
use regex::Regex;
use serde_json::Value;
use std::sync::LazyLock;
use togle_session::{AgentModel, StepKind, StepState};

pub(super) fn record(row: &Value, place: u64, source: &ResumeRecord, scan: &mut Scan) {
    if row["isSidechain"] == true {
        return;
    }
    let at = stamp(row);
    let message = &row["message"];
    let blocks = message["content"].as_array().into_iter().flatten();
    if let Some(model) = picked(row).or_else(|| answers_with(row)) {
        scan.facts.model = Some(model);
    }
    match row["type"].as_str() {
        // A call that runs can stand here before the record of the answer.
        Some("call-started") => called(
            scan,
            &Call {
                id: place + 1,
                call: row["toolUseId"].as_str(),
                at,
            },
            row["name"].as_str().unwrap_or_default(),
            &row["input"],
        ),
        Some("assistant") => {
            for (part, block) in blocks.enumerate() {
                let call = Call {
                    id: place + part as u64 + 1,
                    call: block["id"].as_str(),
                    at,
                };
                match block["type"].as_str() {
                    Some("tool_use") => {
                        let name = block["name"].as_str().unwrap_or_default();
                        called(scan, &call, name, &block["input"]);
                    }
                    Some("thinking") => {
                        let took = row["thinkingDurationMs"].as_u64().filter(|_| part == 0);
                        let words = block["thinking"].as_str().unwrap_or_default();
                        let place = Place {
                            holds: Holds::Thought,
                            at: place,
                            part,
                        };
                        let more = if words.trim().is_empty() { None } else { place.key() };
                        scan.turn.thought(&Call { call: None, ..call }, took, more);
                    }
                    Some("text") if !text(&block["text"]).trim().is_empty() => scan.turn.spoke(),
                    _ => {}
                }
            }
        }
        Some("user") => {
            let results: Vec<_> = blocks
                .filter(|block| block["type"] == "tool_result")
                .collect();
            for (part, block) in results.iter().enumerate() {
                // The record's own account is of its one result.
                let account = Some(&row["toolUseResult"]).filter(|_| results.len() == 1);
                let place = Place {
                    holds: Holds::Output,
                    at: place,
                    part,
                };
                ended(scan, block, account.unwrap_or(&Value::Null), place, at);
            }
            if row["origin"]["kind"] == "task-notification" {
                scan.facts.notice(&text(&message["content"]));
            }
        }
        Some("queue-operation") => scan.facts.notice(&text(&row["content"])),
        Some("attachment") => scan.facts.notice(&text(&row["attachment"]["prompt"])),
        _ => {}
    }
    match rules::record(row, source) {
        Ok(Some(message)) if message.phase == Phase::Final && !message.text.is_empty() => {
            if message.user {
                scan.turn.asked();
                scan.facts.asked(place);
            } else {
                scan.turn.answered(place);
            }
        }
        // A person can send a picture without words.
        Ok(Some(message)) if message.phase == Phase::Final && message.user => {
            scan.turn.asked();
            scan.facts.asked(place);
        }
        _ => {}
    }
}

fn text(content: &Value) -> String {
    if let Some(text) = content.as_str() {
        return text.to_owned();
    }
    let blocks = content.as_array().into_iter().flatten();
    let words = blocks.filter_map(|block| block["text"].as_str());
    words.collect::<Vec<_>>().join("\n\n")
}

/// The model that gave this answer.
fn answers_with(row: &Value) -> Option<AgentModel> {
    let message = &row["message"];
    let model = message["model"].as_str().filter(|_| row["type"] == "assistant")?;
    if model.is_empty() || model.starts_with('<') {
        return None;
    }
    let effort = [&row["effort"], &row["perTurnEffort"]];
    let effort = effort.iter().filter_map(|effort| effort.as_str());
    Some(AgentModel {
        model: model.to_owned(),
        effort: effort.into_iter().find(|text| !text.is_empty()).map(str::to_owned),
        fast: message["usage"]["speed"] == "fast",
    })
}

/// The model that a person picked in the terminal, before its first answer.
fn picked(row: &Value) -> Option<AgentModel> {
    static PICKED: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^<local-command-stdout>\s*Set model to `([^`]+)`([^<]*)</local-command-stdout>$")
            .expect("the pattern is constant")
    });
    static EFFORT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"`([A-Za-z][\w-]*)` effort\b|\beffort stays ([A-Za-z][\w-]*)")
            .expect("the pattern is constant")
    });
    let said = match row["type"].as_str()? {
        "system" if row["subtype"] == "local_command" => text(&row["content"]),
        "user" => text(&row["message"]["content"]),
        _ => return None,
    };
    if !said.contains("Set model to") {
        return None;
    }
    let said = clean(&said);
    let found = PICKED.captures(said.trim())?;
    let model = found[1].trim();
    let lower = model.to_lowercase();
    let model = model[..lower.strip_suffix("(default)").map_or(model.len(), str::len)].trim();
    let effort = EFFORT.captures(&found[2]);
    let effort = effort.and_then(|found| found.get(1).or(found.get(2)));
    (!model.is_empty()).then(|| AgentModel {
        model: model.to_owned(),
        effort: effort.map(|effort| effort.as_str().to_lowercase()),
        fast: false,
    })
}

/// A connector's tool reads "server: tool", and a skill has its name.
fn tool(name: &str, input: &Value) -> String {
    let connector = name
        .strip_prefix("mcp__")
        .and_then(|name| name.split_once("__"))
        .filter(|(server, tool)| !server.is_empty() && !tool.is_empty());
    if let Some((server, tool)) = connector {
        return format!("{server}: {tool}");
    }
    match input["skill"].as_str() {
        Some(skill) if name == "Skill" && !skill.is_empty() => format!("Skill: {skill}"),
        _ => name.to_owned(),
    }
}

fn called(scan: &mut Scan, call: &Call<'_>, tool_name: &str, input: &Value) {
    let given = |fields: &[&str]| {
        let mut texts = fields.iter().filter_map(|field| input[*field].as_str());
        texts.find(|text| !text.trim().is_empty())
    };
    let Scan { turn, facts, .. } = scan;
    let id = call.call;
    match tool_name {
        "Bash" | "PowerShell" | "Monitor" => {
            let Some(command) = given(&["command"]) else {
                return;
            };
            let monitor = tool_name == "Monitor";
            let label = if monitor { given(&["description"]) } else { None };
            let label = name(StepKind::Tool, label.unwrap_or(command));
            let label = label.split_whitespace().collect::<Vec<_>>().join(" ");
            facts.wait(id, Waits::Runs { label, monitor });
            turn.begin(call, StepKind::Command, command);
        }
        "Edit" | "Write" | "MultiEdit" | "NotebookEdit" => {
            let file = given(&["file_path", "notebook_path"]).map(str::to_owned);
            turn.change(call, file.into_iter().collect());
        }
        "Read" | "NotebookRead" => {
            turn.read(call, given(&["file_path", "notebook_path"]).unwrap_or_default());
        }
        "Grep" | "Glob" => {
            turn.begin(call, StepKind::Search, given(&["pattern"]).unwrap_or_default());
        }
        "WebFetch" | "WebSearch" => {
            turn.begin(call, StepKind::Web, given(&["url", "query"]).unwrap_or_default());
        }
        "Agent" | "Task" => {
            let what = given(&["description"]).unwrap_or("A helper");
            turn.begin(call, StepKind::Helper, what);
        }
        "TaskCreate" => {
            let subject = name(StepKind::Tool, given(&["subject"]).unwrap_or_default());
            if !subject.is_empty() {
                facts.wait(id, Waits::Item(subject));
            }
        }
        "TaskUpdate" => {
            let number = match &input["taskId"] {
                Value::Number(number) => number.to_string(),
                number => number.as_str().unwrap_or_default().to_owned(),
            };
            facts.update(&number, &input["status"], given(&["subject"]));
        }
        "TodoWrite" => facts.listed(items(&input["todos"], "content")),
        "" => {}
        other => {
            if matches!(other, "TaskStop" | "KillShell" | "KillBash")
                && let Some(ends) = given(&["task_id", "shell_id"])
            {
                facts.wait(id, Waits::Ends(ends.to_owned()));
            }
            turn.begin(call, StepKind::Tool, &tool(other, input));
        }
    }
}

/// What a command printed: the account of its record, else the result's text.
fn printed(account: &Value, block: &Value) -> String {
    let parts = [&account["stdout"], &account["stderr"]];
    if parts.iter().any(|part| part.is_string()) {
        let parts = parts.iter().filter_map(|part| part.as_str());
        let parts: Vec<_> = parts.filter(|part| !part.trim().is_empty()).collect();
        return parts.join("\n");
    }
    text(&block["content"])
}

/// How a command ended that did not work out.
fn failure(words: &str) -> StepState {
    let start: String = words.trim_start().chars().take(120).collect();
    let start = start.to_lowercase();
    let denied = |rest: &str| rest.find(" has been denied");
    if start.starts_with("[request interrupted") {
        StepState::Stopped
    } else if ["the user doesn't want", "user rejected", "the user rejected"]
        .iter()
        .any(|refusal| start.starts_with(refusal))
        || start
            .strip_prefix("permission to use ")
            .and_then(denied)
            .is_some_and(|name| (1..=40).contains(&name))
    {
        StepState::Refused
    } else {
        StepState::Failed
    }
}

/// The lines of a change, or every line of a new file.
fn changed(account: &Value) -> Option<String> {
    let hunks = account["structuredPatch"].as_array().into_iter().flatten();
    let hunks: Vec<_> = hunks
        .map(|hunk| {
            let number = |field: &str| hunk[field].as_i64().unwrap_or(0);
            let head = format!(
                "@@ -{},{} +{},{} @@",
                number("oldStart"),
                number("oldLines"),
                number("newStart"),
                number("newLines")
            );
            let lines = hunk["lines"].as_array().into_iter().flatten();
            let lines = lines.filter_map(Value::as_str);
            std::iter::once(head.as_str())
                .chain(lines)
                .collect::<Vec<_>>()
                .join("\n")
        })
        .collect();
    if !hunks.is_empty() {
        return Some(hunks.join("\n"));
    }
    let created = account["content"]
        .as_str()
        .filter(|content| account["type"] == "create" && !content.is_empty());
    created.map(|content| marked('+', content))
}

fn ended(scan: &mut Scan, block: &Value, account: &Value, place: Place, at: Option<u64>) {
    let Some(call) = block["tool_use_id"].as_str() else {
        return;
    };
    let failed = block["is_error"] == true;
    let words = text(&block["content"]);
    match scan.facts.result(call) {
        Some(Waits::Item(subject)) if !failed => {
            let id = &account["task"]["id"];
            let id = id.as_str().map(str::to_owned).or_else(|| {
                let id = id.as_u64().map(|id| id.to_string());
                id.or_else(|| numbered(&words))
            });
            if let Some(id) = id {
                scan.facts.add(id, subject);
            }
        }
        Some(Waits::Runs { label, monitor }) if !failed => {
            let field = if monitor { "taskId" } else { "backgroundTaskId" };
            if let Some(id) = account[field].as_str() {
                let since = at.unwrap_or_default();
                let limit = account["timeoutMs"]
                    .as_u64()
                    .filter(|_| account["persistent"] != true);
                let until = limit.map(|limit| since.saturating_add(limit));
                scan.facts.began(id, (label, monitor), since, until);
            }
        }
        Some(Waits::Ends(id)) if !failed => scan.facts.ended(&id),
        _ => {}
    }
    let Some(step) = scan.turn.of(call) else {
        return;
    };
    let took = span(step.at, at);
    step.state = match step.kind {
        _ if !failed => StepState::Done,
        StepKind::Command => failure(&words),
        _ => StepState::Failed,
    };
    match step.kind {
        StepKind::Change => {
            if !failed && changed(account).is_some() {
                step.more = Place {
                    holds: Holds::Change,
                    ..place
                }
                .key();
            }
        }
        StepKind::Command => {
            step.took = took;
            if !printed(account, block).trim().is_empty() {
                step.more = place.key();
            }
        }
        // It works on its own from here, and nothing tells for how long.
        StepKind::Helper if account["isAsync"] == true => {}
        StepKind::Helper => step.took = took,
        _ => {
            let seconds = account["durationSeconds"].as_f64();
            let told = account["durationMs"]
                .as_f64()
                .or_else(|| seconds.map(|seconds| seconds * 1000.));
            let told = told.filter(|told| *told >= 0.).map(|told| told as u64);
            step.took = told.or(took);
        }
    }
}

/// "Task #3 created successfully" has the number of the item.
fn numbered(words: &str) -> Option<String> {
    let (_, rest) = words.split_once('#')?;
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    (!digits.is_empty()).then_some(digits)
}

/// What a step opens to, from its record.
pub(super) fn holds(row: &Value, place: Place) -> Option<String> {
    let mut blocks = row["message"]["content"].as_array()?.iter();
    if place.holds == Holds::Thought {
        let block = blocks.nth(place.part)?;
        return Some(block["thinking"].as_str()?.to_owned());
    }
    let results: Vec<_> = blocks
        .filter(|block| block["type"] == "tool_result")
        .collect();
    let account = Some(&row["toolUseResult"]).filter(|_| results.len() == 1);
    let account = account.unwrap_or(&Value::Null);
    let block = results.get(place.part)?;
    if place.holds == Holds::Change {
        return changed(account).filter(|_| block["is_error"] != true);
    }
    Some(printed(account, block))
}
