//! The pages of Geni: what needs a decision, what happened, one session with
//! its last words, and the reviews that a button of a page prepares.
use super::{
    Host, Need, Question, Row, agents::Work, decisions, review::Draft, schedules, sessions, tasks,
    told,
};
use crate::geni::goals::Sessions;
use anyhow::Result;
use std::cmp::Reverse;
#[cfg(feature = "reach-setup")]
use std::time::Duration;
use togle_session::{
    geni_work::{CHANGED, Detail, Entry, Insight, Overview, Response, Run, Wish},
    goals::GoalTarget,
};

#[cfg(feature = "reach-setup")]
const RECENT: Duration = Duration::from_secs(10);
const ENTRIES: usize = 40;
/// Names no entry, so the older history starts with its newest one.
const NEWEST: &str = "newest";

/// A phone sees the entries of sessions that it may see.
fn shared(question: &Question, entries: &mut Vec<Entry>) {
    if question.viewer.phone().is_some() {
        entries.retain(|entry| {
            let known = |target| question.position(target).is_some();
            entry.session.as_ref().is_some_and(known)
        });
    }
}
/// Something that happened less than two minutes ago is news.
const NEWS: u64 = 120_000;

impl Host {
    /// What a person reads first. Reports of paired computers are the last
    /// known ones. The page asks again while they arrive.
    pub(super) fn work_overview(&mut self, question: &mut Question) -> Result<Response> {
        #[cfg(feature = "reach-setup")]
        let checking = !self.look_again(question, RECENT);
        #[cfg(not(feature = "reach-setup"))]
        let checking = false;
        let mut overview = self.overview(question)?;
        overview.checking = checking;
        Ok(Response::Overview {
            overview: Box::new(overview),
        })
    }

    /// The sessions behind the pages, the ones that wait first.
    pub(super) fn work_sessions(&mut self, question: &mut Question) -> Result<Response> {
        #[cfg(feature = "reach-setup")]
        let checking = !self.look_again(question, RECENT);
        #[cfg(not(feature = "reach-setup"))]
        let checking = false;
        let rows = self.work_rows(&question.viewer, question.rights)?;
        #[cfg(feature = "reach-setup")]
        {
            question.missing = self.geni_work.fleet.missing(question.viewer.phone());
        }
        Ok(Response::Sessions {
            rows: rows.into_iter().map(Row::update).collect(),
            checking,
            missing: question.missing.clone(),
        })
    }

    pub(super) fn overview(&mut self, question: &mut Question) -> Result<Overview> {
        if question.rows.is_empty() {
            question.rows = self.work_rows(&question.viewer, question.rights)?;
        }
        #[cfg(feature = "reach-setup")]
        {
            question.missing = self.geni_work.fleet.missing(question.viewer.phone());
        }
        let insights = self.insights(question)?;
        let activity = self.entries(question)?;
        let earlier = self.has_earlier_entries(activity.len());
        let connection = self.geni.connection()?;
        let audience = question
            .viewer
            .audience(question.rights.allow(Need::Terminal));
        let goal = self.geni.goal_brief(&audience).map(|(title, _)| title);
        let host = crate::computer::label();
        let (mut runs, mut next_run) = (Vec::new(), None);
        if question.rights.allow(Need::Tasks) {
            for job in self.jobs_for(question) {
                if job.enabled {
                    next_run = next_run.into_iter().chain(job.next_at).min();
                }
                let Some(run) = job.latest.as_ref().filter(|run| run.state.active()) else {
                    continue;
                };
                let agent = self.agent_name(&job.schedule.profile);
                runs.push(Run {
                    title: crate::credentials::redacted(&job.schedule.title, 120),
                    detail: format!("{agent} · {host} · {}", schedules::state(run.state)),
                    session: None,
                });
            }
        }
        let day = self.today();
        let (mut last_answer, mut today) = (None, None);
        if let Ok(book) = self.book() {
            last_answer = book.last_answer;
            today = (book.spent.day == day).then(|| book.spent.today());
        }
        let mut overview = Overview {
            host,
            model: connection.display_model().map(str::to_owned),
            goal,
            runs,
            next_run,
            insights,
            activity,
            earlier,
            missing: question.missing.clone(),
            last_answer,
            today,
            ..Overview::default()
        };
        let next = next_run.map(|at| self.local_time(at));
        (overview.headline, overview.caption) = words(
            &overview,
            question.rows.iter().filter(|row| row.live()).count(),
            next,
            connection.connected(),
        );
        Ok(overview)
    }

    /// Reviewed changes, newest first. A phone sees the ones in sessions that
    /// it may see.
    pub(super) fn entries(&mut self, question: &Question) -> Result<Vec<Entry>> {
        let mut entries = self
            .book()
            .map(|book| book.entries.clone())
            .unwrap_or_default();
        shared(question, &mut entries);
        entries.sort_by_key(|entry| Reverse(entry.at));
        entries.truncate(ENTRIES);
        Ok(entries)
    }

    fn has_earlier_entries(&mut self, shown: usize) -> bool {
        let Ok(book) = self.book() else {
            return false;
        };
        if book.entries.len() > shown {
            return true;
        }
        self.has_older_activity()
    }

    /// What happened before the entries of an overview: first the ones that
    /// the book still has, then the ones that left it.
    pub(super) fn earlier_entries(
        &mut self,
        question: &mut Question,
        before: String,
    ) -> Result<Response> {
        if question.rows.is_empty() {
            question.rows = self.work_rows(&question.viewer, question.rights)?;
        }
        let mut entries = self.book()?.entries.clone();
        let owner = self.geni.work_owner()?;
        let mut next = Some(before).filter(|before| !before.is_empty());
        if next.is_none() {
            shared(question, &mut entries);
            entries.sort_by_key(|entry| Reverse(entry.at));
            entries.drain(..entries.len().min(ENTRIES));
            let more = self.geni.has_earlier_activity(&owner);
            next = more.then(|| NEWEST.to_owned());
        } else {
            entries.clear();
        }
        while entries.is_empty()
            && let Some(before) = next
        {
            (entries, next) = self.geni.earlier_activity(&owner, &before, ENTRIES)?;
            shared(question, &mut entries);
        }
        Ok(Response::Activity { entries, next })
    }

    pub(super) fn work_session(
        &mut self,
        question: &mut Question,
        target: &GoalTarget,
    ) -> Result<Response> {
        #[cfg(feature = "reach-setup")]
        if let Some(host) = &target.host {
            use crate::geni::goals::remote::Reading;
            let computer = self
                .geni_work
                .fleet
                .computer(question.viewer.phone(), host)
                .ok_or_else(|| told("This computer is not connected."))?
                .clone();
            let reading = Reading::start(&self.reach_setup, &computer, target, None)?;
            return self.wait_for(question, super::review::Pending::Session(reading));
        }
        let row = self.current(question, target)?;
        let detail = if self.cli.contains_key(&target.session) {
            let sessions = Sessions {
                journals: &self.cli,
                groups: self.groups.read()?,
                active_jobs: Default::default(),
            };
            let terminal = question.rights.allow(Need::Terminal);
            sessions.detail(target.session, terminal, None)?
        } else {
            self.read_resting(&row, None)?
        };
        self.session_page(question, detail)
    }

    /// Someone reads this session now, so the next comparison starts here.
    pub(super) fn session_page(&mut self, question: &Question, detail: Detail) -> Result<Response> {
        question.require(Need::Chat)?;
        let words = super::log::last_words(&detail);
        self.remember_rows(&[(Row::from_detail(&detail), words)]);
        Ok(Response::Session {
            detail: Box::new(detail),
        })
    }

    /// The review behind a button. It is prepared from the state right now.
    pub(super) fn prepare_wish(&mut self, question: &mut Question, wish: Wish) -> Result<Response> {
        #[cfg(feature = "reach-setup")]
        if elsewhere(&wish) && !self.look_again(question, Duration::from_secs(5)) {
            return self.wait_for(question, super::review::Pending::Wish(wish));
        }
        let draft = self.wish(question, wish)?;
        question.require(draft.need)?;
        let review = Box::new(self.hold(question, draft)?);
        Ok(Response::Review { review })
    }

    fn wish(&mut self, question: &mut Question, wish: Wish) -> Result<Draft> {
        question.rows = self.work_rows(&question.viewer, question.rights)?;
        let row = |target: &GoalTarget| {
            question
                .position(target)
                .map(|index| question.rows[index].clone())
                .ok_or_else(|| told("This session is no longer available."))
        };
        let open = |row: &Row, id: &str| {
            let open = row.marks.open.iter().find(|open| open.id == id);
            open.cloned().ok_or_else(|| told(CHANGED))
        };
        match wish {
            Wish::Message { target } => sessions::message(question, &row(&target)?, "", false),
            Wish::Stop { target, keep } => {
                let keep = keep.map(|keep| row(&keep)).transpose()?;
                sessions::stop(&row(&target)?, keep.as_ref())
            }
            Wish::Reply {
                target,
                request,
                choice,
            } => {
                let row = row(&target)?;
                let open = open(&row, &request)?;
                if choice.is_some() {
                    sessions::choose(question, &row, &open, choice)
                } else {
                    sessions::answer(question, &row, &open, "")
                }
            }
            Wish::Decide {
                target,
                request,
                allow,
            } => {
                let row = row(&target)?;
                decisions::decide(&row, &open(&row, &request)?, allow)
            }
            Wish::Yolo { target, enabled } => decisions::yolo(&row(&target)?, enabled),
            Wish::Together { insight } => {
                let alerts = self.insights(question)?;
                let same = |alert: &&Insight| alert.id == insight;
                let alert = alerts.iter().find(same).ok_or_else(|| told(CHANGED))?;
                let rows: Vec<_> = alert
                    .sources
                    .iter()
                    .filter_map(|source| question.position(&source.target))
                    .map(|index| question.rows[index].clone())
                    .collect();
                sessions::together(question, &rows, "")
            }
            Wish::Delegate {
                kind,
                sources,
                text,
            } => {
                let ids: Vec<_> = sources
                    .iter()
                    .filter_map(|target| question.id(target))
                    .collect();
                let work = Work {
                    kind,
                    title: None,
                    text: text.as_deref().unwrap_or_default(),
                    worker: None,
                    sources: ids.iter().map(String::as_str).collect(),
                    when: None,
                };
                self.delegation(question, work)
            }
            Wish::CloseTodo { task } => {
                let task = self.task_number(question, Some(task))?;
                Ok(tasks::close(question, &task, true))
            }
        }
    }
}

/// Whether another computer has to confirm its state first.
#[cfg(feature = "reach-setup")]
fn elsewhere(wish: &Wish) -> bool {
    match wish {
        Wish::Message { target }
        | Wish::Stop { target, .. }
        | Wish::Reply { target, .. }
        | Wish::Decide { target, .. }
        | Wish::Yolo { target, .. } => target.host.is_some(),
        Wish::Together { .. } => true,
        Wish::Delegate { .. } | Wish::CloseTodo { .. } => false,
    }
}

/// The status line: what waits for a person, what runs, or what comes next.
fn words(
    overview: &Overview,
    watched: usize,
    next: Option<String>,
    connected: bool,
) -> (String, String) {
    let line = |headline: &str, caption: String| (headline.to_owned(), caption);
    if !connected {
        let caption = format!("Check the connection on {}", overview.host);
        return line("AI connection offline", caption);
    }
    let urgent = |insight: &&Insight| insight.urgent();
    if let Some(insight) = overview.insights.iter().find(urgent) {
        return line("Waiting for your decision", insight.title.clone());
    }
    if let Some(run) = overview.runs.first() {
        return line(
            "Following delegated work",
            format!("{} · {}", run.title, run.detail),
        );
    }
    let news = overview
        .activity
        .first()
        .filter(|entry| super::log::now().saturating_sub(entry.at) < NEWS);
    let caption = match (news, next) {
        (Some(entry), _) => format!("{} · {}", entry.label, entry.detail),
        (None, Some(next)) => format!("Next job · {next}"),
        (None, None) => "Local checks · AI idle".into(),
    };
    match watched {
        0 => line("No sessions to watch", caption),
        1 => line("Watching 1 session for blockers", caption),
        count => line(&format!("Watching {count} sessions for blockers"), caption),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use togle_session::geni_work::InsightKind;

    #[test]
    fn the_status_line_names_the_most_important_thing() {
        let mut overview = Overview {
            host: "DESK".into(),
            ..Overview::default()
        };
        let say = |overview: &Overview, watched, next: Option<&str>| {
            let (headline, caption) = words(overview, watched, next.map(str::to_owned), true);
            format!("{headline} / {caption}")
        };
        assert_eq!(
            say(&overview, 0, None),
            "No sessions to watch / Local checks · AI idle"
        );
        assert_eq!(
            say(&overview, 3, Some("2026-12-24 09:00")),
            "Watching 3 sessions for blockers / Next job · 2026-12-24 09:00"
        );
        overview.runs.push(Run {
            title: "Release check".into(),
            detail: "Work · Codex · DESK · Working".into(),
            session: None,
        });
        assert_eq!(
            say(&overview, 3, None),
            "Following delegated work / Release check · Work · Codex · DESK · Working"
        );
        overview.insights.push(Insight {
            id: "task/1".into(),
            kind: InsightKind::Blocked,
            priority: 2,
            title: "Codex · VEGA needs approval".into(),
            detail: String::new(),
            action: "Review request".into(),
            sources: Vec::new(),
            wish: None,
            show: None,
            later: None,
            unread: true,
        });
        assert_eq!(
            say(&overview, 3, None),
            "Waiting for your decision / Codex · VEGA needs approval"
        );
        let (headline, caption) = words(&overview, 3, None, false);
        assert_eq!(headline, "AI connection offline");
        assert_eq!(caption, "Check the connection on DESK");
    }
}
