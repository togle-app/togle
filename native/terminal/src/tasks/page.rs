//! The page beside the list of tasks. A task with an agent shows its terminal,
//! ready to type into. A button in its bar turns to the conversation and back.
use super::{
    AgentScreen, AgentTarget, Command, PageView, SaveKind, SessionSources, SharedTask, Shows, Task,
    TaskPanel, TaskStatus, TaskTarget, Visit, account_label, confirm_removal,
    conversation::ReviewPane, linked_agent, review, task_status, toggle_completion,
};
use crate::devices::{PairedSelection, PairedSessions};
use eframe::egui;
use togle_native_host::Client;
use togle_native_terminal::ui::{
    self as components, Density, Listed, PageBar, StartPane, TaskIntro, TaskPage, TaskToolbar,
    ToolbarEvent, ToolbarIcon,
    page::{ButtonStyle, Field, Words, actions, button},
    task_details,
};
use togle_session::AgentProfile;

/// What someone asked for on the page of a task.
#[derive(Default)]
pub(super) struct Asked {
    pub command: Option<Command>,
    pub open: Option<AgentTarget>,
}

/// Draws the agent's terminal below the bar, which comes later.
fn terminal(
    ui: &mut egui::Ui,
    client: &mut Client,
    paired: &mut PairedSessions,
    screen: &mut dyn AgentScreen,
    visit: &Visit<'_>,
) -> Shows {
    let mut place = ui.available_rect_before_wrap();
    place.min.y += PageBar::height(place.width());
    let builder = egui::UiBuilder::new()
        .id_salt("task-terminal")
        .max_rect(place - components::PANE_MARGIN);
    let mut page = ui.new_child(builder);
    page.reset_style();
    screen.show(&mut page, client, paired, visit)
}

impl TaskPanel {
    pub(super) fn page(
        &mut self,
        ui: &mut egui::Ui,
        client: &mut Client,
        profiles: &[&AgentProfile],
        sources: &mut SessionSources<'_>,
        alone: bool,
        screen: &mut dyn AgentScreen,
    ) -> Asked {
        if let Some((host, id)) = self.selected_shared.clone() {
            self.close_chat();
            let mut rows = self.shared.iter();
            let row = rows.find(|task| task.host == host && task.id == id);
            if let Some(task) = row.cloned() {
                return self.shared_page(ui, client, &task, sources, alone, screen);
            }
        }
        let mut tasks = self.tasks.iter();
        let task = tasks.find(|task| Some(task.id) == self.selected);
        if let Some(task) = task.cloned().or_else(|| self.draft.clone()) {
            return self.local_page(ui, client, task, profiles, sources, alone, screen);
        }
        self.close_chat();
        self.empty_page(ui);
        Asked::default()
    }

    /// The page of a task on a paired device.
    fn shared_page(
        &mut self,
        ui: &mut egui::Ui,
        client: &mut Client,
        task: &SharedTask,
        sources: &mut SessionSources<'_>,
        alone: bool,
        screen: &mut dyn AgentScreen,
    ) -> Asked {
        let mut asked = Asked::default();
        let (host, id) = (&task.host, task.id);
        let agent = task.agent.as_ref();
        let key = agent.map(|(session, _)| session.to_string());
        let selection = |key: &String| PairedSelection::Open(host.clone(), key.clone());
        let target = key.as_ref().map(selection).map(AgentTarget::Shared);
        let done = task.activity.status == TaskStatus::Resolved;
        let runs = |paired: &PairedSessions| key.as_ref().is_some_and(|k| paired.runs(host, k));
        let reads = self.reads_conversation(&task.key(), done && !runs(sources.paired));
        let shown = self.agent_screen(
            ui,
            client,
            sources.paired,
            screen,
            (&task.key(), done),
            target.as_ref().filter(|_| !reads),
        );
        let turns = shown
            || reads
                && key
                    .as_ref()
                    .is_some_and(|key| sources.paired.can_run(host, key));
        let pager = (!alone)
            .then(|| self.review_pager(&task.key(), sources.local))
            .flatten();
        let mut linked = self.paired.conversation(host, id, sources.paired, alone);
        let bar = TaskToolbar {
            title: &task.title,
            alone,
            account: agent.map(|(_, account)| (task.name.as_str(), account.as_str())),
            terminal: shown.then_some(task.activity.status),
            opens_agent: agent.is_some()
                && linked
                    .as_ref()
                    .is_none_or(|review| review.can_open(sources.paired)),
            reads: turns.then_some(!shown),
            done,
            can_mark: linked.as_ref().is_some_and(|review| review.can_mark()),
            pager: pager.as_ref().map(review::Pager::shown),
        };
        let (mut opens, mut next, mut face) = (false, None, None);
        match bar.show(ui) {
            Some(ToolbarEvent::Back) => {
                self.review_on_narrow = false;
                ui.ctx().request_repaint();
            }
            Some(ToolbarEvent::Toggle) => {
                if let Some(view) = linked.as_mut() {
                    view.toggle(ui, client);
                }
            }
            Some(ToolbarEvent::OpenAgent) => opens = true,
            Some(ToolbarEvent::Read(reads)) => face = Some(reads),
            Some(turn) => next = pager.and_then(|pager| pager.target(turn)),
            None => {}
        }
        if shown {
            // The terminal has the rest of the page.
        } else if let Some(view) = linked {
            opens |= view.show(ui, client, sources.paired);
        } else {
            let place = egui::Id::new(("shared-task", host, id));
            let lapsed = self.paired.lapsed(host);
            asked.open = task_details(ui, place, |ui| {
                if lapsed {
                    task.intro(ui, alone);
                    return None;
                }
                ui.reset_style();
                self.paired
                    .review(ui, client, host, id, sources.paired)
                    .map(AgentTarget::Shared)
            });
        }
        if opens {
            asked.open = target;
        }
        self.turn_to(ui, task.key(), face);
        self.turn(ui, next);
        asked
    }

    /// Shows the terminal of an agent. False when the page has to show
    /// something else.
    fn agent_screen(
        &mut self,
        ui: &mut egui::Ui,
        client: &mut Client,
        paired: &mut PairedSessions,
        screen: &mut dyn AgentScreen,
        (task, done): (&TaskTarget, bool),
        agent: Option<&AgentTarget>,
    ) -> bool {
        let Some(agent) = agent else { return false };
        let visit = Visit {
            agent,
            chosen: std::mem::take(&mut self.chosen),
            opens: self.opens_agent(task, done),
        };
        let shows = terminal(ui, client, paired, screen, &visit);
        self.turn_to(ui, task.clone(), (shows == Shows::Read).then_some(true));
        shows != Shows::Nothing
    }

    fn turn_to(&mut self, ui: &egui::Ui, task: TaskTarget, reads: Option<bool>) {
        if let Some(reads) = reads {
            self.turn_face(task, reads);
            ui.ctx().request_repaint();
        }
    }

    /// Goes to another task. This frame still shows the last one, so the page
    /// never goes blank between them.
    fn turn(&mut self, ui: &egui::Ui, next: Option<TaskTarget>) {
        if let Some(next) = next {
            self.close_chat();
            self.select_target(next);
            ui.ctx().request_repaint();
        }
    }

    /// The page of a task on this computer.
    #[allow(clippy::too_many_arguments)]
    fn local_page(
        &mut self,
        ui: &mut egui::Ui,
        client: &mut Client,
        task: Task,
        profiles: &[&AgentProfile],
        sources: &mut SessionSources<'_>,
        alone: bool,
        screen: &mut dyn AgentScreen,
    ) -> Asked {
        let mut asked = Asked::default();
        let sessions = sources.local;
        self.selected_session = self.linked_session(&task, sessions);
        let session = self
            .selected_session
            .and_then(|id| linked_agent(id, sessions));
        let account = session.map(|session| account_label(session, profiles));
        let target = session.map(|session| AgentTarget::Local(session.id));
        let key = TaskTarget::Local(task.id);
        // A scheduled run has no terminal, only what it said.
        let types = session.is_some_and(|session| session.background_job.is_none());
        let runs = session.is_some_and(togle_session::Session::opens_terminal);
        let reads = self.reads_conversation(&key, task.done && !runs);
        let shown = self.agent_screen(
            ui,
            client,
            sources.paired,
            screen,
            (&key, task.done),
            target
                .as_ref()
                .filter(|_| types && !reads && self.draft.is_none()),
        );
        let pager = (!alone)
            .then(|| self.review_pager(&key, sessions))
            .flatten();
        let status = task_status(&task, sessions);
        let bar = TaskToolbar {
            title: &task.title,
            alone,
            account: account
                .as_ref()
                .map(|account| ("This computer", account.as_str())),
            terminal: shown.then_some(status),
            opens_agent: target.is_some(),
            reads: (types && self.draft.is_none()).then_some(!shown),
            done: task.done,
            can_mark: self.draft.is_none() && self.open_assignment.is_none(),
            pager: pager.as_ref().map(review::Pager::shown),
        };
        let view = PageView {
            sources,
            can_start_agent: !profiles.is_empty(),
            alone,
            account: account.as_deref(),
        };
        let mut pane = ReviewPane {
            task: &task,
            status,
            panel: self,
            view,
            can_remove: client.supports_task_removal(),
            command: None,
            renames: false,
        };
        let event = bar.show_with(ui, |ui| {
            if shown {
                let more = ToolbarIcon::More.show(ui, Density::Desktop, false, "Linked sessions");
                components::menu(&more, |ui| pane.links(ui));
            }
        });
        let (mut command, mut next, mut face) = (pane.command, None, None);
        match event {
            Some(ToolbarEvent::Back) => {
                self.review_on_narrow = false;
                ui.ctx().request_repaint();
            }
            Some(ToolbarEvent::OpenAgent) => asked.open = target,
            Some(ToolbarEvent::Toggle) => command = Some(toggle_completion(task.clone())),
            Some(ToolbarEvent::Read(reads)) => face = Some(reads),
            Some(turn) => next = pager.and_then(|pager| pager.target(turn)),
            None => {}
        }
        if !shown {
            command = self.review(ui, task, client, view).or(command);
        } else if self.chat.as_ref().map(|(id, _)| *id) != self.selected_session {
            self.close_chat();
        }
        self.turn_to(ui, key, face);
        self.turn(ui, next);
        asked.command = command;
        asked
    }

    fn empty_page(&mut self, ui: &mut egui::Ui) {
        let empty = self.listed && self.tasks.is_empty() && self.shared.is_empty();
        let pane = StartPane {
            listed: Listed::Tasks,
            title: if empty {
                "What would you like to do?"
            } else {
                "Choose a task"
            },
            text: if empty {
                "Keep a task here or start one with an agent."
            } else {
                "Select a task to open its agent."
            },
            action: Some("Start with an agent"),
        };
        if pane.show(ui) {
            self.start_agent = Some(self.title.trim().to_owned());
        }
    }

    fn review(
        &mut self,
        ui: &mut egui::Ui,
        task: Task,
        client: &mut Client,
        view: PageView<'_>,
    ) -> Option<Command> {
        if self.draft.is_some() {
            return self.edit(ui, client);
        }
        let sessions = view.sources.local;
        let session = self
            .selected_session
            .and_then(|id| linked_agent(id, sessions));
        if self.chat.as_ref().map(|(id, _)| *id) != session.map(|session| session.id) {
            self.close_chat();
            self.chat = session.map(|session| {
                let mut chat = crate::chat::ChatPanel::new(session.terminal_history());
                if let Some(input) = self.chat_input.remove(&session.id) {
                    chat.restore_unfinished_input(input);
                }
                (session.id, chat)
            });
        }

        let mut active = self.chat.take();
        let mut in_sight = None;
        let mut pane = ReviewPane {
            task: &task,
            status: task_status(&task, sessions),
            panel: self,
            view,
            can_remove: client.supports_task_removal(),
            command: None,
            renames: false,
        };
        if let Some((id, chat)) = &mut active
            && let Some(original) = session
        {
            in_sight = Some(*id);
            chat.refresh(ui.ctx(), client, original);
            ui.push_id(("task-chat", task.id, *id), |ui| {
                chat.show(ui, client, original, Some(&mut pane))
            });
        } else {
            let page = TaskPage::of(ui.available_width());
            let id = egui::Id::new(("task-details", task.id));
            task_details(ui, id, |ui| {
                pane.heading(ui, page, None);
                if !task.sessions.is_empty() {
                    let text = "This session is unavailable. Your task is still here.";
                    Words::Note.show(ui, Density::Desktop, text);
                }
                pane.actions(ui);
            });
        }
        let (command, renames) = (pane.command, pane.renames);
        self.chat = active;
        self.in_sight = in_sight;
        if renames {
            self.draft = Some(task);
            self.error = None;
        }
        command
    }

    /// The name and the notes of a task while someone changes them.
    fn edit(&mut self, ui: &mut egui::Ui, client: &mut Client) -> Option<Command> {
        let draft = self.draft.as_mut()?;
        let can_remove = client.supports_task_removal();
        let (mut command, mut cancel) = (None, false);
        let id = egui::Id::new(("task-edit", draft.id));
        task_details(ui, id, |ui| {
            ui.spacing_mut().item_spacing.y = 10.;
            let name = Field::line("Task name", "", 2_000);
            let name = name.show(ui, Density::Desktop, &mut draft.title);
            if ui.data_mut(|data| !data.get_temp_mut_or_default::<bool>(id).to_owned()) {
                name.request_focus();
            }
            ui.data_mut(|data| data.insert_temp(id, true));
            let enter = name.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
            let notes = Field::text("Notes", "Optional", 8_000, 3);
            notes.show(ui, Density::Desktop, &mut draft.notes);
            cancel =
                ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
            if self.confirm_remove && can_remove {
                command = confirm_removal(ui, draft, &mut self.confirm_remove);
                return;
            }
            actions(ui, Density::Desktop, |ui| {
                let valid = !draft.title.trim().is_empty();
                let save = button(ui, Density::Desktop, "Save", ButtonStyle::Primary, valid);
                if valid && (save.clicked() || enter) {
                    command = Some(Command::Save(draft.clone(), SaveKind::Edit));
                }
                let plain = ButtonStyle::Secondary;
                cancel |= button(ui, Density::Desktop, "Cancel", plain, true).clicked();
                if can_remove && button(ui, Density::Desktop, "Remove", plain, true).clicked() {
                    self.confirm_remove = true;
                }
            });
        });
        if cancel || command.is_some() {
            ui.data_mut(|data| data.remove::<bool>(id));
        }
        if cancel {
            self.draft = None;
            self.confirm_remove = false;
            self.error = None;
        }
        command
    }
}

impl SharedTask {
    /// What was known about the task before its device had to answer again.
    fn intro(&self, ui: &mut egui::Ui, alone: bool) {
        let page = TaskPage::of(ui.clip_rect().width());
        let names = self.agent.as_ref();
        let intro = TaskIntro {
            title: &self.title,
            brief: None,
            status: self.activity.status,
            age: None,
            note: Some("Refreshing…"),
            account: names
                .filter(|_| alone || page != TaskPage::Wide)
                .map(|(_, account)| (self.name.as_str(), account.as_str())),
        };
        intro.show(ui, page, |_| ());
    }
}
