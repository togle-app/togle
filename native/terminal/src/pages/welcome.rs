//! What a phone shows while it has no way to its computers: nobody signed in,
//! it is not paired, it waits for an answer, or it is offline.
use super::route::warning;
use crate::{
    theme::Palette,
    ui::Symbol,
    view::{El, Entry, Look, block, btn, col, entry, field, h2, icon, row, small, text},
};
use egui::{Align, Id, Vec2};
use taffy::prelude::AlignItems;

pub struct Welcome<'a, A> {
    pub mark: Symbol,
    pub title: String,
    pub words: String,
    pub problem: Option<String>,
    pub fields: Vec<Field<'a>>,
    /// The first one is what someone most likely wants.
    pub buttons: Vec<Choice<A>>,
    /// Ways to go on that need less room.
    pub links: Vec<Choice<A>>,
    pub note: Option<String>,
}

pub struct Choice<A> {
    pub words: String,
    pub ready: bool,
    pub action: A,
}

pub struct Field<'a> {
    pub id: Id,
    pub title: &'static str,
    /// What a screen reader calls it.
    pub name: &'static str,
    pub hint: &'static str,
    pub value: &'a mut String,
    pub secret: bool,
    /// The most characters that it takes.
    pub limit: usize,
    pub focused: bool,
}

impl<A> Choice<A> {
    pub fn new(words: impl Into<String>, action: A) -> Self {
        Self {
            words: words.into(),
            ready: true,
            action,
        }
    }

    pub fn ready(self, ready: bool) -> Self {
        Self { ready, ..self }
    }

    fn show<'a>(self, p: &'static Palette, look: Look) -> El<'a, A> {
        btn(p, look, self.words)
            .disabled(!self.ready)
            .on(self.action)
    }
}

/// Fills the `room` of the page. What does not fit scrolls.
pub fn welcome<'a, A: 'a>(p: &'static Palette, page: Welcome<'a, A>, room: Vec2) -> El<'a, A> {
    let size = if page.mark == Symbol::Offline {
        28.
    } else {
        34.
    };
    let form = !page.fields.is_empty();
    let looks = [Look::Primary].into_iter().chain([Look::Outline].repeat(2));
    let buttons = page.buttons.into_iter().zip(looks);
    let buttons = buttons.map(|(button, look)| button.show(p, look).when(form, El::wide));
    let links = page.links.into_iter().map(|link| link.show(p, Look::Text));
    let links: Vec<_> = links.collect();
    let mut middle = col()
        .center()
        .min_h(room.y)
        .pad(24.)
        .gap(14.)
        .text_align(Align::Center)
        .ink(p.body)
        .kids([
            icon(page.mark, size),
            h2(p, page.title),
            text(page.words).px(13.).line(1.6).ink(p.muted),
        ]);
    if let Some(problem) = page.problem {
        middle = middle.kid(warning(p, problem).m(0.).wide().alert());
    }
    middle = middle
        .kids(page.fields.into_iter().map(|field| line(p, field)))
        .kids(buttons);
    if !links.is_empty() {
        let links = row().wrap().center().gaps(2., 6.).kids(links);
        middle = middle.kid(links);
    }
    middle = middle.maybe(page.note.map(|note| small(p, note)));
    block().id("welcome").scroll().fill(p.paper).kid(middle)
}

fn line<'a, A>(p: &'static Palette, one: Field<'a>) -> El<'a, A> {
    let input = entry(
        p,
        Entry {
            id: one.id,
            name: one.name.into(),
            hint: one.hint.into(),
            text: one.value,
            size: 14.,
            ink: p.body,
            lines: false,
            secret: one.secret,
            limit: one.limit,
        },
    );
    col()
        .align(AlignItems::STRETCH)
        .wide()
        .text_align(Align::Min)
        .kids([
            text(one.title).font(13., 580).ink(p.ink).mb(7.),
            field(p, one.focused).kid(input),
        ])
}
