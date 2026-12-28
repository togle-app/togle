//! Display-only interpretation of the providers' records. A status never
//! authorizes input, approves a tool, or proves a checked task succeeded.
use super::prompt::Prompt;
use serde_json::Value;
use std::hash::{DefaultHasher, Hash, Hasher};
use togle_session::AgentStatus;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod unread;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Event {
    Work,
    Question(Option<u64>),
    Answer,
    Interrupted,
    Failed,
    /// The result of a specific call. An unrelated tool can complete
    /// while the agent still waits for the user.
    Reply(Option<u64>),
    /// An observation such as a command finishing. This proves neither
    /// an answer nor the start of another turn.
    ToolFinished,
}

/// Compare opaque tool call IDs without keeping input, output or raw IDs.
/// This is transient display state and never part of a permission check.
fn token(id: &Value) -> Option<u64> {
    let id = id.as_str().filter(|id| !id.is_empty())?;
    let mut key = DefaultHasher::new();
    id.hash(&mut key);
    Some(key.finish())
}

impl Event {
    pub(super) fn ended(self) -> bool {
        matches!(self, Self::Answer | Self::Interrupted | Self::Failed)
    }

    pub(super) fn waiting(self) -> bool {
        matches!(self, Self::Question(_))
    }

    pub(super) fn answered_by(self, result: Self) -> bool {
        matches!((self, result), (Self::Question(request), Self::Reply(reply))
            if request.is_none() || request == reply)
    }

    pub(super) fn status(self) -> AgentStatus {
        match self {
            Self::Work => AgentStatus::Working,
            Self::Question(_) => AgentStatus::Waiting,
            Self::Answer => AgentStatus::Ready,
            Self::Interrupted | Self::ToolFinished | Self::Reply(_) => AgentStatus::Idle,
            Self::Failed => AgentStatus::Failed,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Report {
    pub event: Event,
    pub at: u64,
    pub position: u64,
}

impl Report {
    pub(super) fn record(previous: &mut Option<Self>, mut event: Event, at: u64, position: u64) {
        if event == Event::ToolFinished {
            return;
        }
        if matches!(event, Event::Reply(_)) {
            if !previous.is_some_and(|r| r.event.answered_by(event)) {
                return;
            }
            event = Event::Work;
        }
        *previous = Some(Self {
            event,
            at,
            position,
        });
    }
}

/// Only these lifecycle events can say a Codex turn itself started or
/// stopped. In particular a printed answer alone cannot authorize a paste.
pub(super) fn codex_turn(payload: &Value) -> Option<Event> {
    use Event::*;
    Some(match payload["type"].as_str()? {
        "task_started" | "turn_started" => Work,
        "turn_aborted" | "task_aborted" | "turn_cancelled" | "turn_canceled"
        | "shutdown_complete" => Interrupted,
        "turn_failed" | "task_failed" => Failed,
        "task_complete" | "turn_complete" => match payload["status"].as_str() {
            Some("aborted" | "interrupted" | "cancelled" | "canceled") => Interrupted,
            _ if !payload["error"].is_null() => Failed,
            Some("completed" | "success" | "succeeded") | None => Answer,
            Some(_) => Failed,
        },
        _ => return None,
    })
}

/// A running PTY and a discovered CLI use the same interpreter. Keep only
/// the transition, never a tool argument, command, response or question.
pub(super) fn codex(row: &Value, thread: &str) -> Option<Event> {
    use Event::*;
    let p = &row["payload"];
    if !p["thread_id"].is_null() && p["thread_id"] != thread {
        return None;
    }
    if row["type"] == "response_item" {
        return match p["type"].as_str()? {
            "function_call" | "custom_tool_call" => match p["name"].as_str()? {
                "request_user_input" | "request_permissions" => {
                    Some(Question(token(&p["call_id"])))
                }
                _ => Some(Work),
            },
            "function_call_output" | "custom_tool_call_output" => Some(Reply(token(&p["call_id"]))),
            "message" if p["role"] == "assistant" => codex_message(p),
            _ => None,
        };
    }
    if row["type"] != "event_msg" {
        return None;
    }
    if let Some(event) = codex_turn(p) {
        return Some(event);
    }
    Some(match p["type"].as_str()? {
        "user_message" => Work,
        "error" if p["will_retry"] == true || p["willRetry"] == true => Work,
        "error" => Failed,
        "agent_message" => codex_message(p)?,
        "item_started" | "item_completed" => {
            let done = p["type"] == "item_completed";
            match p["item"]["type"].as_str()? {
                "AgentMessage" | "agentMessage" if done => codex_message(&p["item"])?,
                "AgentMessage" | "agentMessage" | "UserMessage" | "userMessage" => Work,
                "CommandExecution"
                | "commandExecution"
                | "FileChange"
                | "fileChange"
                | "McpToolCall"
                | "mcpToolCall"
                | "WebSearch"
                | "webSearch"
                | "DynamicToolCall"
                | "dynamicToolCall"
                | "ImageView"
                | "imageView"
                | "CollabAgentToolCall"
                | "collabAgentToolCall" => {
                    if done {
                        ToolFinished
                    } else {
                        Work
                    }
                }
                _ => return None,
            }
        }
        "request_user_input"
        | "request_permissions"
        | "exec_approval_request"
        | "apply_patch_approval_request"
        | "elicitation_request" => Question(token(&p["call_id"])),
        "exec_command_begin"
        | "patch_apply_begin"
        | "web_search_begin"
        | "mcp_tool_call_begin"
        | "dynamic_tool_call_begin" => Work,
        "exec_command_end"
        | "patch_apply_end"
        | "web_search_end"
        | "mcp_tool_call_end"
        | "dynamic_tool_call_end"
        | "view_image_tool_call" => ToolFinished,
        _ => return None,
    })
}

fn codex_message(message: &Value) -> Option<Event> {
    // Async delivery does not end a turn or block tools. The per-item
    // reader decides whether this call still has unanswered questions.
    if togle_session::codex_questions::public_call(message).is_some() {
        return Some(Event::Work);
    }
    if message["questions"]
        .as_array()
        .is_some_and(|q| !q.is_empty())
    {
        return Some(Event::Question(None));
    }
    match message["phase"].as_str()? {
        "final_answer" | "finalAnswer" | "final" => Some(Event::Answer),
        "progress" | "commentary" => Some(Event::Work),
        _ => None,
    }
}

pub(super) fn claude(row: &Value) -> Option<Event> {
    use Event::*;
    if row["isSidechain"] == true || row["isMeta"] == true || row["isCompactSummary"] == true {
        return None;
    }
    let message = &row["message"];
    let content = &message["content"];
    match row["type"].as_str()? {
        "call-started" if row["name"] == "AskUserQuestion" => Some(Question(token(&row["id"]))),
        "assistant" if row["isApiErrorMessage"] == true => Some(Failed),
        "assistant" if message["role"] == "assistant" && message["model"] != "<synthetic>" => {
            let blocks = content.as_array().into_iter().flatten();
            let mut tools = blocks
                .filter(|block| block["type"] == "tool_use")
                .peekable();
            if tools.peek().is_some() {
                return Some(
                    if let Some(ask) = tools.find(|tool| tool["name"] == "AskUserQuestion") {
                        Question(token(&ask["id"]))
                    } else {
                        Work
                    },
                );
            }
            match message["stop_reason"]
                .as_str()
                .or_else(|| message["stopReason"].as_str())
            {
                Some("end_turn" | "stop_sequence" | "final") => Some(Answer),
                Some("error" | "max_tokens" | "refusal") => Some(Failed),
                Some("interrupted" | "aborted") => Some(Interrupted),
                _ => Some(Work),
            }
        }
        "user" if message["role"] == "user" => {
            let interrupted =
                |s: &str| s.starts_with("[Request interrupted by user") && s.ends_with(']');
            if content.as_str().is_some_and(interrupted)
                || content.as_array().into_iter().flatten().any(|block| {
                    block["type"] == "text" && block["text"].as_str().is_some_and(interrupted)
                })
            {
                Some(Interrupted)
            } else {
                content
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|block| block["type"] == "tool_result")
                    .map(|result| Reply(token(&result["tool_use_id"])))
            }
        }
        _ => None,
    }
}

pub(super) fn hermes(user: bool, tools: bool, finish: &str) -> Event {
    use Event::*;
    match finish {
        _ if user => Work,
        "failed" | "error" | "length" | "content_filter" => Failed,
        "cancelled" | "canceled" | "interrupted" | "aborted" => Interrupted,
        _ if tools => Work,
        "stop" | "end_turn" | "completed" | "final" => Answer,
        _ => Work,
    }
}

/// The "finished turn" notification is consumed by the job monitor.
/// The list needs a stable result across polls, independent of that badge.
#[derive(Default)]
pub(super) struct Activity {
    seen: Option<Report>,
    event: Option<Event>,
    active: bool,
    waiting: bool,
    interrupts: u64,
}

impl Activity {
    /// A successful send clears a previous result right away. The send
    /// alone is not enough to mark the next return to the prompt as Ready.
    pub(super) fn sent(&mut self) {
        self.event = Some(Event::Work);
    }

    pub fn observe(
        &mut self,
        prompt: Prompt,
        confirmed_work: bool,
        rested: bool,
        report: Option<Report>,
        interrupts: u64,
    ) {
        use Event::*;
        let fresh = report.is_some() && report != self.seen;
        if fresh {
            self.seen = report;
            self.event = report.map(|r| r.event);
        }
        if self.interrupts != interrupts && (self.active || self.event.is_some_and(Event::waiting))
        {
            self.event = Some(Interrupted);
        }
        self.interrupts = interrupts;
        match prompt {
            Prompt::Working if confirmed_work => {
                if !self.active && !fresh {
                    self.event = Some(Work);
                }
                self.active = true;
            }
            Prompt::Waiting => {
                // Dismissing a question is not finishing a task.
                self.active = false;
                if !self.waiting && !fresh {
                    self.event = None;
                }
            }
            // The provider can announce it is done while the final screen
            // still shows the spinner, or a page covers the input box.
            Prompt::Ready | Prompt::Unknown if prompt == Prompt::Ready || rested => {
                if self.active && !matches!(self.event, Some(Question(_) | Interrupted | Failed)) {
                    self.event = Some(Answer);
                } else if matches!(self.event, Some(Work | Question(_))) {
                    self.event = None;
                }
                self.active = false;
            }
            Prompt::Typed => self.active = false,
            _ => {}
        }
        self.waiting = prompt == Prompt::Waiting;
    }

    pub fn status(&self, prompt: Prompt, commands: bool) -> AgentStatus {
        use AgentStatus::*;
        match prompt {
            Prompt::Waiting => Waiting,
            Prompt::Working | Prompt::Unknown if self.event.is_some_and(Event::waiting) => Waiting,
            _ if self.event == Some(Event::Failed) => Failed,
            Prompt::Working => Working,
            _ if commands => Watching,
            Prompt::Typed => Idle,
            _ if self.event == Some(Event::Answer) => Ready,
            Prompt::Unknown if self.event == Some(Event::Work) => Working,
            _ => Idle,
        }
    }
}
