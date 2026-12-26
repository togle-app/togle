//! The review of one command that an agent waits with. Only the first decision
//! counts, on this computer or any other.
use super::Launcher;
use crate::{
    chat::{self, Above, refresh::Reader},
    launcher::{computers::Place, refresh::Errand},
    tasks::TaskTarget,
};
use eframe::egui::{self, Context, Frame, TopBottomPanel};
use std::{
    io,
    time::{Duration, Instant},
};
use togle_native_host::Client;
use togle_native_terminal::{
    pages::{
        session::{Waits, waiting},
        team::{command, editor},
    },
    theme::palette,
    ui::AgentMark,
    view,
};
use togle_session::{Action, AgentStatus, Chat, Prompt, Reply, whole};

/// How long a computer has to close a request that was decided.
const WAITS: Duration = Duration::from_secs(8);
const ANSWERED: &str = "The agent no longer asks this.";
const UNCONFIRMED: &str =
    "Togle did not confirm the decision. Check the agent before you try again.";

/// The command that the session on the page waits with.
pub(super) struct Waiting {
    session: u64,
    reader: Reader,
    found: Option<Found>,
    /// It waits for an answer in words or for a choice.
    asks: bool,
    /// The request in the open dialog.
    open: Option<u64>,
    /// Someone asked for the dialog before the request was read.
    wanted: bool,
    /// The request that was decided last, and when.
    sent: Option<(u64, Instant)>,
}

/// A decision that the host has yet to take. It counts as well when the
/// dialog closes.
pub(super) struct Decision {
    session: u64,
    request: u64,
    answer: Errand,
}

#[derive(Clone, Debug, PartialEq)]
struct Found {
    request: u64,
    command: String,
    edits: bool,
    folder: String,
    about: String,
    note: Option<String>,
    warning: Option<String>,
    hides: bool,
    approve: bool,
    deny: bool,
    mark: Option<String>,
}

/// The command that this conversation waits for a decision on.
fn pending(chat: &Chat) -> Option<Found> {
    chat.pending.iter().find_map(|request| {
        let Prompt::Command {
            command,
            folder,
            approve,
            deny,
            details,
        } = &request.prompt
        else {
            return None;
        };
        (*approve || *deny).then(|| Found {
            request: request.id,
            command: command.clone(),
            edits: !details.files.is_empty(),
            folder: folder.clone(),
            about: details.reason.clone().unwrap_or_default(),
            note: details.note.clone(),
            warning: details.danger.clone(),
            hides: whole::hides(&request.prompt),
            approve: *approve,
            deny: *deny,
            mark: details.mark.clone(),
        })
    })
}

impl Waiting {
    fn new(session: u64) -> Self {
        Self {
            session,
            reader: Reader::default(),
            found: None,
            asks: false,
            open: None,
            wanted: false,
            sent: None,
        }
    }

    /// Takes what was read. True when an open review has to close, because
    /// someone else decided or the agent asks something else now.
    fn take(&mut self, read: Option<Found>) -> bool {
        self.found = read;
        let now = self.found.as_ref().map(|found| found.request);
        if self.open.is_some() && self.open != now {
            self.open = None;
            self.sent = None;
            return true;
        }
        if self.wanted {
            self.wanted = false;
            self.open = now;
            return now.is_none();
        }
        false
    }
}

impl super::Leading {
    /// Sends a decision once. The dialog stays until the host has it.
    fn decide(&mut self, client: &mut Client, session: u64, found: &Found, allow: bool) {
        if self.decides(session, Some(found.request)) {
            return;
        }
        let action = Action::CodexDecide {
            session,
            request: found.request,
            allow,
            always: false,
            mark: found.mark.clone(),
        };
        self.decisions.push(Decision {
            session,
            request: found.request,
            answer: Errand::start(client, action),
        });
    }

    /// Takes what became of the decisions.
    fn settle_decisions(&mut self, client: &Client) {
        for one in std::mem::take(&mut self.decisions) {
            match one.answer.take(client) {
                Some(reply) => self.decided(one.session, one.request, reply),
                None => self.decisions.push(one),
            }
        }
    }

    fn decided(&mut self, session: u64, request: u64, reply: io::Result<Reply>) {
        match reply {
            Ok(Reply::Error(error)) => return self.say(error),
            Err(_) => return self.say(UNCONFIRMED),
            Ok(_) => {}
        }
        let held = self.command.as_mut();
        if let Some(held) = held.filter(|held| held.session == session) {
            held.sent = Some((request, Instant::now()));
            // The request leaves when the computer takes it.
            held.open = held.open.filter(|open| *open != request);
        }
    }

    /// Whether the decision about this request is on its way.
    fn decides(&self, session: u64, request: Option<u64>) -> bool {
        let mut decisions = self.decisions.iter();
        decisions.any(|one| one.session == session && Some(one.request) == request)
    }
}

/// The line above the terminals. Returns whether someone pressed its button.
fn waiting_line(ctx: &Context, id: &'static str, waits: Waits) -> bool {
    let p = palette(&ctx.style().visuals);
    let shown = TopBottomPanel::top(id)
        .show_separator_line(false)
        .frame(Frame::NONE)
        .show(ctx, |ui: &mut egui::Ui| {
            view::show_flow(ui, waiting(p, waits, ()))
        });
    !shown.inner.actions.is_empty()
}

impl Launcher {
    /// Opens the review of the command that a session of this computer waits
    /// with.
    pub(in crate::launcher) fn review_command(&mut self, ctx: &Context, place: Place) {
        let Place::Local(session) = place else {
            self.leading
                .say("Open that computer to review this command.");
            return;
        };
        let waiting = self.command_of(session);
        waiting.open = waiting.found.as_ref().map(|found| found.request);
        waiting.wanted = waiting.open.is_none();
        ctx.request_repaint();
    }

    fn command_of(&mut self, session: u64) -> &mut Waiting {
        let other = |held: &Waiting| held.session != session;
        if self.leading.command.as_ref().is_none_or(other) {
            self.leading.command = Some(Waiting::new(session));
        }
        self.leading.command.as_mut().expect("set above")
    }

    /// The line above the terminals of the session in front, with the way to
    /// the review. Its conversation has the request over the reply box.
    pub(in crate::launcher) fn command_line(&mut self, ctx: &Context) {
        if self.paired.in_use() {
            return;
        }
        let active = self.desk.active.as_ref();
        let Some(session) = active.and_then(|(_, window)| window.terminals_of()) else {
            return;
        };
        if self.command_alert(ctx, session) {
            self.review_command(ctx, Place::Local(session));
        } else if let Some(task) = self.question_alert(ctx, session) {
            self.go_to_task(ctx, TaskTarget::Local(task));
        }
    }

    /// Whether an agent of this computer waits for a person.
    fn agent_waits(&self, session: u64) -> bool {
        let row = self.sessions.iter().find(|row| row.id == session);
        row.is_some_and(|row| row.has_chat() && row.agent_status() == AgentStatus::Waiting)
    }

    /// The same line about a question, whose answers stand in the task of the
    /// agent. Returns the task that someone wants to see. Without a task the
    /// terminal shows the question itself.
    fn question_alert(&mut self, ctx: &Context, session: u64) -> Option<u64> {
        let held = self.leading.command.as_ref()?;
        let asks = held.session == session && held.found.is_none() && held.asks;
        if !asks || !self.agent_waits(session) || !self.tasks.has_open_linked_task(session) {
            return None;
        }
        // The open ones come first.
        let (task, _) = self.tasks.linked_to(session).into_iter().next()?;
        if let Some((_, window)) = &mut self.desk.active {
            window.says_above(session, Above::Question);
        }
        waiting_line(ctx, "session-question-alert", Waits::Question).then_some(task)
    }

    /// The line above the terminal of a session that waits for a decision.
    /// While it shows, the terminal has no card about the same request.
    pub(super) fn command_alert(&mut self, ctx: &Context, session: u64) -> bool {
        // An open review of another session stays as it is.
        let busy =
            self.leading.command.as_ref().is_some_and(|held| {
                held.session != session && (held.open.is_some() || held.wanted)
            });
        if busy || !self.agent_waits(session) {
            return false;
        }
        self.command_of(session);
        self.read_command(ctx);
        let held = self.leading.command.as_ref();
        let Some(found) = held.and_then(|held| held.found.as_ref()) else {
            return false;
        };
        let waits = match found.edits {
            true => Waits::Edits,
            false => Waits::Command,
        };
        if let Some((_, window)) = &mut self.desk.active {
            window.says_above(session, Above::Command);
        }
        waiting_line(ctx, "team-command-alert", waits)
    }

    fn read_command(&mut self, ctx: &Context) {
        let Some(held) = &mut self.leading.command else {
            return;
        };
        let row = self.sessions.iter().find(|row| row.id == held.session);
        let Some(row) = row.filter(|row| row.has_chat() && !row.ended) else {
            self.leading.command = None;
            return;
        };
        let (session, open) = (held.session, held.open);
        held.reader
            .select(&self.desk.endpoint, self.client.generation(), row);
        let closed = match held.reader.poll(ctx, 0) {
            Some(Ok(chat)) => {
                held.asks = chat::asks(&chat);
                held.take(pending(&chat))
            }
            // Nothing is sent or retried after a lost connection.
            Some(Err(())) => {
                held.asks = false;
                held.take(None)
            }
            None => false,
        };
        if closed && !self.leading.decides(session, open) {
            self.leading.say(ANSWERED);
        }
    }

    pub(super) fn show_command(&mut self, ctx: &Context) {
        self.leading.settle_decisions(&self.client);
        let asks = |held: &Waiting| held.open.is_some() || held.wanted;
        if !self.leading.command.as_ref().is_some_and(asks) {
            return;
        }
        self.read_command(ctx);
        let Some(held) = &self.leading.command else {
            return;
        };
        let (Some(open), Some(found)) = (held.open, held.found.clone()) else {
            return;
        };
        let session = held.session;
        let sent = held.sent.filter(|(request, _)| *request == open);
        let waits = self.leading.decides(session, Some(open))
            || sent.is_some_and(|(_, at)| at.elapsed() < WAITS);
        let page = self.command_page(session, &found, waits);
        for action in command::show(ctx, &page) {
            let allow = match action {
                command::CommandAction::Approve if found.approve => true,
                command::CommandAction::Deny if found.deny => false,
                command::CommandAction::Close => {
                    if let Some(held) = &mut self.leading.command {
                        held.open = None;
                    }
                    continue;
                }
                _ => continue,
            };
            if !waits {
                self.leading
                    .decide(&mut self.client, session, &found, allow);
                self.leading.settle_decisions(&self.client);
            }
        }
    }

    fn command_page(&self, session: u64, found: &Found, waits: bool) -> command::Command {
        let row = self.sessions.iter().find(|row| row.id == session);
        let cli = row.and_then(|row| row.cli.as_ref());
        let computer = self.here();
        let title = row.map_or_else(|| "Agent".to_owned(), |row| self.agents.title(row));
        let detail = match cli {
            Some(cli) => format!("{} · {computer} · {}", cli.provider.label(), cli.name),
            None => computer.clone(),
        };
        command::Command {
            request: (session, found.request),
            agent: editor::Agent {
                mark: cli.map_or_else(
                    || AgentMark::of("", "Agent"),
                    |cli| AgentMark::from(cli.provider),
                ),
                title,
                detail,
            },
            computer,
            folder: found.folder.clone(),
            command: found.command.clone(),
            edits: found.edits,
            title: String::new(),
            about: found.about.clone(),
            note: found.note.clone(),
            warning: found.warning.clone(),
            hides: found.hides,
            approve: found.approve,
            deny: found.deny,
            waits,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{super::Leading, *};
    use crate::made_up_host::Held;

    fn asks(request: u64) -> Option<Found> {
        Some(Found {
            request,
            command: "git diff".to_owned(),
            edits: false,
            folder: "storefront".to_owned(),
            about: String::new(),
            note: None,
            warning: None,
            hides: false,
            approve: true,
            deny: true,
            mark: Some(format!("mark {request}")),
        })
    }

    #[test]
    fn a_review_closes_when_someone_else_decides_first() {
        let mut held = Waiting::new(7);
        held.wanted = true;
        assert!(!held.take(asks(1)));
        assert_eq!(held.open, Some(1));
        assert!(!held.take(asks(1)));
        // Decided on another device.
        assert!(held.take(None));
        assert_eq!(held.open, None);
        // A later request needs its own review.
        assert!(!held.take(asks(2)));
        assert_eq!(held.open, None);
        held.open = Some(2);
        assert!(held.take(asks(3)), "A new request is another command.");
        assert_eq!(held.open, None);
    }

    /// What the dialog says and what the decision names are one request.
    #[test]
    fn a_review_has_the_words_and_the_mark_of_its_request() {
        let chat = |pending: serde_json::Value| -> Chat {
            serde_json::from_value(serde_json::json!({
                "ready": true, "working": true, "disconnected": false, "messages": [],
                "pending": pending, "notice": null, "draft": {"text": "", "version": 1},
                "queued": [], "can_interrupt": true
            }))
            .unwrap()
        };
        assert_eq!(pending(&chat(serde_json::json!([]))), None);
        let chat = chat(serde_json::json!([{"id": 9, "prompt": {
            "kind": "command", "command": "git push", "folder": "/work",
            "approve": true, "deny": true,
            "details": {"note": "Runs in the background.", "mark": "ab"}
        }}]));
        let found = pending(&chat).expect("a command waits");
        assert_eq!((found.request, found.mark.as_deref()), (9, Some("ab")));
        assert_eq!(found.note.as_deref(), Some("Runs in the background."));
    }

    /// The dialog stays while a slow host has the decision, and a refusal gives
    /// its buttons back.
    #[test]
    fn a_decision_goes_out_once_and_counts_when_the_host_has_it() {
        let host = Held::start(|action| {
            let Action::CodexDecide { request, allow, .. } = action else {
                panic!("nobody asked for this")
            };
            Some(match (request, allow) {
                (1, true) => Reply::Error("Another window decided this.".into()),
                (1, false) => Reply::Ok,
                _ => return None,
            })
        });
        let (mut client, _window) = host.client();
        let mut leading = Leading::default();
        let mut held = Waiting::new(7);
        held.found = asks(1);
        held.open = Some(1);
        leading.command = Some(held);
        let open = |leading: &Leading| leading.command.as_ref().and_then(|held| held.open);
        let says = |leading: &mut Leading| leading.note.take().map(|(words, _)| words);
        let found = asks(1).unwrap();
        for _ in 0..3 {
            leading.decide(&mut client, 7, &found, true);
            leading.settle_decisions(&client);
            assert!(leading.decides(7, Some(1)), "the host still works");
        }
        assert_eq!(open(&leading), Some(1));
        host.hold(false);
        let words = Held::until(|| {
            leading.settle_decisions(&client);
            says(&mut leading)
        });
        assert_eq!(words, "Another window decided this.");
        assert_eq!(open(&leading), Some(1), "someone can decide again");
        assert_eq!(host.asked(), ["CodexDecide"]);

        leading.decide(&mut client, 7, &found, false);
        Held::until(|| {
            leading.settle_decisions(&client);
            leading.decisions.is_empty().then_some(())
        });
        assert_eq!((open(&leading), says(&mut leading)), (None, None));

        // Without an answer nobody knows what counts, so nothing goes out again.
        leading.decide(&mut client, 7, &asks(2).unwrap(), true);
        let words = Held::until(|| {
            leading.settle_decisions(&client);
            says(&mut leading)
        });
        assert_eq!(words, UNCONFIRMED);
        assert_eq!(host.asked().len(), 3);
    }

    #[test]
    fn nothing_opens_without_a_live_request() {
        let mut held = Waiting::new(7);
        held.wanted = true;
        assert!(held.take(None));
        assert_eq!(held.open, None);
    }
}
