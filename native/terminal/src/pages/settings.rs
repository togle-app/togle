//! All settings, with one search over them. The caller lists in plain data
//! what a page holds. The window, the phone and the pictures show that in the
//! same way.
use crate::{theme::Palette, ui::Symbol, view::*};
use egui::{Context, Id, Key, Ui, vec2};
use std::{collections::HashSet, hash::Hash};
use taffy::prelude::{AlignItems, JustifyContent};

pub mod account_agent;
pub mod account_usage;
pub mod accounts;
pub mod chat_model;
mod draw;
pub mod naming;
mod part;
pub mod rights;
pub mod skills;
mod suggestions;
pub mod terminal_text;
mod usage;
pub mod voice;
pub use part::{
    AppLook, Appearance, Block, Button, Choice, End, Field, Line, Mark, More, Page, Part, Pick,
    Row, Screen, Seg, Tile, Tool, Word, field_id, forget,
};
use part::{Menu, Typed};
pub use usage::{Limit, Usage};

/// The pages, in the order of their menu.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Section {
    #[default]
    General,
    Account,
    Tools,
    Devices,
    Geni,
    Profiles,
    Terminal,
    Usage,
    Voice,
    Keys,
    Updates,
}

impl Section {
    pub const ALL: [Self; 11] = [
        Self::General,
        Self::Account,
        Self::Tools,
        Self::Devices,
        Self::Geni,
        Self::Profiles,
        Self::Terminal,
        Self::Usage,
        Self::Voice,
        Self::Keys,
        Self::Updates,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Account => "Account & plan",
            Self::Tools => "Connected tools",
            Self::Devices => "Devices & access",
            Self::Geni => "Ask Geni",
            Self::Profiles => "Agent profiles",
            Self::Terminal => "Tasks & terminal",
            Self::Usage => "Usage & reserve",
            Self::Voice => "Voice & meetings",
            Self::Keys => "Keyboard shortcuts",
            Self::Updates => "Updates",
        }
    }

    const fn symbol(self) -> Symbol {
        match self {
            Self::General => Symbol::Sliders,
            Self::Account => Symbol::Shield,
            Self::Tools => Symbol::Plug,
            Self::Devices => Symbol::Both,
            Self::Geni => Symbol::GeniSpark,
            Self::Profiles => Symbol::Bot,
            Self::Terminal => Symbol::Terminal,
            Self::Usage => Symbol::Usage,
            Self::Voice => Symbol::Mic,
            Self::Keys => Symbol::Keyboard,
            Self::Updates => Symbol::Retry,
        }
    }

    /// What else someone may type to find it.
    const fn terms(self) -> &'static str {
        match self {
            Self::General => {
                "appearance theme light dark system privacy screenshot capture screen sharing notifications alerts previews windows"
            }
            Self::Account => {
                "togle sign in out openai chatgpt live meeting ai connection plan model api key provider studio pricing waitlist pro free subscription sync backup history email"
            }
            Self::Tools => {
                "work personal mcp inbox email mail slack jira github calendars outlook google agent connections"
            }
            Self::Devices => {
                "phone computer server permissions chat history terminal input control yolo pairing recovery remote access project folders notifications rename device link computer share inbox conversations calendar briefs requests automatic tasks to-do checks schedule jobs background setup usage"
            }
            Self::Geni => {
                "assistant name cli profile normal chat workspace suggestions skills shortcuts worker access memory preferences computer model"
            }
            Self::Profiles => {
                "claude code codex hermes grok agy antigravity custom command sign in account default launch install update remove"
            }
            Self::Terminal => {
                "font text size shell powershell zsh task subject grouping agent start tabs palette colors previous sessions work together tools mcp messages messaging progress sharing"
            }
            Self::Usage => "tokens agent limits account budget",
            Self::Voice => {
                "dictation microphone speech language names terms spelling heard as snippets text insertion recent history local models parakeet whisper call detection remembered voices transcription"
            }
            Self::Keys => "keys hotkeys shortcuts dictate show togle quick task commands",
            Self::Updates => "version software update install download automatic release",
        }
    }

    /// The pages that hold every word of this.
    pub fn find(query: &str) -> Vec<Self> {
        let query = query.trim().to_lowercase();
        let holds = |section: &Self| {
            let name = section.name().to_lowercase();
            let mut words = query.split_whitespace();
            words.all(|word| name.contains(word) || section.terms().contains(word))
        };
        Self::ALL.into_iter().filter(holds).collect()
    }
}

/// Where someone is in the settings. It outlives the dialog, so the page and
/// the search are there again when it opens the next time.
#[derive(Debug, Default)]
pub struct Place {
    section: Section,
    /// The list of all pages shows, where a page has no room beside it.
    listed: bool,
    query: String,
    /// The details that someone opened, or closed when they start open.
    turned: HashSet<String>,
}

impl Place {
    /// `listed` starts with the list of all pages in a narrow window.
    pub fn new(section: Section, listed: bool) -> Self {
        Self {
            section,
            listed,
            ..Self::default()
        }
    }

    pub fn open(&mut self, section: Section) {
        if self.section != section {
            self.turned.clear();
        }
        self.section = section;
        self.listed = false;
        self.query.clear();
    }

    /// Shows the list of all pages in a narrow window.
    pub fn list(&mut self) {
        self.listed = true;
    }

    /// The page in view. In a narrow window there may only be the list.
    pub fn section(&self, narrow: bool) -> Option<Section> {
        (!narrow || !self.listed).then_some(self.section)
    }

    /// Opens details, or closes the ones that start open.
    pub fn turn(&mut self, details: impl Into<String>) {
        let details = details.into();
        if !self.turned.remove(&details) {
            self.turned.insert(details);
        }
    }

    /// Opens details that start closed.
    pub fn unfold(&mut self, details: impl Into<String>) {
        self.turned.insert(details.into());
    }

    pub fn search(&mut self, words: impl Into<String>) {
        self.query = words.into();
    }
}

/// What someone did in the settings.
#[derive(Clone, Debug, PartialEq)]
pub enum Act<K> {
    Close,
    /// Opens another page.
    Open(Section),
    /// Goes back to the list of all pages.
    List,
    /// Opens or closes details.
    Turn(String),
    /// Used a control of the page.
    Press(K),
}

/// How the settings show.
#[derive(Clone, Copy, Debug, Default)]
pub struct Frame<'a> {
    /// There is no room for the list beside a page.
    pub narrow: bool,
    /// The page about voice has a shorter name on the phone.
    pub phone: bool,
    /// Below the menu, and beside the title in a narrow window.
    pub foot: Option<(&'a str, &'a str)>,
}

/// Shows the settings over everything else. The menu and the search work by
/// themselves. Returns what someone did with the controls of the page, and
/// [`Act::Close`] when the settings should close.
pub fn show<K: Clone>(
    ctx: &Context,
    place: &mut Place,
    frame: Frame<'_>,
    page: Page<'_, K>,
) -> Vec<Act<K>> {
    let p = crate::theme::palette(&ctx.style().visuals);
    let search = Id::new("search-settings");
    let entered = |id: Id| {
        ctx.memory(|memory| memory.has_focus(id))
            && ctx.input(|input| input.key_pressed(Key::Enter))
    };
    let first = entered(search).then(|| Section::find(&place.query));
    let mut draw = draw::Drawing::new(ctx, p, frame.narrow, place.turned.clone());
    let content = place.section(frame.narrow).map(|section| {
        content(
            p,
            section,
            frame,
            draw.page(page, section == Section::Usage),
        )
    });
    let (menus, fields, turned) = (draw.menus, draw.fields, draw.turned);
    place.turned = turned;
    let focused = ctx.memory(|memory| memory.has_focus(search));
    let (section, listed) = (place.section, place.listed && frame.narrow);
    let list = (!frame.narrow || listed).then(|| {
        let chosen = (!listed).then_some(section);
        menu(p, &mut place.query, (search, focused), chosen, frame)
    });
    let sent: Vec<K> = fields.iter().filter_map(|field| field.sent(ctx)).collect();
    let body = flex()
        .grow()
        .align(AlignItems::STRETCH)
        .maybe(list)
        .maybe(content);
    let sheet = Sheet {
        title: "Settings".to_owned(),
        size: vec2(864., 690.),
        body,
        close: Act::Close,
    };
    let seen = crate::view::sheet(ctx, Id::new("settings"), frame.narrow, sheet);
    if let Some(section) = first.and_then(|found| found.first().copied()) {
        place.open(section);
    }
    outcome(ctx, place, &seen, sent, menus, fields)
}

/// Shows some parts of a page where the next widget would stand, as wide as
/// the room, on a page outside the settings. Returns what someone did with
/// their controls. Details stay as they start here. `key` tells these parts from
/// others on the page, so a control keeps the focus when something above them
/// comes or goes.
pub fn show_parts<K: Clone>(ui: &mut Ui, key: impl Hash, parts: Page<'_, K>) -> Vec<K> {
    let ctx = ui.ctx().clone();
    let p = crate::theme::palette(ui.visuals());
    let narrow = ui.available_width() < 480.;
    let mut draw = draw::Drawing::new(&ctx, p, narrow, HashSet::new());
    let page = draw.page(parts, false).id(("parts", Id::new(key)));
    let (menus, fields) = (draw.menus, draw.fields);
    let sent = fields.iter().filter_map(|field| field.sent(&ctx)).collect();
    let seen = crate::view::show_flow(ui, page);
    let acts = outcome(&ctx, &mut Place::default(), &seen, sent, menus, fields);
    let pressed = acts.into_iter().filter_map(|act| match act {
        Act::Press(press) => Some(press),
        _ => None,
    });
    pressed.collect()
}

/// Does what the menu, the lists and the fields of a page do by themselves,
/// and returns the rest. `sent` is what the Enter key meant.
fn outcome<K: Clone>(
    ctx: &Context,
    place: &mut Place,
    seen: &Seen<Act<K>>,
    sent: Vec<K>,
    menus: Vec<Menu<K>>,
    fields: Vec<Typed<K>>,
) -> Vec<Act<K>> {
    let mut acts = Vec::new();
    for act in &seen.actions {
        match act {
            Act::Open(section) => place.open(*section),
            Act::List => place.list(),
            Act::Turn(details) => place.turn(details.clone()),
            Act::Close | Act::Press(_) => acts.push(act.clone()),
        }
    }
    acts.extend(sent.into_iter().map(Act::Press));
    for menu in menus {
        if let Some(opener) = seen.answer(menu.key())
            && let Some(taken) = menu.show(opener)
        {
            acts.push(Act::Press(taken));
        }
    }
    for field in fields {
        let beside = seen.answer(field.id);
        if beside.is_some_and(egui::Response::clicked) {
            ctx.memory_mut(|memory| memory.request_focus(field.id));
        }
        if let Some(list) = &field.suggestions
            && let Some(input) = beside
        {
            let arrow = seen.answer(field.id.with("arrow"));
            acts.extend(list.show(field.id, input, arrow).map(Act::Press));
        }
        acts.extend(field.left(ctx).map(Act::Press));
    }
    acts
}

/// `.prefs-menu`: the search and the list of all pages.
fn menu<'a, K: 'a>(
    p: &'static Palette,
    query: &'a mut String,
    (search, focused): (Id, bool),
    chosen: Option<Section>,
    frame: Frame<'_>,
) -> El<'a, Act<K>> {
    let narrow = frame.narrow;
    let found = Section::find(query);
    let searching = !query.trim().is_empty();
    let field = row()
        .gap(8.)
        .h(35.)
        .fixed()
        .m((0., 3.))
        .pad((2., 10.))
        .border(1., if focused { p.accent } else { p.border })
        .radius(9.)
        .fill(p.field)
        .ink(p.muted)
        .kids([
            icon(Symbol::Search, 15.),
            entry(
                p,
                Entry {
                    id: search,
                    name: "Search settings".to_owned(),
                    hint: "Search settings".to_owned(),
                    text: query,
                    size: 13.,
                    ink: p.ink,
                    lines: false,
                    secret: false,
                    limit: usize::MAX,
                },
            ),
        ]);
    let link = |(place, section): (usize, Section)| {
        let on = chosen == Some(section);
        let divided = !searching && matches!(section, Section::Devices | Section::Voice);
        let name = match section {
            Section::Voice if frame.phone => "Voice",
            section => section.name(),
        };
        let above = match place {
            0 => 2.,
            _ if divided => 14.,
            _ => 0.,
        };
        press(p)
            .justify(JustifyContent::FLEX_START)
            .gap(10.)
            .min_h(if narrow { 42. } else { 36. })
            .no_shrink()
            .m((above, 0., 2., 0.))
            .pad((7., 10.))
            .radius(8.)
            .font(if narrow { 14. } else { 13. }, 520)
            .ink(p.muted)
            .hover(|skin| {
                skin.ink(p.ink).fill(p.raised);
            })
            .when(on, |el| {
                el.ink(p.accent).fill(p.tint).hover(|skin| {
                    skin.ink(p.accent).fill(p.tint);
                })
            })
            .kid_if(divided, || {
                block()
                    .at(Some(-9.), Some(4.), None, Some(4.))
                    .h(1.)
                    .fill(p.line)
            })
            .kid(match section {
                Section::Geni => orb(18.),
                section => icon(section.symbol(), 16.),
            })
            .kid(text(name).grow())
            .kid_if(narrow, || icon(Symbol::Right, 14.))
            .label(name)
            .selected(on)
            .on(Act::Open(section))
    };
    let edge = if narrow { 13. } else { 17. };
    col()
        .align(AlignItems::STRETCH)
        .gap(12.)
        .pad(if narrow { (12., 12.) } else { (16., 12.) })
        .fill(p.rail)
        .radii([0., 0., if narrow { edge } else { 0. }, edge])
        .when(!narrow, |el| el.w(224.).fixed().border_r(1., p.line))
        .when(narrow, |el| el.grow())
        .kid(field)
        .kid(
            col()
                .id("settings-menu")
                .align(AlignItems::STRETCH)
                .grow()
                .pad((1., 3.))
                .scroll()
                .kids(found.iter().copied().enumerate().map(link))
                .kid_if(found.is_empty(), || {
                    text("No matching settings")
                        .px(11.)
                        .line(1.6)
                        .pad((2., 6.))
                        .ink(p.muted)
                }),
        )
        .maybe(
            frame
                .foot
                .map(|(words, _)| small(p, words).px(11.).pad((2., 6.)).fixed()),
        )
}

/// `.prefs-content`: the title of a page over what scrolls below it.
fn content<'a, K: 'a>(
    p: &'static Palette,
    section: Section,
    frame: Frame<'_>,
    page: El<'a, Act<K>>,
) -> El<'a, Act<K>> {
    let narrow = frame.narrow;
    let title = match section {
        Section::Voice if frame.phone => "Voice",
        section => section.name(),
    };
    let head = row()
        .fixed()
        .when(narrow, |el| el.gap(6.).pad((8., 12.)))
        .when(!narrow, |el| el.pad((22., 28., 15.)))
        .kid_if(narrow, || {
            btn_icon(p, Look::Plain, Symbol::Back, 16., "All settings").on(Act::List)
        })
        .kid(h2(p, title).when(narrow, |el| el.px(18.)).grow())
        .maybe(
            frame
                .foot
                .filter(|_| narrow)
                .map(|(_, words)| small(p, words)),
        );
    let edge = if narrow { 13. } else { 17. };
    col()
        .align(AlignItems::STRETCH)
        .grow()
        .fill(p.paper)
        .radii([0., 0., edge, if narrow { edge } else { 0. }])
        .kid(head)
        .kid(
            block()
                .id(("settings-page", section))
                .grow()
                .scroll()
                .when(!narrow, |el| el.steady().pad((2., 28., 28.)))
                .when(narrow, |el| el.pad((3., 13., 19.)))
                .kid(page),
        )
}

#[cfg(test)]
mod tests;
