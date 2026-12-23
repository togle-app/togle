//! Short-lived conversation context for a phone without shared history.
//! The desktop keeps the text. The client can refer to the last turn by its
//! authenticated receipt, but can never supply earlier assistant messages.
use std::collections::BTreeMap;
use togle_session::{DeviceGeniScope, GeniChatMessage};

const LIFETIME_MS: u64 = 20 * 60 * 1000;
const LIMIT: usize = 16;
const PAIRS: usize = 6;

#[derive(Default)]
pub(super) struct Recent(BTreeMap<String, Chat>);

struct Chat {
    scope: DeviceGeniScope,
    channel: String,
    ticket: String,
    expires: u64,
    messages: Vec<GeniChatMessage>,
}

/// Held together with the pending provider call. Its question remains
/// unexpanded, even for a skill. An interrupted turn adds no new context.
pub(super) struct Next(Vec<GeniChatMessage>);

impl Recent {
    pub(super) fn forget(&mut self, device: &str) {
        self.0.remove(device);
    }

    pub(super) fn check(&mut self, device: &str, scope: &DeviceGeniScope, channel: &str, now: u64) {
        self.0.retain(|key, chat| {
            now < chat.expires
                && (key != device || (chat.channel == channel && &chat.scope == scope))
        });
    }

    /// The host has already checked the current grant and channel.
    pub(super) fn previous(
        &self,
        device: &str,
        previous: Option<&str>,
    ) -> Option<Vec<GeniChatMessage>> {
        let Some(ticket) = previous else {
            return Some(vec![]);
        };
        self.0
            .get(device)
            .filter(|chat| chat.ticket == ticket)
            .map(|chat| chat.messages.clone())
    }

    pub(super) fn finish(&mut self, device: &str, pending: super::Pending, text: &str, now: u64) {
        let Some(Next(mut messages)) = pending.recent else {
            return;
        };
        if text.trim().is_empty() || pending.discarded || now >= pending.until {
            return;
        }
        if text.len() <= 8000 {
            messages.push(GeniChatMessage {
                user: false,
                text: text.into(),
            });
        } else {
            // Avoid including a question without its full answer.
            messages.pop();
        }
        let extra = messages.len().saturating_sub(PAIRS * 2);
        messages.drain(..extra);
        self.0.remove(device);
        if self.0.len() >= LIMIT
            && let Some(first) = self
                .0
                .iter()
                .min_by_key(|(_, chat)| chat.expires)
                .map(|(id, _)| id.clone())
        {
            self.0.remove(&first);
        }
        self.0.insert(
            device.to_owned(),
            Chat {
                scope: pending.scope,
                channel: pending.channel,
                ticket: pending.ticket,
                expires: now.saturating_add(LIFETIME_MS),
                messages,
            },
        );
    }
}

impl Next {
    pub(super) fn new(prior: &[GeniChatMessage], question: &str) -> Self {
        let mut messages = prior.to_vec();
        messages.push(GeniChatMessage {
            user: true,
            text: question.into(),
        });
        Self(messages)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geni::Turn;
    fn scope() -> DeviceGeniScope {
        DeviceGeniScope {
            grant: "current".into(),
            connection: "account".into(),
        }
    }
    fn answer(cache: &mut Recent, index: u64, discarded: bool) {
        let (_, answer) = std::sync::mpsc::channel();
        let prior = cache
            .previous(
                "phone",
                index.checked_sub(1).map(|n| n.to_string()).as_deref(),
            )
            .unwrap();
        let pending = super::super::Pending {
            scope: scope(),
            channel: "channel".into(),
            ticket: index.to_string(),
            until: 100,
            discarded,
            turn: Turn::fixture(answer),
            recent: Some(Next::new(&prior, &format!("request {index}"))),
        };
        cache.finish("phone", pending, &format!("answer {index}"), index);
    }

    #[test]
    fn only_the_current_receipt_can_continue_a_bounded_desktop_chat() {
        let mut cache = Recent::default();
        for index in 0..8 {
            answer(&mut cache, index, false);
        }
        assert!(cache.previous("phone", None).unwrap().is_empty());
        assert!(cache.previous("other", Some("7")).is_none());
        assert!(cache.previous("phone", Some("6")).is_none());
        answer(&mut cache, 8, true);
        assert!(cache.previous("phone", Some("8")).is_none());
        let stored = cache.previous("phone", Some("7")).unwrap();
        assert_eq!(stored.len(), 12);
        assert!(stored[0].user && !stored[11].user);
        assert_eq!(stored[0].text, "request 2");
        assert_eq!(stored[11].text, "answer 7");
        cache.check("phone", &scope(), "channel", 7 + LIFETIME_MS);
        assert!(cache.previous("phone", Some("7")).is_none());
    }

    #[test]
    fn new_account_channel_or_grant_erases_unshared_context() {
        let mut cache = Recent::default();
        for (current, channel) in [
            (
                DeviceGeniScope {
                    grant: "new".into(),
                    ..scope()
                },
                "channel",
            ),
            (
                DeviceGeniScope {
                    connection: "new".into(),
                    ..scope()
                },
                "channel",
            ),
            (scope(), "other"),
        ] {
            answer(&mut cache, 0, false);
            cache.check("phone", &current, channel, 1);
            assert!(cache.previous("phone", Some("0")).is_none());
        }
        answer(&mut cache, 0, false);
        cache.forget("phone");
        assert!(cache.previous("phone", Some("0")).is_none());
    }
}
