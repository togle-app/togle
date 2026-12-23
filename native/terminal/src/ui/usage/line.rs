//! One line over an agent's terminal: what the conversation used, how full its
//! context is, and what is left of the account. The terminal below gets the
//! rest of the window, so this height never changes. The line is there before
//! its figures, and a narrow one says less.
use super::{compact, countdown, current, money, window_label};
use crate::{
    theme::{Palette, palette, semibold},
    ui::{
        Icon,
        lines::{Passage, format},
    },
};
use egui::{
    Color32, FontId, Rect, Response, Sense, Ui, Vec2, WidgetInfo, WidgetType, pos2,
    text::LayoutJob, vec2,
};
use togle_session::Usage;

const HEIGHT: f32 = 18.;
const WORDS: f32 = 11.5;
const MARK: f32 = 13.;
/// The room between two figures.
const APART: f32 = 16.;
/// Nothing is known yet.
const NONE: &str = "–";

/// How much there is room for. Every form leaves out more than the last one.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub(super) enum Form {
    Full,
    /// Without the exact context and the name of the limits.
    Brief,
    /// Without the times at which a limit starts again.
    NoTimes,
    /// Labels and numbers.
    Numbers,
    NoSession,
    /// The limit that is used most.
    OneLimit,
    Context,
}

impl Form {
    pub const ALL: [Self; 7] = [
        Self::Full,
        Self::Brief,
        Self::NoTimes,
        Self::Numbers,
        Self::NoSession,
        Self::OneLimit,
        Self::Context,
    ];
}

/// One figure with its label. A mark stands before the first of its kind.
pub(super) struct Part {
    mark: Option<Icon>,
    pub words: LayoutJob,
}

impl Part {
    fn new(colors: &Palette, label: &str) -> Self {
        let mut words = LayoutJob::default();
        words.append(label, 0., quiet(colors));
        Self { mark: None, words }
    }

    fn mark(mut self, mark: Icon) -> Self {
        self.mark = Some(mark);
        self
    }

    fn value(mut self, colors: &Palette, value: Option<String>, ink: Color32) -> Self {
        match value {
            Some(value) => {
                let strong = format(semibold(WORDS), ink, HEIGHT);
                self.words.append(&format!(" {value}"), 0., strong);
            }
            None => self.words.append(&format!(" {NONE}"), 0., quiet(colors)),
        }
        self
    }

    fn detail(mut self, colors: &Palette, detail: Option<String>) -> Self {
        if let Some(detail) = detail {
            let detail = format!(" · {detail}");
            self.words.append(&detail, 0., quiet(colors));
        }
        self
    }
}

fn quiet(colors: &Palette) -> egui::TextFormat {
    format(FontId::proportional(WORDS), colors.muted, HEIGHT)
}

pub(super) fn parts(colors: &Palette, usage: &Usage, now: u64, form: Form) -> Vec<Part> {
    let worded = form < Form::Numbers;
    let (tokens, used) = if worded {
        (" tokens", " used")
    } else {
        ("", "")
    };
    let mut parts = Vec::new();
    if form < Form::NoSession {
        let label = if worded { "This session" } else { "Session" };
        let value = usage.session_tokens.map(|count| compact(count) + tokens);
        let part = Part::new(colors, label).value(colors, value, colors.ink);
        parts.push(part.mark(Icon::Usage));
    }

    let context = usage.context.as_ref();
    let (value, detail) = match context.map(|context| (context.used, context.capacity)) {
        None | Some((0, 0)) => (None, None),
        // Nobody says how much this model takes.
        Some((count, 0)) => (Some(compact(count) + tokens), None),
        Some((count, most)) => {
            let percent = (count as f64 * 100. / most as f64).min(100.).round();
            let exact = format!("{} of {} tokens", compact(count), compact(most));
            (Some(format!("{percent}%{used}")), Some(exact))
        }
    };
    let detail = detail.filter(|_| form == Form::Full);
    let part = Part::new(colors, "Context").value(colors, value, colors.ink);
    parts.push(part.detail(colors, detail));

    let cost = context.and_then(|context| context.cost.as_ref());
    if let Some(cost) = cost.filter(|_| worded) {
        let part = Part::new(colors, "Reported session cost");
        parts.push(part.value(colors, Some(money(cost)), colors.ink));
    }

    let limits = [&usage.primary, &usage.secondary];
    let mut limits = current(limits.into_iter().flatten(), now);
    match form {
        Form::OneLimit => {
            let most = limits.into_iter().max_by_key(|limit| limit.used_percent);
            limits = most.into_iter().collect();
        }
        Form::Context => return parts,
        _ => {}
    }
    let first = parts.len();
    if limits.is_empty() || form == Form::Full {
        let name = if worded { "Account limits" } else { "Limits" };
        let part = Part::new(colors, name);
        parts.push(if limits.is_empty() {
            part.value(colors, None, colors.muted)
        } else {
            part
        });
    }
    for limit in limits {
        let ink = match limit.used_percent {
            95.. => colors.danger,
            80.. => colors.wait,
            _ => colors.ink,
        };
        let value = format!("{}%{used}", limit.used_percent.min(100));
        let reset = limit.resets_at.filter(|_| form < Form::NoTimes);
        let reset = reset.map(|at| format!("resets in {}", countdown(at.saturating_sub(now))));
        let part = Part::new(colors, &window_label(limit)).value(colors, Some(value), ink);
        parts.push(part.detail(colors, reset));
    }
    parts[first].mark = Some(Icon::Clock);
    parts
}

/// Draws the line. What it has no room for shows when the pointer rests on it.
pub fn usage_line(ui: &mut Ui, usage: &Usage, now: u64) -> Response {
    let colors = palette(ui.visuals());
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(vec2(width, HEIGHT), Sense::hover());
    let mut form = Form::Full;
    let mut shown = Vec::new();
    for next in Form::ALL {
        form = next;
        shown = parts(colors, usage, now, form)
            .into_iter()
            .map(|mut part| {
                part.words.wrap = egui::text::TextWrapping::truncate_at_width(width);
                let font = FontId::proportional(WORDS);
                let words = Passage::styled(ui, part.words, font, colors.muted);
                (part.mark, words)
            })
            .collect::<Vec<_>>();
        let marks = shown.iter().filter(|(mark, _)| mark.is_some()).count();
        let words: f32 = shown.iter().map(|(_, words)| words.width()).sum();
        let apart = APART * (shown.len() - 1) as f32;
        if words + apart + marks as f32 * (MARK + 5.) <= width {
            break;
        }
    }
    let mut left = rect.left();
    for (mark, words) in shown {
        if let Some(mark) = mark {
            let center = pos2(left + MARK / 2., rect.center().y);
            let place = Rect::from_center_size(center, Vec2::splat(MARK));
            mark.paint(ui, place, colors.muted);
            left += MARK + 5.;
        }
        let end = left + words.width() + APART;
        words.paint(ui, pos2(left, rect.top()));
        left = end;
    }

    let all = |between: &str| {
        let parts = parts(colors, usage, now, Form::Full);
        let words: Vec<_> = parts.into_iter().map(|part| part.words.text).collect();
        words.join(between)
    };
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Label, ui.is_enabled(), all(", ")));
    if form == Form::Full {
        return response;
    }
    response.on_hover_ui(|ui| {
        ui.label(all("\n"));
    })
}
