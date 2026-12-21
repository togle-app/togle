use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use togle_session::{
    PairedChat, PairedChatAction, PairedChatMessage, PairedChatPrompt, PairedChatReceipt,
    PairedChatRequest, Reply,
};

pub(super) fn request(id: &str, task: &str, at: u64, rich: bool) -> Value {
    let mut query = json!({"kind": "session", "task": task, "view": "chat"});
    if rich {
        query["native_history"] = json!(true);
        query["native_receipts"] = json!(true);
        query["native_drafts"] = json!(true);
    }
    json!({"kind": "phone-read", "n": id, "at": at, "query": query})
}

pub(super) fn action(id: &str, task: &str, at: u64, operation: &PairedChatAction) -> Value {
    let act = match operation {
        PairedChatAction::Send { text } => {
            json!({"what": "send-message", "task": task, "id": id, "createdAt": at, "text": text})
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
    };
    json!({"kind": "act", "n": id, "at": at, "act": act})
}

pub(super) fn validate(operation: &PairedChatAction) -> Result<()> {
    match operation {
        PairedChatAction::Send { text } => ensure!(
            !text.trim().is_empty() && text.len() <= 4000 && safe(text),
            "Enter a message up to 4 KB"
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
    }
    Ok(())
}

pub(super) fn view(note: &Value, task: &str) -> Result<PairedChat> {
    ensure!(
        note["kind"] == "session" && note["task"] == task,
        "The host did not share that conversation"
    );
    let messages = note["activity"]
        .as_array()
        .context("The conversation is unavailable")?
        .iter()
        .filter_map(|row| {
            let user = match row["kind"].as_str()? {
                "you" => true,
                "agent" => false,
                _ => return None,
            };
            let text = row["text"].as_str()?;
            let attachments = row["attachments"]
                .as_array()
                .is_some_and(|attachments| !attachments.is_empty());
            let mut text: String = text.chars().take(8000).collect();
            if text.is_empty() && attachments {
                text = "[Attachment]".into();
            }
            Some(PairedChatMessage {
                user,
                text,
                cursor: cursor(&row["cursor"]),
            })
        })
        .take(60)
        .collect();
    let pending = items(&note["pending"])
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
    Ok(PairedChat {
        messages,
        can_send: note["canSend"] == true,
        pending,
        receipts,
        runner: note["runner"]
            .as_str()
            .filter(|runner| runner.len() <= 80)
            .map(str::to_owned),
        conversation: note["conversation"]
            .as_str()
            .filter(|tag| tag.len() == 64 && tag.bytes().all(|byte| byte.is_ascii_hexdigit()))
            .map(str::to_owned),
        ..PairedChat::default()
    })
}

pub(super) fn authorize(view: &PairedChat, operation: &PairedChatAction) -> Result<()> {
    let allowed = match operation {
        PairedChatAction::Send { .. } => view.can_send,
        PairedChatAction::Choice { request, index } => view.pending.iter().any(|item| item.id == *request
            && matches!(&item.prompt, PairedChatPrompt::Question { choices, .. } if *index < choices.len())),
        PairedChatAction::Decide { request, approval, .. } => view.pending.iter().any(|item| item.id == *request
            && matches!(&item.prompt, PairedChatPrompt::Command { approval: current, .. } if current.0 == approval.0)),
    };
    ensure!(
        allowed,
        "The host is no longer accepting this action. Refresh Chat to check the current request."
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
    ((1..=256).contains(&text.len()) && base64url(text)).then(|| text.to_owned())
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
