//! What someone fills in: one line, a few sentences, or one choice of a
//! list. A field has its name above it.
use crate::{
    theme::{Palette, palette, semibold},
    ui::{
        Density, paragraph,
        typing::{Takes, takes},
    },
};
use egui::{
    Align, ComboBox, FontId, Frame, Id, Margin, Response, RichText, Stroke, TextEdit, TextWrapMode,
    Ui, pos2, text_edit::TextEditState, vec2,
};

pub struct Field<'a> {
    label: &'a str,
    hint: &'a str,
    limit: usize,
    rows: usize,
    before: &'a str,
    bare: bool,
    secret: bool,
}

impl<'a> Field<'a> {
    pub const fn line(label: &'a str, hint: &'a str, limit: usize) -> Self {
        Self::text(label, hint, limit, 1)
    }

    /// Makes room for a few sentences.
    pub const fn text(label: &'a str, hint: &'a str, limit: usize, rows: usize) -> Self {
        Self {
            label,
            hint,
            limit,
            rows,
            before: "",
            bare: false,
            secret: false,
        }
    }

    /// Filters a list. The desktop shows only its hint.
    pub const fn search(label: &'a str, hint: &'a str) -> Self {
        Self::line(label, hint, 240).bare()
    }

    /// The desktop shows no name above it. A screen reader still says it.
    pub const fn bare(mut self) -> Self {
        self.bare = true;
        self
    }

    /// Shows dots instead of what someone types. Call `forget` once the
    /// value was used.
    pub const fn secret(mut self) -> Self {
        self.secret = true;
        self
    }

    /// A character that always stands before what someone types.
    pub const fn after(mut self, before: &'a str) -> Self {
        self.before = before;
        self
    }

    pub fn show(self, ui: &mut Ui, density: Density, text: &mut String) -> Response {
        let touch = density == Density::Touch;
        let colors = palette(ui.visuals());
        let id = ui.make_persistent_id(self.label);
        let several = self.rows > 1;
        let font = FontId::proportional(if touch { 15. } else { 13. });
        let mut margin = if touch {
            Margin::symmetric(13, 12)
        } else {
            Margin::symmetric(9, 8)
        };
        let before = (!self.before.is_empty()).then(|| {
            let words = ui.painter();
            words.layout_no_wrap(self.before.to_owned(), font.clone(), colors.muted)
        });
        let edge = margin.leftf();
        if let Some(before) = &before {
            margin.left += before.size().x.ceil() as i8 + 4;
        }
        // The border adds two to each of these.
        let least = match (touch, several) {
            (true, true) => 102.,
            (true, false) => 46.,
            (false, true) => 43.,
            (false, false) => 33.,
        };
        let shown = if self.bare && !touch { "" } else { self.label };
        let response = labeled(ui, density, shown, |ui| {
            let editor = if several {
                TextEdit::multiline(text).desired_rows(self.rows)
            } else {
                TextEdit::singleline(text)
                    .vertical_align(Align::Center)
                    .password(self.secret)
            };
            let hint = RichText::new(self.hint).color(colors.muted);
            frame(ui, density, id, colors).show(ui, |ui| {
                ui.add(
                    editor
                        .id(id)
                        .hint_text(hint)
                        .char_limit(self.limit)
                        .font(font)
                        .margin(margin)
                        .frame(false)
                        .desired_width(f32::INFINITY)
                        .min_size(vec2(0., least)),
                )
            })
        });
        let (place, response) = (response.response.rect, response.inner);
        if let Some(before) = before {
            let middle = place.center().y - before.size().y / 2.;
            let at = pos2(place.left() + 1. + edge, middle);
            ui.painter().galley(at, before, colors.muted);
        }
        name(ui, response.id, self.label);
        if self.secret {
            takes(ui.ctx(), response.id, Takes::Nothing);
        }
        if response.has_focus() && !ui.is_rect_visible(response.rect.shrink(4.)) {
            response.scroll_to_me(None);
        }
        response
    }
}

/// Drops a used secret from the undo history that egui keeps for a field.
pub fn forget(ui: &Ui, field: Id) {
    ui.memory_mut(|memory| memory.surrender_focus(field));
    ui.data_mut(|data| data.remove::<TextEditState>(field));
}

/// One choice of a list that opens below its field.
pub struct Select<'a, T> {
    pub label: &'a str,
    pub choices: &'a [(T, &'a str)],
}

impl<T: Copy + PartialEq> Select<'_, T> {
    /// Returns whether the choice changed.
    pub fn show(self, ui: &mut Ui, density: Density, value: &mut T) -> bool {
        let colors = palette(ui.visuals());
        let before = *value;
        let chosen = self.choices.iter().find(|(choice, _)| *choice == before);
        let size = if density == Density::Touch { 15. } else { 13. };
        let font = FontId::proportional(size);
        let words = |text: &str| RichText::new(text).font(font.clone()).color(colors.ink);
        let fill = match density {
            Density::Desktop => colors.bg,
            Density::Touch => colors.surface,
        };
        let response = labeled(ui, density, self.label, |ui| {
            let line = Stroke::new(1_f32, colors.line);
            let widgets = &mut ui.visuals_mut().widgets;
            for state in [&mut widgets.inactive, &mut widgets.hovered] {
                state.weak_bg_fill = fill;
                state.bg_stroke = line;
                state.corner_radius = 8.into();
                state.expansion = 0.;
            }
            ui.spacing_mut().button_padding = vec2(9., 8.);
            ui.spacing_mut().interact_size.y = 35.;
            let width = ui.available_width();
            ComboBox::from_id_salt(self.label)
                .width(width)
                .truncate()
                .selected_text(words(chosen.map_or("", |(_, name)| name)))
                .show_ui(ui, |ui| {
                    // A long name must not reach past the window.
                    ui.set_max_width(width);
                    ui.style_mut().wrap_mode = Some(TextWrapMode::Truncate);
                    for (choice, text) in self.choices {
                        ui.selectable_value(value, *choice, words(text));
                    }
                })
                .response
        });
        name(ui, response.id, self.label);
        *value != before
    }
}

fn labeled<R>(ui: &mut Ui, density: Density, label: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    let ink = palette(ui.visuals()).ink;
    let (font, line, gap) = match density {
        Density::Desktop => (semibold(12.), 17., 5.),
        Density::Touch => (semibold(13.), 16., 7.),
    };
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = gap;
        if !label.is_empty() {
            paragraph(ui, label, font, ink, line);
        }
        add(ui)
    })
    .inner
}

fn frame(ui: &Ui, density: Density, id: Id, colors: &Palette) -> Frame {
    let (radius, fill) = match density {
        Density::Desktop => (8, colors.bg),
        Density::Touch => (10, colors.surface),
    };
    let focused = density == Density::Desktop && ui.memory(|memory| memory.has_focus(id));
    let edge = if focused { colors.accent } else { colors.line };
    Frame::NONE
        .fill(fill)
        .stroke(Stroke::new(1_f32, edge))
        .corner_radius(radius)
}

/// A screen reader says the field's name instead of its hint.
#[cfg_attr(not(feature = "terminal-accessibility"), allow(unused_variables))]
fn name(ui: &Ui, id: Id, label: &str) {
    #[cfg(feature = "terminal-accessibility")]
    ui.ctx()
        .accesskit_node_builder(id, |node| node.set_label(label));
}
