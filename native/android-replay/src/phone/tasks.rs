use eframe::egui;
use std::time::{SystemTime, UNIX_EPOCH};
use togle_native_reach::ProjectTasks;
use togle_native_terminal::theme::palette;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Tab {
    #[default]
    All,
    Scheduled,
}

impl Tab {
    fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Scheduled => "Scheduled",
        }
    }

    fn search_label(self) -> &'static str {
        match self {
            Self::All => "Search tasks",
            Self::Scheduled => "Search schedules",
        }
    }
}

#[derive(Clone)]
struct TaskList {
    tab: Tab,
    searching: bool,
    query: String,
    important_open: bool,
    resolved_open: bool,
}

impl Default for TaskList {
    fn default() -> Self {
        Self {
            tab: Tab::All,
            searching: false,
            query: String::new(),
            important_open: true,
            resolved_open: false,
        }
    }
}

pub(super) fn show(ui: &mut egui::Ui, report: &ProjectTasks, scope: (Option<&str>, Option<&str>)) {
    let id = ui.make_persistent_id(("phone-task-list", scope));
    let mut view = ui.data_mut(|data| data.get_temp::<TaskList>(id).unwrap_or_default());
    ui.push_id(id, |ui| view.show(ui, report));
    ui.data_mut(|data| data.insert_temp(id, view));
}

impl TaskList {
    fn show(&mut self, ui: &mut egui::Ui, report: &ProjectTasks) {
        egui::Frame::new()
            .inner_margin(egui::Margin::symmetric(9, 9))
            .show(ui, |ui| {
                ui.label(egui::RichText::new("Tasks").size(22.0).strong());
                ui.add_space(8.0);
                self.toolbar(ui);
                ui.add_space(8.0);
                egui::ScrollArea::vertical()
                    .id_salt(self.tab.label())
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let query = self.query.trim().to_lowercase();
                        match self.tab {
                            Tab::All => self.show_tasks(ui, report, &query),
                            Tab::Scheduled => show_schedules(ui, report, &query),
                        }
                    });
            });
    }

    fn toolbar(&mut self, ui: &mut egui::Ui) {
        let mut focus_search = false;
        let input_id = ui.id().with("task-search");
        ui.horizontal(|ui| {
            for tab in [Tab::All, Tab::Scheduled] {
                if tab_button(ui, tab, self.tab == tab).clicked() && self.tab != tab {
                    self.tab = tab;
                    self.searching = false;
                    self.query.clear();
                    ui.memory_mut(|memory| memory.surrender_focus(input_id));
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if search_button(ui, self.searching, self.tab.search_label()).clicked() {
                    self.searching = !self.searching;
                    self.query.clear();
                    focus_search = self.searching;
                    if !self.searching {
                        ui.memory_mut(|memory| memory.surrender_focus(input_id));
                    }
                }
            });
        });
        if self.searching {
            let field = ui.add_sized(
                [ui.available_width(), 42.0],
                egui::TextEdit::singleline(&mut self.query)
                    .id(input_id)
                    .char_limit(256)
                    .hint_text(self.tab.search_label()),
            );
            if focus_search {
                field.request_focus();
            }
        }
    }

    fn show_tasks(&mut self, ui: &mut egui::Ui, report: &ProjectTasks, query: &str) {
        let (important, resolved) = matching_tasks(report, query);
        if important.is_empty() && resolved.is_empty() {
            ui.weak(if query.is_empty() {
                "No shared tasks in this project."
            } else {
                "No matching tasks."
            });
            return;
        }
        let refining = !query.is_empty();
        for (label, rows, open, done) in [
            ("Important", important, &mut self.important_open, false),
            ("Resolved", resolved, &mut self.resolved_open, true),
        ] {
            if rows.is_empty() {
                continue;
            }
            if refining {
                ui.label(egui::RichText::new(format!("{label} · {}", rows.len())).strong());
            } else if group_button(ui, label, rows.len(), *open).clicked() {
                *open = !*open;
            }
            if refining || *open {
                for title in rows {
                    show_task(ui, title, done);
                }
            }
            ui.add_space(7.0);
        }
    }
}

fn matching_tasks<'a>(report: &'a ProjectTasks, query: &str) -> (Vec<&'a str>, Vec<&'a str>) {
    let (mut important, mut resolved) = (Vec::new(), Vec::new());
    for task in &report.tasks {
        if title_matches(&task.title, query) {
            if task.done {
                resolved.push(task.title.as_str());
            } else {
                important.push(task.title.as_str());
            }
        }
    }
    (important, resolved)
}

fn title_matches(title: &str, query: &str) -> bool {
    query.is_empty() || title.to_lowercase().contains(query)
}

fn tab_button(ui: &mut egui::Ui, tab: Tab, selected: bool) -> egui::Response {
    let colors = palette(ui.visuals());
    let label = tab.label();
    let font = egui::FontId::proportional(14.0);
    let width = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), colors.ink)
        .size()
        .x;
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(width + 22.0, 42.0), egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::SelectableLabel,
            ui.is_enabled(),
            selected,
            label,
        )
    });
    let background = rect.shrink2(egui::vec2(0.0, 4.0));
    button_background(ui, background, &response, selected);
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        label,
        font,
        colors.ink,
    );
    response
}

fn search_button(ui: &mut egui::Ui, searching: bool, label: &str) -> egui::Response {
    let colors = palette(ui.visuals());
    let label = if searching { "Close search" } else { label };
    let (rect, response) = ui.allocate_exact_size(egui::vec2(42.0, 42.0), egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Button, ui.is_enabled(), searching, label)
    });
    button_background(ui, rect.shrink(3.0), &response, searching);
    let center = rect.center();
    let position = |x, y| center + egui::vec2(x, y);
    let stroke = egui::Stroke::new(1.6_f32, if searching { colors.accent } else { colors.ink });
    if searching {
        ui.painter()
            .line_segment([position(-5.0, -5.0), position(5.0, 5.0)], stroke);
        ui.painter()
            .line_segment([position(-5.0, 5.0), position(5.0, -5.0)], stroke);
    } else {
        ui.painter()
            .circle_stroke(position(-1.7, -1.7), 4.9, stroke);
        ui.painter()
            .line_segment([position(2.0, 2.0), position(6.5, 6.5)], stroke);
    }
    response
}

fn button_background(ui: &egui::Ui, rect: egui::Rect, response: &egui::Response, selected: bool) {
    let colors = palette(ui.visuals());
    if selected || response.hovered() {
        ui.painter().rect_filled(rect, 8, colors.raised);
    }
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect,
            8,
            egui::Stroke::new(1.0_f32, colors.accent),
            egui::StrokeKind::Inside,
        );
    }
}

fn group_button(ui: &mut egui::Ui, label: &str, count: usize, expanded: bool) -> egui::Response {
    let colors = palette(ui.visuals());
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 42.0), egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::CollapsingHeader,
            ui.is_enabled(),
            expanded,
            format!("{label}, {count} tasks"),
        )
    });
    button_background(ui, rect.shrink2(egui::vec2(0.0, 3.0)), &response, false);
    let painter = ui.painter();
    let label = painter.text(
        rect.left_center() + egui::vec2(2.0, 0.0),
        egui::Align2::LEFT_CENTER,
        label,
        egui::FontId::proportional(14.0),
        colors.ink,
    );
    let count = painter.text(
        label.right_center() + egui::vec2(4.0, 0.0),
        egui::Align2::LEFT_CENTER,
        format!("· {count}"),
        egui::FontId::proportional(13.0),
        colors.muted,
    );
    let center = count.right_center() + egui::vec2(12.0, 0.0);
    let chevron = if expanded {
        [(-3.5, -1.8), (0.0, 1.8), (3.5, -1.8)]
    } else {
        [(-1.8, -3.5), (1.8, 0.0), (-1.8, 3.5)]
    };
    painter.add(egui::Shape::line(
        chevron.map(|(x, y)| center + egui::vec2(x, y)).to_vec(),
        egui::Stroke::new(1.25_f32, colors.muted),
    ));
    response
}

fn show_task(ui: &mut egui::Ui, title: &str, done: bool) {
    let colors = palette(ui.visuals());
    ui.horizontal_top(|ui| {
        let (mark, _) = ui.allocate_exact_size(egui::vec2(25.0, 23.0), egui::Sense::hover());
        let center = mark.center();
        let icon = if done { colors.ok } else { colors.muted };
        let stroke = egui::Stroke::new(1.5_f32, icon);
        ui.painter().circle_stroke(center, 7.4, stroke);
        if done {
            ui.painter().add(egui::Shape::line(
                [(-3.3, 0.0), (-1.0, 2.3), (3.7, -2.5)]
                    .map(|(x, y)| center + egui::vec2(x, y))
                    .to_vec(),
                stroke,
            ));
        }
        ui.vertical(|ui| {
            ui.label(egui::RichText::new(title).size(14.0).strong());
            ui.label(
                egui::RichText::new(if done { "Done" } else { "To do" })
                    .size(13.0)
                    .color(icon),
            );
        });
    });
    ui.add_space(12.0);
}

fn show_schedules(ui: &mut egui::Ui, report: &ProjectTasks, query: &str) {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs() as i64);
    let mut showing = report
        .scheduled
        .iter()
        .filter(|job| title_matches(&job.title, query))
        .peekable();
    if showing.peek().is_none() {
        ui.weak(if query.is_empty() {
            "No shared schedules in this project."
        } else {
            "No matching schedules."
        });
    }
    for job in showing {
        ui.label(egui::RichText::new(&job.title).size(14.0).strong());
        ui.weak(schedule_caption(
            job.enabled,
            job.next,
            job.state.as_deref(),
            now,
        ));
        ui.add_space(12.0);
    }
}

fn schedule_caption(enabled: bool, next: Option<i64>, state: Option<&str>, now: i64) -> String {
    if enabled && let Some(next) = next {
        let minutes = next.saturating_sub(now).max(0) / 60;
        return match minutes {
            0 if next > now => "In less than a minute".to_owned(),
            0 => "Due now".to_owned(),
            1..=59 => format!("In {minutes} min"),
            60..=1439 => format!("In {} h", minutes / 60),
            _ => format!("In {} days", minutes / 1440),
        };
    }
    state
        .unwrap_or(if enabled { "Scheduled" } else { "Paused" })
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_open_and_resolved_tasks_without_changing_default_folds() {
        let view = TaskList::default();
        let report = serde_json::from_value(serde_json::json!({
            "tasks": [
                {"title": "Plan the release", "done": false},
                {"title": "Verify the Release", "done": true},
                {"title": "Meeting notes", "done": true}
            ],
            "scheduled": []
        }))
        .expect("task report");
        let (important, resolved) = matching_tasks(&report, "release");
        assert_eq!(important, ["Plan the release"]);
        assert_eq!(resolved, ["Verify the Release"]);
        assert!(view.important_open && !view.resolved_open);
    }

    #[test]
    fn schedule_caption_respects_paused_schedules_and_real_due_times() {
        assert_eq!(schedule_caption(false, Some(180), None, 60), "Paused");
        assert_eq!(schedule_caption(true, Some(180), None, 60), "In 2 min");
        assert_eq!(
            schedule_caption(true, Some(180), None, 179),
            "In less than a minute"
        );
        assert_eq!(schedule_caption(true, Some(180), None, 180), "Due now");
    }

    #[test]
    fn opens_resolved_rows_and_switches_to_schedules_from_the_phone_controls() {
        let report = serde_json::from_value(serde_json::json!({
            "tasks": [{"title": "Release completed", "done": true}],
            "scheduled": [{"title": "Review every Friday", "enabled": false}]
        }))
        .expect("task and schedule report");
        let ctx = egui::Context::default();
        let draw = |events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(390.0, 690.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .show(ctx, |ui| show(ui, &report, (Some("fixture"), Some("host"))));
                },
            )
        };
        let position = |output: &egui::FullOutput, label: &str| {
            output.shapes.iter().find_map(|shape| {
                let egui::Shape::Text(text) = &shape.shape else {
                    return None;
                };
                (text.galley.text() == label).then(|| text.visual_bounding_rect().center())
            })
        };
        let click = |pos| {
            let pointer = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            draw(vec![egui::Event::PointerMoved(pos), pointer(true)]);
            draw(vec![pointer(false)]);
            draw(Vec::new())
        };

        let initial = draw(Vec::new());
        assert!(position(&initial, "Release completed").is_none());
        let revealed = click(position(&initial, "Resolved").expect("resolved button"));
        assert!(position(&revealed, "Release completed").is_some());
        let scheduled = click(position(&revealed, "Scheduled").expect("scheduled tab"));
        assert!(position(&scheduled, "Review every Friday").is_some());
        assert!(position(&scheduled, "Release completed").is_none());
    }
}
