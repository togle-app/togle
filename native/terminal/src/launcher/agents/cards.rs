use super::{
    Destination,
    editor::{Editor, Subject},
    model::{Card, Directory},
};
use crate::agent_group::list::{Counts, Heading, Mark, actions, project_frame};
use eframe::egui::{Align, Layout, Response, Ui, UiBuilder, vec2};
use std::collections::BTreeSet;
use togle_native_terminal::ui::{
    AgentMark, Density, Icon, MenuItem, SessionRow, SessionStatus,
    page::{SmallStyle, small_button},
    title_without_provider,
};
use togle_session::{AgentGroups, GroupChange, Provider, Session};

pub(super) struct List<'a, 's> {
    pub groups: &'a AgentGroups,
    pub drag: &'a mut super::drag::Drag,
    pub directory: &'a Directory<'s>,
    pub active: Option<u64>,
    pub now: u64,
    pub editable: bool,
    pub can_start: bool,
    /// The host can move a session here from its terminal.
    pub can_take_over: bool,
    pub folded: &'a mut BTreeSet<(String, bool)>,
    pub editor: &'a mut Option<Editor>,
    pub destination: &'a mut Option<Destination>,
    pub change: &'a mut Option<GroupChange>,
}

impl List<'_, '_> {
    pub fn device(&mut self, ui: &mut Ui, folded: &mut bool) -> bool {
        let (heading, start) = Heading {
            mark: Mark::Device(Icon::Computer),
            title: "This computer",
            subtitle: "",
            label: "This computer",
            folded: *folded,
            counts: if *folded {
                self.directory
                    .cards
                    .iter()
                    .flat_map(|card| &card.recent)
                    .map(|row| SessionStatus::from_local(row))
                    .collect()
            } else {
                Counts::default()
            },
            add: Some("New session"),
        }
        .show(ui);
        if heading.clicked() {
            *folded = !*folded;
        }
        if start {
            *self.destination = Some(Destination::New);
        }
        !*folded
    }

    pub fn card(&mut self, ui: &mut Ui, card: &Card<'_>, earlier: bool) {
        let key = (card.key.clone(), earlier);
        let rows = if earlier { &card.earlier } else { &card.recent };
        let active = rows.iter().any(|s| self.active == Some(s.id));
        ui.add_space(9.);
        ui.push_id(&key, |ui| {
            let preview = self.drag.preview(ui.id());
            let folded = self.folded.contains(&key) && !preview;
            let card_frame = project_frame(ui, active && folded).show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 2.;
                let unit = if rows.len() == 1 {
                    "session"
                } else {
                    "sessions"
                };
                let label = format!("{} · {} {unit}", card.name, rows.len());
                let path = card
                    .folder
                    .as_deref()
                    .and_then(|f| f.parent())
                    .map(|folder| folder.to_string_lossy());
                let subtitle = path.as_deref().unwrap_or_else(|| match card.key.as_str() {
                    "everyday" => "Not in a project",
                    "scheduled" => "Jobs that run by themselves",
                    key if key.starts_with("made:") => "Your group",
                    _ => "",
                });
                let counts = if earlier {
                    Counts::default()
                } else {
                    Counts::local(rows)
                };
                let add = (!earlier && self.editable && self.can_start && card.key != "scheduled")
                    .then(|| format!("New task in {}", card.name));
                let (button, start) = Heading {
                    mark: Mark::Group(&card.key),
                    title: &card.name,
                    subtitle,
                    label: &label,
                    folded,
                    counts,
                    add: add.as_deref(),
                }
                .show(ui);
                if button.clicked() && !self.folded.remove(&key) {
                    self.folded.insert(key.clone());
                }
                if start {
                    use crate::quick_task::{GroupPicker, GroupTarget};
                    let targets = self
                        .directory
                        .cards
                        .iter()
                        .filter(|g| g.key != "scheduled")
                        .map(|g| GroupTarget {
                            key: g.key.clone(),
                            name: g.name.clone(),
                            folder: g.folder.clone(),
                        })
                        .collect();
                    *self.destination = Some(Destination::Group(GroupPicker::new(
                        targets,
                        &card.key,
                        self.groups.version,
                    )));
                }
                if self.editable {
                    actions(&button, |ui| self.group_menu(ui, card));
                }
                let mut tooltip = card
                    .folder
                    .as_ref()
                    .map_or_else(|| card.name.clone(), |f| f.display().to_string());
                if counts.waiting + counts.working + counts.new > 0 {
                    tooltip.push_str(&format!(
                        "\n{} waiting, {} working, {} new",
                        counts.waiting, counts.working, counts.new
                    ));
                }
                if self.editable {
                    tooltip.push_str("\nRight-click or press Shift+F10 for group actions.");
                }
                button.on_hover_text(tooltip);
                if !self.folded.contains(&key) || preview {
                    if rows.is_empty() {
                        ui.weak("Drag a session here or use its menu.");
                    }
                    self.by_subject(ui, &card.key, rows, earlier);
                }
            });
            if self.editable
                && self.editor.is_none()
                && let Some(change) = self.drag.target(
                    ui,
                    &card_frame.response,
                    &card.key,
                    None,
                    self.directory,
                    self.groups,
                )
            {
                self.folded.remove(&key);
                *self.change = Some(change);
            }
        });
    }

    fn group_menu(&mut self, ui: &mut Ui, card: &Card<'_>) {
        if MenuItem::new("Rename group").show(ui, true) {
            *self.editor = Some(Editor::new(
                Subject::Group(card.key.clone()),
                card.name.clone(),
                self.groups.version,
            ));
        }
        if card.key.starts_with("made:") && MenuItem::new("Remove group").danger().show(ui, true) {
            *self.editor = Some(Editor::new(
                Subject::Remove(card.key.clone()),
                card.name.clone(),
                self.groups.version,
            ));
        }
    }

    pub fn session(&mut self, ui: &mut Ui, session: &Session) {
        let title = self.groups.title(session);
        let id = session.id;
        let label = self.directory.names.session(session);
        let active = self.active == Some(id);
        let status = SessionStatus::from_local(session);
        let agent = session.cli.as_ref();
        let provider = agent
            .map(|cli| cli.provider)
            .or_else(|| session.codex_profile.as_ref().map(|_| Provider::Codex));
        let profile = agent
            .map(|cli| cli.name.as_str())
            .or(session.codex_profile.as_deref());
        let profile = togle_native_terminal::ui::account_badge(profile, &title, provider);
        let program = session.program.as_ref();
        let mark = provider
            .map(AgentMark::from)
            .or_else(|| program.map(|program| AgentMark::of(&program.id, &program.name)));
        let subtitle = if session.sign_in {
            "Sign in"
        } else if self.directory.filtering
            || self
                .groups
                .placed
                .get(&id)
                .is_some_and(|group| *group != AgentGroups::home(session))
        {
            session
                .folder
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or_default()
        } else if let Some(program) = program {
            // A session without a task has the name of its agent already.
            if program.name == title {
                ""
            } else {
                &program.name
            }
        } else if provider.is_none() {
            "Terminal"
        } else {
            ""
        };
        let new = session.new_turn.is_some() && status == SessionStatus::Idle;
        let subtitle_new;
        let subtitle = if new {
            subtitle_new = if subtitle.is_empty() {
                "new".to_owned()
            } else {
                format!("{subtitle} · new")
            };
            &subtitle_new
        } else {
            subtitle
        };
        let row = SessionRow {
            title: title_without_provider(label, provider),
            subtitle,
            profile,
            mark,
            status,
            updated: session.updated_at,
            elsewhere: session.elsewhere(),
            button: self.can_take_over && session.can_move_here(),
        };
        ui.push_id(id, |ui| {
            let accessible;
            let label = if new {
                accessible = format!("{label} · new");
                &accessible
            } else {
                label
            };
            let main =
                row.show_with_actions(ui, Density::Desktop, active, self.now, label, self.editable);
            if self.editable
                && !self.directory.filtering
                && !self.groups.archived.contains(&id)
                && self.editor.is_none()
            {
                self.drag.row(&main, session, self.groups);
            }
            if main.clicked() {
                *self.destination = Some(Destination::Session(id));
            }
            if self.editable {
                actions(&main, |ui| self.session_menu(ui, session, &title));
            }
            if row.button && take_over(ui, &main) {
                *self.destination = Some(Destination::TakeOver(id));
            }
            // The page of a conversation from outside says how it goes on.
            let stopped = session.can_resume && session.ended && session.outside.is_none();
            if stopped && ui.small_button("Continue").clicked() {
                *self.destination = Some(Destination::Resume(id));
            }
        });
    }

    fn session_menu(&mut self, ui: &mut Ui, row: &Session, title: &str) {
        let session = row.id;
        let archived = self.groups.archived.contains(&session);
        if MenuItem::new("Rename session").show(ui, true) {
            *self.editor = Some(Editor::new(
                Subject::Session(session),
                title.into(),
                self.groups.version,
            ));
        }
        if !archived {
            ui.menu_button("Move to group", |ui| {
                let current = self.groups.group(row);
                let mut place = |group| *self.change = Some(GroupChange::Place { session, group });
                if self.groups.placed.contains_key(&session)
                    && MenuItem::new("Original group").show(ui, true)
                {
                    place(None);
                }
                for group in &self.directory.cards {
                    if MenuItem::new(&group.name).show(ui, current != group.key) {
                        place(Some(group.key.clone()));
                    }
                }
            });
        }
        let label = if archived {
            "Restore session"
        } else {
            "Archive session"
        };
        if MenuItem::new(label).show(ui, true) {
            *self.change = Some(GroupChange::Archive {
                session,
                archived: !archived,
            });
        }
    }
}

/// The button at the end of a row.
fn take_over(ui: &mut Ui, row: &Response) -> bool {
    let place = UiBuilder::new()
        .max_rect(row.rect.shrink2(vec2(10., 0.)))
        .layout(Layout::right_to_left(Align::Center));
    let mut place = ui.new_child(place);
    let style = SmallStyle::Plain;
    small_button(&mut place, Density::Desktop, "Take over", style, true).clicked()
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Context, Event, Key, Modifiers, RawInput};
    use std::cell::Cell;

    #[test]
    fn the_context_menu_uses_shift_at_the_key_press_and_does_not_activate_the_row() {
        let ctx = Context::default();
        let menu = Cell::new(false);
        let key = |modifiers| Event::Key {
            key: Key::F10,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        let frame = |events| {
            let _ = ctx.run(
                RawInput {
                    events,
                    modifiers: Modifiers::NONE,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let button = ui.button("group");
                        button.request_focus();
                        assert!(!button.clicked());
                        actions(&button, |ui| {
                            menu.set(true);
                            ui.label("Action");
                        });
                    });
                },
            );
        };
        frame(vec![]);
        frame(vec![key(Modifiers::CTRL | Modifiers::SHIFT)]);
        assert!(!menu.get());
        frame(vec![key(Modifiers::SHIFT)]);
        assert!(menu.replace(false));
        frame(vec![]);
        assert!(menu.get());
    }
}
