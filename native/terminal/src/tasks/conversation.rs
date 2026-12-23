//! The page of a task on this computer: its heading, and what someone can do
//! with it after the last answer.
use super::{
    Command, Density, PageView, Task, TaskPanel, TaskStatus, confirm_removal, egui, linked_agent,
    task_time, toggle_completion, wall_millis,
};
use togle_native_terminal::ui::{
    MenuItem, ReviewAction, TaskIntro, TaskPage, ToolbarIcon, menu, menu_divider, menu_heading,
    page::{SmallStyle, small_button},
    review_actions, task_age,
};

pub(crate) struct ReviewPane<'a> {
    pub(super) task: &'a Task,
    pub(super) panel: &'a mut TaskPanel,
    pub(super) view: PageView<'a>,
    pub(super) status: TaskStatus,
    pub(super) can_remove: bool,
    pub(super) command: Option<Command>,
    /// Someone wants to change its name.
    pub(super) renames: bool,
}

/// Only omit the first message from the thread when it is already visible
/// in the heading. Task notes can describe something else entirely.
fn heading_brief<'a>(notes: &'a str, opening: Option<&'a str>) -> (Option<&'a str>, bool) {
    let notes = notes.trim();
    let brief = (!notes.is_empty()).then_some(notes).or(opening);
    let shown = opening.is_some_and(|text| Some(text.trim()) == brief.map(str::trim));
    (brief, shown)
}

#[test]
fn task_notes_never_hide_a_different_first_message() {
    let first = Some("Show the draft");
    assert_eq!(
        heading_brief("  Due Monday  ", first),
        (Some("Due Monday"), false)
    );
    assert_eq!(heading_brief("Show the draft", first), (first, true));
    assert_eq!(heading_brief("  ", first), (first, true));
    assert_eq!(heading_brief("", None), (None, false));
    assert_eq!(heading_brief("Notes", None), (Some("Notes"), false));
}

impl ReviewPane<'_> {
    pub(crate) fn resolved(&self) -> bool {
        self.task.done
    }

    /// The agents of this task, and those that it can take.
    pub(super) fn links(&mut self, ui: &mut egui::Ui) {
        let task = self.task;
        let selected = self.panel.selected_session;
        let sessions = self.view.sources.local;
        let names = self.view.sources.names;
        let label = |session: &togle_session::Session| names.session(session).to_owned();
        let mut change = None;
        if !task.sessions.is_empty() {
            menu_heading(ui, "Linked sessions");
        }
        for id in &task.sessions {
            let session = linked_agent(*id, sessions);
            let caption = session.map_or_else(|| "Saved agent session".to_owned(), label);
            let row = MenuItem::new(&caption).checked(selected == Some(*id));
            if row.show(ui, session.is_some()) {
                self.panel.selected_session = Some(*id);
                self.panel.chosen = true;
                ui.ctx().request_repaint();
            }
        }
        for id in &task.sessions {
            let session = linked_agent(*id, sessions);
            let caption = session.map_or_else(|| "saved session".to_owned(), label);
            if MenuItem::new(&format!("Unlink {caption}")).show(ui, true) {
                change = Some((*id, false));
            }
        }
        let others = sessions
            .iter()
            .filter(|row| row.agent_item() && !task.sessions.contains(&row.id));
        for (index, session) in others.enumerate() {
            if index == 0 && !task.sessions.is_empty() {
                menu_divider(ui);
            }
            if MenuItem::new(&format!("Link {}", label(session))).show(ui, true) {
                change = Some((session.id, true));
            }
        }
        if let Some((id, link)) = change {
            self.command = Some(Command::Link(task.clone(), id, link));
        }
    }

    pub(crate) fn heading(
        &mut self,
        ui: &mut egui::Ui,
        page: TaskPage,
        brief: Option<&str>,
    ) -> bool {
        let task = self.task;
        let linked = !task.sessions.is_empty();
        let stamp = self.panel.status_stamps.get(&task.id);
        let age = task_age(task_time(task, stamp), wall_millis());
        let (brief, shown) = heading_brief(super::visible_notes(task), brief);
        let intro = TaskIntro {
            title: &task.title,
            brief,
            status: self.status,
            age: age.as_deref(),
            note: None,
            account: self
                .view
                .account
                .filter(|_| self.view.alone || page != TaskPage::Wide)
                .map(|account| ("This computer", account)),
        };
        intro.show(ui, page, |ui| {
            if linked {
                let more = ToolbarIcon::More.show(ui, Density::Desktop, false, "Linked sessions");
                menu(&more, |ui| self.links(ui));
            } else {
                self.renames |= ToolbarIcon::Edit
                    .show(ui, Density::Desktop, false, "Edit task")
                    .clicked();
            }
        });
        let agents = self.view.sources.local;
        if !linked && agents.iter().any(togle_session::Session::agent_item) {
            let label = "Link an agent session";
            let opener = small_button(ui, Density::Desktop, label, SmallStyle::Plain, true);
            menu(&opener, |ui| self.links(ui));
            ui.add_space(11.);
        }
        shown
    }

    /// An agent that works or waits needs an answer, not a decision.
    pub(crate) fn decides(&self) -> bool {
        !matches!(self.status, TaskStatus::Working | TaskStatus::NeedsInput)
    }

    pub(crate) fn actions(&mut self, ui: &mut egui::Ui) {
        if !self.decides() {
            return;
        }
        let task = self.task;
        let panel = &mut self.panel;
        if panel.confirm_remove && self.can_remove {
            self.command =
                confirm_removal(ui, task, &mut panel.confirm_remove).or(self.command.take());
            return;
        }
        let assigning = panel.assignments.contains_key(&task.id);
        let starts = self.view.can_start_agent && !task.done && task.sessions.is_empty();
        let mut assign = false;
        review_actions(ui, |ui| {
            let press = |ui: &mut egui::Ui, action: ReviewAction| {
                action.button(ui, Density::Desktop, true).clicked()
            };
            if press(ui, ReviewAction::toggle(task.done)) {
                self.command = Some(toggle_completion(task.clone()));
            }
            if assigning {
                assign = press(ui, ReviewAction::ReviewStart);
            } else if starts {
                assign = press(ui, ReviewAction::Start);
            }
            if task.sessions.is_empty() && self.can_remove && press(ui, ReviewAction::Remove) {
                panel.confirm_remove = true;
            }
        });
        if assign {
            let assignment = panel
                .assignments
                .entry(task.id)
                .or_insert_with(|| crate::quick_task::TaskAssignment::new(task.clone()));
            assignment.refresh_review(task.clone());
            panel.open_assignment = Some(task.id);
        }
    }
}
