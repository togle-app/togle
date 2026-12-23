//! The conversation with an agent on a phone. A turn holds what the person
//! said, what the agent did and what it answered. The question of the answer
//! in view stays above it.
mod bar;
mod cards;
mod details;
mod person;
mod picture;
mod reply;
mod sign_in;
mod turns;
use super::{
    Density, Earlier,
    activity::clock,
    lines::Passage,
    message::framed,
    page::{ButtonStyle, Words, button},
    replies::{Place, latest},
    steps::turn_work,
    task_page::between,
};
use crate::theme::{palette, semibold};
pub use bar::{AgentBar, AgentTag, BarAction, at_row_end};
pub use cards::{ApprovalCard, QuestionCard, thread_card, thread_line, thread_note, thread_status};
pub use details::{AccountLimit, SessionFacts, SessionReadings};
use egui::{
    Align2, Context, FontId, Frame, Id, Margin, Rangef, Rect, ScrollArea, Sense, Shape, Spinner,
    Stroke, Ui, UiBuilder, pos2, vec2,
};
pub use person::{Picture, Reached, Yours};
pub use picture::{Loaded, PictureView, picture_page};
pub use reply::Reply;
pub use sign_in::{SignIn, SignInRequest};
use togle_session::Quote;
pub use turns::Line;
use turns::{Part, parts};

const TOUCH: Density = Density::Touch;
/// The room between two turns.
const TURN: f32 = 16.;
/// The room over the first line and below the last one.
const EDGE: f32 = 12.;
/// From here on, a button leads back to the end.
const AWAY: f32 = 64.;

/// The space at both sides of a conversation on a phone.
pub fn thread_side(width: f32) -> f32 {
    (width * 0.03).clamp(14., 26.).round()
}

/// The page of a session. On a wide screen it stands in the middle.
pub fn thread_page<R>(ui: &mut Ui, contents: impl FnOnce(&mut Ui) -> R) -> R {
    let room = ui.available_rect_before_wrap();
    if room.width() <= 800. {
        return contents(ui);
    }
    let size = vec2(room.width().min(820.), room.height());
    let place = Align2::CENTER_TOP.align_size_within_rect(size, room);
    let shown = contents(&mut ui.new_child(UiBuilder::new().max_rect(place)));
    let line = Stroke::new(1_f32, palette(ui.visuals()).line);
    for x in [place.left(), place.right()] {
        ui.painter().vline(x, place.y_range(), line);
    }
    ui.advance_cursor_after_rect(room);
    shown
}

/// What someone pressed in a conversation.
#[derive(Clone, Debug, PartialEq)]
pub enum ThreadAction<'a> {
    Earlier,
    Quote(Quote),
    Picture(Picture<'a>),
    /// Send the message with this key once more.
    Again(&'a str),
    /// Take the message with this key off the screen.
    Forget(&'a str),
}

/// What the last frame left for this one.
#[derive(Clone, Copy, Default)]
struct Kept {
    place: Option<Place>,
    /// The turns from before were on their way.
    reading: bool,
    /// Go to the end, whatever someone read before.
    to_end: bool,
}

/// How a question stood when it was last drawn between its answers.
#[derive(Clone, Copy)]
struct Seen {
    width: f32,
    height: f32,
    /// From its top to the end of its last answer.
    section: f32,
}

/// A question and the answers below it.
struct Section<'a> {
    id: Id,
    yours: Yours<'a>,
    /// The room it takes above its answers.
    rect: Rect,
    /// It is drawn last, over its answers.
    stays: bool,
}

pub struct Thread<'a> {
    scope: Id,
    can_quote: bool,
    /// A question stays above its answer. On the page of a task it does not.
    pins: bool,
    kept: Kept,
    earlier: Earlier,
    view: Rect,
    start: f32,
    parts: Vec<(Id, f32)>,
    section: Option<Section<'a>>,
    /// The question of the answer in view and the end of that answer.
    over: Option<(Section<'a>, f32)>,
    begun: bool,
    action: Option<ThreadAction<'a>>,
}

impl<'a> Thread<'a> {
    pub fn new(ctx: &Context, scope: Id, pins: bool, can_quote: bool) -> Self {
        let kept = ctx.data(|data| data.get_temp(scope));
        Self {
            scope,
            can_quote,
            pins,
            kept: kept.unwrap_or_default(),
            earlier: Earlier::Complete,
            view: Rect::NOTHING,
            start: 0.,
            parts: Vec::new(),
            section: None,
            over: None,
            begun: false,
            action: None,
        }
    }

    /// Shows the end with the next frame, for a message that someone sent.
    pub fn go_to_end(ctx: &Context, scope: Id) {
        ctx.data_mut(|data| {
            data.get_temp_mut_or_default::<Kept>(scope).to_end = true;
        });
        ctx.request_repaint();
    }

    /// Scrolls what `contents` draws in `area`, with `side` at both sides.
    pub fn show(
        mut self,
        ui: &mut Ui,
        area: ScrollArea,
        side: f32,
        contents: impl FnOnce(&mut Ui, &mut Self),
    ) -> Option<ThreadAction<'a>> {
        let held = self.kept.place.is_some_and(|place| place.held);
        let area = if held && !self.kept.to_end {
            area.stick_to_bottom(false).animated(false)
        } else {
            area
        };
        let room = ui.available_rect_before_wrap();
        let mut view = ui.new_child(UiBuilder::new().max_rect(room));
        // Nothing shows past the edges of the conversation.
        view.visuals_mut().clip_rect_margin = 0.;
        let output = area.show(&mut view, |ui| {
            let column = ui.available_rect_before_wrap().x_range();
            let column = Rangef::new(column.min + side, column.max - side);
            between(ui, column, |ui| {
                ui.spacing_mut().item_spacing.y = 0.;
                self.view = ui.clip_rect();
                self.start = ui.cursor().top();
                ui.add_space(EDGE);
                contents(ui, &mut self);
                ui.add_space(EDGE);
                self.stay(ui);
            });
        });
        ui.advance_cursor_after_rect(room.intersect(view.min_rect()));
        let rest = output.content_size.y - output.inner_rect.height() - output.state.offset.y;
        let away = rest > AWAY && output.inner_rect.height() > 90.;
        if (away && latest(ui, TOUCH, output.inner_rect)) || self.kept.to_end {
            let mut state = output.state;
            state.offset.y += rest.max(0.);
            state.store(ui.ctx(), output.id);
            ui.ctx().request_repaint();
            self.kept.place = None;
        } else {
            let shows = self.kept.reading;
            let place = self.kept.place;
            let moved = place.and_then(|place| place.follow(ui, &output, &self.parts, shows));
            self.kept.place = moved.or_else(|| Place::of(&output, &self.parts));
        }
        let kept = Kept {
            place: self.kept.place,
            reading: self.earlier == Earlier::Reading,
            to_end: false,
        };
        ui.data_mut(|data| data.insert_temp(self.scope, kept));
        self.action
    }

    /// The tallest question that stays above its answer as it is.
    fn limit(&self) -> f32 {
        (self.view.height() / 3.).min(136.)
    }

    /// Leads to what was said before the first turn. `problem` says why the
    /// last try brought nothing.
    pub fn earlier(&mut self, ui: &mut Ui, earlier: Earlier, problem: Option<&str>) {
        self.earlier = earlier;
        let (label, ready) = match earlier {
            Earlier::Complete => return,
            Earlier::Reading => ("Reading earlier messages…", false),
            Earlier::Offered | Earlier::Failed => ("Show earlier", true),
        };
        if button(ui, TOUCH, label, ButtonStyle::Link, ready).clicked() {
            self.action = Some(ThreadAction::Earlier);
        }
        if let Some(problem) = problem.filter(|_| earlier == Earlier::Failed) {
            Words::Note.show(ui, TOUCH, problem);
        }
    }

    /// What everyone said, in its order.
    pub fn lines(&mut self, ui: &mut Ui, lines: &[Line<'a>]) {
        for part in parts(lines) {
            let (Part::Work { first: index, .. } | Part::You(index, _) | Part::Agent(index, ..)) =
                part;
            let key = lines[index].key();
            let id = if key.is_empty() {
                self.scope.with(("line", index))
            } else {
                self.scope.with(key)
            };
            if let Part::You(_, yours) = part {
                self.person(ui, id, yours);
                continue;
            }
            self.begun = true;
            let id = match part {
                Part::Work { .. } => id.with("work"),
                _ => id,
            };
            self.parts.push((id, ui.cursor().top() - self.start));
            let action = match part {
                Part::Work { steps, lines, .. } => {
                    ui.push_id(id, |ui| turn_work(ui, steps, &lines));
                    None
                }
                Part::Agent(_, reply, whole) => reply.show(ui, id, whole, self.can_quote),
                Part::You(..) => None,
            };
            self.action = action.or(self.action.take());
        }
        self.end_section(ui);
    }

    fn person(&mut self, ui: &mut Ui, id: Id, yours: &Yours<'a>) {
        self.end_section(ui);
        if std::mem::replace(&mut self.begun, true) {
            ui.add_space(TURN);
        }
        let row = ui.available_rect_before_wrap();
        self.parts.push((id, row.top() - self.start));
        let leads = self.pins && yours.leads();
        // The question of the answer in view is drawn over it. Its room here
        // stays as it was.
        let seen = ui
            .data(|data| data.get_temp::<Seen>(id.with("seen")))
            .filter(|seen| {
                leads
                    && seen.width == row.width()
                    && seen.height <= self.limit()
                    && row.top() < self.view.top()
                    && row.top() + seen.section > self.view.top()
            });
        let rect = match seen {
            Some(seen) => Rect::from_min_size(row.min, vec2(row.width(), seen.height)),
            None => {
                let (rect, action) = yours.show(ui, id, row.x_range(), row.top());
                self.action = action.or(self.action.take());
                rect
            }
        };
        ui.advance_cursor_after_rect(rect);
        if leads {
            self.section = Some(Section {
                id,
                yours: yours.clone(),
                rect,
                stays: seen.is_some(),
            });
        }
    }

    /// The answers to the question before end here.
    fn end_section(&mut self, ui: &Ui) {
        let Some(section) = self.section.take() else {
            return;
        };
        let end = ui.cursor().top();
        let rect = section.rect;
        let seen = Seen {
            width: ui.available_width(),
            height: rect.height(),
            section: end - rect.top(),
        };
        ui.data_mut(|data| data.insert_temp(section.id.with("seen"), seen));
        let long = rect.height() > self.limit() && self.limit() >= 60.;
        let passed = rect.bottom() < self.view.top() && end > self.view.top();
        if section.stays || long && passed {
            self.over = Some((section, end));
        }
    }

    /// Draws the question over its answer. The next question pushes it out.
    fn stay(&mut self, ui: &mut Ui) {
        let Some((section, end)) = self.over.take() else {
            return;
        };
        let row = ui.max_rect().x_range();
        if !section.stays {
            let prompt = section.yours.words(ui);
            let answer = prompt.last_answer();
            let height = if answer.is_some() { LINE + 16. } else { LINE };
            let top = self.view.top().min(end - height);
            let place = Rect::from_x_y_ranges(row, top..=top + height);
            ui.painter()
                .rect_filled(place, 0, palette(ui.visuals()).surface);
            ui.interact(
                place.intersect(self.view),
                section.id.with("cover"),
                Sense::click() - Sense::FOCUSABLE,
            );
            one_line(ui, place, &section.yours, &prompt);
            return;
        }
        let height = section.rect.height();
        let top = self.view.top().min(end - height);
        // The answer does not show beside the bubble or right below it, and a
        // link that it covers does not take the press.
        let cover = Rect::from_x_y_ranges(row, top..=top + height + 6.);
        let surface = palette(ui.visuals()).surface;
        ui.painter().rect_filled(cover, 0, surface);
        let sense = Sense::click() - Sense::FOCUSABLE;
        ui.interact(cover.intersect(self.view), section.id.with("cover"), sense);
        let (rect, action) = section.yours.show(ui, section.id, row, top);
        self.action = action.or(self.action.take());
        if rect.height() != height {
            // Someone opened the quote in it.
            let key = section.id.with("seen");
            ui.data_mut(|data| {
                if let Some(seen) = data.get_temp::<Seen>(key) {
                    let height = rect.height();
                    data.insert_temp(key, Seen { height, ..seen });
                }
            });
            ui.ctx().request_repaint();
        }
    }

    /// What the agent does right now. The dots move while it works.
    pub fn progress(&mut self, ui: &mut Ui, task: bool, working: bool, text: &str) {
        let colors = palette(ui.visuals());
        ui.add_space(6.);
        let width = ui.available_width();
        let font = FontId::proportional(13.);
        let rests = Passage::new(ui, "•••", font.clone(), colors.muted, 20., f32::INFINITY);
        let mark = match (task, working) {
            (true, _) => vec2(18., 20.),
            (false, true) => vec2(20., 20.),
            (false, false) => vec2(rests.width(), 20.),
        };
        let room = width - mark.x - 10.;
        let words = Passage::new(ui, text, font, colors.muted, 20., room);
        let height = words.height().max(mark.y);
        let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
        let place = Rect::from_min_size(rect.min, mark);
        let time = clock(ui, place).filter(|_| working);
        if task {
            typing_dots(ui, place, time);
        } else if time.is_some() {
            let spinner = Spinner::new().size(mark.x).color(colors.accent);
            spinner.paint_at(ui, place);
        } else {
            rests.paint(ui, place.min);
        }
        let start = rect.min + vec2(mark.x + 10., 0.);
        words.show(ui, start, response.id.with("words"));
        ui.add_space(6.);
    }
}

fn typing_dots(ui: &Ui, place: Rect, time: Option<f64>) {
    let accent = palette(ui.visuals()).accent;
    for dot in 0..3 {
        let phase = time.map(|time| (time / 1.3).fract() as f32 - 0.15 * dot as f32);
        let light = phase.map_or(0.7, |phase| {
            let near = (1. - (phase - 0.2).abs() / 0.2).clamp(0., 1.);
            0.35 + 0.65 * near
        });
        let center = place.left_center() + vec2(2. + dot as f32 * 7., 0.);
        ui.painter()
            .circle_filled(center, 2., accent.gamma_multiply(light));
    }
}

/// The height of a long question while only its first words show.
const LINE: f32 = 42.;

/// The first words of a long question. A screen reader already has all of it.
fn one_line(ui: &Ui, place: Rect, yours: &Yours<'_>, prompt: &super::replies::Prompt<'_>) {
    let colors = palette(ui.visuals());
    let shapes = framed(place, 10, colors.accent, colors.line, colors.accent_soft);
    ui.painter().add(Shape::Vec(shapes.to_vec()));
    let middle = place.center().y;
    let line = |text: String, font, color, height, room| {
        Passage::clamped(ui, text, font, color, height, room, 1)
    };
    let name = line(
        "You".into(),
        semibold(12.),
        colors.accent,
        17.,
        f32::INFINITY,
    );
    let left = place.left() + 15.;
    let start = left + name.width() + 8.;
    let ticks = match yours.reached {
        Reached::Ticks(ticks) => Some(ticks),
        _ => None,
    };
    let mut right = place.right() - 13.;
    if let Some(ticks) = ticks {
        let size = ticks.size(TOUCH);
        let corner = pos2(right - size.x, middle - size.y / 2.);
        ticks.paint(ui, TOUCH, Rect::from_min_size(corner, size));
        right -= size.x + 8.;
    }
    let (quote, text) = match prompt.last_answer() {
        Some((question, answer)) => (Some(question), answer),
        None => (None, prompt.parts().next().map_or("", |(_, text)| text)),
    };
    let text = text.split_whitespace().collect::<Vec<_>>();
    let text = if text.is_empty() {
        let picture = yours.pictures.first();
        picture.map_or("", |picture| picture.name).to_owned()
    } else {
        text.join(" ")
    };
    let font = FontId::proportional(14.);
    let words = line(text, font, colors.ink, 22., right - start);
    name.paint(ui, pos2(left, middle - 8.5));
    if let Some(quote) = quote {
        let question = line(
            quote.to_owned(),
            FontId::proportional(12.),
            colors.muted,
            16.,
            right - start - 7.,
        );
        let bar = Rect::from_min_size(pos2(start, middle - 19.), vec2(2., 16.));
        ui.painter().rect_filled(bar, 0, colors.accent);
        question.paint(ui, pos2(start + 7., middle - 19.));
        words.paint(ui, pos2(start, middle - 3.));
    } else {
        words.paint(ui, pos2(start, middle - 11.));
    }
}

/// The strip at the foot of the page, for the reply box or what stands in its
/// place.
pub fn thread_foot<R>(ui: &mut Ui, side: f32, contents: impl FnOnce(&mut Ui) -> R) -> R {
    let colors = palette(ui.visuals());
    let shown = Frame::new()
        .fill(colors.surface)
        .inner_margin(Margin::symmetric(side as i8, 9))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 6.;
            contents(ui)
        });
    let rect = shown.response.rect;
    let line = Stroke::new(1_f32, colors.line);
    ui.painter().hline(rect.x_range(), rect.top() + 0.5, line);
    shown.inner
}

#[cfg(all(test, feature = "window"))]
mod tests;
