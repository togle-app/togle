//! Geni sessions as this computer keeps them: which agent leads which others,
//! and what was asked and sent. The rules here need no running agent.
use super::{
    older::Older,
    storage::{Kind, Record},
};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};
use togle_session::{
    Provider, TaskAccount,
    team::{
        Answer, CHANGED, Item, Key, Lead, MEMBERS, Origin, QUESTION, Receipt, Said, Settings, Turn,
    },
};

/// So many of the latest questions and messages stay in the record of a
/// session. The ones before them move to the older history.
const TURNS: usize = 40;

/// An agent that a session leads, as it was called when someone last looked.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Linked {
    pub key: Key,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub read_only: bool,
    pub title: String,
    pub provider: Provider,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    pub computer: String,
    pub project: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Team {
    pub name: String,
    pub purpose: String,
    pub revision: u64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub paused: bool,
    /// An ordinary agent again. The rest waits for the next time.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub retired: bool,
    /// What the agent did before it led others.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<Origin>,
    pub links: Vec<Linked>,
}

impl Team {
    pub fn link(&self, key: &Key) -> Option<&Linked> {
        self.links.iter().find(|link| link.key == *key)
    }
}

/// One agent in a turn, with the devices on which someone read the notice
/// about it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Entry {
    #[serde(flatten)]
    pub item: Item,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub read_on: BTreeSet<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Talk {
    pub id: String,
    pub at: u64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub asked: String,
    /// The agent whose result was handed on, and its title then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<(Key, String)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer: Option<Answer>,
    pub entries: Vec<Entry>,
}

impl Talk {
    pub fn new(id: String, at: u64, items: impl IntoIterator<Item = Item>) -> Self {
        let entries = items.into_iter().map(|item| Entry {
            item,
            read_on: BTreeSet::new(),
        });
        Self {
            id,
            at,
            asked: String::new(),
            from: None,
            answer: None,
            entries: entries.collect(),
        }
    }

    /// Everyone in it, so nobody reads about an agent they may not see.
    pub fn agents(&self) -> impl Iterator<Item = &Key> {
        let from = self.from.iter().map(|(key, _)| key);
        self.entries.iter().map(|entry| &entry.item.key).chain(from)
    }

    /// Something in it can still change without anybody doing anything.
    pub fn open(&self) -> bool {
        self.answer == Some(Answer::Waits)
            || self.entries.iter().any(|entry| match &entry.item.said {
                Said::Sent { receipt, .. } => {
                    matches!(receipt, Receipt::Sending | Receipt::Queued)
                }
                Said::Report { .. } => false,
            })
    }

    /// What `device` sees of it. A read notice about a message stays away.
    pub fn seen_on(&self, device: &str) -> Turn {
        let items = self.entries.iter().map(|entry| {
            let mut item = entry.item.clone();
            if let Said::Sent {
                receipt: Receipt::Unconfirmed { dismissed },
                ..
            } = &mut item.said
            {
                *dismissed = entry.read_on.contains(device);
            }
            item
        });
        Turn {
            id: self.id.clone(),
            at: self.at,
            asked: self.asked.clone(),
            from: self.from.as_ref().map(|(_, title)| title.clone()),
            answer: self.answer.clone(),
            items: items.collect(),
        }
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Saved {
    format: u8,
    teams: BTreeMap<u64, Team>,
}

#[derive(Default, Serialize, Deserialize)]
struct Talks {
    format: u8,
    talks: Vec<Talk>,
}

/// All of them on this computer. The settings are one record. The questions
/// and messages of a session are another one, so a long talk stays with it.
pub(crate) struct Book {
    root: PathBuf,
    saved: Option<Saved>,
    talks: BTreeMap<u64, Vec<Talk>>,
    older: Older,
}

/// Where the older talks of a session are.
fn shelf(lead: u64) -> String {
    format!("talk/{lead}")
}

impl Book {
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.to_owned(),
            saved: None,
            talks: BTreeMap::new(),
            older: Older::new(root),
        }
    }

    fn record(&self) -> Record {
        Record::new(&self.root, Kind::Teams, "")
    }

    fn talk_record(&self, lead: u64) -> Record {
        Record::new(&self.root, Kind::Talk, &lead.to_string())
    }

    fn saved(&mut self) -> Result<&Saved> {
        if self.saved.is_none() {
            let check = |saved: &Saved| {
                let full = |team: &Team| team.links.len() > MEMBERS;
                ensure!(
                    saved.format == 1 && !saved.teams.values().any(full),
                    "Invalid Geni sessions"
                );
                Ok(())
            };
            let saved = self.record().read(check)?.unwrap_or(Saved {
                format: 1,
                ..Saved::default()
            });
            self.saved = Some(saved);
        }
        self.saved
            .as_ref()
            .context("Could not read the Geni sessions.")
    }

    /// Nothing counts before it is on the disk.
    fn keep(&mut self, saved: Saved) -> Result<()> {
        self.record().write(&saved)?;
        self.saved = Some(saved);
        Ok(())
    }

    /// The sessions that lead others now.
    pub fn leads(&mut self) -> Result<impl Iterator<Item = (u64, &Team)>> {
        let teams = &self.saved()?.teams;
        Ok(teams
            .iter()
            .filter(|(_, team)| !team.retired)
            .map(|(lead, team)| (*lead, team)))
    }

    pub fn lead(&mut self, lead: u64) -> Result<Option<&Team>> {
        let team = self.saved()?.teams.get(&lead);
        Ok(team.filter(|team| !team.retired))
    }

    /// Also an agent that led others before.
    pub fn earlier(&mut self, lead: u64) -> Result<Option<&Team>> {
        Ok(self.saved()?.teams.get(&lead))
    }

    /// The same settings that someone looked at.
    fn current(&mut self, lead: u64, revision: u64) -> Result<Team> {
        match self.lead(lead)? {
            Some(team) if team.revision == revision => Ok(team.clone()),
            _ => bail!(CHANGED),
        }
    }

    /// Saves the settings of a session. `links` has every agent that this
    /// person chose, `hidden` the ones that they can't see. Those stay as they
    /// are, and so do the agents of `keep` who had their right before.
    pub fn save(
        &mut self,
        lead: u64,
        revision: u64,
        settings: Settings,
        links: Vec<Linked>,
        origin: Option<Origin>,
    ) -> Result<()> {
        let settings = settings.clean().map_err(anyhow::Error::msg)?;
        let before = self.earlier(lead)?.cloned();
        let leads_now = before.as_ref().is_some_and(|team| !team.retired);
        let known = before.as_ref().map_or(0, |team| team.revision);
        ensure!(revision == if leads_now { known } else { 0 }, CHANGED);
        ensure!(links.len() <= MEMBERS, "Link up to 12 agent sessions.");
        let mut saved = self.saved()?.clone();
        for link in &links {
            let own = link.key == Key::here(lead);
            let leads = link.key.host.is_none()
                && saved
                    .teams
                    .get(&link.key.session)
                    .is_some_and(|team| !team.retired);
            ensure!(!own && !leads, "A selected session is no longer available.");
        }
        if !leads_now {
            // It coordinates work of its own now, so nobody leads it.
            for team in saved.teams.values_mut() {
                let before = team.links.len();
                team.links.retain(|link| link.key != Key::here(lead));
                if team.links.len() < before {
                    team.revision += 1;
                }
            }
        }
        let same = before.filter(|team| leads_now || team.origin.is_some());
        saved.teams.insert(
            lead,
            Team {
                name: settings.name,
                purpose: settings.purpose,
                revision: known + 1,
                paused: leads_now && same.as_ref().is_some_and(|team| team.paused),
                retired: false,
                origin: same.and_then(|team| team.origin).or(origin),
                links,
            },
        );
        self.keep(saved)
    }

    fn change(&mut self, lead: u64, revision: u64, change: impl FnOnce(&mut Team)) -> Result<()> {
        let mut team = self.current(lead, revision)?;
        change(&mut team);
        team.revision += 1;
        let mut saved = self.saved()?.clone();
        saved.teams.insert(lead, team);
        self.keep(saved)
    }

    pub fn pause(&mut self, lead: u64, revision: u64, paused: bool) -> Result<()> {
        self.change(lead, revision, |team| team.paused = paused)
    }

    pub fn retire(&mut self, lead: u64, revision: u64) -> Result<()> {
        self.change(lead, revision, |team| {
            team.retired = true;
            team.paused = false;
        })
    }

    /// The names of linked agents change without anyone changing a setting.
    pub fn rename(&mut self, lead: u64, names: &[Linked]) -> Result<()> {
        let mut saved = self.saved()?.clone();
        let Some(team) = saved.teams.get_mut(&lead) else {
            return Ok(());
        };
        let mut changed = false;
        for link in &mut team.links {
            let Some(name) = names.iter().find(|name| name.key == link.key) else {
                continue;
            };
            let next = Linked {
                read_only: link.read_only,
                ..name.clone()
            };
            changed |= *link != next;
            *link = next;
        }
        if changed { self.keep(saved) } else { Ok(()) }
    }

    pub fn talks(&mut self, lead: u64) -> Result<&[Talk]> {
        if !self.talks.contains_key(&lead) {
            let check = |talks: &Talks| {
                ensure!(talks.format == 1, "Invalid messages");
                Ok(())
            };
            let talks = self.talk_record(lead).read(check)?;
            let talks = talks.map(|talks: Talks| talks.talks).unwrap_or_default();
            self.talks.insert(lead, talks);
        }
        Ok(self.talks.get(&lead).map(Vec::as_slice).unwrap_or_default())
    }

    fn keep_talks(&mut self, lead: u64, talks: Vec<Talk>) -> Result<()> {
        let saved = Talks { format: 1, talks };
        self.talk_record(lead).write(&saved)?;
        self.talks.insert(lead, saved.talks);
        Ok(())
    }

    pub fn add(&mut self, lead: u64, talk: Talk) -> Result<()> {
        let mut talks = self.talks(lead)?.to_vec();
        talks.push(talk);
        // One that still waits for an answer stays until it has it.
        let mut over = talks.len().saturating_sub(TURNS);
        let (old, talks) = talks.into_iter().partition(|talk| {
            let goes = over > 0 && !talk.open();
            over -= usize::from(goes);
            goes
        });
        let old: Vec<Talk> = old;
        let rows = old.iter().map(|talk| (talk.id.clone(), talk));
        self.older.keep(&shelf(lead), rows)?;
        self.keep_talks(lead, talks)
    }

    /// Talks from before this one in their order, and whether there are more.
    pub fn older_talks(&mut self, lead: u64, before: &str) -> Result<(Vec<Talk>, bool)> {
        let (mut talks, more) = self
            .older
            .page(&shelf(lead), Some(before), TURNS, 1024 * 1024)?;
        let kept = self.talks(lead)?;
        talks.retain(|talk: &Talk| kept.iter().all(|row| row.id != talk.id));
        talks.reverse();
        Ok((talks, more))
    }

    pub fn has_older_talks(&self, lead: u64) -> bool {
        self.older.has(&shelf(lead))
    }

    /// Changes one of them. True when it is another one now.
    pub fn edit(&mut self, lead: u64, talk: &str, change: impl FnOnce(&mut Talk)) -> Result<bool> {
        let mut talks = self.talks(lead)?.to_vec();
        let Some(talk) = talks.iter_mut().find(|row| row.id == talk) else {
            return Ok(false);
        };
        let before = talk.clone();
        change(talk);
        if *talk == before {
            return Ok(false);
        }
        self.keep_talks(lead, talks).map(|()| true)
    }

    /// What is known about one message now. The first final word stays.
    pub fn settle(&mut self, lead: u64, talk: &str, key: &Key, now: Receipt) -> Result<bool> {
        self.edit(lead, talk, |talk| {
            let entry = talk.entries.iter_mut().find(|row| row.item.key == *key);
            if let Some(Said::Sent { receipt, .. }) = entry.map(|entry| &mut entry.item.said)
                && matches!(receipt, Receipt::Sending | Receipt::Queued)
            {
                *receipt = now;
            }
        })
    }
}

/// Two agents belong to the same work unless both accounts have names and
/// those are different. "Codex" for a Codex account is no name of its own.
pub(crate) fn same_account(one: (Provider, Option<&str>), other: (Provider, Option<&str>)) -> bool {
    let named = |(provider, name): (Provider, Option<&str>)| {
        let name = name?.trim().to_lowercase();
        let own = provider.label().to_lowercase();
        let plain = [own.as_str(), "", "default"].contains(&name.as_str())
            || own.starts_with(&format!("{name} "));
        (!plain).then_some(name)
    };
    // "Work" and "Work 2" are two subscriptions of one account.
    let shared = |one: &str, other: &str| {
        let mut all = TaskAccount::ALL.into_iter();
        all.any(|account| account.owns(one) && account.owns(other))
    };
    match (named(one), named(other)) {
        (Some(one), Some(other)) => one == other || shared(&one, &other),
        _ => true,
    }
}

/// The words for a new review.
pub(crate) fn draft(title: &str, request: &str) -> String {
    match request.trim() {
        "" => format!("Report progress and any blockers on {title}."),
        request => request.to_owned(),
    }
}

/// One agent's result for another one, with what to do about it.
pub(crate) fn handoff(title: &str, computer: &str, report: &str, words: &str) -> String {
    let report = report.trim().trim_end_matches('…').trim_end();
    format!("{title} on {computer} reported “{report}”\n\n{words}")
}

/// A question to the session's own agent, with everything that it needs for
/// an answer. `most` letters fit into one message.
pub(crate) fn question(
    asked: &str,
    purpose: &str,
    reports: &[(String, String)],
    most: usize,
) -> String {
    const HOW: &str = "Answer this question from the reports in a few sentences. Don’t run commands or change files for it.";
    let goal = match purpose.trim() {
        "" => String::new(),
        purpose => format!("Goal: {purpose}\n\n"),
    };
    let asked: String = asked.trim().chars().take(QUESTION).collect();
    let fixed = asked.chars().count() + goal.chars().count() + HOW.chars().count() + 64;
    let names: usize = reports
        .iter()
        .map(|(name, _)| name.chars().count() + 5)
        .sum();
    let room = most.saturating_sub(fixed + names) / reports.len().max(1);
    let rows: Vec<_> = reports
        .iter()
        .map(|(name, text)| format!("- {name}: {}", cut(text, room)))
        .collect();
    format!(
        "{asked}\n\n{goal}What the linked agents reported:\n{}\n\n{HOW}",
        rows.join("\n")
    )
}

/// The first `most` letters on one line. Cut text ends with a mark.
pub(crate) fn cut(text: &str, most: usize) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= most {
        return line;
    }
    let mut short: String = line.chars().take(most.saturating_sub(1)).collect();
    short.truncate(short.trim_end().len());
    short.push('…');
    short
}

/// How a session looks in a list.
pub(crate) fn summary(
    lead: u64,
    team: &Team,
    members: Vec<Key>,
    status: togle_session::AgentStatus,
    provider: Provider,
    account: Option<String>,
) -> Lead {
    Lead {
        session: lead,
        name: team.name.clone(),
        purpose: team.purpose.clone(),
        revision: team.revision,
        paused: team.paused,
        missing: false,
        provider,
        account,
        status,
        members,
    }
}

#[cfg(test)]
mod tests;
