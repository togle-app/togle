//! What Geni reads for a meeting, and the question before one starts.
use super::Account;
use crate::{pages::route, theme::Palette, ui::Symbol, view::*};
use egui::{Color32, WidgetType};
use taffy::prelude::{AlignItems, JustifyContent};

/// What someone did in the list of sources.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourcesAction {
    Toggle(usize),
    Save,
    Close,
}

pub struct Sources {
    /// The calendar of the meeting.
    pub account: Account,
    pub title: String,
    pub text: String,
    pub groups: Vec<SourceGroup>,
    pub note: String,
    /// Why there is no list.
    pub problem: Option<String>,
    /// The words on the main button.
    pub save: String,
    pub ready: bool,
}

pub struct SourceGroup {
    pub title: String,
    pub sources: Vec<Source>,
}

pub struct Source {
    /// What [`SourcesAction::Toggle`] gets.
    pub at: usize,
    pub title: String,
    pub detail: String,
    /// What Geni would read. It shows while the source is chosen.
    pub text: String,
    pub chosen: bool,
    /// There is room for one more.
    pub enabled: bool,
}

/// `<Sources>`. `app` is the width of the whole window.
pub fn sources<'a>(p: &'static Palette, page: &'a Sources, app: f32) -> Dialog<'a, SourcesAction> {
    let groups = page.groups.iter().map(|group| {
        block()
            .kid(
                text(&group.title)
                    .font(12., 620)
                    .ink(p.muted)
                    .m((2., 0., 8.)),
            )
            .kids(group.sources.iter().map(|one| source(p, one)))
    });
    let body = match &page.problem {
        Some(why) => route::warning(p, why),
        None => route::rows(app)
            .kid(badge(p, page.account.color, &page.account.name))
            .kid(block().kids([h3(p, &page.title), para(&page.text)]))
            .kids(groups)
            .kid(route::note(p, Symbol::Shield, &page.note)),
    };
    Dialog {
        title: "Sources for this meeting".to_owned(),
        width: 478.,
        body,
        footer: vec![
            btn(p, Look::Plain, "Cancel").on(SourcesAction::Close),
            btn(p, Look::Primary, &page.save)
                .disabled(!page.ready)
                .on(SourcesAction::Save),
        ],
        close: SourcesAction::Close,
    }
}

/// `.source-option`.
fn source<'a>(p: &'static Palette, one: &'a Source) -> El<'a, SourcesAction> {
    let edge = if one.chosen {
        Color32::TRANSPARENT
    } else {
        p.hair
    };
    flex()
        .align(AlignItems::START)
        .justify(JustifyContent::FLEX_START)
        .gap(12.)
        .pad(11.)
        .border_t(1., edge)
        .when(one.chosen, |el| el.radius(10.).fill(p.tint))
        .kids([
            checkbox(p, one.chosen, 16., p.violet).m((3., 0.)),
            block()
                .grow()
                .kids([strong(p, &one.title), small(p, &one.detail)])
                .kid_if(one.chosen && !one.text.is_empty(), || {
                    para(&one.text).px(13.).mt(8.)
                }),
        ])
        .role(WidgetType::Checkbox)
        .label(&one.title)
        .selected(one.chosen)
        .disabled(!one.enabled)
        .on(SourcesAction::Toggle(one.at))
}

/// The question before a meeting starts to be recorded.
pub struct Consent {
    /// It starts notes, not live support.
    pub notes: bool,
    pub title: String,
    /// Who listens, such as "OpenAI · Work · Live support only". None for
    /// notes.
    pub account: Option<String>,
    /// Who gets what is said and written.
    pub text: String,
    /// What there is after the meeting, and who gets that.
    pub after: String,
    /// Such as "Input · Studio Microphone".
    pub input: String,
    /// More to choose, with what each of them means.
    pub choices: Vec<ConsentChoice>,
    /// What everyone has to know first.
    pub note: String,
    /// Why it can't start now.
    pub problem: Option<String>,
    pub start: String,
    pub ready: bool,
}

pub struct ConsentChoice {
    pub words: String,
    pub detail: String,
    /// What it hands over. It shows while the choice is on.
    pub text: String,
    pub on: bool,
}

/// What someone answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConsentAction {
    Choose(usize),
    Start,
    Close,
}

/// `Dialogs` with the name "notes".
pub fn consent<'a>(p: &'static Palette, page: &'a Consent) -> Dialog<'a, ConsentAction> {
    let choices = page.choices.iter().enumerate().map(|(at, one)| {
        let line = row().gap(9.).kids([
            strong(p, &one.words).px(13.5).grow(),
            toggle(p, one.on, &one.words).on(ConsentAction::Choose(at)),
        ]);
        let shows = one.on && !one.text.is_empty();
        block()
            .pad(16.)
            .radius(13.)
            .border(1., p.line)
            .fill(p.paper)
            .kids([line, small(p, &one.detail).line(1.45)])
            .kid_if(shows, || {
                block()
                    .id("handed over")
                    .max_h(130.)
                    .scroll()
                    .mt(10.)
                    .kid(para(&one.text).px(13.).ink(p.body))
            })
    });
    let who = page.account.as_ref().map(|words| {
        let words = [icon(Symbol::Mic, 16.), text(words).min_w(0.)];
        inline().m((0., 0., 12.)).kids(words)
    });
    Dialog {
        title: if page.notes {
            "Start meeting notes?"
        } else {
            "Start live support?"
        }
        .to_owned(),
        width: 478.,
        body: block()
            .maybe(page.problem.as_ref().map(|why| route::warning(p, why)))
            .kid(h3(p, &page.title))
            .maybe(who)
            .kid(para(&page.text).mb(12.))
            .kids(choices)
            .kids([para(&page.after).mb(12.), para(&page.input).mb(12.)])
            .kid(route::note(p, Symbol::Lock, &page.note)),
        footer: vec![
            btn(p, Look::Plain, "Cancel").on(ConsentAction::Close),
            btn(p, Look::Primary, &page.start)
                .disabled(!page.ready)
                .on(ConsentAction::Start),
        ],
        close: ConsentAction::Close,
    }
}

/// What stands before a meeting when no account can listen to it.
pub struct ConnectLive {
    pub title: String,
    pub text: String,
    pub note: String,
    /// The words on the button that leads to the accounts.
    pub connect: String,
}

/// What someone chose then.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConnectAction {
    Connect,
    Close,
}

pub fn connect_live<'a>(p: &'static Palette, page: &'a ConnectLive) -> Dialog<'a, ConnectAction> {
    Dialog {
        title: "Connect live AI".to_owned(),
        width: 478.,
        body: block()
            .kids([h3(p, &page.title), para(&page.text).mb(12.)])
            .kid(route::note(p, Symbol::Lock, &page.note)),
        footer: vec![
            btn(p, Look::Plain, "Cancel").on(ConnectAction::Close),
            btn_with(p, Look::Primary, Symbol::Plug, &page.connect).on(ConnectAction::Connect),
        ],
        close: ConnectAction::Close,
    }
}
