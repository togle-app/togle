//! Alerts that this computer finds by itself, without a model: agents that
//! wait, the same question twice, duplicate work, a cleanup in a project that
//! is still in use, scheduled runs, a low allowance and the next meeting.
use super::{
    Host, Need, Question, Row, agents::Worker, inbox::Found, meetings::Event,
    sessions::same_question,
};
use crate::credentials::redacted;
use anyhow::Result;
use regex::Regex;
use std::{cmp::Reverse, collections::BTreeMap, sync::LazyLock};
use togle_session::{
    JobRun, JobState, MeetingSourceId, ScheduledJob, Service, TerminalNeed,
    geni_work::{Delegated, Insight, InsightKind, Open, Place, Show, Wish},
    goals::GoalState,
};

const DAY: i64 = 24 * 60 * 60;
/// So much of a notice fits on a card.
const NOTICE: usize = 400;
/// From this share of a plan on, the rest is worth planning.
const LOW: u16 = 20;

macro_rules! pattern {
    ($name:ident, $text:expr) => {
        static $name: LazyLock<Regex> =
            LazyLock::new(|| Regex::new($text).expect("a valid pattern"));
    };
}

pattern!(
    PROBLEM,
    r"(?i)\b(?:i(?:'|’)?m blocked|tests? (?:have )?(?:failed|are failing)|cannot proceed|build failed|blocked by|waiting for (?:approval|access))\b"
);
pattern!(FINE, r"(?i)\bno tests? (?:have )?failed\b");
pattern!(REVIEW, r"(?i)\b(?:ready for review|review requested)\b");
// One answer fits several agents only when nothing depends on the place.
pattern!(
    SPECIFIC,
    r"(?i)\b(?:approve|permission|allow|deny|deploy|publish|delete|proceed|password|access|install|execute|run|yolo|secret|it|that|this|these|those|here|there|them)\b"
);
pattern!(
    CLEANUP,
    r"(?i)(?:^|[\s;&|(])(?:rm|rmdir|remove-item|del)\s|\bgit\s+clean\b|\b(?:delete|clean)\b"
);
pattern!(
    DATABASE,
    r"(?i)\b(?:database|migrat\w*|drop|truncate|prod(?:uction)?)\b"
);

/// What the rules look at. The host collects it, so they need no lock.
#[derive(Default)]
pub(super) struct Scene {
    pub rows: Vec<Row>,
    /// Jobs with their earlier runs, newest first.
    pub jobs: Vec<(ScheduledJob, Vec<JobRun>)>,
    pub workers: Vec<Worker>,
    pub events: Vec<Event>,
    pub inbox: Vec<Found>,
    pub computer: String,
    /// Unix time in seconds.
    pub now: i64,
    /// The share of a plan that stays for the person, in percent.
    pub reserve: u16,
}

impl Host {
    /// Alerts without the ones that a person dismissed.
    pub(super) fn insights(&mut self, question: &mut Question) -> Result<Vec<Insight>> {
        let scene = self.scene(question);
        let mut found = find(&scene);
        if let Ok(book) = self.book() {
            found.retain(|insight| !book.dismissed.contains(&insight.id));
            for insight in &mut found {
                insight.unread = !book.read.contains(&insight.id);
            }
        }
        Ok(found)
    }

    fn scene(&mut self, question: &mut Question) -> Scene {
        let now = crate::workspace::now();
        let mut history = self.workspace.scheduled_jobs(now).history;
        let tasks = question.rights.allow(Need::Tasks);
        let jobs = if tasks {
            self.jobs_for(question)
        } else {
            Vec::new()
        };
        if question.rights.allow(Need::Calendar) {
            self.find_events(question);
        }
        let workers = match () {
            () if !question.rights.allow(Need::Start) => Vec::new(),
            () if question.staffed => question.crew.clone(),
            () => self.crew(question),
        };
        Scene {
            rows: question
                .rows
                .iter()
                .filter(|row| row.live())
                .cloned()
                .collect(),
            jobs: jobs
                .into_iter()
                .map(|job| {
                    let mut runs = history.remove(&job.id).unwrap_or_default();
                    runs.extend(job.latest.clone());
                    runs.sort_by_key(|run| Reverse((run.at, run.id)));
                    runs.dedup_by_key(|run| run.id);
                    (job, runs)
                })
                .collect(),
            workers,
            events: question.events.clone(),
            inbox: if question.rights.allow(Need::Inbox) {
                self.inbox_items(question)
            } else {
                Vec::new()
            },
            computer: crate::computer::label(),
            now,
            reserve: self.control.reserve(),
        }
    }
}

/// The most urgent ones first.
pub(super) fn find(scene: &Scene) -> Vec<Insight> {
    let mut found = Vec::new();
    let asked = shared_questions(scene, &mut found);
    waiting(scene, &asked, &mut found);
    cleanups(scene, &mut found);
    duplicates(scene, &mut found);
    runs(scene, &mut found);
    findings(scene, &mut found);
    allowances(scene, &mut found);
    meetings(scene, &mut found);
    found.sort_by_key(|insight| insight.priority);
    found
}

/// The rows of one alert and what it says. The rest has a usual value.
fn alert(
    kind: InsightKind,
    priority: u8,
    id: String,
    title: String,
    detail: impl Into<String>,
    rows: &[&Row],
) -> Insight {
    Insight {
        id,
        kind,
        priority,
        title,
        detail: detail.into(),
        action: "Review session".into(),
        sources: rows.iter().map(|row| row.session.clone()).collect(),
        wish: None,
        show: None,
        later: None,
        unread: false,
    }
}

/// The state that an alert is about. Another turn makes another alert.
fn state(row: &Row) -> String {
    let turn = row.marks.turn.clone();
    let turn = turn.unwrap_or_else(|| row.updated_at.to_string());
    format!("{}/{turn}", row.target().key())
}

fn shareable(open: &Open) -> bool {
    open.unseen().is_none()
        && open.writes()
        && open.offers().is_empty()
        && (20..=1_000).contains(&open.words().chars().count())
        && !SPECIFIC.is_match(open.words())
}

/// Agents that asked the same thing. Returns the rows that need no alert of
/// their own.
fn shared_questions(scene: &Scene, found: &mut Vec<Insight>) -> Vec<String> {
    let mut groups: BTreeMap<String, Vec<&Row>> = BTreeMap::new();
    for row in &scene.rows {
        if let [open] = row.marks.open.as_slice()
            && row.waiting()
            && shareable(open)
        {
            groups.entry(same_question(open)).or_default().push(row);
        }
    }
    let mut asked = Vec::new();
    for rows in groups.into_values().filter(|rows| rows.len() > 1) {
        let rows = &rows[..rows.len().min(12)];
        let states: Vec<_> = rows.iter().map(|row| state(row)).collect();
        let id = format!("question/{}", states.join("+"));
        let title = format!("{} agents asked the same question", rows.len());
        let detail = redacted(&rows[0].marks.open[0].text, 240);
        found.push(Insight {
            action: "Answer together".into(),
            wish: Some(Wish::Together {
                insight: id.clone(),
            }),
            ..alert(InsightKind::Question, 2, id, title, detail, rows)
        });
        asked.extend(rows.iter().map(|row| row.target().key()));
    }
    asked
}

/// Whether a meeting that starts soon uses this session.
fn before_meeting(scene: &Scene, row: &Row) -> bool {
    row.target().host.is_none()
        && scene.events.iter().any(|event| {
            event
                .start
                .is_some_and(|start| (scene.now..scene.now + DAY).contains(&start))
                && event
                    .sources
                    .contains(&MeetingSourceId::Agent(row.target().session))
        })
}

fn waiting(scene: &Scene, asked: &[String], found: &mut Vec<Insight>) {
    let day = scene.now.saturating_sub(DAY).max(0) as u64 * 1000;
    for row in &scene.rows {
        if asked.contains(&row.target().key()) {
            continue;
        }
        let said = row.detail.as_deref().filter(|_| row.updated_at >= day);
        let (kind, words, blocks) = match (row.session.state, row.marks.need) {
            (GoalState::Waiting, Some(TerminalNeed::Approval)) => {
                (InsightKind::Blocked, "needs approval", true)
            }
            (GoalState::Waiting, Some(TerminalNeed::Answer)) => {
                (InsightKind::Question, "needs an answer", true)
            }
            (GoalState::Waiting, Some(TerminalNeed::SignIn)) => {
                (InsightKind::Blocked, "needs a sign-in", true)
            }
            (GoalState::Waiting, _) => (InsightKind::Waiting, "is waiting", false),
            _ if said.is_some_and(|text| PROBLEM.is_match(text) && !FINE.is_match(text)) => {
                (InsightKind::Blocked, "reported a problem", true)
            }
            _ if said.is_some_and(|text| REVIEW.is_match(text)) => {
                (InsightKind::Waiting, "requested a review", false)
            }
            _ => continue,
        };
        let meeting = before_meeting(scene, row);
        let priority = match (meeting, blocks) {
            (true, _) => 1,
            (false, true) => 2,
            (false, false) => 4,
        };
        let before = if meeting { "Before meeting · " } else { "" };
        let title = format!("{before}{} {words}", row.place());
        let id = format!("task/{}", state(row));
        let mut detail = row.session.title.clone();
        let mut insight = alert(kind, priority, id, title, String::new(), &[row]);
        if let [open] = row.marks.open.as_slice() {
            if open.writes() {
                insight.action = "Answer".into();
                insight.wish = Some(Wish::Reply {
                    target: row.target().clone(),
                    request: open.id.clone(),
                    choice: None,
                });
            } else {
                insight.action = "Review request".into();
            }
            detail = format!("{detail} · {}", redacted(&open.text, 160));
            if says(open, &DATABASE, "database") {
                detail.push_str(" · Confirm the target database first.");
            }
        } else if let Some(text) = said {
            detail = format!("{detail} · {}", redacted(text, 160));
        }
        insight.detail = detail;
        found.push(insight);
    }
}

/// The warning comes from the whole command, also when only a part shows here.
fn says(open: &Open, pattern: &Regex, warning: &str) -> bool {
    let warns = |why: &str| why.contains(warning);
    !open.question && (pattern.is_match(open.words()) || open.danger().is_some_and(warns))
}

/// A command that deletes files while a test or a build of another agent runs
/// in the same project.
fn cleanups(scene: &Scene, found: &mut Vec<Insight>) {
    for row in &scene.rows {
        let deletes = |open: &Open| says(open, &CLEANUP, "deletes files");
        if !row.marks.open.iter().any(deletes) {
            continue;
        }
        let other = scene.rows.iter().find(|other| {
            !other.target().same(row.target())
                && other.host == row.host
                && other.project.eq_ignore_ascii_case(&row.project)
                && other.marks.checking
        });
        let Some(other) = other else {
            continue;
        };
        let id = format!("overlap/{}+{}", state(row), other.target().key());
        let title = format!("Wait before cleaning up {}", row.project);
        let detail = format!(
            "{} is still working in this project. Check the paths before approving the cleanup.",
            other.place()
        );
        found.push(Insight {
            action: "Review request".into(),
            ..alert(InsightKind::Overlap, 1, id, title, detail, &[row, other])
        });
    }
}

fn duplicates(scene: &Scene, found: &mut Vec<Insight>) {
    let mut groups: BTreeMap<&str, Vec<&Row>> = BTreeMap::new();
    for row in &scene.rows {
        if let Some(task) = &row.marks.task
            && row.session.state == GoalState::Working
            && row.marks.queued == 0
        {
            groups.entry(task).or_default().push(row);
        }
    }
    for (task, mut rows) in groups {
        // The one that started first has done the most.
        rows.sort_by_key(|row| (row.target().session, row.target().host.clone()));
        let [first, second, ..] = rows.as_slice() else {
            continue;
        };
        let mut pair = [first.target().key(), second.target().key()];
        pair.sort();
        let id = format!("pair/{}/{task}", pair.join("+"));
        let detail = format!(
            "{} is working on the same request. Compare both runs before stopping {}.",
            first.place(),
            second.place()
        );
        let stop = second.marks.can_stop.then(|| Wish::Stop {
            target: second.target().clone(),
            keep: Some(first.target().clone()),
        });
        found.push(Insight {
            action: "Compare sessions".into(),
            wish: stop,
            ..alert(
                InsightKind::Duplicate,
                3,
                id,
                "Two agents have the same task".into(),
                detail,
                &[first, second],
            )
        });
    }
}

fn runs(scene: &Scene, found: &mut Vec<Insight>) {
    for (job, runs) in &scene.jobs {
        let Some(run) = runs.first() else {
            continue;
        };
        if run.at < scene.now - DAY {
            continue;
        }
        let name = redacted(&job.schedule.title, 120);
        let id = format!("run/{}/{}", job.id, run.id);
        let row = run.session.and_then(|session| {
            scene
                .rows
                .iter()
                .find(|row| row.target().host.is_none() && row.target().session == session)
        });
        let report = |priority, title: String| Insight {
            action: "View report".into(),
            show: Some(match row {
                Some(row) => Show::Session {
                    target: row.target().clone(),
                },
                None => Show::open(Place::Calls),
            }),
            ..alert(
                if priority < 8 {
                    InsightKind::Failure
                } else {
                    InsightKind::Result
                },
                priority,
                id.clone(),
                title,
                format!("Review the worker’s report on {}.", scene.computer),
                &row.into_iter().collect::<Vec<_>>(),
            )
        };
        match run.state {
            JobState::Failed | JobState::Interrupted => {
                found.push(report(2, format!("{name} needs attention")));
            }
            // An inbox check fills Inbox, and a brief appears in its meeting.
            JobState::Finished
                if job.schedule.service.is_none() && job.schedule.meeting.is_none() =>
            {
                found.push(report(8, format!("{name} is ready")));
            }
            JobState::Skipped => {
                let missed = runs.iter().take_while(|run| run.state == JobState::Skipped);
                let missed = missed.count();
                // It can quote an error, and a phone shows it too.
                let why = run.notice.as_deref().map_or_else(
                    || "The computer was not ready.".to_owned(),
                    |notice| crate::credentials::redacted(notice, NOTICE),
                );
                let (priority, title, detail) = if missed > 1 {
                    (
                        4,
                        format!("Adjust {name}?"),
                        format!(
                            "Skipped {missed} times in a row. {why} Try a different time or pause the schedule."
                        ),
                    )
                } else {
                    (6, format!("Skipped {name}"), why)
                };
                found.push(Insight {
                    action: "View schedule".into(),
                    show: Some(Show::open(Place::Calls)),
                    ..alert(InsightKind::Schedule, priority, id, title, detail, &[])
                });
            }
            _ => {}
        }
    }
}

/// Urgent findings of an inbox check that nobody has handled or put off.
fn findings(scene: &Scene, found: &mut Vec<Insight>) {
    let open = |row: &&Found| row.item.urgent && row.item.is_open(scene.now);
    let new = |row: &&Found| row.at.checked_at > scene.now - DAY;
    let urgent = scene.inbox.iter().filter(open).filter(new);
    for row in urgent.take(3) {
        let at = &row.at;
        let id = format!(
            "inbox/{}/{}/{}/{}",
            at.job, at.checked_at, at.index, at.version
        );
        let service = row.job.schedule.service.map_or("Inbox", Service::label);
        found.push(Insight {
            action: "Open".into(),
            show: Some(Show::open(Place::Inbox)),
            ..alert(
                InsightKind::Result,
                1,
                id,
                redacted(&row.item.title, 140),
                format!("{service} · {}", redacted(&row.item.next, 200)),
                &[],
            )
        });
    }
}

fn allowances(scene: &Scene, found: &mut Vec<Insight>) {
    let limit = LOW.max(scene.reserve);
    for (index, worker) in scene.workers.iter().enumerate() {
        let Some(left) = worker.left().filter(|left| *left <= limit) else {
            continue;
        };
        // One account can work in several projects.
        if scene.workers[..index]
            .iter()
            .any(|known| known.key == worker.key)
        {
            continue;
        }
        let able = |other: &&Worker| {
            other.key != worker.key
                && other.automatic
                && !other.busy
                && other.left().is_some_and(|left| left > limit)
        };
        let better = scene.workers.iter().any(|other| able(&other));
        let id = format!("budget/{}/{}", worker.key, left / 5);
        let title = format!("{} allowance is low", worker.computer);
        let detail = format!(
            "{} · {left}% remaining · {}% reserve",
            worker.name, scene.reserve
        );
        let priority = if left <= scene.reserve { 5 } else { 7 };
        let mut insight = alert(InsightKind::Capacity, priority, id, title, detail, &[]);
        if better {
            insight.action = "Review delegation".into();
            insight.wish = Some(Wish::Delegate {
                kind: Delegated::Release,
                sources: Vec::new(),
                text: None,
            });
        } else {
            insight.action = "Compare usage".into();
        }
        insight.show = Some(Show::open(Place::Usage));
        found.push(insight);
    }
}

fn meetings(scene: &Scene, found: &mut Vec<Insight>) {
    let next = scene.events.iter().find(|event| {
        !event.ready
            && event
                .start
                .is_some_and(|start| (scene.now..scene.now + DAY).contains(&start))
    });
    let Some(event) = next else {
        return;
    };
    let id = match (&event.calendar, event.meeting) {
        (Some(calendar), _) => format!("event/{}/{}", calendar.job, calendar.event),
        (None, Some((id, _))) => format!("event/{id}"),
        (None, None) => return,
    };
    let detail = if event.sources.is_empty() {
        "Choose the sessions to include in your private brief."
    } else {
        "Turn the linked sessions into a brief and check open decisions."
    };
    let title = format!("Prepare for {}", event.title);
    found.push(Insight {
        action: "Prepare".into(),
        show: Some(match event.meeting {
            Some((id, _)) => Show::Meeting { id },
            None => Show::open(Place::Meetings),
        }),
        ..alert(InsightKind::Meeting, 9, id, title, detail, &[])
    });
}

#[cfg(test)]
mod tests {
    use super::super::{agents::tests::worker, tests::row};
    use super::*;
    use togle_session::{Repeat, Schedule, geni_work::Whole};

    const NOW: i64 = 1_800_000_000;

    fn scene(rows: Vec<Row>) -> Scene {
        Scene {
            rows,
            computer: "DESK".into(),
            now: NOW,
            reserve: togle_session::checks::RESERVE,
            ..Scene::default()
        }
    }

    fn asks(mut row: Row, text: &str) -> Row {
        row.session.state = GoalState::Waiting;
        row.marks.need = Some(TerminalNeed::Answer);
        row.marks.open = vec![Open {
            id: "1:q".into(),
            question: true,
            text: text.into(),
            whole: Some(Box::new(Whole {
                text: text.into(),
                free: true,
                ..Whole::default()
            })),
            seal: Some("a".repeat(64)),
            ..Open::default()
        }];
        row
    }

    fn wants(mut row: Row, command: &str) -> Row {
        row.session.state = GoalState::Waiting;
        row.marks.need = Some(TerminalNeed::Approval);
        row.marks.open = vec![Open {
            id: "2".into(),
            text: command.into(),
            approve: true,
            refuse: true,
            ..Open::default()
        }];
        row
    }

    fn at(mut row: Row) -> Row {
        row.updated_at = NOW as u64 * 1000;
        row
    }

    #[test]
    fn the_same_question_twice_is_one_alert() {
        let text = "Which currency should the export use?";
        let rows = vec![
            asks(row(1, "Export", "DESK", GoalState::Waiting), text),
            asks(
                row(2, "Import", "VEGA", GoalState::Waiting),
                "Which  currency should the export use",
            ),
            asks(
                row(3, "Docs", "DESK", GoalState::Waiting),
                "Should I delete this folder now?",
            ),
        ];
        let found = find(&scene(rows));
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].title, "2 agents asked the same question");
        assert_eq!(found[0].sources.len(), 2);
        assert!(
            matches!(&found[0].wish, Some(Wish::Together { insight }) if *insight == found[0].id)
        );
        assert_eq!(found[1].title, "Codex · DESK needs an answer");
        assert_eq!(found[1].action, "Answer");
        // A question that depends on its place never gets one answer for all.
        let local = "Should I delete this folder now?";
        let rows = vec![
            asks(row(1, "Export", "DESK", GoalState::Waiting), local),
            asks(row(2, "Import", "DESK", GoalState::Waiting), local),
        ];
        let found = find(&scene(rows));
        assert!(found.iter().all(|insight| insight.sources.len() == 1));
    }

    #[test]
    fn a_cleanup_waits_for_the_tests_of_the_same_project() {
        let mut busy = row(2, "Tests", "DESK", GoalState::Working);
        busy.marks.checking = true;
        let clean = wants(row(1, "Tidy", "DESK", GoalState::Waiting), "rm -rf target");
        let found = find(&scene(vec![clean.clone(), busy.clone()]));
        assert_eq!(found[0].title, "Wait before cleaning up Menu");
        assert_eq!(found[0].priority, 1);
        // The same project on another computer has its own files.
        busy.host = "VEGA".into();
        let found = find(&scene(vec![clean, busy]));
        assert!(
            found
                .iter()
                .all(|insight| insight.kind != InsightKind::Overlap)
        );
        assert_eq!(found[0].action, "Review request");
    }

    /// Only its first words show here, but its computer read all of it.
    #[test]
    fn a_cleanup_at_the_end_of_a_long_command_waits_too() {
        let mut busy = row(2, "Tests", "DESK", GoalState::Working);
        busy.marks.checking = true;
        let mut long = wants(row(1, "Tidy", "DESK", GoalState::Waiting), "echo a…");
        assert!(
            find(&scene(vec![long.clone(), busy.clone()]))
                .iter()
                .all(|insight| insight.kind != InsightKind::Overlap)
        );
        long.marks.open[0].warning = Some("It deletes files or folders for good.".into());
        let found = find(&scene(vec![long, busy]));
        assert_eq!(found[0].title, "Wait before cleaning up Menu");
    }

    #[test]
    fn two_runs_of_one_task_offer_to_stop_the_later_one() {
        let task = Some("t".repeat(64));
        let mut first = row(1, "Export", "DESK", GoalState::Working);
        let mut second = row(2, "Export", "VEGA", GoalState::Working);
        for row in [&mut first, &mut second] {
            row.marks.task.clone_from(&task);
            row.marks.can_stop = true;
        }
        let found = find(&scene(vec![second.clone(), first.clone()]));
        assert_eq!(found.len(), 1);
        let Some(Wish::Stop { target, keep }) = &found[0].wish else {
            panic!("no comparison");
        };
        assert!(target.same(second.target()));
        assert!(keep.as_ref().is_some_and(|keep| keep.same(first.target())));
        // A run with a waiting message is no copy any more.
        second.marks.queued = 1;
        assert!(find(&scene(vec![second, first])).is_empty());
    }

    #[test]
    fn an_old_problem_or_a_passed_test_is_no_alert() {
        let mut stuck = at(row(1, "Export", "DESK", GoalState::Idle));
        stuck.detail = Some("The tests failed in the export step.".into());
        assert_eq!(
            find(&scene(vec![stuck.clone()]))[0].title,
            "Codex · DESK reported a problem"
        );
        stuck.updated_at = (NOW - 2 * DAY) as u64 * 1000;
        assert!(find(&scene(vec![stuck.clone()])).is_empty());
        let mut fine = at(stuck);
        fine.detail = Some("Done. No tests failed.".into());
        assert!(find(&scene(vec![fine.clone()])).is_empty());
        fine.detail = Some("The branch is ready for review.".into());
        let found = find(&scene(vec![fine]));
        assert_eq!(
            (found[0].priority, found[0].action.as_str()),
            (4, "Review session")
        );
    }

    fn job(states: &[JobState]) -> (ScheduledJob, Vec<JobRun>) {
        let runs: Vec<_> = states
            .iter()
            .enumerate()
            .map(|(index, state)| JobRun {
                id: 9 - index as u64,
                at: NOW - 60 - index as i64 * DAY / 2,
                state: *state,
                session: None,
                notice: Some("DESK was asleep.".into()),
            })
            .collect();
        let job = ScheduledJob {
            id: 4,
            version: 1,
            schedule: Schedule {
                title: "Release check".into(),
                instructions: "Check".into(),
                profile: "p".into(),
                folder: "/menu".into(),
                first_day: "2026-12-01".into(),
                time: "09:00".into(),
                timezone: "UTC".into(),
                repeat: Repeat::Daily,
                service: None,
                meeting: None,
            },
            enabled: true,
            enable_on_success: false,
            next_at: None,
            latest: runs.first().cloned(),
        };
        (job, runs)
    }

    #[test]
    fn scheduled_runs_report_results_problems_and_missed_times() {
        for (states, title, action) in [
            (
                vec![JobState::Finished],
                "Release check is ready",
                "View report",
            ),
            (
                vec![JobState::Failed],
                "Release check needs attention",
                "View report",
            ),
            (
                vec![JobState::Skipped, JobState::Finished],
                "Skipped Release check",
                "View schedule",
            ),
            (
                vec![JobState::Skipped; 3],
                "Adjust Release check?",
                "View schedule",
            ),
        ] {
            let mut scene = scene(Vec::new());
            scene.jobs = vec![job(&states)];
            let found = find(&scene);
            assert_eq!(found.len(), 1);
            assert_eq!(
                (found[0].title.as_str(), found[0].action.as_str()),
                (title, action)
            );
        }
        // A phone shows the notice too.
        let mut told = job(&[JobState::Skipped]);
        told.1[0].notice = Some("Sign-in code is 123456".into());
        let mut quiet = scene(Vec::new());
        quiet.jobs = vec![told];
        assert!(!find(&quiet)[0].detail.contains("123456"));
        let mut scene = scene(Vec::new());
        scene.jobs = vec![job(&[JobState::Working])];
        assert!(find(&scene).is_empty());
    }

    #[test]
    fn a_low_allowance_names_the_account_and_the_reserve() {
        let mut low = worker("Codex · Home", "menu", 8, false);
        low.key = "b".repeat(64);
        let mut scene = scene(Vec::new());
        scene.workers = vec![low, worker("Codex · Work", "menu", 80, true)];
        let found = find(&scene);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].title, "DESK allowance is low");
        assert_eq!(
            found[0].detail,
            format!(
                "Codex · Home · 8% remaining · {}% reserve",
                togle_session::checks::RESERVE
            )
        );
        assert_eq!(found[0].action, "Review delegation");
        assert_eq!(found[0].priority, 5);
        scene.workers.pop();
        let found = find(&scene);
        assert_eq!(found[0].action, "Compare usage");
        assert!(found[0].wish.is_none());
        // A phone that may not read the usage hears nothing of it.
        scene.workers[0].private = true;
        assert!(find(&scene).is_empty());
    }

    #[test]
    fn the_next_meeting_comes_last_and_only_until_it_has_a_brief() {
        let mut scene = scene(vec![asks(
            row(1, "Export", "DESK", GoalState::Waiting),
            "Which currency should the export use?",
        )]);
        scene.events = vec![Event {
            meeting: Some((3, 1)),
            calendar: None,
            title: "Planning".into(),
            start: Some(NOW + 3_600),
            sources: vec![MeetingSourceId::Agent(1)],
            ready: false,
        }];
        let found = find(&scene);
        assert_eq!(
            found[0].title,
            "Before meeting · Codex · DESK needs an answer"
        );
        assert_eq!(found[0].priority, 1);
        assert_eq!(found[1].title, "Prepare for Planning");
        assert!(matches!(found[1].show, Some(Show::Meeting { id: 3 })));
        scene.events[0].ready = true;
        assert_eq!(find(&scene).len(), 1);
    }
}
