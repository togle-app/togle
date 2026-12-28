//! What an agent's own record says about its model, its tokens and its
//! context. The figures stay beside the read cursor, so a refresh takes only
//! the new records.
use crate::usage::{claude_tokens, codex_window};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;
use togle_session::{ContextUsage, LimitWindow, Provider, Usage, agent_work::AgentModel};

/// An archive keeps these with its place in the record, so they are right
/// again after a restart. The limits belong to the account and change in its
/// other conversations too, so they are only kept in memory.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(in crate::cli) struct Figures {
    #[serde(skip_serializing_if = "Option::is_none")]
    model: Option<AgentModel>,
    /// The running total of an agent that keeps one.
    #[serde(skip_serializing_if = "Option::is_none")]
    total: Option<u64>,
    #[serde(skip_serializing_if = "Messages::is_empty")]
    messages: Messages,
    #[serde(skip_serializing_if = "Option::is_none")]
    context: Option<Context>,
    /// The records before this place are not counted yet.
    #[serde(skip_serializing_if = "Option::is_none")]
    from: Option<u64>,
    #[serde(skip)]
    primary: Option<LimitWindow>,
    #[serde(skip)]
    secondary: Option<LimitWindow>,
    /// The model that `capacity` belongs to.
    #[serde(skip)]
    sized: Option<String>,
    #[serde(skip)]
    capacity: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Context {
    /// Nothing right after a compaction. The next message tells it.
    used: Option<u64>,
    /// 0 when the record does not say it.
    capacity: u64,
}

/// The tokens of all messages. Several records can belong to one message.
/// They follow each other, and the last one has its final figures.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Messages {
    total: u64,
    first: String,
    last: String,
    last_tokens: u64,
}

impl Messages {
    fn is_empty(&self) -> bool {
        self.last.is_empty()
    }

    fn add(&mut self, id: &str, tokens: u64) {
        if self.last == id {
            self.total = self.total.saturating_sub(self.last_tokens);
        } else {
            self.last = id.to_owned();
        }
        if self.first.is_empty() {
            self.first = id.to_owned();
        }
        self.total = self.total.saturating_add(tokens);
        self.last_tokens = tokens;
    }

    /// Puts the messages right before these in front of them.
    fn follow(&mut self, earlier: Self) {
        if self.is_empty() {
            *self = earlier;
        } else if !earlier.is_empty() {
            let shared = if earlier.last == self.first {
                earlier.last_tokens
            } else {
                0
            };
            self.total = self.total.saturating_add(earlier.total - shared);
            self.first = earlier.first;
        }
    }
}

impl Figures {
    pub(in crate::cli) fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// The first record that this run reads begins here.
    pub(in crate::cli) fn begin(&mut self, offset: u64) {
        self.from.get_or_insert(offset);
    }

    /// Where the records end that still have to be counted.
    pub(in crate::cli) fn earlier(&self) -> Option<u64> {
        // The newest running total covers everything before it.
        let known = self.total.is_some() && self.model.is_some() && self.context.is_some();
        self.from.filter(|&from| from > 0 && !known)
    }

    /// Puts the figures of the records right before these in front of them.
    pub(in crate::cli) fn follow(&mut self, earlier: Self, from: u64) {
        self.messages.follow(earlier.messages);
        self.model = self.model.take().or(earlier.model);
        self.total = self.total.or(earlier.total);
        self.context = self.context.take().or(earlier.context);
        if self.primary.is_none() && self.secondary.is_none() {
            self.primary = earlier.primary;
            self.secondary = earlier.secondary;
        }
        self.from = Some(from);
    }

    /// Whether a record can have figures, before anything reads all of it.
    pub(in crate::cli) fn mentions(provider: Provider, line: &[u8]) -> bool {
        let words: &[&str] = match provider {
            Provider::Claude => &["\"output_tokens\"", "\"compact_boundary\""],
            Provider::Codex => &[
                "\"token_count\"",
                "\"turn_context\"",
                "\"thread_settings_applied\"",
            ],
            Provider::Grok => &["\"turn_completed\""],
            Provider::Hermes | Provider::Antigravity => &[],
        };
        std::str::from_utf8(line).is_ok_and(|line| words.iter().any(|word| line.contains(word)))
    }

    /// Takes in a record of this conversation.
    pub(in crate::cli) fn record(&mut self, provider: Provider, thread: &str, row: &Value) {
        match provider {
            Provider::Claude => self.claude(row),
            Provider::Codex => self.codex(row, thread),
            Provider::Grok => {
                let update = &row["params"]["update"];
                if row["params"]["sessionId"] == thread
                    && update["sessionUpdate"] == "turn_completed"
                    && let Some(id) = update["prompt_id"]
                        .as_str()
                        .filter(|id| !id.is_empty() && id.len() <= 128)
                    && let Some(tokens) = update["usage"]["totalTokens"].as_u64()
                {
                    self.messages.add(id, tokens);
                }
            }
            Provider::Hermes | Provider::Antigravity => {}
        }
    }

    pub(in crate::cli) fn grok(&mut self, summary: &Value, signals: &Value, usage: &Value) {
        if let Some(model) = model_name(&summary["current_model_id"])
            .or_else(|| model_name(&signals["primaryModelId"]))
        {
            self.model = Some(AgentModel {
                model,
                effort: effort(&summary["reasoning_effort"]),
                fast: false,
            });
        }
        if let Some(total) = usage["session"]["totalTokens"].as_u64() {
            self.total = Some(total);
        }
        if let Some(used) = signals["contextTokensUsed"].as_u64() {
            self.context = Some(Context {
                used: Some(used),
                capacity: signals["contextWindowTokens"].as_u64().unwrap_or(0),
            });
        }
    }

    pub(in crate::cli) fn agy(
        &mut self,
        total: u64,
        context_used: Option<u64>,
        capacity: u64,
        model: Option<String>,
        effort: Option<String>,
    ) {
        if total > 0 {
            self.total = Some(total);
        }
        if let Some(used) = context_used.filter(|&n| n > 0) {
            self.context = Some(Context {
                used: Some(used),
                capacity,
            });
        }
        if let Some(model) = model
            .as_deref()
            .and_then(|name| model_name(&Value::String(name.to_owned())))
        {
            self.model = Some(AgentModel {
                model,
                effort,
                fast: false,
            });
        }
    }

    fn claude(&mut self, row: &Value) {
        if row["isSidechain"] == true {
            return;
        }
        if row["type"] == "system" && row["subtype"] == "compact_boundary" {
            // Its own count leaves out the instructions and the tools.
            self.context = Some(Context::default());
            return;
        }
        let message = &row["message"];
        if row["type"] != "assistant"
            || row["isMeta"] == true
            || row["isApiErrorMessage"] == true
            || message["model"] == "<synthetic>"
        {
            return;
        }
        let id = message["id"].as_str().filter(|id| id.len() <= 256);
        let usage = &message["usage"];
        if let (Some(id), Some(tokens)) = (id, claude_tokens(usage)) {
            self.messages.add(id, tokens);
            self.context = Some(Context {
                used: Some(tokens),
                capacity: 0,
            });
        }
        if let Some(model) = model_name(&message["model"]) {
            self.model = Some(AgentModel {
                model,
                effort: effort(&row["perTurnEffort"]).or_else(|| effort(&row["effort"])),
                fast: usage["speed"] == "fast",
            });
        }
    }

    fn codex(&mut self, row: &Value, thread: &str) {
        let p = &row["payload"];
        // A helper's work can stand in the record of the one that asked it.
        if !p["thread_id"].is_null() && p["thread_id"] != thread {
            return;
        }
        match (row["type"].as_str(), p["type"].as_str()) {
            (Some("turn_context"), _) => self.settings(p),
            (Some("event_msg"), Some("thread_settings_applied")) => {
                self.settings(&p["thread_settings"])
            }
            (Some("event_msg"), Some("token_count")) => {
                let info = &p["info"];
                if let Some(total) = info["total_token_usage"]["total_tokens"].as_u64() {
                    self.total = Some(total);
                }
                if let (Some(used), Some(capacity)) = (
                    info["last_token_usage"]["total_tokens"].as_u64(),
                    info["model_context_window"].as_u64().filter(|n| *n > 0),
                ) {
                    self.context = Some(Context {
                        used: Some(used),
                        capacity,
                    });
                }
                let limits = &p["rate_limits"];
                let primary = codex_window(limits, "primary");
                let secondary = codex_window(limits, "secondary");
                if primary.is_some() || secondary.is_some() {
                    self.primary = primary;
                    self.secondary = secondary;
                }
            }
            _ => {}
        }
    }

    fn settings(&mut self, settings: &Value) {
        let Some(model) = model_name(&settings["model"]) else {
            return;
        };
        let same = self.model.as_ref().filter(|prior| prior.model == model);
        let fast = match settings["service_tier"].as_str() {
            Some(tier) => matches!(tier, "priority" | "fast"),
            None => same.is_some_and(|prior| prior.fast),
        };
        self.model = Some(AgentModel {
            model,
            effort: effort(&settings["effort"]).or_else(|| effort(&settings["reasoning_effort"])),
            fast,
        });
    }

    /// Looks up how much context the model takes, once for each model.
    pub(in crate::cli) fn size(&mut self, home: &Path) {
        let Some(model) = self.model.as_ref().map(|model| &model.model) else {
            return;
        };
        if self.sized.as_ref() != Some(model) {
            self.capacity = listed(home, model)
                .or_else(|| documented(model))
                .unwrap_or_default();
            self.sized = Some(model.clone());
        }
    }

    pub(in crate::cli) fn snapshot(&self) -> Usage {
        let counted = self.from == Some(0) && !self.messages.is_empty();
        let context = self.context.as_ref().and_then(|context| {
            let used = context.used?;
            let capacity = context.capacity.max(self.capacity);
            Some(ContextUsage {
                used,
                // More than fits shows that this is not its size.
                capacity: if used > capacity { 0 } else { capacity },
                cost: None,
            })
        });
        Usage {
            model: self.model.clone(),
            session_tokens: self.total.or(counted.then_some(self.messages.total)),
            context,
            primary: self.primary.clone(),
            secondary: self.secondary.clone(),
        }
    }
}

fn model_name(name: &Value) -> Option<String> {
    let name = name.as_str().filter(|name| {
        !name.is_empty()
            && name.len() <= 100
            && !name.starts_with("sk-")
            && name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
    })?;
    Some(name.to_owned())
}

fn effort(name: &Value) -> Option<String> {
    let name = name.as_str().filter(|name| {
        matches!(
            *name,
            "none" | "minimal" | "low" | "medium" | "high" | "xhigh" | "max" | "persistent"
        )
    })?;
    Some(name.to_owned())
}

/// Claude Code keeps a list of the models that this account can use.
fn listed(home: &Path, model: &str) -> Option<u64> {
    const MOST: u64 = 1024 * 1024;
    let files = std::fs::read_dir(home.join("cache/model-catalog")).ok()?;
    files.flatten().take(16).find_map(|file| {
        let path = file.path();
        let small = file.metadata().is_ok_and(|file| file.len() <= MOST);
        if !small || path.extension().is_none_or(|end| end != "json") {
            return None;
        }
        let list: Value = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
        let models = list["catalog"]["config"]["models"].as_array()?;
        let entry = models.iter().find(|entry| entry["id"] == model)?;
        let size = entry["runtime"]["max_input_tokens"].as_u64();
        size.filter(|&size| size > 0)
    })
}

/// https://platform.claude.com/docs/en/about-claude/models/overview
fn documented(model: &str) -> Option<u64> {
    let name = model.strip_prefix("claude-")?;
    let date = |end: &str| end.len() == 8 && end.bytes().all(|digit| digit.is_ascii_digit());
    let name = match name.rsplit_once('-') {
        Some((name, end)) if date(end) => name,
        _ => name,
    };
    match name.split_once('-')? {
        ("fable" | "mythos", "5" | "5-1" | "5-2")
        | ("opus", "4-6" | "4-7" | "4-8" | "5" | "5-5" | "5-6")
        | ("sonnet", "4-6" | "5" | "5-5" | "5-6")
        | ("haiku", "5-5") => Some(1_000_000),
        ("haiku", "4-5") => Some(200_000),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn limits_do_not_invent_counts_or_reset_a_model() {
        let mut usage = Figures::default();
        usage.codex(&json!({"type":"turn_context","payload":{"model":"gpt-6.3-astra","effort":"persistent"}}), "one");
        usage.codex(&json!({"type":"event_msg","payload":{"type":"token_count","info":null,
            "rate_limits":{"secondary":{"used_percent":25,"window_minutes":10080,"resets_at":999}}}}), "one");
        let before = usage.snapshot();
        assert!(
            before.primary.is_none() && before.context.is_none() && before.session_tokens.is_none()
        );
        assert_eq!(before.secondary.unwrap().used_percent, 25);
        assert_eq!(before.model.unwrap().line(), "GPT 6.3 Astra · persistent");
        let count = |total: u64| {
            json!({"type":"event_msg","payload":{"type":"token_count",
            "info":{"total_token_usage":{"total_tokens":total},"last_token_usage":{"total_tokens":15000},"model_context_window":200000},
            "rate_limits":{"limit_id":"model_specific","primary":{"used_percent":99,"resets_at":900}}}})
        };
        usage.codex(&count(405123456), "one");
        let mut other = count(7);
        other["payload"]["thread_id"] = "two".into();
        usage.codex(&other, "one");
        let after = usage.snapshot();
        assert_eq!(after.session_tokens, Some(405123456));
        assert_eq!(after.context.unwrap().used, 15000);
        assert_eq!(after.secondary.unwrap().used_percent, 25);
        assert!(after.primary.is_none());
    }

    fn answer(id: &str, output: u64) -> Value {
        json!({"type":"assistant","effort":"max","message":{"id":id,"model":"claude-opus-5-6",
            "usage":{"input_tokens":2,"cache_creation_input_tokens":300,
            "cache_read_input_tokens":40000,"output_tokens":output,"speed":"standard"}}})
    }

    #[test]
    fn a_claude_message_counts_once_with_its_last_figures() {
        let mut usage = Figures::default();
        assert_eq!(usage.snapshot().session_tokens, None);
        usage.begin(0);
        usage.claude(&answer("a", 1));
        usage.claude(&answer("a", 700));
        usage.claude(&answer("b", 50));
        let mut fast = answer("c", 8);
        fast["perTurnEffort"] = "low".into();
        fast["message"]["usage"]["speed"] = "fast".into();
        usage.claude(&fast);
        for (field, value) in [
            ("isSidechain", json!(true)),
            ("isMeta", json!(true)),
            ("isApiErrorMessage", json!(true)),
            ("type", json!("user")),
        ] {
            let mut other = answer("d", 9);
            other[field] = value;
            usage.claude(&other);
        }
        let mut notice = answer("e", 0);
        notice["message"]["model"] = "<synthetic>".into();
        usage.claude(&notice);
        let shown = usage.snapshot();
        assert_eq!(shown.session_tokens, Some(3 * 40302 + 700 + 50 + 8));
        assert_eq!(shown.context.unwrap().used, 40310);
        assert_eq!(shown.model.unwrap().line(), "Opus 5.6 · low · Fast");
        assert!(shown.primary.is_none() && shown.secondary.is_none());
    }

    #[test]
    fn a_compaction_starts_the_context_again() {
        let mut usage = Figures::default();
        usage.begin(0);
        usage.claude(&answer("a", 1));
        usage.claude(&json!({"type":"system","subtype":"compact_boundary",
            "compactMetadata":{"preTokens":40303,"postTokens":900}}));
        assert_eq!(usage.snapshot().context, None);
        assert_eq!(usage.snapshot().session_tokens, Some(40303));
        usage.claude(&answer("b", 2));
        assert_eq!(usage.snapshot().context.unwrap().used, 40304);
        assert_eq!(usage.snapshot().session_tokens, Some(80607));
    }

    #[test]
    fn earlier_records_join_wherever_they_are_cut() {
        let mut compacted = json!({"type":"system","subtype":"compact_boundary"});
        compacted["sessionId"] = "one".into();
        let rows = [
            answer("a", 1),
            answer("a", 2),
            compacted,
            answer("b", 3),
            answer("b", 3),
            answer("b", 5),
            answer("c", 9),
        ];
        let count = |rows: &[Value], from: u64| {
            let mut part = Figures::default();
            part.begin(from);
            rows.iter().for_each(|row| part.claude(row));
            part
        };
        let whole = count(&rows, 0).snapshot();
        for first in 0..=rows.len() {
            for second in first..=rows.len() {
                let mut read = count(&rows[second..], 2);
                assert_eq!(read.snapshot().session_tokens, None);
                read.follow(count(&rows[first..second], 1), 1);
                assert_eq!(read.earlier(), Some(1));
                read.follow(count(&rows[..first], 0), 0);
                assert_eq!(read.earlier(), None);
                let shown = read.snapshot();
                assert_eq!(shown.session_tokens, whole.session_tokens);
                assert_eq!(shown.context, whole.context);
                assert_eq!(shown.model, whole.model);
            }
        }
    }

    #[test]
    fn only_the_program_or_the_documentation_says_how_much_context_fits() {
        let home = tempfile::tempdir().unwrap();
        let size = |model: &str, tokens: u64| {
            let mut usage = Figures::default();
            let mut row = answer("a", tokens);
            row["message"]["model"] = model.into();
            usage.claude(&row);
            usage.size(home.path());
            usage.snapshot().context.unwrap().capacity
        };
        assert_eq!(size("claude-opus-5-6", 1), 1_000_000);
        assert_eq!(size("claude-haiku-4-5-20251001", 1), 200_000);
        assert_eq!(size("claude-haiku-4-5-20251001", 200_000), 0);
        assert_eq!(size("claude-something-9", 1), 0);
        let list = home.path().join("cache/model-catalog");
        std::fs::create_dir_all(&list).unwrap();
        std::fs::write(list.join("broken.json"), "{").unwrap();
        let models = json!([{"id":"claude-opus-5-6","runtime":{"max_input_tokens":300000}},
            {"id":"claude-something-9","runtime":{"max_input_tokens":500000}}]);
        let text = json!({"catalog":{"config":{"models":models}}}).to_string();
        std::fs::write(list.join("list.json"), text).unwrap();
        assert_eq!(size("claude-opus-5-6", 1), 300_000);
        assert_eq!(size("claude-something-9", 1), 500_000);
        assert_eq!(size("claude-sonnet-5-6", 1), 1_000_000);
    }

    #[test]
    fn a_saved_archive_keeps_the_count_without_the_account_limits() {
        let mut usage = Figures::default();
        assert!(usage.is_empty());
        usage.begin(0);
        usage.claude(&answer("a", 1));
        usage.primary = Some(LimitWindow {
            used_percent: 4,
            duration_mins: Some(300),
            resets_at: Some(9),
        });
        let text = serde_json::to_string(&usage).unwrap();
        assert!(!text.contains("primary") && !text.contains("used_percent"));
        let kept: Figures = serde_json::from_str(&text).unwrap();
        assert_eq!(kept.snapshot().session_tokens, Some(40303));
        assert_eq!(kept.snapshot().context.unwrap().used, 40303);
        assert!(kept.snapshot().primary.is_none());
        assert_eq!(kept.earlier(), None);
    }
}
