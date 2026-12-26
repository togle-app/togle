//! What someone fills in. A field has its name above it.
use crate::{
    theme::{Palette, palette, semibold},
    ui::{
        Density, paragraph,
        typing::{Takes, takes},
    },
};
use egui::{Align, FontId, Frame, Id, Margin, Response, RichText, Stroke, TextEdit, Ui, vec2};

pub struct Field<'a> {
    label: &'a str,
    hint: &'a str,
    limit: usize,
    bare: bool,
    secret: bool,
}

impl<'a> Field<'a> {
    pub const fn line(label: &'a str, hint: &'a str, limit: usize) -> Self {
        Self {
            label,
            hint,
            limit,
            bare: false,
            secret: false,
        }
    }

    /// The desktop shows no name above it. A screen reader still says it.
    pub const fn bare(mut self) -> Self {
        self.bare = true;
        self
    }

    /// Shows dots instead of what someone types.
    pub const fn secret(mut self) -> Self {
        self.secret = true;
        self
    }

    pub fn show(self, ui: &mut Ui, density: Density, text: &mut String) -> Response {
        let touch = density == Density::Touch;
        let colors = palette(ui.visuals());
        let id = ui.make_persistent_id(self.label);
        let font = FontId::proportional(if touch { 15. } else { 13. });
        let margin = if touch {
            Margin::symmetric(13, 12)
        } else {
            Margin::symmetric(9, 8)
        };
        // The border adds two to it.
        let least = if touch { 46. } else { 33. };
        let shown = if self.bare && !touch { "" } else { self.label };
        let response = labeled(ui, density, shown, |ui| {
            let hint = RichText::new(self.hint).color(colors.muted);
            let editor = TextEdit::singleline(text)
                .vertical_align(Align::Center)
                .password(self.secret)
                .id(id)
                .hint_text(hint)
                .char_limit(self.limit)
                .font(font)
                .margin(margin)
                .frame(false)
                .desired_width(f32::INFINITY)
                .min_size(vec2(0., least));
            frame(ui, density, id, colors)
                .show(ui, |ui| ui.add(editor))
                .inner
        });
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
