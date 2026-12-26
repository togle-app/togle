use crate::{Studio, above, above_tall, below, beside, desk, phone, sample, sized, tall_phone};
use eframe::egui::{Rect, pos2};
use togle_native_terminal::{
    pages::{
        goals::{Button, Card, GoalAct, Tone},
        today::*,
    },
    theme::Palette,
    ui::Symbol,
    view::{self, Look, State},
};
use togle_session::plans::{Wanted, wanted};

/// What the picture shows: nothing more, words in the box, or a goal.
#[derive(Clone, Copy, PartialEq)]
enum Shows {
    Plain,
    Typed(&'static str),
    Working,
    Ready,
    Paused,
    /// Nobody can ask Geni.
    Away,
}

const FORM: &str = "Fix the checkout form on small screens";

pub fn draw(studio: &Studio) {
    let wide = [1440., 900.];
    let mut all = vec![
        (desk("r-today"), beside(wide), Shows::Plain),
        (
            sized("r-today-tall", [1440., 1100.]),
            beside([1440., 1100.]),
            Shows::Plain,
        ),
        (
            sized("r-today-1180", [1180., 760.]),
            beside([1180., 760.]),
            Shows::Plain,
        ),
        (
            sized("w900-today", [900., 700.]),
            // The sidebar is a small one in a small window.
            Rect::from_min_max(pos2(62., 46.), pos2(900., 700.)),
            Shows::Plain,
        ),
        (
            desk("r-today-typed"),
            beside(wide),
            Shows::Typed("Fix the checkout layout"),
        ),
        (desk("r-goal-working"), beside(wide), Shows::Working),
        (desk("r-goal-ready"), beside(wide), Shows::Ready),
        (desk("desk-goal-paused"), beside(wide), Shows::Paused),
        (phone("phone-goal-paused"), above(), Shows::Paused),
        (phone("r-phone-today"), above(), Shows::Plain),
        (phone("phone-geni-away"), above(), Shows::Away),
        (tall_phone("r-phone-today-tall"), above_tall(), Shows::Plain),
        (phone("r-phone-goal-working"), above(), Shows::Working),
    ];
    for (name, width) in [
        ("r-today-700", 700.),
        ("w600-today", 600.),
        ("w520-today", 520.),
        ("w400-today", 400.),
        ("w350-today", 350.),
    ] {
        let size = [width, 900.];
        all.push((sized(name, size), below(size), Shows::Plain));
    }
    for (name, small, words) in [
        ("desk-typed", "phone-typed", FORM),
        ("desk-asked", "phone-asked", "What needs me today?"),
        (
            "desk-newtask",
            "phone-newtask",
            "New personal task: call the vendor",
        ),
        (
            "desk-schedule",
            "phone-schedule",
            "Build the storefront every weekday at 9 AM",
        ),
        ("desk-work", "phone-work", "Work through my to-dos"),
    ] {
        all.push((desk(name), beside(wide), Shows::Typed(words)));
        all.push((phone(small), above(), Shows::Typed(words)));
    }
    for (shot, rect, shows) in all {
        let mut draft = match shows {
            Shows::Typed(words) => words.to_owned(),
            _ => String::new(),
        };
        let on_phone = shot.phone;
        studio.shot(shot, |ctx| {
            view::page(ctx, |ui| {
                let p = view::colors(ui);
                let narrow = rect.width() < 740.;
                let typed = matches!(shows, Shows::Typed(_));
                let mut data = today_data(p, narrow, on_phone);
                data.short = !narrow && ctx.content_rect().height() <= 800.;
                data.composer = Some(Composer {
                    name: "Geni".into(),
                    plans: true,
                    away: (shows == Shows::Away).then(|| "Remote PC".into()),
                    does: match wanted(&draft) {
                        Wanted::Plan(_) => Does::Plan,
                        Wanted::Task { .. } => Does::NewTask,
                        Wanted::Schedule => Does::Schedule,
                        Wanted::Work => Does::Work,
                        Wanted::Ask => Does::Ask,
                    },
                });
                match shows {
                    Shows::Working => data.goals = vec![goal(false)],
                    Shows::Ready => {
                        data.goals = vec![goal(true)];
                        // Its result waits for the person too.
                        data.count = "9 things need you".into();
                    }
                    Shows::Paused => data.goals = vec![paused()],
                    Shows::Plain | Shows::Typed(_) | Shows::Away => {}
                }
                if shows == Shows::Working && !data.phone {
                    data.active = "3 active".into();
                }
                view::show(ui, rect, today(p, &data, &mut draft, typed, rect.width()));
            });
        });
    }
}

/// The card of a goal that someone paused.
fn paused() -> Card {
    let mut card = goal(false);
    card.tone = Tone::Waiting;
    card.label = "Plan paused".into();
    card.title = FORM.into();
    card.body = "You paused this plan. Resume when you’re ready.".into();
    let resume = &mut card.buttons[0];
    resume.act = GoalAct::Resume;
    resume.words = "Resume";
    card
}

/// The card of the goal that the design's preview starts.
fn goal(ready: bool) -> Card {
    let button = |act, words, look, arrow| Button {
        act,
        words,
        look,
        symbol: None,
        arrow,
        enabled: true,
    };
    Card {
        key: "goal".into(),
        tone: if ready { Tone::Ready } else { Tone::Working },
        label: if ready {
            "Ready for review"
        } else {
            "Geni is coordinating"
        }
        .into(),
        computer: "My computer".into(),
        symbol: Symbol::Monitor,
        title: "Fix the checkout layout".into(),
        body: if ready {
            "Reviewed the sample change. It is ready for your decision. Nothing was published."
        } else {
            "Reviewing the proposed change before returning it to you."
        }
        .into(),
        buttons: if ready {
            vec![button(GoalAct::Open, "Review result", Look::Primary, true)]
        } else {
            vec![
                button(GoalAct::Pause, "Pause", Look::Outline, false),
                button(GoalAct::Open, "View plan", Look::Text, true),
            ]
        },
    }
}

pub fn today_data(p: &Palette, narrow: bool, phone: bool) -> Today {
    let face = |who: &str| Mark::Face(who.to_owned(), sample::tone(who));
    let request = |key: &str, mark, title: &str, detail: &str| Request {
        key: key.to_owned(),
        mark,
        title: title.to_owned(),
        detail: detail.to_owned(),
        check: None,
        text: String::new(),
        problem: None,
        proof: None,
        buttons: Vec::new(),
    };
    let answer = |look, words: &str, leads| Answer {
        look,
        words: words.to_owned(),
        leads,
        enabled: true,
    };
    let event = |key: &str, time: &str, title: &str, detail: &str, personal| Event {
        key: key.to_owned(),
        time: time.to_owned(),
        title: title.to_owned(),
        detail: detail.to_owned(),
        color: sample::account(p, personal),
    };
    let running = |key: &str, title: &str, state| Running {
        key: key.to_owned(),
        title: title.to_owned(),
        state,
        phase: 0.,
    };
    // The phone of the preview follows a second computer, so it names them.
    let on = |words: &str| {
        if phone {
            format!("My computer · {words}")
        } else {
            words.to_owned()
        }
    };
    Today {
        date: if narrow {
            "Tue, Sep 15"
        } else {
            "Tuesday, September 15"
        }
        .into(),
        narrow,
        phone,
        clock: "9:15 AM · Berlin".into(),
        greeting: "Good morning, Alex".into(),
        count: "8 things need you".into(),
        next: Some(("Team standup in 15 min".into(), "standup".into())),
        composer: None,
        goals: Vec::new(),
        open: Some("review".into()),
        requests: vec![
            Request {
                text: "Should I focus on first-time visitors or people coming back to the app?"
                    .into(),
                buttons: vec![
                    answer(Look::Primary, "First-time visitors", false),
                    answer(Look::Outline, "Returning users", false),
                    answer(Look::Text, "Open task", true),
                ],
                ..request(
                    "review",
                    Mark::State(State::Waiting),
                    "Review the welcome screen",
                    &on("Work · Needs input"),
                )
            },
            request(
                "launch",
                face("MC"),
                "Storefront launch review",
                "Maya Chen · Work",
            ),
            request(
                "demo",
                face("SR"),
                "Which screen goes in the demo?",
                "Sofia Reed · #launch · Work",
            ),
            request(
                "mobile",
                face("LS"),
                "Check the mobile export layout",
                "Leo Santos · WEB-218 · Work",
            ),
            request(
                "csv",
                face("LS"),
                "CSV export is off by one day",
                "Leo Santos · Work",
            ),
            request(
                "dinner",
                face("AL"),
                "Dinner on Friday?",
                "Avery Lin · Personal",
            ),
            Request {
                ..request(
                    "export",
                    Mark::State(State::Ready),
                    "Fix dates in CSV exports",
                    &on("Work · Ready for review"),
                )
            },
        ],
        finished: Vec::new(),
        earlier: None,
        events: vec![
            event("standup", "9:30 AM", "Team standup", "15 min · Work", false),
            event(
                "design",
                "11:00 AM",
                "Storefront design review",
                "45 min · Work",
                false,
            ),
            event(
                "lunch",
                "12:30 PM",
                "Lunch with Avery",
                "60 min · Personal",
                true,
            ),
            event(
                "sync",
                "3:00 PM",
                "Engineering sync",
                "30 min · Work",
                false,
            ),
        ],
        machines: std::iter::once(Machine {
            key: "pc".into(),
            symbol: Symbol::Monitor,
            name: "My computer".into(),
            detail: "1 active".into(),
            sessions: vec![running("web", "Welcome screen", State::Waiting)],
        })
        .chain(phone.then(|| Machine {
            key: "vps".into(),
            symbol: Symbol::Server,
            name: "Remote PC".into(),
            detail: "2 active".into(),
            sessions: vec![
                running("release", "Release notes", State::Working),
                running("api", "Release checks", State::Working),
            ],
        }))
        .collect(),
        active: if phone { "3 active" } else { "2 active" }.into(),
        runs: false,
        short: false,
    }
}
