use crate::{Studio, above, above_tall, below, beside, desk, phone, sample, sized, tall_phone};
use togle_native_terminal::{
    pages::devices::*,
    theme::Palette,
    ui::{AgentMark, Symbol},
    view::{self, State},
};

pub fn draw(studio: &Studio) {
    for (shot, rect) in [
        (desk("desk-devices"), beside([1440., 900.])),
        (
            sized("desk-devices-tall", [1440., 1100.]),
            beside([1440., 1100.]),
        ),
        (
            sized("desk-devices-1180", [1180., 760.]),
            beside([1180., 760.]),
        ),
        (sized("desk-devices-700", [700., 900.]), below([700., 900.])),
        (desk("desk-ended-devices"), beside([1440., 900.])),
        (phone("phone-devices"), above()),
        (tall_phone("phone-devices-tall"), above_tall()),
    ] {
        let ended = shot.name == "desk-ended-devices";
        studio.shot(shot, |ctx| {
            view::page(ctx, |ui| {
                let p = view::colors(ui);
                let (narrow, phone) = (rect.width() < 740., rect.width() < 400.);
                let data = if ended {
                    paused(p)
                } else if phone {
                    devices_data(p, narrow, phone)
                } else {
                    one_computer(p, narrow)
                };
                view::show(ui, rect, devices(p, &data, rect.width()));
            });
        });
    }
}

fn row(p: &Palette, key: &str, tool: &str, title: &str, personal: bool, state: State) -> Row {
    Row {
        key: key.to_owned(),
        mark: (tool != "Shell").then(|| AgentMark::of(tool, tool)),
        title: title.to_owned(),
        account: Some((
            sample::account(p, personal),
            if personal { "Personal" } else { "Work" }.to_owned(),
        )),
        state,
        phase: 0.,
    }
}

fn accounts() -> Vec<(Symbol, String)> {
    [
        (Symbol::Mail, "Work Email"),
        (Symbol::Slack, "Work Slack"),
        (Symbol::Jira, "Work Jira"),
        (Symbol::Calendar2, "Work Calendar"),
        (Symbol::Mail, "Personal Email"),
        (Symbol::Calendar2, "Personal Calendar"),
    ]
    .map(|(symbol, words)| (symbol, words.to_owned()))
    .into()
}

/// What someone sees before they add a phone or another computer.
fn one_computer(p: &Palette, narrow: bool) -> Devices {
    let row = |key, tool, title, personal, state| row(p, key, tool, title, personal, state);
    Devices {
        narrow,
        phone: false,
        machines: vec![Machine {
            key: "pc".into(),
            symbol: Symbol::Monitor,
            name: "My computer".into(),
            system: "Managing computer".into(),
            online: Some(true),
            absent: None,
            impact: Some(
                "Going offline interrupts access to 2 active sessions, Work Email, Work Slack, Work Jira, Work Calendar, Personal Email, Personal Calendar, and 1 scheduled task."
                    .into(),
            ),
            accounts: accounts(),
            routines: vec!["Weekly · 16:30".into()],
            sessions: vec![
                row("store", "codex", "Storefront", false, State::Ready),
                row("web", "claude", "Welcome screen", false, State::Waiting),
                row("release", "codex", "Release checks", false, State::Working),
                row("shell", "Shell", "Local shell", true, State::Idle),
                row("friday", "claude", "Friday release", false, State::Working),
            ],
            access: Vec::new(),
        }],
    }
}

/// The devices of an account whose Pro ended.
fn paused(p: &Palette) -> Devices {
    let mut page = one_computer(p, false);
    let other = |key: &str, symbol, name: &str, system: &str| {
        Machine {
            key: key.into(),
            symbol,
            name: name.into(),
            system: system.into(),
            online: Some(false),
            absent: None,
            impact: None,
            accounts: Vec::new(),
            routines: Vec::new(),
            sessions: Vec::new(),
            access: Vec::new(),
        }
        .paused()
    };
    let here = &mut page.machines[0];
    here.impact = Some(
        "Going offline interrupts access to 1 active session, Work Email, Work Slack, Work Jira, Work Calendar, Personal Email, and Personal Calendar."
            .into(),
    );
    here.routines.clear();
    here.sessions.retain(|row| row.key != "release");
    here.sessions.last_mut().unwrap().state = State::Idle;
    page.machines.extend([
        other("remote", Symbol::Monitor, "Remote PC", "Linked computer"),
        other("phone", Symbol::Phone, "My phone", "Phone"),
    ]);
    page
}

fn devices_data(p: &Palette, narrow: bool, phone: bool) -> Devices {
    let row = |key, tool, title, personal, state| row(p, key, tool, title, personal, state);
    Devices {
        narrow,
        phone,
        machines: vec![
            Machine {
                key: "pc".into(),
                symbol: Symbol::Monitor,
                name: "Studio PC".into(),
                system: "Windows 11".into(),
                online: Some(true),
                absent: None,
                impact: Some(
                    "Going offline interrupts access to 1 active session, Work Email, Work Slack, Work Jira, Work Calendar, Personal Email, and Personal Calendar."
                        .into(),
                ),
                accounts: accounts(),
                routines: Vec::new(),
                sessions: vec![
                    row("store", "codex", "Storefront", false, State::Ready),
                    row("web", "claude", "Welcome screen", false, State::Waiting),
                    row("shell", "Shell", "Local shell", true, State::Idle),
                ],
                access: Vec::new(),
            },
            Machine {
                key: "vps".into(),
                symbol: Symbol::Server,
                name: "VEGA".into(),
                system: "Ubuntu · VPS".into(),
                online: Some(true),
                absent: None,
                impact: Some(
                    "Going offline interrupts access to 2 active sessions and 1 scheduled task."
                        .into(),
                ),
                accounts: Vec::new(),
                routines: vec!["Fridays · 16:30".into()],
                sessions: vec![
                    row("notes", "claude", "Release notes", false, State::Working),
                    row("release", "codex", "Release checks", false, State::Working),
                ],
                access: Vec::new(),
            },
            Machine {
                key: "phone".into(),
                symbol: Symbol::Phone,
                name: "Pixel 9".into(),
                system: "Android".into(),
                online: Some(true),
                absent: None,
                impact: None,
                accounts: Vec::new(),
                routines: Vec::new(),
                sessions: Vec::new(),
                access: vec![
                    "Studio PC · Tasks and terminal input".into(),
                    "VEGA · Tasks and terminal input".into(),
                ],
            },
        ],
    }
}
