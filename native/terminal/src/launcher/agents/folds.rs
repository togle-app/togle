//! Only the arrangement is persisted. Host and task keys are never used here
//! to open a session or request information about one.
use super::{AgentList, Directory};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};
use togle_native_terminal::theme;

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Folds {
    pub local: bool,
    pub groups: BTreeSet<(String, bool)>,
    pub devices: BTreeMap<String, (bool, BTreeSet<String>)>,
    pub earlier: bool,
    pub archived: bool,
}

impl Folds {
    fn initial() -> Self {
        Self {
            groups: BTreeSet::from([("everyday".to_owned(), false)]),
            ..Self::default()
        }
    }

    /// Reveal a session on navigation once. Polling the same session must
    /// leave a card that someone closed alone.
    pub fn reveal(&mut self, directory: &Directory<'_>, active: u64) {
        for card in &directory.cards {
            for (earlier, rows) in [(false, &card.recent), (true, &card.earlier)] {
                if rows.iter().any(|row| row.id == active) {
                    self.local = false;
                    self.earlier |= earlier;
                    self.groups.remove(&(card.key.clone(), earlier));
                    return;
                }
            }
        }
    }
}

impl AgentList {
    pub(in crate::launcher) fn load() -> Self {
        let file = togle_native_host::dev_home()
            .ok()
            .map(|path| path.join("desktop-agent-groups"));
        Self::from_preferences(file)
    }

    fn from_preferences(file: Option<PathBuf>) -> Self {
        let folds = file
            .as_ref()
            .and_then(|path| std::fs::read(path).ok())
            .and_then(|data| serde_json::from_slice(&data).ok())
            .unwrap_or_else(Folds::initial);
        Self {
            file,
            saved: folds.clone(),
            folds,
            ..Self::default()
        }
    }

    pub(super) fn remember_folds(&mut self) {
        if self.saved == self.folds {
            return;
        }
        self.saved.clone_from(&self.folds);
        if let Some(path) = &self.file
            && let Ok(text) = serde_json::to_string(&self.folds)
        {
            let _ = theme::save_desktop_setting(path, &text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui;
    use togle_native_terminal::ui::{
        Density, SessionFilter, SessionNames, SessionRow, SessionStatus,
    };
    use togle_session::{AgentGroups, Session};

    #[test]
    fn folded_devices_and_recent_and_earlier_projects_persist_independently() {
        let root = tempfile::tempdir().unwrap();
        let file = Some(root.path().join("groups"));
        let mut list = AgentList::from_preferences(file.clone());
        assert!(list.folds.groups.contains(&("everyday".to_owned(), false)));
        list.folds.groups.insert(("project:demo".into(), true));
        list.folds
            .devices
            .insert("workstation".into(), (true, BTreeSet::new()));
        list.folds
            .devices
            .insert("laptop".into(), (false, BTreeSet::from(["demo".into()])));
        list.remember_folds();
        let restored = AgentList::from_preferences(file);
        assert!(restored.folds == list.folds);
        assert!(
            !restored
                .folds
                .groups
                .contains(&("project:demo".into(), false))
        );
    }

    #[test]
    fn selecting_an_older_session_unfolds_only_its_own_project() {
        let mut session: Session = serde_json::from_value(serde_json::json!({
            "id": 8, "pid": 55, "folder": "workspace/demo", "ended": true,
            "cli":{"id":"one","name":"Work","provider":"codex"}
        }))
        .unwrap();
        session.updated_at = 1;
        let rows = &[session];
        let groups = AgentGroups::default();
        let names = SessionNames::local(rows, &groups);
        let places = Default::default();
        let now = 100_000_000;
        let all = SessionFilter::All;
        let directory = Directory::build(rows, &groups, &names, &places, all, "", now);
        let key = directory.cards[0].key.clone();
        let mut layout = Folds {
            local: true,
            ..Default::default()
        };
        layout.groups.insert((key.clone(), true));
        layout.groups.insert((key.clone(), false));
        layout.reveal(&directory, 8);
        assert!(layout.earlier && !layout.local);
        assert!(layout.groups.contains(&(key.clone(), false)));
        assert!(!layout.groups.contains(&(key, true)));
    }

    #[test]
    fn an_external_agent_reports_work_and_the_resting_time_is_hidden_while_active() {
        let ctx = egui::Context::default();
        theme::apply_desktop_style(&ctx);
        let out = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.set_width(210.);
                SessionRow {
                    title: "Selected",
                    subtitle: "",
                    profile: Some("Work"),
                    mark: None,
                    status: SessionStatus::Working,
                    updated: 1,
                    elsewhere: true,
                    button: false,
                }
                .show(ui, Density::Desktop, true, 120_002, "Selected");
            });
        });
        let words = out
            .shapes
            .iter()
            .filter_map(|shape| {
                if let egui::Shape::Text(text) = &shape.shape {
                    Some(text.galley.text())
                } else {
                    None
                }
            })
            .collect::<Vec<_>>();
        assert!(words.contains(&"working") && words.contains(&"Work"));
        assert!(!words.contains(&"terminal") && !words.contains(&"2m ago"));
    }
}
