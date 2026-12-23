//! Only provider-reported values belong in a session header. Keep these
//! alongside the incremental read cursor so a refresh needs no extra scan.
use crate::usage::codex_window;
use serde_json::Value;
use togle_session::{ContextUsage, LimitWindow, Usage, agent_work::AgentModel};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::cli) struct Codex {
    model: Option<AgentModel>,
    session_tokens: Option<u64>,
    context: Option<(u64, u64)>,
    primary: Option<LimitWindow>,
    secondary: Option<LimitWindow>,
}

impl Codex {
    pub(in crate::cli) fn record(&mut self, row: &Value) {
        let p = &row["payload"];
        match (row["type"].as_str(), p["type"].as_str()) {
            (Some("turn_context"), _) => self.settings(p),
            (Some("event_msg"), Some("thread_settings_applied")) => {
                self.settings(&p["thread_settings"])
            }
            (Some("event_msg"), Some("token_count")) => {
                let info = &p["info"];
                if let Some(total) = info["total_token_usage"]["total_tokens"].as_u64() {
                    self.session_tokens = Some(total);
                }
                if let (Some(used), Some(capacity)) = (
                    info["last_token_usage"]["total_tokens"].as_u64(),
                    info["model_context_window"].as_u64().filter(|n| *n > 0),
                ) {
                    self.context = Some((used, capacity));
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
        let Some(model) = settings["model"].as_str().filter(|name| {
            !name.is_empty()
                && name.len() <= 100
                && !name.starts_with("sk-")
                && name
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
        }) else {
            return;
        };
        let same = self.model.as_ref().filter(|prior| prior.model == model);
        let effort = settings["effort"]
            .as_str()
            .or_else(|| settings["reasoning_effort"].as_str())
            .filter(|s| {
                matches!(
                    *s,
                    "none" | "minimal" | "low" | "medium" | "high" | "xhigh" | "max" | "persistent"
                )
            })
            .map(str::to_owned);
        let fast = match settings["service_tier"].as_str() {
            Some(tier) => matches!(tier, "priority" | "fast"),
            None => same.is_some_and(|prior| prior.fast),
        };
        self.model = Some(AgentModel {
            model: model.into(),
            effort,
            fast,
        });
    }

    pub(in crate::cli) fn snapshot(&self) -> Usage {
        Usage {
            model: self.model.clone(),
            session_tokens: self.session_tokens,
            context: self.context.map(|(used, capacity)| ContextUsage {
                used,
                capacity,
                cost: None,
            }),
            primary: self.primary.clone(),
            secondary: self.secondary.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn limits_do_not_invent_counts_or_reset_a_model() {
        let mut usage = Codex::default();
        usage.record(&json!({"type":"turn_context","payload":{"model":"gpt-6.3-astra","effort":"persistent"}}));
        usage.record(&json!({"type":"event_msg","payload":{"type":"token_count","info":null,
            "rate_limits":{"secondary":{"used_percent":25,"window_minutes":10080,"resets_at":999}}}}));
        let before = usage.snapshot();
        assert!(
            before.primary.is_none() && before.context.is_none() && before.session_tokens.is_none()
        );
        assert_eq!(before.secondary.unwrap().used_percent, 25);
        assert_eq!(before.model.unwrap().line(), "GPT 6.3 Astra · persistent");
        usage.record(&json!({"type":"event_msg","payload":{"type":"token_count",
            "info":{"total_token_usage":{"total_tokens":405123456},"last_token_usage":{"total_tokens":15000},"model_context_window":200000},
            "rate_limits":{"limit_id":"model_specific","primary":{"used_percent":99,"resets_at":900}}}}));
        let after = usage.snapshot();
        assert_eq!(after.session_tokens, Some(405123456));
        assert_eq!(after.context.unwrap().used, 15000);
        assert_eq!(after.secondary.unwrap().used_percent, 25);
        assert!(after.primary.is_none());
    }
}
