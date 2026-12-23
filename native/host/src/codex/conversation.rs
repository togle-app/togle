//! Read older Codex checkpoints without creating an agent, contacting a
//! model or writing to the saved record. Continue verifies the original
//! account and promotes the saved thread into a single terminal journal.
use super::saved::Checkpoint;
use togle_session::{Chat, ChatMessage, Delivery};

pub(super) fn snapshot(mut record: Checkpoint, messages: Vec<ChatMessage>) -> Chat {
    let recent = crate::chat_history::recent(&messages);
    // No acknowledgement can be inferred from a restart. The person
    // reviews every unsent item before handing it to the resumed CLI.
    for queued in &mut record.unsent {
        queued.state = Delivery::Unconfirmed;
    }
    Chat {
        progress: None,
        ready: false,
        working: false,
        disconnected: true,
        can_resume: record.resume_available(),
        can_save_copied_images: false,
        messages: recent.messages,
        earlier: recent.earlier,
        pending: Vec::new(),
        notice: Some(
            "This conversation is saved. Continue with the original verified account.".into(),
        ),
        draft: record.draft,
        queued: record.unsent,
        delivered_replies: record.delivered_replies,
        usage: Default::default(),
        yolo: Default::default(),
        can_interrupt: false,
        queue: Default::default(),
        asks: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::Result;
    use serde_json::json;

    fn record() -> Result<Checkpoint> {
        let session = serde_json::from_value(
            json!({"id":9,"pid":0,"folder":"project","codex_profile":"personal"}),
        )?;
        Ok(Checkpoint::new(session, "codex".into()))
    }

    #[test]
    fn a_stored_draft_cannot_restart_work_or_approve_a_request() -> Result<()> {
        let mut record = record()?;
        record.draft = serde_json::from_value(
            json!({"text":"My unsent note","version":7,"images":[{"id":6,"name":"receipt.png"}]}),
        )?;
        let before = serde_json::to_vec(&record)?;
        let chat = snapshot(serde_json::from_slice(&before)?, Vec::new());
        assert!(!chat.ready && chat.disconnected && !chat.can_resume);
        assert!(chat.pending.is_empty() && !chat.yolo.enabled && !chat.can_interrupt);
        assert_eq!(chat.draft.version, 7);
        assert_eq!(chat.draft.text, "My unsent note");
        assert_eq!(chat.draft.images[0].id, 6);
        assert_eq!(before, serde_json::to_vec(&record)?);
        Ok(())
    }
    #[test]
    fn all_outstanding_messages_are_unconfirmed_and_receipts_remain_separate() -> Result<()> {
        let mut record = record()?;
        record.unsent = serde_json::from_value(json!([
            {"id":1,"text":"First","state":"queued"},
            {"id":2,"text":"Second","state":"sending","legacy_receipt":"agent_queue"},
            {"id":3,"text":"Third","state":"unconfirmed","paired_reply":{"device":"test","membership":123,"request":"reply-3"}}
        ]))?;
        record.delivered_replies = serde_json::from_value(
            json!([{"origin":{"device":"test","membership":123,"request":"reply-0"},"message":"earlier"}]),
        )?;
        let chat = snapshot(record, Vec::new());
        assert_eq!(chat.queued.len(), 3);
        assert!(chat.queued.iter().all(|q| q.state == Delivery::Unconfirmed));
        assert_eq!(chat.queued[1].text, "Second");
        assert!(chat.queued[1].legacy_receipt.is_some());
        assert_eq!(
            chat.queued[2].paired_reply.as_ref().unwrap().request,
            "reply-3"
        );
        assert_eq!(chat.delivered_replies[0].origin.request, "reply-0");
        assert!(chat.messages.is_empty());
        Ok(())
    }

    #[test]
    fn saved_images_stay_on_their_original_user_message() -> Result<()> {
        let messages = serde_json::from_value(json!([
            {"id":"unrelated","user":true,"text":"First"},
            {"id":"delivered","user":true,"text":"","images":[{"id":6,"name":"receipt.png"}]},
            {"id":"response","user":false,"text":"Received"}
        ]))?;
        let chat = snapshot(record()?, messages);
        assert!(chat.messages[0].images.is_empty() && chat.messages[2].images.is_empty());
        assert_eq!(chat.messages[1].images[0].id, 6);
        assert!(chat.messages[1].text.is_empty());
        Ok(())
    }
}
