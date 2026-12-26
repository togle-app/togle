//! A command, a change of files or a question that the agent of a paired
//! computer waits with. A line above its terminals leads to the review, or to
//! the question in the conversation. The computer names only requests that
//! this one may decide.
use super::PairedSessions;
use eframe::egui::{Context, Id};
use togle_native_host::Client;
use togle_native_terminal::{
    pages::{
        session::Waits,
        team::{
            command::{self, Command, CommandAction},
            editor::Agent,
        },
    },
    ui::{AgentMark, provider_for},
};
use togle_session::{
    PairedChat, PairedChatAction, PairedChatPrompt, PairedChatRequest, SharedSession,
    connector_title,
    whole::{Asked, Unseen},
};

const ANSWERED: &str = "The agent no longer asks this.";

/// The review of one request. Only the first decision counts, on whichever
/// device it is.
#[derive(Default)]
pub(super) struct Review {
    /// The request that someone reads now.
    open: Option<String>,
    /// The computer has the decision and did not answer yet.
    told: bool,
}

fn permission(request: &PairedChatRequest) -> Option<Waits> {
    match request.prompt {
        PairedChatPrompt::Command { .. } => Some(Waits::Command),
        PairedChatPrompt::Edit { .. } => Some(Waits::Edits),
        PairedChatPrompt::Question { .. } => None,
    }
}

/// What this computer can answer. An agent goes on with its work beside a
/// question that takes its own answer.
fn waits(view: &PairedChat) -> Option<Waits> {
    let question = || {
        let first = view.pending.first().filter(|_| view.can_send);
        let stops = |request: &PairedChatRequest| {
            matches!(
                request.prompt,
                PairedChatPrompt::Question { answer: None, .. }
            )
        };
        first.is_some_and(stops).then_some(Waits::Question)
    };
    view.pending.iter().find_map(permission).or_else(question)
}

/// The page about this request, for the agent of this row.
fn page(
    request: &PairedChatRequest,
    (device, computer): (&str, &str),
    row: &SharedSession,
    waits: bool,
) -> Option<Command> {
    let base = Asked::default();
    let (asked, edits) = match &request.prompt {
        PairedChatPrompt::Command {
            command,
            folder,
            danger,
            connector,
            note,
            ..
        } => {
            let asked = Asked {
                command,
                folder,
                connector: connector.as_deref(),
                danger: danger.as_deref(),
                note: note.as_deref(),
                ..base
            };
            (asked, false)
        }
        PairedChatPrompt::Edit {
            files,
            folder,
            danger,
            ..
        } => {
            let asked = Asked {
                files,
                folder,
                danger: danger.as_deref(),
                ..base
            };
            (asked, true)
        }
        PairedChatPrompt::Question { .. } => return None,
    };
    let whole = asked.whole();
    let program = provider_for(&row.agent).map_or(row.agent.as_str(), |provider| provider.label());
    let places = [Some(program), Some(computer), row.profile_label.as_deref()];
    let places: Vec<_> = places.into_iter().flatten().collect();
    let words = |words: Option<&str>| words.map(str::to_owned);
    Some(Command {
        request: (
            Id::new((device, &row.key)).value(),
            Id::new(&request.id).value(),
        ),
        agent: Agent {
            mark: AgentMark::reported(&row.agent).unwrap_or_else(|| AgentMark::of("", "Agent")),
            title: row.title.clone(),
            detail: places.join(" · "),
        },
        computer: computer.to_owned(),
        folder: asked.folder.to_owned(),
        command: if edits {
            asked.files.join("\n")
        } else {
            asked.command.to_owned()
        },
        edits,
        title: asked
            .connector
            .and_then(connector_title)
            .unwrap_or_default(),
        about: String::new(),
        note: words(asked.note),
        warning: words(asked.danger),
        hides: whole == Err(Unseen::Hidden),
        approve: whole.is_ok(),
        deny: true,
        waits,
    })
}

impl PairedSessions {
    /// What the line above the terminals says. The terminal can tell first
    /// that the agent goes on, and an old report says nothing any more.
    pub(super) fn waits(&self) -> Option<Waits> {
        let current = self.chat_confirmed.is_some() && self.notice.is_none();
        if !current || self.chat.sending || !self.row()?.waiting {
            return None;
        }
        waits(&self.chat.view)
    }

    fn row(&self) -> Option<&SharedSession> {
        let (key, _) = self.selected.as_ref()?;
        self.sessions.iter().find(|row| row.key == *key)
    }

    /// Someone pressed the button of that line.
    pub(super) fn answer_agent(&mut self) {
        match self.waits() {
            Some(Waits::Question) => self.read_chat(),
            Some(Waits::Command | Waits::Edits) => {
                let mut pending = self.chat.view.pending.iter();
                let request = pending.find(|request| permission(request).is_some());
                self.review.open = request.map(|request| request.id.clone());
            }
            None => {}
        }
    }

    fn asks(&self, id: &str) -> Option<&PairedChatRequest> {
        let mut pending = self.chat.view.pending.iter();
        pending.find(|request| request.id == id)
    }

    /// The review of the request that someone opened. Returns what they
    /// should know when it closed by itself or the decision did not arrive.
    pub(crate) fn show_review(&mut self, ctx: &Context, client: &mut Client) -> Option<String> {
        if self.review.told && !self.chat.sending {
            self.review.told = false;
            if self.chat.notice.is_some() {
                return self.chat.notice.clone();
            }
        }
        let open = self.review.open.clone()?;
        if !self.drawn && !self.shown {
            // Its agent is not on the screen any more.
            self.review.open = None;
            return None;
        }
        let device = self.device.as_deref().unwrap_or_default();
        let computer = self.catalog.name(device).unwrap_or("The paired device");
        let computer = computer.to_owned();
        let request = self.asks(&open).zip(self.row());
        let page =
            request.and_then(|(asks, row)| page(asks, (device, &computer), row, self.chat.sending));
        let Some(page) = page else {
            self.review.open = None;
            let words = match self.chat_confirmed {
                Some(_) => ANSWERED.to_owned(),
                None => format!("{computer} doesn’t answer. Nothing was decided."),
            };
            return Some(words);
        };
        for action in command::show(ctx, &page) {
            ctx.request_repaint();
            let allow = match action {
                CommandAction::Approve => true,
                CommandAction::Deny => false,
                CommandAction::Close => {
                    self.review.open = None;
                    continue;
                }
            };
            if let Some(decision) = self.decision(&open, allow) {
                self.review.open = None;
                self.review.told = true;
                self.chat_action(client, decision);
            }
        }
        None
    }

    /// Names the request that was on the page in this frame, and no other.
    fn decision(&self, id: &str, allow: bool) -> Option<PairedChatAction> {
        let (PairedChatPrompt::Command { approval, .. } | PairedChatPrompt::Edit { approval, .. }) =
            &self.asks(id)?.prompt
        else {
            return None;
        };
        Some(PairedChatAction::Decide {
            request: id.to_owned(),
            approval: approval.clone(),
            allow,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};
    use std::time::Instant;

    fn command() -> Value {
        json!({
            "id": "7", "kind": "command", "command": "npm publish", "folder": "/work/storefront",
            "approval": "x".repeat(43), "note": "Runs outside the sandbox.",
        })
    }

    fn paired(pending: Value, can_send: bool) -> PairedSessions {
        let row = json!({
            "key": "42", "agent": "codex", "title": "Release checks", "folder": "/work/storefront",
            "state": "waiting", "waiting": true, "can_read": true, "terminal": true,
            "profile_label": "Work",
        });
        let view = json!({
            "messages": [], "receipts": [], "can_send": can_send, "pending": pending,
        });
        let mut paired = PairedSessions {
            device: Some("vega".into()),
            selected: Some(("42".into(), "Release checks".into())),
            sessions: vec![serde_json::from_value(row).unwrap()],
            chat_confirmed: Some(Instant::now()),
            ..PairedSessions::default()
        };
        paired.chat.view = serde_json::from_value(view).unwrap();
        paired
    }

    #[test]
    fn the_line_names_only_what_this_computer_can_answer() {
        let question = |answer: Value| {
            json!({
                "id": "3", "kind": "question", "question": "Which folder?", "choices": ["web"],
                "nativeAnswer": answer,
            })
        };
        let edit = json!({
            "id": "8", "kind": "edit", "files": ["src/a.ts"], "folder": "/work",
            "approval": "x".repeat(43),
        });
        let says = |pending: Value, can_send| paired(pending, can_send).waits();
        assert_eq!(says(json!([]), true), None);
        assert_eq!(says(json!([command()]), false), Some(Waits::Command));
        assert_eq!(says(json!([edit]), false), Some(Waits::Edits));
        let stops = question(Value::Null);
        assert_eq!(says(json!([stops]), true), Some(Waits::Question));
        assert_eq!(says(json!([stops]), false), None);
        assert_eq!(says(json!([stops, command()]), true), Some(Waits::Command));
        // The agent goes on meanwhile.
        let beside = question(json!("x".repeat(43)));
        assert_eq!(says(json!([beside]), true), None);
    }

    #[test]
    fn the_line_leaves_with_the_right_and_with_the_status() {
        let mut paired = paired(json!([command()]), true);
        paired.sessions[0].waiting = false;
        assert_eq!(paired.waits(), None, "its terminal says that it goes on");
        paired.sessions[0].waiting = true;
        assert_eq!(paired.waits(), Some(Waits::Command));
        paired.clear_chat();
        assert_eq!(paired.waits(), None);
    }

    #[test]
    fn a_review_shows_the_request_that_its_decision_names() {
        let mut paired = paired(json!([command()]), true);
        paired.answer_agent();
        assert_eq!(paired.review.open.as_deref(), Some("7"));
        let asks = paired.asks("7").unwrap();
        let shown = page(asks, ("vega", "VEGA"), paired.row().unwrap(), false).unwrap();
        assert_eq!(shown.command, "npm publish");
        assert_eq!(shown.folder, "/work/storefront");
        assert_eq!(shown.agent.detail, "Codex · VEGA · Work");
        assert_eq!(shown.note.as_deref(), Some("Runs outside the sandbox."));
        assert!(shown.approve && shown.deny && !shown.hides && !shown.edits);
        let Some(PairedChatAction::Decide {
            request,
            approval,
            allow,
        }) = paired.decision("7", false)
        else {
            panic!("a decision");
        };
        assert_eq!((request.as_str(), allow), ("7", false));
        assert_eq!(approval.0, "x".repeat(43));
        assert!(paired.decision("8", true).is_none());
    }

    #[test]
    fn a_question_opens_the_conversation() {
        let asks = json!([{"id": "3", "kind": "question", "question": "Which?", "choices": []}]);
        let mut paired = paired(asks, true);
        paired.show_terminal = true;
        paired.answer_agent();
        assert!(paired.review.open.is_none() && !paired.show_terminal);
    }
}
