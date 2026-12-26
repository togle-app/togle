//! The bar over a Geni session.
use super::{Bar, Home, Part, Room, Task, TeamAction, View, Way};
use crate::{
    pages::session::{Header, Leads, Tasks, header},
    theme::Palette,
    ui::Symbol,
    view::*,
};
use taffy::prelude::{AlignSelf, Dimension, JustifyContent};

pub(super) fn bar<'a>(p: &'static Palette, bar: &Bar, room: Room) -> Part<'a> {
    if let Some(home) = &bar.home {
        return own(p, bar, home, room);
    }
    let width = room.width;
    let folds = width <= 640.;
    let low = room.window.y <= 500.;
    let tool = |look, symbol, label: &str| tool(p, look, symbol, label, room);
    let way = bar.way.as_ref().map(|way| match way {
        Way::Back(page) => {
            tool(Look::Plain, Symbol::Back, &format!("Back to {page}")).on(TeamAction::Back)
        }
        Way::Sidebar(shown) => {
            let label = if *shown {
                "Hide session list"
            } else {
                "Show session list"
            };
            tool(Look::Plain, Symbol::Sidebar, label).on(TeamAction::Sidebar)
        }
    });
    let focus = bar.focus.map(|on| {
        let label = match (on, bar.view) {
            (true, _) => "Leave focus mode",
            (_, View::Terminal) => "Focus terminal",
            (_, View::Chat) => "Focus Geni session",
        };
        let symbol = if on { Symbol::Shrink } else { Symbol::Expand };
        tool(Look::Plain, symbol, label).on(TeamAction::Focus)
    });
    let cross = bar
        .closes
        .then(|| tool(Look::Plain, Symbol::SmallX, "Close Geni session").on(TeamAction::Back));
    let end = [
        Some(tool(Look::Quiet, Symbol::Sliders, "Manage Geni session").on(TeamAction::Manage)),
        focus,
        cross,
    ];
    let controls = controls(p, bar, room);
    let el = row()
        .fixed()
        .min_h(match () {
            () if low => 40.,
            () if width <= 545. => 55.,
            () => 61.,
        })
        .border_b(1., p.line)
        .maybe(way)
        .kid_if(width > 320., || orb(26.))
        .kid(name(p, bar, room));
    if folds {
        // The controls have the second line for themselves.
        return el
            .wrap()
            .gaps(4., 6.)
            .pad((6., 12., 8.))
            .kids(end.into_iter().flatten())
            .kid(
                controls
                    .css(|css| css.flex_basis = Dimension::percent(1.))
                    .justify(JustifyContent::SPACE_BETWEEN)
                    .gap(6.),
            );
    }
    el.gap(10.)
        .pad((
            if low { 3. } else { 10. },
            if width <= 660. { 14. } else { 22. },
        ))
        .kid(controls)
        .kids(end.into_iter().flatten())
}

/// The header of a Geni session that has the page for itself.
fn own<'a>(p: &'static Palette, bar: &Bar, home: &Home, room: Room) -> Part<'a> {
    let shown = Header {
        back: match &bar.way {
            Some(Way::Back(page)) => Some(page.clone()),
            _ => None,
        },
        list: match bar.way {
            Some(Way::Sidebar(shown)) => Some(shown),
            _ => None,
        },
        geni: home.phone,
        title: bar.name.clone(),
        server: home.server,
        computer: home.computer.clone(),
        account: home.account.clone(),
        state: Some((home.state, phase(&bar.name))),
        leads: Some(Leads {
            view: bar.view,
            linked: bar.linked,
            open: bar.open,
        }),
        tasks: match bar.task {
            Task::Linked(true) => Tasks::One,
            Task::Linked(false) => Tasks::Alone,
            Task::None(true) => Tasks::None,
            Task::None(false) => Tasks::Never,
        },
        focus: bar.focus,
        ..Header::default()
    };
    // Every press of this header is one of a Geni session.
    let act = |press| super::pressed(press).unwrap_or(TeamAction::Back);
    let el = header(p, shown, room, act).fixed();
    let chat = bar.view == View::Chat;
    el.when(chat, |el| el.border_b(1., p.line))
}

/// A button with only an icon.
fn tool<'a>(p: &'static Palette, look: Look, symbol: Symbol, label: &str, room: Room) -> Part<'a> {
    let width = room.width;
    let size = if width <= 545. { 18. } else { 16. };
    let el = btn_icon(p, look, symbol, size, label).weight(505);
    match () {
        () if room.narrow => {
            let width = if room.window.x <= 380. { 33. } else { 38. };
            el.w(width).min_h(40.).pad(0.)
        }
        () if width <= 350. => el.w(32.).min_h(34.).pad(0.),
        () if width <= 545. => el.w(34.).min_h(34.).pad(0.),
        () if width <= 660. => el.w(29.).pad((5., 7.)),
        () => el,
    }
}

fn name<'a>(p: &'static Palette, bar: &Bar, room: Room) -> Part<'a> {
    let size = if room.width <= 490. { 14. } else { 15. };
    let title = text(&bar.name).font(size, 625).ink(p.ink).ellipsis();
    let el = block().grow().kid(title);
    let words = match bar.linked {
        0 => "View children".to_owned(),
        1 => "1 linked session".to_owned(),
        count => format!("{count} linked sessions"),
    };
    let arrow = if bar.open {
        Symbol::Up
    } else {
        Symbol::Chevron
    };
    el.kid(
        press(p)
            .align_self(AlignSelf::START)
            .css(|css| css.justify_self = Some(AlignSelf::START))
            .css(|css| css.size.width = Dimension::auto())
            .pad((1., 0.))
            .min_h(21.)
            .gap(4.)
            .px(12.)
            .line(1.4)
            .nowrap()
            .ink(p.accent)
            .kids([text(words), icon(arrow, 13.)])
            .selected(bar.open)
            .id("team-linked")
            .on(TeamAction::Linked),
    )
}

/// Chat or terminal, and its task.
fn controls<'a>(p: &'static Palette, bar: &Bar, room: Room) -> Part<'a> {
    let narrow = room.width <= 400.;
    let views = [
        (View::Chat, "Chat", Symbol::GeniSpark),
        (View::Terminal, "Terminal", Symbol::Terminal),
    ];
    let views = views.into_iter().map(|(view, words, symbol)| {
        let on = view == bar.view;
        press(p)
            .pad((5., if narrow { 9. } else { 10. }))
            .gap(6.)
            .min_h(27.)
            .px(12.5)
            .ink(p.muted)
            .nowrap()
            .kid_if(!narrow, || icon(symbol, 16.))
            .kid(text(words))
            .when(on, |el| {
                el.fill(p.tint)
                    .ink(p.accent)
                    .shadow(0., 1., 3., 0., veil(egui::Color32::BLACK, 0x11))
                    .inset(0., 0., 1., veil(egui::Color32::WHITE, 0x05))
            })
            .label(words)
            .selected(on)
            .on(TeamAction::View(view))
    });
    let views = flex()
        .fixed()
        .pad(3.)
        .gap(2.)
        .radius(10.)
        .fill(p.field)
        .border(1., p.line)
        // It has no name of its own: a named box would hide the names of the
        // two buttons from a screen reader.
        .kids(views);
    row().fixed().gap(12.).kids([views, task(p, bar, room)])
}

fn task<'a>(p: &'static Palette, bar: &Bar, room: Room) -> Part<'a> {
    let small = |el: Part<'a>| {
        let el = el.px(12.5);
        match () {
            () if room.width <= 400. => el.pad((7., 8.)).gap(5.),
            () if room.width <= 660. => el.pad((7., 8.)),
            () => el,
        }
    };
    let Task::Linked(manages) = bar.task else {
        let el = btn_with(p, Look::Outline, Symbol::Link, "Link task");
        return small(el)
            .label("Link task")
            .disabled(bar.task == Task::None(false))
            .on(TeamAction::LinkTask);
    };
    let open = small(btn_with(p, Look::Soft, Symbol::Tasks, "Open task"))
        .label("Open task")
        .on(TeamAction::OpenTask);
    if !manages {
        return open;
    }
    let more = btn_icon(p, Look::Soft, Symbol::Chevron, 14., "Manage task link");
    let more = more
        .radii([0., 8., 8., 0.])
        .ink(p.accent)
        .w(27.)
        .when(room.width <= 640., |el| el.min_h(34.))
        .when(room.width <= 640. && room.narrow, |el| el.w(29.))
        .on(TeamAction::TaskLink);
    row()
        .fixed()
        .gap(1.)
        .kids([open.radii([8., 0., 0., 8.]), more])
}
