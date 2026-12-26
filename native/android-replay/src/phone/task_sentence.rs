//! A sentence with a time becomes a schedule on its computer in one step.
use super::super::task_feeds::{Feeds, Member};
use togle_native_terminal::{
    pages::jobs::rules::{self, Computer},
    ui::assistant::Receipt,
};
use togle_session::TaskAccount;
use togle_session::schedules::Create;

const UNREAD: &str = "Reading the schedules. Try again in a moment.";
const BUSY: &str = "Another change is still being saved. Try again in a moment.";

/// What goes to a computer, and what the chat says once it has it.
pub(in crate::phone) struct Planned {
    pub device: String,
    pub create: Create,
    pub receipt: Receipt,
}

/// What every paired computer said last, as a sentence can name them.
fn computers(sources: &[Member<'_>], account: TaskAccount, here: Option<&str>) -> Vec<Computer> {
    let read = |source: &Member<'_>| {
        let setup = source
            .report
            .and_then(|report| report.schedule_setup.as_ref());
        let jobs = source.report.map_or(0, |report| report.scheduled.len());
        let mut computer =
            rules::paired_computer(source.name, setup, source.offline, jobs, account);
        if source.report.is_none() && !source.offline {
            computer.closed = Some(UNREAD.into());
        }
        computer.this = here == Some(source.device);
        computer
    };
    sources.iter().map(read).collect()
}

/// The computer for words that name none: the one that someone chose, a server
/// that can take the work, or else the one that answers Geni.
fn choose(
    sources: &[Member<'_>],
    computers: &[Computer],
    preferred: Option<&str>,
) -> Option<usize> {
    let open = |at: &usize| computers[*at].closed.is_none() && computers[*at].agent.is_none();
    let mut every = sources.iter();
    let chosen = every.position(|source| preferred == Some(source.device));
    // Work with a time runs on a server, which stays on.
    chosen
        .or_else(|| (0..sources.len()).find(|at| sources[*at].server && open(at)))
        .or_else(|| (0..sources.len()).find(|at| computers[*at].this && open(at)))
}

/// The name of the computer that a sentence with a time goes to. None when it
/// names one that this phone doesn't know.
pub(in crate::phone) fn destination(
    feeds: &Feeds,
    words: &str,
    account: TaskAccount,
    preferred: Option<&str>,
) -> Option<String> {
    let sources: Vec<_> = feeds.members().collect();
    let computers = computers(&sources, account, feeds.geni());
    let chosen = choose(&sources, &computers, preferred);
    let found = rules::destination(words, &computers, chosen)?;
    Some(sources[found].name.to_owned())
}

/// Reads one sentence against what every paired computer said last.
/// `preferred` is the computer that someone chose for words that name none.
pub(in crate::phone) fn plan(
    feeds: &Feeds,
    words: &str,
    details: &str,
    account: TaskAccount,
    preferred: Option<&str>,
) -> Result<Planned, String> {
    if feeds.saving() {
        return Err(BUSY.into());
    }
    let sources: Vec<_> = feeds.members().collect();
    let computers = computers(&sources, account, feeds.geni());
    let chosen = choose(&sources, &computers, preferred);
    let request = rules::Request {
        words,
        details,
        editing: None,
        preferred: chosen,
    };
    let found = rules::resolve(request, &computers, &[])?;
    let source = &sources[found.computer];
    let setup = source
        .report
        .and_then(|report| report.schedule_setup.as_ref());
    let create = setup.and_then(|setup| {
        let create = rules::paired_create(&found, setup, account);
        create.map(|create| (create, setup))
    });
    let Some((create, setup)) = create else {
        return Err(UNREAD.into());
    };
    create
        .check(setup)
        .map_err(|outcome| outcome.check().err().unwrap_or(UNREAD).to_owned())?;
    let computer = &computers[found.computer];
    let receipt = Receipt {
        line: format!("{} · {}", found.timing(&computer.zone), computer.name),
        title: found.title,
        job: None,
    };
    Ok(Planned {
        device: source.device.to_owned(),
        create,
        receipt,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn feeds(setup: serde_json::Value) -> Feeds {
        let report = json!({"tasks": [], "scheduled": [], "schedule_setup": setup});
        Feeds::fixture(serde_json::from_value(report).expect("a report"))
    }

    fn may_schedule() -> serde_json::Value {
        json!({
            "grant": "a".repeat(32), "folder": "Store", "timezone": "UTC",
            "day": "2040-01-01", "time": "09:00", "reading": false,
            "workers": [{"key": "b".repeat(64), "name": "Codex", "remaining": 80, "automatic": true}]
        })
    }

    const WORDS: &str = "Review builds every weekday at 9 AM on Desktop";

    #[test]
    fn a_sentence_with_a_time_is_one_schedule_on_the_computer_that_it_names() {
        let planned = plan(&feeds(may_schedule()), WORDS, "", TaskAccount::Work, None)
            .unwrap_or_else(|problem| panic!("{problem}"));
        assert_eq!(planned.device, "desktop");
        assert_eq!(planned.create.title, "Review builds");
        assert_eq!(planned.create.instructions, "Review builds");
        assert_eq!(planned.create.time, "09:00");
        assert_eq!(planned.create.timezone, "UTC");
        assert!(planned.receipt.line.starts_with("Weekdays · "));
        assert!(planned.receipt.line.ends_with(" at 09:00 UTC · Desktop"));
    }

    #[test]
    fn a_computer_without_permission_is_never_replaced_by_another() {
        let refused = |feeds: &Feeds, words: &str| {
            let planned = plan(feeds, words, "", TaskAccount::Work, None);
            planned.err().expect("no schedule")
        };
        let problem = refused(&feeds(serde_json::Value::Null), WORDS);
        assert_eq!(
            problem,
            "Schedule access is off on Desktop. Check access on the managing computer."
        );
        let elsewhere = WORDS.replace("Desktop", "Studio");
        let problem = refused(&feeds(may_schedule()), &elsewhere);
        assert_eq!(
            problem,
            "I can’t find that computer. Check its name in Devices."
        );
    }

    #[test]
    fn work_goes_to_the_server_and_this_computer_is_the_one_that_answers_geni() {
        let report = json!({"tasks": [], "scheduled": [], "schedule_setup": may_schedule()});
        let report = || serde_json::from_value(report.clone()).expect("a report");
        let mut feeds = Feeds::fixture(report());
        feeds.add_fixture("Remote PC", true, report());
        feeds.set_geni(Some("desktop"));
        let to = |words: &str, preferred| {
            let planned = plan(&feeds, words, "", TaskAccount::Work, preferred);
            let planned = planned.unwrap_or_else(|problem| panic!("{words}: {problem}"));
            assert_eq!(planned.create.instructions, "Review builds on staging");
            let name = destination(&feeds, words, TaskAccount::Work, preferred);
            assert!(planned.receipt.line.ends_with(&name.expect("a computer")));
            planned.device
        };
        let unnamed = "Review builds on staging every weekday at 9 AM";
        assert_eq!(to(unnamed, None), "remote pc");
        let here = "Review builds on staging every weekday at 9 AM on this computer";
        assert_eq!(to(here, None), "desktop");
        // The device of a form counts only for words that name no computer.
        assert_eq!(to(unnamed, Some("desktop")), "desktop");
        assert_eq!(to(here, Some("remote pc")), "desktop");
        let unknown = "Review builds every weekday at 9 AM on Studio";
        assert_eq!(destination(&feeds, unknown, TaskAccount::Work, None), None);
    }
}
