use super::*;
use togle_session::{ChatRequest, Prompt};

#[test]
fn unfinished_input_preserves_the_reply_conflict_and_typed_answers() {
    let mut current = ChatPanel {
        draft: LocalDraft {
            text: "Unconfirmed reply".into(),
            quote: Quote::from_visible_text("Original reply"),
            conflict: true,
        },
        ..ChatPanel::default()
    };
    current.requests.write(32, "result", "Typed answer");
    let mut reopened = ChatPanel::default();
    reopened.restore_unfinished_input(current.take_unfinished_input().unwrap());
    assert!(reopened.draft.conflict);
    assert_eq!(reopened.draft.text, "Unconfirmed reply");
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

/// YOL-01, YOL-04: the dialog names every command that YOLO approves at once,
/// or says that a person still decides. The host hears which ones it named.
#[test]
fn the_yolo_review_shows_every_command_that_waits() {
    let mut master = session();
    master.folder = "/work".into();
    let mut view = working(Vec::new());
    assert_eq!(waiting(&master, &view), Waiting::default());
    let asks = |id, runs: &str, folder: &str, details: togle_session::RequestDetails| ChatRequest {
        id,
        prompt: Prompt::Command {
            command: runs.into(),
            folder: folder.into(),
            approve: true,
            deny: true,
            details,
        },
    };
    let plain = togle_session::RequestDetails::default;
    let apart = togle_session::RequestDetails {
        note: Some("Runs in the background.".into()),
        reason: Some("The old build is in the way".into()),
        mark: Some("ab".into()),
        ..plain()
    };
    view.pending = vec![
        asks(4, "git diff --stat", "/work/", plain()),
        asks(6, "rm -rf build", "/work/old", apart),
    ];
    let waits = waiting(&master, &view);
    let page = yolo_page(&master, &waits);
    let shown: Vec<_> = page.pending.iter().map(|one| &*one.command).collect();
    assert_eq!(shown, ["git diff --stat", "rm -rf build"]);
    assert!(page.pending[0].about.is_empty());
    let about = [
        "/work/old",
        "Runs in the background.",
        "The old build is in the way",
    ];
    assert_eq!(page.pending[1].about, about);
    assert!(page.decides.is_none() && !page.ends);
    let seen: Vec<_> = waits.seen.iter().map(|one| one.request).collect();
    assert_eq!(seen, [4, 6]);
    assert_eq!(waits.seen[1].mark.as_deref(), Some("ab"));

    // Nothing says yes to this one but a person.
    let here = togle_session::RequestDetails {
        here_only: true,
        ..plain()
    };
    view.pending.push(asks(8, "NewTool\n{}", "/work", here));
    let waits = waiting(&master, &view);
    let page = yolo_page(&master, &waits);
    assert_eq!((page.pending.len(), waits.seen.len()), (2, 2));
    assert_eq!(page.decides.as_deref(), Some(HERE));
}
