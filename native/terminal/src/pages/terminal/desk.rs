//! What stands around a terminal on a computer: its strip above the screen and
//! one line below it.
use super::Connection;
use crate::{
    theme::Palette,
    ui::{AgentMark, Symbol},
    view::*,
};
use egui::{Color32, WidgetType};
use taffy::prelude::{AlignItems, JustifyContent};

/// The height of the strip, with the lines above and below it.
pub const STRIP: f32 = 37.;
/// The height of the line below the screen.
pub const FOOT: f32 = 39.;
/// The room at the end of that line for the buttons that each terminal has.
pub const TOOLS: f32 = 64.;

/// The strip over one terminal.
pub struct Strip<'a> {
    pub name: &'a str,
    /// The agent in it. A shell has none.
    pub mark: Option<AgentMark>,
    /// Someone works in this one. The buttons are only there.
    pub active: bool,
    pub width: f32,
    /// Another shell can open beside it.
    pub splits: bool,
    /// Whether it has the place of all the others, where there are some.
    pub whole: Option<bool>,
    pub closes: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StripPress {
    Choose,
    Close,
    /// Another shell, where it has the most room.
    Add,
    Right,
    Down,
    /// Takes the place of the others, or gives it back.
    Whole,
    /// The search opens, or closes again.
    Find,
}

/// `.terminaltool`
pub fn strip<'a>(p: &'static Palette, strip: Strip<'_>) -> El<'a, StripPress> {
    let (active, splits, whole) = (strip.active, strip.splits, strip.whole);
    // Four terminals beside each other have no room for the usual size.
    let wide = if strip.width < 330. { 24. } else { 32. };
    let tool = |symbol, label: &str, press| {
        btn_icon(p, Look::Plain, symbol, 16., label)
            .pad(0.)
            .w(wide)
            .min_h(32.)
            .fixed()
            .on(press)
    };
    let tools = active.then(|| {
        row()
            .fixed()
            .gap(if wide < 32. { 0. } else { 4. })
            .kid_if(splits, || {
                tool(Symbol::Plus, "New shell tab", StripPress::Add)
            })
            .kid_if(splits, || {
                tool(Symbol::Split, "Split right", StripPress::Right)
            })
            .kid_if(splits, || {
                tool(Symbol::SplitDown, "Split down", StripPress::Down)
            })
            .maybe(whole.map(|on| match on {
                true => tool(Symbol::Shrink, "Restore panes", StripPress::Whole),
                false => tool(Symbol::Expand, "Maximize pane", StripPress::Whole),
            }))
            .kid(tool(Symbol::Search, "Find in terminal", StripPress::Find))
    });
    let tab = row()
        .align(AlignItems::STRETCH)
        .grow()
        .min_w(0.)
        .h(STRIP - 2.)
        .kid(tab(p, &strip));
    row()
        .id("desk-strip")
        .h(STRIP)
        .gap(4.)
        .pad((0., 10., 0., 0.))
        .fill(p.list)
        .border_t(1., p.line)
        .border_b(1., p.line)
        .kid(tab)
        .maybe(tools)
}

/// `.termtab`
fn tab<'a>(p: &'static Palette, strip: &Strip<'_>) -> El<'a, StripPress> {
    let ink = if strip.active { p.ink } else { p.muted };
    let part = || {
        press(p).radius(0.).ink(ink).hover(move |skin| {
            skin.fill(Color32::TRANSPARENT).ink(p.ink);
        })
    };
    let mark = match strip.mark {
        Some(mark) => tool_mark(p, mark, 14.),
        None => icon(Symbol::Terminal, 14.),
    };
    let choose = part()
        .pad((0., 9.))
        .gap(7.)
        .px(12.5)
        .nowrap()
        .min_w(0.)
        .kid(mark)
        .kid(text(strip.name).max_w(220.).ellipsis())
        .role(WidgetType::SelectableLabel)
        .selected(strip.active)
        .label(strip.name)
        .on(StripPress::Choose);
    let close = strip.closes.then(|| {
        part()
            .pad((0., 4.))
            .fixed()
            .kid(icon(Symbol::SmallX, 13.))
            .label(format!("Close {}", strip.name))
            .on(StripPress::Close)
    });
    row()
        .gap(0.)
        .min_w(0.)
        .align(AlignItems::STRETCH)
        .pad((0., 6.))
        .border_r(1., p.line)
        .when(strip.active, |el| {
            el.fill(p.raised).inset(0., 2., 0., p.violet)
        })
        .kid(choose)
        .maybe(close)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FootPress {
    Attach,
    Shortcuts,
}

/// The start of `.termfoot`: how the terminal is.
pub fn state<'a, A: 'a>(p: &'static Palette, connection: &Connection) -> El<'a, A> {
    let dot = block().square(7.).fixed().radius(3.5);
    row()
        .id("desk-state")
        .h(FOOT - 1.)
        .gap(9.)
        .px(11.5)
        .nowrap()
        .ink(p.muted)
        .kid(dot.fill(connection.color(p)))
        .kid(text(connection.words().to_owned()))
}

/// The end of it. `attach` says whether files can go in, and whether that
/// works at the moment.
pub fn tools<'a>(p: &'static Palette, attach: Option<bool>) -> El<'a, FootPress> {
    let tool = |symbol, label: &str, press| {
        btn_icon(p, Look::Plain, symbol, 16., label)
            .pad(0.)
            .w(26.)
            .min_h(26.)
            .on(press)
    };
    row()
        .id("desk-tools")
        .w(TOOLS)
        .h(FOOT - 1.)
        .gap(2.)
        .pad((0., 10., 0., 0.))
        .justify(JustifyContent::FLEX_END)
        .maybe(
            attach.map(|works| {
                tool(Symbol::Plus, "Attach files", FootPress::Attach).disabled(!works)
            }),
        )
        .kid(tool(
            Symbol::Keyboard,
            "Terminal shortcuts",
            FootPress::Shortcuts,
        ))
}
