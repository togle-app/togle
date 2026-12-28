//! What waits in the Inbox, for pages other than the Inbox.
use super::{ServicePanel, found::Part};
use chrono::{NaiveDate, Utc};
use chrono_tz::Tz;
use eframe::egui;
use std::{
    collections::{BTreeMap, HashMap},
    hash::{DefaultHasher, Hash, Hasher},
    time::Duration,
};
use togle_native_host::Client;
use togle_native_terminal::pages::accounts::{account, due, trouble as shared_trouble};
use togle_session::{InboxUpdateRef, JobState, Provider, ScheduledJob, Service};

/// One item of the Inbox. Only the panel reads what is in it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct LetterKey(pub(super) String);

impl LetterKey {
    /// The key of a letter that an agent on this computer found.
    pub(crate) fn here(thread: Option<&str>, update: &InboxUpdateRef) -> Self {
        Self(match thread {
            // It stays the same when the next check finds it again.
            Some(thread) => format!("{}/{thread}", update.job),
            None => format!(
                "{}/{}/{:?}/{}",
                update.job, update.checked_at, update.published_run, update.index
            ),
        })
    }
}

/// One thing that waits for the person.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Letter {
    pub key: LetterKey,
    pub title: String,
    /// The sender, when known.
    pub who: Option<String>,
    /// A Slack channel or the key of a Jira issue, when known.
    pub place: Option<String>,
    pub account: String,
    pub service: Service,
    pub due: Option<String>,
    /// The summary that the opened item starts with.
    pub text: String,
}

/// An agent of an account that can't do its work.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct AccountProblem {
    pub job: u64,
    pub account: String,
    pub services: Vec<Service>,
    /// The program that it runs, empty when its computer does not say.
    pub agent: String,
    pub host: String,
    /// The paired computer that has it. None for this one.
    pub device: Option<String>,
    /// Its computer is offline.
    pub offline: bool,
    /// The agent can't read the account until someone does something. A check
    /// that was only interrupted runs again by itself.
    pub shut: bool,
    /// What is wrong and what helps.
    pub text: String,
}

impl AccountProblem {
    /// What is wrong, in a few words.
    pub fn reason(&self) -> String {
        if self.offline {
            return format!("{} is offline", self.host);
        }
        let first = self.text.split(". ").next().unwrap_or_default();
        first.trim_end_matches('.').to_owned()
    }
}

impl ServicePanel {
    /// Reads jobs and reports when they are due.
    pub(crate) fn refresh_letters(&mut self, ctx: &egui::Context, client: &mut Client) {
        self.read(ctx, client, Duration::from_secs(2));
    }

    /// What the Inbox lists under "Your turn", in its order. An update whose
    /// computer does not name its service is only in the Inbox.
    pub(crate) fn your_turn(&self) -> Vec<Letter> {
        self.letters(&[Part::Turn])
    }

    /// All that the Inbox lists, in its order.
    pub(crate) fn every_letter(&self) -> Vec<Letter> {
        self.letters(&[Part::Turn, Part::Know, Part::Handled])
    }

    fn letters(&self, parts: &[Part]) -> Vec<Letter> {
        let (zone, today) = self.today();
        let found = self.found().into_iter();
        let wanted = found.filter(|found| parts.contains(&found.part));
        let letters = wanted.filter_map(|found| {
            Some(Letter {
                service: found.service?,
                key: found.key,
                title: found.title.into(),
                who: found.who.map(str::to_owned),
                place: found.channel.map(str::to_owned),
                account: found.account,
                due: found.due.map(|words| due(words, zone, today)),
                text: found.next.into(),
            })
        });
        letters.collect()
    }

    /// The letters that a task was made of, by the number of the task.
    pub(crate) fn letters_of_tasks(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
    ) -> HashMap<u64, LetterKey> {
        self.read(ctx, client, Duration::from_secs(2));
        let found = self.reported().into_iter();
        found.filter_map(|row| Some((row.task?, row.key))).collect()
    }

    /// Opens it, so that the Inbox shows it.
    pub(crate) fn open_letter(&mut self, key: &LetterKey) {
        self.reveal(key);
    }

    /// Inbox and calendar agents that need attention.
    pub(crate) fn account_problems(&self) -> Vec<AccountProblem> {
        let jobs = self.jobs.iter().flat_map(|jobs| &jobs.jobs);
        let here = jobs.filter_map(|job| {
            let service = job.schedule.service?;
            Some(AccountProblem {
                job: job.id,
                account: account(&job.schedule.title, Some(service)),
                services: vec![service],
                agent: provider(&job.schedule.profile).label().into(),
                host: self.here(),
                device: None,
                offline: false,
                shut: job.latest.as_ref()?.state == JobState::Failed,
                text: trouble(job)?,
            })
        });
        let mut problems: Vec<_> = here.collect();
        for (device, known) in &self.group.known {
            let host = &known.name;
            let problem = |source: &str, services: Vec<Service>, text: String| AccountProblem {
                job: number(&(device, source)),
                account: account(source, services.first().copied()),
                services,
                agent: String::new(),
                host: host.clone(),
                device: Some(device.clone()),
                offline: known.away,
                shut: known.away,
                text,
            };
            if known.away {
                let mut accounts = BTreeMap::<String, Vec<Service>>::new();
                for check in &known.checks {
                    let account = account(&check.source, Some(check.service));
                    accounts.entry(account).or_default().push(check.service);
                }
                let text =
                    format!("{host} is offline. Its updates show again when it is back online.");
                let accounts = accounts.into_iter();
                problems.extend(
                    accounts.map(|(account, services)| problem(&account, services, text.clone())),
                );
                continue;
            }
            let checks = known.checks.iter();
            problems.extend(checks.filter_map(|check| {
                let text = shared_trouble(check, host)?;
                Some(AccountProblem {
                    shut: check.state == Some(JobState::Failed),
                    ..problem(&check.source, vec![check.service], text)
                })
            }));
        }
        problems
    }

    /// The configured time zone and its day.
    pub(super) fn today(&self) -> (Tz, NaiveDate) {
        let zone = self.jobs.as_ref().map(|jobs| jobs.timezone.parse());
        let zone = zone.and_then(Result::ok).unwrap_or(chrono_tz::UTC);
        (zone, Utc::now().with_timezone(&zone).date_naive())
    }

    pub(crate) fn here(&self) -> String {
        self.here.clone().unwrap_or_else(|| "This computer".into())
    }
}

/// A key without a provider belongs to Codex.
pub(super) fn provider(key: &str) -> Provider {
    let named = key.split_once(':').map(|(provider, _)| provider);
    let known = Provider::ALL.into_iter();
    let mut known = known.filter(|provider| Some(provider.key()) == named);
    known.next().unwrap_or(Provider::Codex)
}

/// Reports from other computers have no number of their own.
pub(super) fn number(of: &impl Hash) -> u64 {
    let mut state = DefaultHasher::new();
    of.hash(&mut state);
    state.finish()
}

/// Why the last check of an agent brought nothing new, and what helps.
pub(super) fn trouble(job: &ScheduledJob) -> Option<String> {
    let run = job.latest.as_ref()?;
    let notice = run.notice.as_deref().map(str::trim);
    let notice = notice.filter(|notice| !notice.is_empty()).map(|notice| {
        let ends = notice.ends_with(['.', '!', '?', '…']);
        format!("{notice}{}", if ends { "" } else { "." })
    });
    let text = match (run.state, notice) {
        (JobState::Failed, None) => {
            return Some("The last check failed. Open it to see what happened.".into());
        }
        (JobState::Failed | JobState::Skipped, Some(notice)) => notice,
        (JobState::Skipped, None) => "The last check was skipped.".into(),
        (JobState::Interrupted, _) => "The last check was interrupted.".into(),
        _ => return None,
    };
    let advises = |sentence: &str| {
        let verbs = [
            "Check ", "Choose ", "Review ", "Request ", "Install ", "Sign ",
        ];
        verbs.iter().any(|verb| sentence.starts_with(verb))
    };
    if text.split(". ").any(advises) {
        return Some(text);
    }
    Some(format!("{text} Check again to see what is new."))
}
