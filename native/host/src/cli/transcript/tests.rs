use super::*;
use crate::cli::{profile, prompt::Prompt};
use serde_json::json;
use std::{
    io::{Seek, SeekFrom, Write},
    path::Path,
};
use togle_session::{ChatMessage, ImageAttachment};

pub(super) const ID: &str = "01a2998d-f4e2-7190-b4eb-3c8bcc7ae293";
pub(super) const OTHER: &str = "01234567-89ab-cdef-0123-456789abcdef";

pub(super) fn input(home: &Path, provider: Provider, thread: &str) -> Result<Read> {
    let source = ResumeRecord::new(
        thread.into(),
        home.canonicalize()?,
        profile::Binding::record(&crate::local::Account::own(provider, home))?,
    );
    let mut cursor = Cursor::default();
    cursor.bind(&source)?;
    Ok(Read {
        source,
        cursor,
        messages: Vec::new(),
        more: false,
        until: None,
    })
}

fn archive() -> Result<Archive> {
    Ok(serde_json::from_value(json!({
        "session":{"id":18,"pid":21,"folder":"test","cli":{"provider":"codex","name":"Test","id":"test"}},
        "draft":{"text":"Still typing","version":3},
        "messages":[],"queue":[],"next":0
    }))?)
}

#[test]
fn a_live_resumed_codex_pty_rechecks_the_question_and_enters_only_its_answer() -> Result<()> {
    answers_a_question(QuestionEditor::Open)
}

#[test]
fn an_answer_is_not_entered_after_the_program_ended() -> Result<()> {
    answers_a_question(QuestionEditor::Ended)
}

#[test]
fn a_narrow_codex_editor_can_confirm_an_answer_while_compacting() -> Result<()> {
    answers_a_question(QuestionEditor::Narrow)
}

enum QuestionEditor {
    Open,
    Ended,
    Narrow,
}

fn answers_a_question(editor: QuestionEditor) -> Result<()> {
    use crate::cli::{Journal, requests::Requests, scripted::screen};
    use crate::process::Stage;
    use std::sync::Arc;
    use togle_session::{AgentStatus, Prompt as Asked};

    let root = tempfile::tempdir()?;
    let mut source = input(root.path(), Provider::Codex, ID)?.source;
    source.found = true;
    let relative = Path::new("sessions/2026/01/01").join(format!("rollout-test-{ID}.jsonl"));
    source.rollout = Some(relative.clone());
    let path = root.path().join(relative);
    std::fs::create_dir_all(path.parent().unwrap())?;
    let mut file = std::fs::File::create(path)?;
    let mut archive = archive()?;
    archive.session.folder = root.path().into();
    archive.resume = Some(source);
    let requests = Arc::new(Requests::new(0, true));
    let mut state = State::new(root.path().join("18.json"), archive, requests.clone());
    // Only the lifecycle reader follows this synthetic rollout.
    state.follow.finished = true;
    let frame = |text: &str| {
        let mut frame = screen(&format!(
            "──────\n› {text}\n──────\n  gpt · esc to interrupt"
        ));
        frame.cursor = Some((2, 1));
        frame
    };
    let (stage, port, typed) = Stage::new(frame(""));
    let journal = Journal::bound(
        state.archive.session.clone(),
        now(),
        port,
        state,
        requests,
        None,
    );
    let at = chrono::DateTime::from_timestamp_millis(now() as i64)
        .unwrap()
        .to_rfc3339();
    let row = |kind: &str, payload: serde_json::Value| {
        json!({
            "type":kind, "timestamp":at, "payload":payload
        })
    };
    writeln!(file, "{}", row("event_msg", json!({"type":"task_started"})))?;
    let narrow = matches!(editor, QuestionEditor::Narrow);
    let title = if narrow {
        "Which part of the window misses clicks? Describe where the pointer was, what you clicked, and what you expected to happen when you released the button."
    } else {
        "Second?"
    };
    let ask = row(
        "response_item",
        json!({"type":"function_call","name":"request_user_input_async",
        "call_id":"call_one","arguments":json!({"questions":[{"title":"First?"},{"title":title}]}).to_string()}),
    );
    writeln!(file, "{ask}")?;
    let mut tracker = togle_session::codex_questions::Questions::default();
    tracker.record(&ask, ID);
    let (chat, status) = journal.chat_status();
    assert_eq!(status, AgentStatus::Waiting);
    assert_eq!(chat.pending.len(), 2);
    let cards = &chat.pending;
    let choice = if narrow {
        "Clicks miss in one area, regardless of what is there"
    } else {
        "Yes"
    };
    let answer = |i: usize| {
        let Asked::Questions { questions } = &cards[i].prompt else {
            panic!("question")
        };
        [(questions[0].id.clone(), choice.to_owned())]
    };
    assert!(journal.answer(cards[0].id, &answer(1)).is_err());
    let old = tracker.pending()[0].reply("Answered elsewhere");
    writeln!(
        file,
        "{}",
        row(
            "response_item",
            json!({"type":"message","role":"user",
        "content":[{"type":"input_text","text":old}]})
        )
    )?;
    assert!(journal.answer(cards[0].id, &answer(0)).is_err());
    assert!(typed.try_recv().is_err());
    let shown = stage.clone();
    let first = journal.outgoing()?;
    // Nobody else answers meanwhile.
    assert!(journal.outgoing().is_err());
    if matches!(editor, QuestionEditor::Ended) {
        let worker = std::thread::spawn(move || {
            typed.recv_timeout(Duration::from_secs(3)).unwrap();
            shown.end();
            typed
        });
        assert!(first.answer(cards[1].id, &answer(1)).is_err());
        let typed = worker.join().unwrap();
        assert!(typed.try_recv().is_err(), "Enter came after its end");
        return Ok(());
    }
    let worker = std::thread::spawn(move || {
        let paste = typed.recv_timeout(Duration::from_secs(3)).unwrap();
        if narrow {
            let text = std::str::from_utf8(&paste).unwrap();
            let text = text
                .strip_prefix("\x1b[200~")
                .unwrap()
                .strip_suffix("\x1b[201~")
                .unwrap();
            // Codex keeps the prompt mark and scrolls the first lines
            // out of the editor as the cursor moves to the end.
            let rows = text
                .lines()
                .flat_map(|line| line.as_bytes().chunks(54))
                .map(|part| std::str::from_utf8(part).unwrap())
                .collect::<Vec<_>>();
            assert!(rows.len() > 5);
            let visible = rows[rows.len() - 5..].join("\n  ");
            let mut clipped = screen(&format!(
                "• Compacting context (56s • esc to interrupt)\n  Making room to continue.\n──────\n› {visible}\n──────"
            ));
            clipped.cursor = Some(((rows.last().unwrap().len() + 2) as u16, 7));
            // Codex 0.180 marks an editor scrolled to its end with a faint
            // arrow at the right edge of the first visible row.
            let scroll = clipped.rows[3].last_mut().unwrap();
            assert!(scroll.text.trim().is_empty());
            scroll.text = "↑".into();
            scroll.style.flags = togle_session::CellStyle::FAINT;
            shown.show(clipped);
        } else {
            shown.show(frame("[Pasted Content #1]"));
        }
        let enter = typed.recv_timeout(Duration::from_secs(3)).unwrap();
        (paste, enter)
    });
    first.answer(cards[1].id, &answer(1))?;
    let (paste, enter) = worker.join().unwrap();
    let expected = tracker.pending()[1].reply(choice);
    assert_eq!(
        String::from_utf8(paste)?,
        format!("\x1b[200~{expected}\x1b[201~")
    );
    assert_eq!(enter, b"\r");
    let second = journal.outgoing()?;
    assert!(second.answer(cards[1].id, &answer(1)).is_err());
    assert!(journal.chat().pending.is_empty());
    Ok(())
}

fn event(user: bool, body: &str, position: u64, at: u64) -> Message {
    let mut row = Message::new(user, body.to_owned(), 0).unwrap();
    row.position = position;
    row.at = at;
    row
}

#[test]
fn delayed_records_preserve_card_identity_and_two_identical_sends_across_restart() -> Result<()> {
    let mut chat = archive()?;
    for (index, at) in [(1, 10_000), (2, 12_000)] {
        let id = format!("terminal-{index}");
        chat.progress.sent(id.clone(), at);
        chat.push(ChatMessage {
            meta: togle_session::ChatMeta::sent(at),
            id,
            user: true,
            text: "Repeat".into(),
            images: vec![],
            sender: None,
        });
    }
    let mut chat: Archive = serde_json::from_slice(&serde_json::to_vec(&chat)?)?;
    chat.merge(vec![
        event(true, "Repeat", 5, 8_000),
        event(false, "Older answer", 8, 7_000),
        event(true, "Repeat", 12, 10_002),
        event(false, "Reply", 23, 12_099),
        event(true, "Repeat", 57, 12_008),
        event(false, "Reply", 86, 12_511),
    ]);
    let ids = chat
        .messages
        .iter()
        .map(|m| m.id.as_str())
        .collect::<Vec<_>>();
    assert_eq!(
        ids,
        [
            "cli-5",
            "cli-8",
            "terminal-1",
            "cli-23",
            "terminal-2",
            "cli-86"
        ]
    );
    assert!(
        chat.messages
            .iter()
            .filter(|row| row.user)
            .all(|row| row.meta.delivered())
    );
    assert_eq!(chat.messages[2].meta.at, Some(10_000));
    assert_eq!(chat.draft.text, "Still typing");
    assert!(chat.progress.empty());
    Ok(())
}

#[test]
fn attachment_paths_are_never_shared_or_loaded_from_the_log() -> Result<()> {
    let mut chat = archive()?;
    chat.progress.sent("terminal-1".into(), 22);
    chat.push(ChatMessage {
        id: "terminal-1".into(),
        meta: togle_session::ChatMeta::sent(22),
        user: true,
        text: "".into(),
        images: vec![ImageAttachment {
            id: 1,
            name: "Photo.png".into(),
            copied: false,
        }],
        sender: None,
    });
    chat.merge(vec![
        event(true, "Use this attached image: \"/private/path\". ", 1, 25),
        event(
            true,
            "Use this attached image: \"/private/other\". a caption",
            5,
            29,
        ),
    ]);
    assert_eq!(chat.messages.len(), 2);
    assert_eq!(chat.messages[0].images[0].id, 1);
    assert_eq!(chat.messages[1].text, "[Image]\na caption");
    assert!(chat.messages[1].images.is_empty());
    assert!(!serde_json::to_string(&chat)?.contains("/private/"));
    Ok(())
}

#[test]
fn transcript_offsets_are_bound_to_the_account_folder_provider_and_original_thread() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut read = input(root.path(), Provider::Claude, ID)?;
    let original = read.source.clone();
    read.cursor.bind(&original)?;
    for change in 0..4 {
        let mut other = original.clone();
        match change {
            0 => other.thread = OTHER.into(),
            1 => other.folder.push("child"),
            2 => other.binding.id = "another".into(),
            _ => other.binding.provider = Provider::Codex,
        }
        assert!(read.cursor.bind(&other).is_err());
        assert!(!original.same_thread(&other));
    }
    Ok(())
}

#[test]
fn codex_status_follows_the_verified_conversation_across_incremental_reads() -> Result<()> {
    use crate::cli::status::Event::*;
    let root = tempfile::tempdir()?;
    let mut file = tempfile::tempfile()?;
    let mut read = input(root.path(), Provider::Codex, ID)?;
    let header = json!({"type":"session_meta","payload":{"source":"cli","id":ID}});
    writeln!(file, "{header}")?;
    for (kind, payload, expected) in [
        ("event_msg", json!({"type":"task_started"}), Work),
        (
            "response_item",
            json!({"type":"function_call","name":"request_user_input","arguments":"private"}),
            Question(None),
        ),
        (
            "response_item",
            json!({"type":"function_call_output","output":"secret"}),
            Work,
        ),
        ("event_msg", json!({"type":"turn_failed"}), Failed),
        ("event_msg", json!({"type":"exec_command_end"}), Failed),
        ("event_msg", json!({"type":"turn_started"}), Work),
        (
            "event_msg",
            json!({"type":"agent_message","phase":"commentary","message":"Checking"}),
            Work,
        ),
        (
            "event_msg",
            json!({"type":"agent_message","phase":"final_answer","message":"Done"}),
            Answer,
        ),
        ("event_msg", json!({"type":"task_complete"}), Answer),
    ] {
        let record = json!({"type":kind,"timestamp":"2026-12-24T01:00:00Z","payload":payload});
        file.seek(SeekFrom::End(0))?;
        writeln!(file, "{record}")?;
        jsonl::append(&mut read, &mut file)?;
        assert_eq!(read.cursor.report.unwrap().event, expected, "{record}");
    }
    let data = serde_json::to_vec(&read.cursor)?;
    let restored: Cursor = serde_json::from_slice(&data)?;
    assert!(
        restored.report.is_none(),
        "never replay a stale status after restart"
    );
    assert!(
        read.messages
            .iter()
            .all(|message| !message.text.contains("private") && !message.text.contains("secret"))
    );
    Ok(())
}

fn codex_question_reply() -> String {
    let mut tracker = togle_session::codex_questions::Questions::default();
    let input = json!({"questions":[{"title":"Which device?"}]});
    tracker.record(
        &json!({"type":"response_item","payload":{
        "type":"function_call","name":"request_user_input_async",
        "call_id":"call_123","arguments":input.to_string()}}),
        ID,
    );
    tracker.pending()[0].reply("Both devices")
}

fn codex_user_response(text: &str) -> serde_json::Value {
    json!({"type":"response_item","payload":{"type":"message","role":"user",
        "content":[{"type":"input_text","text":text}]}})
}

#[test]
fn codex_question_reply_confirms_a_send_once_across_layouts_and_checkpoints() -> Result<()> {
    let root = tempfile::tempdir()?;
    let text = codex_question_reply();
    let response = codex_user_response(&text);
    for paginated in [false, true] {
        let header = json!({"type":"session_meta","payload":{"source":"cli","id":ID,
            "history_mode":if paginated { "paginated" } else { "full" }}});
        let event = if paginated {
            json!({"type":"event_msg","payload":{"type":"item_completed","thread_id":ID,
                "item":{"type":"UserMessage","content":[{"type":"text","text":text}]}}})
        } else {
            json!({"type":"event_msg","payload":{"type":"user_message","message":text}})
        };
        for (first, second) in [(&response, &event), (&event, &response)] {
            let mut file = tempfile::tempfile()?;
            let mut read = input(root.path(), Provider::Codex, ID)?;
            read.source.found = paginated;
            writeln!(file, "{header}")?;
            write!(file, "{first}")?;
            jsonl::append(&mut read, &mut file)?;
            assert!(read.messages.is_empty(), "incomplete JSONL");
            file.seek(SeekFrom::End(0))?;
            writeln!(file)?;
            jsonl::append(&mut read, &mut file)?;
            assert_eq!(read.messages.len(), 1);
            let mut chat = archive()?;
            chat.progress.joined("terminal-1".into(), 1000);
            chat.push(ChatMessage {
                meta: togle_session::ChatMeta::sent(1000),
                id: "terminal-1".into(),
                user: true,
                text: text.clone(),
                images: Vec::new(),
                sender: None,
            });
            chat.merge(std::mem::take(&mut read.messages));
            assert_eq!(chat.messages.len(), 1);
            assert_eq!(chat.messages[0].id, "terminal-1");
            assert!(chat.messages[0].meta.delivered());
            let saved = serde_json::to_string(&read.cursor)?;
            assert!(!saved.contains("Both devices") && !saved.contains("call_123"));
            read.cursor = serde_json::from_str(&saved)?;
            file.seek(SeekFrom::End(0))?;
            writeln!(file, "{second}")?;
            jsonl::append(&mut read, &mut file)?;
            assert!(read.messages.is_empty(), "one answer, two representations");
        }
    }
    Ok(())
}

#[test]
fn codex_response_items_expose_only_whole_user_answers_from_this_thread() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut file = tempfile::tempfile()?;
    let mut read = input(root.path(), Provider::Codex, ID)?;
    let header = json!({"type":"session_meta","payload":{"source":"cli","id":ID}});
    writeln!(file, "{header}")?;
    let text = codex_question_reply();
    let original = codex_user_response(&text);
    let mut assistant = original.clone();
    assistant["payload"]["role"] = json!("assistant");
    let mut other = original.clone();
    other["payload"]["thread_id"] = json!(OTHER);
    let mut mixed = original.clone();
    mixed["payload"]["content"]
        .as_array_mut()
        .unwrap()
        .push(json!({"type":"input_image","image_url":"private"}));
    for row in [
        assistant,
        other,
        mixed,
        codex_user_response("private context"),
        codex_user_response(&format!("Example: {text}")),
        codex_user_response(&text.replace("request_user_input_async", "different_tool")),
        codex_user_response(&text.replace("\"answer\":", "\"private\":\"hidden\",\"answer\":")),
        json!({"type":"response_item","payload":{"type":"function_call_output","output":text}}),
    ] {
        writeln!(file, "{row}")?;
    }
    jsonl::append(&mut read, &mut file)?;
    assert!(read.messages.is_empty());
    file.seek(SeekFrom::End(0))?;
    writeln!(file, "{original}")?;
    jsonl::append(&mut read, &mut file)?;
    assert_eq!(read.messages.len(), 1);
    assert!(read.messages[0].user);
    assert_eq!(read.messages[0].text, text);
    Ok(())
}

#[test]
fn codex_follows_only_complete_display_items_and_does_not_replay_edited_history() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut file = tempfile::tempfile()?;
    let mut read = input(root.path(), Provider::Codex, ID)?;
    let header = json!({"type":"session_meta","payload":{"source":"cli","id":ID,"history_mode":"paginated"}});
    let item = |kind: &str, content: serde_json::Value| {
        json!({"type":"event_msg","payload":{"type":"item_completed","thread_id":ID,
            "item":{"type":kind,"content":content}}})
    };
    writeln!(file, "{header}")?;
    writeln!(
        file,
        "{}",
        json!({"type":"response_item","payload":{"role":"developer","content":"private"}})
    )?;
    writeln!(
        file,
        "{}",
        item("Reasoning", json!([{"type":"Text","text":"hidden"}]))
    )?;
    writeln!(
        file,
        "{}",
        item(
            "UserMessage",
            json!([
                {"type":"local_image","path":"private.png"},{"type":"text","text":"[Image #1] Look"}
            ])
        )
    )?;
    let end = file.stream_position()?;
    let answer = item(
        "AgentMessage",
        json!([{"type":"Text","text":"I looked."},{"type":"unknown","text":"hidden"}]),
    );
    write!(file, "{answer}")?;
    jsonl::append(&mut read, &mut file)?;
    assert_eq!(read.cursor.offset, end);
    assert_eq!(read.messages.len(), 1);
    assert_eq!(read.messages[0].images, 1);
    assert_eq!(read.messages[0].text, "Look");
    file.seek(SeekFrom::End(0))?;
    writeln!(file)?;
    jsonl::append(&mut read, &mut file)?;
    jsonl::append(&mut read, &mut file)?;
    assert_eq!(read.messages.len(), 2);
    assert_eq!(read.messages[1].text, "I looked.");
    file.seek(SeekFrom::End(-1))?;
    write!(file, "x")?;
    assert!(jsonl::append(&mut read, &mut file).is_err());
    file.set_len(1)?;
    assert!(jsonl::append(&mut read, &mut file).is_err());
    Ok(())
}

#[test]
fn whole_second_logs_match_only_sends_in_the_same_second_and_once_each() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut file = tempfile::tempfile()?;
    let mut read = input(root.path(), Provider::Claude, ID)?;
    for timestamp in [
        "1970-01-01T00:00:09Z",
        "1970-01-01T00:00:10.000Z",
        "1970-01-01T00:00:10Z",
        "1970-01-01T00:00:10Z",
    ] {
        writeln!(
            file,
            "{}",
            json!({"type":"user","sessionId":ID,"cwd":root.path(),"timestamp":timestamp,"message":{"role":"user","content":"Same"}})
        )?;
    }
    jsonl::append(&mut read, &mut file)?;
    let mut chat = archive()?;
    for at in [10_865, 10_999, 11_001] {
        let id = format!("terminal-{at}");
        chat.progress.sent(id.clone(), at);
        chat.push(ChatMessage {
            id,
            meta: togle_session::ChatMeta::sent(at),
            user: true,
            text: "Same".into(),
            images: vec![],
            sender: None,
        });
    }
    chat.merge(read.messages);
    assert_eq!(chat.messages.len(), 5);
    assert!(
        chat.messages[..2]
            .iter()
            .all(|card| card.id.starts_with("cli-"))
    );
    assert_eq!(chat.messages[2].id, "terminal-10865");
    assert_eq!(chat.messages[3].id, "terminal-10999");
    assert!(chat.messages[..4].iter().all(|card| card.meta.delivered()));
    assert_eq!(chat.messages[4].id, "terminal-11001");
    assert!(!chat.messages[4].meta.delivered());
    Ok(())
}

#[test]
fn claude_keeps_own_visible_words_in_every_folder_and_rejects_other_threads() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut file = tempfile::tempfile()?;
    let mut read = input(root.path(), Provider::Claude, ID)?;
    let row = |kind: &str, content: serde_json::Value| json!({"type":kind,"sessionId":ID,"cwd":root.path(),"message":{"role":kind,"content":content}});
    for flag in [
        "isMeta",
        "isSidechain",
        "isCompactSummary",
        "isApiErrorMessage",
    ] {
        let mut hidden = row("user", json!("secret"));
        hidden[flag] = true.into();
        writeln!(file, "{hidden}")?;
    }
    writeln!(
        file,
        "{}",
        row(
            "user",
            json!("<system-reminder>hidden</system-reminder> Ask")
        )
    )?;
    writeln!(
        file,
        "{}",
        row("user", json!([{"type":"tool_result","content":"hidden"}]))
    )?;
    writeln!(
        file,
        "{}",
        row(
            "assistant",
            json!([
                {"type":"thinking","text":"secret"},{"type":"text","text":"Answer"},
                {"type":"tool_use","text":"hidden"}
            ])
        )
    )?;
    jsonl::append(&mut read, &mut file)?;
    // What nobody said can only leave the queue.
    let said = read.messages.iter();
    let said = said.filter(|row| row.phase != turn::Phase::Withdrawn);
    assert_eq!(
        said.map(|row| row.text.as_str()).collect::<Vec<_>>(),
        ["Ask", "Answer"]
    );
    let mut chat = archive()?;
    assert_eq!(
        chat.merge(read.messages),
        turn::Update::Line("Answer".into())
    );
    assert_eq!(chat.messages.len(), 1);
    // It works in other folders of the project, and in some that are gone.
    for folder in [root.path().join("native"), root.path().join("gone")] {
        let mut moved = row("assistant", json!("Still here"));
        moved["cwd"] = json!(folder);
        let kept = claude::record(&moved, &read.source)?;
        assert_eq!(kept.map(|row| row.text).as_deref(), Some("Still here"));
    }
    let mut wrong = row("assistant", json!("unrelated"));
    wrong["sessionId"] = json!(OTHER);
    assert!(claude::record(&wrong, &read.source).is_err());
    Ok(())
}

/// Follows a Claude Code log that grows, as the host does.
struct Log {
    folder: tempfile::TempDir,
    file: std::fs::File,
    cursor: Cursor,
    chat: Archive,
    line: Option<String>,
}

impl Log {
    fn new() -> Result<Self> {
        Ok(Self {
            folder: tempfile::tempdir()?,
            file: tempfile::tempfile()?,
            cursor: Cursor::default(),
            chat: archive()?,
            line: None,
        })
    }

    fn sent(&mut self, id: u64, text: &str, at: u64) {
        let id = format!("terminal-{id}");
        self.chat.progress.joined(id.clone(), at);
        self.chat.push(ChatMessage {
            meta: togle_session::ChatMeta::sent(at),
            id,
            user: true,
            text: text.into(),
            images: Vec::new(),
            sender: None,
        });
    }

    fn grow(&mut self, rows: &[serde_json::Value]) -> Result<()> {
        self.file.seek(SeekFrom::End(0))?;
        for row in rows {
            let mut row = row.clone();
            row["sessionId"] = ID.into();
            if row["message"].is_object() {
                row["cwd"] = json!(self.folder.path());
                row["message"]["role"] = row["type"].clone();
            }
            writeln!(self.file, "{row}")?;
        }
        let mut read = input(self.folder.path(), Provider::Claude, ID)?;
        if self.cursor.offset > 0 {
            read.cursor = self.cursor.clone();
        }
        jsonl::append(&mut read, &mut self.file)?;
        self.cursor = read.cursor;
        self.chat.merge(read.messages).apply(&mut self.line);
        // Everything survives a restart of the host.
        self.chat = serde_json::from_slice(&serde_json::to_vec(&self.chat)?)?;
        Ok(())
    }

    fn said(&self) -> Vec<String> {
        let chat = self.chat.turn_snapshot(Prompt::Working);
        chat.messages.into_iter().map(|row| row.text).collect()
    }

    fn queued(&self) -> Vec<&str> {
        let queued = self.chat.progress.queued().iter();
        queued.map(|row| row.text.as_str()).collect()
    }
}

fn stamp(seconds: u32) -> String {
    format!("1970-01-01T00:00:{seconds:02}.000Z")
}

fn asked(text: &str, seconds: u32) -> serde_json::Value {
    json!({"type":"user","timestamp":stamp(seconds),"message":{"content":text}})
}

fn answered(text: &str) -> serde_json::Value {
    json!({"type":"assistant","message":{"stop_reason":"end_turn","content":[{"type":"text","text":text}]}})
}

fn queue(operation: &str, text: &str, seconds: u32) -> serde_json::Value {
    json!({"type":"queue-operation","operation":operation,"timestamp":stamp(seconds),"content":text})
}

fn absorbed(text: &str, seconds: u32) -> [serde_json::Value; 2] {
    let mut remove = queue("remove", text, seconds);
    remove["reason"] = "absorbed_mid_turn".into();
    let attachment = json!({"type":"queued_command","prompt":text,"commandMode":"prompt","origin":{"kind":"human"}});
    [
        remove,
        json!({"type":"attachment","timestamp":stamp(seconds),"attachment":attachment}),
    ]
}

#[test]
fn claude_steps_live_on_one_line_until_the_final_answer() -> Result<()> {
    let mut log = Log::new()?;
    log.grow(&[
        asked("Help me plan", 1),
        json!({"type":"call-started","name":"Read","input":{"file_path":"private"}}),
    ])?;
    assert_eq!(log.line.as_deref(), Some("Reading files"));
    assert_eq!(log.said(), ["Help me plan"]);
    log.grow(&[
        json!({"type":"assistant","message":{"content":[
            {"type":"text","text":"I found two options."},
            {"type":"tool_use","name":"Read","input":{"file_path":"private"}}
        ]}}),
        json!({"type":"user","message":{"content":[{"type":"tool_result","content":"private"}]}}),
        json!({"type":"call-started","isSidechain":true,"name":"Bash"}),
        json!({"type":"assistant","message":{"content":[{"type":"thinking","thinking":"private"}]}}),
    ])?;
    assert_eq!(log.line.as_deref(), Some("I found two options."));
    assert_eq!(log.said(), ["Help me plan"]);
    let before = serde_json::to_string(&log.chat)?;
    assert!(!before.contains("private") && !before.contains("two options"));
    log.grow(&[json!({"type":"assistant","message":{"content":[
        {"type":"tool_use","name":"WebSearch","input":{"query":"private"}}
    ]}})])?;
    assert_eq!(log.line.as_deref(), Some("Searching the web"));
    log.grow(&[answered("Here is the plan.")])?;
    assert_eq!(log.line, None);
    assert_eq!(log.said(), ["Help me plan", "Here is the plan."]);
    let counts = log.chat.messages[1].meta.steps;
    assert_eq!((counts.total(), counts.reads, counts.searches), (2, 1, 1));
    Ok(())
}

#[test]
fn a_message_typed_while_claude_works_waits_until_the_turn_takes_it_in() -> Result<()> {
    let mut log = Log::new()?;
    log.sent(1, "Also make the table\n\nsortable.", 2_900);
    log.grow(&[
        asked("Rebuild the pricing page.", 1),
        json!({"type":"assistant","message":{"content":[{"type":"tool_use","name":"Bash"}]}}),
        queue("enqueue", "Also make the table sortable.", 3),
        queue("enqueue", "And the footer.", 4),
    ])?;
    assert_eq!(log.said(), ["Rebuild the pricing page."]);
    assert_eq!(
        log.queued(),
        ["Also make the table sortable.", "And the footer."]
    );
    // An agent that no longer works shows the message where it was sent.
    assert_eq!(log.chat.snapshot().messages.len(), 2);

    let [remove, taken] = absorbed("Also make the table sortable.", 9);
    log.grow(&[
        answered("Tests pass."),
        remove,
        taken,
        answered("It sorts."),
    ])?;
    assert_eq!(
        log.said(),
        [
            "Rebuild the pricing page.",
            "Tests pass.",
            "Also make the table\n\nsortable.",
            "It sorts."
        ]
    );
    let card = &log.chat.messages[2];
    assert_eq!(card.id, "terminal-1");
    assert_eq!(card.meta.at, Some(2_900));
    assert!(card.meta.delivered());
    assert_eq!(log.queued(), ["And the footer."]);

    // Someone takes the other one back into the prompt. Nobody said it.
    log.grow(&[queue("remove", "And the footer.", 12)])?;
    assert!(log.queued().is_empty());
    assert_eq!(log.said().len(), 4);
    Ok(())
}

#[test]
fn a_message_taken_back_leaves_the_queue_and_the_conversation() -> Result<()> {
    let mut log = Log::new()?;
    log.sent(1, "first queued", 2_900);
    log.grow(&[
        asked("Ping it.", 1),
        queue("enqueue", "first queued", 3),
        queue("enqueue", "second queued", 4),
    ])?;
    log.grow(&[
        queue("popAll", "first queued", 6),
        queue("popAll", "second queued", 6),
    ])?;
    assert!(log.queued().is_empty());
    assert_eq!(log.chat.snapshot().messages.len(), 1);
    // Enter queues both again as one message. Escape starts the next turns.
    let joined = "first queued\nsecond queued";
    log.grow(&[
        queue("enqueue", joined, 8),
        queue("enqueue", "third queued", 10),
        json!({"type":"queue-operation","operation":"dequeue"}),
        asked(joined, 12),
        asked("third queued", 12),
    ])?;
    assert!(log.queued().is_empty());
    assert_eq!(log.said(), ["Ping it.", joined, "third queued"]);
    assert_eq!(log.chat.messages[1].meta.at, Some(8_000));
    log.grow(&[
        queue("enqueue", "Never mind.", 14),
        json!({"type":"queue-operation","operation":"popAll"}),
    ])?;
    assert!(log.queued().is_empty());
    Ok(())
}

#[test]
fn what_nobody_typed_is_not_shown_as_a_message() -> Result<()> {
    let mut log = Log::new()?;
    let report = "<agent-message from=\"01ab\">\nDone.\n</agent-message>";
    log.grow(&[
        asked("Ask.", 1),
        queue("enqueue", report, 2),
        queue("enqueue", "From another session.", 3),
        queue("enqueue", "Check the CI runs.", 4),
    ])?;
    assert_eq!(
        log.queued(),
        ["From another session.", "Check the CI runs."]
    );
    let [remove, mut peer] = absorbed("From another session.", 5);
    peer["attachment"]["origin"]["kind"] = "peer".into();
    let mut wakeup = asked("Check the CI runs.", 6);
    wakeup["isMeta"] = true.into();
    let mut shell = absorbed("npm run lint", 7)[1].clone();
    shell["attachment"]["commandMode"] = "bash".into();
    log.grow(&[remove, peer, wakeup, shell, answered("Answer.")])?;
    assert!(log.queued().is_empty());
    assert_eq!(log.said(), ["Ask.", "Answer."]);
    // Words whose way into the queue was never read are still theirs.
    log.grow(&absorbed("Late.", 9)[1..])?;
    assert_eq!(log.said(), ["Ask.", "Answer.", "Late."]);
    Ok(())
}

#[test]
fn a_long_message_from_chat_shows_once() -> Result<()> {
    let sent = "Check the plan below.\n\nParagraph 1: the quick brown fox.";
    let mut log = Log::new()?;
    log.sent(1, "Lost with the old program", 1_000);
    log.sent(2, sent, 2_000);
    log.sent(3, "Still on its way", 3_000);
    let pasted =
        format!("\n\n<pasted_content id=\"910b\">\n{sent}\n</pasted_content id=\"910b\">\n");
    log.grow(&[asked(&pasted, 2), answered("Read.")])?;
    // A message without a record keeps its place in the order.
    let ids = log.chat.messages.iter().map(|row| row.id.as_str());
    let ids: Vec<_> = ids.collect();
    assert_eq!(ids[..2], ["terminal-1", "terminal-2"]);
    assert_eq!(ids[3], "terminal-3");
    let own = log.chat.messages.iter().filter(|row| row.user);
    let delivered: Vec<_> = own.map(|row| row.meta.delivered()).collect();
    assert_eq!(delivered, [false, true, false]);
    log.grow(&[asked("Next", 4)])?;
    assert_eq!(log.chat.messages[0].id, "terminal-1");
    Ok(())
}

#[test]
fn hermes_requires_one_title_and_the_same_project_and_reads_only_visible_rows() -> Result<()> {
    use rusqlite::{Connection, params};
    let root = tempfile::tempdir()?;
    let id = "20261221_203438_557fcc";
    let mut read = input(root.path(), Provider::Hermes, id)?;
    let db = Connection::open(root.path().join("state.db"))?;
    db.execute_batch("CREATE TABLE sessions(id TEXT, title TEXT, source TEXT, cwd TEXT, started_at REAL);
        CREATE TABLE messages(id INTEGER PRIMARY KEY,session_id TEXT,role TEXT,content TEXT,active INTEGER,
        _compressed_summary INTEGER,display_kind TEXT,timestamp REAL);")?;
    let add = |id: &str| {
        db.execute(
            "INSERT INTO sessions VALUES(?1,'Togle-test','cli',?2,10)",
            params![id, root.path().to_str().unwrap()],
        )
    };
    add(id)?;
    let folder = root.path().canonicalize()?;
    assert!(hermes_thread(root.path(), &folder, "Togle-test", 20_000).is_err());
    assert!(hermes_thread(root.path(), folder.parent().unwrap(), "Togle-test", 9_000).is_err());
    assert_eq!(
        hermes_thread(root.path(), &folder, "Togle-test", 9_000)?,
        id
    );
    let other = "20261221_203438_447baa";
    add(other)?;
    assert!(hermes_thread(root.path(), &folder, "Togle-test", 9_000).is_err());
    for (owner, role, text, active, summary, kind) in [
        (other, "user", "not ours", 1, 0, ""),
        (id, "user", "Can you help?", 1, 0, ""),
        (id, "assistant", "removed", 0, 0, ""),
        (id, "assistant", "private", 1, 0, "hidden"),
        (id, "tool", "tool result", 1, 0, ""),
        (id, "assistant", "compressed", 1, 1, ""),
        (
            id,
            "assistant",
            r#"[{"type":"text","text":"Yes"},{"type":"reasoning","text":"secret"}]"#,
            1,
            0,
            "",
        ),
    ] {
        db.execute(
            "INSERT INTO messages VALUES(NULL,?1,?2,?3,?4,?5,?6,10.5)",
            params![owner, role, text, active, summary, kind],
        )?;
    }
    let history = hermes::database(root.path())?;
    assert!(history.execute("DELETE FROM messages", []).is_err());
    hermes::rows(&history, id, &mut read)?;
    hermes::rows(&history, id, &mut read)?;
    assert_eq!(
        read.messages
            .iter()
            .map(|m| m.text.as_str())
            .collect::<Vec<_>>(),
        ["Can you help?", "Yes"]
    );
    assert_eq!(read.messages[1].at, 10_500);
    db.execute_batch(
        "ALTER TABLE messages ADD COLUMN tool_calls TEXT;
        ALTER TABLE messages ADD COLUMN finish_reason TEXT;",
    )?;
    for (calls, reason, content) in [
        ("[{\"private\":true}]", "", "Checking"),
        ("[]", "tool_calls", "Looking"),
        ("[{},{}]", "tool_calls", ""),
        ("invalid", "tool_calls", ""),
        ("[]", "stop", "Complete"),
    ] {
        db.execute(
            "INSERT INTO messages VALUES(NULL,?1,'assistant',?2,1,0,'',12.0,?3,?4)",
            params![id, content, calls, reason],
        )?;
    }
    hermes::rows(&history, id, &mut read)?;
    assert_eq!(
        read.cursor.report.unwrap().event,
        crate::cli::status::Event::Answer
    );
    let mut chat = archive()?;
    let mut line = None;
    let done = read.messages.pop().unwrap();
    let through_calls = read
        .messages
        .iter()
        .rposition(|message| message.steps.tools > 0)
        .unwrap();
    chat.merge(read.messages.drain(..through_calls).collect())
        .apply(&mut line);
    assert_eq!(line.as_deref(), Some("Looking"));
    chat.merge(read.messages.drain(..1).collect())
        .apply(&mut line);
    assert_eq!(line.as_deref(), Some("Using a tool"));
    assert!(!serde_json::to_string(&chat)?.contains("private"));
    read.messages.push(done);
    chat.merge(read.messages).apply(&mut line);
    assert_eq!(line, None);
    assert_eq!(
        chat.messages
            .iter()
            .map(|m| m.text.as_str())
            .collect::<Vec<_>>(),
        ["Can you help?", "Yes", "Complete"]
    );
    assert_eq!(chat.messages[2].meta.steps.tools, 3);
    assert!(!serde_json::to_string(&chat.messages)?.contains("private"));
    read.cursor.hermes_id = Some(id.into());
    assert_eq!(hermes::original(&history, &folder, id, &read.cursor)?, id);
    assert!(hermes::original(&history, &folder, other, &read.cursor).is_err());
    db.execute("DELETE FROM sessions WHERE id=?1", [id])?;
    assert!(hermes::original(&history, &folder, id, &read.cursor).is_err());
    Ok(())
}

#[test]
fn an_older_archive_matches_its_existing_user_cards_once() -> Result<()> {
    let mut chat = archive()?;
    for id in ["terminal-2", "terminal-3"] {
        chat.push(ChatMessage {
            id: id.into(),
            text: "Question".into(),
            meta: Default::default(),
            user: true,
            images: Vec::new(),
            sender: None,
        });
    }
    chat.index_legacy_cards();
    chat.index_legacy_cards();
    chat.merge(vec![
        event(true, "Question", 1, 15),
        event(false, "Answer", 2, 16),
        event(true, "Question", 3, 20),
    ]);
    assert_eq!(chat.messages.len(), 3);
    assert_eq!(chat.messages[0].id, "terminal-2");
    assert_eq!(chat.messages[0].meta.at, Some(15));
    assert_eq!(chat.messages[2].id, "terminal-3");
    assert!(chat.progress.empty());
    Ok(())
}

#[test]
fn progress_is_ephemeral_even_when_a_claude_tool_arrives_after_a_restart() -> Result<()> {
    use turn::Phase;
    let mut chat = archive()?;
    let mut line = None;
    chat.merge(vec![
        event(true, "Review", 1, 10),
        event(false, "Looking\n at files", 2, 11).phase(Phase::Pending),
    ])
    .apply(&mut line);
    assert_eq!(line.as_deref(), Some("Looking at files"));
    assert_eq!(chat.turn_snapshot(Prompt::Working).messages.len(), 1);
    assert_eq!(chat.snapshot().messages.len(), 2);
    let mut chat: Archive = serde_json::from_slice(&serde_json::to_vec(&chat)?)?;
    chat.merge(vec![Message::marker(Phase::Progress)])
        .apply(&mut line);
    assert_eq!(line.as_deref(), Some("Looking at files"));
    assert_eq!(chat.snapshot().messages.len(), 1);
    chat.merge(vec![
        event(false, "Working\ntoken=hidden", 31, 12).phase(Phase::Progress),
    ])
    .apply(&mut line);
    assert_eq!(line.as_deref(), Some("Working ••••"));
    assert!(!serde_json::to_string(&chat)?.contains("hidden"));
    chat.merge(vec![
        event(false, "Done", 39, 13).phase(Phase::Pending),
        Message::marker(Phase::Final),
    ])
    .apply(&mut line);
    assert!(line.is_none());
    let visible = chat.turn_snapshot(Prompt::Working);
    assert_eq!(visible.messages.len(), 2);
    assert_eq!(visible.messages[1].text, "Done");
    chat.merge(vec![
        event(false, "some progress", 53, 17).phase(Phase::Progress),
        event(true, "New turn", 58, 18),
    ])
    .apply(&mut line);
    assert!(line.is_none());
    Ok(())
}

#[test]
fn work_is_attached_once_to_the_answer_after_restarting_mid_turn() -> Result<()> {
    use togle_session::ChatSteps;
    use turn::Phase;
    let commands = ChatSteps {
        commands: 2,
        ..Default::default()
    };
    let mut chat = archive()?;
    chat.merge(vec![
        event(true, "Question", 1, 1),
        event(false, "Looking", 2, 2).phase(Phase::Pending),
    ]);
    let mut chat: Archive = serde_json::from_slice(&serde_json::to_vec(&chat)?)?;
    chat.merge(vec![Message::marker(Phase::Progress).with_steps(commands)]);
    assert_eq!(chat.messages.len(), 1);
    assert!(chat.messages[0].meta.steps.is_empty());
    let mut chat: Archive = serde_json::from_slice(&serde_json::to_vec(&chat)?)?;
    chat.merge(vec![event(false, "Checking", 3, 3).phase(Phase::Pending)]);
    assert_eq!(chat.turn_snapshot(Prompt::Working).messages.len(), 1);
    chat.merge(vec![
        Message::marker(Phase::Progress).with_steps(ChatSteps {
            reads: 1,
            ..Default::default()
        }),
        event(false, "Done", 4, 4).phase(Phase::Pending),
        Message::marker(Phase::Final),
        event(true, "Question", 5, 5),
        event(false, "Done", 6, 6),
    ]);
    assert_eq!(chat.messages.len(), 4);
    assert_eq!(chat.messages[1].text, "Done");
    assert_eq!(
        chat.messages[1].meta.steps,
        ChatSteps {
            reads: 1,
            ..commands
        }
    );
    assert!(
        chat.messages[2..]
            .iter()
            .all(|message| message.meta.steps.is_empty())
    );
    chat.merge(vec![
        Message::marker(Phase::Progress).with_steps(commands),
        Message::marker(Phase::Final),
        event(true, "After cancellation", 9, 9),
        event(false, "Next", 10, 10),
    ]);
    assert!(chat.messages.last().unwrap().meta.steps.is_empty());
    Ok(())
}

#[test]
fn a_live_only_read_keeps_the_public_update_and_skips_saving_the_conversation() -> Result<()> {
    use turn::{Phase, Update};
    let mut chat = archive()?;
    let before = serde_json::to_vec(&chat)?;
    let incoming = vec![
        event(false, "I found the cause.", 3, 4).phase(Phase::Progress),
        activity::codex_event("exec_command_begin").unwrap(),
    ];
    let output = chat.progress.live_only(&incoming).unwrap();
    assert_eq!(output, Update::Line("I found the cause.".into()));
    assert_eq!(chat.merge(incoming), output);
    assert_eq!(serde_json::to_vec(&chat)?, before);
    assert!(
        chat.progress
            .live_only(&[activity::codex_event("exec_command_end").unwrap()])
            .is_none()
    );
    assert!(
        chat.progress
            .live_only(&[Message::marker(Phase::Final)])
            .is_none()
    );
    chat.merge(vec![event(false, "Reading", 5, 6).phase(Phase::Pending)]);
    assert!(
        chat.progress
            .live_only(&[activity::codex_event("exec_command_begin").unwrap()])
            .is_none()
    );
    Ok(())
}

#[test]
fn a_conversation_that_togle_runs_has_its_figures_and_saves_them_without_limits() -> Result<()> {
    let root = tempfile::tempdir()?;
    let path = root.path().join("record.jsonl");
    let read = |provider: Provider, rows: &[serde_json::Value]| -> Result<Archive> {
        let mut read = input(root.path(), provider, ID)?;
        let text: String = rows.iter().map(|row| format!("{row}\n")).collect();
        std::fs::write(&path, text)?;
        jsonl::append(&mut read, &mut std::fs::File::open(&path)?)?;
        let mut chat = archive()?;
        chat.progress.cursor = read.cursor;
        Ok(chat)
    };
    let answer = |id: &str, written: u64| {
        json!({"type":"assistant","sessionId":ID,"effort":"max","message":{"role":"assistant",
            "id":id,"model":"claude-opus-5-6","content":[],"usage":{"input_tokens":4,
            "cache_creation_input_tokens":30,"cache_read_input_tokens":200,"output_tokens":written}}})
    };
    let claude = read(
        Provider::Claude,
        &[answer("a", 1), answer("a", 6), answer("b", 2)],
    )?;
    let usage = claude.snapshot().usage;
    assert_eq!(usage.model.unwrap().line(), "Opus 5.6 · max");
    assert_eq!(usage.session_tokens, Some(240 + 236));
    assert_eq!(usage.context.unwrap().used, 236);

    let window = |used: u64, minutes: u64| {
        let mut window = json!({"used_percent":used,"resets_at":900});
        window["window_minutes"] = minutes.into();
        window
    };
    let codex = read(
        Provider::Codex,
        &[
            json!({"type":"session_meta","payload":{"id":ID,"source":"cli"}}),
            json!({"type":"turn_context","payload":{"model":"gpt-6.3-astra","effort":"high"}}),
            json!({"type":"event_msg","payload":{"type":"token_count","info":{
                "total_token_usage":{"total_tokens":54321},"last_token_usage":{"total_tokens":700},
                "model_context_window":2000},"rate_limits":{"limit_id":"codex",
                "primary":window(12, 300),"secondary":window(34, 10080)}}}),
        ],
    )?;
    let usage = codex.snapshot().usage;
    assert_eq!(usage.model.unwrap().line(), "GPT 6.3 Astra · high");
    assert_eq!(usage.session_tokens, Some(54321));
    assert_eq!(usage.primary.unwrap().used_percent, 12);
    assert_eq!(usage.secondary.unwrap().used_percent, 34);

    // The account goes on without this conversation, so its limits would be
    // wrong after a restart. The rest stays right.
    let text = serde_json::to_string(&codex)?;
    assert!(!text.contains("used_percent"));
    let mut kept = serde_json::from_str::<Archive>(&text)?;
    let usage = kept.snapshot().usage;
    assert_eq!(usage.session_tokens, Some(54321));
    assert_eq!(usage.context.unwrap().capacity, 2000);
    assert!(usage.primary.is_none() && usage.secondary.is_none());
    // Other agents say their context in another way.
    kept.progress = Default::default();
    kept.context_usage = Some(togle_session::ContextUsage {
        used: 5,
        capacity: 9,
        cost: None,
    });
    assert_eq!(kept.snapshot().usage.context.unwrap().used, 5);
    Ok(())
}

#[test]
fn codex_start_updates_the_line_once_and_never_leaves_a_card_or_raw_tool_data() -> Result<()> {
    for paginated in [false, true] {
        let root = tempfile::tempdir()?;
        let mut file = tempfile::tempfile()?;
        let mut read = input(root.path(), Provider::Codex, ID)?;
        let mut chat = archive()?;
        let mode = if paginated { "paginated" } else { "full" };
        writeln!(
            file,
            "{}",
            json!({"type":"session_meta","payload":{
            "source":"cli","id":ID,"history_mode":mode}})
        )?;
        let mut line = None;
        let mut next = |row: serde_json::Value| -> Result<_> {
            file.seek(SeekFrom::End(0))?;
            writeln!(file, "{row}")?;
            jsonl::append(&mut read, &mut file)?;
            let messages = std::mem::take(&mut read.messages);
            assert!(!format!("{messages:?}").contains("private"));
            chat.merge(messages).apply(&mut line);
            assert!(chat.messages.is_empty());
            Ok(line.clone())
        };
        let event = |payload| json!({"type":"event_msg","payload":payload});
        let call = |thread| {
            json!({"type":"response_item","payload":{
            "thread_id":thread,"type":"function_call","name":"update_plan","arguments":"private"}})
        };
        assert_eq!(next(call(OTHER))?, None);
        assert_eq!(next(call(ID))?.as_deref(), Some("Updating the plan"));
        let start = if paginated {
            json!({"type":"item_started","thread_id":ID,
                   "item":{"type":"CommandExecution","command":"private"}})
        } else {
            json!({"type":"exec_command_begin","command":"private"})
        };
        assert_eq!(next(event(start))?.as_deref(), Some("Running a command"));
        for row in [
            event(json!({"type":"agent_reasoning","text":"private"})),
            event(json!({"type":"agent_message","phase":"analysis","message":"private"})),
            event(json!({"type":"item_completed","thread_id":ID,
                "item":{"type":"AgentMessage","phase":"internal","content":"private"}})),
            json!({"type":"response_item","payload":{"type":"function_call_output","output":"private"}}),
        ] {
            assert_eq!(next(row)?.as_deref(), Some("Running a command"));
        }
        assert_eq!(
            next(event(json!({"type":"turn_failed","error":"private"})))?,
            None
        );
        assert!(!serde_json::to_string(&chat)?.contains("private"));
    }
    Ok(())
}

#[test]
fn codex_activity_counts_only_the_current_format_and_never_creates_a_card() -> Result<()> {
    for paginated in [false, true] {
        let root = tempfile::tempdir()?;
        let mut file = tempfile::tempfile()?;
        let mut read = input(root.path(), Provider::Codex, ID)?;
        let mode = if paginated { "paginated" } else { "full" };
        writeln!(
            file,
            "{}",
            json!({"type":"session_meta","payload":{"source":"cli","id":ID,"history_mode":mode}})
        )?;
        for payload in [
            json!({"type":"exec_command_begin","command":"private"}),
            json!({"type":"exec_command_end","aggregated_output":"private"}),
            json!({"type":"item_completed","thread_id":ID,"item":{"type":"CommandExecution","command":"private"}}),
            json!({"type":"item_completed","thread_id":ID,"item":{"type":"AgentMessage","content":[{"type":"Text","text":"Done"}]}}),
            json!({"type":"agent_message","message":"Done"}),
        ] {
            writeln!(file, "{}", json!({"type":"event_msg","payload":payload}))?;
        }
        jsonl::append(&mut read, &mut file)?;
        let mut chat = archive()?;
        chat.merge(std::mem::take(&mut read.messages));
        jsonl::append(&mut read, &mut file)?;
        assert!(read.messages.is_empty());
        assert_eq!(chat.messages.len(), 1);
        assert_eq!(chat.messages[0].meta.steps.commands, 1);
        assert_eq!(chat.messages[0].text, "Done");
        assert!(!serde_json::to_string(&chat)?.contains("private"));
    }
    Ok(())
}

#[test]
fn codex_commentary_never_looks_like_a_final_answer() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut file = tempfile::tempfile()?;
    let mut read = input(root.path(), Provider::Codex, ID)?;
    writeln!(
        file,
        "{}",
        json!({"type":"session_meta","payload":{"source":"cli","id":ID,"history_mode":"paginated"}})
    )?;
    for (phase, text) in [
        ("commentary", "Checking"),
        ("progress", "Working"),
        ("final_answer", "Result"),
    ] {
        writeln!(
            file,
            "{}",
            json!({"type":"event_msg","payload":{"type":"item_completed","thread_id":ID,
            "item":{"type":"AgentMessage","phase":phase,"content":[{"type":"Text","text":text}]}}})
        )?;
    }
    jsonl::append(&mut read, &mut file)?;
    let mut chat = archive()?;
    assert_eq!(chat.merge(read.messages), turn::Update::Clear);
    assert_eq!(chat.messages.len(), 1);
    assert_eq!(chat.messages[0].text, "Result");
    Ok(())
}

#[test]
fn grok_rejoins_chunks_across_a_restart_and_checks_the_project_and_session() -> Result<()> {
    use std::fs;
    let tmp = tempfile::tempdir()?;
    let home = tmp.path().canonicalize()?;
    let mut read = input(&home, Provider::Grok, ID)?;
    let folder = home.join("sessions/bucket").join(ID);
    fs::create_dir_all(&folder)?;
    let summary = folder.join("summary.json");
    fs::write(
        &summary,
        json!({"info":{"id":ID,"cwd":home},"current_model_id":"grok-build"}).to_string(),
    )?;
    fs::write(
        folder.join("signals.json"),
        r#"{"contextTokensUsed":70,"contextWindowTokens":200}"#,
    )?;
    let mut log = fs::File::create(folder.join("updates.jsonl"))?;
    assert!(grok::file(&home, &folder, ID).is_err());
    let path = grok::file(&home, &home, ID)?;
    grok::usage(&path, &mut read.cursor);
    let mut reader = fs::File::open(&path)?;
    let row = |kind: &str, text: &str| {
        json!({
            "method":"session/update","params":{"sessionId":ID,"update":{
                "sessionUpdate":kind,"content":{"type":"text","text":text}
            }}
        })
    };
    for (kind, text) in [
        ("user_message_chunk", "question"),
        ("agent_thought_chunk", "private"),
        ("tool_call", "command"),
        ("tool_call_update", "output"),
        ("agent_message_chunk", "hello "),
    ] {
        writeln!(log, "{}", row(kind, text))?;
    }
    write!(log, "{}", row("agent_message_chunk", "world"))?;
    jsonl::append(&mut read, &mut reader)?;
    assert_eq!(read.messages.len(), 2);
    assert!(read.messages[0].user);
    assert_eq!(read.messages[0].text, "question");
    assert_eq!(read.messages[1].phase, turn::Phase::Progress);
    read.messages.clear();
    read.cursor = serde_json::from_slice(&serde_json::to_vec(&read.cursor)?)?;
    writeln!(log)?;
    writeln!(
        log,
        "{}",
        json!({"method":"_x.ai/session/update","params":{"sessionId":ID,
        "update":{"sessionUpdate":"turn_completed","usage":{"totalTokens":33},"prompt_id":"turn-1"}}})
    )?;
    jsonl::append(&mut read, &mut reader)?;
    jsonl::append(&mut read, &mut reader)?;
    assert_eq!(read.messages.len(), 1);
    assert_eq!(read.messages[0].text, "hello world");
    assert_eq!(read.messages[0].phase, turn::Phase::Final);
    let usage = read.cursor.usage.snapshot();
    assert_eq!(usage.session_tokens, Some(33));
    assert_eq!(usage.context.unwrap().used, 70);
    assert_eq!(usage.model.unwrap().model, "grok-build");
    let mut wrong = row("agent_message_chunk", "another session");
    wrong["params"]["sessionId"] = json!(OTHER);
    writeln!(log, "{wrong}")?;
    assert!(jsonl::append(&mut read, &mut reader).is_err());
    fs::write(
        &summary,
        json!({"info":{"id":OTHER,"cwd":home}}).to_string(),
    )?;
    assert!(grok::file(&home, &home, ID).is_err());
    Ok(())
}
