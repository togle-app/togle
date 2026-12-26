//! The dialogs around a message, and the page before an account has an agent.
use super::{page::MAIL, route::route};
use crate::{Shot, Studio, above, beside, desk, phone, sample};
use eframe::egui::{Context, Id};
use togle_native_terminal::{pages::inbox::*, theme::palette, ui::Symbol, view};

pub fn draw(studio: &Studio) {
    for (name, open) in [
        ("send", 5),
        ("post-slack", 2),
        ("post-jira", 3),
        ("phone-send", 5),
        ("phone-post", 2),
    ] {
        reviews(studio, shot(name), &review_of(open), MAIL[open].draft);
    }
    let notes = Review {
        from: "Sending from Work".into(),
        address: "alex@northstar.example".into(),
        route: Some(route("work-codex", "Email", "Outlook Mail")),
        to: Some(("maya@northstar.example".into(), "Release notes".into())),
        ..review_of(5)
    };
    let words = "Hi Maya,\n\nThe notes are ready.\n\nAlex";
    reviews(studio, desk("compose-review"), &notes, words);
    for (name, answer) in [
        ("send-edit", true),
        ("compose", false),
        ("phone-edit", true),
        ("phone-compose", false),
    ] {
        writes(studio, shot(name), answer);
    }
    for name in ["snooze", "phone-snooze"] {
        over(studio, shot(name), |ctx, app| {
            let page = Snooze {
                words: "Move this conversation to Later on both devices. You can bring it back anytime.".into(),
                options: ["Later today · 3 PM", "Tomorrow · 9 AM", "Next Monday · 9 AM"]
                    .map(Into::into)
                    .into(),
            };
            let p = palette(&ctx.style().visuals);
            view::dialog(ctx, Id::new("dialog"), app < 740., snooze(p, &page));
        });
    }
    over(studio, desk("sent-one"), |ctx, app| {
        let p = palette(&ctx.style().visuals);
        let one = Sent {
            account: Account {
                name: "alex.m@example.net".into(),
                color: sample::account(p, true),
            },
            subject: "Re: Dinner on Friday?".into(),
            to: MAIL[5].address.into(),
            words: MAIL[5].draft.into(),
        };
        view::dialog(ctx, Id::new("dialog"), false, sent(p, &[one], app, ()));
    });
    starts(studio);
}

fn shot(name: &'static str) -> Shot {
    if name.starts_with("phone") {
        phone(name)
    } else {
        desk(name)
    }
}

/// Draws a dialog over an empty page.
pub fn over(studio: &Studio, shot: Shot, mut draw: impl FnMut(&Context, f32)) {
    let app = shot.size[0];
    studio.shot(shot, |ctx| {
        view::page(ctx, |_| {});
        draw(ctx, app);
    });
}

fn review_of(index: usize) -> Review {
    let mail = &MAIL[index];
    let route = Some(mail.way());
    let Some(channel) = mail.channel else {
        return Review {
            title: "Review email".into(),
            from: "Sending from Personal".into(),
            address: "alex.m@example.net".into(),
            route,
            confirm: true,
            to: Some((mail.address.into(), format!("Re: {}", mail.subject))),
            note: "This confirms one message. No real email will be sent.".into(),
            problem: None,
            changed: false,
            act: ("Send email".into(), Some(Symbol::Send)),
        };
    };
    let (title, what, act) = if mail.service == "Jira" {
        ("Review Jira comment", "issue", "Add comment")
    } else {
        ("Review Slack reply", "thread", "Post reply")
    };
    Review {
        title: title.into(),
        from: format!("Work · {}", mail.service),
        address: format!("{channel} · {}", mail.subject),
        route,
        confirm: true,
        to: None,
        note: format!("Only this {what} will receive your message. Preview only."),
        problem: None,
        changed: false,
        act: (act.into(), None),
    }
}

fn reviews(studio: &Studio, shot: Shot, page: &Review, words: &str) {
    over(studio, shot, |ctx, app| {
        let p = palette(&ctx.style().visuals);
        view::dialog(
            ctx,
            Id::new("dialog"),
            app < 740.,
            review(p, page, words, app),
        );
    });
}

fn writes(studio: &Studio, shot: Shot, answer: bool) {
    over(studio, shot, |ctx, app| {
        let p = palette(&ctx.style().visuals);
        let mail = &MAIL[5];
        let page = Compose {
            title: if answer { "Edit reply" } else { "New email" }.into(),
            from: vec![
                if answer {
                    "alex.m@example.net"
                } else {
                    "alex@northstar.example"
                }
                .into(),
            ],
            chosen: 0,
            answer,
            ready: answer,
            problem: None,
        };
        let text = |words: &str| {
            if answer {
                words.to_owned()
            } else {
                String::new()
            }
        };
        let (mut to, mut words) = (text(mail.address), text(mail.draft));
        let mut subject = text("Re: Dinner on Friday?");
        let fields = ComposeFields {
            to: &mut to,
            subject: &mut subject,
            words: &mut words,
        };
        let dialog = compose(p, &page, fields, app, None);
        view::dialog(ctx, Id::new("dialog"), app < 740., dialog);
    });
}

fn starts(studio: &Studio) {
    let page = |phone: bool| Start {
        accounts: [
            (
                "Work",
                "alex@northstar.example",
                "Outlook Mail · Slack · Jira · Outlook Calendar",
            ),
            ("Personal", "alex.m@example.net", "Gmail · Google Calendar"),
        ]
        .map(|(name, address, tools)| StartAccount {
            name: name.into(),
            address: address.into(),
            tools: vec![tools.into()],
        })
        .into(),
        phone,
        narrow: phone,
        app: if phone { 390. } else { 1440. },
        managing: false,
    };
    let desk_place = beside([1440., 900.]);
    for (name, place) in [("inbox-start", desk_place), ("phone-inbox-start", above())] {
        let shot = shot(name);
        let page = page(shot.phone);
        studio.shot(shot, |ctx| {
            view::page(ctx, |ui| {
                let p = view::colors(ui);
                view::show(ui, place, start(p, &page));
            });
        });
    }
}
