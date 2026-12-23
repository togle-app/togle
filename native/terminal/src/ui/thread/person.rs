//! What a person said, in their bubble on a phone, and how far it got.
use super::{
    ThreadAction,
    picture::{Loaded, small},
    reply::press,
};
use crate::{
    theme::{Palette, palette, semibold},
    ui::{
        Density, Ticks,
        activity::clock_time,
        lines::Passage,
        markdown::{self, Prose},
        message::framed,
        page::{ButtonStyle, Face, Words},
        replies::Prompt,
    },
};
use egui::{
    Color32, FontId, Frame, Id, Margin, Pos2, Rangef, Rect, Sense, Shape, Ui, UiBuilder, pos2, vec2,
};

const TOUCH: Density = Density::Touch;
const SIDE: f32 = 12.;
const ABOVE: f32 = 9.;
/// The room between two parts of a message.
const GAP: f32 = 4.;
/// Before the words of a quote stand its line and some room.
const QUOTE: f32 = 11.;

/// How far a message got.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reached<'a> {
    Ticks(Ticks),
    /// It waits in the queue of the agent.
    Queued,
    /// Nobody knows whether the agent has it.
    Unconfirmed,
    /// It did not go out, and why.
    Failed(&'a str),
}

impl Default for Reached<'_> {
    fn default() -> Self {
        Self::Ticks(Ticks::Sent)
    }
}

/// A picture that came with a message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Picture<'a> {
    pub name: &'a str,
    /// Asks its computer for it. Without one, only the name shows.
    pub id: Option<&'a str>,
    /// It is on this device and shows with the message.
    pub loaded: Option<Loaded>,
}

#[derive(Clone, Debug, Default)]
pub struct Yours<'a> {
    /// Names it in its conversation. Empty when its computer does not.
    pub key: &'a str,
    /// The words, after the part of an answer that they are about.
    pub text: &'a str,
    pub at: Option<u64>,
    pub reached: Reached<'a>,
    pub pictures: Vec<Picture<'a>>,
    /// Someone can send it again.
    pub again: bool,
}

impl<'a> Yours<'a> {
    /// Whether it can stay above its answer. One that still waits has none.
    pub(super) fn leads(&self) -> bool {
        matches!(self.reached, Reached::Ticks(_))
    }

    pub(super) fn words(&self, ui: &Ui) -> Prompt<'a> {
        Prompt::new(ui, self.text, !self.pictures.is_empty())
    }

    /// Draws it at the right side of `row`, from `top` down.
    pub(super) fn show(
        &self,
        ui: &mut Ui,
        id: Id,
        row: Rangef,
        top: f32,
    ) -> (Rect, Option<ThreadAction<'a>>) {
        let colors = palette(ui.visuals());
        let prompt = self.words(ui);
        let most = (row.span() * 0.93 - 2. * SIDE).floor().max(22.);
        let head = Head::new(ui, colors, self);
        let notes = matches!(self.reached, Reached::Unconfirmed | Reached::Failed(_));
        let width = if notes {
            most
        } else {
            self.width(ui, &prompt)
                .map_or(most, |width| width.max(head.width()).min(most))
        };
        let left = row.max - width - 2. * SIDE;
        let place = pos2(left + SIDE, top + ABOVE);
        let place = Rect::from_min_size(place, vec2(width, f32::INFINITY));
        // The height is known after the words, so the place is kept until then.
        let back = ui.painter().add(Shape::Noop);
        let mut inside = ui.new_child(UiBuilder::new().max_rect(place).id_salt(id));
        inside.spacing_mut().item_spacing.y = 0.;
        head.show(&mut inside, id);
        for (index, (quote, text)) in prompt.parts().enumerate() {
            if let Some(quote) = quote {
                inside.add_space(if index == 0 { GAP } else { 2. * GAP });
                quoted(&mut inside, colors, id.with(("quote", index)), quote);
            }
            if !text.trim().is_empty() {
                inside.add_space(GAP);
                markdown::message(&mut inside, Prose::Phone, text);
            }
        }
        let mut action = self.pictures(&mut inside, id);
        action = self.notes(&mut inside, colors).or(action);
        let end = inside.min_rect().bottom() + ABOVE;
        let bubble = Rect::from_min_max(pos2(left, top), pos2(row.max, end));
        ui.painter().set(back, self.back(colors, bubble));
        (bubble, action)
    }

    /// The room that its words need, or nothing when they fill the row.
    fn width(&self, ui: &Ui, prompt: &Prompt<'_>) -> Option<f32> {
        if self.text.len() > 2048 || !self.pictures.is_empty() {
            return None;
        }
        prompt.parts().try_fold(0_f32, |width, (quote, text)| {
            let words = markdown::width(ui, Prose::Phone, text)?;
            let quote = quote.map_or(0., |quote| {
                let words = Passage::new(
                    ui,
                    quote,
                    FontId::proportional(12.),
                    Color32::PLACEHOLDER,
                    17.,
                    f32::INFINITY,
                );
                words.width() + QUOTE
            });
            Some(width.max(words).max(quote).ceil())
        })
    }

    fn back(&self, colors: &Palette, bubble: Rect) -> Shape {
        let (edge, fill) = match self.reached {
            Reached::Unconfirmed => (colors.wait, colors.surface),
            Reached::Failed(_) => (colors.danger, colors.accent_soft),
            _ => return Shape::rect_filled(bubble, 18, colors.accent_soft),
        };
        Shape::Vec(framed(bubble, 18, edge, colors.line, fill).to_vec())
    }

    fn pictures(&self, ui: &mut Ui, id: Id) -> Option<ThreadAction<'a>> {
        if self.pictures.is_empty() {
            return None;
        }
        ui.add_space(2. * GAP);
        let mut action = None;
        let most = ui.available_width();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8., 8.);
            for (index, picture) in self.pictures.iter().enumerate() {
                if picture.id.is_none() {
                    Words::Note.show(ui, TOUCH, picture.name);
                    continue;
                }
                let id = id.with(("picture", index));
                let pressed = if let Some(loaded) = picture.loaded {
                    small(ui, id, picture.name, loaded, most)
                } else {
                    let face = Face::link(ui, TOUCH, &format!("View {}", picture.name));
                    let (_, place) = ui.allocate_space(face.size);
                    face.place(ui, id, place, true).clicked()
                };
                if pressed {
                    action = Some(ThreadAction::Picture(*picture));
                }
            }
        });
        action
    }

    /// What went wrong and what a person can do about it.
    fn notes(&self, ui: &mut Ui, colors: &Palette) -> Option<ThreadAction<'a>> {
        let (again, forget) = match self.reached {
            Reached::Unconfirmed => {
                ui.add_space(2. * GAP);
                Frame::new()
                    .fill(colors.wait_soft)
                    .corner_radius(6)
                    .inner_margin(Margin::same(10))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        let font = FontId::proportional(13.);
                        super::super::paragraph(ui, UNCONFIRMED, font, colors.ink, 20.);
                    });
                (false, "Dismiss")
            }
            Reached::Failed(problem) => {
                ui.add_space(GAP);
                Words::Problem.show(ui, TOUCH, problem);
                (self.again, "Remove")
            }
            _ => return None,
        };
        ui.add_space(GAP);
        let mut action = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.;
            if again {
                let face = Face::action(ui, TOUCH, "Try again", ButtonStyle::Secondary);
                if face.show(ui, true).clicked() {
                    action = Some(ThreadAction::Again(self.key));
                }
            }
            if Face::link(ui, TOUCH, forget).show(ui, true).clicked() {
                action = Some(ThreadAction::Forget(self.key));
            }
        });
        action
    }
}

const UNCONFIRMED: &str = "On a computer with access, open Terminal for this session. If this exact reply is still in the draft, press Enter once.";

/// What stands at the right end of the first line.
enum Mark {
    Ticks(Ticks),
    Words(Passage),
}

/// Who said it, when, and how far it got.
struct Head {
    name: Passage,
    time: Option<Passage>,
    mark: Mark,
}

impl Head {
    const HEIGHT: f32 = 17.;
    const GAP: f32 = 8.;

    fn new(ui: &Ui, colors: &Palette, yours: &Yours<'_>) -> Self {
        let line = |text: &str, font, color| {
            Passage::new(ui, text, font, color, Self::HEIGHT, f32::INFINITY)
        };
        let (name, mark) = match yours.reached {
            Reached::Ticks(ticks) => (colors.accent, Mark::Ticks(ticks)),
            Reached::Queued => {
                let words = line("Queued", FontId::proportional(12.), colors.muted);
                (colors.accent, Mark::Words(words))
            }
            Reached::Unconfirmed | Reached::Failed(_) => {
                let unsure = yours.reached == Reached::Unconfirmed;
                let color = if unsure { colors.wait } else { colors.danger };
                let words = line("Delivery unconfirmed", semibold(12.), color);
                let name = if unsure { color } else { colors.accent };
                (name, Mark::Words(words))
            }
        };
        let time = clock_time(yours.at);
        Self {
            name: line("You", semibold(12.), name),
            time: time.map(|time| line(&time, FontId::proportional(12.), colors.muted)),
            mark,
        }
    }

    fn mark_width(&self) -> f32 {
        match &self.mark {
            Mark::Ticks(ticks) => ticks.size(TOUCH).x,
            Mark::Words(words) => words.width(),
        }
    }

    fn width(&self) -> f32 {
        let time = self
            .time
            .as_ref()
            .map_or(0., |time| time.width() + Self::GAP);
        (self.name.width() + time + Self::GAP + self.mark_width()).ceil()
    }

    fn show(self, ui: &mut Ui, id: Id) {
        let size = vec2(ui.available_width(), Self::HEIGHT);
        let (row, _) = ui.allocate_exact_size(size, Sense::hover());
        let mark_width = self.mark_width();
        let after = row.left() + self.name.width() + Self::GAP;
        self.name.show(ui, row.min, id.with("name"));
        if let Some(time) = self.time {
            time.show(ui, pos2(after, row.top()), id.with("time"));
        }
        let left = row.right() - mark_width;
        match self.mark {
            Mark::Ticks(ticks) => {
                let size = ticks.size(TOUCH);
                let corner = Pos2::new(left, row.center().y - size.y / 2.);
                let place = Rect::from_min_size(corner, size);
                let seen = ui.interact(place, id.with("ticks"), Sense::hover());
                ticks.put(ui, TOUCH, place, seen);
            }
            Mark::Words(words) => words.show(ui, pos2(left, row.top()), id.with("mark")),
        }
    }
}

/// The part of an answer that a message is about. A press shows all of it.
fn quoted(ui: &mut Ui, colors: &Palette, id: Id, quote: &str) {
    let open = ui.data(|data| data.get_temp(id)).unwrap_or(false);
    let width = ui.available_width();
    let most = if open { usize::MAX } else { 2 };
    let font = FontId::proportional(12.);
    let words = Passage::clamped(ui, quote, font, colors.muted, 17., width - QUOTE, most);
    let (rect, _) = ui.allocate_exact_size(vec2(width, words.height()), Sense::hover());
    let label = if open {
        "Collapse quoted text"
    } else {
        "Show quoted text"
    };
    if press(ui, id, rect, label).clicked() {
        ui.data_mut(|data| data.insert_temp(id, !open));
    }
    let edge = Rect::from_min_size(rect.min, vec2(2., rect.height()));
    ui.painter().rect_filled(edge, 0, colors.line);
    words.show(ui, rect.min + vec2(QUOTE, 0.), id.with("words"));
}
