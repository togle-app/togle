//! The fields and boxes that the dialogs for new work have in common.
use crate::{
    theme::{Palette, palette},
    ui::{AgentMark, MenuItem, Symbol, menu_divider, suggestion_menu, wide_menu},
    view::*,
};
use egui::{Context, Id, Key, Modifiers, Rect, Response};
use taffy::prelude::AlignItems;

/// What a list offers, and which of it is chosen.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Choices {
    pub options: Vec<String>,
    pub at: Option<usize>,
    /// What else someone can do from the list, below a line.
    pub more: Vec<String>,
}

/// What someone took from a list, by its place there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Took {
    One(usize),
    More(usize),
}

impl Choices {
    pub fn new(options: impl IntoIterator<Item = impl Into<String>>, at: Option<usize>) -> Self {
        Self {
            options: options.into_iter().map(Into::into).collect(),
            at,
            more: Vec::new(),
        }
    }

    /// The name of what is chosen.
    pub fn value(&self) -> &str {
        let chosen = self.at.and_then(|at| self.options.get(at));
        chosen.map_or("", String::as_str)
    }

    /// The list of a select, which a press on it opens. Call it in every frame
    /// with [`Seen::answer`].
    pub fn pick(&self, answer: Option<&Response>) -> Option<Took> {
        if self.more.is_empty() {
            return pick(answer, &self.options, self.at).map(Took::One);
        }
        let answer = answer?;
        let wide = (answer.rect.width() - 14.).max(170.);
        let popup = egui::Popup::menu(answer).gap(4.);
        wide_menu(popup, answer, wide, |ui| {
            let mut taken = None;
            for (index, option) in self.options.iter().enumerate() {
                let item = MenuItem::new(option).checked(self.at == Some(index));
                if item.show(ui, true) {
                    taken = Some(Took::One(index));
                }
            }
            if !self.options.is_empty() {
                menu_divider(ui);
            }
            for (index, words) in self.more.iter().enumerate() {
                if MenuItem::new(words).show(ui, true) {
                    taken = Some(Took::More(index));
                }
            }
            taken
        })?
    }

    /// The options below a field that also takes any words, as a `datalist`
    /// has them. A press on the field opens it. `place` is the box around the
    /// field, and `fits` says which options go with what is written.
    pub fn suggest(
        &self,
        ctx: &Context,
        field: Id,
        place: Option<Rect>,
        fits: impl Fn(&str) -> bool,
    ) -> Option<Took> {
        let mut answer = ctx.read_response(field)?;
        answer.rect = place?;
        let options = self.options.iter().enumerate();
        let options: Vec<_> = options.filter(|(_, option)| fits(option)).collect();
        if options.is_empty() && self.more.is_empty() {
            return None;
        }
        let popup = egui::Popup::menu(&answer).gap(4.);
        let wide = answer.rect.width() - 14.;
        suggestion_menu(popup, &answer, wide, |ui| {
            let mut taken = None;
            for (index, option) in &options {
                let item = MenuItem::new(option).checked(self.at == Some(*index));
                if item.show(ui, true) {
                    taken = Some(Took::One(*index));
                }
            }
            if !options.is_empty() && !self.more.is_empty() {
                menu_divider(ui);
            }
            for (index, words) in self.more.iter().enumerate() {
                if MenuItem::new(words).show(ui, true) {
                    taken = Some(Took::More(index));
                }
            }
            taken
        })?
    }
}

/// The folder that work starts in.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub symbol: Symbol,
    pub computer: String,
    /// Empty when nothing says which one it uses.
    pub account: String,
    pub folder: String,
    pub path: String,
}

/// The size of the fields in a window, and which of them has the cursor.
#[derive(Clone, Copy)]
pub struct Fields {
    pub p: &'static Palette,
    /// A phone, or a window as narrow as one.
    pub narrow: bool,
    focus: Option<Id>,
}

impl Fields {
    pub fn new(ctx: &Context) -> Self {
        Self {
            p: palette(&ctx.style().visuals),
            narrow: narrow(ctx),
            focus: ctx.memory(|memory| memory.focused()),
        }
    }

    /// Whether this field has the cursor.
    pub fn has(self, field: Id) -> bool {
        self.focus == Some(field)
    }

    /// Someone pressed Enter in this field. Ask before the dialog is shown.
    pub fn entered(self, ctx: &Context, field: Id) -> bool {
        self.focus == Some(field)
            && ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter))
    }

    fn size(self) -> f32 {
        if self.narrow { 13. } else { 14. }
    }

    /// `.rows`
    pub fn rows<'a, A>(self) -> El<'a, A> {
        col()
            .align(AlignItems::STRETCH)
            .gap(if self.narrow { 13. } else { 17. })
    }

    /// An `input` with its box, in a `<Field>`.
    pub fn input<'a, A>(self, id: Id, name: &str, value: &'a mut String, hint: &str) -> El<'a, A> {
        let p = self.p;
        field(p, self.focus == Some(id))
            .when(self.narrow, |el| el.pad((10., 7.)))
            .kid(input_in(p, p.body, id, name, value, hint, self.size()))
    }

    /// An `input` with its box anywhere else.
    pub fn loose<'a, A>(self, id: Id, name: &str, value: &'a mut String, hint: &str) -> El<'a, A> {
        let p = self.p;
        field(p, self.focus == Some(id)).kid(input_in(p, p.body, id, name, value, hint, 14.))
    }

    /// `<Field>` with an `input`.
    pub fn line<'a, A>(self, id: Id, title: &str, value: &'a mut String, hint: &str) -> El<'a, A> {
        titled(self.p, title, self.input(id, title, value, hint), None)
    }

    /// `<Field>` with a `textarea`.
    pub fn lines<'a, A>(self, id: Id, title: &str, value: &'a mut String, hint: &str) -> El<'a, A> {
        titled(self.p, title, self.area(id, title, value, hint), None)
    }

    /// A `textarea` with its box.
    pub fn area<'a, A>(self, id: Id, title: &str, value: &'a mut String, hint: &str) -> El<'a, A> {
        let p = self.p;
        let message = Message {
            id,
            name: title,
            hint,
            size: 14.,
            line: 1.48,
            pad: 0.,
            tallest: 168.,
        };
        field(p, self.focus == Some(id))
            .align(AlignItems::START)
            .min_h(66.)
            .kid(message_in(p, p.body, message, value))
    }

    /// A `select` whose list [`Choices::pick`] opens at this key.
    pub fn choose<'a, A>(self, key: &'static str, name: &str, of: &Choices) -> El<'a, A> {
        select(self.p, name, of.value(), self.size())
            .when(self.narrow, |el| el.pad((10., 23., 10., 11.)))
            .id(key)
    }

    /// `<Field>` with a `select`.
    pub fn list<'a, A>(self, key: &'static str, title: &str, of: &Choices) -> El<'a, A> {
        titled(self.p, title, self.choose(key, title, of), None)
    }

    /// `<ProfileChoice>`: the agents with the mark of the chosen one. When the
    /// chosen one is gone, nobody picks another in its place.
    pub fn agent<'a, A>(
        self,
        key: &'static str,
        title: &str,
        of: &Choices,
        mark: Option<AgentMark>,
    ) -> El<'a, A> {
        let (side, top) = if self.narrow { (23., 11.) } else { (28., 11.5) };
        let gone = Choices::new(["Choose an available profile"], Some(0));
        let shown = if of.at.is_none() { &gone } else { of };
        // An earlier computer does not say which agent a profile is.
        let marked = mark.is_some() || of.at.is_none();
        let list = self
            .choose(key, title, shown)
            .weight(580)
            .when(marked, |el| el.pad((10., side, 10., 42.)));
        let mark =
            mark.map(|mark| tool_mark(self.p, mark, 18.).at(Some(top), None, None, Some(11.)));
        titled(self.p, title, block().kid(list).maybe(mark), None)
    }

    /// `Location`: where work starts when nobody has to choose.
    pub fn place<'a, A>(self, place: &Place) -> El<'a, A> {
        row()
            .gap(6.)
            .font(12.5, 480)
            .ink(self.p.muted)
            .nowrap()
            .kids([icon(place.symbol, 17.), text(&place.computer)])
            .when(!place.account.is_empty(), |el| {
                el.kids([text("·"), text(&place.account)])
            })
            .kids([
                icon(Symbol::Folder, 15.).ml(7.),
                text(&place.folder).ellipsis().tip(&place.path),
            ])
    }

    /// `.reviewbox`
    pub fn review<'a, A>(self) -> El<'a, A> {
        let p = self.p;
        block()
            .fill(p.tint)
            .border(1., p.accent_line)
            .radius(13.)
            .pad(16.)
    }

    /// `small` in a review.
    pub fn quiet<'a, A>(self, words: impl Into<String>) -> El<'a, A> {
        small(self.p, words).ink(self.p.accent).weight(530).mb(4.)
    }
}

/// The two buttons at the end of a dialog.
pub fn answers<'a, A: Clone>(
    p: &'static Palette,
    close: &A,
    words: &str,
    ready: bool,
    yes: A,
) -> Vec<El<'a, A>> {
    vec![
        btn(p, Look::Plain, "Cancel").on(close.clone()),
        btn(p, Look::Primary, words).disabled(!ready).on(yes),
    ]
}
