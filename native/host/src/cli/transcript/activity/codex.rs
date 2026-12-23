//! The steps in the records of Codex. A call stands in the record while it
//! runs, and a finished item tells how it went. The rules follow
//! codex-history.ts.
use super::{
    Scan,
    detail::{Holds, Place, marked},
    facts::{Waits, items},
    records::stamp,
    shell::script,
    turn::{Call, span},
};
use crate::cli::{
    ResumeRecord,
    transcript::{jsonl, turn::Phase},
};
use serde_json::{Map, Value};
use togle_session::{AgentModel, StepKind, StepState};

/// Most records hold what the model gets. They are long, and no step needs
/// them.
pub(super) fn matters(line: &[u8]) -> bool {
    let head = &line[..line.len().min(400)];
    ["event_msg", "turn_context", "_call"]
        .iter()
        .any(|word| head.windows(word.len()).any(|part| part == word.as_bytes()))
}

pub(super) fn record(row: &Value, place: u64, source: &ResumeRecord, scan: &mut Scan) {
    let p = &row["payload"];
    let at = stamp(row);
    let boundary = jsonl::codex(row, source, place, &mut scan.cursor);
    match row["type"].as_str() {
        Some("turn_context") => model(scan, &p["model"], &p["effort"], None),
        Some("response_item") => call(scan, p, place, at),
        Some("event_msg") if p["thread_id"].is_null() || p["thread_id"] == source.thread => {
            event(scan, p, place, at);
        }
        _ => {}
    }
    match boundary {
        Ok(Some(message)) if message.user => {
            scan.turn.asked();
            scan.facts.asked(place);
        }
        Ok(Some(message)) if !message.text.is_empty() => {
            if message.phase == Phase::Final {
                scan.turn.answered(place);
            } else {
                scan.turn.spoke();
            }
        }
        _ => {}
    }
}

fn model(scan: &mut Scan, model: &Value, effort: &Value, tier: Option<&Value>) {
    let Some(model) = model.as_str().filter(|model| !model.is_empty()) else {
        return;
    };
    let before = scan.facts.model.as_ref().is_some_and(|model| model.fast);
    scan.facts.model = Some(AgentModel {
        model: model.to_owned(),
        effort: effort.as_str().map(str::to_owned),
        fast: tier.map_or(before, |tier| tier == "priority"),
    });
}

/// A call of the model. Its finished item comes later.
fn call(scan: &mut Scan, p: &Value, place: u64, at: Option<u64>) {
    let Some(id) = p["call_id"].as_str() else {
        return;
    };
    let call = Call {
        id: place + 1,
        call: Some(id),
        at,
    };
    match p["type"].as_str() {
        Some("function_call") => {
            let given = p["arguments"].as_str().unwrap_or_default();
            let given: Value = serde_json::from_str(given).unwrap_or_default();
            match p["name"].as_str().unwrap_or_default() {
                "exec_command" | "shell" | "shell_command" | "container.exec" | "local_shell" => {
                    let command = [&given["cmd"], &given["command"]];
                    let command = command.into_iter().find(|command| !command.is_null());
                    let command = command.map(script).unwrap_or_default();
                    scan.turn.begin(&call, StepKind::Command, &command);
                }
                "update_plan" => {
                    let plan = Waits::Plan(items(&given["plan"], "step"));
                    scan.facts.wait(Some(id), plan);
                }
                name => {
                    let tool = name
                        .strip_prefix("mcp__")
                        .and_then(|name| name.split_once("__"));
                    if let Some((server, tool)) = tool {
                        let tool = format!("{server}: {tool}");
                        scan.turn.begin(&call, StepKind::Tool, &tool);
                    }
                }
            }
        }
        Some("function_call_output" | "custom_tool_call_output") => {
            let said = output(&p["output"]);
            if let Some(Waits::Plan(items)) = scan.facts.result(id)
                && !said.starts_with("unsupported call")
                && !said.starts_with("failed")
            {
                scan.facts.listed(items);
            }
            // A finished item says more. Some versions don't write one.
            if let Some(step) = scan.turn.of(id)
                && step.state == StepState::Running
                && !said.contains("Process running with session ID")
            {
                step.state = match exit_code(&said) {
                    Some(code) if code != 0 => StepState::Failed,
                    _ => StepState::Done,
                };
                step.took = span(step.at, at);
                if step.kind == StepKind::Command && !printed(&said).trim().is_empty() {
                    step.more = Place {
                        holds: Holds::Output,
                        at: place,
                        part: 0,
                    }
                    .key();
                }
            }
        }
        _ => {}
    }
}

/// The text of a result. It can come in parts.
fn output(value: &Value) -> String {
    if let Some(text) = value.as_str() {
        return text.to_owned();
    }
    let parts = value.as_array().into_iter().flatten();
    let parts = parts.filter_map(|part| part["text"].as_str());
    parts.collect::<Vec<_>>().join("\n")
}

/// What the program printed, below what Codex says about it.
fn printed(said: &str) -> &str {
    said.split_once("Output:\n").map_or(said, |(_, rest)| rest)
}

fn exit_code(said: &str) -> Option<i64> {
    let head = said.split("Output:\n").next()?;
    ["Process exited with code ", "Exit code: "]
        .iter()
        .find_map(|label| {
            let rest = head.split_once(label)?.1;
            rest.split_whitespace().next()?.parse().ok()
        })
}

/// `{"secs": 1, "nanos": 500000000}` in milliseconds.
fn duration(value: &Value) -> Option<u64> {
    let seconds = value["secs"].as_u64()?;
    let rest = value["nanos"].as_u64().unwrap_or(0) / 1_000_000;
    Some(seconds.saturating_mul(1000) + rest)
}

fn event(scan: &mut Scan, p: &Value, place: u64, at: Option<u64>) {
    let kind = p["type"].as_str().unwrap_or_default();
    if kind == "thread_settings_applied" {
        let settings = &p["thread_settings"];
        let tier = Some(&settings["service_tier"]);
        model(scan, &settings["model"], &settings["reasoning_effort"], tier);
        return;
    }
    // Newer versions write a finished item, older ones an event of its own.
    let (item, kind) = match kind {
        "item_completed" if scan.cursor.paginated => {
            (&p["item"], p["item"]["type"].as_str().unwrap_or_default())
        }
        "exec_command_end" if !scan.cursor.paginated => (p, "CommandExecution"),
        "patch_apply_end" if !scan.cursor.paginated => (p, "FileChange"),
        "mcp_tool_call_end" if !scan.cursor.paginated => (p, "McpToolCall"),
        "web_search_end" if !scan.cursor.paginated => (p, "WebSearch"),
        "view_image_tool_call" if !scan.cursor.paginated => (p, "ImageView"),
        "agent_reasoning" if !scan.cursor.paginated => (p, "Reasoning"),
        _ => return,
    };
    let id = item["id"].as_str().or_else(|| item["call_id"].as_str());
    let began = p["started_at_ms"].as_u64();
    let call = Call {
        id: place + 1,
        call: id,
        at: began.or(at),
    };
    let took = duration(&item["duration"]).or_else(|| span(began, p["completed_at_ms"].as_u64()));
    let of = |holds| Place {
        holds,
        at: place,
        part: 0,
    };
    match kind {
        "CommandExecution" => {
            let command = script(&item["command"]);
            scan.turn.begin(&call, StepKind::Command, &command);
            let Some(step) = id.and_then(|id| scan.turn.of(id)) else {
                return;
            };
            let code = item["exit_code"].as_i64().unwrap_or(0);
            step.state = match item["status"].as_str() {
                Some("declined") => StepState::Refused,
                Some("failed") => StepState::Failed,
                _ if code != 0 => StepState::Failed,
                _ => StepState::Done,
            };
            step.took = took;
            if !ran(item).trim().is_empty() {
                step.more = of(Holds::Output).key();
            }
        }
        "FileChange" => {
            let done = item["status"] == "completed" || item["success"] == true;
            let changes = changes(item);
            let files = changes.iter().map(|(file, _)| file.clone()).collect();
            if !done {
                return;
            }
            let opens = changes.iter().any(|(_, change)| !lines(change).is_empty());
            if let Some(step) = scan.turn.change(&call, files) {
                step.state = StepState::Done;
                step.more = of(Holds::Change).key().filter(|_| opens);
            }
        }
        "Reasoning" => {
            let more = of(Holds::Thought).key();
            let more = more.filter(|_| !thought(item).is_empty());
            scan.turn.thought(&Call { call: None, ..call }, took, more);
        }
        "WebSearch" => {
            let action = &item["action"];
            let what = [&item["query"], &action["url"], &action["query"]];
            let what = what.iter().filter_map(|what| what.as_str());
            let what = what.into_iter().find(|what| !what.trim().is_empty());
            let step = scan.turn.begin(&call, StepKind::Web, what.unwrap_or_default());
            if let Some(step) = step {
                step.state = StepState::Done;
                step.took = took;
            }
        }
        "McpToolCall" => {
            let asked = Some(&item["invocation"]).filter(|asked| asked.is_object());
            let asked = asked.unwrap_or(item);
            let name = [&asked["server"], &asked["tool"]];
            let name: Vec<_> = name.iter().filter_map(|name| name.as_str()).collect();
            scan.turn.begin(&call, StepKind::Tool, &name.join(": "));
            let failed = item["status"] == "failed"
                || !item["error"].is_null()
                || !item["result"]["Err"].is_null();
            if let Some(step) = id.and_then(|id| scan.turn.of(id)) {
                step.state = if failed { StepState::Failed } else { StepState::Done };
                step.took = took;
            }
        }
        "ImageView" => scan.turn.read(&call, &file(item["path"].as_str().unwrap_or_default())),
        _ => {}
    }
}

/// A file of this computer, also when Codex gives its address.
fn file(path: &str) -> String {
    let Some(rest) = path.strip_prefix("file://") else {
        return path.to_owned();
    };
    let drive = rest.strip_prefix('/').filter(|rest| rest.as_bytes().get(1) == Some(&b':'));
    drive.unwrap_or(rest).replace("%20", " ")
}

/// What a command printed.
fn ran(item: &Value) -> String {
    let whole = ["aggregated_output", "formatted_output"];
    let mut whole = whole.iter().filter_map(|field| item[*field].as_str());
    if let Some(text) = whole.find(|text| !text.trim().is_empty()) {
        return text.to_owned();
    }
    let parts = ["stdout", "stderr"];
    let parts = parts.iter().filter_map(|field| item[*field].as_str());
    let parts: Vec<_> = parts.filter(|part| !part.trim().is_empty()).collect();
    parts.join("\n")
}

/// The files of a change, each with how it changed.
fn changes(item: &Value) -> Vec<(String, Value)> {
    if let Some(files) = item["changes"].as_object() {
        let changes = Map::iter(files);
        return changes
            .map(|(file, change)| (file.clone(), change.clone()))
            .collect();
    }
    let list = item["changes"].as_array().into_iter().flatten();
    list.filter_map(|change| Some((change["path"].as_str()?.to_owned(), change.clone())))
        .collect()
}

fn lines(change: &Value) -> String {
    let kind = [&change["type"], &change["kind"]["type"], &change["kind"]];
    let kind = kind.iter().find_map(|kind| kind.as_str());
    let text = ["unified_diff", "diff", "content"];
    let text = text.iter().find_map(|field| change[*field].as_str());
    let text = text.unwrap_or_default();
    let is_diff = ["@@", "---", "diff "].iter().any(|start| text.starts_with(start));
    match kind {
        _ if text.is_empty() || is_diff => text.to_owned(),
        Some("add") => marked('+', text),
        Some("delete") => marked('-', text),
        _ => text.to_owned(),
    }
}

/// The words of a thought: its summary, then its text.
fn thought(item: &Value) -> String {
    let fields = ["summary_text", "summary", "raw_content", "content", "text"];
    let parts = fields.iter().flat_map(|field| match &item[*field] {
        Value::Array(parts) => parts.iter().collect(),
        Value::Null => Vec::new(),
        one => vec![one],
    });
    let parts = parts.filter_map(|part| part.as_str().or_else(|| part["text"].as_str()));
    let parts: Vec<_> = parts.filter(|part| !part.trim().is_empty()).collect();
    parts.join("\n\n").trim().to_owned()
}

/// What a step opens to, from its record. `file` picks one of a change.
pub(super) fn holds(row: &Value, place: Place, file: usize) -> Option<String> {
    let p = &row["payload"];
    let item = if p["item"].is_object() { &p["item"] } else { p };
    match place.holds {
        Holds::Thought => Some(thought(item)),
        Holds::Change => Some(lines(&changes(item).get(file)?.1)),
        Holds::Output if row["type"] == "response_item" => {
            Some(printed(&output(&p["output"])).to_owned())
        }
        Holds::Output => Some(ran(item)),
    }
}
