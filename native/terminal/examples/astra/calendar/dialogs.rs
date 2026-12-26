//! The dialogs of the calendar with the sample data of the design.
use super::{DAYS, EVENTS, SMALL, WIDE, account, address, range, time, weekday};
use crate::{Studio, desk, phone, sample, sized, studio::Shot};
use eframe::egui::Id;
use togle_native_terminal::{
    pages::calendar::*,
    theme::Palette,
    view::{self, Dialog, clamp},
};

const PEOPLE: [(&str, &str, &str); 5] = [
    ("Maya Chen", "MC", "maya@northstar.example"),
    ("Leo Santos", "LS", "leo@northstar.example"),
    ("Sofia Reed", "SR", "sofia@northstar.example"),
    ("Jordan Ellis", "JE", "jo@northstar.example"),
    ("Mina Patel", "MP", "mina@northstar.example"),
];

/// The invitation while someone writes it.
#[derive(Clone)]
struct Plan {
    title: &'static str,
    name: &'static str,
    note: &'static str,
    /// Which of the people come.
    guests: &'static [usize],
    personal: bool,
    /// An event that exists already.
    event: Option<&'static str>,
    day: i64,
    at: u32,
    minutes: u32,
    times: bool,
}

const NEW: Plan = Plan {
    title: "New meeting",
    name: "",
    note: "",
    guests: &[],
    personal: false,
    event: None,
    day: 0,
    at: 600,
    minutes: 30,
    times: true,
};

const FOUND: Plan = Plan {
    name: "Meeting with Maya",
    guests: &[0],
    day: 0,
    at: 600,
    times: false,
    ..NEW
};

const CHANGE: Plan = Plan {
    title: "Edit meeting",
    name: "Team standup",
    note: "Share one win and call out launch blockers.",
    guests: &[0, 1, 3],
    event: Some("standup"),
    at: 570,
    minutes: 15,
    ..NEW
};

/// Why a time is taken. The first two rules are the ones of the sample guests.
fn taken(plan: &Plan, at: u32) -> Option<String> {
    let end = at + plan.minutes;
    if plan.day == 0 && at < 555 {
        return Some("In the past".into());
    }
    let busy = EVENTS.iter().find(|event| {
        Some(event.id) != plan.event
            && event.day == plan.day
            && at < event.at + event.minutes
            && end > event.at
    });
    busy.map(|event| {
        let name = if event.personal { "Personal" } else { "Work" };
        format!("Busy · {name}")
    })
}

fn date(day: i64) -> String {
    format!("{}, Sep {}", &DAYS[weekday(day)][..3], 15 + day)
}

/// The calendar with its address in the place of its name.
fn addressed(p: &Palette, personal: bool) -> Account {
    Account {
        name: address(personal).into(),
        ..account(p, personal)
    }
}

fn edit(p: &Palette, plan: &Plan) -> Invite {
    let first = |name: &str| name.split(' ').next().unwrap_or_default().to_owned();
    let guests = if plan.personal {
        vec![Guest {
            name: "Avery".into(),
            letters: "AL".into(),
            tone: sample::tone("AL"),
            added: false,
        }]
    } else {
        let people = PEOPLE.iter().enumerate();
        people
            .map(|(at, (name, letters, _))| Guest {
                name: first(name),
                letters: (*letters).into(),
                tone: sample::tone(letters),
                added: plan.guests.contains(&at),
            })
            .collect()
    };
    let calendar = if plan.event.is_some() {
        InviteCalendar::Fixed(addressed(p, plan.personal))
    } else {
        let name = if plan.personal { "Personal" } else { "Work" };
        let note = (!plan.guests.is_empty())
            .then(|| "Switching calendars clears the guest list.".to_owned());
        InviteCalendar::Choice(format!("{name} · {}", address(plan.personal)), note)
    };
    let free = match taken(plan, plan.at) {
        Some(why) => Err(format!("{why}. Choose a different time.")),
        None if plan.guests.is_empty() => Ok("Free on both calendars".into()),
        None => Ok("Free on both calendars and for guests".into()),
    };
    let times = (0..19)
        .map(|half| 510 + half * 30)
        .filter(|at| at + plan.minutes <= 1080)
        .map(|at| Time {
            label: time(at),
            taken: taken(plan, at),
            chosen: at == plan.at,
        })
        .collect();
    Invite {
        title: plan.title.into(),
        next: if plan.guests.is_empty() {
            "Review event".into()
        } else {
            "Review recipients".into()
        },
        ready: !plan.name.is_empty() && free.is_ok(),
        step: InviteStep::Edit(Box::new(InviteEdit {
            calendar,
            problem: None,
            guests,
            address: None,
            date: date(plan.day),
            length: format!("{} min", plan.minutes),
            range: range(plan.at, plan.minutes),
            zone: "Berlin".into(),
            times: (plan.times || free.is_err()).then_some(times),
            free,
            unknown: Vec::new(),
            agenda: true,
        })),
    }
}

fn review(plan: &Plan) -> Invite {
    let people = plan.guests.iter().map(|&at| {
        let (name, letters, address) = PEOPLE[at];
        Person {
            name: name.into(),
            letters: letters.into(),
            tone: sample::tone(letters),
            address: address.into(),
        }
    });
    let account = if plan.personal {
        ("Google Calendar · Personal", "My computer")
    } else {
        ("Outlook Calendar · Work", "My computer")
    };
    Invite {
        title: "Confirm calendar change".into(),
        next: if plan.event.is_some() {
            "Send update".into()
        } else {
            "Send invite".into()
        },
        ready: true,
        step: InviteStep::Review(Box::new(InviteReview {
            from: "From Work".into(),
            address: address(plan.personal).into(),
            via: Some((
                account.0.to_owned(),
                format!("{} · Confirm once for this action", account.1),
            )),
            title: plan.name.into(),
            when: format!(
                "{}, September {} · {} · Berlin",
                DAYS[weekday(plan.day)],
                15 + plan.day,
                range(plan.at, plan.minutes)
            ),
            agenda: plan.note.into(),
            heading: "Recipients".into(),
            people: people.collect(),
            problems: Vec::new(),
            note: "This approval covers one calendar change. This prototype won’t send anything."
                .into(),
        })),
    }
}

fn list(p: &Palette) -> Sources {
    let mails = [
        ("Can we ship on Friday?", "Maya Chen"),
        ("Storefront launch review", "Maya Chen"),
        ("CSV export is off by one day", "Leo Santos"),
        ("Updated onboarding copy", "Sofia Reed"),
        ("Staging access is ready", "Jordan Ellis"),
        ("Weekly product numbers", "Mina Patel"),
    ];
    let tasks = [
        ("Fix dates in CSV exports", "My computer · Ready for review"),
        ("Write the release notes", "Remote PC · Working"),
        ("Review the welcome screen", "My computer · Needs input"),
        ("Check the checkout form", "My computer · To do"),
        ("Verify the Friday release", "Remote PC · Working"),
        ("Update launch checklist", "My computer · Done"),
    ];
    let source = |(at, (title, detail)): (usize, (&str, &str))| Source {
        at,
        title: title.into(),
        detail: detail.into(),
        text: if at == 3 {
            "Sofia would like feedback on the new welcome screen headline.".into()
        } else {
            String::new()
        },
        chosen: at == 3,
        enabled: true,
    };
    Sources {
        account: addressed(p, false),
        title: "Storefront design review".into(),
        text: "The invitation is always included. Choose any extra context for your private brief."
            .into(),
        groups: vec![
            SourceGroup {
                title: "Email".into(),
                sources: mails.into_iter().enumerate().map(source).collect(),
            },
            SourceGroup {
                title: "Tasks".into(),
                sources: (6..).zip(tasks).map(source).collect(),
            },
        ],
        note: "Sources stay on this computer. Review the new brief before sharing it with your phone. Guests receive nothing.".into(),
        problem: None,
        save: "Update brief".into(),
        ready: true,
    }
}

fn question(notes: bool, result: Option<bool>) -> Consent {
    Consent {
        notes,
        title: "Team standup".into(),
        account: (!notes).then(|| "OpenAI · Work · Live support only".into()),
        text: if notes {
            "Follow the transcript and take private notes on this computer. Live AI stays off."
        } else {
            "Live questions and private notes stay on this device."
        }
        .into(),
        after: "After you finish, you can review the recap and suggested follow-up. Paired devices with access to this event can see both.".into(),
        input: "Input · System default".into(),
        note: "Get everyone’s consent before transcribing a real call. This preview uses sample speech and keeps your microphone off.".into(),
        choices: result
            .map(|on| ConsentChoice {
                words: "Use Friday release checks".into(),
                detail: "Include the latest permitted result in private answers about the release. It stays out of the shared recap.".into(),
                text: String::new(),
                on,
            })
            .into_iter()
            .collect(),
        problem: None,
        start: "Start sample meeting".into(),
        ready: true,
    }
}

fn account_first() -> ConnectLive {
    ConnectLive {
        title: "Team standup".into(),
        text: "Live transcription and private answers use a connected OpenAI account. Your meeting prep stays in its own Geni conversation.".into(),
        note: "This preview uses a sample account. No credentials or audio are collected.".into(),
        connect: "Connect sample account".into(),
    }
}

fn dialog<A>(
    studio: &Studio,
    shot: Shot,
    narrow: bool,
    page: impl Fn(&'static Palette) -> Dialog<'static, A>,
) {
    studio.shot(shot, |ctx| {
        view::page(ctx, |ui| {
            let p = view::colors(ui);
            view::dialog(ui.ctx(), Id::new("sample"), narrow, page(p));
        });
    });
}

fn plan(studio: &Studio, name: &'static str, size: [f32; 2], plan: &Plan, checked: bool) {
    let narrow = size[0] < 740.;
    let shot = match narrow {
        true => phone(name),
        false if size == WIDE => desk(name),
        false => sized(name, size),
    };
    dialog(studio, shot, narrow, |p| {
        let page = if checked { review(plan) } else { edit(p, plan) };
        let typed = InviteText {
            title: plan.name.into(),
            agenda: plan.note.into(),
            address: String::new(),
        };
        // A picture is drawn a few times, so what it keeps is small.
        let (page, typed) = (Box::leak(Box::new(page)), Box::leak(Box::new(typed)));
        invite(p, page, typed, None, clamp(0., size[0], WIDE[0]))
    });
}

pub fn draw(studio: &Studio) {
    let small = [390., 844.];
    let launch = Plan {
        name: "Launch check",
        guests: &[0, 1],
        ..NEW
    };
    let personal = Plan {
        personal: true,
        ..NEW
    };
    let busy = Plan { minutes: 60, ..NEW };
    let hidden = Plan {
        times: false,
        ..NEW
    };
    plan(studio, "cal-new", WIDE, &NEW, false);
    plan(studio, "cal-new-guests", WIDE, &launch, false);
    plan(studio, "cal-new-personal", WIDE, &personal, false);
    plan(studio, "cal-new-busy", WIDE, &busy, false);
    plan(studio, "cal-new-hidden", WIDE, &hidden, false);
    plan(studio, "cal-new-900", SMALL, &NEW, false);
    plan(studio, "cal-edit", WIDE, &CHANGE, false);
    plan(studio, "cal-edit-review", WIDE, &CHANGE, true);
    plan(studio, "cal-invite", WIDE, &FOUND, false);
    plan(studio, "cal-invite-review", WIDE, &FOUND, true);
    plan(studio, "phone-cal-new", small, &NEW, false);
    plan(studio, "phone-cal-invite", small, &CHANGE, false);
    plan(studio, "phone-cal-review", small, &CHANGE, true);
    for (name, size) in [("cal-sources", WIDE), ("cal-sources-900", SMALL)] {
        let narrow = size == small;
        let shot = match narrow {
            true => phone(name),
            false if size == WIDE => desk(name),
            false => sized(name, size),
        };
        dialog(studio, shot, narrow, |p| {
            sources(p, Box::leak(Box::new(list(p))), size[0])
        });
    }
    for (name, notes, result) in [
        ("cal-consent", false, Some(false)),
        ("cal-consent-on", false, Some(true)),
        ("cal-consent-notes", true, None),
    ] {
        dialog(studio, desk(name), false, |p| {
            consent(p, Box::leak(Box::new(question(notes, result))))
        });
    }
    dialog(studio, desk("cal-connect"), false, |p| {
        connect_live(p, Box::leak(Box::new(account_first())))
    });
}
