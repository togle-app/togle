//! The first setup: before anything is connected, and in the conversation.
use crate::{
    Studio, desk,
    geni::{Place, act, agents, button, claude, codex, compose, page, panel, talk, title, turn},
    phone, sized,
};
use eframe::egui::Id;
use togle_native_terminal::{
    pages::{geni::*, setup::*},
    theme::Palette,
    ui::Symbol,
    view::Look,
};

const HINT: &str = "Ask Geni anything…";

fn tools(personal: bool) -> Vec<PlanTool> {
    let all = [
        (Symbol::Mail, "Email", "Read and send"),
        (Symbol::Slack, "Slack", "Read and reply"),
        (Symbol::Jira, "Jira", "Read and comment"),
        (Symbol::Calendar, "Calendar", "Read, create and edit"),
    ];
    let known = |name: &str| !personal || matches!(name, "Email" | "Calendar");
    all.into_iter()
        .filter(|(_, name, _)| known(name))
        .map(|(symbol, name, detail)| PlanTool {
            symbol,
            name: name.to_owned(),
            on: true,
            fixed: false,
            detail: detail.to_owned(),
            problem: false,
            fix: None,
        })
        .collect()
}

fn plan(with_claude: bool, personal: bool) -> AgentPlan {
    let (mark, agent) = if with_claude {
        (claude(), "Claude Code · My computer")
    } else {
        (codex(), "Codex · My computer")
    };
    AgentPlan {
        mark,
        agent: agent.to_owned(),
        tools: tools(personal),
        warning: None,
        settings: false,
        limits: None,
        listed: false,
    }
}

const WORK: &str = "Work · alex@northstar.example";

/// The second screen of the first setup.
fn connect<'a>(p: &'static Palette, settings: bool, time: Option<&'a mut String>) -> Geni<'a, ()> {
    let mut plan = plan(false, false);
    plan.settings = settings;
    let screen = LaunchPlan::Connect(Connecting {
        account: WORK.to_owned(),
        plan: Some(plan),
        brief: true,
        time: time.map(|text| TimeField {
            id: Id::new("sample-time"),
            label: "Berlin time".to_owned(),
            text,
            focused: false,
        }),
        problem: None,
        busy: false,
        ready: true,
    });
    page(Head::Plain, Body::Own(act(launch_plan(p, screen))))
}

/// The first of its screens.
fn start<'a>(p: &'static Palette, draft: &'a mut String, low: bool) -> Geni<'a, ()> {
    let screen = LaunchPlan::Start(Opening {
        id: Id::new("sample-ask"),
        draft,
        focused: false,
        hint: "Ask Geni…".to_owned(),
        low,
    });
    page(Head::Plain, Body::Own(act(launch_plan(p, screen))))
}

pub fn draw(studio: &Studio) {
    let beside = Place::Beside(377.);
    panel(studio, desk("start"), beside, |p, draft| {
        start(p, draft, false)
    });
    panel(
        studio,
        sized("start-over", [1000., 760.]),
        Place::Over,
        |p, draft| start(p, draft, true),
    );
    panel(
        studio,
        sized("start-low", [1440., 640.]),
        beside,
        |p, draft| start(p, draft, true),
    );
    panel(studio, desk("start-connect"), beside, |p, _| {
        connect(p, false, None)
    });
    panel(studio, desk("start-open"), beside, |p, _| {
        connect(p, true, None)
    });
    panel(studio, desk("start-brief"), beside, |p, time| {
        time.push_str("08:30 AM");
        connect(p, false, Some(time))
    });

    let shell = Some(Some("Local shell"));
    let one = "Connect my inbox and calendar";
    panel(studio, desk("geni-fresh"), beside, |_, draft| {
        let body = talk(shell, Some(2), Vec::new(), compose(draft, HINT));
        page(Head::Plain, body)
    });
    panel(studio, desk("geni-paused"), beside, |_, draft| {
        let parts = vec![
            title("Setup paused"),
            plain(
                "Your tasks and terminal sessions are still available. Your request is still here.",
            ),
            button(Look::Soft, "Resume setup"),
            button(Look::Text, "Open Tasks"),
        ];
        let turns = vec![turn(one, parts)];
        let body = talk(shell, Some(2), turns, compose(draft, HINT));
        page(Head::Plain, body)
    });
    let pc = || Head::Computer {
        symbol: Symbol::Monitor,
        name: "Studio PC".to_owned(),
        online: true,
        standing: "Connected".to_owned(),
    };
    for on_phone in [false, true] {
        let (names, place, hint) = if on_phone {
            (
                ["pgeni-connect", "pgeni-assign"],
                Place::Full,
                "Ask on Studio PC…",
            )
        } else {
            (["geni-connect", "geni-assign"], beside, HINT)
        };
        let shot = |name| if on_phone { phone(name) } else { desk(name) };
        let head = || if on_phone { pc() } else { Head::Plain };
        let decisions = (!on_phone).then_some(2);
        panel(studio, shot(names[0]), place, |p, draft| {
            let account = |name: &str, address: &str, tools: &[&str]| Starter {
                name: name.to_owned(),
                address: address.to_owned(),
                agents: tools.iter().map(|one| (*one).to_owned()).collect(),
            };
            let work = ["Outlook Mail", "Slack", "Jira", "Outlook Calendar"];
            let accounts = vec![
                account("Work", "alex@northstar.example", &work),
                account(
                    "Personal",
                    "alex.m@example.net",
                    &["Gmail", "Google Calendar"],
                ),
            ];
            let parts = vec![
                title("Which account should I use?"),
                plain(
                    "Choose an account to see the email, chat and calendar tools available to you.",
                ),
                Part::Own(act(starters(p, accounts, on_phone))),
                button(Look::Text, "Maybe later"),
            ];
            let turns = vec![turn(one, parts)];
            page(head(), talk(shell, decisions, turns, compose(draft, hint)))
        });
        panel(studio, shot(names[1]), place, |p, draft| {
            let form = assign(
                p,
                Assign {
                    name: "Work".to_owned(),
                    address: "alex@northstar.example".to_owned(),
                    others: true,
                    briefing: false,
                    plan: Some(plan(false, false)),
                    problem: None,
                    button: "Connect selected tools".to_owned(),
                    ready: true,
                },
            );
            let turns = vec![turn(one, vec![Part::Form(act(form))])];
            let mut body = talk(shell, decisions, turns, compose(draft, hint));
            // The form takes the place of the accounts, which didn't scroll.
            if let Body::Talk(talk) = &mut body {
                talk.reveal = false;
            }
            page(head(), body)
        });
    }
    panel(studio, desk("geni-routine"), beside, |p, draft| {
        let time: &'static mut String = Box::leak(Box::new("08:30 AM".to_owned()));
        let Part::Agents(all) = agents(false) else {
            unreachable!()
        };
        let form = routine(
            p,
            Routine {
                account: WORK.to_owned(),
                agents: Some(agent_groups(p, all.into_iter().take(1).collect())),
                open: false,
                time: TimeField {
                    id: Id::new("sample-time"),
                    label: "Weekdays · Berlin time".to_owned(),
                    text: time,
                    focused: false,
                },
                missing: None,
                problem: None,
                button: "Schedule briefing".to_owned(),
                ready: true,
            },
            |_| GeniAction::Do(()),
        );
        let turns = vec![turn("Set up a morning briefing", vec![Part::Own(form)])];
        let body = talk(None, Some(8), turns, compose(draft, HINT));
        page(Head::Plain, body)
    });
    panel(studio, desk("geni-scheduled"), beside, |_, draft| {
        let parts = vec![
            title("Weekdays at 08:30"),
            plain("Your Work brief will appear in Scheduled."),
            button(Look::Soft, "View schedule"),
        ];
        let turns = vec![turn("Set up a morning briefing", parts)];
        let body = talk(None, Some(8), turns, compose(draft, HINT));
        page(Head::Plain, body)
    });
}
