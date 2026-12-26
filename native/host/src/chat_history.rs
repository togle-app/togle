pub(crate) mod display;
use anyhow::{Context, Result};
use togle_session::{ChatMessage, ChatPage};

const PAGE_SIZE: usize = 48;
const PAGE_BYTES: usize = 128 * 1024;

pub fn before(messages: &[ChatMessage], id: &str) -> Result<ChatPage> {
    let end = messages
        .iter()
        .position(|message| message.id == id)
        .context(
            "This part of Chat is no longer available. Reopen the conversation to refresh it.",
        )?;
    Ok(recent(&messages[..end]))
}

pub fn recent(messages: &[ChatMessage]) -> ChatPage {
    recent_visible(messages, |_| true)
}

/// A pending answer can become a tool update in the next read. Choose
/// only the visible cards before cloning a bounded page for the clients.
pub(crate) fn recent_visible(
    messages: &[ChatMessage],
    visible: impl Fn(&ChatMessage) -> bool,
) -> ChatPage {
    let mut rows = Vec::new();
    let mut earlier = false;
    let mut estimated = 0;
    for message in messages.iter().rev().filter(|row| visible(row)) {
        // JSON may expand control characters to six bytes. Keep space for the
        // draft, queued messages and prompts in a live snapshot.
        let bytes = 144
            + 6 * (message.text.len() + message.id.len())
            + message
                .images
                .iter()
                .map(|image| 64 + 6 * image.name.len())
                .sum::<usize>();
        if rows.len() >= PAGE_SIZE || (!rows.is_empty() && estimated + bytes > PAGE_BYTES) {
            earlier = true;
            break;
        }
        estimated += bytes;
        rows.push(message.clone());
    }
    rows.reverse();
    ChatPage {
        messages: rows,
        earlier,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_chats_page_without_skipping_or_repeating_messages() -> Result<()> {
        let messages = (0..300)
            .map(|index| ChatMessage {
                meta: Default::default(),
                id: format!("item-{index}"),
                user: index % 2 == 0,
                text: "Long conversation with a request and reply.\n".repeat(60),
                images: Vec::new(),
                sender: None,
            })
            .collect::<Vec<_>>();
        let hidden = recent_visible(&messages[0..4], |message| message.user);
        assert_eq!(hidden.messages.len(), 2);
        assert!(!hidden.earlier);
        assert_eq!(hidden.messages[1].id, "item-2");
        let mut page = recent(&messages);
        let mut expected = messages.len();
        while !page.messages.is_empty() {
            assert!(page.messages.len() < 48);
            for message in page.messages.iter().rev() {
                expected -= 1;
                assert_eq!(message.id, messages[expected].id);
            }
            assert_eq!(page.earlier, expected > 0);
            page = before(&messages, &page.messages[0].id)?;
        }
        assert_eq!(expected, 0);
        assert!(before(&messages, "removed").is_err());
        Ok(())
    }
}
