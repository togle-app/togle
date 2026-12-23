use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use togle_session::{
    PairedChat, PairedChatAction, PairedChatMessage, PairedChatPage, PairedChatPrompt,
    PairedChatReceipt, PairedChatRequest, PairedQueue, Reply, TerminalNeed,
};

pub(super) const NO_EARLIER: &str = "Earlier messages are unavailable. Try again.";
const QUEUE_CHANGED: &str = "The queue changed. Check it and try again.";

pub(super) fn request(id: &str, task: &str, at: u64, rich: bool) -> Value {
    let mut query = json!({"kind": "session", "task": task, "view": "chat"});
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
        PairedChatAction::Send { text, quote } => {
            togle_session::quote::send_message(task, id, at, text, quote.as_ref())
        }
        PairedChatAction::Choice { request, index } => {
            json!({"what": "reply-choice", "task": task, "request": request, "choice": index})
        }
        PairedChatAction::Decide {
            request,
            approval,
            allow,
        } => {
            json!({"what": if *allow { "allow-once" } else { "refuse-approval" },
                "task": task, "request": request, "token": approval.0})
        }
        PairedChatAction::Stop => json!({"what": "stop", "task": task}),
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
        PairedChatAction::Send { text, .. } => ensure!(
            !text.trim().is_empty() && togle_session::quote::fits_reply(text) && safe(text),
            "Enter a message up to 4,000 characters"
        ),
        PairedChatAction::Choice { request, index } => {
            ensure!(request_id(request) && *index < 10, "Invalid answer")
        }
        PairedChatAction::Decide {
            request, approval, ..
        } => ensure!(
            request_id(request) && token(&approval.0),
            "Refresh the command before deciding"
        ),
        PairedChatAction::Stop => {}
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
        "The host did not share that conversation"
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
        })
    });
    Ok(said.take(60).collect())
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
            let pending: PairedChatRequest = serde_json::from_value(row.clone()).ok()?;
            if !request_id(&pending.id) {
                return None;
            }
            let valid = match &pending.prompt {
                PairedChatPrompt::Question { question, choices } => {
                    display(question, 1000)
                        && (1..=10).contains(&choices.len())
                        && choices.iter().all(|choice| display(choice, 200))
                }
                PairedChatPrompt::Command {
                    command,
                    folder,
                    approval,
                } => display(command, 2400) && display(folder, 400) && token(&approval.0),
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
    let continuation = if note["canSend"] == false
        && note["state"]
            .as_str()
            .is_some_and(togle_native_reach::rests)
        && note["working"] == false
        && note["pending"].as_array().is_some_and(Vec::is_empty)
    {
        serde_json::from_value::<togle_session::CliContinuation>(note["native_continue"].clone())
            .ok()
            .filter(|offer| offer.valid_for(note["conversation"].as_str()))
    } else {
        None
    };
    let can_send = note["canSend"] == true;
    let asks = note["state"] == "waiting" && pending.is_empty();
    Ok(PairedChat {
        can_stop: can_send && note["canStop"] == true,
        stopping: note["native_stopping"] == true,
        asks: asks.then(|| TerminalNeed::reported(note["waitingFor"].as_str())),
        holds: note["native_holds"] == true,
        queue: serde_json::from_value::<PairedQueue>(note["queue"].clone())
            .ok()
            .filter(PairedQueue::valid),
        taken: taken(note),
        terminal: note["native_terminal"].as_bool(),
        state: note["state"]
            .as_str()
            .filter(|state| matches!(*state, "idle" | "waiting" | "working" | "stopped"))
            .map(str::to_owned),
        continuation,
        working: note["working"]
            .as_bool()
            .unwrap_or_else(|| note["progress"].is_string()),
        progress: note["progress"]
            .as_str()
            .filter(|s| {
                display(s, 600)
                    && s.encode_utf16().count() <= 600
                    && !s.chars().any(char::is_control)
            })
            .map(str::to_owned),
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
        PairedChatAction::Continue { offer } => !view.can_send && !view.working
            && view.pending.is_empty() && offer.valid_for(view.conversation.as_deref())
            && view.continuation.as_ref().is_some_and(|current| current.token.0 == offer.token.0),
        PairedChatAction::Send { quote,.. } => view.can_send && (quote.is_none() || view.accepts_quotes),
        PairedChatAction::Choice { request, index } => view.pending.iter().any(|item| item.id == *request
            && matches!(&item.prompt, PairedChatPrompt::Question { choices, .. } if *index < choices.len())),
        PairedChatAction::Decide { request, approval, .. } => view.pending.iter().any(|item| item.id == *request
            && matches!(&item.prompt, PairedChatPrompt::Command { approval: current, .. } if current.0 == approval.0)),
        PairedChatAction::Stop => view.can_stop,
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
            .unwrap_or("The paired host declined this action")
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
        // A conversation from outside Togle never ran here, so it did not stop.
        let mut found = note.clone();
        found["state"] = json!("idle");
        authorize(&view(&found, "17").unwrap(), &op).unwrap();
        note["native_continue"]["token"] = json!("B".repeat(43));
        assert!(authorize(&view(&note, "17").unwrap(), &op).is_err());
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
            "canStop":true,"state":"working","working":true,"native_holds":true,
            "queue":{"revision":revision,"messages":["Run the tests"],"canSend":false}});
        let current = view(&note, "17").unwrap();
        assert!(current.can_stop && current.holds && current.asks.is_none());
        authorize(&current, &PairedChatAction::Stop).unwrap();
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
            action("abc", "17", 1, &PairedChatAction::Stop)["act"]["what"],
            "stop"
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
        assert!(authorize(&view(&note, "17").unwrap(), &PairedChatAction::Stop).is_err());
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
