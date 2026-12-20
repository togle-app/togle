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
    let mut start = messages.len();
    let mut estimated = 0;
    for message in messages.iter().rev().take(PAGE_SIZE) {
        // JSON may expand control characters to six bytes. Keep space for the
        // draft, queued messages and prompts in a live snapshot.
        let bytes = 96
            + 6 * (message.text.len() + message.id.len())
            + message
                .images
                .iter()
                .map(|image| 64 + 6 * image.name.len())
                .sum::<usize>();
        if start < messages.len() && estimated + bytes > PAGE_BYTES {
            break;
        }
        estimated += bytes;
        start -= 1;
    }
    ChatPage {
        messages: messages[start..].to_vec(),
        earlier: start > 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_chats_page_without_skipping_or_repeating_messages() -> Result<()> {
        let messages = (0..300)
            .map(|index| ChatMessage {
                id: format!("item-{index}"),
                user: index % 2 == 0,
                text: "Long conversation with a request and reply.\n".repeat(60),
                images: Vec::new(),
            })
            .collect::<Vec<_>>();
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
