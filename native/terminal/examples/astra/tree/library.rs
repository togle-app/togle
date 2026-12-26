//! The Geni sessions and saved conversations in the panel of Ask Geni.
use super::still;
use crate::{Studio, desk, phone};
use eframe::egui::{Context, Rect, pos2, vec2};
use togle_native_terminal::{
    pages::library::{self, Library, Mark, Row, Section},
    ui::{AgentMark, Symbol},
    view,
};

/// What the library shows. The texts belong to the sample workspace.
#[derive(Clone, Copy, Default)]
struct Scene {
    section: Section,
    phone: bool,
    convert: bool,
    find: &'static str,
    /// The conversation in Slack is pinned.
    pinned: bool,
    /// Someone chooses the Geni session of a task.
    task: bool,
}

fn row(key: &str, mark: Mark, title: &str, about: &str) -> Row {
    Row {
        key: key.into(),
        mark,
        title: title.into(),
        about: about.into(),
        can: Ok(()),
        pinned: None,
    }
}

fn talk(symbol: Symbol, title: &str, about: &str, pinned: bool) -> Row {
    Row {
        pinned: Some(pinned),
        ..row(title, Mark::Symbol(symbol), title, about)
    }
}

fn demo(pinned: bool) -> Row {
    talk(
        Symbol::Slack,
        "Which screen goes in the demo?",
        "Work · Slack · Which screen should Sofia use?",
        pinned,
    )
}

fn rows(scene: Scene) -> Vec<Row> {
    if !scene.find.is_empty() {
        return vec![];
    }
    let agent = |tool: &str, title: &str, place: &str| {
        let about = format!("{tool} · {place}");
        row(title, Mark::Agent(AgentMark::of(tool, tool)), title, &about)
    };
    match scene.section {
        Section::Geni if scene.convert => vec![
            agent("Codex", "Storefront", "My computer · storefront"),
            agent("Claude Code", "Welcome screen", "My computer · web"),
            agent("Codex", "Release checks", "My computer · api-server"),
        ],
        Section::Geni => {
            let lead = |title: &str, about: &str| row(title, Mark::Geni, title, about);
            let friday = lead("Friday release", "Claude Code · My computer · 2 linked");
            let audit = lead("Export audit", "Codex · My computer · 1 linked");
            [friday]
                .into_iter()
                .chain(scene.task.then_some(audit))
                .collect()
        }
        Section::Inbox => vec![
            demo(scene.pinned),
            talk(
                Symbol::Mail,
                "Storefront launch review",
                "Work · Email · Summarize the launch review request",
                false,
            ),
        ],
        Section::Calendar => vec![talk(
            Symbol::Calendar2,
            "Storefront design review",
            "Work · Calendar · Brief prepared from the selected sources",
            false,
        )],
        Section::Live => vec![row(
            "standup",
            Mark::Symbol(Symbol::Mic),
            "Team standup",
            "OpenAI · Finished · 1 private question",
        )],
    }
}

/// The panel where the dock puts it, or over the whole phone.
fn library(scene: Scene) -> impl FnMut(&Context) {
    let mut find = scene.find.to_owned();
    move |ctx| {
        still(ctx);
        let p = view::page(ctx, |ui| view::colors(ui));
        let whole = ctx.content_rect();
        let place = match scene.phone {
            true => Rect::from_min_max(pos2(0., 1.), whole.max),
            false => Rect::from_min_size(
                pos2(whole.right() - 376., 46.),
                vec2(376., whole.height() - 46.),
            ),
        };
        let pinned = scene.pinned && scene.section == Section::Geni;
        let page = Library {
            section: scene.section,
            live: !scene.phone,
            query: &mut find,
            convert: scene.convert,
            converts: true,
            task: scene.task,
            meeting: false,
            rows: rows(scene),
            rest: 0,
            pinned: pinned.then(|| demo(true)).into_iter().collect(),
            typing: !scene.find.is_empty(),
        };
        eframe::egui::Area::new(library::id())
            .fixed_pos(place.min)
            .show(ctx, |ui| {
                view::show(ui, place, library::panel(p, scene.phone, page));
            });
    }
}

pub fn draw(studio: &Studio) {
    let calm = Scene::default();
    let at = |section| Scene { section, ..calm };
    let shots = [
        ("lib-geni", calm),
        (
            "lib-convert",
            Scene {
                convert: true,
                ..calm
            },
        ),
        (
            "lib-none",
            Scene {
                find: "zzz",
                ..calm
            },
        ),
        ("desk-team-choose", Scene { task: true, ..calm }),
        ("lib-inbox", at(Section::Inbox)),
        (
            "lib-inbox-pinned",
            Scene {
                pinned: true,
                ..at(Section::Inbox)
            },
        ),
        (
            "lib-pinned",
            Scene {
                pinned: true,
                ..calm
            },
        ),
        ("lib-calendar", at(Section::Calendar)),
        ("lib-live", at(Section::Live)),
    ];
    for (name, scene) in shots {
        studio.shot(desk(name), library(scene));
    }
    studio.point(desk("lib-hover"), pos2(1200., 246.), library(calm));
    let small = Scene {
        phone: true,
        ..calm
    };
    studio.shot(phone("lib-phone"), library(small));
    let inbox = Scene {
        section: Section::Inbox,
        ..small
    };
    studio.shot(phone("lib-phone-inbox"), library(inbox));
}
