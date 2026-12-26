//! The conversation of an agent on another computer, on its own page and
//! below its task. The page shows at once what someone pressed. The next
//! report says what became of it.
#[path = "chat/contact.rs"]
mod contact;
#[path = "chat/history.rs"]
mod history;
#[path = "chat/kept.rs"]
mod kept;
#[path = "chat/outbox.rs"]
mod outbox;
#[path = "chat/output.rs"]
mod output;
#[path = "chat/pictures.rs"]
mod pictures;
#[path = "chat/queued.rs"]
mod queued;
#[path = "chat/submit.rs"]
mod submit;
#[path = "chat/view.rs"]
mod view;
pub(super) use self::{
    contact::{Contact, is_offline},
    history::History,
    kept::Kept,
    outbox::Outbox,
    output::Handing,
    pictures::Pictures,
    queued::{Queue, queued_card},
};
use super::{
    ChatDraft, DeviceChat, DeviceTask, Operation, Phone, agents, attachment, chat_draft,
    navigation::Tab,
    session_bar::{BarAction, SessionBar},
    task_list,
};
use agents::YoloReview;
use eframe::egui::{self, Context, Ui};
use std::{
    borrow::Cow,
    cell::RefCell,
    time::{Duration, Instant},
};
use togle_native_reach::{DeviceAction, UsageLimit, YoloToken};
use togle_native_terminal::pages::{
    session::{Press, Reading, Standing},
    tasks::{Conversation, TasksAction},
    team::{Slot, command::no_yolo},
};
use togle_native_terminal::ui::{
    BarTone, CLI_PERMISSIONS, Density, SessionStatus, YoloControl, YoloMode, bar_button,
    bar_button_width, provider_for,
    roster::DeviceLink,
    thread::{AccountLimit, SessionFacts, SessionReadings},
};
pub(super) use view::Host;
use view::{ChatPane, Event, Image, On, Shown, Upload, unread};

const TOUCH: Density = Density::Touch;

/// Draws the page of a conversation, which one of two paths reaches in a
/// frame.
fn once<F>(draw: &RefCell<Option<F>>, ui: &mut Ui, shown: Conversation<'_>) -> Vec<TasksAction>
where
    F: FnOnce(&mut Ui, Conversation<'_>) -> Vec<TasksAction>,
{
    let draw = draw.borrow_mut().take();
    draw.map_or_else(Vec::new, |draw| draw(ui, shown))
}
/// How long a press on "Open terminal" waits for a request that still runs.
const OPENS: Duration = Duration::from_secs(10);

impl Phone {
    /// Opens a conversation with what this phone read last. The next report
    /// of its computer takes the place of that.
    pub(super) fn open_conversation(&mut self, host: &str, task: &str) {
        if self.contact.is_with(host, task) {
            return;
        }
        if self.contact.is_open() {
            self.leave_chat();
        }
        self.contact.with(host, task);
        if let Some((mut chat, history)) = self.agents.kept.take(host, task) {
            if let Some(row) = self.agents.session(host, task) {
                chat.follow_session(row);
            }
            self.chat = Some(chat);
            self.history = history;
            self.contact.remembered();
        }
        match self.agents.link(host, Instant::now()) {
            DeviceLink::Offline => self.contact.away(),
            DeviceLink::Update => self.contact.outdated(),
            DeviceLink::Online | DeviceLink::Connecting => {}
        }
        self.needs_refresh = true;
        self.last_chat_check = None;
    }

    /// Its computer does not share the open conversation any more.
    pub(super) fn chat_unshared(&mut self) {
        self.last_chat_check = Some(Instant::now());
        self.contact.unshared();
        self.chat = None;
        self.history = History::default();
    }

    pub(super) fn leave_chat(&mut self) {
        self.open_after_chat = None;
        self.terminal_output = Handing::default();
        if let Some((host, task)) = self.contact.of() {
            self.outbox.leave(host, task);
        }
        if let Some(attempt) = &self.picture_upload {
            attempt.cancel();
        }
        if self.drafts_changed.is_some() {
            self.checkpoint_drafts();
        }
        self.picture = None;
        self.pictures.leave();
        self.signing = None;
        let history = std::mem::take(&mut self.history);
        if let Some((chat, (host, _))) = self.chat.take().zip(self.contact.of()) {
            self.agents.kept.keep(host.to_owned(), chat, history);
        }
        self.contact = Contact::default();
        self.view_request = None;
    }

    pub(super) fn show_chat(&mut self, ui: &mut Ui, frame: &eframe::Frame) {
        let open = self.contact.of();
        let open = open.filter(|(host, _)| self.active.as_deref() == Some(*host));
        let Some((host, task)) = open.map(|(host, task)| (host.to_owned(), task.to_owned())) else {
            self.leave_chat();
            return;
        };
        let chat = self.chat.as_ref();
        let row = self.tasks.iter().find(|row| row.key == task).cloned();
        let row = row.as_ref();
        let action = row.and_then(|row| {
            task_list::session_action(ui.ctx(), self.personal_tasks.as_ref(), &host, row)
        });
        let bar = SessionBar {
            host: self.agents.host(&host),
            task: row,
            linked: action == Some(task_list::SessionAction::Open),
            geni: None,
            focus: None,
        };
        // The row follows the open conversation.
        let standing = row.map(DeviceTask::standing);
        let (status, says) = if self.contact.is_offline() || self.contact.is_outdated() {
            (SessionStatus::Offline, None)
        } else if let Some(standing) = &standing {
            let status = SessionStatus::from_report(standing.state, false);
            (status, standing.says.as_deref())
        } else {
            let state = chat.and_then(|chat| chat.state.as_deref());
            (
                SessionStatus::from_report(state.unwrap_or_default(), false),
                None,
            )
        };
        let geni = self.team.over(&host, &task).map(|geni| geni.name);
        let back = match (self.project, &geni) {
            (Some(page), _) => page.title(),
            (None, Some(name)) => name,
            (None, None) => "list",
        };
        let reachable = self.contact.is_reachable();
        let mut yolo = None;
        let presses = self.outbox.of(&host, &task);
        let rights = row.map(|row| permissions(row, bar.host.name, reachable && chat.is_some()));
        let mut control = None;
        if let Some((row, rights)) = row.zip(rights.as_ref()) {
            let mode = YoloMode {
                enabled: row.yolo.is_some_and(|yolo| yolo.enabled),
                control: rights.as_ref().copied().map_err(|why| why.as_ref()),
            };
            let changes = presses.yolo().is_some();
            let switch = if changes { "Updating…" } else { mode.label() };
            let width = bar_button_width(ui, switch);
            let id = egui::Id::new(("chat-yolo", &host, &task));
            let (bar, yolo) = (&bar, &mut yolo);
            let draw = move |ui: &mut Ui| {
                if changes {
                    bar_button(ui, switch, BarTone::Plain, false);
                    return;
                }
                let kept = ui.data(|data| data.get_temp::<YoloControl<YoloToken>>(id));
                let mut control = kept.unwrap_or_default();
                let page = || YoloReview::of(row, &bar.host, false).page;
                *yolo = control.show(ui, TOUCH, mode, page);
                ui.data_mut(|data| data.insert_temp(id, control));
            };
            control = Some((width, Box::new(draw) as Slot<'_>));
        }
        let line = Standing {
            state: status,
            says: says.map(str::to_owned),
            control,
            opens: row.is_some_and(|row| row.remote_terminal) && reachable,
        };
        let (pressed, terminal) = bar.show_with(ui, back, line);
        let sheet = egui::Id::new(("chat-details", &host, &task));
        let mut details = ui
            .data(|data| data.get_temp::<bool>(sheet))
            .unwrap_or_default();
        details |= matches!(pressed, Some(BarAction::Details));
        let ready = self.pending.is_none() || self.refresh_in_background;
        let press = match pressed {
            Some(BarAction::Press(press)) => Some(press),
            _ => None,
        };
        let mut linked = action.filter(|_| ready && press == Some(Press::Task));
        if details {
            let away = Host::of(&self.devices, &self.agents, &host).silence(&self.contact);
            let facts = SessionFacts {
                model: chat.and_then(|chat| chat.model.as_deref()),
                updated: row.map(|row| row.updated_at),
                away: away.as_deref(),
                usage: chat.map(|chat| self.readings(&host, row, chat)),
            };
            let closed = bar.sheet(ui, &facts, |ui| {
                linked = action.filter(|action| action.show(ui, ready));
                linked.is_some()
            });
            details = !closed;
        }
        if let Some(problem) = presses.yolo_trouble()
            && no_yolo(ui.ctx(), problem)
        {
            self.outbox.calm();
        }
        let leaves = matches!(press, Some(Press::Back | Press::Geni));
        ui.data_mut(|data| data.insert_temp(sheet, details && !leaves));
        if press == Some(Press::Geni) {
            self.select_tab(ui.ctx(), Tab::Geni);
            return;
        }
        if leaves {
            self.leave_chat();
            return;
        }
        if let Some((token, enabled)) = yolo {
            let action = DeviceAction::Yolo { enabled, token };
            self.chat_pressed(ui.ctx(), frame, Event::Act(action));
        }
        if let Some((action, row)) = linked.zip(row) {
            self.session_task(ui.ctx(), host, row.clone(), action);
            return;
        }
        if terminal {
            self.error = None;
            self.open_after_chat = Some((host, task, Instant::now()));
        }
        if !self.open_waiting_terminal(ui.ctx()) {
            self.conversation(ui, frame);
        }
    }

    /// What this session and its account used, as far as its computer says.
    fn readings<'a>(
        &'a self,
        host: &str,
        row: Option<&DeviceTask>,
        chat: &'a DeviceChat,
    ) -> SessionReadings<'a> {
        let usage = chat.usage.as_ref();
        let report = self.agents.last_report(host);
        let shared = report.is_none_or(|report| report.shares_limits());
        let limit = |limit: &'a UsageLimit| AccountLimit {
            label: Cow::Borrowed(&limit.label),
            used: limit.used_percent,
            resets_at: limit.resets_at,
        };
        let limits = usage.filter(|_| shared).map(|usage| usage.limits.iter());
        let mut limits: Vec<_> = limits.into_iter().flatten().map(limit).collect();
        if limits.is_empty()
            && let Some(row) = row
            && let Some(provider) = provider_for(&row.agent)
            && let Some(usage) = report.and_then(|report| report.agent_usage.as_ref())
        {
            limits = AccountLimit::of(usage, provider, row.profile_label.as_deref());
        }
        SessionReadings {
            session: usage.map_or(&[], |usage| &usage.readings),
            limits,
        }
    }

    /// A press on "Open terminal" can wait for a request that still runs. Its
    /// page is there meanwhile. Only the current rights open a terminal, and
    /// only that of this conversation.
    pub(super) fn open_waiting_terminal(&mut self, ctx: &Context) -> bool {
        let Some((host, task, at)) = &self.open_after_chat else {
            return false;
        };
        let here = self.contact.is_with(host, task);
        let mut rows = self.tasks.iter();
        let row = rows.find(|row| here && row.key == *task && row.remote_terminal);
        let Some(row) = row.filter(|_| at.elapsed() < OPENS) else {
            self.open_after_chat = None;
            return false;
        };
        let kept = self.terminal.as_ref();
        let waits = self.pending.is_some() && !kept.is_some_and(|kept| kept.matches(host, task));
        let pane = self.agents.selected_pane(host, row);
        let (host, row) = (host.clone(), row.clone());
        if waits {
            self.await_terminal(ctx, &host, &row, pane);
        } else {
            self.open_after_chat = None;
            self.open_terminal(ctx, host, row, pane);
        }
        true
    }

    /// The conversation of the open session, below its header.
    fn conversation(&mut self, ui: &mut Ui, frame: &eframe::Frame) {
        let Some((host, task)) = self.contact.of() else {
            return;
        };
        let key = format!("{host} {task}");
        let id = egui::Id::new(("reading a session", &key));
        let kept = ui.data(|data| data.get_temp::<Reading>(id));
        let mut reading = kept.unwrap_or_default();
        let draw = |ui: &mut Ui, shown: Conversation<'_>| reading.show(ui, &key, shown);
        let pressed = self.on_page(ui, frame, On::Session, draw);
        if pressed.is_some_and(|pressed| pressed.contains(&TasksAction::Latest)) {
            reading.end();
            ui.ctx().request_repaint();
        }
        ui.data_mut(|data| data.insert_temp(id, reading));
    }

    /// The same conversation on the page of its task. `draw` puts it there and
    /// returns what someone pressed for the task.
    pub(super) fn task_conversation(
        &mut self,
        ui: &mut Ui,
        frame: &eframe::Frame,
        done: bool,
        draw: impl FnOnce(&mut Ui, Conversation<'_>) -> Vec<TasksAction>,
    ) -> Vec<TasksAction> {
        let draw = RefCell::new(Some(draw));
        let page = |ui: &mut Ui, shown: Conversation<'_>| once(&draw, ui, shown);
        let pressed = self.on_page(ui, frame, On::Task { done }, page);
        // Without an open session the page still shows its task.
        pressed.unwrap_or_else(|| once(&draw, ui, Conversation::default()))
    }

    /// Puts the open conversation, or why nothing of it is here yet, on one of
    /// its two pages. Returns what someone pressed for that page.
    fn on_page(
        &mut self,
        ui: &mut Ui,
        frame: &eframe::Frame,
        on: On,
        draw: impl FnOnce(&mut Ui, Conversation<'_>) -> Vec<TasksAction>,
    ) -> Option<Vec<TasksAction>> {
        let draw = RefCell::new(Some(draw));
        self.with_pane(
            ui,
            frame,
            |ui, host, contact| {
                let shown = unread(ui.ctx(), host, contact);
                let pressed = once(&draw, ui, shown);
                let again = |action: &TasksAction| matches!(action, TasksAction::Choose(_));
                (pressed.iter().any(again), pressed)
            },
            |ui, pane, draft| pane.on_page(ui, draft, on, |ui, shown| once(&draw, ui, shown)),
        )
    }

    /// Gives the open conversation to `read`, or says to `unread` that nothing
    /// of it is here yet, then does what someone pressed in it.
    fn with_pane<R>(
        &mut self,
        ui: &mut Ui,
        frame: &eframe::Frame,
        unread: impl FnOnce(&mut Ui, Host<'_>, &Contact) -> (bool, R),
        read: impl FnOnce(&mut Ui, &ChatPane<'_>, Option<&mut ChatDraft>) -> (Shown, R),
    ) -> Option<R> {
        let open = self.contact.of();
        let (host, task) = open.map(|(host, task)| (host.to_owned(), task.to_owned()))?;
        self.hand_output(ui.ctx(), &host);
        let row = self.tasks.iter().find(|row| row.key == task);
        // Someone can leave a reply for a computer that is away, though this
        // phone has nothing of the conversation.
        let away = self.contact.is_offline() || self.contact.is_outdated();
        let away = away && self.chat.is_none();
        let empty = row.filter(|row| away && row.can_read).map(|row| {
            let mut chat = DeviceChat::unread(&task);
            chat.follow_session(row);
            chat
        });
        let Some(chat) = self.chat.as_ref().or(empty.as_ref()) else {
            let (again, result) = unread(
                ui,
                Host::of(&self.devices, &self.agents, &host),
                &self.contact,
            );
            if again {
                self.contact.answered();
            }
            self.refresh_chat(ui.ctx(), &host, &task);
            return Some(result);
        };
        let key = chat.draft_key();
        let pictures = self.picture_drafts.as_ref();
        let picture = pictures.and_then(|pictures| pictures.get(&host, &key));
        let pane = ChatPane {
            host: Host::of(&self.devices, &self.agents, &host),
            agent: row.map_or("the agent", agents::program),
            chat,
            key: &key,
            row,
            history: &self.history,
            outgoing: &self.outgoing,
            dismissed: &self.dismissed,
            presses: self.outbox.of(&host, &task),
            contact: &self.contact,
            pictures: &self.pictures,
            signing: self.signing.as_deref(),
            image: picture.map(|picture| Image {
                name: &picture.name,
                upload: upload(picture, self.picture_upload.as_ref()),
            }),
            can_attach: pictures.is_some() && self.picker.is_none(),
            may_queue: self.may_queue(&host, &task),
            went_out: self.queue.says_sent(&host, &key),
            queue_problem: self.queue.problem(),
        };
        let draft = chat_draft::open(&mut self.drafts, &host, &key);
        let (shown, result) = read(ui, &pane, draft);
        if shown.edited {
            self.error = None;
            self.outbox.calm();
            self.draft_edited(ui.ctx());
        }
        if let Some(event) = shown.event {
            self.chat_pressed(ui.ctx(), frame, event);
        }
        self.refresh_chat(ui.ctx(), &host, &task);
        Some(result)
    }

    /// Reads the conversation when it is time for that. A finger on the
    /// screen comes first, because its press needs the connection as well.
    pub(super) fn refresh_chat(&mut self, ctx: &Context, host: &str, task: &str) {
        let pause = if self.chat.is_none() && self.contact.is_current() {
            Duration::ZERO
        } else {
            self.contact.pause()
        };
        let since = self.last_chat_check.map(|last| last.elapsed());
        let left = pause.saturating_sub(since.unwrap_or(pause));
        let touched = ctx.input(|input| input.pointer.any_down() || input.pointer.any_released());
        if self.chat.is_none() && left.is_zero() {
            self.needs_connection(host);
        }
        if self.pending.is_none() && self.resume_view.is_none() && !touched {
            if self.outbox.of(host, task).yolo() == Some(true) {
                // The computer took it. Its list shows how YOLO stands now.
                self.refresh_agent_report(host.to_owned());
            } else if left.is_zero() {
                self.last_chat_check = Some(Instant::now());
                self.run_quietly(Operation::Chat(host.to_owned(), task.to_owned()));
            } else if self.contact.is_reachable()
                && let Some(request) = self.pictures.next()
            {
                self.run_quietly(Operation::Picture(request));
            }
        }
        ctx.request_repaint_after(left.max(Duration::from_millis(250)));
    }
}

/// What this phone can change about the permissions of an agent, or what
/// someone has to do first. `reads` says that its computer answers.
fn permissions(row: &DeviceTask, host: &str, reads: bool) -> Result<YoloToken, Cow<'static, str>> {
    if row.elsewhere {
        return Err(CLI_PERMISSIONS.into());
    }
    if !reads {
        return Err(format!("Reconnect to {host} first.").into());
    }
    if !row.mine {
        return Err(format!("Continue this session on {host} first.").into());
    }
    if let Some(token) = row.yolo.and_then(|yolo| yolo.token) {
        return Ok(token);
    }
    if row.native_panes.is_some() {
        return Err(CLI_PERMISSIONS.into());
    }
    Err(format!("On the managing computer, open Settings → Devices & access. Select this phone and {host}, then turn on Allow phone terminal input and Allow YOLO on phone for the project folder.").into())
}

/// How far the picture of a reply got.
fn upload(picture: &attachment::Attachment, attempt: Option<&attachment::Attempt>) -> Upload {
    let Some(pending) = &picture.pending else {
        return Upload::Draft;
    };
    match attempt.filter(|attempt| attempt.id == pending.id) {
        Some(attempt) if attempt.is_committing() => Upload::Committing,
        Some(_) => Upload::Running,
        None if pending.acknowledged => Upload::Queued,
        None => Upload::Unconfirmed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn row(extra: Value) -> DeviceTask {
        let mut row = json!({"key": "7", "title": "CLI", "folder": "", "state": "idle",
            "mine": true});
        let fields = extra.as_object().unwrap().clone();
        row.as_object_mut().unwrap().extend(fields);
        serde_json::from_value(row).unwrap()
    }

    #[test]
    fn yolo_says_what_stands_in_its_way() {
        let token = "a".repeat(43);
        let ready = json!({"yolo": {"enabled": false, "token": token}});
        assert_eq!(permissions(&row(ready.clone()), "PC", true), Ok([b'a'; 43]));
        let refused = |extra: Value, reads| {
            let refused = permissions(&row(extra), "PC", reads).unwrap_err();
            refused.into_owned()
        };
        assert_eq!(refused(ready, false), "Reconnect to PC first.");
        let saved = "Continue this session on PC first.";
        assert_eq!(refused(json!({"mine": false}), true), saved);
        assert_eq!(refused(json!({"nativePanes": []}), true), CLI_PERMISSIONS);
        let outside = json!({"mine": false, "nativeElsewhere": true});
        assert_eq!(refused(outside, true), CLI_PERMISSIONS);
        assert!(refused(json!({}), true).contains("Select this phone and PC"));
    }
}
