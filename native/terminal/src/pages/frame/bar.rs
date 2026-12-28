//! The title bar. It takes the place of the one that the system draws.
use super::{FrameAction, mark};
use crate::{
    theme::Palette,
    ui::{GeniMark, Symbol},
    view::*,
};
use egui::{Color32, Vec2};
use taffy::prelude::{AlignItems, AlignSelf, JustifyContent};

/// What the title bar shows.
pub struct Bar {
    /// The name beside the mark. A build for development has one of its own.
    pub name: String,
    /// Jump to and Geni. Without a host there is nothing to ask.
    pub tools: bool,
    /// Geni is open.
    pub geni: bool,
    pub mark: GeniMark,
    /// How much of what Geni said nobody has read.
    pub news: usize,
    /// A meeting that is in progress.
    pub call: Option<Call>,
    pub microphone: Option<Microphone>,
    /// The buttons of the window, where the system draws none.
    pub controls: Option<Controls>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Call {
    Running,
    Paused,
}

/// What a meeting does with the microphone now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Microphone {
    On {
        /// This window can switch it off.
        stops: bool,
    },
    Paused {
        stops: bool,
    },
    /// The host does not say what it does.
    Unknown,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Controls {
    /// The window fills the screen.
    pub full: bool,
    /// Closing it leaves Togle in the tray.
    pub to_tray: bool,
}

/// How tall the title bar is in a window of this height.
pub fn bar_height(window: f32) -> f32 {
    if window <= 660. { 40. } else { 46. }
}

/// `size` is the one of the whole window.
pub fn bar<'a>(p: &'static Palette, bar: &Bar, size: Vec2) -> El<'a, FrameAction> {
    bar_with_voice(p, bar, size, None)
}

/// In-window dictation gets its own space alongside the other tools.
pub fn bar_with_voice<'a>(
    p: &'static Palette,
    bar: &Bar,
    size: Vec2,
    voice: Option<El<'a, FrameAction>>,
) -> El<'a, FrameAction> {
    let width = size.x;
    flex()
        .align(AlignItems::CENTER)
        .h(bar_height(size.y))
        .wide()
        .fill(p.rail)
        .border_b(1., p.line)
        .kid(brand(p, &bar.name, width))
        .kid_if(
            bar.tools || bar.microphone.is_some() || voice.is_some(),
            || {
                row()
                    .id("tools")
                    .gap(8.)
                    .fixed()
                    .maybe(voice)
                    .maybe(bar.microphone.map(|state| microphone(p, state, width)))
                    .maybe(bar.tools.then(|| search(p, width)))
                    .maybe(bar.tools.then(|| geni(p, bar, width)))
            },
        )
        .maybe(bar.controls.map(|state| controls(p, state, width, false)))
        .when(bar.controls.is_none(), |el| el.pad((0., 12., 0., 0.)))
}

/// The buttons of the window once more, for a place over a dialog. They show
/// only under the pointer, because the ones below are still in sight.
pub fn controls_above<'a>(p: &'static Palette, state: Controls, size: Vec2) -> El<'a, FrameAction> {
    flex()
        .justify(JustifyContent::FLEX_END)
        .kid(controls(p, state, size.x, true))
}

fn brand<'a>(p: &'static Palette, name: &str, width: f32) -> El<'a, FrameAction> {
    let left = if width <= 560. { 12. } else { 17. };
    row()
        .id("brand")
        .pad((0., 10., 0., left))
        .min_w(0.)
        .css(|css| css.margin.right = taffy::prelude::auto())
        .kid(draw(19., 19., |painter, rect, _| {
            mark::paint(painter, rect)
        }))
        .kid_if(width > 310., || {
            text(name)
                .face(Face::Head)
                .font(15., 690)
                .line(1.)
                .spacing(-0.3)
                .ink(p.ink)
                .ellipsis()
        })
}

fn search<'a>(p: &'static Palette, width: f32) -> El<'a, FrameAction> {
    let keys = format!("{} K", command_key());
    let el = press(p)
        .h(32.)
        .fixed()
        .gap(8.)
        .pad((0., 9.))
        .radius(8.)
        .border(1., p.line)
        .fill(p.field)
        .font(12., 480)
        .ink(p.muted)
        .nowrap()
        .hover(|skin| {
            skin.fill(p.raised).edge(p.border).ink(p.ink);
        })
        .label("Search and commands")
        .tip(format!("Jump to… · {keys}"))
        .on(FrameAction::Jump)
        .kid(icon(Symbol::Search, 15.));
    if width <= 440. {
        return el.pad(0.).w(32.);
    }
    el.kid(text("Jump to…")).kid_if(width > 560., || {
        text(keys)
            .font(10.5, 500)
            .line(1.2)
            .tabular()
            .ink(p.muted)
            .ml(15.)
    })
}

/// The key that commands start with on this system.
pub(super) fn command_key() -> &'static str {
    if cfg!(target_os = "macos") {
        "⌘"
    } else {
        "Ctrl"
    }
}

fn geni<'a>(p: &'static Palette, bar: &Bar, width: f32) -> El<'a, FrameAction> {
    let state = bar.mark;
    let tip = match (bar.call, bar.news) {
        (Some(_), _) => "Meeting in progress · Alt+G".to_owned(),
        (None, 0) => "Ask Geni · Alt+G".to_owned(),
        (None, news) => format!("Ask Geni, {news} to review · Alt+G"),
    };
    let label = match bar.news {
        0 => "Ask Geni".to_owned(),
        news => format!("Ask Geni, {news} to review"),
    };
    let small = width <= 440.;
    let el = press(p)
        .h(32.)
        .fixed()
        .gap(5.)
        .pad((0., 10., 0., 6.))
        .radius(9.)
        .ink(p.accent)
        .border(1., p.accent_line)
        .fill(p.tint)
        .font(12.5, 610)
        .nowrap()
        .hover(|skin| {
            skin.fill(p.tint2).ink(p.ink);
        })
        .when(bar.geni, |el| el.fill(p.tint2).ink(p.ink))
        .when(small, |el| el.pad(0.).w(32.))
        .label(label)
        .selected(bar.geni)
        .tip(tip)
        .on(FrameAction::Geni)
        .kid(orb_of(state, 21.))
        .kid_if(!small, || text("Ask Geni"))
        .kid_if(!small && bar.news > 0, || news(p, bar.news));
    match bar.call {
        Some(call) => el.kid(
            dot(if call == Call::Running { p.ok } else { p.faint })
                .at(Some(-2.), Some(-2.), None, None)
                .shadow(0., 0., 0., 2., p.list),
        ),
        // A small button has no room for the number.
        None if small && bar.news > 0 => el.kid(
            dot(p.warn)
                .at(Some(-2.), Some(-2.), None, None)
                .shadow(0., 0., 0., 2., p.list),
        ),
        None => el,
    }
}

/// Geni's mark as it is now, in a box of this size.
fn orb_of<'a>(mark: GeniMark, size: f32) -> El<'a, FrameAction> {
    widget(move |ui| mark.paint(ui, ui.max_rect().center(), size * 21. / 32.))
        .square(size)
        .fixed()
}

/// How many there are, in the color of what waits for someone.
pub(super) fn news<'a>(p: &'static Palette, many: usize) -> El<'a, FrameAction> {
    let words = if many > 99 {
        "99+".to_owned()
    } else {
        many.to_string()
    };
    flex()
        .center()
        .min_w(19.)
        .h(19.)
        .pad((0., 5.))
        .radius(10.)
        .fill(p.warn_bg)
        .ink(p.warn)
        .font(11., 630)
        .line(1.)
        .fixed()
        .kid(text(words))
}

fn microphone<'a>(p: &'static Palette, state: Microphone, width: f32) -> El<'a, FrameAction> {
    let (words, stops) = match state {
        Microphone::On { stops } => ("Mic on", stops),
        Microphone::Paused { stops } => ("Mic paused", stops),
        Microphone::Unknown => ("Mic status unavailable", false),
    };
    let ink = match state {
        Microphone::Paused { .. } => p.muted,
        _ => p.bad,
    };
    let wide = width > 560.;
    row()
        .id("microphone")
        .gap(7.)
        .font(12., 530)
        .ink(ink)
        .nowrap()
        .fixed()
        .label(words)
        .kid(dot(ink))
        .kid_if(wide, || text(words))
        .kid_if(state != Microphone::Unknown, || {
            btn_with(
                p,
                Look::Stop,
                Symbol::Mic,
                if wide { "Stop mic" } else { "" },
            )
            .px(12.)
            .min_h(28.)
            .pad((3., 10.))
            .when(!wide, |el| el.gap(0.))
            .label("Stop mic")
            .tip("Stop the microphone")
            .disabled(!stops)
            .on(FrameAction::StopMicrophone)
        })
}

fn controls<'a>(
    p: &'static Palette,
    state: Controls,
    width: f32,
    above: bool,
) -> El<'a, FrameAction> {
    let (left, wide) = match width {
        ..=310. => (8., 32.),
        ..=560. => (8., 38.),
        _ => (12., 46.),
    };
    let button = |symbol, label: &str, tip: &str, action| {
        press(p)
            .w(wide)
            .radius(0.)
            .ink(if above { Color32::TRANSPARENT } else { p.muted })
            .hover(|skin| {
                skin.fill(p.strong).ink(p.ink);
            })
            .label(label)
            .tip(tip)
            .on(action)
            .kid(icon(symbol, 12.))
    };
    let size = if state.full {
        (Symbol::WindowRestore, "Restore down")
    } else {
        (Symbol::WindowMaximize, "Maximize")
    };
    let close = if state.to_tray {
        ("Close to tray", "Close to tray · Togle keeps running")
    } else {
        ("Close", "Close")
    };
    flex()
        .id("controls")
        .fixed()
        .align(AlignItems::STRETCH)
        .align_self(AlignSelf::STRETCH)
        .ml(left)
        .kids([
            button(
                Symbol::WindowMinimize,
                "Minimize",
                "Minimize",
                FrameAction::Minimize,
            ),
            button(size.0, size.1, size.1, FrameAction::Size),
            button(Symbol::WindowClose, close.0, close.1, FrameAction::Close).hover(|skin| {
                skin.fill(Color32::from_rgb(0xc4, 0x2b, 0x1c))
                    .ink(Color32::WHITE);
            }),
        ])
}
