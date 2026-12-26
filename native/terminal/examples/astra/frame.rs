use crate::{Studio, desk, phone, sample, sized};
use eframe::egui::{Context, Event, Id, Key, Modifiers, PointerButton, Pos2, Rect, vec2};
use togle_native_terminal::{
    pages::frame::*,
    ui::{GeniMark, Symbol},
    view::{self, Look},
};

/// What a picture of the window shows.
#[derive(Clone, Copy)]
struct Scene {
    tab: Tab,
    geni: bool,
    call: Option<Call>,
}

const fn scene(tab: Tab) -> Scene {
    Scene {
        tab,
        geni: false,
        call: None,
    }
}

const TODAY: Scene = scene(Tab::Today);
const ASKED: Scene = Scene {
    geni: true,
    ..TODAY
};

pub fn draw(studio: &Studio) {
    let live = Scene {
        tab: Tab::Calendar,
        geni: true,
        call: Some(Call::Running),
    };
    let start = Scene {
        tab: Tab::Sessions,
        ..ASKED
    };
    for (name, scene) in [
        ("frame-today", TODAY),
        ("frame-tasks", scene(Tab::Tasks)),
        ("frame-inbox", scene(Tab::Inbox)),
        ("frame-calendar", scene(Tab::Calendar)),
        ("frame-devices", scene(Tab::Devices)),
        ("frame-live", live),
        ("frame-start", start),
    ] {
        studio.shot(desk(name), |ctx| window(ctx, scene, &mut None));
    }
    for (name, scene, size) in [
        ("w1180", TODAY, [1180., 760.]),
        ("w1180-tasks", scene(Tab::Tasks), [1180., 760.]),
        ("w1160-tasks", scene(Tab::Tasks), [1160., 760.]),
        ("w1100-geni", ASKED, [1100., 760.]),
        ("w900", TODAY, [900., 700.]),
        ("w900-geni", ASKED, [900., 700.]),
        ("w739", TODAY, [739., 700.]),
        ("w560", TODAY, [560., 700.]),
        ("w440", TODAY, [440., 700.]),
        ("w300", TODAY, [300., 700.]),
        ("low", TODAY, [1440., 640.]),
        ("low-narrow", TODAY, [700., 480.]),
    ] {
        studio.shot(sized(name, size), |ctx| window(ctx, scene, &mut None));
    }
    for (name, tab) in [
        ("frame-phone", Tab::Today),
        ("frame-phone-tasks", Tab::Tasks),
        ("frame-phone-inbox", Tab::Inbox),
        ("frame-phone-calendar", Tab::Calendar),
    ] {
        studio.shot(phone(name), |ctx| window(ctx, scene(tab), &mut None));
    }
    for (name, scene, at) in [
        ("hover-search", TODAY, [1100., 22.]),
        ("hover-geni", TODAY, [1240., 22.]),
        ("hover-min", TODAY, [1325., 22.]),
        ("hover-max", TODAY, [1371., 22.]),
        ("hover-close", TODAY, [1417., 22.]),
        ("hover-nav", TODAY, [100., 110.]),
        ("hover-chosen", TODAY, [100., 74.]),
        ("hover-person", TODAY, [100., 876.]),
        ("hover-divider", TODAY, [246., 600.]),
        ("hover-slim", live, [30., 110.]),
        ("hover-slim-person", live, [30., 876.]),
        ("hover-slim-chosen", live, [30., 182.]),
    ] {
        let acts = [Event::PointerMoved(Pos2::from(at))];
        studio.play(desk(name), &[], &acts, |ctx| {
            window(ctx, scene, &mut None);
        });
    }
    for (name, to) in [("drag-divider", 290.), ("drag-wide", 600.)] {
        let from = Pos2::new(246., 600.);
        let acts = [
            Event::PointerMoved(from),
            Event::PointerButton {
                pos: from,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            },
            Event::PointerMoved(Pos2::new(to, 600.)),
        ];
        let mut width = None;
        studio.play(desk(name), &[], &acts, |ctx| {
            window(ctx, TODAY, &mut width);
        });
    }
    jumps(studio);
    dialogs(studio);
    notes(studio);
}

fn window(ctx: &Context, scene: Scene, width: &mut Option<f32>) {
    // The pictures of the design have no notes beside the pointer.
    ctx.all_styles_mut(|style| style.interaction.tooltip_delay = f32::INFINITY);
    let whole = ctx.content_rect();
    let size = whole.size();
    let one = Bar {
        name: "Togle".to_owned(),
        tools: true,
        geni: scene.geni,
        mark: GeniMark::Online { turning: false },
        news: 0,
        call: scene.call,
        microphone: None,
        controls: Some(Controls::default()),
    };
    let side = Side {
        chosen: Some(scene.tab),
        today: 8,
        inbox: 6,
        calendar: Some("In 15 min".to_owned()),
        recording: false,
        person: Person {
            name: "Alex Morgan".to_owned(),
            letters: "AM".to_owned(),
            tone: sample::tone("AM"),
        },
    };
    view::page(ctx, |ui| {
        let p = view::colors(ui);
        let (top, rest) = whole.split_top_bottom_at_y(bar_height(size.y));
        if view::narrow(ctx) {
            if !togle_native_terminal::theme::on_phone(ctx) {
                view::show(ui, top, bar(p, &one, size));
            }
            let laid = view::lay(ui, strip(p, &side, size), Some(size.x), None);
            let at = whole.left_bottom() - vec2(0., laid.size().y);
            laid.show(ui, at);
            return;
        }
        view::show(ui, top, bar(p, &one, size));
        let mut room = Room {
            width: size.x,
            geni: 0.,
            page: scene.tab,
            list: false,
            chosen: *width,
        };
        let panel = room.panel();
        if scene.geni && !panel.over {
            room.geni = 377_f32.min(panel.widest);
        }
        let sides = room.sides();
        let edge = Rect::from_min_size(rest.min, vec2(sides.sidebar, rest.height()));
        view::show(ui, edge, sidebar(p, &side, sides.sidebar, size));
        if let Some(Edge::Width(wide)) = divider(ui, edge, sides) {
            *width = Some(wide);
        }
    });
}

fn found() -> Vec<Found> {
    let commands = [
        (Symbol::GeniSpark, "Ask Geni", "Alt G"),
        (Symbol::Branch, "Plan a goal", "Geni"),
        (Symbol::GeniSpark, "New Geni session", "Coordinate agents"),
        (Symbol::History, "Geni sessions", "Ask Geni → Sessions"),
        (Symbol::Plus, "New task", "Tasks"),
        (Symbol::Terminal, "New terminal", "Shell"),
        (Symbol::Bot, "Start agent", "Sessions"),
        (Symbol::Calendar2, "Find a meeting time", "Meetings"),
        (Symbol::Plug, "Choose inbox and calendar agents", "MCP"),
        (Symbol::Usage, "Agent usage", "All devices"),
        (Symbol::Settings, "Settings", "Preferences"),
        (Symbol::Mail, "Sent messages", "Inbox"),
        (Symbol::Keyboard, "Keyboard shortcuts", "Guide"),
    ];
    let sessions = [
        ("Storefront · Codex", "Studio PC"),
        ("Welcome screen · Claude Code", "Studio PC"),
        ("Release notes · Claude Code", "VEGA"),
        ("Release checks · Codex", "VEGA"),
        ("Local shell · PowerShell", "Studio PC"),
    ];
    let tasks = [
        ("Fix dates in CSV exports", "Studio PC"),
        ("Write the release notes", "VEGA"),
        ("Review the welcome screen", "Studio PC"),
        ("Check the checkout form", "Studio PC"),
        ("Plan the weekend trip", "Studio PC"),
        ("Verify the Friday release", "VEGA"),
        ("Update launch checklist", "Studio PC"),
    ];
    let mail = [
        (Symbol::Mail, "Can we ship on Friday?", "Email · Maya Chen"),
        (
            Symbol::Mail,
            "Storefront launch review",
            "Email · Maya Chen",
        ),
        (
            Symbol::Slack,
            "Which screen goes in the demo?",
            "#launch · Sofia Reed",
        ),
        (
            Symbol::Jira,
            "Check the mobile export layout",
            "WEB-218 · Leo Santos",
        ),
        (
            Symbol::Mail,
            "CSV export is off by one day",
            "Email · Leo Santos",
        ),
        (Symbol::Mail, "Dinner on Friday?", "Email · Avery Lin"),
        (
            Symbol::Mail,
            "Updated onboarding copy",
            "Email · Sofia Reed",
        ),
        (
            Symbol::Mail,
            "Staging access is ready",
            "Email · Jordan Ellis",
        ),
        (Symbol::Mail, "Weekly product numbers", "Email · Mina Patel"),
    ];
    let meetings = [
        ("Team standup", "Tue, Sep 15"),
        ("Storefront design review", "Tue, Sep 15"),
        ("Lunch with Avery", "Tue, Sep 15"),
        ("Engineering sync", "Tue, Sep 15"),
        ("Product planning", "Wed, Sep 16"),
        ("Dentist appointment", "Wed, Sep 16"),
        ("Metrics check-in", "Thu, Sep 17"),
        ("Release retrospective", "Fri, Sep 18"),
    ];
    let one = |symbol, name: &str, detail: &str| Found {
        symbol,
        name: name.to_owned(),
        detail: detail.to_owned(),
    };
    let all = |symbol, list: &[(&str, &str)]| {
        let list = list.iter().map(|(name, detail)| one(symbol, name, detail));
        list.collect::<Vec<_>>()
    };
    let pages = Tab::ALL.map(|tab| {
        let name = format!("Open {}", tab.name());
        one(tab.symbol(), &name, &format!("Alt {}", tab.number()))
    });
    let commands = commands.map(|(symbol, name, detail)| one(symbol, name, detail));
    let mail = mail.map(|(symbol, name, detail)| one(symbol, name, detail));
    [
        commands.to_vec(),
        pages.to_vec(),
        all(Symbol::Terminal, &sessions),
        vec![one(
            Symbol::GeniSpark,
            "Friday release · Geni · Claude Code",
            "Studio PC",
        )],
        all(Symbol::Tasks, &tasks),
        mail.to_vec(),
        all(Symbol::Calendar2, &meetings),
    ]
    .concat()
}

fn jumps(studio: &Studio) {
    let down = Event::Key {
        key: Key::ArrowDown,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    let text = |text: &str| vec![Event::Text(text.to_owned())];
    let over = |x| Event::PointerMoved(Pos2::new(x, 470.));
    for (shot, acts) in [
        (desk("jump"), vec![]),
        (desk("jump-text"), text("release")),
        (desk("jump-none"), text("zebra")),
        (desk("jump-down"), vec![down; 14]),
        (desk("jump-hover"), vec![over(690.), over(700.)]),
        (phone("phone-jump"), vec![]),
        (phone("phone-jump-text"), text("release")),
        (phone("phone-jump-none"), text("zebra")),
    ] {
        let all = found();
        let (mut words, mut chosen) = (String::new(), 0);
        let mut first = None;
        studio.play(shot, &[], &acts, |ctx| {
            // Each picture begins with an empty field.
            let pass = ctx.cumulative_pass_nr();
            if first.is_none_or(|first| pass <= first) {
                first = Some(pass);
                words.clear();
                chosen = 0;
            }
            window(ctx, TODAY, &mut None);
            let fits = find(&all, &words);
            let fits: Vec<&Found> = fits.into_iter().map(|at| &all[at]).collect();
            let shown = Jump {
                text: &mut words,
                found: &fits,
                chosen,
            };
            for action in jump(ctx, view::narrow(ctx), shown).actions {
                if let JumpAction::Choose(at) = action {
                    chosen = at;
                }
            }
        });
    }
}

fn dialogs(studio: &Studio) {
    for shot in [desk("dialog"), phone("phone-dialog")] {
        studio.shot(shot, |ctx| {
            window(ctx, TODAY, &mut None);
            let one = view::Dialog {
                title: "Sent in preview".to_owned(),
                width: 478.,
                body: view::para("No messages sent yet."),
                footer: vec![],
                close: (),
            };
            view::dialog(ctx, Id::new("sent"), view::narrow(ctx), one);
        });
    }
    studio.shot(desk("dialog-foot"), |ctx| {
        window(ctx, scene(Tab::Calendar), &mut None);
        let p = togle_native_terminal::theme::palette(&ctx.style().visuals);
        let note = view::flex()
            .gap(9.)
            .align(taffy::prelude::AlignItems::START)
            .font(12.5, 440)
            .line(1.5)
            .ink(p.muted)
            .kids([
                view::icon(Symbol::Lock, 17.).mt(2.),
                view::text(
                    "Get everyone’s consent before transcribing a real call. This preview uses \
                     sample speech and keeps your microphone off.",
                )
                .flexes(0., 1., 0.)
                .css(|css| css.flex_basis = taffy::prelude::Dimension::auto()),
            ]);
        let one = view::Dialog {
            title: "Start live support?".to_owned(),
            width: 478.,
            body: view::block().kids([
                view::h3(p, "Team standup"),
                view::para(
                    "Live questions and private notes stay on this device. The recap and \
                     suggested follow-up appear on paired devices after you finish.",
                )
                .mb(12.),
                note,
            ]),
            footer: vec![
                view::btn(p, Look::Plain, "Cancel"),
                view::btn(p, Look::Primary, "Start sample meeting"),
            ],
            close: (),
        };
        view::dialog(ctx, Id::new("live"), false, one);
    });
}

fn notes(studio: &Studio) {
    for (shot, words, offer) in [
        (desk("note"), "Schedule paused", None),
        (desk("note-undo"), "Marked as done", Some(("Undo", ()))),
        (phone("phone-note"), "Marked as done", Some(("Undo", ()))),
    ] {
        studio.shot(shot, |ctx| {
            window(ctx, scene(Tab::Tasks), &mut None);
            view::toast(ctx, view::narrow(ctx), words, offer, ());
        });
    }
}
