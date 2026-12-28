//! Which profile of an agent comes first, and which ones no launcher offers.
//! Nothing else about a profile depends on it.
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};
use togle_session::{AgentProfile, LocalSetup, Provider, TaskAccount, launch::ProfileChoice};

/// Profiles by the key that jobs know them by.
#[derive(Clone, Default, Serialize, Deserialize)]
struct Saved {
    /// At most one for each agent.
    #[serde(default)]
    first: Vec<String>,
    /// The one that new work of an account starts with, whatever its agent.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    accounts: BTreeMap<String, String>,
    #[serde(default)]
    hidden: Vec<String>,
}

fn provider(key: &str) -> Option<Provider> {
    let own = |provider: &Provider| {
        key.split_once(':')
            .is_some_and(|key| key.0 == provider.key())
    };
    match key.contains(':') {
        true => Provider::ALL.into_iter().find(own),
        false => Some(Provider::Codex),
    }
}

/// Keeps a choice about a profile that is there.
pub(crate) fn choose(provider: Provider, id: &str, choice: ProfileChoice) -> Result<()> {
    let _changes = super::accounts::CHANGES.lock().unwrap();
    let root = super::dev_home()?;
    let profile = super::profile_in(&root, provider, id)?;
    Offers::new(&root).choose(&profile, choice)
}

/// Whether someone took this profile off the launchers of this computer.
pub(crate) fn hides(profile: &AgentProfile) -> bool {
    super::dev_home().is_ok_and(|root| Offers::new(&root).hides(profile))
}

/// The profiles that new work of an account starts with, by the key that jobs
/// know them by.
pub(crate) fn chosen() -> Vec<String> {
    let saved = super::dev_home().and_then(|root| Offers::new(&root).read());
    saved.map_or_else(
        |_| Vec::new(),
        |saved| saved.accounts.into_values().collect(),
    )
}

/// The choices in the data folder of this computer.
pub(crate) struct Offers {
    file: PathBuf,
}

impl Offers {
    pub fn new(root: &Path) -> Self {
        Self {
            file: root.join("profile-choices.json"),
        }
    }

    fn read(&self) -> Result<Saved> {
        match fs::read(&self.file) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .context("Could not read which profiles the launchers offer"),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(Saved::default()),
            Err(error) => Err(error.into()),
        }
    }

    fn write(&self, saved: &Saved) -> Result<()> {
        let folder = self.file.parent().context("Missing data folder")?;
        fs::create_dir_all(folder)?;
        let mut file = tempfile::NamedTempFile::new_in(folder)?;
        serde_json::to_writer_pretty(file.as_file_mut(), saved)?;
        file.as_file().sync_all()?;
        file.persist(&self.file)?;
        Ok(())
    }

    /// Whether someone took this profile off the launchers. Without a
    /// readable choice nobody did.
    pub fn hides(&self, profile: &AgentProfile) -> bool {
        let key = profile.schedule_key();
        self.read().is_ok_and(|saved| saved.hidden.contains(&key))
    }

    pub fn choose(&self, profile: &AgentProfile, choice: ProfileChoice) -> Result<()> {
        let key = profile.schedule_key();
        let mut saved = self.read()?;
        saved.hidden.retain(|hidden| *hidden != key);
        match (choice, TaskAccount::of(&profile.name)) {
            (ProfileChoice::First, Some(account)) => {
                saved.accounts.retain(|_, first| *first != key);
                saved.accounts.insert(account.label().into(), key);
            }
            (ProfileChoice::First, None) => {
                let other = |first: &String| provider(first) != Some(profile.provider);
                saved.first.retain(other);
                saved.first.push(key);
            }
            (ProfileChoice::Hide, _) => {
                saved.first.retain(|first| *first != key);
                saved.accounts.retain(|_, first| *first != key);
                saved.hidden.push(key);
            }
            (ProfileChoice::Offer, _) => {}
        }
        self.write(&saved)
    }

    /// Puts the chosen profile of each agent first, names the ones of the
    /// accounts and sets the hidden ones apart. Without a readable choice
    /// every profile keeps its place.
    pub fn arrange(&self, setup: &mut LocalSetup) {
        setup.defaults = Some(Vec::new());
        let Ok(saved) = self.read() else {
            return;
        };
        let named = |keys: &[String], profile: &AgentProfile| {
            let key = profile.schedule_key();
            keys.contains(&key)
        };
        let (hidden, mut offered): (Vec<_>, Vec<_>) = std::mem::take(&mut setup.profiles)
            .into_iter()
            .partition(|profile| named(&saved.hidden, profile));
        let place = |of: Provider| Provider::ALL.iter().position(|provider| *provider == of);
        let order =
            |profile: &AgentProfile| (place(profile.provider), !named(&saved.first, profile));
        offered.sort_by_key(order);
        for account in TaskAccount::ALL {
            let own = |one: &AgentProfile| TaskAccount::of(&one.name) == Some(account);
            let Some(key) = saved.accounts.get(account.label()) else {
                continue;
            };
            // A profile that got the name of the other account belongs there.
            let at = |one: &AgentProfile| own(one) && one.schedule_key() == *key;
            let Some(at) = offered.iter().position(at) else {
                continue;
            };
            // Work that names only the agent gets it as well, and the other
            // account stays where it is.
            let agent = offered[at].provider;
            let same = |one: &AgentProfile| own(one) && one.provider == agent;
            let first = offered.iter().position(same).unwrap_or(at);
            offered[first..=at].rotate_right(1);
            setup.defaults.get_or_insert_default().push(key.clone());
        }
        setup.profiles = offered;
        setup.hidden = hidden;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(provider: Provider, id: &str) -> AgentProfile {
        AgentProfile {
            provider,
            id: id.into(),
            name: id.to_uppercase(),
        }
    }

    fn arranged(offers: &Offers) -> (Vec<String>, Vec<String>) {
        let mut setup = LocalSetup {
            profiles: vec![
                profile(Provider::Claude, "a"),
                profile(Provider::Claude, "b"),
                profile(Provider::Codex, "a"),
                profile(Provider::Codex, "b"),
            ],
            ..LocalSetup::default()
        };
        setup.profiles.sort_by_key(|profile| {
            Provider::ALL
                .iter()
                .position(|own| *own == profile.provider)
        });
        offers.arrange(&mut setup);
        let keys = |profiles: &[AgentProfile]| {
            let of = |provider| {
                let own = profiles.iter().filter(move |row| row.provider == provider);
                own.map(AgentProfile::schedule_key)
            };
            of(Provider::Claude).chain(of(Provider::Codex)).collect()
        };
        (keys(&setup.profiles), keys(&setup.hidden))
    }

    #[test]
    fn each_agent_starts_with_its_own_choice_and_a_hidden_profile_comes_back() -> Result<()> {
        let home = tempfile::tempdir()?;
        let offers = Offers::new(home.path());
        assert_eq!(arranged(&offers).0, ["claude:a", "claude:b", "a", "b"]);

        let second = profile(Provider::Claude, "b");
        offers.choose(&second, ProfileChoice::First)?;
        assert_eq!(arranged(&offers).0, ["claude:b", "claude:a", "a", "b"]);
        offers.choose(&profile(Provider::Codex, "b"), ProfileChoice::First)?;
        assert_eq!(arranged(&offers).0, ["claude:b", "claude:a", "b", "a"]);

        // The next one takes its place, and it doesn't come back as the first.
        offers.choose(&second, ProfileChoice::Hide)?;
        let (offered, hidden) = arranged(&offers);
        assert_eq!(offered, ["claude:a", "b", "a"]);
        assert_eq!(hidden, ["claude:b"]);
        offers.choose(&second, ProfileChoice::Offer)?;
        let (offered, hidden) = arranged(&offers);
        assert_eq!(offered, ["claude:a", "claude:b", "b", "a"]);
        assert!(hidden.is_empty());

        // Choosing a hidden one as the first offers it again.
        offers.choose(&second, ProfileChoice::Hide)?;
        offers.choose(&second, ProfileChoice::First)?;
        assert_eq!(arranged(&offers).0, ["claude:b", "claude:a", "b", "a"]);
        Ok(())
    }

    /// SET-06. The choice for one account changes nothing for the other, or
    /// for a profile whose name carries no account.
    #[test]
    fn each_account_keeps_a_default_of_its_own() -> Result<()> {
        let home = tempfile::tempdir()?;
        let offers = Offers::new(home.path());
        let named = |provider, name: &str| AgentProfile {
            name: name.into(),
            ..profile(provider, &name.to_lowercase().replace(' ', "-"))
        };
        let all = [
            named(Provider::Codex, "Default"),
            named(Provider::Codex, "Personal"),
            named(Provider::Codex, "Work"),
            named(Provider::Claude, "Personal"),
            named(Provider::Claude, "Work"),
            named(Provider::Claude, "Work 2"),
        ];
        let arranged = || {
            let mut setup = LocalSetup {
                profiles: all.to_vec(),
                ..LocalSetup::default()
            };
            offers.arrange(&mut setup);
            let keys = setup.profiles.iter().map(AgentProfile::schedule_key);
            (keys.collect::<Vec<_>>(), setup.defaults.unwrap())
        };
        let before = arranged();
        assert!(before.1.is_empty());

        offers.choose(&all[5], ProfileChoice::First)?;
        let (order, defaults) = arranged();
        assert_eq!(defaults, ["claude:work-2"]);
        assert_eq!(order[..3], before.0[..3]);
        assert_eq!(
            order[3..],
            ["claude:personal", "claude:work-2", "claude:work"]
        );

        offers.choose(&all[1], ProfileChoice::First)?;
        assert_eq!(arranged().1, ["claude:work-2", "personal"]);
        offers.choose(&all[2], ProfileChoice::First)?;
        assert_eq!(
            arranged(),
            (before.0.clone(), vec!["work".into(), "personal".into()])
        );

        // A hidden one is nobody's default, and it comes back as any other.
        offers.choose(&all[2], ProfileChoice::Hide)?;
        assert_eq!(arranged().1, ["personal"]);
        offers.choose(&all[2], ProfileChoice::Offer)?;
        assert_eq!(arranged(), (before.0, vec!["personal".into()]));
        Ok(())
    }

    #[test]
    fn an_unreadable_choice_keeps_every_profile_and_is_not_overwritten() -> Result<()> {
        let home = tempfile::tempdir()?;
        let offers = Offers::new(home.path());
        fs::write(&offers.file, "not JSON")?;
        let (offered, hidden) = arranged(&offers);
        assert_eq!(offered, ["claude:a", "claude:b", "a", "b"]);
        assert!(hidden.is_empty());
        let one = profile(Provider::Codex, "a");
        assert!(offers.choose(&one, ProfileChoice::Hide).is_err());
        assert_eq!(fs::read_to_string(&offers.file)?, "not JSON");
        Ok(())
    }
}
