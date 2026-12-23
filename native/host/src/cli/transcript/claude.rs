//! What a Claude Code record says. Claude Code adds reminders, notices and
//! tags of its own to a person's words, and it records what waits in its own
//! queue. The rules follow the original's claude-sessions.ts.
use super::{ResumeRecord, activity, merge::Message, turn::Phase};
use anyhow::{Result, ensure};
use serde_json::Value;
use std::path::Path;

/// Everything that Claude Code itself puts into a person's message.
const ADDED: [&str; 12] = [
    "system-reminder",
    "command-name",
    "command-message",
    "command-args",
    "local-command-stdout",
    "local-command-stderr",
    "local-command-caveat",
    "task-notification",
    "bash-input",
    "bash-stdout",
    "bash-stderr",
    "user-prompt-submit-hook",
];

pub(super) fn record(row: &Value, source: &ResumeRecord) -> Result<Option<Message>> {
    if row["isSidechain"] == true {
        return Ok(None);
    }
    let queue = row["sessionId"] == source.thread.as_str();
    match row["type"].as_str() {
        Some("call-started") if queue && row["isMeta"] != true => {
            if !row["cwd"].is_null() {
                owned(row, source)?;
            }
            Ok(activity::claude_start(row))
        }
        Some("queue-operation") if queue => Ok(waits(row)),
        Some("attachment") if queue => Ok(taken(&row["attachment"])),
        Some("user") => {
            owned(row, source)?;
            Ok(said(row))
        }
        Some("assistant") => {
            if row["isMeta"] == true
                || row["isApiErrorMessage"] == true
                || row["message"]["model"] == "<synthetic>"
            {
                return Ok(None);
            }
            owned(row, source)?;
            Ok(answered(&row["message"]))
        }
        _ => Ok(None),
    }
}

fn owned(row: &Value, source: &ResumeRecord) -> Result<()> {
    // A person's own conversation can move between folders, and a fork keeps
    // the ID of the conversation that it began with.
    if source.found {
        return Ok(());
    }
    let cwd = row["cwd"].as_str();
    let cwd = cwd.and_then(|cwd| Path::new(cwd).canonicalize().ok());
    ensure!(
        row["sessionId"] == source.thread.as_str()
            && cwd.as_deref() == Some(source.folder.as_path()),
        "This Claude record belongs to another project or thread"
    );
    Ok(())
}

/// What a person asked with this record, for the title of a conversation.
pub(in crate::cli) fn asked(row: &Value) -> Option<String> {
    (row["type"] == "user" && row["isSidechain"] != true)
        .then(|| said(row))?
        .filter(|message| message.phase == Phase::Final)
        .map(|message| message.text)
}

/// A message from a person. What something else sent, such as a scheduled
/// prompt, only leaves the queue here.
fn said(row: &Value) -> Option<Message> {
    let message = &row["message"];
    if message["role"] != "user" {
        return None;
    }
    let content = &message["content"];
    let text = words(&text(content));
    if ["isMeta", "isCompactSummary", "isApiErrorMessage"]
        .iter()
        .any(|flag| row[*flag] == true)
        || !human(&row["origin"])
    {
        return left(text);
    }
    let blocks = content.as_array().into_iter().flatten();
    let images = blocks.filter(|block| block["type"] == "image").count();
    Message::new(true, text, images)
}

fn answered(message: &Value) -> Option<Message> {
    if message["role"] != "assistant" {
        return None;
    }
    let content = &message["content"];
    let text = text(content);
    if text.trim().trim_end_matches('.') == "No response requested" {
        return None;
    }
    let reason = message["stop_reason"].as_str();
    let reason = reason.or_else(|| message["stopReason"].as_str());
    let uses = |blocks: &Vec<Value>| blocks.iter().any(|block| block["type"] == "tool_use");
    let phase = if matches!(reason, Some("tool_use" | "pause_turn" | "progress"))
        || content.as_array().is_some_and(uses)
    {
        Phase::Progress
    } else if matches!(reason, Some("end_turn" | "stop_sequence" | "final")) {
        Phase::Final
    } else {
        Phase::Pending
    };
    Message::new(false, text, 0)
        .map(|message| message.phase(phase))
        .or_else(|| (phase != Phase::Pending).then(|| Message::marker(phase)))
        .map(|message| activity::claude(message, content))
}

/// Words that someone typed while Claude Code worked, or took back into the
/// prompt. The record of the turn that takes them in settles the others.
fn waits(row: &Value) -> Option<Message> {
    let text = row["content"].as_str().map(words);
    match (row["operation"].as_str()?, text) {
        ("enqueue", Some(text)) => {
            Message::new(true, text, 0).map(|message| message.phase(Phase::Queued))
        }
        ("popAll", None) => Some(Message::marker(Phase::Withdrawn)),
        ("popAll", Some(text)) => left(text),
        ("remove", Some(text)) if row["reason"] != "absorbed_mid_turn" => left(text),
        _ => None,
    }
}

/// A turn that already runs takes in what waited. It gets no record of a
/// message. A finished task or another session arrives in the same way.
fn taken(attachment: &Value) -> Option<Message> {
    if attachment["type"] != "queued_command" {
        return None;
    }
    let prompt = &attachment["prompt"];
    let text = words(&text(prompt));
    let mode = &attachment["commandMode"];
    if (mode.is_null() || mode == "prompt") && human(&attachment["origin"]) {
        let blocks = prompt.as_array().into_iter().flatten();
        let images = blocks.filter(|block| block["type"] == "image").count();
        Message::new(true, text, images)
    } else {
        left(text)
    }
}

/// Words that left the queue, although nobody said them.
fn left(text: String) -> Option<Message> {
    Message::new(true, text, 0).map(|message| message.phase(Phase::Withdrawn))
}

fn human(origin: &Value) -> bool {
    !origin.is_object() || origin["kind"] == "human"
}

fn text(content: &Value) -> String {
    if let Some(text) = content.as_str() {
        return text.to_owned();
    }
    let blocks = content.as_array().into_iter().flatten();
    blocks
        .filter(|block| matches!(block["type"].as_str(), Some("text" | "output_text")))
        .filter_map(|block| block["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// What a person wrote, without what Claude Code added to it. A command stays
/// with the words that were typed after it.
fn words(text: &str) -> String {
    if helper(text) {
        return String::new();
    }
    let args = inside(text, "command-args").unwrap_or_default().trim();
    let command = match inside(text, "command-name").unwrap_or_default().trim() {
        _ if args.is_empty() => String::new(),
        "" => args.to_owned(),
        name => format!("/{} {args}", name.trim_start_matches('/')),
    };
    let mut rest = text.to_owned();
    for tag in ADDED {
        if rest.contains('<') {
            rest = without(&rest, tag);
        }
    }
    let rest = without_paste_tags(&rest);
    let rest = match rest.trim() {
        rest if rest.trim_end_matches('.') == "No response requested" => "",
        rest if rest.starts_with("[Request interrupted by user") && rest.ends_with(']') => "",
        rest => rest,
    };
    match (command.is_empty(), rest.is_empty()) {
        (true, _) => rest.to_owned(),
        (_, true) => command,
        _ => format!("{command}\n{rest}"),
    }
}

/// The message of a helper agent goes through the same queue.
fn helper(text: &str) -> bool {
    let text = text.trim();
    text.strip_prefix("<agent-message from=\"")
        .and_then(|rest| rest.split_once("\">"))
        .is_some_and(|(name, rest)| {
            !name.contains(['"', '\n']) && rest.trim_start_matches('\r').starts_with('\n')
        })
        && text.ends_with("\n</agent-message>")
}

fn inside<'a>(text: &'a str, tag: &str) -> Option<&'a str> {
    let (_, rest) = text.split_once(&format!("<{tag}>"))?;
    Some(rest.split_once(&format!("</{tag}>"))?.0)
}

/// Takes out every complete block. A tag that a person only names stays.
fn without(text: &str, tag: &str) -> String {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let mut kept = String::new();
    let mut rest = text;
    while let Some((before, block)) = rest.split_once(&open) {
        let Some((_, after)) = block.split_once(&close) else {
            break;
        };
        kept.push_str(before);
        rest = after;
    }
    kept + rest
}

/// Claude Code puts pasted text between two tags, with line breaks of its own
/// around it. It takes a long line that arrives at once for several pastes,
/// cut inside a word. One line goes back into the line where it was pasted.
/// Several lines stand on their own.
fn without_paste_tags(text: &str) -> String {
    const OPEN: &str = "<pasted_content";
    const CLOSE: &str = "</pasted_content";
    let mut kept = String::new();
    let mut rest = text;
    while let Some((before, tail)) = rest.split_once(OPEN) {
        let Some((mark, body)) = tail.split_once('>') else {
            break;
        };
        // The closing tag can repeat what the opening tag names.
        let ends = [format!("{CLOSE}{mark}>"), format!("{CLOSE}>")];
        let ends = ends.iter().filter_map(|end| Some((body.find(end)?, end)));
        let Some((at, end)) = ends.min() else {
            kept.push_str(before);
            rest = body;
            continue;
        };
        kept.push_str(&before[..before.len() - breaks(before.chars().rev(), 3)]);
        let pasted = &body[..at];
        let pasted = pasted.strip_prefix('\n').unwrap_or(pasted);
        let pasted = pasted.strip_suffix('\n').unwrap_or(pasted);
        if pasted.contains('\n') {
            kept.extend(["\n", pasted, "\n"]);
        } else {
            kept.push_str(pasted);
        }
        let after = &body[at + end.len()..];
        rest = &after[breaks(after.chars(), 2)..];
    }
    kept.push_str(rest);
    // A closing tag without a partner.
    let mut parts = kept.split(CLOSE);
    let mut whole = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        whole.push_str(part.split_once('>').map_or(part, |(_, after)| after));
    }
    whole
}

fn breaks(chars: impl Iterator<Item = char>, most: usize) -> usize {
    chars.take(most).take_while(|c| *c == '\n').count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_paste_reads_as_it_was_typed() {
        let paste = |text: &str, id: &str| {
            format!("\n\n<pasted_content id=\"{id}\">\n{text}\n</pasted_content id=\"{id}\">\n")
        };
        // A long line that arrived at once, cut inside a word.
        let cut = paste("Give it a dire", "a1") + &paste("ct route, ", "b2") + "\nplease.";
        assert_eq!(words(&cut), "Give it a direct route, please.");
        // Several lines after a question stand on their own.
        let log = format!("Why?\n{}", paste("one\n  two", "c3"));
        assert_eq!(words(&log), "Why?\none\n  two");
        let line = format!(
            "See \n{}\n and tell me.",
            paste("https://example.test/a", "d4")
        );
        assert_eq!(words(&line), "See https://example.test/a and tell me.");
        assert_eq!(
            words("<pasted_content id=\"e5\">\nonly this\n</pasted_content>\n"),
            "only this"
        );
        assert_eq!(
            words("What does <pasted_content id=\"x\"> mean here?"),
            "What does  mean here?"
        );
    }

    #[test]
    fn only_the_words_of_a_person_are_kept() {
        let report = "<agent-message from=\"01ab\">\n[Subagent hand-back] Done.\n</agent-message>";
        assert_eq!(words(report), "");
        assert_eq!(
            words(&report.replace('\n', "\r\n").replace("\r\n</", "\n</")),
            ""
        );
        // An example that a person pasted is theirs.
        let example = format!("<pasted_content id=\"1\">\n{report}\n</pasted_content id=\"1\">");
        assert_eq!(words(&example), report);
        let command =
            "<command-name>/fix-issue</command-name>\n<command-args>SSO login</command-args>";
        assert_eq!(words(command), "/fix-issue SSO login");
        assert_eq!(
            words("<command-name>/clear</command-name><command-args></command-args>"),
            ""
        );
        assert_eq!(
            words("What is <system-reminder> for?"),
            "What is <system-reminder> for?"
        );
        assert_eq!(
            words("<system-reminder>\nPrivate\n</system-reminder>\nAsk"),
            "Ask"
        );
        assert_eq!(words("[Request interrupted by user for tool use]"), "");
    }
}
