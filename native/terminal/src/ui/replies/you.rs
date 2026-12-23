//! What a person said, as the card at the top of its turn on a computer. On
//! the page of a task it is a bubble. Long words show four lines until someone
//! asks for all of them.
use super::{
    bubble::Bubble,
    markdown::{self, Prose},
    message_time,
};
use crate::{
    theme::{Palette, palette, semibold},
    ui::{
        Density, TaskPage, Ticks,
        lines::Passage,
        message::framed,
        page::{Compact, Face, with_buttons},
        shadow::Shadow,
    },
};
use egui::{
    Align, Color32, FontId, Frame, Id, Layout, Margin, Mesh, Rangef, Rect, Sense, Shape,
    TextFormat, Ui, UiBuilder, pos2, text::LayoutJob, vec2,
};

#[derive(Clone, Copy)]
pub struct YouCard<'a> {
    pub text: &'a str,
    pub at: Option<u64>,
    pub ticks: Ticks,
    /// A message of pictures alone has no words.
    pub pictures: bool,
    /// The page of the task that this conversation belongs to.
    pub page: Option<TaskPage>,
}

impl YouCard<'_> {
    /// Whether someone asked for all of its words.
    pub fn open(ui: &Ui, id: Id) -> bool {
        let open = ui.data(|data| data.get_temp(id.with("whole-message")));
        open.unwrap_or_default()
    }

    /// `more` draws pictures and notes below the words. `id` names the message
    /// wherever its card stands.
    pub fn show(self, ui: &mut Ui, id: Id, more: impl FnOnce(&mut Ui)) -> Rect {
        let colors = palette(ui.visuals());
        if let Some(page) = self.page {
            let wide = self.pictures || self.ticks == Ticks::Unconfirmed;
            let bubble = match wide {
                true => Bubble::WithPictures,
                false => Bubble::Prompt(self.text),
            };
            return bubble.show(ui, page, |ui| {
                // The agent has it, so only its words matter.
                if self.ticks != Ticks::Taken {
                    self.head(ui, colors);
                }
                self.message(ui, colors, id, more);
            });
        }
        let (edge, line, fill) = self.colors(colors);
        // The height is known after the words, so the place is kept until then.
        let back = ui.painter().add(Shape::Noop);
        let card = Frame::new()
            .inner_margin(Margin {
                left: 15,
                right: 13,
                top: 8,
                bottom: 10,
            })
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 2.;
                self.head(ui, colors);
                self.message(ui, colors, id, more);
            });
        let rect = card.response.rect;
        let shade = ui.visuals().popup_shadow.color;
        ui.painter()
            .set(back, shapes(rect, edge, line, fill, shade));
        rect
    }

    fn message(&self, ui: &mut Ui, colors: &Palette, id: Id, more: impl FnOnce(&mut Ui)) {
        let mut whole = Self::open(ui, id);
        ui.spacing_mut().item_spacing.y = 2.;
        let has_words = !self.text.trim().is_empty() || !self.pictures;
        let long = has_words && self.words(ui, colors, whole);
        more(ui);
        if long || whole {
            let label = if whole { "Show less" } else { "Show all" };
            let more = Face::compact(ui, label, Compact::More);
            if more.show(ui, true).clicked() {
                whole = !whole;
                ui.data_mut(|data| data.insert_temp(id.with("whole-message"), whole));
            }
        }
    }

    /// The left edge, the thin line around the rest and the fill.
    fn colors(&self, colors: &Palette) -> (Color32, Color32, Color32) {
        if self.ticks == Ticks::Unconfirmed {
            let line = colors.line.lerp_to_gamma(colors.wait, 0.4);
            (colors.wait, line, colors.surface)
        } else {
            let line = colors.line.lerp_to_gamma(colors.accent, 0.24);
            (colors.accent, line, colors.accent_soft)
        }
    }

    fn head(&self, ui: &mut Ui, colors: &Palette) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.;
            ui.spacing_mut().interact_size.y = 15.4;
            let name = TextFormat {
                extra_letter_spacing: 0.44,
                ..TextFormat::simple(semibold(11.), colors.accent)
            };
            ui.label(LayoutJob::single_section("You".into(), name));
            message_time(ui, self.at);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                self.ticks.show(ui, Density::Desktop);
            });
        });
    }

    /// Returns whether the words need more than four lines.
    fn words(&self, ui: &mut Ui, colors: &Palette, whole: bool) -> bool {
        let prose = self.page.map_or(Prose::Chat, TaskPage::prose);
        let prompt = super::Prompt::new(ui, self.text, self.pictures);
        let short = prose.line() * 4. * prompt.parts().take(3).count() as f32;
        let place = ui.available_rect_before_wrap();
        let builder = UiBuilder::new().max_rect(place).id_salt("words");
        let mut words = ui.new_child(builder);
        if !whole {
            let shown = Rect::from_min_size(place.min, vec2(place.width(), short));
            words.shrink_clip_rect(shown.expand2(vec2(3., 0.)));
        }
        for (index, (quote, text)) in prompt.parts().enumerate() {
            if index > 0 {
                words.add_space(8.);
            }
            if let Some(quote) = quote {
                quoted(&mut words, colors, quote, whole);
            }
            markdown::message(&mut words, prose, text);
        }
        let size = words.min_rect().size();
        let long = size.y > short + 2.;
        let shown = if whole { size.y } else { size.y.min(short) };
        let place = Rect::from_min_size(place.min, vec2(size.x, shown));
        ui.advance_cursor_after_rect(place);
        if long && !whole {
            let fill = match self.page {
                Some(_) => colors.accent_soft,
                None => self.colors(colors).2,
            };
            fade(ui, place, fill);
        }
        long
    }
}

fn one_line(quote: &str) -> String {
    quote.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The room that a quote takes on one line.
pub(super) fn quote_width(ui: &Ui, quote: &str) -> f32 {
    let font = FontId::proportional(12.);
    let words = Passage::new(
        ui,
        one_line(quote),
        font,
        Color32::PLACEHOLDER,
        16.8,
        f32::INFINITY,
    );
    words.width().ceil() + 10.
}

/// The part of a message that these words answer.
fn quoted(ui: &mut Ui, colors: &Palette, quote: &str, whole: bool) {
    let quote = one_line(quote);
    let width = ui.available_width();
    let most = if whole { usize::MAX } else { 1 };
    let font = FontId::proportional(12.);
    let words = Passage::clamped(ui, quote, font, colors.muted, 16.8, width - 10., most);
    let size = vec2(width, words.height());
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    let bar = Rect::from_min_size(rect.min, vec2(2., size.y));
    let ink = colors.accent.gamma_multiply(0.6);
    ui.painter().rect_filled(bar, 0, ink);
    let id = response.id.with("words");
    words.show(ui, rect.min + vec2(10., 0.), id);
}

/// The fourth line runs out into the card.
fn fade(ui: &Ui, place: Rect, fill: Color32) {
    let top = place.top() + place.height() * 0.55;
    let mut mesh = Mesh::default();
    let below = [(top, Color32::TRANSPARENT), (place.bottom(), fill)];
    shade(&mut mesh, place.x_range(), below);
    ui.painter().add(mesh);
}

/// Runs from one color to the other, downwards.
pub(crate) fn shade(mesh: &mut Mesh, across: Rangef, colors: [(f32, Color32); 2]) {
    let first = mesh.vertices.len() as u32;
    for (y, color) in colors {
        mesh.colored_vertex(pos2(across.min, y), color);
        mesh.colored_vertex(pos2(across.max, y), color);
    }
    mesh.add_triangle(first, first + 1, first + 2);
    mesh.add_triangle(first + 2, first + 1, first + 3);
}

fn shapes(rect: Rect, edge: Color32, line: Color32, fill: Color32, shade: Color32) -> Shape {
    let shadow = Shadow {
        y: 10.,
        blur: 18.,
        spread: -12.,
    };
    let mut shapes = vec![shadow.under(rect, 10., shade)];
    shapes.extend(framed(rect, 10, edge, line, fill));
    Shape::Vec(shapes)
}

/// What a person does about a message that may not have arrived.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Uncertain {
    OpenTerminal,
    Dismiss,
}

/// Says that nobody knows whether the agent got the message above.
pub fn unconfirmed_note(ui: &mut Ui, terminal: bool, dismiss: bool) -> Option<Uncertain> {
    let colors = palette(ui.visuals());
    let frame = Frame::new()
        .fill(colors.wait_soft)
        .corner_radius(6)
        .inner_margin(Margin::symmetric(10, 7))
        .outer_margin(Margin {
            top: 6,
            ..Margin::ZERO
        });
    let note = frame.show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        let mut faces = Vec::new();
        if terminal {
            let face = Face::compact(ui, "Open Terminal", Compact::Text);
            faces.push((face, Uncertain::OpenTerminal, true));
        }
        if dismiss {
            let face = Face::compact(ui, "Dismiss", Compact::Quiet);
            faces.push((face, Uncertain::Dismiss, true));
        }
        let place = if terminal {
            "Check Terminal."
        } else {
            "On a computer with access, open Terminal for this session."
        };
        let text = format!(" {place} If this exact reply is still in the draft, press Enter once.");
        let words = |ui: &Ui, width| {
            let mut job = LayoutJob::default();
            let font = FontId::proportional(12.);
            let format = |font, color| crate::ui::lines::format(font, color, 16.8);
            let strong = crate::theme::bold(12.);
            job.append("Delivery unconfirmed.", 0., format(strong, colors.wait));
            job.append(&text, 0., format(font.clone(), colors.ink));
            job.wrap.max_width = width;
            Passage::styled(ui, job, font, colors.ink)
        };
        with_buttons(ui, 280., vec2(12., 4.), words, faces)
    });
    note.inner
}
