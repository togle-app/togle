//! The schedules of paired computers on the shared pages. Their editor and
//! their review stay the ones of the paired schedules.
use super::super::{
    checks::Listed,
    task_feeds::{Edit, Feeds, Report},
};
use super::{Navigation, Sent, TaskList};
use eframe::egui;
use togle_native_terminal::{
    pages::{
        jobs::{self, Cadence, PlanKey, PlanState, RunState, older::Older},
        tasks as page,
    },
    ui::{
        Symbol,
        schedule::{local_stamp, paired},
    },
};
use togle_session::{
    JobState, Repeat,
    schedules::{Action, Details, Management, RunSummary, remote::Request},
};

/// What someone has to confirm before it goes to the computer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Ask {
    Remove,
    Run,
}

/// A question about a schedule as it was on the screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Asked {
    ask: Ask,
    title: String,
    enabled: bool,
    when: Option<(Repeat, String, String)>,
}

impl Asked {
    fn new(ask: Ask, entry: &paired::Entry<'_>) -> Self {
        let details = entry.job.details.as_ref();
        Self {
            ask,
            title: entry.job.title.clone(),
            enabled: entry.job.enabled,
            when: details.map(|one| (one.repeat, one.time.clone(), one.timezone.clone())),
        }
    }

    /// The schedule is still the one that someone saw.
    fn current(&self, entry: &paired::Entry<'_>) -> bool {
        *self == Self::new(self.ask, entry)
    }
}

pub(super) fn name(host: &str, id: u64) -> String {
    format!("job {id} {host}")
}

pub(super) fn named(key: &str) -> Option<(String, u64)> {
    let (id, host) = key.strip_prefix("job ")?.split_once(' ')?;
    Some((host.to_owned(), id.parse().ok()?))
}

/// The name of the checks of a background agent in the list.
pub(super) fn key(of: &PlanKey) -> String {
    match of {
        PlanKey::Checks { pairing, source } => format!("checks {pairing} {source}"),
        PlanKey::Paired { pairing, id } => name(pairing, *id),
        PlanKey::Here(id) => id.to_string(),
    }
}

pub(super) fn checks_named(key: &str) -> Option<PlanKey> {
    let (pairing, source) = key.strip_prefix("checks ")?.split_once(' ')?;
    Some(PlanKey::Checks {
        pairing: pairing.to_owned(),
        source: source.to_owned(),
    })
}

/// The computer of a schedule.
pub(super) fn device(plan: &jobs::Plan) -> Option<&str> {
    match &plan.key {
        PlanKey::Checks { pairing, .. } | PlanKey::Paired { pairing, .. } => Some(pairing),
        PlanKey::Here(_) => None,
    }
}

/// The page of a background agent.
pub(super) fn source(listed: &Listed, of: &PlanKey) -> Option<page::SourcePage> {
    let plan = listed.plan(of)?;
    let shown = listed.page.as_ref().filter(|page| page.key == *of);
    Some(page::SourcePage {
        key: key(of),
        device: (symbol(plan.server), plan.computer.clone()),
        place: None,
        title: plan.title.clone(),
        checks: plan.checks.clone()?,
        warning: match shown {
            Some(shown) => shown.warning.clone(),
            None => plan.access.clone(),
        },
        review: shown.is_some_and(|shown| shown.review),
        waits: shown.is_none_or(|shown| shown.waits),
    })
}

fn symbol(server: bool) -> Symbol {
    if server {
        Symbol::Server
    } else {
        Symbol::Monitor
    }
}

pub(super) fn reports<'a>(found: &[&Report<'a>]) -> Vec<paired::Report<'a>> {
    found
        .iter()
        .map(|report| paired::Report {
            device: report.device,
            name: report.name,
            server: report.server,
            scheduled: &report.tasks.scheduled,
            schedule_setup: report.tasks.schedule_setup.as_ref(),
        })
        .collect()
}

pub(super) fn find(reports_now: &[Report<'_>], host: &str, id: u64) -> Option<()> {
    let found: Vec<_> = reports_now.iter().collect();
    let found = reports(&found);
    let mut entries = paired::entries(&found, "", None).into_iter();
    entries
        .find(|entry| entry.device == host && entry.id == id)
        .map(|_| ())
}

fn cadence(repeat: Repeat) -> Cadence {
    jobs::rules::cadence(repeat)
}

/// The schedule as the pages of both kinds of computer know one.
fn plan(entry: &paired::Entry<'_>) -> jobs::Plan {
    let Some(details) = &entry.job.details else {
        return jobs::named(entry);
    };
    let day =
        |at: i64| local_stamp(at, &details.timezone).map(|time| time.date_naive().to_string());
    jobs::Plan {
        key: PlanKey::Paired {
            pairing: entry.device.to_owned(),
            id: details.target.id,
        },
        title: entry.job.title.clone(),
        computer: entry.name.to_owned(),
        server: entry.server,
        // A paired computer does not say which of its agents has it.
        account: String::new(),
        tool: String::new(),
        folder: String::new(),
        instructions: None,
        cadence: cadence(details.repeat),
        at: details.time.clone(),
        zone: details.timezone.clone(),
        next: entry.job.next.filter(|_| !entry.recent).and_then(day),
        active: entry.job.enabled,
        access: None,
        blocked: None,
        editable: entry.managed() && !entry.recent,
        runnable: entry.allows(Action::Run),
        earlier: details.earlier,
        reading: false,
        runs: runs(&details.history, entry, details),
        checks: None,
    }
}

fn runs(all: &[RunSummary], entry: &paired::Entry<'_>, details: &Details) -> Vec<jobs::Run> {
    let runs = all.iter().map(|run| jobs::Run {
        key: format!("at {}", run.at),
        state: match run.state {
            JobState::Starting => RunState::Starting,
            JobState::Working => RunState::Working,
            JobState::Finished => RunState::Ready,
            JobState::Failed => RunState::Failed,
            JobState::Interrupted => RunState::Interrupted,
            JobState::Skipped => RunState::Skipped,
        },
        scheduled: None,
        when: local_stamp(run.at, &details.timezone).map_or_else(
            || "Date unavailable".into(),
            |time| time.format("%Y-%m-%d %H:%M").to_string(),
        ),
        summary: details.summary(run, entry.name),
        task: None,
        follow_up: false,
        session: false,
    });
    runs.collect()
}

/// The schedules in the parts of their list, the next one first. `checks` are
/// the ones of background agents.
pub(super) fn groups<'a>(
    found: &[&Report<'_>],
    checks: impl Iterator<Item = &'a jobs::Plan>,
    query: &str,
    enabled: Option<bool>,
) -> Vec<page::Group> {
    let found = reports(found);
    let mut shown: Vec<_> = paired::entries(&found, query, enabled)
        .iter()
        .map(plan)
        .collect();
    let holds = |text: &str| text.to_lowercase().contains(query);
    let checks = checks.filter(|plan| enabled.is_none_or(|on| on == plan.active));
    let checks = checks.filter(|plan| {
        query.is_empty()
            || holds(&plan.title)
            || holds(&plan.computer)
            || holds(&plan.timing(false))
    });
    shown.extend(checks.cloned());
    shown.sort_by_key(|plan| {
        let next =
            (plan.state() == PlanState::Active).then(|| (plan.next.clone(), plan.at.clone()));
        (plan.state(), next)
    });
    let parts = PlanState::ALL.into_iter().filter_map(|state| {
        let rows: Vec<_> = shown
            .iter()
            .filter(|plan| plan.state() == state)
            .map(|plan| page::Row {
                key: key(&plan.key),
                mark: page::Mark::Icon(Symbol::Clock),
                title: plan.title.clone(),
                state: None,
                detail: format!("{} · {}", plan.timing(true), plan.computer),
                time: String::new(),
                away: 0.,
            })
            .collect();
        (!rows.is_empty()).then(|| page::Group {
            key: state.name().into(),
            name: state.name().into(),
            count: rows.len(),
            open: None,
            rows,
        })
    });
    parts.collect()
}

/// The page of one schedule.
pub(super) fn page(
    reports_now: &[Report<'_>],
    host: &str,
    id: u64,
    older: Option<&Older>,
    reading: bool,
    asked: Option<&Asked>,
    open: bool,
) -> Option<page::PlanPage<'static>> {
    let found: Vec<_> = reports_now.iter().collect();
    let found = reports(&found);
    let entries = paired::entries(&found, "", None);
    let entry = entries
        .iter()
        .find(|entry| entry.device == host && entry.id == id)?;
    let mut plan = plan(entry);
    if let (Some(older), Some(details)) = (older, &entry.job.details) {
        plan.runs = runs(&older.runs, entry, details);
        plan.earlier = older.more(details);
        plan.reading = reading;
    }
    let repeats = plan.next.is_some();
    let review = asked.map(|asked| {
        let removes = asked.ask == Ask::Remove;
        let stale = if !asked.current(entry) {
            Some("The schedule changed. Review its latest status.".into())
        } else {
            (!removes && !plan.runnable).then(|| "It can't run now.".into())
        };
        page::Review {
            question: if removes {
                "Remove this schedule and its history?".into()
            } else {
                format!("Run once now on {}?", plan.computer)
            },
            words: if removes {
                format!("Future runs stop. {} keeps earlier results.", plan.computer)
            } else {
                "The next scheduled run stays the same.".into()
            },
            stale,
            confirm: if removes {
                "Remove schedule"
            } else {
                "Confirm run"
            },
        }
    });
    let runs = plan
        .runs
        .iter()
        .map(|run| page::PlanRun {
            key: run.key.clone(),
            state: run.state,
            title: run.state.name().to_owned(),
            when: format!("{} · {}", run.when, plan.zone),
            summary: run.summary.clone(),
            task: None,
            follow_up: None,
            session: false,
        })
        .collect();
    let pause = if plan.active {
        Action::Pause
    } else {
        Action::Resume
    };
    Some(page::PlanPage {
        key: name(host, id),
        device: (symbol(plan.server), plan.computer.clone()),
        place: None,
        title: plan.title.clone(),
        state: plan.state(),
        timing: if repeats {
            plan.timing(false)
        } else {
            String::new()
        },
        warning: plan.blocked.clone(),
        turn: (repeats && !plan.named_only()).then(|| (plan.active, entry.allows(pause))),
        editable: plan.editable,
        unreached: false,
        // Without a tool there is no account that answers to the name.
        account: match plan.tool.is_empty() {
            true => String::new(),
            false => plan.account.clone(),
        },
        edit: None,
        review,
        open,
        earlier: plan.earlier,
        reading: plan.reading,
        owner: plan.computer.clone(),
        folder: plan.folder.clone(),
        instructions: None,
        run_now: (repeats && !plan.named_only() && plan.cadence != Cadence::Every30Minutes)
            .then_some(plan.runnable),
        runs,
    })
}

/// What a press on the page of a schedule does.
pub(super) fn press(
    view: &mut TaskList,
    ctx: &egui::Context,
    press: page::PlanPress,
    feeds: &Feeds,
) -> Option<Navigation> {
    if let Some(key) = view.source.clone() {
        return Some(Navigation::Checks(key, press));
    }
    let (host, id) = view.plan.clone()?;
    let now = feeds.reports();
    let found: Vec<_> = now.iter().collect();
    let found = reports(&found);
    let entries = paired::entries(&found, "", None);
    let entry = entries
        .iter()
        .find(|entry| entry.device == host && entry.id == id)?;
    let event = match press {
        page::PlanPress::Turn if entry.job.enabled => entry.change(Action::Pause),
        page::PlanPress::Turn => entry.change(Action::Resume),
        page::PlanPress::Edit => entry.manage(Management::Inspect),
        page::PlanPress::Remove => {
            view.plan_review = Some(Asked::new(Ask::Remove, entry));
            None
        }
        page::PlanPress::RunNow => {
            view.plan_review = Some(Asked::new(Ask::Run, entry));
            None
        }
        page::PlanPress::Cancel => {
            view.plan_review = None;
            None
        }
        page::PlanPress::Earlier => return Some(Navigation::EarlierRuns(host, id)),
        page::PlanPress::Details => {
            view.plan_details = !view.plan_details;
            None
        }
        page::PlanPress::Confirm => {
            // The question stays while another change is on its way, and says
            // when the schedule changed.
            let free = |asked: &&Asked| !feeds.saving() && asked.current(entry);
            let ask = view.plan_review.as_ref().filter(free)?.ask;
            view.plan_review = None;
            match ask {
                Ask::Remove => {
                    let removal = entry.manage(Management::Remove)?;
                    // The page stays until its computer says that it is gone.
                    view.sent = Some(Sent::Removal(host.clone(), id));
                    view.say(ctx, "Removing the schedule…");
                    Some(removal)
                }
                Ask::Run => entry.change(Action::Run),
            }
        }
        _ => None,
    };
    if feeds.saving() {
        return None;
    }
    let paired::Event::Change(host, request) = event? else {
        return None;
    };
    change(host, request)
}

/// A request for schedules as the feed of its computer sends it.
pub(super) fn change(host: String, request: Request) -> Option<Navigation> {
    let edit = match request {
        Request::Create(data) => Edit::Create(data),
        Request::Change(data) => Edit::Schedule(data),
        Request::Manage(data) => Edit::Manage(*data),
        Request::List | Request::Review { .. } | Request::Earlier(_) => return None,
    };
    Some(Navigation::Change(host, edit))
}

/// Draws the editor or the review of a schedule, while one is open.
pub(super) fn steps(view: &mut TaskList, ctx: &egui::Context, feeds: &Feeds) -> Option<Navigation> {
    let now = feeds.reports();
    let visible = view.filter.visible(&now);
    let found = reports(&visible);
    let status = paired::Status {
        saving: feeds.saving(),
        checking: feeds.locating_hosts(),
        error: feeds.error.as_deref(),
        local: None,
    };
    let paired::Event::Change(host, request) = view.schedules.steps(ctx, &found, &status)? else {
        return None;
    };
    change(host, request)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::phone::checks::Check;
    use togle_native_terminal::pages::inbox::Here;
    use togle_session::{Service, group_reports::CheckStatus};

    /// SRC-09. The checks stand in the same parts as the other schedules.
    #[test]
    fn the_search_and_the_filters_also_limit_the_checks() {
        let here = Here::now();
        let now = here.now.timestamp();
        let check = |source: &str, service, next: Option<i64>| CheckStatus {
            source: source.into(),
            service,
            state: None,
            enabled: next.is_some(),
            checked_at: Some(now - 60),
            next_at: next.map(|after| now + after),
            partial: false,
            job: Some(1),
            assignment: 0,
            paused: next.is_none(),
            github: None,
            held: true,
        };
        let checks = [
            ("pc", check("Slack · Work", Service::Slack, Some(7200))),
            ("pc", check("Email · Work", Service::Email, Some(3600))),
            ("vps", check("Email · Personal", Service::Email, None)),
        ];
        let plans = checks.iter().map(|(device, check)| Check {
            device,
            computer: if *device == "pc" { "Studio PC" } else { "VEGA" },
            server: *device == "vps",
            away: false,
            check,
            rows: 0,
        });
        let plans: Vec<_> = plans.filter_map(|one| one.plan(here)).collect();
        let shown = |query: &str, enabled| {
            let parts = groups(&[], plans.iter(), query, enabled).into_iter();
            let rows = parts.flat_map(|part| {
                let name = part.name;
                let rows = part.rows.into_iter();
                rows.map(move |row| format!("{name}: {}", row.title))
            });
            rows.collect::<Vec<_>>()
        };
        let slack = "Active: Work Slack checks";
        let work = "Active: Work Email checks";
        let paused = "Paused: Personal Email checks";
        assert_eq!(shown("", None), [work, slack, paused]);
        assert_eq!(shown("email", None), [work, paused]);
        assert_eq!(shown("vega", None), [paused]);
        assert_eq!(shown("weekdays", Some(true)), [work, slack]);
        assert_eq!(shown("", Some(false)), [paused]);
        assert!(shown("nobody", None).is_empty());
        // A press on a row finds the same source again.
        for plan in &plans {
            assert_eq!(checks_named(&key(&plan.key)).as_ref(), Some(&plan.key));
            assert_eq!(named(&key(&plan.key)), None);
        }
        assert_eq!(checks_named(&name("pc", 7)), None);
    }
}
