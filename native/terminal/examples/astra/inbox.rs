use crate::{Shot, Studio, above, below, beside, desk, phone, sized};
use eframe::egui::{Context, Id, Rect, vec2};
use togle_native_terminal::{pages::inbox::*, pages::route::Issue, view};

#[path = "inbox/dialogs.rs"]
mod dialogs;
#[path = "inbox/page.rs"]
mod page;
#[path = "inbox/route.rs"]
mod route;
#[path = "inbox/status.rs"]
mod status;
use page::{Checks, Scene};

pub fn draw(studio: &Studio) {
    route::draw(studio);
    messages(studio);
    lists(studio);
    sizes(studio);
    phones(studio);
    dialogs::draw(studio);
    status::draw(studio);
}

/// The size of a picture, and whether it is one of the phone.
type Screen = ([f32; 2], bool);

const DESK: Screen = ([1440., 900.], false);

/// Shows a scene where the page has its place in such a picture.
fn show(ctx: &Context, (size, phone): Screen, scene: &Scene) {
    let window = vec2(size[0], size[1]);
    let narrow = phone || window.x < 740.;
    let rect = match size {
        _ if phone => above(),
        _ if narrow => below(size),
        _ => {
            let mut rect = beside(size);
            // The sidebar is a small one in a small window and beside Geni.
            if window.x <= 1100. {
                rect.min.x = 62.;
            }
            if scene.geni {
                rect.max.x = 1063.;
            }
            rect
        }
    };
    show_in(ctx, rect, window, scene, narrow, phone);
}

fn show_in(
    ctx: &Context,
    rect: Rect,
    window: eframe::egui::Vec2,
    scene: &Scene,
    narrow: bool,
    phone: bool,
) {
    view::page(ctx, |ui| {
        let page = scene.page(view::colors(ui), window, narrow, phone);
        let mut search = scene.search.unwrap_or_default().to_owned();
        let mut reply = scene.reply.unwrap_or_default().to_owned();
        let fields = InboxFields {
            search: &mut search,
            reply: &mut reply,
        };
        show_inbox(ui, rect, &page, fields);
    });
}

/// The invitation as its address opens it, which leaves it unread.
fn launch() -> Scene {
    Scene {
        open: "launch",
        ..Scene::default()
    }
}

fn shoot(studio: &Studio, shot: Shot, scene: Scene) {
    let screen = (shot.size, shot.phone);
    studio.shot(shot, |ctx| show(ctx, screen, &scene));
}

fn messages(studio: &Studio) {
    for (name, open) in [
        ("mail-slack", "slack"),
        ("mail-jira", "jira"),
        ("mail-csv", "csv"),
        ("mail-dinner", "dinner"),
        ("mail-copy", "copy"),
        ("mail-access", "access"),
        ("mail-metrics", "metrics"),
    ] {
        shoot(studio, desk(name), Scene::read(open));
    }
    shoot(studio, desk("desk-inbox"), Scene::default());
    shoot(studio, desk("desk-email"), launch());
    for (name, issue) in [
        ("desk-missing", Issue::Missing),
        ("desk-expired", Issue::Expired),
    ] {
        let calendar = Some(issue);
        shoot(
            studio,
            desk(name),
            Scene {
                calendar,
                ..launch()
            },
        );
    }
    shoot(
        studio,
        desk("email-time"),
        Scene {
            slot: 1,
            ..launch()
        },
    );
    let invited = Scene {
        invited: true,
        ..Scene::read("launch")
    };
    shoot(studio, desk("email-invited"), invited);
    for (name, checks) in [
        ("ship-later", Checks::Later),
        ("ship-watching", Checks::Watching),
        ("ship-complete", Checks::Complete),
    ] {
        shoot(
            studio,
            desk(name),
            Scene {
                checks,
                ..Scene::default()
            },
        );
    }
    let draft = |open: &'static str| {
        let mail = page::MAIL.iter().find(|mail| mail.id == open).unwrap();
        Some(mail.draft)
    };
    for (name, checks) in [("ship-draft", Checks::Now), ("ship-stale", Checks::Stale)] {
        let reply = draft("ship");
        shoot(
            studio,
            desk(name),
            Scene {
                checks,
                reply,
                ..Scene::default()
            },
        );
    }
    let waits = Scene {
        checks: Checks::Later,
        ..Scene::default()
    };
    let done = Scene {
        checks: Checks::Complete,
        ..Scene::default()
    };
    let stale = Scene {
        checks: Checks::Stale,
        reply: draft("ship"),
        ..Scene::default()
    };
    for ([smaller, small, handset], scene) in [
        (
            ["ship-later-1180", "ship-later-900", "phone-ship-later"],
            waits,
        ),
        (
            [
                "ship-complete-1180",
                "ship-complete-900",
                "phone-ship-complete",
            ],
            done,
        ),
        (
            ["ship-stale-1180", "ship-stale-900", "phone-ship-stale"],
            stale,
        ),
    ] {
        shoot(studio, sized(smaller, [1180., 760.]), scene.clone());
        shoot(studio, sized(small, [900., 700.]), scene.clone());
        let elsewhere = Scene {
            host: Some("Remote PC"),
            ..scene
        };
        shoot(studio, phone(handset), elsewhere);
    }
    for (name, open) in [
        ("reply-draft", "dinner"),
        ("reply-slack", "slack"),
        ("reply-jira", "jira"),
    ] {
        let reply = draft(open);
        shoot(
            studio,
            desk(name),
            Scene {
                reply,
                ..Scene::read(open)
            },
        );
    }
    let open = Scene {
        reply: Some(""),
        ..Scene::read("dinner")
    };
    shoot(studio, desk("reply-open"), open.clone());
    studio.shot(desk("reply-focus"), |ctx| {
        write_reply(ctx);
        show(ctx, DESK, &open);
    });
    let details = true;
    shoot(
        studio,
        desk("details"),
        Scene {
            details,
            ..Scene::read("dinner")
        },
    );
}

fn lists(studio: &Studio) {
    let tab = |mailbox| Scene {
        mailbox,
        ..Scene::default()
    };
    shoot(studio, desk("tab-all"), tab(Mailbox::All));
    shoot(studio, desk("tab-later"), tab(Mailbox::Later));
    shoot(studio, desk("tab-handled"), tab(Mailbox::Handled));
    let later = Scene {
        snoozed: &["slack"],
        ..Scene::read("slack")
    };
    let mailbox = Mailbox::Later;
    shoot(studio, desk("tab-later-one"), Scene { mailbox, ..later });
    let handled = Scene {
        handled: &["jira"],
        ..Scene::read("jira")
    };
    let mailbox = Mailbox::Handled;
    shoot(
        studio,
        desk("tab-handled-one"),
        Scene { mailbox, ..handled },
    );
    for (name, words) in [("search-some", "friday"), ("search-none", "xylophone")] {
        let search = Some(words);
        shoot(
            studio,
            desk(name),
            Scene {
                search,
                ..Scene::default()
            },
        );
    }
    studio.shot(desk("search-open"), |ctx| {
        let search = Some("");
        ctx.memory_mut(|memory| memory.request_focus(Id::new("inbox-search")));
        show(
            ctx,
            DESK,
            &Scene {
                search,
                ..Scene::default()
            },
        );
    });
    let personal = Scene {
        account: 2,
        open: "dinner",
        ..Scene::default()
    };
    shoot(studio, desk("scope-personal"), personal.clone());
    let slack = Scene {
        source: 2,
        open: "slack",
        ..Scene::default()
    };
    shoot(studio, desk("source-slack"), slack);
    let nobody = true;
    shoot(studio, desk("inbox-nobody"), Scene { nobody, ..personal });
    let offline = Scene {
        calendar: Some(Issue::Offline),
        ..launch()
    };
    shoot(studio, desk("inbox-offline"), offline);
    let trouble = true;
    shoot(
        studio,
        desk("trouble"),
        Scene {
            trouble,
            ..Scene::default()
        },
    );
    let geni = true;
    shoot(
        studio,
        desk("inbox-geni"),
        Scene {
            geni,
            ..Scene::default()
        },
    );
    for (name, at) in [("hover-row", [400., 500.]), ("hover-picked", [400., 290.])] {
        studio.point(desk(name), at.into(), |ctx| {
            show(ctx, DESK, &Scene::default());
        });
    }
    studio.point(desk("trouble-hover"), [400., 215.].into(), |ctx| {
        show(
            ctx,
            DESK,
            &Scene {
                trouble,
                ..Scene::default()
            },
        );
    });
}

fn sizes(studio: &Studio) {
    let slack = || Scene {
        reply: Some(page::MAIL[2].draft),
        ..Scene::read("slack")
    };
    let list = Scene {
        reading: false,
        ..Scene::default()
    };
    let trouble = Scene {
        trouble: true,
        ..Scene::default()
    };
    for (name, size, scene) in [
        ("inbox-1180", [1180., 760.], Scene::default()),
        ("email-1180", [1180., 760.], launch()),
        ("slack-1180", [1180., 760.], slack()),
        ("inbox-1000", [1000., 800.], Scene::default()),
        ("email-1000", [1000., 800.], launch()),
        ("inbox-900", [900., 700.], Scene::default()),
        ("email-900", [900., 700.], launch()),
        ("slack-900", [900., 700.], slack()),
        ("trouble-900", [900., 700.], trouble),
        ("inbox-700", [700., 900.], list.clone()),
        ("email-700", [700., 900.], launch()),
        ("inbox-700-list", [700., 900.], list),
        ("inbox-1920", [1920., 1080.], Scene::default()),
        ("email-1920", [1920., 1080.], launch()),
    ] {
        shoot(studio, sized(name, size), scene);
    }
}

fn phones(studio: &Studio) {
    let list = |mailbox| Scene {
        mailbox,
        reading: false,
        ..Scene::default()
    };
    shoot(studio, phone("phone-inbox"), list(Mailbox::Priority));
    shoot(studio, phone("phone-tab-all"), list(Mailbox::All));
    shoot(studio, phone("phone-tab-later"), list(Mailbox::Later));
    let trouble = Scene {
        trouble: true,
        ..list(Mailbox::Priority)
    };
    shoot(studio, phone("phone-trouble"), trouble);
    let search = Scene {
        search: Some("friday"),
        ..list(Mailbox::Priority)
    };
    shoot(studio, phone("phone-search"), search);
    shoot(studio, phone("phone-email"), launch());
    shoot(studio, phone("phone-missing"), list(Mailbox::Priority));
    let missing = Scene {
        calendar: Some(Issue::Missing),
        ..Scene::read("launch")
    };
    shoot(studio, phone("phone-email-missing"), missing);
    for (name, open) in [
        ("phone-mail-ship", "ship"),
        ("phone-mail-slack", "slack"),
        ("phone-mail-jira", "jira"),
        ("phone-mail-dinner", "dinner"),
    ] {
        shoot(studio, phone(name), Scene::read(open));
    }
    let details = Scene {
        details: true,
        ..Scene::read("dinner")
    };
    shoot(studio, phone("phone-details"), details);
    for (name, open) in [("phone-reply", 5), ("phone-reply-slack", 2)] {
        let mail = &page::MAIL[open];
        let reply = Some(mail.draft);
        shoot(
            studio,
            phone(name),
            Scene {
                reply,
                ..Scene::read(mail.id)
            },
        );
    }
}
