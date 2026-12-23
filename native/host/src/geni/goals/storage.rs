use super::super::account::{account, digest};
use super::{Audience, Geni, Source};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, fs::File, io::ErrorKind, path::PathBuf};
use togle_session::{
    GeniConnection,
    goals::{CHANGED, GoalTarget, GoalView, MAX_SOURCES, validate_title},
};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Link {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    pub session: u64,
    pub key: String,
    folder: PathBuf,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Saved {
    format: u8,
    version: String,
    pub title: Option<String>,
    pub links: Vec<Link>,
}

pub(super) struct Board {
    path: PathBuf,
    assistant: Option<togle_session::assistant::Identity>,
    context: Option<String>,
    pub goal: Saved,
}

fn validate(title: &str) -> Result<()> {
    validate_title(title).map_err(anyhow::Error::msg)?;
    ensure!(
        !crate::credentials::contains_secret(title),
        "Leave credentials out of your goal."
    );
    Ok(())
}

impl Board {
    pub(super) fn open(
        geni: &Geni,
        connection: &GeniConnection,
        audience: &Audience,
    ) -> Result<Self> {
        let owner = account(&geni.root, connection)?;
        let path = geni.root.join(format!("geni-goal-{owner}.json"));
        let goal = match File::open(&path) {
            Err(error) if error.kind() == ErrorKind::NotFound => Saved {
                format: 1,
                version: owner,
                title: None,
                links: Vec::new(),
            },
            file => {
                let file = file?;
                ensure!(
                    file.metadata()?.len() <= 256 * 1024,
                    "The saved goal is too large."
                );
                let saved: Saved =
                    serde_json::from_reader(file).context("Could not read the saved goal.")?;
                let mut ids = BTreeSet::new();
                ensure!(
                    saved.format == 1
                        && !saved.version.is_empty()
                        && saved.title.is_none() == saved.links.is_empty()
                        && saved.links.len() <= MAX_SOURCES
                        && saved.links.iter().all(|link| link.key.len() == 64
                            && match &link.host {
                                None => link.folder.is_absolute(),
                                Some(host) => host.len() == 22
                                    && host
                                        .bytes()
                                        .all(|c| c.is_ascii_alphanumeric() || b"-_".contains(&c))
                                    && link.folder.as_os_str().is_empty(),
                            }
                            && ids.insert((&link.host, link.session))),
                    "Invalid saved goal."
                );
                if let Some(title) = &saved.title {
                    validate(title)?;
                }
                saved
            }
        };
        // Never reveal a mixed project title or overwrite the hidden part
        // of a desktop selection from a phone with a narrower grant.
        if let Some(root) = audience.limit() {
            ensure!(
                goal.links.iter().all(|link| link.host.is_some()
                    || link.folder.starts_with(root)
                        && link
                            .folder
                            .canonicalize()
                            .is_ok_and(|path| path == link.folder)),
                "Review this goal on the computer."
            );
        }
        Ok(Self {
            path,
            context: connection.context.clone(),
            assistant: connection.assistant.clone(),
            goal,
        })
    }

    pub(super) fn at(&self) -> Result<String> {
        digest((&self.goal.version, &self.context, &self.assistant))
    }

    pub(super) fn linked(&self, source: &Source) -> bool {
        self.goal.links.iter().any(|link| {
            link.host == source.row.target.host
                && link.session == source.row.target.session
                && link.key == source.key
                && link.folder == source.folder
        })
    }

    pub(super) fn store(
        &mut self,
        title: Option<String>,
        targets: &[GoalTarget],
        sources: &[Source],
    ) -> Result<()> {
        if let Some(title) = &title {
            validate(title)?;
            ensure!(
                (1..=MAX_SOURCES).contains(&targets.len()),
                "Choose between 1 and 12 sessions."
            );
        } else {
            ensure!(self.goal.title.is_some() && targets.is_empty(), CHANGED);
        }
        let mut ids = BTreeSet::new();
        let mut links = Vec::new();
        for target in targets {
            ensure!(
                ids.insert((&target.host, target.session)),
                "Choose each session once."
            );
            let found = sources
                .iter()
                .find(|source| source.row.target == *target)
                .context(CHANGED)?;
            links.push(Link {
                host: target.host.clone(),
                session: target.session,
                key: found.key.clone(),
                folder: found.folder.clone(),
            });
        }
        let goal = Saved {
            format: 1,
            version: super::super::new_context()?,
            title,
            links,
        };
        let mut file =
            tempfile::NamedTempFile::new_in(self.path.parent().context("No workspace")?)?;
        serde_json::to_writer(file.as_file_mut(), &goal)?;
        ensure!(
            file.as_file().metadata()?.len() <= 256 * 1024,
            "The goal is too large."
        );
        file.as_file().sync_all()?;
        file.persist(&self.path)?;
        self.goal = goal;
        Ok(())
    }

    pub(super) fn view(&self, mut sources: Vec<Source>) -> Result<GoalView> {
        // Linked rows stay visible even on a very busy host.
        sources.sort_by_key(|source| (!self.linked(source), source.row.review.is_none()));
        let linked = sources
            .iter()
            .filter(|source| self.linked(source))
            .map(|source| source.row.target.clone())
            .collect::<Vec<_>>();
        Ok(GoalView {
            at: self.at()?,
            sender: self.assistant.as_ref().map(|name| name.label()),
            title: self.goal.title.clone(),
            missing: self.goal.links.len() - linked.len(),
            linked,
            sessions: sources
                .into_iter()
                .take(96)
                .map(|source| source.row)
                .collect(),
            can_plan: self.context.is_some(),
            computers: false,
            partial: false,
        })
    }
}
