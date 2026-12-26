//! What someone types: one line or several, words or a secret.
use super::{El, Type, text::Typed, widget};
use crate::{
    theme::{Palette, SELECTED},
    ui::typing::{Takes, takes},
};
use egui::{Align, Color32, Id, Margin, ScrollArea, Stroke, TextBuffer, TextEdit, Ui};

/// A text field without a box of its own. Its text sits where a browser puts
/// the one of an `input` or a `textarea`.
pub struct Entry<'a> {
    pub id: Id,
    /// What a screen reader calls it.
    pub name: String,
    /// Shows while the field is empty.
    pub hint: String,
    pub text: &'a mut String,
    pub size: f32,
    pub ink: Color32,
    /// It has several lines, and the Enter key starts the next one.
    pub lines: bool,
    /// It shows dots, and nobody can dictate into it.
    pub secret: bool,
    /// The most characters that it takes.
    pub limit: usize,
}

/// Shows the field in all the room that its box has.
pub fn entry<'a, A>(p: &'static Palette, entry: Entry<'a>) -> El<'a, A> {
    entry_spaced(p, entry, Type::default().line)
}

/// [`entry`] with lines of this height, in units of the size.
pub fn entry_spaced<'a, A>(p: &'static Palette, entry: Entry<'a>, line: f32) -> El<'a, A> {
    let kind = Type {
        size: entry.size,
        line,
        ..Default::default()
    };
    let height = kind.line_height();
    let el = widget(move |ui: &mut Ui| entry.show(p, &kind, ui));
    // `grow` takes the least height away, so this comes after it.
    el.grow().min_h(height)
}

/// Gives the text field with this name the cursor of a browser and its color
/// behind selected words, which keep their own. There is a cursor only while
/// nothing is selected.
pub(super) fn cursor(ui: &mut Ui, id: Id, ink: Color32) {
    let state = TextEdit::load_state(ui.ctx(), id);
    let range = state.and_then(|state| state.cursor.char_range());
    let selected = range.is_some_and(|range| !range.is_empty());
    let visuals = ui.visuals_mut();
    visuals.selection.bg_fill = SELECTED;
    visuals.selection.stroke.color = ink;
    visuals.text_cursor.stroke = Stroke::new(if selected { 0_f32 } else { 1. }, ink);
}

impl Entry<'_> {
    fn show(self, p: &'static Palette, kind: &Type, ui: &mut Ui) {
        let area = ui.max_rect();
        let typed = Typed::new(ui.ctx(), kind, area, self.lines);
        let rect = typed.field(ui.ctx());
        if self.text.is_empty() && !self.hint.is_empty() {
            typed.hint(ui, &self.hint, p.faint);
        }
        let (ink, lines, secret) = (self.ink, self.lines, self.secret);
        let mut layouter = |ui: &Ui, text: &dyn TextBuffer, width: f32| {
            let text = text.as_str();
            let dots = secret.then(|| "•".repeat(text.chars().count()));
            typed.set(ui.ctx(), dots.as_deref().unwrap_or(text), width)
        };
        let edit = if lines {
            TextEdit::multiline(self.text).desired_rows(1)
        } else {
            TextEdit::singleline(self.text).password(secret)
        };
        let edit = edit
            .id(self.id)
            .frame(false)
            .margin(Margin::ZERO)
            .font(kind.font())
            .text_color(ink)
            .char_limit(self.limit)
            .desired_width(rect.width())
            .layouter(&mut layouter);
        let around = ui.visuals().clone();
        cursor(ui, self.id, ink);
        let response = if lines {
            let mut own = ui.new_child(egui::UiBuilder::new().max_rect(rect));
            let edit = edit.min_size(rect.size());
            let area = ScrollArea::vertical()
                .id_salt(self.id.with("lines"))
                .min_scrolled_height(0.)
                .auto_shrink(false);
            area.show(&mut own, |ui| ui.add(edit)).inner
        } else {
            ui.put(rect, edit)
        };
        *ui.visuals_mut() = around;
        let what = match (secret, lines) {
            (true, _) => Takes::Nothing,
            (false, false) => Takes::Line,
            (false, true) => Takes::Words,
        };
        takes(ui.ctx(), self.id, what);
        if response.gained_focus() && !ui.is_rect_visible(area.shrink(4.)) {
            ui.scroll_to_rect(area, None::<Align>);
        }
        #[cfg(feature = "terminal-accessibility")]
        ui.ctx().accesskit_node_builder(self.id, |node| {
            node.set_label(self.name);
            node.set_placeholder(self.hint);
        });
    }
}

#[cfg(all(test, feature = "terminal-accessibility"))]
mod tests {
    use super::*;
    use crate::{
        ui::{Density, probe::Probe},
        view::{block, colors, row, show_flow},
    };

    fn field(ui: &mut Ui, text: &mut String, lines: bool, secret: bool) {
        let p = colors(ui);
        let field = Entry {
            id: Id::new("entry"),
            name: "Name".to_owned(),
            hint: "Work".to_owned(),
            text,
            size: 14.,
            ink: p.body,
            lines,
            secret,
            limit: 12,
        };
        let page: El<()> = block().kid(entry(p, field).w(300.).h(46.));
        show_flow(ui, page);
    }

    #[test]
    fn it_has_a_name_takes_words_and_stops_at_its_limit() {
        let mut probe = Probe::new(Density::Desktop);
        let mut text = String::new();
        probe.show(|ui| field(ui, &mut text, false, false));
        assert!(probe.offers("Name"));
        probe.write("Name", "Work and more", |ui| {
            field(ui, &mut text, false, false);
        });
        assert_eq!(text, "Work and mor");
    }

    #[test]
    fn it_is_as_high_as_its_line_in_a_box_without_a_height() {
        let mut probe = Probe::new(Density::Desktop);
        let mut text = String::new();
        probe.show(|ui| {
            let p = colors(ui);
            let field = Entry {
                id: Id::new("entry"),
                name: "Name".to_owned(),
                hint: String::new(),
                text: &mut text,
                size: 14.,
                ink: p.body,
                lines: false,
                secret: false,
                limit: 12,
            };
            let line: El<()> = row().w(300.).pad(10.).id("line").kid(entry(p, field));
            let seen = show_flow(ui, block().kid(line));
            let height = seen.place("line").expect("the field").height();
            assert!((height - 20. - 14. * 1.48).abs() < 1., "{height}");
        });
    }

    #[test]
    fn a_secret_shows_dots_and_takes_no_dictation() {
        let mut probe = Probe::new(Density::Desktop);
        let mut text = String::new();
        let mut takes = None;
        probe.show(|ui| field(ui, &mut text, false, true));
        probe.write("Name", "made-up", |ui| {
            field(ui, &mut text, false, true);
            takes = crate::ui::typing::cursor(ui.ctx());
        });
        assert_eq!(text, "made-up");
        assert!(!probe.says("made-up"));
        assert_eq!(takes, Some((Id::new("entry"), Takes::Nothing)));
    }

    #[test]
    fn many_lines_scroll_in_their_place() {
        let mut probe = Probe::new(Density::Desktop);
        let mut text = "1\n2\n3\n4\n5".to_owned();
        let mut shown = None;
        probe.show(|ui| {
            field(ui, &mut text, true, false);
            shown = ui.ctx().read_response(Id::new("entry"));
        });
        let shown = shown.expect("the field was drawn");
        let (text, seen) = (shown.rect.height(), shown.interact_rect.height());
        assert!(seen > 40. && seen < 50. && text > seen, "{seen} of {text}");
    }
}
