//! What a sentence schedules: one request names the work and the time, and
//! nothing unclear is saved.
use super::{Cadence, Plan};
use chrono::{Datelike, Days, NaiveDate, NaiveDateTime, NaiveTime, Weekday};
use togle_session::TaskAccount;
use togle_session::{
    Repeat,
    asks::{TimeRequest, time_request, timing_left},
    schedules::{Create, Setup},
};

/// The most schedules that one computer has.
pub const MOST: usize = 24;

const NO_WORK: &str = "What should I do? Try “Review builds every weekday at 9 AM”.";
const NO_TIME: &str =
    "When should I do that? Add a time like “tomorrow at 3 PM” or “every Monday at 9”.";
const NO_COMPUTER: &str = "I can’t find that computer. Check its name in Devices.";
const NONE_AVAILABLE: &str = "No connected computer can schedule this right now.";
const STAYS: &str =
    "This task stays on its original computer. Create a separate task to run elsewhere.";
const BAD_TIME: &str = "That time is invalid. Try “at 3 PM”.";
const NO_READING: &str = "Automatic runs need a recent Codex subscription reading. Use a regular task for a manual start.";
const TOO_LONG: &str =
    "Shorten the title, instructions or project path and remove control characters.";

/// A computer that a sentence can name, and what the window knows about it.
#[derive(Clone, Debug, PartialEq)]
pub struct Computer {
    pub name: String,
    /// The one with this window.
    pub this: bool,
    /// Work that names no computer goes here when it can take it.
    pub preferred: bool,
    /// The day and the time there now, and the name of its zone.
    pub now: NaiveDateTime,
    pub zone: String,
    /// The project folder of a new schedule there.
    pub folder: String,
    /// Why no schedule can be saved there now.
    pub closed: Option<String>,
    /// Why no agent there can take an automatic run.
    pub agent: Option<String>,
    /// How many schedules it has.
    pub schedules: usize,
}

/// What a request resolves to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resolved {
    /// The place of its computer in the list.
    pub computer: usize,
    pub title: String,
    pub instructions: String,
    pub repeat: Repeat,
    /// The day of the first or the next run, as "2026-09-18".
    pub day: String,
    /// The time of the day, as "15:00".
    pub at: String,
}

/// The request that someone sent.
#[derive(Clone, Copy, Debug, Default)]
pub struct Request<'a> {
    pub words: &'a str,
    /// Notes that belong to the instructions.
    pub details: &'a str,
    /// The computer of the schedule that the words change.
    pub editing: Option<&'a Plan>,
    /// The computer to use when the words name none.
    pub preferred: Option<usize>,
}

/// The day and the time now in a zone.
pub fn now_in(zone: &str) -> NaiveDateTime {
    let zone: chrono_tz::Tz = zone.parse().unwrap_or(chrono_tz::UTC);
    chrono::Utc::now().with_timezone(&zone).naive_local()
}

/// A paired computer as a sentence can name it. Without its setup, this
/// device may not schedule there.
pub fn paired_computer(
    name: &str,
    setup: Option<&Setup>,
    offline: bool,
    schedules: usize,
    account: TaskAccount,
) -> Computer {
    let zone = setup.map_or("UTC", |setup| setup.timezone.as_str());
    let closed = match () {
        () if offline => Some(format!("{name} is offline. Missed runs are skipped.")),
        () if setup.is_none() => Some(format!(
            "Schedule access is off on {name}. Check access on the managing computer."
        )),
        () => None,
    };
    let automatic = setup.is_some_and(|setup| {
        let mut workers = setup.workers.iter();
        workers.any(|worker| worker.automatic && account.takes(&worker.name))
    });
    Computer {
        name: name.to_owned(),
        this: false,
        preferred: false,
        now: now_in(zone),
        zone: zone.to_owned(),
        folder: setup.map_or_else(String::new, |setup| setup.folder.clone()),
        closed,
        agent: (!automatic).then(|| NO_READING.into()),
        schedules,
    }
}

/// The new schedule of a paired computer, for what a sentence resolved to.
pub fn paired_create(found: &Resolved, setup: &Setup, account: TaskAccount) -> Option<Create> {
    let workers = setup.workers.iter();
    // An agent named for the account comes first.
    let worker = workers
        .filter(|worker| worker.automatic && account.takes(&worker.name))
        .min_by_key(|worker| !account.owns(&worker.name))?;
    Some(Create {
        grant: setup.grant.clone(),
        worker: worker.key.clone(),
        title: found.title.clone(),
        instructions: found.instructions.clone(),
        first_day: found.day.clone(),
        time: found.at.clone(),
        timezone: setup.timezone.clone(),
        repeat: found.repeat,
    })
}

/// Resolves one sentence, or says in a sentence why it can't.
pub fn resolve(
    request: Request<'_>,
    computers: &[Computer],
    plans: &[Plan],
) -> Result<Resolved, String> {
    let error = |words: &str| Err(words.to_owned());
    let mut read = time_request(request.words.trim());
    name_at_the_start(&mut read, computers);
    let editing = request
        .editing
        .and_then(|plan| computers.iter().position(|one| one.name == plan.computer));
    let named = named(&read);
    let target = target(named.as_deref(), computers, editing.or(request.preferred));
    let instructions = read.work.clone();
    if instructions.is_empty() {
        return error(NO_WORK);
    }
    if read.phrase.is_none() || timing_left(&instructions) {
        return error(NO_TIME);
    }
    let Some(target) = target else {
        return error(if named.is_some() {
            NO_COMPUTER
        } else {
            NONE_AVAILABLE
        });
    };
    if request.editing.is_some() && editing != Some(target) {
        return error(STAYS);
    }
    let computer = &computers[target];
    if let Some(closed) = &computer.closed {
        return Err(closed.clone());
    }
    let Some((at, day)) = slot(&read, computer.now) else {
        return error(BAD_TIME);
    };
    let title = title(&instructions);
    let instructions = match request.details.trim() {
        "" => instructions,
        details => format!("{instructions}\n{details}"),
    };
    let folder = request
        .editing
        .map_or(computer.folder.as_str(), |plan| plan.folder.as_str());
    if request.editing.is_none() && computer.schedules >= MOST {
        return Err(format!("This computer already has {MOST} scheduled jobs."));
    }
    if folder.trim().is_empty() {
        return error("Enter a title, instructions and project folder.");
    }
    let control = |text: &str, lines: bool| {
        text.chars()
            .any(|one| one.is_control() && !(lines && matches!(one, '\n' | '\t')))
    };
    if title.len() > 180
        || instructions.len() > 12000
        || folder.len() > 256
        || control(&title, false)
        || control(folder, false)
        || control(&instructions, true)
    {
        return error(TOO_LONG);
    }
    let weekend = read.repeat == Repeat::Weekdays;
    let future = day.filter(|day| {
        let time = NaiveTime::parse_from_str(&at, "%H:%M");
        time.is_ok_and(|time| day.and_time(time) > computer.now)
    });
    let Some(day) = future else {
        return Err(format!(
            "Choose a future date and time in {}{}",
            computer.zone,
            if weekend { " on a weekday." } else { "." }
        ));
    };
    let day = day.to_string();
    let same = plans.iter().any(|plan| {
        request.editing.is_none_or(|one| one.key != plan.key)
            && plan.next.is_some()
            && plan.computer == computer.name
            && plan.folder == folder
            && plan.at == at
            && plan.cadence == cadence(read.repeat)
            && (read.repeat != Repeat::Once || plan.next.as_deref() == Some(day.as_str()))
            && plan.instructions.as_deref() == Some(instructions.as_str())
    });
    if same {
        return Err(format!(
            "This task is already scheduled on {}. Open its current schedule.",
            computer.name
        ));
    }
    if let Some(agent) = &computer.agent {
        return Err(agent.clone());
    }
    Ok(Resolved {
        computer: target,
        title,
        instructions,
        repeat: read.repeat,
        day,
        at,
    })
}

/// The name of a computer in a sentence, in small letters.
fn named(read: &TimeRequest) -> Option<String> {
    let name = read.named.as_ref()?.trim().to_lowercase();
    (!name.is_empty()).then_some(name)
}

/// The computer with this name. Without a name it is the preferred one, or
/// else one that can take the work.
fn target(named: Option<&str>, computers: &[Computer], preferred: Option<usize>) -> Option<usize> {
    let find = |fits: &dyn Fn(&Computer) -> bool| computers.iter().position(fits);
    match named {
        Some(name) => find(&|one| one.name.to_lowercase() == name)
            .or_else(|| find(&|one| name == "this computer" && one.this)),
        None => preferred.or_else(|| {
            let free = |one: &Computer| one.closed.is_none() && one.agent.is_none();
            find(&|one| one.preferred && free(one)).or_else(|| find(&free))
        }),
    }
}

/// The computer that a sentence with a time goes to. None when it names one
/// that is not in the list.
pub fn destination(words: &str, computers: &[Computer], preferred: Option<usize>) -> Option<usize> {
    let mut read = time_request(words.trim());
    name_at_the_start(&mut read, computers);
    target(named(&read).as_deref(), computers, preferred)
}

/// "Tomorrow at 9 test the form on Office PC" names its computer at the end of
/// the work.
fn name_at_the_start(read: &mut TimeRequest, computers: &[Computer]) {
    if read.named.is_some() || read.phrase.is_none() {
        return;
    }
    let mut names: Vec<&str> = computers.iter().map(|one| one.name.as_str()).collect();
    names.sort_by_key(|name| std::cmp::Reverse(name.len()));
    let work = read.work.to_lowercase();
    let found = names
        .into_iter()
        .find(|name| work.ends_with(&format!(" on {}", name.to_lowercase())));
    if let Some(name) = found {
        let keep = read
            .work
            .chars()
            .count()
            .saturating_sub(name.chars().count() + 4);
        let kept: String = read.work.chars().take(keep).collect();
        read.work = kept.trim().to_owned();
        read.named = Some(name.to_owned());
    }
}

/// The time of the day and the first day. None for a time that does not exist.
/// A day that can't be read comes back empty.
fn slot(read: &TimeRequest, now: NaiveDateTime) -> Option<(String, Option<NaiveDate>)> {
    if let Some(minutes) = read.minutes {
        let later = (1..=525_600)
            .contains(&minutes)
            .then(|| now.checked_add_signed(chrono::Duration::minutes(minutes as i64)))
            .flatten()?;
        let at = later.format("%H:%M").to_string();
        return Some((at, Some(matching(later.date(), read.repeat))));
    }
    let at = read.at.clone()?;
    let time = NaiveTime::parse_from_str(&at, "%H:%M").ok()?;
    let today = now.date();
    let next = |day: NaiveDate, days: u64| day.checked_add_days(Days::new(days));
    let passed = today.and_time(time) <= now;
    let day = if let Some(weekday) = read.weekday {
        let offset = (7 + u32::from(weekday) - today.weekday().num_days_from_sunday()) % 7;
        let says_next = read
            .phrase
            .as_deref()
            .is_some_and(|phrase| phrase.to_lowercase().contains("next "));
        let offset = match offset {
            0 if passed || says_next => 7,
            offset => offset,
        };
        next(today, u64::from(offset))
    } else {
        match read.day.as_deref() {
            Some("tomorrow") => next(today, 1),
            Some("today") => Some(today),
            Some(date) => NaiveDate::parse_from_str(date, "%Y-%m-%d").ok(),
            None if passed => next(today, 1),
            None => Some(today),
        }
    };
    Some((at, day.map(|day| matching(day, read.repeat))))
}

/// A weekday schedule does not start on a weekend.
fn matching(mut day: NaiveDate, repeat: Repeat) -> NaiveDate {
    while repeat == Repeat::Weekdays && matches!(day.weekday(), Weekday::Sat | Weekday::Sun) {
        let Some(next) = day.succ_opt() else {
            break;
        };
        day = next;
    }
    day
}

/// The first words of the work, as the name of the schedule.
pub fn title(work: &str) -> String {
    let first = work.split(['.', '!', '?', '\n']).next().unwrap_or_default();
    let words: Vec<&str> = first.split_whitespace().take(8).collect();
    let label: String = words.join(" ").chars().take(54).collect();
    let label = label.trim();
    let mut rest = label.chars();
    match rest.next() {
        Some(initial) => initial.to_uppercase().chain(rest).collect(),
        None => "Scheduled task".into(),
    }
}

pub fn cadence(repeat: Repeat) -> Cadence {
    match repeat {
        Repeat::Once => Cadence::Once,
        Repeat::Daily => Cadence::Daily,
        Repeat::Weekdays => Cadence::Weekdays,
        Repeat::Weekly => Cadence::Weekly,
        Repeat::Every30Minutes => Cadence::Every30Minutes,
    }
}

/// The sentence that stands in the box when someone edits a schedule.
pub fn edit_text(plan: &Plan) -> String {
    let next = plan.next.as_deref().unwrap_or_default();
    let day = NaiveDate::parse_from_str(next, "%Y-%m-%d");
    let phrase = match plan.cadence {
        Cadence::Weekdays => "every weekday".to_owned(),
        Cadence::Daily | Cadence::Every30Minutes => "daily".to_owned(),
        Cadence::Weekly => match day {
            Ok(day) => format!("every {}", day.format("%A")),
            Err(_) => "every week".to_owned(),
        },
        Cadence::Once if next.is_empty() => "tomorrow".to_owned(),
        Cadence::Once => next.to_owned(),
    };
    let kept = plan
        .instructions
        .as_deref()
        .filter(|words| !words.is_empty());
    let work = kept.unwrap_or(&plan.title);
    format!("{work} {phrase} at {}", plan.at)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pages::jobs::PlanKey;

    fn computer(name: &str, this: bool, zone: &str, time: &str) -> Computer {
        Computer {
            name: name.into(),
            this,
            preferred: false,
            now: NaiveDateTime::parse_from_str(time, "%Y-%m-%d %H:%M").unwrap(),
            zone: zone.into(),
            folder: "shop".into(),
            closed: None,
            agent: None,
            schedules: 0,
        }
    }

    /// Tuesday 15 September 2026, 9:15 in Berlin, which is 7:15 in UTC.
    fn computers() -> Vec<Computer> {
        vec![
            computer("My computer", true, "Europe/Berlin", "2026-09-15 09:15"),
            computer("Remote PC", false, "UTC", "2026-09-15 07:15"),
        ]
    }

    fn ask(words: &str) -> Result<Resolved, String> {
        let request = Request {
            words,
            ..Request::default()
        };
        resolve(request, &computers(), &[])
    }

    fn slot_of(words: &str) -> (String, String, Repeat) {
        let found = ask(words).unwrap_or_else(|error| panic!("{words}: {error}"));
        (found.day, found.at, found.repeat)
    }

    #[test]
    fn time_words_become_a_day_and_a_time() {
        let day = |day: &str, at: &str, repeat| (day.to_owned(), at.to_owned(), repeat);
        assert_eq!(
            slot_of("Review builds every weekday at 9 AM"),
            day("2026-09-16", "09:00", Repeat::Weekdays)
        );
        assert_eq!(
            slot_of("Tomorrow at 3 PM check the form"),
            day("2026-09-16", "15:00", Repeat::Once)
        );
        assert_eq!(
            slot_of("Summarize builds every Monday at noon"),
            day("2026-09-21", "12:00", Repeat::Weekly)
        );
        assert_eq!(
            slot_of("Run tests daily at 17:30"),
            day("2026-09-15", "17:30", Repeat::Daily)
        );
        assert_eq!(
            slot_of("Run tests in 5 minutes"),
            day("2026-09-15", "09:20", Repeat::Once)
        );
        assert_eq!(
            slot_of("Run tests next Tuesday at 10"),
            day("2026-09-22", "10:00", Repeat::Once)
        );
        let remote = ask("Check the server daily at 8 on Remote PC").unwrap();
        assert_eq!((remote.computer, remote.day.as_str()), (1, "2026-09-15"));
        assert_eq!(remote.title, "Check the server");
        let named = ask("Every Friday at 16 check the form on Remote PC").unwrap();
        assert_eq!(
            (named.computer, named.instructions.as_str()),
            (1, "check the form")
        );
        assert_eq!(
            ask("Test it tomorrow at 9 on this computer")
                .unwrap()
                .computer,
            0
        );
    }

    #[test]
    fn unclear_requests_say_what_is_missing() {
        for (words, error) in [
            ("Review builds", NO_TIME),
            ("At noon", NO_WORK),
            (
                "Review builds today at 8 AM",
                "Choose a future date and time in Europe/Berlin.",
            ),
            ("Run tests at 28:00", BAD_TIME),
            ("Run tests in 0 minutes", BAD_TIME),
            ("Run tests at 10 AM on Unknown machine", NO_COMPUTER),
        ] {
            assert_eq!(ask(words), Err(error.to_owned()), "{words}");
        }
    }

    #[test]
    fn work_that_names_no_computer_goes_to_the_preferred_one() {
        let mut all = computers();
        all[1].preferred = true;
        let at = |words, all: &[Computer]| {
            let request = Request {
                words,
                ..Request::default()
            };
            resolve(request, all, &[]).unwrap().computer
        };
        let unnamed = "Review builds on staging every weekday at 9 AM";
        assert_eq!(at(unnamed, &all), 1);
        let here = "Review builds on staging every weekday at 9 AM on this computer";
        assert_eq!(at(here, &all), 0);
        // Another one takes it while the preferred one cannot.
        all[1].closed = Some("Remote PC is offline. Missed runs are skipped.".into());
        assert_eq!(at(unnamed, &all), 0);
    }

    #[test]
    fn a_form_shows_the_computer_that_the_words_name() {
        let all = computers();
        let to = |words, preferred| destination(words, &all, preferred);
        let unnamed = "Review builds on staging every weekday at 9 AM";
        assert_eq!(to(unnamed, Some(1)), Some(1));
        let here = "Review builds on staging every weekday at 9 AM on this computer";
        assert_eq!(to(here, Some(1)), Some(0));
        let remote = "Every weekday at 9 AM review builds on Remote PC";
        assert_eq!(to(remote, Some(0)), Some(1));
        let unknown = "Review builds every weekday at 9 AM on Unknown machine";
        assert_eq!(to(unknown, Some(0)), None);
    }

    #[test]
    fn a_computer_that_cannot_take_it_says_why() {
        let mut all = computers();
        all[0].closed = Some("My computer is offline. Missed runs are skipped.".into());
        let request = Request {
            words: "Run tests at 10 AM",
            ..Request::default()
        };
        // The next computer that can take it gets it.
        assert_eq!(resolve(request, &all, &[]).unwrap().computer, 1);
        let named = Request {
            words: "Run tests at 10 AM on My computer",
            ..Request::default()
        };
        assert_eq!(
            resolve(named, &all, &[]),
            Err(all[0].closed.clone().unwrap())
        );
        all[1].agent = Some("Choose an available agent on this computer and account.".into());
        assert_eq!(resolve(request, &all, &[]), Err(NONE_AVAILABLE.to_owned()));
        let mut full = computers();
        full[0].schedules = MOST;
        assert_eq!(
            resolve(request, &full, &[]),
            Err("This computer already has 24 scheduled jobs.".to_owned())
        );
    }

    fn plan(found: &Resolved, computers: &[Computer]) -> Plan {
        Plan {
            key: PlanKey::Here(1),
            title: found.title.clone(),
            computer: computers[found.computer].name.clone(),
            server: false,
            account: "Work".into(),
            tool: "Codex".into(),
            folder: "shop".into(),
            instructions: Some(found.instructions.clone()),
            cadence: cadence(found.repeat),
            at: found.at.clone(),
            zone: "Europe/Berlin".into(),
            next: Some(found.day.clone()),
            active: true,
            access: None,
            blocked: None,
            editable: true,
            runnable: true,
            runs: Vec::new(),
            earlier: false,
            reading: false,
            checks: None,
        }
    }

    #[test]
    fn the_same_task_is_not_scheduled_twice_and_an_edit_keeps_its_computer() {
        let all = computers();
        let first = ask("Review builds every weekday at 9 AM").unwrap();
        assert_eq!(first.title, "Review builds");
        let saved = plan(&first, &all);
        let again = Request {
            words: "Review builds every weekday at 9 AM",
            ..Request::default()
        };
        assert_eq!(
            resolve(again, &all, std::slice::from_ref(&saved)),
            Err("This task is already scheduled on My computer. Open its current schedule.".into())
        );
        assert_eq!(edit_text(&saved), "Review builds every weekday at 09:00");
        let edit = |words| Request {
            words,
            editing: Some(&saved),
            ..Request::default()
        };
        // Its own old slot is no duplicate.
        let kept = resolve(
            edit("Review builds every weekday at 09:00"),
            &all,
            std::slice::from_ref(&saved),
        );
        assert_eq!(kept.unwrap().computer, 0);
        assert_eq!(
            resolve(
                edit("Review builds daily at 9 on Remote PC"),
                &all,
                std::slice::from_ref(&saved)
            ),
            Err(STAYS.to_owned())
        );
        let weekly = resolve(
            edit("Review builds every Monday at 10"),
            &all,
            std::slice::from_ref(&saved),
        )
        .unwrap();
        assert_eq!(
            (weekly.day.as_str(), weekly.repeat),
            ("2026-09-21", Repeat::Weekly)
        );
        assert_eq!(
            edit_text(&plan(&weekly, &all)),
            "Review builds every Monday at 10:00"
        );
    }
}
