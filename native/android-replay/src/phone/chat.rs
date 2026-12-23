//! The conversation of an agent on another computer, on its own page and
//! below its task. The page shows at once what someone pressed. The next
//! report says what became of it.
#[path = "chat/contact.rs"]
mod contact;
#[path = "chat/history.rs"]
mod history;
#[path = "chat/outbox.rs"]
mod outbox;
#[path = "chat/submit.rs"]
mod submit;
#[path = "chat/view.rs"]
mod view;
pub(super) use self::{contact::Contact, history::History, outbox::Outbox};
use super::{
    Operation, Phone, Project, agents, attachment, chat_draft, session_bar::SessionBar, task_list,
    task_review::ReviewPane,
};
use eframe::egui::{self, Context, Ui};
use std::time::{Duration, Instant};
use togle_native_terminal::ui::{
    BarTone, CLI_PERMISSIONS, Density, PHONE_PERMISSIONS, STOPPED_PERMISSIONS, SessionStatus,
    YoloControl, YoloMode, bar_button, bar_button_width,
    thread::{BarAction, at_row_end},
};
use view::{ChatPane, Image, Upload};
pub(super) use view::{Host, unread};

const TOUCH: Density = Density::Touch;
/// How long a press on "Open terminal" waits for a request that still runs.
const OPENS: Duration = Duration::from_secs(10);

impl Phone {
    pub(super) fn leave_chat(&mut self) {
        self.open_after_chat = None;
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
        self.chat = None;
        self.history = History::default();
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
        let bar = SessionBar {
            host: self.agents.host(&host),
            task: row,
        };
        let status = if self.contact.is_offline() {
            SessionStatus::Offline
        } else {
            let state = chat.and_then(|chat| chat.state.as_deref());
            let state = state.or(row.map(|row| row.state.as_str()));
            let asks = chat.and_then(|chat| chat.pending.as_ref());
            let asks = asks.or(row.map(|row| &row.pending));
            let asks = asks.is_some_and(|asks| !asks.is_empty());
            SessionStatus::from_report(state.unwrap_or_default(), asks)
        };
        let back = if matches!(self.project, Some(Project::Tasks)) {
            "Back to Tasks"
        } else {
            "Back to Agents"
        };
        let mut terminal = false;
        let pressed = bar.show(ui, back, true, |ui| {
            status.pill(ui, TOUCH);
            let Some(row) = row else {
                return;
            };
            let why = if row.state == "ended" || row.is_saved() {
                STOPPED_PERMISSIONS
            } else if row.native_panes.is_some() || row.elsewhere {
                CLI_PERMISSIONS
            } else if row.remote_terminal {
                "Open the agent terminal to review permission controls."
            } else {
                PHONE_PERMISSIONS
            };
            let mode = YoloMode::unavailable(why);
            let open = "Open terminal";
            const GAP: f32 = 7.;
            let mut width = bar_button_width(ui, mode.label());
            if row.remote_terminal {
                width += GAP + bar_button_width(ui, open);
            }
            at_row_end(ui, width);
            ui.spacing_mut().item_spacing.x = GAP;
            let id = egui::Id::new(("chat-yolo", &host, &task));
            let kept = ui.data(|data| data.get_temp::<YoloControl<()>>(id));
            let mut yolo = kept.unwrap_or_default();
            let session = format!("{} · {}", bar.host.title(row), bar.host.name);
            yolo.show(ui, TOUCH, mode, &session);
            ui.data_mut(|data| data.insert_temp(id, yolo));
            terminal = row.remote_terminal && bar_button(ui, open, BarTone::Link, true).clicked();
        });
        let sheet = egui::Id::new(("chat-details", &host, &task));
        let mut details = ui
            .data(|data| data.get_temp::<bool>(sheet))
            .unwrap_or_default();
        details |= pressed == Some(BarAction::Details);
        let mut linked = None;
        if details {
            let action = row.and_then(|row| {
                task_list::session_action(ui.ctx(), self.personal_tasks.as_ref(), &host, row)
            });
            let ready = self.pending.is_none() || self.refresh_in_background;
            let closed = bar.sheet(ui, |ui| {
                linked = action.filter(|action| action.button(ui, ready));
                linked.is_some()
            });
            details = !closed;
        }
        let leaves = pressed == Some(BarAction::Back);
        ui.data_mut(|data| data.insert_temp(sheet, details && !leaves));
        if leaves {
            self.leave_chat();
            return;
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
            self.conversation(ui, frame, None);
        }
    }

    /// A press on "Open terminal" can wait for a request that still runs. Only
    /// the current rights open a terminal, and only that of this conversation.
    fn open_waiting_terminal(&mut self, ctx: &Context) -> bool {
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
        if self.pending.is_some() && !kept.is_some_and(|kept| kept.matches(host, task)) {
            return false;
        }
        let pane = self.agents.selected_pane(host, row);
        let (host, row) = (host.clone(), row.clone());
        self.open_after_chat = None;
        self.open_terminal(host, row, pane);
        ctx.request_repaint();
        true
    }

    /// The conversation itself, with `review` below the heading of a task.
    pub(super) fn conversation(
        &mut self,
        ui: &mut Ui,
        frame: &eframe::Frame,
        mut review: Option<&mut ReviewPane>,
    ) {
        let open = self.contact.of();
        let Some((host, task)) = open.map(|(host, task)| (host.to_owned(), task.to_owned())) else {
            return;
        };
        let Some(chat) = &self.chat else {
            if unread(
                ui,
                Host::of(&self.devices, &self.agents, &host),
                &self.contact,
                review.as_deref_mut(),
            ) {
                self.contact.answered();
            }
            if !review.is_some_and(|pane| pane.acted()) {
                self.refresh_chat(ui.ctx(), &host, &task);
            }
            return;
        };
        let key = chat.draft_key();
        let row = self.tasks.iter().find(|row| row.key == task);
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
            image: picture.map(|picture| Image {
                name: &picture.name,
                upload: upload(picture, self.picture_upload.as_ref()),
            }),
            can_attach: pictures.is_some() && self.picker.is_none(),
        };
        let draft = chat_draft::open(&mut self.drafts, &host, &key);
        let shown = pane.show(ui, draft, review.as_deref_mut());
        if shown.edited {
            self.error = None;
            self.outbox.calm();
            self.draft_edited(ui.ctx());
        }
        if review.as_ref().is_some_and(|pane| pane.acted()) {
            return;
        }
        if let Some(event) = shown.event {
            self.chat_pressed(ui.ctx(), frame, event, review.is_some());
        }
        self.refresh_chat(ui.ctx(), &host, &task);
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
        if self.pending.is_none() && self.resume_view.is_none() && left.is_zero() && !touched {
            self.last_chat_check = Some(Instant::now());
            self.run_quietly(Operation::Chat(host.to_owned(), task.to_owned()));
        }
        ctx.request_repaint_after(left.max(Duration::from_millis(250)));
    }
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
