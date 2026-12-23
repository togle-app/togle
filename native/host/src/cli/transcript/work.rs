//! Recognize completed work records from a verified CLI turn. The tool
//! name is only a classifier. Never copy a name, path, arguments or output.
use super::{Message, turn::Phase};
use serde_json::Value;
use togle_session::ChatSteps;

pub(super) fn claude(content: &Value) -> ChatSteps {
    let mut counts = ChatSteps::default();
    for block in content.as_array().into_iter().flatten() {
        if block["type"] != "tool_use" {
            continue;
        }
        let Some(name) = block["name"].as_str().filter(|name| !name.is_empty()) else {
            continue;
        };
        let count = match name {
            "Bash" | "PowerShell" => &mut counts.commands,
            "Read" | "NotebookRead" => &mut counts.reads,
            "Edit" | "MultiEdit" | "Write" | "NotebookEdit" => &mut counts.changes,
            "Grep" | "Glob" | "WebSearch" => &mut counts.searches,
            _ => &mut counts.tools,
        };
        *count = count.saturating_add(1);
    }
    counts
}

pub(super) fn codex(kind: &str, paginated: bool) -> Option<Message> {
    let mut counts = ChatSteps::default();
    // Never count both the original event and the paginated copy.
    match (paginated, kind) {
        (true, "CommandExecution" | "commandExecution") | (false, "exec_command_end") => {
            counts.commands = 1
        }
        (true, "FileChange" | "fileChange") | (false, "patch_apply_end") => counts.changes = 1,
        (true, "WebSearch" | "webSearch") | (false, "web_search_end") => counts.searches = 1,
        (true, "McpToolCall" | "mcpToolCall" | "DynamicToolCall" | "dynamicToolCall")
        | (false, "mcp_tool_call_end" | "dynamic_tool_call_end") => counts.tools = 1,
        _ => return None,
    }
    Some(Message::marker(Phase::Progress).with_steps(counts))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_named_tool_uses_can_contribute_and_names_never_leave_the_reader() {
        let counts = claude(&json!([
            {"type":"tool_use","name":"Bash","input":{"command":"private"}},
            {"type":"tool_use","name":"Read"},
            {"type":"tool_use","name":"Edit"},
            {"type":"tool_use","name":"Grep"},
            {"type":"tool_use","name":"private_connector"},
            {"type":"tool_use","input":{}},
            {"type":"tool_result","name":"Bash","text":"private"},
            {"type":"thinking","name":"Read","text":"private"}
        ]));
        assert_eq!(counts.total(), 5);
        assert_eq!(
            counts,
            ChatSteps {
                commands: 1,
                reads: 1,
                changes: 1,
                searches: 1,
                tools: 1
            }
        );
        assert!(!serde_json::to_string(&counts).unwrap().contains("private"));
    }

    #[test]
    fn skip_unrecognized_records_and_duplicate_event_formats() {
        for (kind, paginated) in [
            ("exec_command_end", false),
            ("fileChange", true),
            ("WebSearch", true),
            ("dynamic_tool_call_end", false),
        ] {
            let event = codex(kind, paginated).unwrap();
            assert!(event.text.is_empty() && event.phase == Phase::Progress);
            assert_eq!(event.steps.total(), 1);
            assert!(codex(kind, !paginated).is_none());
        }
        for kind in ["reasoning", "tool_result", "exec_command_begin", "unknown"] {
            assert!(codex(kind, false).is_none() && codex(kind, true).is_none());
        }
    }
}
