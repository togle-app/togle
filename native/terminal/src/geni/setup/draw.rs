//! What the private pages consist of: the parts of the settings, one below
//! the other. Each one says at once what someone did with it.
use eframe::egui::Ui;
use std::hash::Hash;
use togle_native_terminal::{
    pages::settings::{Block, Button, Choice, Line, Page, Part, show_parts},
    ui::{Symbol, next_key, page::reveal},
    view::{self, El, Look, State, h2, icon, row, state_mark, text},
};

/// `key` tells these parts from the others, so a control keeps the focus when
/// something above it comes or goes.
fn show<K: Clone>(ui: &mut Ui, key: impl Hash, page: Page<'_, K>) -> Option<K> {
    show_parts(ui, key, page).into_iter().next()
}

/// Shows something without a control.
fn say(ui: &mut Ui, part: Part<'_, ()>) {
    let key = next_key(ui);
    show(ui, key, vec![part]);
}

/// The name of the page.
pub(super) fn heading(ui: &mut Ui, words: &str) {
    let title = h2(view::colors(ui), words);
    say(ui, Part::Own(title));
}

/// The name of a part of the page.
pub(super) fn section(ui: &mut Ui, words: &str) {
    say(ui, Part::Title(words.to_owned(), String::new()));
}

pub(super) fn strong(ui: &mut Ui, words: impl Into<String>) {
    say(ui, Part::Line(Line::Strong(words.into())));
}

pub(super) fn body(ui: &mut Ui, words: impl Into<String>) {
    say(ui, Part::About(words.into()));
}

pub(super) fn note(ui: &mut Ui, words: impl Into<String>) {
    say(ui, Part::Line(Line::Small(words.into())));
}

pub(super) fn warning(ui: &mut Ui, words: impl Into<String>) {
    say(ui, Part::Line(Line::Warning(words.into())));
}

pub(super) fn problem(ui: &mut Ui, words: impl Into<String>) {
    say(ui, Part::Problem(words.into()));
}

/// Something that goes on now, as a line of a page or a box.
fn working<'a, A>(ui: &Ui, words: &str) -> El<'a, A> {
    let p = view::colors(ui);
    let mark = state_mark(p, State::Working, 17., 0.);
    let words = text(words.to_owned()).min_w(0.);
    let line = row().gap(9.).px(13.5).line(1.5).ink(p.body);
    line.kids([mark, words])
}

pub(super) fn waiting(ui: &mut Ui, words: &str) {
    let line = working(ui, words);
    say(ui, Part::Own(line));
}

/// A box about something that goes on now.
pub(super) fn progress(ui: &mut Ui, words: &str, about: &str) {
    let lines = [Line::Own(working(ui, words)), Line::Text(about.to_owned())];
    card(ui, lines);
}

/// Says that the server or this computer took a change.
pub(super) fn confirmed(ui: &mut Ui, words: &str) {
    let p = view::colors(ui);
    let words = text(words.to_owned()).weight(580).min_w(0.);
    let line = row().gap(8.).px(13.5).line(1.5).ink(p.ok);
    say(ui, Part::Own(line.kids([icon(Symbol::Check, 16.), words])));
}

/// A box with lines that belong together.
pub(super) fn card<'a>(ui: &mut Ui, lines: impl IntoIterator<Item = Line<'a, ()>>) {
    say(ui, Block::default().lines(lines).into());
}

/// A box with a control in some of its lines.
pub(super) fn controls<'a, K: Clone>(
    ui: &mut Ui,
    key: impl Hash,
    lines: impl IntoIterator<Item = Line<'a, K>>,
) -> Option<K> {
    show(ui, key, vec![Block::default().lines(lines).into()])
}

/// Things to choose from.
pub(super) fn choices<K: Clone>(ui: &mut Ui, key: impl Hash, choices: Vec<Choice<K>>) -> Option<K> {
    show(ui, key, vec![Part::Line(Line::List(choices))])
}

pub(super) fn buttons<K: Clone>(ui: &mut Ui, key: impl Hash, buttons: Vec<Button<K>>) -> Option<K> {
    show(ui, key, vec![Part::Line(Line::Buttons(buttons))])
}

/// One button, which its words tell from the others. Returns whether someone
/// pressed it.
pub(super) fn press(ui: &mut Ui, look: Look, words: &str, enabled: bool) -> bool {
    let button: Button<()> = Button::new(look, words, ()).when(enabled);
    buttons(ui, ("button", words), vec![button]).is_some()
}

/// The buttons that finish a form.
pub(super) fn finish<K: Clone>(ui: &mut Ui, buttons: Vec<Button<K>>) -> Option<K> {
    show(ui, "finish", vec![Part::Actions(buttons)])
}

/// A question before a change. It scrolls into view when it appears.
pub(super) struct Question<'a> {
    pub title: &'a str,
    pub about: &'a str,
    pub yes: &'a str,
    /// The change takes something away.
    pub takes: bool,
    pub no: &'a str,
}

impl Question<'_> {
    /// Returns true for yes and false for no.
    pub fn show(self, ui: &mut Ui) -> Option<bool> {
        let id = ui.id().with(("question", self.yes));
        let start = ui.cursor().min;
        let look = if self.takes {
            Look::Danger
        } else {
            Look::Primary
        };
        let mut lines = vec![Line::Strong(self.title.to_owned())];
        if !self.about.is_empty() {
            lines.push(Line::Text(self.about.to_owned()));
        }
        lines.push(Line::Buttons(vec![
            Button::new(Look::Outline, self.no, false),
            Button::new(look, self.yes, true),
        ]));
        let answer = show(ui, id, vec![Part::Line(Line::Review(lines))]);
        let end = ui.min_rect().max;
        reveal(ui, id, eframe::egui::Rect::from_min_max(start, end));
        answer
    }
}
