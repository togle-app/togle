use super::*;
use togle_session::{ChatRequest, Prompt};

#[test]
fn unfinished_input_preserves_the_reply_conflict_and_typed_answers() {
    let mut current = ChatPanel {
        draft: LocalDraft {
            text: "Unconfirmed reply".into(),
            quote: Quote::from_visible_text("Original reply"),
            version: 12,
            conflict: true,
        },
        ..ChatPanel::default()
    };
    current.requests.write(32, "result", "Typed answer");
    let mut reopened = ChatPanel::default();
    reopened.restore_unfinished_input(current.take_unfinished_input().unwrap());
    assert!(reopened.draft.conflict);
    assert_eq!(reopened.draft.text, "Unconfirmed reply");
    assert_eq!(reopened.draft.version, 12);
    assert_eq!(reopened.draft.quote.unwrap().as_str(), "Original reply");
    assert_eq!(
        reopened.requests.written(32, "result"),
        Some("Typed answer")
    );
}

#[test]
fn a_geni_review_does_not_select_a_different_pending_request() {
    let request = |id| ChatRequest {
        id,
        prompt: Prompt::Command {
            command: format!("echo {id}"),
            folder: "fixture".into(),
            approve: true,
            deny: true,
            details: Default::default(),
        },
    };
    let mut requests = Requests::default();
    let pending = [request(1), request(2)];
    requests.review(2);
    assert_eq!(requests.reveal(&pending), Reveal::Scroll(2));
    assert_eq!(requests.reveal(&pending), Reveal::Nothing);
    // Someone answered it after it was on the screen.
    assert_eq!(requests.reveal(&pending[..1]), Reveal::Nothing);

    requests.review(2);
    assert_eq!(requests.reveal(&pending[..1]), Reveal::Expired);
    assert_eq!(requests.reveal(&pending), Reveal::Nothing);
}

#[test]
fn provider_costs_do_not_round_a_small_amount_to_zero() {
    assert_eq!(usage::amount(0.0), "0.00");
    assert_eq!(usage::amount(0.00004), "<0.0001");
    assert_eq!(usage::amount(0.0034), "0.0034");
    assert_eq!(usage::amount(1.239), "1.24");
}

/// A session of Claude Code here.
pub(super) fn session() -> Session {
    serde_json::from_value(serde_json::json!({
        "id": 3, "pid": 302, "folder": "/work/project",
        "cli": {"id": "profile-1", "name": "Work", "provider": "claude"}
    }))
    .unwrap()
}

/// What its host reports while it works.
pub(super) fn working(pending: Vec<ChatRequest>) -> Chat {
    let mut view: Chat = serde_json::from_value(serde_json::json!({
        "ready": true, "working": true, "disconnected": false, "messages": [],
        "pending": [], "notice": null, "draft": {"text": "", "version": 1},
        "queued": [], "can_interrupt": true
    }))
    .unwrap();
    view.queue.accepts = true;
    view.pending = pending;
    view
}

#[test]
fn yolo_can_be_switched_only_where_togle_hears_the_agent() {
    let mut master = session();
    let mut view = working(Vec::new());
    let control = |master: &Session, view: &Chat| yolo_mode(master, Some(view)).control;
    assert_eq!(control(&master, &view), Err(shared::CLI_PERMISSIONS));
    view.yolo = togle_session::Yolo {
        enabled: true,
        version: 9,
        available: true,
    };
    let mode = yolo_mode(&master, Some(&view));
    assert!(mode.enabled);
    assert_eq!(mode.control, Ok((3, 302, 9)));
    // Without a report nobody knows how it stands.
    assert!(yolo_mode(&master, None).control.is_err());
    view.disconnected = true;
    assert!(!yolo_mode(&master, Some(&view)).enabled);
    view.disconnected = false;
    master.ended = true;
    assert_eq!(control(&master, &view), Err(shared::STOPPED_PERMISSIONS));
}
