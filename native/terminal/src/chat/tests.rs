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
