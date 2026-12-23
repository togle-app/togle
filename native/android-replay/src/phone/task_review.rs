//! The page of a task that one agent works on: the task, and below it the
//! conversation with that agent. Its terminal stays under Agents.
use super::{
    DeviceTask, Phone, Project, Record, Vault, agents,
    chat::{Host, unread},
    task_list::{LinkedTask, SessionLink},
};
use eframe::egui::{Align, Context, Frame, Layout, Margin, Stroke, Ui};
use std::time::{SystemTime, UNIX_EPOCH};
use togle_native_terminal::{
    theme::palette,
    ui::{
        Density, ReviewAction, TaskIntro, TaskStatus, ToolbarIcon, age, agent_caption,
        completion_icon,
        page::{ButtonStyle, Words, button},
        provider_for,
        thread::thread_side,
    },
};

const TOUCH: Density = Density::Touch;

enum Event {
    Back,
    Options,
    Agent,
    Toggle,
    Undo,
}

pub(super) struct ReviewPane {
    task: LinkedTask,
    host: String,
    server: bool,
    agent: DeviceTask,
    status: TaskStatus,
    enabled: bool,
    event: Option<Event>,
}

impl ReviewPane {
    pub(super) fn done(&self) -> bool {
        self.task.done
    }

    pub(super) fn is_readable(&self) -> bool {
        self.agent.can_read
    }

    pub(super) fn acted(&self) -> bool {
        self.event.is_some()
    }

    /// The agent asks something that only its terminal can answer.
    pub(super) fn open_agent(&mut self) {
        self.event = Some(Event::Agent);
    }

    fn header(&mut self, ui: &mut Ui) {
        let frame = Frame::NONE.inner_margin(Margin::symmetric(10, 3));
        let shown = frame.show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.;
                if ReviewAction::Back.button(ui, TOUCH, true).clicked() {
                    self.event = Some(Event::Back);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if self.task.options
                        && ToolbarIcon::More
                            .show(ui, TOUCH, false, "Task options")
                            .clicked()
                    {
                        self.event = Some(Event::Options);
                    }
                    let enabled = self.enabled && self.task.writable;
                    if completion_icon(ui, TOUCH, self.task.done, enabled).clicked() {
                        self.event = Some(Event::Toggle);
                    }
                    let agent = ReviewAction::OpenAgent.button(ui, TOUCH, self.enabled);
                    if agent.clicked() {
                        self.event = Some(Event::Agent);
                    }
                });
            });
        });
        let rect = shown.response.rect;
        let line = Stroke::new(1_f32, palette(ui.visuals()).line);
        let bottom = rect.bottom() - 0.5;
        ui.painter().hline(rect.x_range(), bottom, line);
    }

    pub(super) fn heading(&self, ui: &mut Ui, brief: Option<&str>) {
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        let now = now.unwrap_or_default().as_millis() as u64;
        let nickname = self.agent.profile_label.as_deref();
        let account = provider_for(&self.agent.agent)
            .map(|provider| agent_caption(provider, nickname))
            .unwrap_or_else(|| agents::program(&self.agent).to_owned());
        let age = age(self.agent.updated_at, now);
        let intro = TaskIntro {
            title: &self.task.title,
            brief,
            status: self.status,
            age: Some(age.as_str()).filter(|age| !age.is_empty()),
            note: (!self.task.writable).then_some("Read only"),
            account: Some((&self.host, &account)),
        };
        intro.phone(ui, self.server);
    }

    pub(super) fn actions(&mut self, ui: &mut Ui) {
        if !matches!(self.status, TaskStatus::NeedsInput | TaskStatus::Working) {
            ui.add_space(10.);
            let enabled = self.enabled && self.task.writable;
            let toggle = ReviewAction::toggle(self.task.done);
            if toggle.button(ui, TOUCH, enabled).clicked() {
                self.event = Some(Event::Toggle);
            }
        }
        if self.task.undo {
            ui.add_space(6.);
            ui.horizontal_wrapped(|ui| {
                let changed = if self.task.done {
                    "Task marked as done"
                } else {
                    "Task reopened"
                };
                Words::Note.show(ui, TOUCH, changed);
                if button(ui, TOUCH, "Undo", ButtonStyle::Link, self.enabled).clicked() {
                    self.event = Some(Event::Undo);
                }
            });
        }
    }
}

impl Phone {
    /// The task whose page takes the place of the list, with its agent and
    /// the name of the computer that this agent works on.
    pub(super) fn reviewed(&self, ctx: &Context) -> Option<(LinkedTask, DeviceTask, String)> {
        if !matches!(self.project, Some(Project::Tasks)) {
            return None;
        }
        let task = LinkedTask::current(ctx, &self.task_feeds, self.personal_tasks.as_ref())?;
        let SessionLink { host, session } = &task.link;
        let agent = self.agents.task_agent(host, session)?.clone();
        let (_, name) = self.devices.iter().find(|(id, _)| id == host)?;
        let name = name.clone();
        Some((task, agent, name))
    }

    pub(super) fn show_linked_review(&mut self, ui: &mut Ui, frame: &eframe::Frame) -> bool {
        let Some((task, agent, host)) = self.reviewed(ui.ctx()) else {
            return false;
        };
        let link = &task.link;
        let same = self.contact.is_with(&link.host, &link.session);
        if self.contact.is_open() && !(same && agent.can_read) {
            self.leave_chat();
        }
        if self.active.as_ref() != Some(&link.host) {
            let Some(report) = self.agents.last_report(&link.host).cloned() else {
                return false;
            };
            self.select_device(link.host.clone(), report);
            self.project = Some(Project::Tasks);
        }
        if agent.can_read {
            self.open_conversation(&link.host, &link.session);
        }
        let status = if task.done {
            TaskStatus::Resolved
        } else {
            let active = self.chat.as_ref().filter(|chat| chat.task == link.session);
            let state = active
                .and_then(|chat| chat.state.as_deref())
                .unwrap_or(&agent.state);
            let pending = active
                .and_then(|chat| chat.pending.as_deref())
                .unwrap_or(&agent.pending);
            TaskStatus::linked(state, !pending.is_empty())
        };
        let enabled = !self.task_feeds.saving()
            && self.picture_upload.is_none()
            && self.picker.is_none()
            && (self.pending.is_none() || self.refresh_in_background);
        let mut pane = ReviewPane {
            server: self.agents.is_server(&task.link.host),
            task,
            host,
            agent,
            status,
            enabled,
            event: None,
        };
        pane.header(ui);
        if let Some(error) = self
            .task_feeds
            .error
            .as_deref()
            .or_else(|| self.personal_tasks.as_ref()?.save_error())
        {
            page_problem(ui, error);
        }
        if pane.is_readable() {
            self.conversation(ui, frame, Some(&mut pane));
        } else {
            let host = pane.task.link.host.clone();
            let host = Host::of(&self.devices, &self.agents, &host);
            unread(ui, host, &self.contact, Some(&mut pane));
        }
        let link = &pane.task.link;
        match pane.event {
            Some(Event::Agent) => {
                if self
                    .agents
                    .open_task_agent(link.host.clone(), link.session.clone())
                {
                    pane.task
                        .leave(ui.ctx(), self.personal_tasks.as_ref(), false);
                    self.leave_chat();
                    self.project = None;
                    self.new_session = false;
                }
            }
            Some(Event::Back | Event::Options) => {
                pane.task.leave(
                    ui.ctx(),
                    self.personal_tasks.as_ref(),
                    matches!(pane.event, Some(Event::Options)),
                );
                self.leave_chat();
            }
            Some(Event::Toggle | Event::Undo) => {
                let vault = Vault::new(self.store.clone());
                pane.task.toggle(
                    ui.ctx(),
                    &mut self.task_feeds,
                    self.personal_tasks.as_mut(),
                    matches!(pane.event, Some(Event::Undo)),
                    |data| vault.save(Record::PersonalTasks, data).is_ok(),
                );
            }
            None => {}
        }
        true
    }
}

/// What went wrong, over a page without margins of its own.
pub(super) fn page_problem(ui: &mut Ui, problem: &str) {
    let side = thread_side(ui.available_width()) as i8;
    let frame = Frame::NONE.inner_margin(Margin::symmetric(side, 6));
    frame.show(ui, |ui| Words::Problem.show(ui, TOUCH, problem));
}
