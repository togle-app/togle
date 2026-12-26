use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use togle_session::{
    CliTakeover, PairedChat, PairedChatAction, PairedChatMessage, PairedChatPage, PairedChatPrompt,
    PairedChatReceipt, PairedChatRequest, PairedQueue, Reply, TerminalNeed,
    whole::{self, Asked, Refusal, words},
};

pub(super) const NO_EARLIER: &str = "Earlier messages are unavailable. Try again.";
const QUEUE_CHANGED: &str = "The queue changed. Check it and try again.";

pub(super) fn request(id: &str, task: &str, at: u64, rich: bool) -> Value {
    let mut query =
        json!({"kind": "session", "task": task, "view": "chat", "native_answers": true});
    if rich {
        query["native_history"] = json!(true);
        query["longReplies"] = json!(true);
        query["native_receipts"] = json!(true);
        query["native_drafts"] = json!(true);
        query["native_continue"] = json!(true);
    }
    json!({"kind": "phone-read", "n": id, "at": at, "query": query})
}

/// Asks for the turns before one that the device named itself.
pub(super) fn earlier(id: &str, task: &str, at: u64, before: &str) -> Value {
    let query = json!({"kind": "session", "task": task, "view": "chat", "before": before,
        "native_history": true, "longReplies": true, "native_drafts": true});
    json!({"kind": "phone-read", "n": id, "at": at, "query": query})
}

pub(super) fn action(id: &str, task: &str, at: u64, operation: &PairedChatAction) -> Value {
    let act = match operation {
        PairedChatAction::Continue { offer } => offer.action(task),
        PairedChatAction::TakeOver { takeover } => takeover.action(task).unwrap_or_default(),
        PairedChatAction::Send { text, quote } => {
            togle_session::quote::send_message(task, id, at, text, quote.as_ref())
        }
        PairedChatAction::Choice { request, index } => {
            json!({"what": "reply-choice", "task": task, "request": request, "choice": index})
        }
        PairedChatAction::Answer(answer) => answer.action(task),
        PairedChatAction::Decide {
            request,
            approval,
            allow,
        } => {
            json!({"what": if *allow { "allow-once" } else { "refuse-approval" },
                "task": task, "request": request, "token": approval.0})
        }
        PairedChatAction::Stop { turn } => togle_session::stop_turn(task, turn.as_deref()),
        PairedChatAction::SendQueued { revision } => {
            json!({"what": "manage-queue", "task": task, "revision": revision, "action": "send"})
        }
        PairedChatAction::RemoveQueued { revision, index } => {
            json!({"what": "manage-queue", "task": task, "revision": revision,
                "action": "remove", "index": index})
        }
    };
    json!({"kind": "act", "n": id, "at": at, "act": act})
}

pub(super) fn validate(operation: &PairedChatAction) -> Result<()> {
    match operation {
        PairedChatAction::Continue { offer } => ensure!(
            offer.valid_for(Some(&offer.conversation)),
            "Refresh the saved session before continuing"
        ),
        PairedChatAction::TakeOver { takeover } => {
            let offer = takeover.offer.as_ref();
            ensure!(
                offer.is_some_and(|offer| offer.valid_for(Some(&offer.conversation))),
                "Refresh the session before you take control"
            )
        }
        PairedChatAction::Send { text, .. } => ensure!(
            !text.trim().is_empty() && togle_session::quote::fits_reply(text) && safe(text),
            "Enter a message up to 4,000 characters"
        ),
        PairedChatAction::Choice { request, index } => {
            ensure!(request_id(request) && *index < 10, "Invalid answer")
        }
        PairedChatAction::Answer(answer) => ensure!(
            answer.valid(),
            "Check the current question and your answer."
        ),
        PairedChatAction::Decide {
            request, approval, ..
        } => ensure!(
            request_id(request) && token(&approval.0),
            "Refresh the command before deciding"
        ),
        PairedChatAction::Stop { .. } => {}
        PairedChatAction::SendQueued { revision } => {
            ensure!(PairedQueue::valid_revision(revision), QUEUE_CHANGED)
        }
        PairedChatAction::RemoveQueued { revision, index } => ensure!(
            PairedQueue::valid_revision(revision) && *index < PairedQueue::MOST,
            QUEUE_CHANGED
        ),
    }
    Ok(())
}

/// What was said, as far as the device shares it.
fn messages(note: &Value, task: &str) -> Result<Vec<PairedChatMessage>> {
    ensure!(
        note["kind"] == "session" && note["task"] == task,
        "The other computer did not share that conversation"
    );
    let rows = note["activity"]
        .as_array()
        .context("The conversation is unavailable")?;
    let said = rows.iter().filter(|row| row["queued"] != true);
    let said = said.filter_map(|row| {
        let user = match row["kind"].as_str()? {
            "you" => true,
            "agent" => false,
            _ => return None,
        };
        let mut text = togle_session::paired_text(row["text"].as_str()?).to_owned();
        if text.is_empty() && items(&row["attachments"]).next().is_some() {
            text = "[Attachment]".into();
        }
        Some(PairedChatMessage {
            meta: serde::Deserialize::deserialize(row).unwrap_or_default(),
            user,
            text,
            cursor: cursor(&row["cursor"]),
            sender: sender(&row["sender"]).filter(|_| user),
        })
    });
    Ok(said.take(60).collect())
}

/// The session that wrote a message, as its computer knows it.
fn sender(value: &Value) -> Option<Box<togle_session::collab::Party>> {
    let sender: togle_session::collab::Party = serde::Deserialize::deserialize(value).ok()?;
    sender.valid().then(|| Box::new(sender))
}

/// What waits in the agent's own queue on that device.
fn taken(note: &Value) -> Vec<String> {
    let rows = items(&note["activity"]).filter(|row| row["queued"] == true);
    rows.filter_map(|row| row["text"].as_str())
        .filter(|text| display(text, 2400))
        .map(str::to_owned)
        .take(30)
        .collect()
}

/// The tag that names a conversation on every paired device.
fn conversation(note: &Value) -> Option<String> {
    note["conversation"]
        .as_str()
        .filter(|tag| tag.len() == 64 && tag.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .map(str::to_owned)
}

/// Turns from before the ones in the report of the device.
pub(super) fn page(note: &Value, task: &str) -> Result<PairedChatPage> {
    let messages = messages(note, task)?;
    let shared = note["history_allowed"] == true && note["history_notice"].is_null();
    ensure!(shared && !messages.is_empty(), NO_EARLIER);
    Ok(PairedChatPage {
        conversation: conversation(note),
        messages,
        earlier: cursor(&note["earlier"]),
    })
}

pub(super) fn view(note: &Value, task: &str) -> Result<PairedChat> {
    let messages = messages(note, task)?;
    let pending: Vec<_> = items(&note["pending"])
        .take(64)
        .filter_map(|row| {
            let mut pending: PairedChatRequest = serde_json::from_value(row.clone()).ok()?;
            if !request_id(&pending.id) {
                return None;
            }
            let valid = match &mut pending.prompt {
                PairedChatPrompt::Question {
                    question,
                    choices,
                    answer,
                } => {
                    answer.take_if(|token| {
                        note["canSend"] != true
                            || !togle_session::QuestionAnswer::offered(&pending.id, token)
                    });
                    words(question, whole::QUESTION, true).is_ok()
                        && (!choices.is_empty() || answer.is_some())
                        && choices.len() <= whole::OPTIONS
                        && choices
                            .iter()
                            .all(|choice| words(choice, whole::OPTION, false).is_ok())
                }
                PairedChatPrompt::Command {
                    command,
                    folder,
                    approval,
                    danger,
                    connector,
                    note,
                } => {
                    let asked = Asked {
                        command,
                        folder,
                        files: &[],
                        connector: connector.as_deref(),
                        danger: danger.as_deref(),
                        note: note.as_deref(),
                    };
                    asked.whole().is_ok() && token(&approval.0)
                }
                PairedChatPrompt::Edit {
                    files,
                    folder,
                    approval,
                    danger,
                } => {
                    let asked = Asked {
                        folder,
                        files,
                        danger: danger.as_deref(),
                        ..Asked::default()
                    };
                    !files.is_empty() && asked.whole().is_ok() && token(&approval.0)
                }
            };
            valid.then_some(pending)
        })
        .collect();
    let receipts = items(&note["receipts"])
        .take(256)
        .filter_map(|row| {
            let mut receipt: PairedChatReceipt = serde_json::from_value(row.clone()).ok()?;
            if receipt.id.len() != 24
                || !receipt
                    .id
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
            {
                return None;
            }
            receipt.cursor = cursor(&row["cursor"]);
            receipt.text = receipt.text.filter(|text| display(text, 2400));
            Some(receipt)
        })
        .collect();
    // An agent without a window goes on while its screen opens.
    let background = note["native_background"] == true;
    let state = note["state"]
        .as_str()
        .and_then(togle_native_reach::reported_agent_status)
        .map(togle_session::AgentStatus::as_str);
    let rests = note["working"] == false && state.is_some_and(togle_native_reach::rests);
    let free = note["canSend"] == false && note["pending"].as_array().is_some_and(Vec::is_empty);
    let takeover = serde_json::from_value::<CliTakeover>(note["native_takeover"].clone());
    let takeover = takeover.ok().filter(|takeover| {
        let offer = takeover.offer.as_ref();
        free && offer.is_none_or(|offer| offer.valid_for(note["conversation"].as_str()))
    });
    let continuation = if free && (rests || background) {
        serde_json::from_value::<togle_session::CliContinuation>(note["native_continue"].clone())
            .ok()
            .filter(|offer| offer.valid_for(note["conversation"].as_str()))
    } else {
        None
    };
    let can_send = note["canSend"] == true;
    let asks = state == Some("waiting") && pending.is_empty();
    let refusal = serde_json::from_value::<Refusal>(note["native_refusal"].clone());
    let refusal = refusal
        .ok()
        .filter(|refusal| asks && can_send && refusal.valid());
    let progress = note["progress"].as_str().filter(|s| {
        display(s, 600) && s.encode_utf16().count() <= 600 && !s.chars().any(char::is_control)
    });
    let working = togle_session::agent_work::reported_working(
        note["working"].as_bool(),
        state.or_else(|| note["state"].as_str()),
        progress,
    );
    Ok(PairedChat {
        can_stop: can_send && note["canStop"] == true,
        turn: note["turn"]
            .as_str()
            .filter(|turn| (1..=64).contains(&turn.len()))
            .map(str::to_owned),
        stopping: note["native_stopping"] == true,
        asks: asks.then(|| TerminalNeed::reported(note["waitingFor"].as_str())),
        refusal,
        holds: note["native_holds"] == true,
        queue: serde_json::from_value::<PairedQueue>(note["queue"].clone())
            .ok()
            .filter(PairedQueue::valid),
        taken: taken(note),
        terminal: note["native_terminal"].as_bool(),
        state: state.map(str::to_owned),
        continuation,
        background,
        takeover,
        working,
        progress: progress.filter(|_| working).map(str::to_owned),
        messages,
        earlier: cursor(&note["earlier"]),
        shares_history: note["history_allowed"] == true,
        can_send,
        accepts_image: can_send && note["native_image_upload"] == true,
        accepts_quotes: can_send
            && (note["native_quotes"] == true
                || (note.get("receipts").is_none() && note.get("conversation").is_none())),
        pending,
        receipts,
        runner: note["runner"]
            .as_str()
            .filter(|runner| runner.len() <= 80)
            .map(str::to_owned),
        conversation: conversation(note),
        ..PairedChat::default()
    })
}

pub(super) fn authorize(view: &PairedChat, operation: &PairedChatAction) -> Result<()> {
    let allowed = match operation {
        PairedChatAction::Continue { offer } => !view.can_send && (view.background || !view.working)
            && view.pending.is_empty() && offer.valid_for(view.conversation.as_deref())
            && view.continuation.as_ref().is_some_and(|current| current.token.0 == offer.token.0),
        PairedChatAction::TakeOver { takeover } => !view.can_send && view.pending.is_empty()
            && view.takeover.as_ref().is_some_and(|current| {
                let offers = |takeover: &CliTakeover| takeover
                    .offer_for(view.conversation.as_deref())
                    .map(|offer| offer.token.0.clone());
                let offer = offers(takeover);
                // A turn that began since then needs another look.
                (takeover.interrupts || !current.interrupts)
                    && offer.is_some() && offer == offers(current)
            }),
        PairedChatAction::Send { quote,.. } => view.can_send && (quote.is_none() || view.accepts_quotes),
        PairedChatAction::Choice { request, index } => view.pending.iter().any(|item| item.id == *request
            && matches!(&item.prompt, PairedChatPrompt::Question { choices, .. } if *index < choices.len())),
        PairedChatAction::Answer(answer) => view.can_send && answer.valid()
            && view.pending.iter().any(|item| item.id == answer.request
                && matches!(&item.prompt, PairedChatPrompt::Question { answer: Some(token), .. }
                    if token.0 == answer.token.0)),
        PairedChatAction::Decide { request, approval, allow } => view.pending.iter().any(|item| item.id == *request
            && matches!(&item.prompt, PairedChatPrompt::Command { approval: current, .. }
                | PairedChatPrompt::Edit { approval: current, .. } if current.0 == approval.0))
            || !allow && view.refusal.as_ref().is_some_and(|refusal| refusal.request == *request
                && refusal.token.0 == approval.0),
        // The turn that the person saw may be over by now.
        PairedChatAction::Stop { turn } => view.can_stop
            && (turn.is_none() || view.turn.is_none() || *turn == view.turn),
        PairedChatAction::SendQueued { revision } => view.can_send
            && view.queue.as_ref().is_some_and(|queue| queue.can_send && queue.revision == *revision),
        PairedChatAction::RemoveQueued { revision, index } => view.can_send
            && view.queue.as_ref().is_some_and(|queue| queue.revision == *revision && *index < queue.messages.len()),
    };
    ensure!(
        allowed,
        "The computer no longer takes this action. Check the conversation and try again."
    );
    Ok(())
}

pub(super) fn result(note: &Value) -> Result<Reply> {
    ensure!(
        note["ok"] == true,
        "{}",
        note["message"]
            .as_str()
            .filter(|message| display(message, 1000))
            .unwrap_or("The other computer declined this action")
    );
    Ok(Reply::Ok)
}

fn items(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

fn request_id(value: &str) -> bool {
    (1..=200).contains(&value.len()) && safe(value)
}

fn cursor(value: &Value) -> Option<String> {
    let text = value.as_str()?;
    valid_cursor(text).then(|| text.to_owned())
}

pub(super) fn valid_cursor(text: &str) -> bool {
    (1..=256).contains(&text.len()) && base64url(text)
}

fn token(value: &str) -> bool {
    value.len() == 43 && base64url(value)
}

fn base64url(value: &str) -> bool {
    value
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
}

fn display(value: &str, limit: usize) -> bool {
    !value.trim().is_empty() && value.chars().count() <= limit && safe(value)
}

fn safe(value: &str) -> bool {
    value
        .chars()
        .all(|ch| !ch.is_control() || matches!(ch, '\t' | '\n' | '\r'))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Another computer says that only its session shows a command. From here
    /// it takes a no with the token of this very request.
    #[test]
    fn a_command_that_stays_on_its_computer_takes_only_a_no() {
        let token = "t".repeat(43);
        let read = |state: &str, sends: bool, refusal: Value| {
            let note = json!({"kind": "session", "task": "17", "activity": [], "working": true,
                "state": state, "canSend": sends, "pending": [], "waitingFor": "approval",
                "native_refusal": refusal});
            view(&note, "17").unwrap()
        };
        let refusal = json!({"request": "8", "why": "hidden", "token": token});
        let shown = read("waiting", true, refusal.clone());
        assert_eq!(shown.asks, Some(TerminalNeed::Approval));
        assert_eq!(
            shown.refusal.as_ref().map(|refusal| refusal.why),
            Some(whole::Unseen::Hidden)
        );
        let decide = |request: &str, token: &str, allow: bool| {
            let approval = togle_session::SecretText(token.into());
            let request = request.into();
            authorize(
                &shown,
                &PairedChatAction::Decide {
                    request,
                    approval,
                    allow,
                },
            )
            .is_ok()
        };
        assert!(decide("8", &token, false));
        assert!(!decide("8", &token, true));
        assert!(!decide("9", &token, false) && !decide("8", &"u".repeat(43), false));
        let wrong = json!({"request": "8", "why": "hidden", "token": "short"});
        assert!(read("waiting", true, wrong).refusal.is_none());
        assert!(read("working", true, refusal.clone()).refusal.is_none());
        assert!(read("waiting", false, refusal).refusal.is_none());
    }

    /// A computer with an earlier version may still send such a request.
    #[test]
    fn a_request_with_a_hidden_sign_stays_on_its_computer() {
        let pending = |row: Value| {
            let note = json!({"kind": "session", "task": "17", "activity": [], "working": true,
                "state": "working", "canSend": true, "pending": [row]});
            view(&note, "17").unwrap().pending.len()
        };
        let command = |command: &str, folder: &str| {
            pending(
                json!({"id": "8", "kind": "command", "command": command, "folder": folder,
                "approval": "x".repeat(43)}),
            )
        };
        assert_eq!(command("cargo test\n\tcargo build", "/work/shop"), 1);
        for hidden in ['\u{202e}', '\u{200b}', '\u{3164}', '\u{fe0f}', '\u{e0041}'] {
            assert_eq!(command(&format!("rm a{hidden}b"), "/work/shop"), 0);
            assert_eq!(command("ls", &format!("/work/a{hidden}b")), 0);
        }
        let question = |text: &str| {
            pending(json!({"id": "9", "kind": "question", "question": text,
                "choices": ["Red", "Blue"]}))
        };
        assert_eq!(question("⚠️ Which color?"), 1);
        assert_eq!(question("Which color?\u{e0041}"), 0);
    }

    #[test]
    fn a_text_answer_can_only_go_to_the_current_writable_question() {
        let mut note = json!({
            "kind":"session", "task":"17", "activity":[], "working":true, "state":"working",
            "canSend":true, "pending":[{"id":"8","kind":"question","choices":[],
                "question":"Where?", "nativeAnswer":"x".repeat(43)}]});
        assert_eq!(
            request("id", "17", 1, false)["query"]["native_answers"],
            true
        );
        let answer = PairedChatAction::Answer(togle_session::QuestionAnswer {
            request: "8".into(),
            token: togle_session::SecretText("x".repeat(43)),
            text: "In the test folder".into(),
        });
        validate(&answer).unwrap();
        authorize(&view(&note, "17").unwrap(), &answer).unwrap();
        let wire = action("id", "17", 1, &answer);
        assert_eq!(wire["act"]["what"], "reply-text");
        assert_eq!(wire["act"]["request"], "8");
        assert_eq!(wire["act"]["text"], "In the test folder");
        note["canSend"] = json!(false);
        assert!(authorize(&view(&note, "17").unwrap(), &answer).is_err());
        note["canSend"] = json!(true);
        note["pending"][0]["id"] = json!("9");
        assert!(authorize(&view(&note, "17").unwrap(), &answer).is_err());
        note["pending"][0]["id"] = json!("8");
        note["pending"][0]["nativeAnswer"] = json!("y".repeat(43));
        assert!(authorize(&view(&note, "17").unwrap(), &answer).is_err());
        note["pending"][0]
            .as_object_mut()
            .unwrap()
            .remove("nativeAnswer");
        note["state"] = json!("waiting");
        note["waitingFor"] = json!("an answer");
        let old = view(&note, "17").unwrap();
        assert!(old.pending.is_empty() && old.asks == Some(TerminalNeed::Answer));
        assert!(authorize(&old, &answer).is_err());
    }

    #[test]
    fn a_paired_refresh_clears_an_old_progress_line() {
        let mut note =
            json!({"kind":"session","task":"17","activity":[],"progress":"Reading files"});
        let latest = |note: &Value| view(note, "17").unwrap();
        assert_eq!(latest(&note).progress.as_deref(), Some("Reading files"));
        note["progress"] = json!("Reading\nprivate");
        assert!(!latest(&note).working && latest(&note).progress.is_none());
        note["progress"] = json!("Editing files");
        for state in [
            "idle", "waiting", "stopped", "ready", "failed", "watching", "offline",
        ] {
            note["state"] = json!(state);
            assert_eq!(latest(&note).state.as_deref(), Some(state));
            assert!(!latest(&note).working && latest(&note).progress.is_none());
        }
        note["state"] = json!("future-state");
        assert!(latest(&note).state.is_none() && !latest(&note).working);
        for (old, canonical) in [
            ("error", "failed"),
            ("ended", "stopped"),
            ("running", "working"),
        ] {
            note["state"] = json!(old);
            assert_eq!(latest(&note).state.as_deref(), Some(canonical));
            assert_eq!(latest(&note).working, canonical == "working");
        }
        note["state"] = json!("working");
        assert_eq!(latest(&note).progress.as_deref(), Some("Editing files"));
        note["working"] = json!(false);
        assert!(!latest(&note).working && latest(&note).progress.is_none());
    }

    #[test]
    fn continue_is_bound_to_the_reviewed_stopped_chat() {
        let tag = "a".repeat(64);
        let mut note = json!({"kind":"session","task":"17","activity":[],"canSend":false,
            "state":"stopped","working":false,"pending":[],"conversation":tag,"native_terminal":true,
            "native_continue":{"token":"A".repeat(43),"conversation":tag}});
        let current = view(&note, "17").unwrap();
        assert_eq!(current.terminal, Some(true));
        let op = PairedChatAction::Continue {
            offer: current.continuation.clone().unwrap(),
        };
        validate(&op).unwrap();
        authorize(&current, &op).unwrap();
        let wire = action("abc", "17", 123, &op);
        assert_eq!(wire["act"]["what"], "continue-cli");
        assert!(wire["act"].get("text").is_none());
        assert!(!format!("{op:?}").contains(&"A".repeat(43)));
        for (field, value) in [
            ("state", json!("waiting")),
            ("state", json!("working")),
            ("state", json!("watching")),
            ("state", json!("offline")),
            ("state", json!("unknown")),
            ("canSend", json!(true)),
            ("working", json!(true)),
            ("pending", json!([{}])),
            ("conversation", json!("b".repeat(64))),
            ("native_continue", Value::Null),
        ] {
            let mut changed = note.clone();
            changed[field] = value;
            let stale = view(&changed, "17").unwrap();
            assert!(stale.continuation.is_none());
            assert!(authorize(&stale, &op).is_err());
        }
        // A saved turn may retain its outcome. Open terminals with the same
        // state cannot authorize continuation.
        for state in ["idle", "failed", "ready"] {
            let mut saved = note.clone();
            saved["state"] = json!(state);
            authorize(&view(&saved, "17").unwrap(), &op).unwrap();
            saved["canSend"] = json!(true);
            assert!(authorize(&view(&saved, "17").unwrap(), &op).is_err());
        }
        note["native_continue"]["token"] = json!("B".repeat(43));
        assert!(authorize(&view(&note, "17").unwrap(), &op).is_err());
    }

    #[test]
    fn an_agent_without_a_window_opens_while_it_works() {
        let tag = "a".repeat(64);
        let note = json!({"kind":"session","task":"17","activity":[],"canSend":false,
            "state":"working","working":true,"pending":[],"conversation":tag,
            "native_background":true,
            "native_continue":{"token":"A".repeat(43),"conversation":tag}});
        let current = view(&note, "17").unwrap();
        assert!(current.background && current.working);
        let op = PairedChatAction::Continue {
            offer: current.continuation.clone().unwrap(),
        };
        authorize(&current, &op).unwrap();
        // It got a window since then.
        let mut opened = note.clone();
        opened["native_background"] = Value::Null;
        assert!(authorize(&view(&opened, "17").unwrap(), &op).is_err());
    }

    #[test]
    fn taking_control_names_the_turn_that_someone_saw() {
        let tag = "a".repeat(64);
        let note = |token: &str, interrupts: bool| {
            json!({"kind":"session","task":"17","activity":[],"canSend":false,
                "state":"working","working":true,"pending":[],"conversation":tag,
                "native_takeover":{"interrupts":interrupts,
                    "offer":{"token":token.repeat(43),"conversation":tag}}})
        };
        let take = |note: &Value| {
            let takeover = view(note, "17").unwrap().takeover.unwrap();
            PairedChatAction::TakeOver { takeover }
        };
        let quiet = note("A", false);
        let op = take(&quiet);
        validate(&op).unwrap();
        authorize(&view(&quiet, "17").unwrap(), &op).unwrap();
        let wire = action("abc", "17", 123, &op);
        assert_eq!(wire["act"]["what"], "take-over-cli");
        assert_eq!(wire["act"]["interrupt"], false);
        assert_eq!(wire["act"]["conversation"], tag);
        // A turn began since then, or the offer is another one.
        for changed in [note("A", true), note("B", false)] {
            assert!(authorize(&view(&changed, "17").unwrap(), &op).is_err());
        }
        let busy = note("A", true);
        let op = take(&busy);
        assert_eq!(action("abc", "17", 123, &op)["act"]["interrupt"], true);
        authorize(&view(&busy, "17").unwrap(), &op).unwrap();
        // The turn that would have ended is over already.
        authorize(&view(&quiet, "17").unwrap(), &op).unwrap();

        // Without an offer it only says that it has to wait.
        let mut waits = busy.clone();
        waits["native_takeover"]["offer"] = Value::Null;
        let shown = view(&waits, "17").unwrap();
        assert!(
            shown
                .takeover
                .as_ref()
                .is_some_and(|takeover| takeover.offer.is_none())
        );
        assert!(validate(&take(&waits)).is_err() && authorize(&shown, &op).is_err());
        for (field, value) in [
            ("canSend", json!(true)),
            ("pending", json!([{}])),
            ("conversation", json!("b".repeat(64))),
        ] {
            let mut other = busy.clone();
            other[field] = value;
            assert!(view(&other, "17").unwrap().takeover.is_none(), "{field}");
        }
    }

    #[test]
    fn earlier_turns_start_where_the_device_said() {
        let note = json!({"kind":"session","task":"17","canSend":true,"history_allowed":true,
            "earlier":"b2xk","activity":[{"kind":"you","text":"Latest","cursor":"bmV3"}]});
        let current = view(&note, "17").unwrap();
        assert!(current.shares_history);
        let before = current.earlier.unwrap();
        let wire = earlier("abc", "17", 123, &before);
        assert_eq!(wire["kind"], "phone-read");
        assert_eq!(wire["query"]["before"], "b2xk");
        assert_eq!(wire["query"]["view"], "chat");
        assert!(!valid_cursor("") && !valid_cursor("old turn") && !valid_cursor(&"a".repeat(257)));

        let tag = "a".repeat(64);
        let mut answer = json!({"kind":"session","task":"17","history_allowed":true,
            "conversation":tag,"earlier":"b2xkZXN0",
            "activity":[{"kind":"you","text":"First","cursor":"b2xk"},{"kind":"agent","text":"Done"}]});
        let older = page(&answer, "17").unwrap();
        assert_eq!(older.earlier.as_deref(), Some("b2xkZXN0"));
        assert_eq!(older.conversation.as_deref(), Some(tag.as_str()));
        let said: Vec<_> = older
            .messages
            .iter()
            .map(|row| (row.user, row.text.as_str()))
            .collect();
        assert_eq!(said, [(true, "First"), (false, "Done")]);
        assert!(page(&answer, "18").is_err());
        for (field, value) in [
            ("history_allowed", json!(false)),
            (
                "history_notice",
                json!("This part of Chat is no longer available."),
            ),
            ("activity", json!([])),
        ] {
            let mut refused = answer.clone();
            refused[field] = value;
            assert_eq!(page(&refused, "17").unwrap_err().to_string(), NO_EARLIER);
        }
        answer["kind"] = json!("tasks");
        assert!(page(&answer, "17").is_err());
    }

    #[test]
    fn stop_and_the_queue_need_what_the_last_report_offered() {
        let revision = "r".repeat(43);
        let mut note = json!({"kind":"session","task":"17","activity":[],"canSend":true,
            "canStop":true,"turn":"2","state":"working","working":true,"native_holds":true,
            "queue":{"revision":revision,"messages":["Run the tests"],"canSend":false}});
        let current = view(&note, "17").unwrap();
        assert!(current.can_stop && current.holds && current.asks.is_none());
        let stop = |turn: Option<&str>| PairedChatAction::Stop {
            turn: turn.map(str::to_owned),
        };
        authorize(&current, &stop(Some("2"))).unwrap();
        assert_eq!(current.turn.as_deref(), Some("2"));
        assert!(
            authorize(&current, &stop(Some("1"))).is_err(),
            "that turn is over"
        );
        let release = PairedChatAction::SendQueued {
            revision: revision.clone(),
        };
        let remove = |index| PairedChatAction::RemoveQueued {
            revision: revision.clone(),
            index,
        };
        // The device says that the agent cannot take the messages now.
        assert!(authorize(&current, &release).is_err());
        authorize(&current, &remove(0)).unwrap();
        assert!(authorize(&current, &remove(1)).is_err());
        assert!(validate(&remove(PairedQueue::MOST)).is_err());
        assert_eq!(action("abc", "17", 1, &remove(0))["act"]["index"], 0);
        assert_eq!(action("abc", "17", 1, &release)["act"]["action"], "send");
        assert_eq!(
            action("abc", "17", 1, &stop(Some("2")))["act"],
            json!({"what":"stop","task":"17","turn":"2"})
        );
        // A device with an earlier version names no turn.
        let mut earlier = note.clone();
        earlier.as_object_mut().unwrap().remove("turn");
        authorize(&view(&earlier, "17").unwrap(), &stop(None)).unwrap();
        assert_eq!(
            action("abc", "17", 1, &stop(None))["act"],
            json!({"what":"stop","task":"17"})
        );
        note["queue"]["revision"] = json!("s".repeat(43));
        assert!(authorize(&view(&note, "17").unwrap(), &remove(0)).is_err());
        note["queue"]["revision"] = json!("not a revision");
        assert!(view(&note, "17").unwrap().queue.is_none());

        note["state"] = json!("waiting");
        note["waitingFor"] = json!("approval");
        let asking = view(&note, "17").unwrap();
        assert_eq!(asking.asks, Some(TerminalNeed::Approval));
        note["pending"] =
            json!([{"id":"one","kind":"question","question":"Which one?","choices":["A","B"]}]);
        assert!(view(&note, "17").unwrap().asks.is_none());
        note["canSend"] = json!(false);
        assert!(!view(&note, "17").unwrap().can_stop);
        assert!(authorize(&view(&note, "17").unwrap(), &stop(Some("2"))).is_err());
    }

    #[test]
    fn quoted_actions_require_support_and_recheck_write_access() {
        let mut note =
            json!({"kind":"session","task":"17","activity":[],"canSend":true,"receipts":[]});
        let send = PairedChatAction::Send {
            text: "界".repeat(4000),
            quote: togle_session::Quote::from_visible_text("quoted"),
        };
        validate(&send).unwrap();
        let old = view(&note, "17").unwrap();
        assert!(authorize(&old, &send).is_err());
        note["native_quotes"] = json!(true);
        authorize(&view(&note, "17").unwrap(), &send).unwrap();
        let wire = action("abc", "17", 123, &send);
        assert_eq!(wire["act"]["quote"], "quoted");
        assert_eq!(wire["act"]["text"], "界".repeat(4000));
        note["canSend"] = json!(false);
        assert!(authorize(&view(&note, "17").unwrap(), &send).is_err());
        assert!(
            validate(&PairedChatAction::Send {
                text: "💡".repeat(2001),
                quote: None
            })
            .is_err()
        );
    }
}
