//! Only the arrangement is persisted. Host and task keys are never used here
//! to open a session or request information about one.
use super::{
    AgentList,
    pins::Pins,
    plan::{Home, Target, subject_key},
};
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
    /// Expanded archives, by the paired computer's stable ID.
    pub paired_archives: BTreeSet<String>,
}

impl Folds {
    /// Opens or closes a computer, a group, or the sessions of earlier days.
    pub fn turn(&mut self, target: &Target) {
        let turn = |closed: &mut bool| *closed = !*closed;
        match target {
            Target::Computer(None) => turn(&mut self.local),
            Target::Computer(Some(device)) => turn(&mut self.device(device).0),
            Target::Group(group) => {
                let one = (group.key.clone(), group.earlier);
                match &group.device {
                    None => turn_in(&mut self.groups, one),
                    Some(device) => turn_in(&mut self.device(device).1, one.0),
                }
            }
            Target::Earlier => turn(&mut self.earlier),
            Target::Archived(None) => turn(&mut self.archived),
            Target::Archived(Some(device)) => turn_in(&mut self.paired_archives, device.clone()),
            Target::Session(_) | Target::Ask(_) | Target::History(..) => {}
        }
    }

    fn device(&mut self, device: &str) -> &mut (bool, BTreeSet<String>) {
        self.devices.entry(device.to_owned()).or_default()
    }

    /// Reveal a session on navigation once. Polling the same session must
    /// leave a group that someone closed alone. Returns the part of its group
    /// that has to be open as well.
    pub fn reveal(&mut self, home: Home) -> Option<String> {
        if let Some(device) = &home.device {
            if home.archived {
                self.paired_archives.insert(device.clone());
            }
            if let Some((closed, groups)) = self.devices.get_mut(device) {
                *closed = false;
                if !home.archived {
                    groups.remove(&home.group);
                }
            }
            return None;
        }
        self.local = false;
        if home.archived {
            self.archived = true;
            return None;
        }
        self.earlier |= home.earlier;
        let subject = home.subject.as_deref();
        let part = subject.map(|name| subject_key(&home.group, home.earlier, name));
        self.groups.remove(&(home.group, home.earlier));
        part
    }
}

fn turn_in<T: Ord>(closed: &mut BTreeSet<T>, one: T) {
    if !closed.remove(&one) {
        closed.insert(one);
    }
}

impl AgentList {
    pub(in crate::launcher) fn load() -> Self {
        let file = togle_native_host::dev_home()
            .ok()
            .map(|path| path.join("desktop-agent-groups"));
        Self {
            pins: Pins::load(),
            ..Self::from_preferences(file)
        }
    }

    fn from_preferences(file: Option<PathBuf>) -> Self {
        let folds = file
            .as_ref()
            .and_then(|path| std::fs::read(path).ok())
            .and_then(|data| serde_json::from_slice::<Folds>(&data).ok())
            .unwrap_or_default();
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
    use super::{super::plan::Group, *};

    #[test]
    fn closed_computers_and_recent_and_earlier_projects_come_back_by_themselves() {
        let root = tempfile::tempdir().unwrap();
        let file = Some(root.path().join("groups"));
        let mut list = AgentList::from_preferences(file.clone());
        assert!(
            list.folds == Folds::default(),
            "everything is open at first"
        );
        let group = |device: Option<&str>, key: &str, earlier| {
            Target::Group(Group {
                device: device.map(str::to_owned),
                key: key.into(),
                earlier,
                ..Group::default()
            })
        };
        list.folds.turn(&group(None, "project:demo", true));
        list.folds
            .turn(&Target::Computer(Some("workstation".into())));
        list.folds.turn(&group(Some("laptop"), "demo", false));
        list.folds.turn(&Target::Archived(Some("laptop".into())));
        list.remember_folds();
        let restored = AgentList::from_preferences(file).folds;
        assert!(restored == list.folds);
        let demo = |earlier| ("project:demo".to_owned(), earlier);
        assert!(restored.groups.contains(&demo(true)) && !restored.groups.contains(&demo(false)));
        assert!(restored.devices["workstation"].0 && !restored.devices["laptop"].0);
        assert!(restored.devices["laptop"].1.contains("demo"));
        assert!(restored.paired_archives.contains("laptop") && !restored.archived);
    }

    #[test]
    fn selecting_an_older_session_unfolds_only_its_own_project() {
        let key = "project:demo".to_owned();
        let mut folds = Folds {
            local: true,
            ..Folds::default()
        };
        folds.groups.insert((key.clone(), true));
        folds.groups.insert((key.clone(), false));
        let part = folds.reveal(Home {
            device: None,
            group: key.clone(),
            earlier: true,
            archived: false,
            subject: Some("Billing".into()),
        });
        assert!(folds.earlier && !folds.local);
        assert!(folds.groups.contains(&(key.clone(), false)));
        assert!(!folds.groups.contains(&(key, true)));
        let part = part.unwrap();
        assert_eq!(part, "here/earlier/project:demo/#billing");

        // A computer that nobody closed gets no entry.
        let there = |device: &str| Home {
            device: Some(device.into()),
            group: "shop".into(),
            earlier: false,
            archived: false,
            subject: None,
        };
        let shop = BTreeSet::from(["shop".to_owned(), "docs".to_owned()]);
        folds.devices.insert("vps".into(), (true, shop));
        assert_eq!(folds.reveal(there("vps")), None);
        let (closed, groups) = &folds.devices["vps"];
        assert!(!closed && groups.len() == 1 && groups.contains("docs"));
        folds.reveal(there("laptop"));
        assert!(!folds.devices.contains_key("laptop"));
    }
}
