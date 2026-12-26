//! What Geni writes down: reviewed changes for the Activity page, the last
//! state that someone read about, dismissed alerts and the day's tokens.
use super::{Host, Question, Row};
use crate::geni::{
    goals::Sessions,
    work::{Tokens, book::Book},
};
use anyhow::Result;
use std::time::{Duration, Instant};
use togle_session::{
    geni_work::{Detail, Entry, Show},
    goals::{GoalSession, GoalState, GoalTarget},
};

/// The notes of the account that answers now, read once.
#[derive(Default)]
pub(super) struct Log {
    owner: Option<String>,
    book: Book,
    given: Vec<Given>,
}

pub(super) struct Note {
    pub label: String,
    pub detail: String,
    pub session: Option<GoalTarget>,
    pub show: Option<Show>,
    /// Which work an agent got, to find it when someone gives it again.
    pub given: Option<String>,
}

/// Work that an agent got not long ago.
pub(super) struct Given {
    key: String,
    at: Instant,
    target: GoalTarget,
}

/// A report about the same sessions says the same for this long.
const FRESH: Duration = Duration::from_secs(15 * 60);
const GIVEN: usize = 40;
/// So many older entries wait in memory while they can't be saved.
const MEMORY: usize = 400;

impl Note {
    pub fn new(label: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            detail: detail.into(),
            session: None,
            show: None,
            given: None,
        }
    }

    pub fn at(self, show: Show) -> Self {
        Self {
            show: Some(show),
            ..self
        }
    }
}

/// Unix time in milliseconds.
pub(super) fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |time| time.as_millis() as u64)
}

/// "Command approved · Studio PC · Work"
fn decision(session: GoalSession, host: &str, account: Option<String>, allow: bool) -> Note {
    let what = match allow {
        true => "Command approved",
        false => "Command denied",
    };
    let place = [Some(what.to_owned()), Some(host.to_owned()), account];
    let place: Vec<_> = place.into_iter().flatten().collect();
    Note {
        session: Some(session.target),
        ..Note::new(session.title, place.join(" · "))
    }
}

impl Host {
    /// Without the encrypted store the notes last as long as the host runs.
    pub(super) fn book(&mut self) -> Result<&mut Book> {
        let owner = self.geni.work_owner()?;
        let log = &mut self.geni_work.log;
        if log.owner.as_ref() != Some(&owner) {
            log.book = self.geni.read_book(&owner).unwrap_or_default();
            log.owner = Some(owner);
        }
        Ok(&mut log.book)
    }

    pub(super) fn has_older_activity(&self) -> bool {
        let owner = self.geni_work.log.owner.as_ref();
        owner.is_some_and(|owner| self.geni.has_earlier_activity(owner))
    }

    fn keep_book(&mut self) {
        let log = &self.geni_work.log;
        if let Some(owner) = &log.owner {
            let _ = self.geni.save_book(owner, &log.book);
        }
    }

    /// The agent that has this work already: one that still runs, or one
    /// whose report is fresh. Nothing is started twice.
    pub(super) fn given_before(
        &mut self,
        question: &Question,
        key: &str,
        report: bool,
    ) -> Option<(Row, bool)> {
        let known = self.geni_work.log.given.iter().rev();
        let (target, at) = known
            .filter(|given| given.key == key)
            .map(|given| (given.target.clone(), given.at))
            .next()?;
        let row = self.current(question, &target).ok()?;
        let runs = row.live() && row.session.state != GoalState::Idle;
        let fresh = report && row.live() && at.elapsed() < FRESH;
        (runs || fresh).then_some((row, runs))
    }

    /// An earlier report answers instead of a new run.
    pub(super) fn note_reuse(&mut self) {
        let day = self.today();
        if let Ok(book) = self.book() {
            book.reuse(&day);
            self.keep_book();
        }
    }

    pub(super) fn note_work(&mut self, note: Note) {
        if let (Some(key), Some(target)) = (&note.given, &note.session) {
            let given = &mut self.geni_work.log.given;
            given.push(Given {
                key: key.clone(),
                at: Instant::now(),
                target: target.clone(),
            });
            if given.len() > GIVEN {
                given.remove(0);
            }
        }
        let entry = Entry {
            at: now(),
            label: crate::credentials::redacted(&note.label, 120),
            detail: crate::credentials::redacted(&note.detail, 240),
            session: note.session,
            show: note.show,
        };
        let Ok(book) = self.book() else {
            return;
        };
        book.add(entry);
        let over = book.over();
        let log = &mut self.geni_work.log;
        if !over.is_empty()
            && let Some(owner) = &log.owner
            // Without the encrypted store, some of them stay in memory.
            && (self.geni.keep_activity(owner, &over).is_ok() || over.len() > MEMORY)
        {
            log.book.shorten();
        }
        self.keep_book();
    }

    /// The commands that someone allowed or denied, here or on a phone.
    pub(super) fn note_decisions(&mut self) {
        let mut decided = Vec::new();
        for (id, journal) in &self.cli {
            let own = journal.take_decisions().into_iter();
            decided.extend(own.map(|allow| (*id, allow)));
        }
        if decided.is_empty() || !self.geni.connection().is_ok_and(|now| now.connected()) {
            return;
        }
        let Ok(groups) = self.groups.read() else {
            return;
        };
        let sessions = Sessions {
            journals: &self.cli,
            groups,
            active_jobs: Default::default(),
        };
        let mut notes = Vec::new();
        for (id, allow) in decided {
            let Ok(detail) = sessions.detail(id, false, None) else {
                continue;
            };
            let cli = self.cli.get(&id).and_then(|one| one.session.cli.as_ref());
            let account = cli.map(|cli| cli.name.clone());
            notes.push(decision(detail.session, &detail.host, account, allow));
        }
        for note in notes {
            self.note_work(note);
        }
    }

    pub(super) fn note_tokens(&mut self, tokens: Tokens) {
        let day = self.today();
        if let Ok(book) = self.book() {
            book.spend(&day, tokens);
            book.last_answer = Some(now());
            self.keep_book();
        }
    }

    pub(super) fn dismiss_insight(&mut self, question: &Question, insight: &str) -> Result<()> {
        // A phone sees fewer alerts, but it dismisses them for everyone.
        question.require(super::Need::Terminal)?;
        if insight.len() <= 400 {
            self.book()?.dismiss(insight);
            self.keep_book();
        }
        Ok(())
    }

    /// The badge stops counting an alert that was on a screen.
    pub(super) fn read_insights(&mut self, insights: &[String]) -> Result<()> {
        let book = self.book()?;
        let mut new = false;
        for insight in insights.iter().filter(|id| id.len() <= 400).take(64) {
            new |= book.read(insight);
        }
        if new {
            self.keep_book();
        }
        Ok(())
    }

    /// The next comparison starts from what someone read just now.
    pub(super) fn remember_rows(&mut self, rows: &[(Row, Option<String>)]) {
        let at = now();
        if rows.is_empty() {
            return;
        }
        if let Ok(book) = self.book() {
            for (row, text) in rows {
                let text = text.as_ref().or(row.detail.as_ref());
                let text = text.map_or("", String::as_str);
                book.see(row.target(), at, row.session.state, text);
            }
            self.keep_book();
        }
    }

    pub(super) fn today(&self) -> String {
        let now = crate::workspace::now();
        self.workspace.scheduled_jobs(now).today
    }
}

/// The last words of the agent, or of the person when it has not answered.
pub(super) fn last_words(detail: &Detail) -> Option<String> {
    let agent = detail.messages.iter().rev().find(|line| !line.user);
    agent.map(|line| line.text.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use togle_session::Provider;

    #[test]
    fn a_decision_names_the_session_its_computer_and_its_account() {
        let target = GoalTarget {
            host: None,
            session: 3,
            version: "1".into(),
        };
        let session = GoalSession {
            target: target.clone(),
            title: "Write the release notes".into(),
            project: "storefront".into(),
            agent: Provider::Claude,
            state: GoalState::Idle,
            review: None,
            can_send: true,
        };
        let note = decision(session.clone(), "Studio PC", Some("Work".into()), true);
        assert_eq!(note.label, "Write the release notes");
        assert_eq!(note.detail, "Command approved · Studio PC · Work");
        assert_eq!(note.session, Some(target));
        let note = decision(session, "Studio PC", None, false);
        assert_eq!(note.detail, "Command denied · Studio PC");
    }
}
