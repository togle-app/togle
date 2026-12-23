//! Display metadata for one saved Chat message. Transport receipts remain
//! scoped to the sending device, independently of these public labels.
use serde::{Deserialize, Serialize};

/// A short-lived offer to reopen the exact CLI from a stopped Chat.
/// It grants no input lease and contains no executable, path or CLI arguments.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CliContinuation {
    pub conversation: String,
    pub token: crate::SecretText,
}

impl CliContinuation {
    pub fn valid_for(&self, conversation: Option<&str>) -> bool {
        conversation == Some(self.conversation.as_str())
            && self.conversation.len() == 64
            && self.conversation.bytes().all(|c| c.is_ascii_hexdigit())
            && self.token.0.len() == 43
            && self
                .token
                .0
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"-_".contains(&c))
    }

    pub fn action(&self, task: &str) -> serde_json::Value {
        serde_json::json!({"what":"continue-cli", "task":task, "token":self.token,"conversation":self.conversation})
    }
}

/// Claude Code runs the conversation in a terminal of that device. It can end
/// there and go on in Togle.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CliTakeover {
    /// Missing while the agent waits for an answer or its commands still run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offer: Option<CliContinuation>,
    /// The turn that runs now ends with it.
    #[serde(default)]
    pub interrupts: bool,
}

impl CliTakeover {
    pub fn offer_for(&self, conversation: Option<&str>) -> Option<&CliContinuation> {
        let offer = self.offer.as_ref();
        offer.filter(|offer| offer.valid_for(conversation))
    }

    pub fn action(&self, task: &str) -> Option<serde_json::Value> {
        let mut action = self.offer.as_ref()?.action(task);
        action["what"] = "take-over-cli".into();
        action["interrupt"] = self.interrupts.into();
        Some(action)
    }
}

/// A report brings only the last turns of a conversation. The ones that leave
/// it go to the end of `older`, the turns from before that someone asked for.
/// Returns `false` when some are missing in between, so that `older` no longer
/// leads up to the report.
pub fn keep_older<T>(
    older: &mut Vec<T>,
    before: Vec<T>,
    next: &[T],
    id: impl Fn(&T) -> Option<&str>,
) -> bool {
    let Some(first) = next.first().and_then(&id) else {
        return false;
    };
    let Some(end) = before.iter().position(|turn| id(turn) == Some(first)) else {
        return false;
    };
    older.extend(before.into_iter().take(end));
    true
}

// Limits negotiated by longReplies in shared/phone-report.ts.
pub const PAIRED_REPLY_UNITS: usize = 18_000;
pub const PAIRED_MESSAGE_UNITS: usize = 6_000;

/// Clamp incoming text from older or nonconforming hosts. UTF-16 code
/// units match the reference clients, including astral symbols.
pub fn paired_text(value: &str) -> &str {
    if value.len() <= PAIRED_REPLY_UNITS {
        return value;
    }
    let mut units = 0;
    for (index, ch) in value.char_indices() {
        units += ch.len_utf16();
        if units > PAIRED_REPLY_UNITS {
            return &value[..index];
        }
    }
    value
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatDelivery {
    /// Accepted for delivery to the CLI. The provider has not saved the row yet.
    Sent,
    /// The provider's record exactly matched this input.
    Delivered,
}

/// Bounded activity for a single assistant turn. Only counts can cross
/// the device boundary. No tool input or output is stored in a chat card.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ChatSteps {
    pub commands: u16,
    pub reads: u16,
    pub changes: u16,
    pub searches: u16,
    pub tools: u16,
}

impl ChatSteps {
    pub fn total(&self) -> u32 {
        [
            self.commands,
            self.reads,
            self.changes,
            self.searches,
            self.tools,
        ]
        .into_iter()
        .map(u32::from)
        .sum()
    }

    pub fn is_empty(&self) -> bool {
        self.total() == 0
    }

    pub fn add(&mut self, other: Self) {
        self.commands = self.commands.saturating_add(other.commands);
        self.reads = self.reads.saturating_add(other.reads);
        self.changes = self.changes.saturating_add(other.changes);
        self.searches = self.searches.saturating_add(other.searches);
        self.tools = self.tools.saturating_add(other.tools);
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatMeta {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivery: Option<ChatDelivery>,
    #[serde(
        default,
        rename = "nativeSteps",
        skip_serializing_if = "ChatSteps::is_empty"
    )]
    pub steps: ChatSteps,
}

impl ChatMeta {
    pub fn saved(at: u64, user: bool) -> Self {
        Self {
            at: (at > 0).then_some(at),
            delivery: user.then_some(ChatDelivery::Delivered),
            steps: ChatSteps::default(),
        }
    }

    pub fn sent(at: u64) -> Self {
        Self {
            at: (at > 0).then_some(at),
            delivery: Some(ChatDelivery::Sent),
            steps: ChatSteps::default(),
        }
    }

    /// Only a plain, confirmed opening request can move into the task
    /// heading. Keep formatting and every interactive card in the thread.
    /// This follows the same UTF-16 limit as shared/chat-display.ts.
    pub fn brief<'a>(&self, text: &'a str, attached: bool) -> Option<&'a str> {
        let content = text.trim();
        if attached
            || !self.delivered()
            || content.is_empty()
            || text.encode_utf16().count() > 280
            || text.contains(['\r', '\n', '`', '*', '~', '_', '#', '|', '<', '>', '[', ']'])
            || content.to_ascii_lowercase().contains("http://")
            || content.to_ascii_lowercase().contains("https://")
            || crate::quote::split_quote(content).is_some()
        {
            return None;
        }
        let list = content.strip_prefix(['-', '+']).or_else(|| {
            let suffix = content.trim_start_matches(|c: char| c.is_ascii_digit());
            (suffix.len() != content.len())
                .then(|| suffix.strip_prefix('.'))
                .flatten()
        });
        if list.is_some_and(|body| body.starts_with(char::is_whitespace)) {
            return None;
        }
        Some(content)
    }

    /// Pages from older hosts did not distinguish an accepted write from
    /// an observed CLI record. Keep their original visible receipt.
    pub fn delivered(&self) -> bool {
        self.delivery != Some(ChatDelivery::Sent)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn turns_that_leave_the_report_stay_while_nothing_is_missing() {
        let turns = |range: std::ops::Range<u8>| range.map(|n| n.to_string()).collect::<Vec<_>>();
        let keep = |older: &mut Vec<String>, before, next| {
            keep_older(older, turns(before), &turns(next), |turn| Some(turn))
        };
        let mut older = turns(0..3);
        assert!(keep(&mut older, 3..9, 3..9));
        assert_eq!(older, turns(0..3));
        assert!(keep(&mut older, 3..9, 5..11));
        assert_eq!(older, turns(0..5));
        // Turns 9 and 10 never came.
        assert!(!keep(&mut older, 5..9, 11..15));
        assert!(!keep(&mut older, 5..9, 0..0));
        assert!(!keep_older(&mut older, turns(5..9), &turns(5..9), |_| None));
    }

    #[test]
    fn replies_have_a_character_limit_across_clients() {
        let full = "🌱".repeat(PAIRED_REPLY_UNITS / 2);
        assert_eq!(paired_text(&format!("{full}!")), full);
        assert_eq!(
            paired_text(&"文".repeat(PAIRED_REPLY_UNITS + 1))
                .chars()
                .count(),
            PAIRED_REPLY_UNITS
        );
    }
    #[test]
    fn task_headings_only_fold_short_plain_opening_messages() {
        let meta = ChatMeta::saved(4, true);
        for text in [
            "",
            "  ",
            "First\nSecond",
            "- List",
            "   + List",
            "2. List",
            "a|b",
            "**Bold**",
            "HTTPS://host",
            "[Photo]",
            "Replying to “Text”: Again",
            "a_b",
            "<x>",
            "~~word~~",
            "\u{60}code\u{60}",
        ] {
            assert_eq!(meta.brief(text, false), None, "{text}");
        }
        for text in ["Open the project", "1.2.3", "1.5 hours", "-f", "+15%"] {
            assert_eq!(meta.brief(text, false), Some(text));
            assert_eq!(meta.brief(text, true), None);
            assert_eq!(ChatMeta::sent(4).brief(text, false), None);
        }
        assert!(meta.brief(&"🌱".repeat(140), false).is_some());
        assert!(meta.brief(&"🌱".repeat(141), false).is_none());
    }

    #[test]
    fn activity_counts_are_bounded_and_never_accept_tool_data() {
        let mut counts = ChatSteps {
            commands: 1,
            ..Default::default()
        };
        counts.add(ChatSteps {
            commands: u16::MAX,
            ..Default::default()
        });
        assert_eq!(counts.total(), u16::MAX as u32);
        let mut meta = ChatMeta::saved(81, false);
        meta.steps = counts;
        let encoded = serde_json::to_value(meta).unwrap();
        assert_eq!(encoded["nativeSteps"]["commands"], u16::MAX);
        assert_eq!(serde_json::from_value::<ChatMeta>(encoded).unwrap(), meta);
        for value in [
            serde_json::json!({"command":"text"}),
            serde_json::json!({"tools":-1}),
            serde_json::json!({"commands":65536}),
        ] {
            assert!(serde_json::from_value::<ChatSteps>(value).is_err());
        }
    }

    #[test]
    fn legacy_rows_keep_their_shape_and_new_receipts_round_trip() {
        let old = serde_json::json!({"id":"12","user":true,"text":"Hi","images":[]});
        let row: crate::ChatMessage = serde_json::from_value(old.clone()).unwrap();
        assert_eq!(serde_json::to_value(row).unwrap(), old);
        for meta in [
            ChatMeta::sent(101),
            ChatMeta::saved(302, true),
            ChatMeta::saved(0, false),
        ] {
            let mut row: crate::ChatMessage = serde_json::from_value(old.clone()).unwrap();
            row.meta = meta;
            let object = serde_json::to_value(&row).unwrap();
            assert_eq!(object["at"], serde_json::json!(meta.at));
            assert_eq!(
                serde_json::from_value::<crate::ChatMessage>(object)
                    .unwrap()
                    .meta,
                meta
            );
        }
    }
}
