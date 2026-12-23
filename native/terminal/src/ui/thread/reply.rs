//! What an agent answered, in its bubble on a phone. Quote and Copy stay
//! behind one button until someone asks for them.
use super::{
    ThreadAction,
    turns::{Line, words},
};
use crate::{
    theme::{palette, semibold},
    ui::{
        Icon,
        activity::clock_time,
        lines::Passage,
        markdown::{self, Prose},
        message::Copied,
    },
};
use egui::{
    Color32, FontId, Id, Margin, Rect, Response, Sense, Shape, Stroke, StrokeKind, Ui, UiBuilder,
    Vec2, WidgetInfo, WidgetType, pos2, vec2,
};
use togle_session::ChatSteps;

const PAD: Margin = Margin {
    left: 13,
    right: 38,
    top: 11,
    bottom: 11,
};
/// The options reach this far into the space beside the words.
const OVER: f32 = 30.;
const GAP: f32 = 10.;

#[derive(Clone, Copy, Debug, Default)]
pub struct Reply<'a> {
    /// Names it in its conversation. Empty when its computer does not.
    pub key: &'a str,
    pub text: &'a str,
    pub at: Option<u64>,
    /// What the agent did since the line before.
    pub steps: ChatSteps,
}

impl<'a> Reply<'a> {
    /// Without words it is only work.
    pub(super) fn says(&self) -> bool {
        !self.text.trim().is_empty()
    }

    /// `whole` is the answer that its options are for.
    pub(super) fn show(
        &self,
        ui: &mut Ui,
        id: Id,
        whole: Option<&[Line<'a>]>,
        can_quote: bool,
    ) -> Option<ThreadAction<'a>> {
        let colors = palette(ui.visuals());
        let key = id.with("options");
        let mut open = whole.is_some() && ui.data(|data| data.get_temp(key)).unwrap_or(false);
        let options = open.then(|| Options::new(ui, id, self.at, can_quote));
        let row = ui.available_rect_before_wrap();
        let sides = PAD.sum().x;
        let most = (row.width() * 0.96 - sides).floor().max(22.);
        let short = self.text.len() <= 2048;
        let needs = short.then(|| markdown::width(ui, Prose::Phone, self.text));
        let bar = options.as_ref().map_or(0., |bar| bar.width - OVER);
        let needs = needs.flatten().map(|words| words.ceil().max(bar).min(most));
        let width = needs.unwrap_or(most);
        let corner = row.min + PAD.left_top();
        let place = Rect::from_min_size(corner, vec2(width, f32::INFINITY));
        // The height is known after the words, so the place is kept until then.
        let back = ui.painter().add(Shape::Noop);
        let mut inside = ui.new_child(UiBuilder::new().max_rect(place).id_salt(id));
        inside.spacing_mut().item_spacing.y = 0.;
        markdown::show(&mut inside, Prose::Phone, self.text);
        let mut action = None;
        if let Some(options) = options {
            inside.add_space(6.);
            let top = inside.cursor().top();
            let end = pos2(place.right() + OVER, top);
            match options.show(&mut inside, end) {
                Some(Chosen::Quote) => {
                    let quote = markdown::visible(ui, &whole.map(words).unwrap_or_default());
                    action = quote.map(ThreadAction::Quote);
                    open = false;
                }
                Some(Chosen::Copy) => {
                    Copied::of(id).copy(ui, &whole.map(words).unwrap_or_default());
                }
                None => (),
            }
            inside.advance_cursor_after_rect(Rect::from_min_size(
                pos2(place.left(), top),
                vec2(width, BAR),
            ));
        }
        let end = inside.min_rect().bottom() + PAD.bottomf();
        let bubble = Rect::from_min_max(row.min, pos2(row.left() + width + sides, end));
        ui.painter()
            .set(back, Shape::rect_filled(bubble, 18, colors.raised));
        if whole.is_some() && more(ui, id, bubble, open) {
            open = !open;
        }
        ui.data_mut(|data| data.insert_temp(key, open));
        ui.advance_cursor_after_rect(bubble);
        action
    }
}

/// The three dots at the corner of a bubble.
fn more(ui: &mut Ui, id: Id, bubble: Rect, open: bool) -> bool {
    let colors = palette(ui.visuals());
    let side = 40.;
    let corner = bubble.right_top() + vec2(-side, 2.);
    let place = Rect::from_min_size(corner, Vec2::splat(side));
    let response = ui.interact(place, id.with("more"), Sense::click());
    response.widget_info(|| {
        WidgetInfo::selected(WidgetType::Button, ui.is_enabled(), open, "Message options")
    });
    let active = open || response.has_focus() || response.is_pointer_button_down_on();
    let ink = if active { colors.ink } else { colors.muted };
    let mark = Rect::from_center_size(place.center(), Vec2::splat(18.));
    Icon::More.paint(ui, mark, ink);
    response.clicked()
}

/// The height of the options with the line around them.
const BAR: f32 = 42.;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Chosen {
    Quote,
    Copy,
}

struct Options {
    id: Id,
    time: Option<Passage>,
    choices: Vec<(Chosen, &'static str, Passage)>,
    width: f32,
}

impl Options {
    fn new(ui: &Ui, id: Id, at: Option<u64>, can_quote: bool) -> Self {
        let colors = palette(ui.visuals());
        let time = clock_time(at).map(|time| {
            let font = FontId::proportional(12.);
            Passage::new(ui, time, font, colors.muted, 17., f32::INFINITY)
        });
        let copied = Copied::of(id).recent(ui);
        let copy = if copied { "Copied" } else { "Copy" };
        let choice = |chosen, word: &'static str| {
            let font = semibold(12.);
            let words = Passage::new(ui, word, font, colors.accent, 17., f32::INFINITY);
            (chosen, word, words)
        };
        let choices: Vec<_> = can_quote
            .then(|| choice(Chosen::Quote, "Quote"))
            .into_iter()
            .chain([choice(Chosen::Copy, copy)])
            .collect();
        let words = choices.iter().map(|(.., words)| words.width().max(48.));
        let time_width = time.as_ref().map(Passage::width);
        let parts: Vec<_> = time_width.into_iter().chain(words).collect();
        let gaps = GAP * parts.len().saturating_sub(1) as f32;
        let width = (parts.iter().sum::<f32>() + gaps + 26.).ceil();
        Self {
            id,
            time,
            choices,
            width,
        }
    }

    /// Ends at the point `end`.
    fn show(self, ui: &mut Ui, end: egui::Pos2) -> Option<Chosen> {
        let colors = palette(ui.visuals());
        let place = Rect::from_min_size(end - vec2(self.width, 0.), vec2(self.width, BAR));
        let line = Stroke::new(1_f32, colors.line);
        ui.painter()
            .rect(place, 10, colors.surface, line, StrokeKind::Inside);
        let mut left = place.left() + 13.;
        if let Some(time) = self.time {
            let width = time.width();
            let top = place.center().y - time.height() / 2.;
            time.show(ui, pos2(left, top), self.id.with("time"));
            left += width + GAP;
        }
        let mut chosen = None;
        for (choice, word, words) in self.choices {
            let width = words.width().max(48.);
            let spot = Rect::from_min_size(pos2(left, place.top() + 1.), vec2(width, 40.));
            left += width + GAP;
            let label = match (choice, word) {
                (Chosen::Quote, _) => "Quote this reply",
                (Chosen::Copy, "Copy") => "Copy the answer",
                (Chosen::Copy, _) => word,
            };
            let id = self.id.with(("option", choice == Chosen::Quote));
            let response = press(ui, id, spot, label);
            let start = spot.center() - vec2(words.width(), words.height()) / 2.;
            words.paint(ui, start);
            if response.clicked() {
                chosen = Some(choice);
            }
        }
        chosen
    }
}

/// A place that someone can press. It shows a frame while it has the keys.
pub(super) fn press(ui: &mut Ui, id: Id, place: Rect, label: &str) -> Response {
    let colors = palette(ui.visuals());
    let response = ui.interact(place, id, Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), label));
    let fill = if response.is_pointer_button_down_on() {
        colors.raised
    } else {
        Color32::TRANSPARENT
    };
    let edge = if response.has_focus() {
        colors.accent
    } else {
        Color32::TRANSPARENT
    };
    let line = Stroke::new(1_f32, edge);
    ui.painter().rect(place, 8, fill, line, StrokeKind::Inside);
    response
}
