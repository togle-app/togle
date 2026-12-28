//! "Check status" over the Inbox: the list of the sources and one of them.
use super::dialogs::over;
use crate::{Shot, Studio, desk, sized};
use eframe::egui::Id;
use togle_native_terminal::{
    pages::status::*,
    theme::palette,
    ui::{AgentMark, Symbol},
    view,
};

const FOOT: &str = "Read-only preview · Times shown in Berlin. No checks run automatically.";
const ONCE: &str = "One-time checks leave the schedule unchanged.";

pub fn draw(studio: &Studio) {
    let shots = |name: &'static str, narrow: &'static str| [desk(name), sized(narrow, SMALL)];
    const SMALL: [f32; 2] = [700., 900.];
    for shot in shots("status-list", "status-list-700") {
        shoot(studio, shot, || list(false));
    }
    shoot(studio, desk("case-status-failed"), || list(true));
    for shot in shots("status-source", "status-source-700") {
        shoot(studio, shot, || work(Schedule::Off));
    }
    for shot in shots("status-scheduled", "status-scheduled-700") {
        shoot(studio, shot, || work(Schedule::On));
    }
    shoot(studio, desk("desk-acc-pause-review"), || {
        let mut page = work(Schedule::On);
        if let Body::Source(details) = &mut page.body {
            details.agent = None;
            details.geni = false;
        }
        Status {
            back: false,
            ..page
        }
    });
    for shot in shots("status-paused", "status-paused-700") {
        shoot(studio, shot, || work(Schedule::Paused));
    }
    for shot in shots("status-once", "status-once-700") {
        shoot(studio, shot, personal);
    }
    shoot(studio, desk("status-failed-one"), failed);
    shoot(studio, desk("status-reserve-one"), below_reserve);
    shoot(studio, desk("status-stale"), stale);
}

fn shoot(studio: &Studio, shot: Shot, page: impl Fn() -> Status) {
    over(studio, shot, |ctx, app| {
        let p = palette(&ctx.style().visuals);
        view::dialog(ctx, Id::new("dialog"), app < 740., status(p, &page(), app));
    });
}

fn source(name: &str, account: &str, count: usize) -> Source {
    let symbol = match name {
        "Slack" => Symbol::Slack,
        "Jira" => Symbol::Jira,
        _ => Symbol::Mail,
    };
    let items = if count == 1 { "item" } else { "items" };
    Source {
        symbol,
        name: name.into(),
        place: format!("{account} · My computer"),
        found: format!("{count} {items} · 9:14 AM"),
        next: "Not scheduled".into(),
        failed: false,
    }
}

fn list(failed: bool) -> Status {
    let mut rows = vec![
        source("Email", "Work", 6),
        source("Slack", "Work", 1),
        source("Jira", "Work", 1),
        source("Email", "Personal", 1),
    ];
    if failed {
        rows[0].next = "Last check failed".into();
        rows[0].failed = true;
    }
    Status {
        area: "Inbox",
        back: false,
        body: Body::List(rows),
        tools: true,
        foot: FOOT.into(),
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Schedule {
    Off,
    On,
    Paused,
}

fn one(details: Details) -> Status {
    Status {
        area: "Inbox",
        back: true,
        tools: matches!(details.control, Control::Reason(_)),
        body: Body::Source(Box::new(details)),
        foot: FOOT.into(),
    }
}

fn worker() -> Checks {
    Checks {
        mark: AgentMark::of("codex", "Codex"),
        tool: "Codex · work-codex".into(),
        run: "Run on My computer · storefront".into(),
        reading: Some("58% remaining · 20% reserve".into()),
        cadence: Some(("Weekdays at 9:00 AM".into(), "Europe/Berlin".into())),
        warning: None,
        problem: None,
        once: true,
        primary: Some(("Check now and schedule".into(), true)),
        hint: format!("Scheduling starts only after a successful check. {ONCE}"),
    }
}

fn details(checks: Checks) -> Details {
    Details {
        source: source("Email", "Work", 6),
        facts: vec![
            ("Last update", "9:14 AM · 6 items".into(), false),
            ("Next check", "Not scheduled".into(), false),
        ],
        warning: None,
        summary_only: false,
        failed: None,
        terminal: None,
        control: Control::Checks(Box::new(checks)),
        agent: Some("Open Work Inbox agent".into()),
        geni: true,
    }
}

fn work(schedule: Schedule) -> Status {
    let mut checks = worker();
    if schedule == Schedule::Off {
        return one(details(checks));
    }
    let (next, act) = match schedule {
        Schedule::Paused => ("Paused", "Resume checks"),
        _ => ("Tomorrow at 9:00 AM", "Pause checks"),
    };
    checks.primary = Some((act.into(), true));
    checks.hint = ONCE.into();
    let mut details = details(checks);
    details.facts = vec![
        ("Last update", "9:15 AM · 6 items".into(), false),
        ("Last check", "Successful · 9:15 AM".into(), false),
        ("Next check", next.into(), false),
    ];
    one(details)
}

fn personal() -> Status {
    let mut details = details(Checks {
        mark: AgentMark::of("claude", "Claude Code"),
        tool: "Claude Code · personal-claude".into(),
        run: "Run on My computer · experiments".into(),
        reading: None,
        cadence: None,
        primary: None,
        hint: ONCE.into(),
        ..worker()
    });
    details.source = source("Email", "Personal", 1);
    details.facts[0].1 = "9:14 AM · 1 item".into();
    details.agent = Some("Open Personal Inbox agent".into());
    one(details)
}

fn failed() -> Status {
    let mut details = details(worker());
    details.source.failed = true;
    details
        .facts
        .insert(1, ("Last check", "Failed · 9:15 AM".into(), true));
    details.warning = Some("The check failed. The earlier report is still available.".into());
    one(details)
}

fn below_reserve() -> Status {
    one(details(Checks {
        reading: Some("9% remaining · 20% reserve".into()),
        problem: Some("Wait for the Codex allowance to rise above the 20% reserve.".into()),
        once: false,
        primary: Some(("Check now and schedule".into(), false)),
        ..worker()
    }))
}

fn stale() -> Status {
    let words = "The source, access or schedule changed. Review the latest details.";
    one(Details {
        control: Control::Stale(words.into()),
        ..details(worker())
    })
}
