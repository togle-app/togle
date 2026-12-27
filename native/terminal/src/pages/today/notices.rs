//! What Decisions and Activity list, and which decisions someone has seen.
//! The window gathers the facts. The rules are here.
use super::attention::Press;
use crate::{pages::computers::Place, ui::Symbol, ui::schedule};
use std::collections::HashSet;
use togle_session::{JobState, ScheduledJob};

/// One row, with where a press on it leads.
#[derive(Clone, Debug, PartialEq)]
pub struct Notice<G> {
    /// Changes when there is something new to see. It holds no words of the
    /// thing that the row is about.
    pub key: String,
    pub symbol: Symbol,
    pub title: String,
    pub detail: String,
    /// The word at its end, which says what a press does.
    pub action: &'static str,
    pub goes: G,
}

/// What the row of a waiting request opens, and the word at its end. Only the
/// terminal of an agent can take a permission, so a pending command leads there
/// and nowhere else. A request that leads nowhere has no row.
pub fn opens<T: Clone, L: Clone>(
    presses: &[Press<T, L>],
    place: Option<&Place>,
    waits: bool,
    command: bool,
) -> Option<(Symbol, &'static str, Press<T, L>)> {
    let own = presses.iter().find(|press| {
        matches!(
            press,
            Press::Task(_) | Press::Letter(_) | Press::Accounts(_) | Press::Devices
        )
    });
    let mut agents = presses.iter();
    let lead = own.or_else(|| agents.find(|press| matches!(press, Press::Agent(_))));
    let (symbol, action) = match lead {
        _ if command => (Symbol::Terminal, "Review command"),
        Some(Press::Letter(_)) => (Symbol::Inbox, "Open"),
        Some(Press::Accounts(_) | Press::Devices) => (Symbol::Plug, "Check"),
        _ if waits => (Symbol::Tasks, "Answer"),
        _ => (Symbol::Tasks, "Review"),
    };
    let goes = match (command, place) {
        (true, Some(place)) => Press::Agent(place.clone()),
        _ => lead?.clone(),
    };
    Some((symbol, action, goes))
}

/// A schedule of this computer in Activity. A missed run also needs a
/// decision, only while it is the latest result. Neither row holds the
/// instructions of the job.
pub fn scheduled<G: Clone>(
    job: &ScheduledJob,
    computer: &str,
    clock: impl Fn(i64) -> String,
    goes: G,
) -> (Option<Notice<G>>, Notice<G>) {
    let timing = if job.enabled {
        schedule::timing(job.schedule.repeat, &job.schedule.time)
    } else {
        "Paused".into()
    };
    let mut detail = vec![computer.to_owned(), timing];
    let mut missed = None;
    if let Some(run) = &job.latest {
        let state = match run.state {
            JobState::Starting => "Starting",
            JobState::Working => "Working",
            JobState::Finished => "Finished",
            JobState::Failed => "Failed",
            JobState::Interrupted => "Interrupted",
            JobState::Skipped => "Skipped",
        };
        let when = clock(run.at);
        if run.state == JobState::Skipped {
            missed = Some(Notice {
                key: format!("run:{}:{}", job.id, run.id),
                symbol: Symbol::Clock,
                title: job.schedule.title.clone(),
                detail: format!("Skipped · {when}"),
                action: "History",
                goes: goes.clone(),
            });
        }
        detail.push(format!("{state} · {when}"));
    }
    detail.retain(|part| !part.is_empty());
    let row = Notice {
        key: format!("schedule:{}", job.id),
        symbol: Symbol::Clock,
        title: job.schedule.title.clone(),
        detail: detail.join(" · "),
        action: "Open",
        goes,
    };
    (missed, row)
}

/// A source of the Inbox or the Calendar in Activity. A failed check also asks
/// for a decision, until a check succeeds.
pub fn checked<G: Clone>(
    host: &str,
    title: String,
    detail: String,
    failed: bool,
    goes: G,
) -> (Option<Notice<G>>, Notice<G>) {
    let name = format!("{host}:{title}");
    let retry = failed.then(|| Notice {
        key: format!("retry:{name}"),
        symbol: Symbol::Clock,
        title: title.clone(),
        detail: detail.clone(),
        action: "Review",
        goes: goes.clone(),
    });
    let row = Notice {
        key: format!("source:{name}"),
        symbol: Symbol::Clock,
        title,
        detail,
        action: "Open",
        goes,
    };
    (retry, row)
}

/// An agent that works or waits, as the rules compare them.
#[derive(Clone, Debug, Default)]
pub struct Work {
    pub title: String,
    pub computer: String,
    /// Empty when its computer does not say.
    pub account: String,
    /// The project folder, when known.
    pub folder: Option<String>,
    /// What it asks, when this window has read it.
    pub question: Option<String>,
    /// It works, or a command of it does. Otherwise it waits for someone.
    pub working: bool,
    /// Its turn is over, and only that command still runs.
    pub left: bool,
    /// Its computer does not answer, so this is what it did last.
    pub offline: bool,
}

fn words(text: &str) -> Vec<String> {
    let lower = text.to_lowercase();
    let parts = lower.split(|letter: char| !letter.is_alphanumeric());
    parts
        .filter(|part| !part.is_empty())
        .map(str::to_owned)
        .collect()
}

/// It takes things away, which gets in the way of others in the same project.
fn cleans(title: &str) -> bool {
    let words = words(title);
    let pair = |first: &str, second: &str| {
        words
            .windows(2)
            .any(|two| two[0] == first && two[1] == second)
    };
    words.iter().any(|word| word == "cleanup") || pair("clean", "up") || pair("remove", "unused")
}

/// Another agent of the same account in the same project does what looks like
/// the same thing, or takes things away there.
pub fn overlap(works: &[Work], at: usize) -> Option<String> {
    let own = works.get(at)?;
    own.folder.as_ref()?;
    let other = works.iter().enumerate().find(|(index, other)| {
        *index != at
            && other.account == own.account
            && other.computer == own.computer
            && other.folder == own.folder
            && (words(&other.title) == words(&own.title)
                || cleans(&own.title)
                || cleans(&other.title))
    });
    other.map(|(_, other)| format!("Check overlap with {}", other.title))
}

/// Another waiting agent of the same account asks the same.
pub fn asked_twice(works: &[Work], at: usize) -> bool {
    let Some(own) = works.get(at).filter(|own| !own.working) else {
        return false;
    };
    let Some(question) = own.question.as_deref().map(words) else {
        return false;
    };
    works.iter().enumerate().any(|(index, other)| {
        index != at
            && !other.working
            && other.account == own.account
            && other.question.as_deref().map(words).as_ref() == Some(&question)
    })
}

/// What a waiting request has to add to its details.
pub fn besides(works: &[Work], at: usize, command: bool) -> Option<String> {
    if command {
        Some("Command pending".into())
    } else if asked_twice(works, at) {
        Some("Another agent asks the same question".into())
    } else {
        overlap(works, at)
    }
}

/// "My computer · Work · Working"
pub fn running(work: &Work) -> String {
    let now = if work.offline {
        "Last known · Offline"
    } else if work.left {
        "Waiting"
    } else {
        "Working"
    };
    let parts = [work.computer.as_str(), work.account.as_str(), now];
    let parts = parts.into_iter().filter(|part| !part.is_empty());
    parts.collect::<Vec<_>>().join(" · ")
}

/// Activity offers a brief for a meeting of the next day that has none. It is
/// never a decision. Times are in seconds.
pub fn wants_brief(start: i64, now: i64, unprepared: bool) -> bool {
    unprepared && (0..86_400).contains(&(start - now))
}

/// The decisions that were on the screen of this window.
#[derive(Debug, Default)]
pub struct Marks(HashSet<String>);

impl Marks {
    pub fn seen(&self, key: &str) -> bool {
        self.0.contains(key)
    }

    pub fn any(&self) -> bool {
        !self.0.is_empty()
    }

    /// Notes the rows that someone saw. Only rows that still wait are kept, so
    /// one that comes back is new again.
    pub fn mark<G>(&mut self, rows: &[Notice<G>], shown: &[usize]) {
        let kept = rows.iter().enumerate();
        let kept = kept.filter(|(at, row)| shown.contains(at) || self.0.contains(&row.key));
        self.0 = kept.map(|(_, row)| row.key.clone()).collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn work(title: &str, working: bool) -> Work {
        Work {
            title: title.into(),
            computer: "My computer".into(),
            account: "Work".into(),
            folder: Some("/demo/web".into()),
            working,
            ..Work::default()
        }
    }

    fn row(key: &str) -> Notice<()> {
        Notice {
            key: key.into(),
            symbol: Symbol::Tasks,
            title: "Review the welcome screen".into(),
            detail: String::new(),
            action: "Answer",
            goes: (),
        }
    }

    #[test]
    fn only_what_was_on_the_screen_counts_as_seen_and_only_while_it_waits() {
        let rows = [row("review:Answer"), row("ship:Open")];
        let mut marks = Marks::default();
        marks.mark(&rows, &[1, 7]);
        assert!(!marks.seen("review:Answer") && marks.seen("ship:Open"));
        // Seeing changes nothing about the request itself.
        assert_eq!(rows.len(), 2);
        // What was seen stays seen.
        marks.mark(&rows, &[]);
        assert!(marks.seen("ship:Open"));
        // An answered one leaves. Its new result is new again.
        marks.mark(&rows[..1], &[0]);
        assert!(!marks.seen("ship:Open"));
        assert!(!marks.seen("review:Review"));
        // The same agent asks again, after a while without a question.
        marks.mark::<()>(&[], &[]);
        assert!(!marks.any() && !marks.seen("review:Answer"));
    }

    #[test]
    fn meeting_prep_is_offered_for_the_next_day_until_it_is_done() {
        assert!(wants_brief(1_000, 100, true));
        assert!(!wants_brief(1_000, 100, false));
        // It has begun, or it is more than a day away.
        assert!(!wants_brief(100, 1_000, true));
        assert!(!wants_brief(90_000, 100, true));
    }

    #[test]
    fn an_agent_with_a_command_left_waits_and_asks_nothing() {
        let mut works = vec![work("Nightly build", true), work("Release checks", false)];
        assert_eq!(running(&works[0]), "My computer · Work · Working");
        works[0].left = true;
        works[0].question = Some("Shall I go on?".into());
        works[1].question = works[0].question.clone();
        assert_eq!(running(&works[0]), "My computer · Work · Waiting");
        assert!(!asked_twice(&works, 0) && !asked_twice(&works, 1));
        works[0].offline = true;
        assert_eq!(
            running(&works[0]),
            "My computer · Work · Last known · Offline"
        );
    }

    #[test]
    fn a_repeated_question_and_shared_work_keep_their_own_rows() {
        let mut works = vec![
            work("Review the welcome screen", false),
            work("Check the mobile welcome", false),
        ];
        works[0].question = Some("First-time visitors?".into());
        works[1].question = Some("first-time   visitors".into());
        assert!(asked_twice(&works, 0) && asked_twice(&works, 1));
        assert_eq!(
            besides(&works, 0, false).as_deref(),
            Some("Another agent asks the same question")
        );
        assert_eq!(besides(&works, 0, true).as_deref(), Some("Command pending"));
        // Another account asks for itself.
        works[1].account = "Personal".into();
        assert!(!asked_twice(&works, 0));

        let works = [
            work("Fix the export", true),
            work("Clean up old assets", true),
        ];
        assert_eq!(
            overlap(&works, 0).as_deref(),
            Some("Check overlap with Clean up old assets")
        );
        assert_eq!(
            overlap(&works, 1).as_deref(),
            Some("Check overlap with Fix the export")
        );
        let apart = [
            work("Fix the export", true),
            work("Write the release notes", true),
        ];
        assert_eq!(overlap(&apart, 0), None);
        let mut elsewhere = works.clone();
        elsewhere[1].folder = Some("/demo/api".into());
        assert_eq!(overlap(&elsewhere, 0), None);
        // Without a folder nobody knows whether the project is the same.
        let mut unknown = works.clone();
        unknown[0].folder = None;
        unknown[1].folder = None;
        assert_eq!(overlap(&unknown, 0), None);
    }

    #[test]
    fn a_pending_command_leads_to_its_terminal_and_nowhere_else() {
        let place = Place::Local(7);
        let presses: [Press<u8, u8>; 2] = [Press::Task(1), Press::Agent(place.clone())];
        let found = opens(&presses, Some(&place), true, true);
        let (_, action, goes) = found.unwrap();
        assert_eq!(action, "Review command");
        assert_eq!(goes, Press::Agent(place.clone()));
        // Without a command the question opens its task.
        let (_, action, goes) = opens(&presses, Some(&place), true, false).unwrap();
        assert_eq!((action, goes), ("Answer", Press::Task(1)));
        let (_, action, _) = opens(&presses, Some(&place), false, false).unwrap();
        assert_eq!(action, "Review");
        assert!(opens::<u8, u8>(&[], None, true, false).is_none());
    }

    fn job(state: &str, run: u64) -> ScheduledJob {
        serde_json::from_value(serde_json::json!({
            "id": 27, "version": 1, "enabled": true, "next_at": null,
            "schedule": {
                "title": "Review builds", "instructions": "Check the flag test regressions",
                "profile": "codex-work", "folder": "/demo/web", "first_day": "2026-09-01",
                "time": "16:30", "timezone": "Europe/Berlin", "repeat": "weekdays",
            },
            "latest": {
                "id": run, "at": 1_800_000_000, "state": state, "session": null,
                "notice": "flag test regressions",
            },
        }))
        .unwrap()
    }

    #[test]
    fn a_schedule_is_quiet_until_a_run_is_skipped_and_never_shows_its_instructions() {
        let clock = |_| "Tue 4:30 PM".to_owned();
        let rows = |state, run| scheduled(&job(state, run), "Studio PC", clock, ());
        let (missed, row) = rows("finished", 1);
        assert!(missed.is_none());
        assert!(row.detail.ends_with("Finished · Tue 4:30 PM"), "{row:?}");
        let (missed, _) = rows("skipped", 2);
        let missed = missed.unwrap();
        assert_eq!(missed.action, "History");
        assert_eq!(missed.detail, "Skipped · Tue 4:30 PM");
        for shown in [&missed, &rows("skipped", 2).1] {
            assert!(!format!("{shown:?}").contains("flag test"), "{shown:?}");
        }
        // The next run that succeeds clears it.
        assert!(rows("finished", 3).0.is_none());
    }

    #[test]
    fn a_failed_check_asks_for_a_decision_until_one_succeeds() {
        let rows = |next: &str, failed| {
            let title = "Work Email".to_owned();
            let detail = format!("Studio PC · {next}");
            checked("Studio PC", title, detail, failed, ())
        };
        let (retry, row) = rows("Check failed", true);
        assert_eq!(retry.unwrap().action, "Review");
        assert_eq!(row.detail, "Studio PC · Check failed");
        let (retry, row) = rows("Ready", false);
        assert!(retry.is_none());
        assert_eq!(row.detail, "Studio PC · Ready");
    }

    #[test]
    fn work_on_a_computer_that_is_away_says_that_it_is_the_last_known() {
        let mut one = work("Write the release notes", true);
        assert_eq!(running(&one), "My computer · Work · Working");
        one.offline = true;
        one.account.clear();
        assert_eq!(running(&one), "My computer · Last known · Offline");
    }
}
