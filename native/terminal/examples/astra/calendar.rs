use crate::{Studio, above, desk, phone, sample, sized, studio::Shot};
use eframe::egui::{Rect, pos2};
#[path = "calendar/dialogs.rs"]
mod dialogs;

use togle_native_terminal::{pages::calendar::*, theme::Palette, ui::Symbol, view};

/// One meeting of the sample calendar. Days count from Tuesday.
struct Event {
    id: &'static str,
    title: &'static str,
    day: i64,
    at: u32,
    minutes: u32,
    personal: bool,
    guests: &'static [&'static str],
    note: &'static str,
    /// The mail that it came from, and who wrote it.
    source: Option<(&'static str, &'static str, &'static str)>,
    tag: &'static str,
}

const EVENTS: [Event; 8] = [
    Event {
        id: "standup",
        title: "Team standup",
        day: 0,
        at: 570,
        minutes: 15,
        personal: false,
        guests: &["Maya Chen", "Leo Santos", "Jordan Ellis"],
        note: "Share one win and call out launch blockers.",
        source: None,
        tag: "indigo",
    },
    Event {
        id: "design",
        title: "Storefront design review",
        day: 0,
        at: 660,
        minutes: 45,
        personal: false,
        guests: &["Sofia Reed", "Maya Chen"],
        note: "Review the new welcome screen and decide on a headline.",
        source: Some((
            "Updated onboarding copy",
            "Sofia Reed",
            "Sofia would like feedback on the new welcome screen headline.",
        )),
        tag: "teal",
    },
    Event {
        id: "lunch",
        title: "Lunch with Avery",
        day: 0,
        at: 750,
        minutes: 60,
        personal: true,
        guests: &["Avery Lin"],
        note: "Meet at the bookshop café.",
        source: None,
        tag: "peach",
    },
    Event {
        id: "sync",
        title: "Engineering sync",
        day: 0,
        at: 900,
        minutes: 30,
        personal: false,
        guests: &["Leo Santos", "Mina Patel"],
        note: "Check the status of the CSV export fix.",
        source: Some(("CSV export is off by one day", "Leo Santos", "")),
        tag: "indigo",
    },
    Event {
        id: "planning",
        title: "Product planning",
        day: 1,
        at: 600,
        minutes: 45,
        personal: false,
        guests: &["Leo Santos"],
        note: "Map out next week’s work.",
        source: None,
        tag: "teal",
    },
    Event {
        id: "dentist",
        title: "Dentist appointment",
        day: 1,
        at: 900,
        minutes: 60,
        personal: true,
        guests: &[],
        note: "Bring the insurance card.",
        source: None,
        tag: "peach",
    },
    Event {
        id: "metrics",
        title: "Metrics check-in",
        day: 2,
        at: 660,
        minutes: 30,
        personal: false,
        guests: &["Mina Patel"],
        note: "Review checkout completion.",
        source: Some(("Weekly product numbers", "Mina Patel", "")),
        tag: "indigo",
    },
    Event {
        id: "weekly",
        title: "Release retrospective",
        day: 3,
        at: 870,
        minutes: 45,
        personal: false,
        guests: &["Maya Chen", "Leo Santos"],
        note: "Agree on one improvement for next week.",
        source: None,
        tag: "indigo",
    },
];

/// What someone just planned with Find a time.
const FRESH: Event = Event {
    id: "fresh",
    title: "Meeting with Maya",
    day: 0,
    at: 600,
    minutes: 30,
    personal: false,
    guests: &["Maya Chen"],
    note: "No agenda added.",
    source: None,
    tag: "indigo",
};

/// What a picture shows.
#[derive(Clone, Default)]
struct State {
    week: bool,
    /// The chosen day.
    day: i64,
    personal: bool,
    /// The meeting that someone opened.
    event: Option<&'static str>,
    open: bool,
    /// The panel of Geni is open.
    geni: bool,
    /// What is wrong with the agent of the work calendar.
    trouble: Option<&'static str>,
    /// There is no calendar.
    none: bool,
    /// There is a conversation about the meeting.
    talk: bool,
    brief: Stage,
    find: Option<Find>,
    running: Running,
    live: StartLive,
    recap: bool,
    sent: bool,
    /// Someone made it a moment ago.
    fresh: bool,
}

/// How far the brief is, and who can read it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Stage {
    #[default]
    None,
    /// Only the computer that wrote it has it.
    Private,
    Review,
    Shared,
    /// The phone can't ask for one.
    Denied,
}

#[derive(Clone)]
struct Find {
    who: &'static str,
    /// What was checked for the guests, such as " and availability for Maya".
    guests: &'static str,
    length: &'static str,
    minutes: u32,
    /// The day and the minute of each free time.
    slots: &'static [(i64, u32)],
    chosen: Option<usize>,
    into: &'static str,
}

const FIND: Find = Find {
    who: "No guests",
    guests: "",
    length: "30 min",
    minutes: 30,
    slots: &[(0, 600), (1, 660), (2, 600)],
    chosen: Some(0),
    into: "Work",
};

fn clock(at: u32) -> [String; 2] {
    let hour = (at / 60 + 11) % 12 + 1;
    let half = if at < 720 { "AM" } else { "PM" };
    [format!("{hour}:{:02}", at % 60), half.to_owned()]
}

fn time(at: u32) -> String {
    clock(at).join(" ")
}

fn range(at: u32, minutes: u32) -> String {
    let (from, to) = (clock(at), clock(at + minutes));
    if from[1] == to[1] {
        format!("{} – {}", from[0], to.join(" "))
    } else {
        format!("{} – {}", from.join(" "), to.join(" "))
    }
}

/// The day of the week from 0, and the day of the month.
fn weekday(day: i64) -> usize {
    (day + 1).rem_euclid(7) as usize
}

const DAYS: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];

fn short_date(day: i64) -> String {
    format!("Sep {}", 15 + day)
}

fn date(day: i64) -> String {
    format!("{}, {}", &DAYS[weekday(day)][..3], short_date(day))
}

fn long_date(day: i64) -> String {
    format!("{}, September {}", DAYS[weekday(day)], 15 + day)
}

fn letters(name: &str) -> String {
    match name {
        "Jordan Ellis" => "JE".into(),
        _ => name
            .split(' ')
            .filter_map(|part| part.chars().next())
            .collect(),
    }
}

fn account(p: &Palette, personal: bool) -> Account {
    Account {
        name: if personal { "Personal" } else { "Work" }.into(),
        color: sample::account(p, personal),
    }
}

fn address(personal: bool) -> &'static str {
    if personal {
        "alex.m@example.net"
    } else {
        "alex@northstar.example"
    }
}

const ASK: &str = "What decision should everyone leave with?";

/// What a brief says about a meeting.
fn cover(event: &Event) -> String {
    let mail = event.source.map_or("", |(_, _, text)| text);
    [event.note, mail].join(" ").trim().to_owned()
}

/// What the phone knows of a brief that My computer has.
fn handed(stage: Stage) -> SharedBrief {
    let (title, text) = match stage {
        Stage::Shared => ("Shared brief", "Review Friday’s release status with Leo."),
        Stage::Private => (
            "Brief ready on My computer",
            "The owner can review and share an excerpt from My computer.",
        ),
        _ => (
            "Meeting prep",
            "The saved meeting and its sources stay on My computer.",
        ),
    };
    let request = match stage {
        Stage::Denied => None,
        Stage::None => Some("Request brief"),
        _ => Some("Request new brief"),
    };
    let note = match stage {
        Stage::Shared => Some("A new request hides this excerpt until the owner shares again."),
        Stage::Denied => {
            Some("Enable brief requests on My computer to prepare this meeting from your phone.")
        }
        _ => None,
    };
    SharedBrief {
        title: title.into(),
        text: text.into(),
        request: request.map(str::to_owned),
        ready: true,
        note: note.map(str::to_owned),
    }
}

fn meeting(p: &Palette, event: &Event, state: &State, phone: bool) -> Meeting {
    let first = |name: &str| name.split(' ').next().unwrap_or_default().to_owned();
    let mut faces = vec![("AM".to_owned(), sample::tone("AM"))];
    faces.extend(event.guests.iter().map(|name| {
        let letters = letters(name);
        let tone = sample::tone(&letters);
        (letters, tone)
    }));
    let mut names = vec!["You".to_owned()];
    names.extend(event.guests.iter().map(|name| first(name)));
    let source = event.source;
    let live = matches!(state.running, Running::This | Running::Notes);
    let written = !matches!(state.brief, Stage::None | Stage::Denied);
    let card = if state.recap {
        let summary = if phone {
            "The group agreed to confirm the last export check by 2 PM before sharing an update."
        } else {
            "The group is discussing the Storefront release. The open question is the last export check."
        };
        Card::Recap(Recap {
            edit: false,
            record: !phone,
            said: (!phone).then(|| Said {
                open: false,
                lines: vec!["Can we start with the Storefront release?".into()],
                pages: None,
            }),
            summary: summary.into(),
            follow_ups: vec![FollowUp {
                text: "Confirm the final CSV export with Leo".into(),
                step: FollowStep::Offer(Some("Friday release".into())),
            }],
        })
    } else if phone {
        Card::Shared(handed(state.brief))
    } else {
        Card::Prep(Prep {
            sources: true,
            step: Step::Offer("Prepare brief".into()),
            brief: written.then(|| Brief {
                parts: vec![
                    ("What to cover".into(), cover(event)),
                    ("One question to ask".into(), ASK.into()),
                ],
                sharing: Some(Sharing {
                    standing: if state.brief == Stage::Shared {
                        "An excerpt is shared. Preparing again makes the new brief private."
                    } else {
                        "Private on My computer."
                    }
                    .into(),
                    to: "phone".into(),
                    step: match state.brief {
                        Stage::Shared => SharingStep::Shared,
                        Stage::Review => SharingStep::Review {
                            problem: None,
                            ready: true,
                        },
                        _ => SharingStep::Private(true),
                    },
                }),
                again: Some(true),
                origin: if source.is_some() {
                    "Invitation and 1 source".into()
                } else {
                    "Invitation".into()
                },
                links: source
                    .map(|(title, _, _)| (Symbol::Mail, title.to_owned()))
                    .into_iter()
                    .collect(),
            }),
            offer: match source {
                Some((_, who, _)) => {
                    format!("Geni will use this invitation and the linked email from {who}.")
                }
                None => "Geni will use this invitation.".into(),
            },
        })
    };
    // A running meeting without a brief has no preparation.
    let bare = live && !written && !state.recap && !phone;
    Meeting {
        account: account(p, event.personal),
        stamp: ["Sep".into(), (15 + event.day).to_string()],
        title: event.title.into(),
        date: long_date(event.day),
        facts: vec![
            Fact::When(format!("{} · Berlin", range(event.at, event.minutes))),
            Fact::Calendar(address(event.personal).into()),
            Fact::Talk((!phone).then_some(state.talk)),
            Fact::People(faces, names.join(", ")),
        ],
        sent: state.sent.then(|| "Invite sent in preview".into()),
        note: Some(event.note.into()),
        edit: (!live).then_some(Ok(())),
        start: (!phone && !live && !state.recap).then_some(Starts {
            ready: state.running == Running::Nothing,
            live: state.live,
        }),
        source: source.filter(|_| !phone).map(|_| "Source email".into()),
        running: state.running.clone(),
        cards: if bare { Vec::new() } else { vec![card] },
        shared: None,
        notes: None,
        more: Vec::new(),
        offers: Vec::new(),
    }
}

fn data(p: &Palette, state: &State, room: Room, phone: bool) -> Calendar {
    let monday = state.day - weekday(state.day) as i64;
    let week = monday..monday + 7;
    let form = if state.week { Form::Week } else { Form::Agenda };
    let shown: Vec<(usize, &Event)> = EVENTS
        .iter()
        .chain(state.fresh.then_some(&FRESH))
        .enumerate()
        .filter(|(_, event)| !state.none && (!state.personal || event.personal))
        .filter(|(_, event)| state.trouble.is_none() || event.personal)
        .collect();
    let listed = |event: &Event| {
        if state.week {
            week.contains(&event.day)
        } else {
            event.day == state.day
        }
    };
    let rows: Vec<_> = shown.iter().filter(|(_, event)| listed(event)).collect();
    let chosen = rows
        .iter()
        .find(|(_, event)| Some(event.id) == state.event)
        .or_else(|| rows.iter().find(|(_, event)| event.day == state.day))
        .or_else(|| rows.first())
        .copied();
    let mut sections: Vec<Section> = Vec::new();
    let mut last = None;
    for (at, event) in &rows {
        if last != Some(event.day) {
            last = Some(event.day);
            sections.push(Section {
                title: match event.day {
                    0 => "Today".into(),
                    1 => "Tomorrow".into(),
                    day => date(day),
                },
                rows: Vec::new(),
            });
        }
        let section = sections.last_mut().expect("it was just added");
        section.rows.push(Row {
            at: *at,
            time: clock(event.at),
            title: event.title.into(),
            rule: match event.tag {
                "teal" => p.ok,
                "peach" => p.peach,
                _ => p.accent,
            },
            account: account(p, event.personal),
            length: format!("{} min", event.minutes),
            state: (state.sent && Some(event.id) == state.event)
                .then(|| (p.ok, "Invite sent".into())),
            chosen: chosen.is_some_and(|(_, one)| one.id == event.id)
                && (!room.narrow || state.open),
        });
    }
    let span = |name: fn(i64) -> String| format!("{} – {}", name(monday), name(monday + 6));
    let place = |day: i64| (day - monday) as usize;
    Calendar {
        room,
        form,
        scope: if state.personal {
            "Personal"
        } else {
            "All accounts"
        }
        .into(),
        connected: !state.none,
        problem: None,
        phone,
        search: None,
        status: !(phone && state.none),
        add: true,
        setup: false,
        manage: Some(false),
        plan: (!state.none).then(|| {
            match state.day {
                0 => "Plan my day",
                ..0 => "Review this day",
                _ => "Plan this day",
            }
            .into()
        }),
        month: "September 2026".into(),
        span: span(date),
        dates: span(short_date),
        zone: "Berlin".into(),
        days: week
            .clone()
            .map(|day| Day {
                day,
                short: DAYS[weekday(day)][..2].into(),
                name: DAYS[weekday(day)][..3].into(),
                number: (15 + day).to_string(),
                label: date(day),
                busy: shown.iter().any(|(_, event)| event.day == day),
                chosen: day == state.day,
                today: day == 0,
            })
            .collect(),
        back: true,
        forth: true,
        calendars: [false, true]
            .into_iter()
            .filter(|personal| {
                !state.none
                    && (*personal || !state.personal)
                    && (*personal || state.trouble.is_none())
            })
            .map(|personal| account(p, personal))
            .collect(),
        troubles: state
            .trouble
            .map(|why| Trouble {
                words: format!("Work · {why}"),
                missing: "Work availability is missing · Check connection".into(),
                recover: None,
            })
            .into_iter()
            .collect(),
        sections,
        none: if state.week {
            "No events this week".into()
        } else if state.day == 0 {
            "No events today".into()
        } else {
            "No events on this day".into()
        },
        meeting: chosen.map(|(_, event)| meeting(p, event, state, phone)),
        open: state.open,
        date: long_date(state.day),
        hours: Hours {
            first: 8,
            names: (8..18)
                .map(|hour| {
                    let half = if hour < 12 { "AM" } else { "PM" };
                    format!("{} {half}", (hour + 11) % 12 + 1)
                })
                .collect(),
            now: Some(555.),
        },
        tiles: shown
            .iter()
            .filter(|(_, event)| week.contains(&event.day))
            .map(|(at, event)| Tile {
                at: *at,
                day: place(event.day),
                title: event.title.into(),
                time: time(event.at),
                range: range(event.at, event.minutes),
                start: event.at as f32,
                minutes: event.minutes as f32,
                account: account(p, event.personal),
                lane: (0, 1),
                whole: false,
            })
            .collect(),
        finder: state.find.as_ref().map(|find| Finder {
            who: find.who.into(),
            length: find.length.into(),
            checked: format!("I checked both calendars{}.", find.guests),
            slots: find
                .slots
                .iter()
                .map(|&(day, at)| Slot {
                    day: place(day),
                    date: date(day),
                    range: range(at, find.minutes),
                    time: time(at),
                    start: at as f32,
                    minutes: find.minutes as f32,
                })
                .collect(),
            chosen: find.chosen,
            none: "No matches this week. Try a different week or a shorter meeting.".into(),
            from: format!("Calendar · {}", find.into),
            review: if find.guests.is_empty() {
                "Review event".into()
            } else {
                "Review invite".into()
            },
        }),
    }
}

/// The room that a page has in a window with the sidebar this wide.
fn room([width, height]: [f32; 2], sidebar: f32, geni: bool) -> (Rect, Room) {
    let dock = if geni { 377. } else { 0. };
    let rect = Rect::from_min_max(pos2(sidebar, 46.), pos2(width - dock, height));
    let room = Room {
        width: rect.width(),
        window: [width, height],
        narrow: false,
        geni,
    };
    (rect, room)
}

const WIDE: [f32; 2] = [1440., 900.];
const TALL: [f32; 2] = [1440., 1300.];
const MIDDLE: [f32; 2] = [1180., 760.];
const SMALL: [f32; 2] = [900., 700.];

pub fn draw(studio: &Studio) {
    let day = State::default();
    let week = State {
        week: true,
        ..day.clone()
    };
    let on = |event: &'static str, from: &State| State {
        event: Some(event),
        open: true,
        ..from.clone()
    };
    let trouble = |what: &'static str, from: &State| State {
        trouble: Some(what),
        ..from.clone()
    };
    let find = |find: Find| State {
        find: Some(find),
        ..week.clone()
    };
    let stage = |brief: Stage, from: State| State {
        brief,
        talk: true,
        ..from
    };
    let ready = |from: State| stage(Stage::Private, from);
    let free = |live: StartLive, of: &State| State {
        live,
        ..on("standup", of)
    };
    let live = |event: &'static str, running: Running| State {
        running,
        ..on(event, &week)
    };
    let hour = Find {
        who: "Sofia Reed",
        guests: " and availability for Sofia",
        length: "60 min",
        minutes: 60,
        slots: &[(0, 600), (1, 660), (2, 600)],
        ..FIND
    };
    let maya = Find {
        who: "Maya Chen",
        guests: " and availability for Maya",
        ..FIND
    };
    let both = Find {
        who: "Maya and Leo",
        guests: " and availability for Maya and Leo",
        ..FIND
    };
    let personal = Find {
        into: "Personal",
        ..FIND
    };
    let nothing = Find {
        slots: &[],
        chosen: None,
        ..FIND
    };
    let later = Find {
        chosen: Some(2),
        ..FIND
    };
    let of_day = |day: i64, from: &State| State {
        day,
        ..from.clone()
    };
    let own = |from: State| State {
        personal: true,
        ..from
    };
    let desks = [
        ("cal-agenda", WIDE, day.clone()),
        ("cal-agenda-design", WIDE, on("design", &day)),
        ("cal-agenda-design-ready", WIDE, ready(on("design", &day))),
        ("cal-agenda-lunch", WIDE, on("lunch", &day)),
        ("cal-agenda-empty", WIDE, of_day(4, &day)),
        ("cal-agenda-tomorrow", WIDE, of_day(1, &day)),
        ("cal-agenda-personal", WIDE, own(day.clone())),
        (
            "cal-agenda-offline",
            WIDE,
            trouble("Remote PC is offline", &day),
        ),
        (
            "cal-agenda-missing",
            WIDE,
            trouble("Tool setup required", &day),
        ),
        (
            "cal-agenda-expired",
            WIDE,
            trouble("Connection expired", &day),
        ),
        (
            "cal-agenda-none",
            WIDE,
            State {
                none: true,
                ..day.clone()
            },
        ),
        (
            "cal-agenda-invited",
            WIDE,
            State {
                sent: true,
                fresh: true,
                ..on("fresh", &week)
            },
        ),
        ("cal-share-ready", TALL, ready(on("design", &week))),
        (
            "cal-share-review",
            WIDE,
            stage(Stage::Review, on("standup", &day)),
        ),
        (
            "cal-share-shared",
            WIDE,
            stage(Stage::Shared, on("standup", &day)),
        ),
        (
            "cal-share-review-900",
            SMALL,
            stage(Stage::Review, on("standup", &day)),
        ),
        ("cal-prep-talk", WIDE, ready(on("standup", &day))),
        ("cal-agenda-1180", MIDDLE, day.clone()),
        ("cal-agenda-900", SMALL, day.clone()),
        ("cal-agenda-900-design", SMALL, ready(on("design", &day))),
        ("desk-calendar", WIDE, week.clone()),
        ("desk-meeting-prep", WIDE, free(StartLive::Offer, &week)),
        ("cal-week-next", WIDE, of_day(7, &week)),
        (
            "cal-week-offline",
            WIDE,
            trouble("Remote PC is offline", &week),
        ),
        (
            "cal-week-design",
            WIDE,
            State {
                live: StartLive::Offer,
                ..on("design", &week)
            },
        ),
        ("cal-week-design-ready", WIDE, ready(on("design", &week))),
        ("cal-week-1180", MIDDLE, week.clone()),
        ("cal-week-900", SMALL, week.clone()),
        ("cal-week-1180-open", MIDDLE, ready(on("design", &week))),
        ("cal-week-900-open", SMALL, ready(on("design", &week))),
        ("cal-week-780", [780., 700.], week.clone()),
        ("cal-find", WIDE, find(FIND)),
        ("cal-find-picked", WIDE, find(later)),
        ("cal-find-hour", WIDE, find(hour)),
        ("cal-find-none", WIDE, of_day(-7, &find(nothing))),
        ("cal-find-maya", WIDE, find(maya)),
        ("cal-find-mayaleo", WIDE, find(both)),
        ("cal-find-personal", WIDE, own(find(personal))),
        ("cal-find-1180", MIDDLE, find(FIND)),
        ("cal-find-900", SMALL, find(FIND)),
        ("cal-running", WIDE, live("standup", Running::This)),
        ("cal-running-notes", WIDE, live("standup", Running::Notes)),
        ("meeting-live", WIDE, on("standup", &week)),
        ("meeting-free", WIDE, free(StartLive::Offer, &day)),
        ("meeting-down", WIDE, free(StartLive::Down, &week)),
        ("cal-running-other", WIDE, live("design", Running::Other)),
        (
            "cal-recap",
            WIDE,
            State {
                recap: true,
                ..on("standup", &week)
            },
        ),
        (
            "desk-live",
            WIDE,
            State {
                geni: true,
                ..week.clone()
            },
        ),
    ];
    for (name, size, state) in desks {
        let shot = if size == WIDE {
            desk(name)
        } else {
            sized(name, size)
        };
        let sidebar = if size[0] < 1170. { 62. } else { 246. };
        let (rect, room) = room(size, sidebar, state.geni);
        page(studio, shot, rect, room, &state, false);
    }
    let on_phone = |brief: Stage| State {
        brief,
        ..on("standup", &day)
    };
    let phones = [
        ("phone-calendar", day.clone()),
        ("phone-cal-week", week.clone()),
        ("phone-cal-agenda", day.clone()),
        ("phone-cal-empty", of_day(4, &day)),
        ("phone-cal-design", on("design", &day)),
        ("phone-meeting-prep", on_phone(Stage::None)),
        ("phone-brief-ready", on_phone(Stage::Private)),
        ("phone-brief-shared", on_phone(Stage::Shared)),
        ("phone-brief-denied", on_phone(Stage::Denied)),
        (
            "phone-recap",
            State {
                recap: true,
                ..on("standup", &day)
            },
        ),
        (
            "phone-cal-revoked",
            State {
                none: true,
                ..day.clone()
            },
        ),
        ("phone-cal-offline", trouble("Remote PC is offline", &day)),
    ];
    for (name, state) in phones {
        let room = Room {
            width: 390.,
            window: [390., 844.],
            narrow: true,
            geni: false,
        };
        page(studio, phone(name), above(), room, &state, true);
    }
    dialogs::draw(studio);
}

fn page(studio: &Studio, shot: Shot, rect: Rect, room: Room, state: &State, phone: bool) {
    studio.shot(shot, |ctx| {
        view::page(ctx, |ui| {
            let p = view::colors(ui);
            let data = data(p, state, room, phone);
            let mut typed = CalendarText::default();
            let mut events = EVENTS.iter();
            if let Some(event) = events.find(|event| Some(event.id) == state.event) {
                typed.meeting.excerpt = format!("{}\n\n{ASK}", cover(event));
            }
            view::show(ui, rect, calendar(p, &data, &mut typed, None));
            if state.geni {
                ui.push_id("geni", |ui| crate::live::beside(ui, rect));
            }
        });
    });
}
