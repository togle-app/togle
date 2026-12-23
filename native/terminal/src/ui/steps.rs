//! Activity stays separate from the agent's answer and never enters
//! Copy, Quote, delivery receipts, or the assistant's model context.
use super::{
    Icon,
    lines::{Lines, Passage, format},
};
use crate::theme::{palette, semibold};
use egui::{
    Color32, FontId, Label, Rect, Sense, Ui, Vec2, WidgetInfo, WidgetType, pos2, text::LayoutJob,
    vec2,
};
use togle_session::ChatSteps;

fn count(value: u32, singular: &str, plural: &str) -> String {
    std::format!("{value} {}", if value == 1 { singular } else { plural })
}

fn summary(steps: ChatSteps) -> String {
    [
        (steps.commands, "command", "commands"),
        (steps.reads, "file read", "file reads"),
        (steps.changes, "edit", "edits"),
        (steps.searches, "search", "searches"),
        (steps.tools, "tool call", "tool calls"),
    ]
    .into_iter()
    .filter(|(n, _, _)| *n != 0)
    .map(|(n, one, many)| count(n.into(), one, many))
    .collect::<Vec<_>>()
    .join(" · ")
}

/// A quiet line that opens what stands below it. `opened` is how it starts.
pub(super) fn disclosure(
    ui: &mut Ui,
    height: f32,
    font: FontId,
    heading: &str,
    opened: bool,
    body: impl FnOnce(&mut Ui),
) {
    let colors = palette(ui.visuals());
    let id = ui.make_persistent_id("earlier-steps");
    let mut open = ui.data(|data| data.get_temp(id)).unwrap_or(opened);
    let words = Passage::new(ui, heading, font, Color32::PLACEHOLDER, 18., f32::INFINITY);
    let size = vec2(19. + words.width(), height);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let line = ui.interact(rect, id, Sense::click());
    line.widget_info(|| {
        WidgetInfo::selected(WidgetType::CollapsingHeader, ui.is_enabled(), open, heading)
    });
    let ink = if line.hovered() || line.has_focus() {
        colors.accent
    } else {
        colors.muted
    };
    let arrow = if open { Icon::Down } else { Icon::Right };
    let mark = Rect::from_center_size(rect.left_center() + vec2(6.5, 0.), Vec2::splat(13.));
    arrow.paint(ui, mark, ink);
    let top = rect.center().y - words.height() / 2.;
    words.tinted(ink).paint(ui, pos2(rect.left() + 19., top));
    if line.clicked() {
        open = !open;
        ui.data_mut(|data| data.insert_temp(id, open));
    }
    if open {
        ui.scope(|ui| {
            ui.visuals_mut().override_text_color = Some(colors.muted);
            body(ui);
        });
    }
}

/// What an agent did before an answer on a computer. On the page of a task
/// the line counts the steps.
#[cfg(feature = "window")]
pub(super) fn chat_steps(ui: &mut Ui, steps: ChatSteps, review: bool) {
    if steps.is_empty() {
        return;
    }
    let (size, title) = if review {
        let count = count(steps.total(), "earlier step", "earlier steps");
        (13., count)
    } else {
        (12., "Activity".into())
    };
    disclosure(ui, 24., FontId::proportional(size), &title, false, |ui| {
        ui.add(Label::new(summary(steps)).wrap().selectable(true));
    });
}

/// Everything that the agent did in one turn, on a phone. `rows` are the
/// words of a computer that describes the work itself.
pub(super) fn turn_work(ui: &mut Ui, steps: ChatSteps, rows: &[&str]) {
    disclosure(ui, 36., semibold(12.), "Activity", false, |ui| {
        ui.spacing_mut().item_spacing.y = 4.;
        ui.add_space(4.);
        let muted = palette(ui.visuals()).muted;
        let plain = || format(FontId::proportional(13.), muted, 20.);
        let mut line = |job| {
            let label = Label::new(job).wrap().selectable(true);
            Lines::place(ui, label, &FontId::proportional(13.)).paint(ui);
        };
        if !steps.is_empty() {
            line(LayoutJob::single_section(summary(steps), plain()));
        }
        for row in rows {
            let mut job = LayoutJob::default();
            match counted(row) {
                Some((count, detail)) => {
                    job.append(count, 0., format(semibold(13.), muted, 20.));
                    job.append(&std::format!(" · {detail}"), 0., plain());
                }
                None => job.append(row, 0., plain()),
            }
            line(job);
        }
    });
}

/// The count and the rest of a line such as "3 steps: Read 2 files".
fn counted(row: &str) -> Option<(&str, &str)> {
    let (count, detail) = row.split_once(": ")?;
    let (number, unit) = count.split_once(' ')?;
    let digits = !number.is_empty() && number.bytes().all(|digit| digit.is_ascii_digit());
    (digits && matches!(unit, "step" | "steps") && !detail.is_empty()).then_some((count, detail))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_number_of_steps_stands_out() {
        let row = "3 steps: Read 2 files: a and b";
        assert_eq!(counted(row), Some(("3 steps", "Read 2 files: a and b")));
        assert_eq!(counted("1 step: Read"), Some(("1 step", "Read")));
        for row in [
            "Ran the tests",
            "steps: Read",
            "two steps: Read",
            "3 steps: ",
        ] {
            assert_eq!(counted(row), None, "{row}");
        }
    }

    #[test]
    fn combines_only_nonzero_counts() {
        let actions = ChatSteps {
            commands: 1,
            reads: 2,
            changes: 0,
            searches: 2,
            tools: 1,
        };
        assert_eq!(
            summary(actions),
            "1 command · 2 file reads · 2 searches · 1 tool call"
        );
        assert_eq!(summary(ChatSteps::default()), "");
    }
}
