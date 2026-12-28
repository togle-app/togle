//! Optional display names exported by tools/export-legacy-profiles.cjs.
//! The native ID, home, profile note and sign-in always remain authoritative.
use super::{AgentProfile, LegacyProfiles, Provider, Saved, accounts, earlier_dev};
use std::{
    fs::File,
    io::{BufReader, Read},
    path::{Path, PathBuf},
};

const FILE: &str = "earlier-profile-labels.json";

pub(super) struct Labels {
    dev: PathBuf,
    names: LegacyProfiles,
}

impl Labels {
    pub(super) fn load(root: &Path) -> Option<Self> {
        let file = root.join(FILE);
        if !file.symlink_metadata().ok()?.is_file() {
            return None;
        }
        let file = File::open(file).ok()?;
        let limit = 128 * 1024;
        if file.metadata().ok()?.len() > limit {
            return None;
        }
        let names: LegacyProfiles =
            serde_json::from_reader(BufReader::new(file.take(limit))).ok()?;
        if names.profiles.len() > 20 || names.default_names.len() > 2 {
            return None;
        }
        Some(Self {
            dev: earlier_dev()?,
            names,
        })
    }

    pub(super) fn show(&self, saved: &mut Saved, ordinary: bool) {
        if let Some(name) = self
            .label(saved, ordinary)
            .filter(|name| AgentProfile::valid_shared_name(name))
        {
            saved.profile.name = name.to_owned();
        }
    }

    fn label(&self, saved: &Saved, ordinary: bool) -> Option<&str> {
        let home = saved.home.as_ref()?;
        let profile = &saved.profile;
        if !matches!(profile.provider, Provider::Codex | Provider::Claude) {
            return None;
        }
        if ordinary && profile.id == profile.provider.key() && profile.name == "Default" {
            return self
                .names
                .default_names
                .get(&profile.id)
                .map(String::as_str);
        }
        // A name already chosen on the native desktop takes precedence.
        let number = profile.name.strip_prefix("Account ")?;
        if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let folder = home.parent()?;
        let id = folder.file_name()?.to_str()?;
        if accounts::original(id) != Some(profile.provider)
            || !accounts::same(home, &self.dev.join("profiles").join(id).join("config"))
        {
            return None;
        }
        let mut matches = self
            .names
            .profiles
            .iter()
            .filter(|row| row.agent == profile.provider && row.id == id);
        let first = matches.next()?;
        matches.next().is_none().then_some(first.name.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn generated_account_numbers_follow_the_original_dev_home_only() {
        let id = "codex-p-1234567890abcdefabcd";
        let root = tempfile::tempdir().unwrap();
        let dev = root.path().join("togle-dev");
        let labels = Labels {
            dev: dev.clone(),
            names: serde_json::from_value(json!({
                "profiles":[{"agent":"codex","id":id,"name":"Company"}],
                "defaultNames":{"codex":"Personal"}
            }))
            .unwrap(),
        };
        let mut saved = Saved {
            deleted: false,
            profile: AgentProfile {
                id: "codex-f-00000000000000000000".into(),
                name: "Account 3".into(),
                provider: Provider::Codex,
            },
            home: Some(dev.join("profiles").join(id).join("config")),
        };
        let original = saved.clone();
        labels.show(&mut saved, false);
        assert_eq!(saved.profile.name, "Company");
        assert_eq!(saved.profile.id, original.profile.id);
        assert_eq!(saved.home, original.home);
        saved.profile.name = "Chosen here".into();
        labels.show(&mut saved, false);
        assert_eq!(saved.profile.name, "Chosen here");
        let mut other = original;
        other.home = Some(root.path().join("Togle/profiles").join(id).join("config"));
        labels.show(&mut other, false);
        assert_eq!(other.profile.name, "Account 3");
        other.profile.id = "codex".into();
        other.profile.name = "Default".into();
        labels.show(&mut other, true);
        assert_eq!(other.profile.name, "Personal");
        other.home = None;
        other.profile.name = "Default".into();
        labels.show(&mut other, false);
        assert_eq!(other.profile.name, "Default");
    }
}
