use super::{Card, DeviceTask, Open, amount, program, status};
use eframe::egui::{
    self, Frame, Margin, Response, RichText, Sense, Stroke, Ui, WidgetInfo, WidgetType, vec2,
};
use std::collections::{BTreeMap, BTreeSet};
use togle_native_terminal::{
    theme::{palette, semibold},
    ui::{
        Density, Icon, SessionRow, SessionStatus, ToolbarIcon, provider_for, title_without_provider,
    },
};

fn badge(ui: &mut Ui, server: bool) {
    Icon::host(server).show(ui, 36., true);
}

fn toggle(
    ui: &mut Ui,
    key: (&str, &str),
    rect: egui::Rect,
    label: &str,
    folded: &mut BTreeSet<(String, String)>,
) -> bool {
    let colors = palette(ui.visuals());
    let response = ui.interact(rect, ui.id().with(key), Sense::click());
    let owned = (key.0.to_owned(), key.1.to_owned());
    let mut closed = folded.contains(&owned);
    let action = if closed { "Expand" } else { "Collapse" };
    let label = if key.1.is_empty() {
        format!("{action} sessions on {label}")
    } else {
        format!("{action} {label}")
    };
    response
        .widget_info(|| WidgetInfo::selected(WidgetType::Button, ui.is_enabled(), !closed, &label));
    if response.clicked() {
        if closed {
            folded.remove(&owned);
        } else {
            folded.insert(owned);
        }
        closed = !closed;
    }
    let offset = rect.right_center() - vec2(10.0, 0.0);
    let shape = if closed {
        [(-2., -4.), (2., 0.), (-2., 4.)]
    } else {
        [(-4., -2.), (0., 2.), (4., -2.)]
    };
    ui.painter().add(egui::Shape::line(
        shape.map(|(x, y)| offset + vec2(x, y)).to_vec(),
        Stroke::new(1.5_f32, colors.muted),
    ));
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect,
            6,
            Stroke::new(1.5_f32, colors.accent),
            egui::StrokeKind::Inside,
        );
    }
    !closed
}

fn text(ui: &mut Ui, label: RichText) -> Response {
    ui.add(egui::Label::new(label).selectable(false).wrap())
}

pub(super) fn show_device(
    ui: &mut Ui,
    card: &Card<'_>,
    priority: Option<SessionStatus>,
    folded: &mut BTreeSet<(String, String)>,
    retry: &mut Option<String>,
) -> Option<Open> {
    let colors = palette(ui.visuals());
    let host = card.host;
    let mut open = None;
    if let Some(group) = priority {
        for task in card.tasks.iter().filter(|task| status(task) == group) {
            if let Some(action) = session(ui, card, task, true) {
                open = Some(action);
            }
        }
        return open;
    }
    Frame::new()
        .fill(colors.surface)
        .corner_radius(13)
        .stroke(Stroke::new(1.0_f32, colors.line))
        .inner_margin(Margin::same(13))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            let header = ui
                .horizontal(|ui| {
                    ui.set_min_height(46.0);
                    ui.set_min_width(ui.available_width());
                    badge(ui, host.server);
                    ui.add_space(3.);
                    ui.vertical(|ui| {
                        ui.set_max_width((ui.available_width() - 26.0).max(52.0));
                        text(
                            ui,
                            RichText::new(&host.name)
                                .font(semibold(16.0))
                                .color(colors.ink),
                        );
                        let state = if card.online {
                            "Online"
                        } else if host.failed {
                            "Offline"
                        } else {
                            "Connecting…"
                        };
                        let role = if host.server { "Server" } else { "Computer" };
                        ui.horizontal(|ui| {
                            let (dot, _) = ui.allocate_exact_size(vec2(7., 7.), Sense::hover());
                            ui.painter().circle_filled(
                                dot.center(),
                                3.,
                                if card.online { colors.ok } else { colors.muted },
                            );
                            text(
                                ui,
                                RichText::new(format!("{state} · {role}"))
                                    .size(12.0)
                                    .color(colors.muted),
                            );
                        });
                    });
                })
                .response;
            if !toggle(ui, (card.device, ""), header.rect, &host.name, folded) {
                return;
            }
            if !card.online {
                if host.failed {
                    ui.weak("Can't reach this device. Trying again automatically.");
                    if ui.button("Try again").clicked() {
                        *retry = Some(card.device.into());
                    }
                } else {
                    ui.spinner();
                }
                return;
            }
            if card.setup {
                ui.horizontal(|ui| {
                    if ToolbarIcon::Plus
                        .show(ui, Density::Touch, false, "New session on this device")
                        .clicked()
                        || ui.link("New session").clicked()
                    {
                        open = Some(Open::New);
                    }
                });
            }
            if card.tasks.is_empty() {
                ui.add_space(8.0);
                ui.label(
                    RichText::new("No shared sessions on this device.")
                        .size(13.0)
                        .color(colors.muted),
                );
                return;
            }
            let mut folders = BTreeMap::<&str, Vec<_>>::new();
            for row in &card.tasks {
                folders.entry(&row.folder).or_default().push(*row);
            }
            let grouped = folders.len() > 1;
            for (folder, mut rows) in folders {
                rows.sort_by_key(|task| status(task) != SessionStatus::Waiting);
                if grouped {
                    ui.separator();
                    let heading = format!("{folder} · {}", amount(rows.len(), "session"));
                    let header = ui
                        .horizontal(|ui| {
                            ui.set_min_size(vec2(ui.available_width(), 40.0));
                            text(
                                ui,
                                RichText::new(&heading)
                                    .font(semibold(13.))
                                    .color(colors.muted),
                            );
                        })
                        .response;
                    if !toggle(
                        ui,
                        (card.device, &format!("folder:{folder}")),
                        header.rect,
                        &heading,
                        folded,
                    ) {
                        continue;
                    }
                }
                for task in rows {
                    if let Some(action) = session(ui, card, task, false) {
                        open = Some(action);
                    }
                }
            }
        });
    open
}

fn session(ui: &mut Ui, card: &Card<'_>, task: &DeviceTask, priority: bool) -> Option<Open> {
    ui.separator();
    ui.push_id(&task.key, |ui| {
        let can_open = task.can_read || task.remote_terminal;
        let status = status(task);
        let location = [
            Some(program(task)),
            priority.then_some(card.host.name.as_str()),
            Some(task.folder.as_str()),
        ]
        .into_iter()
        .flatten()
        .filter(|v| !v.trim().is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
        let title = if task.title.trim().is_empty() {
            program(task)
        } else {
            task.title.as_str()
        };
        let title = card.host.names.display(&task.key, title);
        let provider = provider_for(&task.agent);
        let row = SessionRow {
            title: title_without_provider(title, provider),
            subtitle: &location,
            provider,
            profile: togle_native_terminal::ui::account_badge(
                task.profile_label.as_deref(),
                title,
                provider,
            ),
            status,
            updated: task.updated_at,
            elsewhere: task.elsewhere,
        };
        let label = format!("{title} on {} · {}", card.host.name, status.heading());
        let (button, chat) = ui
            .add_enabled_ui(can_open, |ui| {
                row.phone(ui, &label, task.can_read && task.remote_terminal)
            })
            .inner;
        if chat || can_open && button.clicked() && !task.remote_terminal {
            Some(Open::Chat(task.key.clone()))
        } else if can_open && button.clicked() {
            Some(Open::Terminal(task.key.clone()))
        } else {
            None
        }
    })
    .inner
}
