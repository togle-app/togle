//! A section preserves the card's existing priority order. Only repeated
//! labels become headings, independently for recent and earlier sessions.
use super::{AgentList, cards::List};
use crate::agent_group::list::{Counts, SubjectHeading};
use eframe::egui::Ui;
use std::collections::BTreeMap;
use togle_native_host::Client;
use togle_session::{AgentGroups, GroupChange, Session};

impl AgentList {
    pub(in crate::launcher) fn sorting_preference(
        &mut self,
        ui: &mut Ui,
        client: &mut Client,
        context: Option<&str>,
    ) {
        if !self.known {
            return;
        }
        let current = &self.groups.subjects;
        let connected = context.is_some_and(|id| !id.is_empty());
        let mut on = current.enabled;
        let stale = on && context != current.connection.as_deref();
        ui.separator();
        let change = ui.add_enabled(
            connected || on,
            eframe::egui::Checkbox::new(&mut on, "Sort tasks by subject"),
        );
        ui.weak("The AI account above receives local task names, project folder names and the start of confirmed opening questions to group related work. Manual moves take priority.");
        if stale {
            ui.label("Sorting is paused. Turn it off and back on to use this account.");
        } else if !connected {
            ui.label("Connect an AI account to enable sorting.");
        }
        if change.changed() {
            let change = GroupChange::SortSubjects {
                context: on.then_some(context).flatten().map(String::from),
            };
            // A rename in another window may have advanced the list version
            // since Settings was drawn. Refresh that version without overriding
            // a separate change to sorting or a pending name edit.
            let observed = (current.enabled, current.connection.clone());
            self.refresh_groups(client);
            let latest = &self.groups.subjects;
            if self.known && observed == (latest.enabled, latest.connection.clone()) {
                self.save(client, self.groups.version, change);
            } else if self.known {
                self.problem =
                    Some("Sorting changed in another window. Review the current setting.".into());
            }
        }
        if let Some(reason) = &self.problem {
            ui.colored_label(ui.visuals().error_fg_color, reason);
        }
    }
}

#[derive(Default)]
struct Sections<'s> {
    loose: Vec<&'s Session>,
    headings: BTreeMap<String, (String, Vec<&'s Session>)>,
}

impl<'s> Sections<'s> {
    fn build(rows: &[&'s Session], groups: &AgentGroups) -> Self {
        let mut sections = Self::default();
        for &row in rows {
            if let Some(name) = groups.subject(row) {
                sections
                    .headings
                    .entry(name.to_lowercase())
                    .or_insert_with(|| (name.to_owned(), Vec::new()))
                    .1
                    .push(row);
            }
        }
        sections.headings.retain(|_, (_, rows)| rows.len() > 1);
        for &row in rows {
            if groups
                .subject(row)
                .is_none_or(|s| !sections.headings.contains_key(&s.to_lowercase()))
            {
                sections.loose.push(row);
            }
        }
        sections
    }
}

impl List<'_, '_> {
    pub(super) fn by_subject(
        &mut self,
        ui: &mut Ui,
        group: &str,
        rows: &[&Session],
        earlier: bool,
    ) {
        let sections = Sections::build(rows, self.groups);
        for row in sections.loose {
            self.session(ui, row);
        }
        for (key, (name, rows)) in sections.headings {
            ui.add_space(4.);
            ui.push_id(("subject", key), |ui| {
                let folded = self.groups.subjects.folded(group, &name, earlier)
                    && !self.drag.preview(ui.id());
                let body = ui.scope(|ui| {
                    let response = SubjectHeading {
                        name: &name,
                        size: rows.len(),
                        folded,
                        selected: rows.iter().any(|r| Some(r.id) == self.active),
                        counts: if folded && !earlier {
                            Counts::local(&rows)
                        } else {
                            Counts::default()
                        },
                    }
                    .show(ui);
                    if response.clicked() && self.editable {
                        *self.change = Some(GroupChange::FoldSubject {
                            group: group.into(),
                            subject: name.clone(),
                            earlier,
                            folded: !folded,
                        });
                    }
                    if !folded {
                        for row in &rows {
                            self.session(ui, row);
                        }
                    }
                });
                if self.editable
                    && self.editor.is_none()
                    && let Some(change) = self.drag.target(
                        ui,
                        &body.response,
                        group,
                        Some((&name, earlier)),
                        self.directory,
                        self.groups,
                    )
                {
                    self.folded.remove(&(group.to_owned(), earlier));
                    *self.change = Some(change);
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use togle_session::SortedTask;
    #[test]
    fn singleton_titles_remain_loose_and_related_rows_keep_priority() {
        let rows=(0..6).map(|id| serde_json::from_value::<Session>(serde_json::json!({
            "id":id+1,"pid":id+12,"folder":"App","cli":{"provider":"claude","id":"work","name":"Work"}
        })).unwrap()).collect::<Vec<_>>();
        let mut groups = AgentGroups::default();
        groups.subjects.enabled = true;
        for (id, name) in [
            (1, "API"),
            (3, "Views"),
            (4, "Colors"),
            (5, "api"),
            (6, "Colors"),
        ] {
            groups.subjects.sorted.insert(
                id,
                SortedTask {
                    subject: Some(name.into()),
                    revision: 1,
                    joined: 1,
                },
            );
        }
        let order = rows.iter().rev().collect::<Vec<_>>();
        let split = Sections::build(&order, &groups);
        let ids = |rows: &[&Session]| rows.iter().map(|s| s.id).collect::<Vec<_>>();
        assert_eq!(ids(&split.loose), vec![3, 2]);
        assert_eq!(ids(&split.headings["api"].1), vec![5, 1]);
        assert_eq!(ids(&split.headings["colors"].1), vec![6, 4]);
        assert!(Sections::build(&order[1..4], &groups).headings.is_empty());
        groups.subjects.enabled = false;
        assert_eq!(Sections::build(&order, &groups).loose.len(), 6);
    }
}
