//! Read only the category of a provider action. A start can update the live
//! line. Count each step once, without retaining a tool name, argument,
//! filename, output or private reasoning in the live line or saved cards.
use super::{Message, turn::Phase};
use serde_json::Value;
use togle_session::{
    ChatSteps,
    agent_work::{LiveStep, StepKind, StepState},
};

fn count(counts: &mut ChatSteps, kind: StepKind) {
    let count = match kind {
        StepKind::Command | StepKind::Code => &mut counts.commands,
        StepKind::Read => &mut counts.reads,
        StepKind::Change => &mut counts.changes,
        StepKind::Search | StepKind::Web => &mut counts.searches,
        _ => &mut counts.tools,
    };
    *count = count.saturating_add(1);
}

fn step(kind: StepKind, state: StepState) -> Message {
    let mut message = Message::marker(Phase::Progress);
    message.step = Some(LiveStep { kind, state });
    if state != StepState::Running {
        count(&mut message.steps, kind);
    }
    message
}

fn claude_kind(name: &str) -> Option<StepKind> {
    Some(match name {
        "" => return None,
        "Bash" | "PowerShell" | "Monitor" => StepKind::Command,
        "Read" | "NotebookRead" => StepKind::Read,
        "Edit" | "MultiEdit" | "Write" | "NotebookEdit" => StepKind::Change,
        "Grep" | "Glob" => StepKind::Search,
        "WebSearch" | "WebFetch" => StepKind::Web,
        "Agent" | "Task" => StepKind::Helper,
        "TodoWrite" | "TaskCreate" | "TaskUpdate" => StepKind::Plan,
        _ => StepKind::Tool,
    })
}

/// Newer Claude logs a start before the corresponding assistant block.
/// Only the assistant block contributes to the count.
pub(super) fn claude_start(row: &Value) -> Option<Message> {
    let name = row["name"].as_str()?;
    Some(step(claude_kind(name)?, StepState::Running))
}

pub(super) fn claude(mut message: Message, content: &Value) -> Message {
    let mut counts = ChatSteps::default();
    for block in content.as_array().into_iter().flatten() {
        if block["type"] != "tool_use" {
            continue;
        }
        if let Some(kind) = block["name"].as_str().and_then(claude_kind) {
            count(&mut counts, kind);
            message.step = Some(LiveStep {
                kind,
                state: StepState::Running,
            });
        }
    }
    message.with_steps(counts)
}

/// Older Hermes records indicate progress without a valid tool array.
/// SQLite returns a count only, never the contents of those calls.
pub(super) fn hermes(message: &mut Message, calls: u16) {
    message.phase = Phase::Progress;
    message.steps.tools = calls;
    if calls > 0 {
        message.step = Some(LiveStep {
            kind: StepKind::Tool,
            state: StepState::Running,
        });
    }
}

/// The raw Codex call often appears before a public start notification.
/// A completed item or event accounts for it, never both formats.
pub(super) fn codex_call(payload: &Value) -> Option<Message> {
    if !matches!(
        payload["type"].as_str(),
        Some("function_call" | "custom_tool_call")
    ) {
        return None;
    }
    let kind = match payload["name"].as_str()? {
        "exec_command" | "shell" | "shell_command" | "container.exec" | "local_shell" => {
            StepKind::Command
        }
        "apply_patch" => StepKind::Change,
        "update_plan" => StepKind::Plan,
        "spawn_agent" | "wait_agent" | "send_message" => StepKind::Helper,
        "web_search" | "web.run" => StepKind::Web,
        "view_image" => StepKind::Read,
        name if name.starts_with("mcp__") => StepKind::Tool,
        _ => return None,
    };
    Some(step(kind, StepState::Running))
}

pub(super) fn codex_item(kind: &str, started: bool) -> Option<Message> {
    let kind = match kind {
        "CommandExecution" | "commandExecution" => StepKind::Command,
        "FileChange" | "fileChange" => StepKind::Change,
        "WebSearch" | "webSearch" => StepKind::Web,
        "McpToolCall" | "mcpToolCall" | "DynamicToolCall" | "dynamicToolCall" => StepKind::Tool,
        "ImageView" | "imageView" => StepKind::Read,
        "CollabAgentToolCall" | "collabAgentToolCall" => StepKind::Helper,
        _ => return None,
    };
    let state = if started {
        StepState::Running
    } else {
        StepState::Done
    };
    Some(step(kind, state))
}

pub(super) fn codex_event(kind: &str) -> Option<Message> {
    let (item, started) = match kind {
        "exec_command_begin" => ("CommandExecution", true),
        "exec_command_end" => ("CommandExecution", false),
        "patch_apply_begin" => ("FileChange", true),
        "patch_apply_end" => ("FileChange", false),
        "web_search_begin" => ("WebSearch", true),
        "web_search_end" => ("WebSearch", false),
        "mcp_tool_call_begin" | "dynamic_tool_call_begin" => ("McpToolCall", true),
        "mcp_tool_call_end" | "dynamic_tool_call_end" => ("McpToolCall", false),
        "view_image_tool_call" => ("ImageView", false),
        _ => return None,
    };
    codex_item(item, started)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_named_tool_uses_can_contribute_and_names_never_leave_the_reader() {
        let event = claude(
            Message::marker(Phase::Progress),
            &json!([
                {"type":"tool_use","name":"Bash","input":{"command":"private"}},
                {"type":"tool_use","name":"Read"},
                {"type":"tool_use","name":"Edit"},
                {"type":"tool_use","name":"Grep"},
                {"type":"tool_use","name":"private_connector"},
                {"type":"tool_use","input":{}},
                {"type":"tool_result","name":"Bash","text":"private"},
                {"type":"thinking","name":"Read","text":"private"}
            ]),
        );
        assert_eq!(
            event.steps,
            ChatSteps {
                commands: 1,
                reads: 1,
                changes: 1,
                searches: 1,
                tools: 1
            }
        );
        assert!(!format!("{event:?}").contains("private"));
        assert_eq!(event.step.unwrap().label(), "Using a tool");
    }

    #[test]
    fn skip_unrecognized_records_and_duplicate_event_formats() {
        for (old, new) in [
            ("exec_command_end", "CommandExecution"),
            ("patch_apply_end", "fileChange"),
            ("web_search_end", "WebSearch"),
            ("dynamic_tool_call_end", "dynamicToolCall"),
        ] {
            let finished = codex_event(old).unwrap();
            assert!(finished.text.is_empty() && finished.phase == Phase::Progress);
            assert_eq!(finished.steps.total(), 1);
            assert_eq!(codex_item(new, false).unwrap().steps, finished.steps);
            assert!(codex_item(new, true).unwrap().steps.is_empty());
            assert!(codex_item(old, false).is_none() && codex_event(new).is_none());
        }
        for kind in ["reasoning", "tool_result", "agent_reasoning", "unknown"] {
            assert!(codex_item(kind, true).is_none() && codex_event(kind).is_none());
        }
    }
}
