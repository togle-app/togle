//! The line that says where a new day starts in a conversation.
use super::activity::local_time;
use crate::theme::{palette, semibold};
use egui::{Rect, Sense, Stroke, TextFormat, Ui, WidgetInfo, WidgetType, text::LayoutJob, vec2};

/// The day where a conversation goes over one, and at its start when that was
/// not today. `last` is the time of the question before.
pub(crate) fn new_day(at: Option<u64>, last: Option<u64>) -> Option<String> {
    let asked = local_time(at)?;
    let today = chrono::Local::now().date_naive();
    let day = asked.date_naive();
    if day == local_time(last).map_or(today, |last| last.date_naive()) {
        return None;
    }
    Some(if day == today {
        "Today".to_owned()
    } else if today.pred_opt() == Some(day) {
        "Yesterday".to_owned()
    } else {
        asked.format("%A, %B %-d").to_string()
    })
}

/// A line across the conversation with the name of the day.
#[cfg_attr(not(feature = "window"), allow(dead_code))]
pub(super) fn day_line(ui: &mut Ui, name: &str) {
    let colors = palette(ui.visuals());
    let words = TextFormat {
        extra_letter_spacing: 0.77,
        ..TextFormat::simple(semibold(11.), colors.muted)
    };
    let words = LayoutJob::single_section(name.to_uppercase(), words);
    let words = ui.painter().layout_job(words);
    let size = words.size();
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(vec2(width, size.y), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, name));
    let place = Rect::from_center_size(rect.center(), size);
    let line = Stroke::new(1_f32, colors.line);
    let middle = rect.center().y;
    for part in [
        rect.left()..=place.left() - 10.,
        place.right() + 10.0..=rect.right(),
    ] {
        ui.painter().hline(part, middle, line);
    }
    ui.painter().galley(place.min, words, colors.muted);
}
