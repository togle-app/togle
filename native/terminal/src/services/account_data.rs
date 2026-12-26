//! What the account agents of Ask Geni read from the Inbox: the messages that
//! were found, what each schedule does and the filters of the page.
use super::{
    LetterKey, ServicePanel,
    found::{Part, Place},
};
use togle_native_terminal::pages::accounts::reply::Message;
use togle_session::{JobState, Service};

/// One schedule of this computer that reads a source.
pub(crate) struct SourceJob {
    pub job: u64,
    pub folder: String,
    pub profile: String,
    /// A check has finished before.
    pub reported: bool,
    /// The signed-in account is not the one that the connection was made for.
    pub changed: bool,
}

impl ServicePanel {
    /// Every message of the Inbox, also the handled ones.
    pub(crate) fn account_messages(&self) -> Vec<Message> {
        self.found()
            .into_iter()
            .map(|one| Message {
                id: one.key.0.clone(),
                account: one.account.clone(),
                service: one.service,
                sender: one.who.map(str::to_owned),
                channel: one.channel.map(str::to_owned),
                title: one.title.to_owned(),
                asks: one.part == Part::Turn,
                handled: one.part == Part::Handled,
                snoozed: false,
                seen: one.part == Part::Handled,
                summary_only: matches!(&one.place, Place::Paired(_, item) if item.access.is_none()),
            })
            .collect()
    }

    /// The key of the message with this name, while it is there.
    pub(crate) fn letter_key(&self, id: &str) -> Option<LetterKey> {
        self.found()
            .into_iter()
            .find(|one| one.key.0 == id)
            .map(|one| one.key)
    }

    /// The schedules that read a source, with how their checks stand.
    pub(crate) fn source_jobs(&self) -> Vec<SourceJob> {
        let Some(all) = self.schedules() else {
            return Vec::new();
        };
        let jobs = all.jobs.iter().filter_map(|job| {
            job.schedule.service?;
            let runs = all.history.get(&job.id).into_iter().flatten();
            let reported = runs.into_iter().any(|run| run.state == JobState::Finished);
            let notice = job.latest.as_ref().and_then(|run| run.notice.as_deref());
            Some(SourceJob {
                job: job.id,
                folder: job.schedule.folder.display().to_string(),
                profile: job.schedule.profile.clone(),
                reported,
                changed: notice
                    .is_some_and(|words| words.starts_with("The connected account changed")),
            })
        });
        jobs.collect()
    }

    /// The host did not answer, so nothing can be asked of it now.
    pub(crate) fn unanswered(&self) -> bool {
        self.offline
    }

    /// The account and the source that the Inbox lists alone.
    pub(crate) fn inbox_filter(&self) -> (Option<String>, Option<Service>) {
        self.desk.filter()
    }
}
