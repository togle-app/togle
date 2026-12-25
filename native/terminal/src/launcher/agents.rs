//! The Agents sidebar is independent of terminal ownership and drawing.
//! A failed preference edit cannot detach an existing terminal or stop a CLI.
mod cards;
mod drag;
mod editor;
mod folds;
mod model;
mod paired;
mod subjects;

use super::{chrome, refresh, usage::UsagePane};
use crate::agent_group::places::{self, Places, Report};
use crate::devices::{FilteredFolds, Scope};
use editor::{Dismiss, Editor, Subject};
use eframe::egui::{self, Align, Layout, RichText, Ui};
use model::Directory;
use std::{
    path::PathBuf,
    time::{Instant, SystemTime},
};
use togle_native_host::Client;
use togle_native_terminal::{
    theme::{palette, semibold},
    ui::{self, Density, SessionFilter, ToolbarIcon},
};
use togle_session::{Action, AgentGroups, GroupChange, Reply, Session};

#[derive(Default)]
pub(super) struct AgentList {
    groups: AgentGroups,
    groups_read: Option<(Instant, refresh::Pending)>,
    pub(super) names: ui::SessionNames,
    known: bool,
    editor: Option<Editor>,
    pending: Option<paired::Pending>,
    remote_problem: Option<String>,
    problem: Option<String>,
    folds: folds::Folds,
    saved: folds::Folds,
    file: Option<PathBuf>,
    last_selected: Option<u64>,
    places: Places<u64>,
    drag: drag::Drag,
    filtered: FilteredFolds,
}

pub(super) struct View<'a> {
    pub rows: &'a [Session],
    pub active: Option<u64>,
    pub can_start: bool,
    pub paired: &'a mut crate::devices::PairedSessions,
    pub filter: &'a mut SessionFilter,
    pub search: &'a mut String,
    pub usage: &'a mut UsagePane,
}

pub(super) enum Destination {
    Session(u64),
    Paired(crate::devices::PairedSelection),
    PairedGroup(crate::agent_group::paired::Target),
    /// Opens it with the question whether to end it in its terminal.
    TakeOver(u64),
    Settings,
    New,
    Group(crate::quick_task::GroupPicker),
    QuickTask,
}

/// What decides where the row of this agent stands.
fn standing(session: &Session) -> Report<u64> {
    Report {
        key: session.id,
        status: ui::SessionStatus::from_local(session),
        answer: session.new_turn,
        updated: session.updated_at,
    }
}

impl AgentList {
    pub(super) fn heading(&self, session: &Session) -> crate::session_header::Heading {
        let mut heading = crate::session_header::Heading::local(session, &self.groups, &self.names);
        if self.known && self.editor.is_none() && session.agent_item() {
            heading.archived = Some(self.groups.archived.contains(&session.id));
        }
        heading
    }

    pub(super) fn set_archived(&mut self, client: &mut Client, session: u64, archived: bool) {
        if self.known && self.editor.is_none() {
            self.save(
                client,
                self.groups.version,
                GroupChange::Archive { session, archived },
            );
        }
    }

    pub(super) fn editing(&self) -> bool {
        self.editor.is_some() || self.pending.is_some()
    }

    pub(super) fn reconnected(&mut self) {
        self.groups_read = None;
        self.known = false;
        self.groups = AgentGroups::default();
        self.drag = drag::Drag::default();
        if self.pending.take().is_some() && self.editor.is_none() {
            self.remote_problem =
                Some("The connection changed. Check the remote groups before retrying.".into());
        }
        self.names = ui::SessionNames::default();
        if let Some(editor) = &mut self.editor {
            editor.error =
                Some("The host reconnected. Review the list before saving changes.".into());
        }
    }

    pub(super) fn refresh(&mut self, client: &mut Client, rows: &[Session]) {
        self.refresh_groups(client);
        self.names = ui::SessionNames::local(rows, &self.groups);
    }

    /// Publish fresh session status immediately. Even if the next list arrives
    /// first, let the outstanding group read finish and use the newest rows.
    pub(super) fn observe(&mut self, rows: &[Session]) {
        self.names = ui::SessionNames::local(rows, &self.groups);
        self.groups_read
            .get_or_insert_with(|| (Instant::now(), refresh::Pending::default()));
    }

    pub(super) fn poll_groups(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
        rows: &[Session],
    ) {
        let Some((started, pending)) = &mut self.groups_read else {
            return;
        };
        if !client.supports_agent_groups() {
            self.groups_read = None;
            self.known = false;
            return;
        }
        let query = refresh::Query::AgentGroups(self.known.then_some(self.groups.version));
        let Some(reply) = pending.poll(ctx, client, *started, query) else {
            return;
        };
        self.groups_read = None;
        let updated = matches!(&reply, Ok(Reply::AgentGroups(_)));
        self.apply_groups(reply);
        if updated {
            self.names = ui::SessionNames::local(rows, &self.groups);
        }
    }

    fn refresh_groups(&mut self, client: &mut Client) {
        self.groups_read = None;
        if !client.supports_agent_groups() {
            self.known = false;
            return;
        }
        self.apply_groups(client.call(Action::AgentGroups {
            known: self.known.then_some(self.groups.version),
        }));
    }

    fn apply_groups(&mut self, reply: std::io::Result<Reply>) {
        match reply {
            Ok(Reply::Ok) if self.known => {}
            Ok(Reply::AgentGroups(groups)) => {
                self.groups = groups;
                self.known = true;
                self.problem = None;
            }
            fail => {
                self.known = false;
                self.problem = Some(error(fail));
            }
        }
    }

    fn save(&mut self, client: &mut Client, version: u64, change: GroupChange) {
        self.groups_read = None;
        let setting = matches!(change, GroupChange::SortSubjects { .. });
        match client.call(Action::ChangeAgentGroups { version, change }) {
            Ok(Reply::AgentGroups(groups)) => {
                self.groups = groups;
                self.known = true;
                self.problem = None;
                if !setting {
                    self.editor = None;
                    self.folds.local = false;
                }
            }
            fail => {
                let message = error(fail);
                self.refresh_groups(client);
                if !setting && let Some(editor) = &mut self.editor {
                    editor.error = Some(message);
                    editor.version = self.groups.version;
                } else {
                    self.problem = Some(message);
                }
            }
        }
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        client: &mut Client,
        view: View<'_>,
    ) -> Option<Destination> {
        let filtering = *view.filter != SessionFilter::All || !view.search.trim().is_empty();
        view.usage.refresh(ui.ctx(), client, view.paired, filtering);
        if view.usage.show(ui, client) {
            return None;
        }
        let p = palette(ui.visuals());
        let mut destination = None;
        ui.horizontal(|ui| {
            ui.label(RichText::new("Agents").font(semibold(14.)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if chrome::manage_devices(ui).clicked() {
                    destination = Some(Destination::Settings);
                }
                if client.supports_agent_usage()
                    && ToolbarIcon::Usage
                        .show(ui, Density::Desktop, false, "Agent usage")
                        .clicked()
                {
                    view.usage.active = true;
                }
            });
        });
        ui.add_space(11.);
        ui.separator();
        ui.add_space(9.);
        let button_width = (ui.available_width() - 8.) * 0.5;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 8.;
            ui.spacing_mut().button_padding.x = 5.;
            let first = if self.known {
                "New group"
            } else {
                "New session"
            };
            if crate::agent_group::list::new_button(ui, button_width, first, false).clicked()
                && self.pending.is_none()
            {
                if self.known {
                    self.editor = Some(Editor::new(
                        Subject::New,
                        String::new(),
                        self.groups.version,
                    ));
                } else {
                    destination = Some(Destination::New);
                }
            }
            if crate::agent_group::list::new_button(ui, button_width, "New task", true).clicked() {
                destination = Some(Destination::QuickTask);
            }
        });
        ui.add_space(4.);
        ui::search_field(
            ui,
            Density::Desktop,
            egui::TextEdit::singleline(view.search),
            "Search agents and sessions",
        );
        ui.add_space(4.);
        let now = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        if self.pending.is_some() && self.editor.is_none() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.weak("Moving session…");
            });
        }
        if let Some(message) = &self.remote_problem {
            ui.colored_label(p.danger, message);
            if ui.link("Dismiss").clicked() {
                self.remote_problem = None;
            }
        }
        if let Some(problem) = self.problem.clone() {
            ui.colored_label(p.danger, problem);
            if ui.button("Refresh groups").clicked() {
                self.refresh(client, view.rows);
            }
        }
        // Keep the original layout under the pointer while the host can
        // continue sorting other projects. Validate against fresh data on drop.
        let held = self.drag.begin_frame(ui.ctx());
        let groups = held.as_deref().unwrap_or(&self.groups);
        let version = groups.version;
        let agents = view.rows.iter().map(standing);
        self.places.follow(agents, places::aims(ui));
        let directory = Directory::build(
            view.rows,
            groups,
            &self.names,
            &self.places,
            *view.filter,
            view.search,
            now,
        );
        let active = view.active.filter(|_| !view.paired.in_use());
        if !filtering {
            if let Some(id) = active
                && active != self.last_selected
            {
                self.folds.reveal(&directory, id);
            }
            self.last_selected = active;
        }
        let mut counts = directory.counts;
        view.paired.counts(&mut counts, view.search, now);
        view.filter.show(ui, Density::Desktop, counts);
        self.filtered.follow(view.search, *view.filter);
        ui.add_space(9.);
        ui.separator();
        ui.add_space(5.);
        let mut change = None;
        let mut intent = None;
        let mut list = cards::List {
            drag: &mut self.drag,
            groups,
            directory: &directory,
            active,
            now,
            editable: self.known && self.pending.is_none(),
            can_start: view.can_start,
            can_take_over: client.supports_take_over(),
            folded: &mut self.folds.groups,
            editor: &mut self.editor,
            destination: &mut destination,
            change: &mut change,
        };
        let width = ui.available_width();
        egui::ScrollArea::vertical()
            .id_salt(("native-agent-cards", directory.filtering))
            .auto_shrink([false, false])
            .show(&mut super::usage::beside_bar(ui), |ui| {
                ui.set_max_width(width);
                if directory.filtering {
                    if !directory.matches.is_empty() {
                        if list.device(ui, &mut self.filtered.local) {
                            for row in &directory.matches {
                                list.session(ui, row);
                            }
                        }
                    } else if counts[*view.filter as usize] == 0 {
                        ui.weak("No matching sessions.");
                    }
                } else if list.device(ui, &mut self.folds.local) {
                    view.usage.local(ui, client);
                    if directory.cards.is_empty() {
                        ui.weak("No sessions yet. Start a task to see it here.");
                    }
                    for card in &directory.cards {
                        if !card.recent.is_empty() || card.key.starts_with("made:") {
                            list.card(ui, card, false);
                        }
                    }
                    let earlier = directory
                        .cards
                        .iter()
                        .map(|c| c.earlier.len())
                        .sum::<usize>();
                    if earlier > 0 {
                        ui.add_space(8.);
                        let unit = if earlier == 1 { "task" } else { "tasks" };
                        let label = RichText::new(format!("Earlier · {earlier} {unit}"))
                            .size(12.)
                            .color(p.muted);
                        if ui.link(label).clicked() {
                            self.folds.earlier = !self.folds.earlier;
                        }
                        if self.folds.earlier {
                            for card in &directory.cards {
                                if !card.earlier.is_empty() {
                                    list.card(ui, card, true);
                                }
                            }
                        }
                    }
                    if !directory.archived.is_empty() {
                        if ui
                            .link(format!("Archived · {}", directory.archived.len()))
                            .clicked()
                        {
                            self.folds.archived = !self.folds.archived;
                        }
                        if self.folds.archived {
                            for row in &directory.archived {
                                list.session(ui, row);
                            }
                        }
                    }
                }
                if let Some(selection) = view.paired.directory(
                    ui,
                    Scope {
                        search: view.search,
                        filter: *view.filter,
                        folds: &mut self.filtered,
                    },
                    now,
                    &mut intent,
                    &mut self.folds.devices,
                    |ui, id| view.usage.paired(ui, id, now),
                ) {
                    *list.destination = Some(Destination::Paired(selection));
                }
            });
        if let Some(action) = intent {
            destination = self.receive_group_action(client, action);
        }
        if let Some(change) = change {
            if let Some(observed) = held {
                self.refresh_groups(client);
                if self.known && drag::compatible(&observed, &self.groups, view.rows, &change) {
                    self.save(client, self.groups.version, change);
                } else if self.known {
                    self.problem = Some(
                        "The agent or destination changed. Check the list and drag again.".into(),
                    );
                }
            } else {
                self.save(client, version, change);
            }
        }
        if let Some(editor) = &mut self.editor {
            let version = editor.version;
            match editor.show(ui.ctx(), self.pending.is_some()) {
                Some(Dismiss::Remote(target, change)) => self.edit_remote(client, target, change),
                Some(Dismiss::Save(change)) => self.save(client, version, change),
                Some(Dismiss::Cancel) => self.editor = None,
                None => {}
            }
        }
        if self.groups.version != version {
            self.names = ui::SessionNames::local(view.rows, &self.groups);
        }
        self.remember_folds();
        destination
    }
}

fn error(failed: std::io::Result<Reply>) -> String {
    match failed {
        Ok(Reply::Error(message)) => message,
        _ => "Could not confirm agent groups on this computer.".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_updates_share_one_group_read_until_reconnect() {
        let mut list = AgentList::default();
        list.observe(&[]);
        let started = Instant::now() + std::time::Duration::from_secs(1);
        list.groups_read.as_mut().unwrap().0 = started;
        list.observe(&[]);
        assert_eq!(list.groups_read.as_ref().unwrap().0, started);
        list.reconnected();
        assert!(list.groups_read.is_none());
    }

    #[test]
    fn unchanged_groups_retain_the_cached_version() {
        let mut list = AgentList::default();
        let groups = AgentGroups {
            version: 42,
            ..Default::default()
        };
        list.apply_groups(Ok(Reply::AgentGroups(groups)));
        list.apply_groups(Ok(Reply::Ok));
        assert!(list.known);
        assert_eq!(list.groups.version, 42);
        assert!(list.problem.is_none());
    }
}
