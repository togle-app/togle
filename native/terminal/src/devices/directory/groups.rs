//! Keep group presentation separate from session selection. Old hosts only
//! report folder labels. A new host can disambiguate equal project names.
use super::{Heading, Mark, SessionNames, SessionRow, SharedSession, status};
use crate::agent_group::{
    list::{actions, project_frame},
    paired::{Intent, Target},
    shared,
};
use eframe::egui::Ui;
use std::collections::{BTreeMap, BTreeSet};
use togle_native_terminal::ui::{self, Density};
use togle_session::SharedGroupKind;

struct Section<'a> {
    key: String,
    name: &'a str,
    kind: SharedGroupKind,
    rows: Vec<&'a SharedSession>,
}

fn sections<'a>(rows: &[&'a SharedSession]) -> Vec<Section<'a>> {
    let mut groups = BTreeMap::new();
    for &row in rows {
        let (key, name) = shared(row);
        let kind = row
            .group
            .as_ref()
            .map(|s| s.kind)
            .unwrap_or(if row.folder.is_empty() {
                SharedGroupKind::Everyday
            } else {
                SharedGroupKind::Project
            });
        groups
            .entry(key.clone())
            .or_insert_with(|| Section {
                key,
                name,
                kind,
                rows: Vec::new(),
            })
            .rows
            .push(row);
    }
    let mut result = groups.into_values().collect::<Vec<_>>();
    result.sort_by_cached_key(|g| {
        (
            match g.kind {
                SharedGroupKind::Custom => 0,
                SharedGroupKind::Everyday => 1,
                SharedGroupKind::Project => 2,
            },
            g.name.to_lowercase(),
        )
    });
    result
}

pub(super) struct List<'a> {
    pub host: &'a str,
    pub targets: &'a [Target],
    pub active: Option<&'a str>,
    pub names: &'a SessionNames,
    pub wall: u64,
    pub folded: &'a BTreeSet<String>,
}

impl List<'_> {
    pub fn show(
        &self,
        ui: &mut Ui,
        rows: &[&SharedSession],
        filtering: bool,
        intent: &mut Option<Intent>,
    ) -> (Option<String>, Option<String>) {
        let mut opened = None;
        let mut toggle = None;
        if filtering {
            for &row in rows {
                if self.row(ui, row, true, intent) {
                    opened = Some(row.key.clone());
                }
            }
        } else {
            for group in sections(rows) {
                let folded = self.folded.contains(&group.key);
                let active = group
                    .rows
                    .iter()
                    .any(|row| self.active == Some(row.key.as_str()));
                ui.add_space(8.);
                ui.push_id(&group.key, |ui| {
                    project_frame(ui, folded && active).show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.spacing_mut().item_spacing.y = 2.;
                        let subtitle = match group.kind {
                            SharedGroupKind::Custom => "Your group",
                            SharedGroupKind::Everyday => "Not in a project",
                            SharedGroupKind::Project => "Shared folder",
                        };
                        let unit = if group.rows.len() == 1 {
                            "session"
                        } else {
                            "sessions"
                        };
                        let target = group
                            .rows
                            .first()
                            .and_then(|r| r.group.as_ref())
                            .and_then(|g| self.targets.iter().find(|t| t.group == *g));
                        let title = target
                            .map(|t| t.label(self.targets))
                            .unwrap_or_else(|| group.name.to_owned());
                        let add = target
                            .filter(|t| t.start)
                            .map(|_| format!("New task in {title} on {}", self.host));
                        let (heading, launch) = Heading {
                            mark: Mark::Group(&group.key),
                            title: &title,
                            subtitle,
                            folded,
                            add: add.as_deref(),
                            label: &format!(
                                "{} · {} {unit} on {}",
                                title,
                                group.rows.len(),
                                self.host
                            ),
                            counts: group.rows.iter().map(|row| status(row)).collect(),
                        }
                        .show(ui);
                        if heading.clicked() {
                            toggle = Some(group.key.clone());
                        }
                        if launch && let Some(target) = target.filter(|t| t.start) {
                            *intent = Some(Intent::Launch(target.clone()));
                        }
                        if let Some(target) = target.filter(|t| t.edit) {
                            actions(&heading, |ui| {
                                if ui::MenuItem::new("Rename group").show(ui, true) {
                                    *intent = Some(Intent::Rename(target.clone()));
                                }
                                let remove = ui::MenuItem::new("Remove group").danger();
                                if target.group.kind == SharedGroupKind::Custom
                                    && remove.show(ui, true)
                                {
                                    *intent = Some(Intent::Remove(target.clone()));
                                }
                            });
                            heading.on_hover_text(format!(
                                "{title} on {}\nRight-click or press Shift+F10 for group actions.",
                                self.host
                            ));
                        }
                        if !folded {
                            for row in group.rows {
                                if self.row(
                                    ui,
                                    row,
                                    group.kind != SharedGroupKind::Project
                                        || group.name != row.folder,
                                    intent,
                                ) {
                                    opened = Some(row.key.clone());
                                }
                            }
                        }
                    });
                });
            }
        }
        (opened, toggle)
    }

    fn row(
        &self,
        ui: &mut Ui,
        row: &SharedSession,
        folder: bool,
        intent: &mut Option<Intent>,
    ) -> bool {
        let source = row.group.as_ref().and_then(|group| {
            if self.targets.len() < 2 || !self.targets.iter().any(|t| t.group == *group) {
                return None;
            }
            Some((row.key.parse::<u64>().ok()?, group.member))
        });
        let title = self.names.display(&row.key, &row.title);
        let provider = ui::provider_for(&row.agent);
        let selected = self.active == Some(row.key.as_str());
        let item = SessionRow {
            title: ui::title_without_provider(title, provider),
            subtitle: if folder { &row.folder } else { "" },
            profile: ui::account_badge(row.profile_label.as_deref(), title, provider),
            mark: ui::AgentMark::reported(&row.agent),
            status: status(row),
            updated: row.updated_at,
            elsewhere: row.elsewhere,
            button: false,
        };
        let label = format!("{title} on {}", self.host);
        let button = ui
            .push_id(&row.key, |ui| {
                ui.add_enabled_ui(row.can_read || row.terminal, |ui| {
                    item.show_with_actions(
                        ui,
                        Density::Desktop,
                        selected,
                        self.wall,
                        &label,
                        source.is_some(),
                    )
                })
                .inner
            })
            .inner;
        if let Some((session, current)) = source
            && button.enabled()
        {
            actions(&button, |ui| {
                for target in self
                    .targets
                    .iter()
                    .filter(|target| target.group.member != current)
                {
                    let label = format!("Move to {}", target.label(self.targets));
                    if ui::MenuItem::new(&label).show(ui, true) {
                        *intent = Some(Intent::Move(target.clone(), session));
                    }
                }
            });
        }
        button.clicked() && !selected
    }
}

#[cfg(test)]
mod interaction;

#[cfg(test)]
mod tests {
    use super::*;
    use togle_session::SharedAgentGroup;

    pub(super) fn sample(id: u64) -> SharedSession {
        serde_json::from_value(serde_json::json!({
            "key":id.to_string(),"agent":"claude","title":"Same title","folder":"same",
            "state":"working","can_read":true
        }))
        .unwrap()
    }

    #[test]
    fn a_host_groups_only_declared_members_and_keeps_legacy_rows_separate() {
        let mut one = sample(1);
        let mut two = sample(2);
        let mut three = sample(3);
        let plain = sample(4);
        let old = sample(5);
        let group = |member| {
            Some(SharedAgentGroup {
                member,
                name: "same".into(),
                kind: SharedGroupKind::Project,
            })
        };
        one.group = group(1);
        two.group = group(2);
        three.group = group(1);
        let sections = sections(&[&one, &two, &three, &plain, &old]);
        assert_eq!(sections.len(), 3);
        let keys = |section: &Section<'_>| {
            section
                .rows
                .iter()
                .map(|r| r.key.clone())
                .collect::<Vec<_>>()
        };
        assert!(sections.iter().any(|section| keys(section) == ["1", "3"]));
        assert!(sections.iter().any(|section| keys(section) == ["2"]));
        assert!(sections.iter().any(|section| keys(section) == ["4", "5"]));
        assert_eq!(
            sections
                .iter()
                .map(|s| s.key.as_str())
                .collect::<BTreeSet<_>>()
                .len(),
            3
        );
    }
}
