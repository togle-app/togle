use super::{Agents, Device, DeviceTask, Instant, Open, Selection, SessionFilter};
use eframe::egui::{self, Align, Layout, RichText, Ui, vec2};
#[path = "cards.rs"]
mod cards;
use cards::show_device;
use togle_native_terminal::{
    theme::{display, palette, semibold},
    ui::{self, Density, SessionStatus, ToolbarIcon},
};

fn agent_item(row: &DeviceTask) -> bool {
    ui::is_agent_report(&row.agent, row.can_read)
}

fn status(row: &DeviceTask) -> SessionStatus {
    SessionStatus::from_report(&row.state, !row.pending.is_empty())
}

pub(in crate::phone) fn program(row: &DeviceTask) -> &str {
    if let Some(provider) = ui::provider_for(&row.agent) {
        return provider.label();
    }
    match row.agent.to_ascii_lowercase().as_str() {
        "archive" | "acp" => "Saved conversation",
        "terminal" => "Terminal",
        _ if row.agent.is_empty() => "Agent",
        _ => &row.agent,
    }
}

struct Card<'a> {
    device: &'a str,
    host: &'a Device,
    tasks: Vec<&'a DeviceTask>,
    setup: bool,
    online: bool,
}

fn amount(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

impl Agents {
    fn usage_card(&mut self, ui: &mut Ui, now: Instant, wall: u64) -> Option<String> {
        use ui::{UsageReading, UsageSource};
        let colors = palette(ui.visuals());
        egui::Frame::NONE
            .fill(colors.surface)
            .corner_radius(12)
            .stroke(egui::Stroke::new(1.0_f32, colors.line))
            .inner_margin(egui::Margin::symmetric(12, 3))
            .show(ui, |ui| {
                self.usage.heading(ui, Density::Touch);
                if !self.usage.open {
                    return None;
                }
                let sources: Vec<_> = self
                    .hosts
                    .iter()
                    .map(|(id, host)| {
                        let reading = match host.fresh(now) {
                            Some(report) => report
                                .agent_usage
                                .as_ref()
                                .map_or(UsageReading::Private, UsageReading::Report),
                            None if host.failed => UsageReading::Unavailable,
                            None => UsageReading::Loading,
                        };
                        UsageSource {
                            device: id,
                            name: &host.name,
                            reading,
                        }
                    })
                    .collect();
                let device = self.usage.show(ui, Density::Touch, &sources, wall / 1000);
                ui.add_space(9.0);
                device
            })
            .inner
    }

    /// What someone pressed in the title row.
    pub(super) fn show(&mut self, ui: &mut Ui, active: Option<&str>) -> super::Header {
        let colors = palette(ui.visuals());
        let now = Instant::now();
        let wall = super::super::now().unwrap_or_default();
        for host in self.hosts.values_mut() {
            if host.report.is_some() && host.fresh(now).is_none() {
                host.report = None;
                host.failed = true;
            }
        }
        let mut pair = false;
        let mut add_device = false;
        let mut refresh = false;
        let mut start = None;
        let mut counts = [0_usize; 4];
        let mut online = 0;
        for host in self.hosts.values() {
            if let Some(report) = host.fresh(now) {
                online += 1;
                for row in report.tasks.iter().filter(|row| agent_item(row)) {
                    SessionFilter::count(&mut counts, status(row), row.updated_at, wall);
                }
            }
        }
        let total = self.hosts.len();
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Agents")
                    .font(display(22.0))
                    .color(colors.ink),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ToolbarIcon::Plus
                    .show(ui, Density::Touch, false, "Add device")
                    .clicked()
                {
                    add_device = true;
                }
                ui.scope(|ui| {
                    ui.spacing_mut().interact_size.y = 38.0;
                    ui.menu_button(RichText::new("Devices").font(semibold(13.0)), |ui| {
                        ui.spacing_mut().interact_size.y = 44.0;
                        if ui.button("Refresh agents").clicked() {
                            refresh = true;
                            ui.close();
                        }
                        for (id, host) in &self.hosts {
                            if ui
                                .add_enabled(
                                    host.fresh(now).is_some(),
                                    egui::Button::selectable(
                                        Some(id.as_str()) == active,
                                        &host.name,
                                    ),
                                )
                                .clicked()
                            {
                                start = Some(Selection {
                                    device: id.clone(),
                                    open: Open::Select,
                                });
                                ui.close();
                            }
                        }
                        let mut standalone = false;
                        for (id, host) in &self.hosts {
                            let Some(report) = host.fresh(now) else {
                                continue;
                            };
                            for row in report
                                .tasks
                                .iter()
                                .filter(|row| !agent_item(row) && row.remote_terminal)
                            {
                                if !standalone {
                                    ui.separator();
                                    ui.strong("Standalone terminals");
                                    standalone = true;
                                }
                                let title =
                                    format!("{} on {} · {}", row.title, host.name, row.folder);
                                if ui
                                    .push_id((id, &row.key), |ui| ui.button(title))
                                    .inner
                                    .clicked()
                                {
                                    start = Some(Selection {
                                        device: id.clone(),
                                        open: Open::Terminal(row.key.clone()),
                                    });
                                    ui.close();
                                }
                            }
                        }
                        ui.separator();
                        if ui.button("Pair with replacement").clicked() {
                            pair = true;
                            ui.close();
                        }
                    });
                });
            });
        });
        if pair {
            self.leave();
            return super::Header::Replace;
        }
        if add_device {
            return super::Header::AddDevice;
        }
        if refresh {
            self.clear_reports();
        }
        let summary = if online == total {
            format!(
                "{} · {} online",
                amount(counts[0], "session"),
                amount(online, "device")
            )
        } else if online > 0 {
            format!("{online} of {total} devices online")
        } else {
            amount(total, "paired device")
        };
        ui.label(RichText::new(summary).size(13.0).color(colors.muted));
        if let Some(message) = self.error {
            ui.colored_label(colors.danger, message);
        }
        let mut retry = None;
        let mut clear_query = false;
        egui::ScrollArea::vertical()
            .id_salt("device-agents")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add_space(9.0);
                if !self.hosts.is_empty() {
                    retry = self.usage_card(ui, now, wall);
                    ui.add_space(10.0);
                }
                ui.horizontal(|ui| {
                    let toggle = if self.priority {
                        "By device"
                    } else {
                        "By priority"
                    };
                    let remaining = ui.available_width() - 91.0;
                    let clear = if self.query.is_empty() { 0.0 } else { 44.0 };
                    ui.allocate_ui(vec2((remaining - clear).max(70.0), 42.0), |ui| {
                        ui::search_field(
                            ui,
                            Density::Touch,
                            egui::TextEdit::singleline(&mut self.query)
                                .font(egui::FontId::proportional(14.0))
                                .char_limit(256)
                                .id_salt("find-agent"),
                            "Search agents",
                        );
                    });
                    if !self.query.is_empty()
                        && ToolbarIcon::Close
                            .show(ui, Density::Touch, false, "Clear search")
                            .clicked()
                    {
                        self.query.clear();
                    }
                    if ui
                        .add_sized(
                            [ui.available_width(), 42.0],
                            egui::Button::new(
                                RichText::new(toggle)
                                    .font(semibold(12.0))
                                    .color(colors.accent),
                            )
                            .frame(false),
                        )
                        .clicked()
                    {
                        self.priority = !self.priority;
                    }
                });
                if counts[0] > 0 {
                    self.filter.show(ui, Density::Touch, counts);
                }
                ui.add_space(9.0);
                let filter = if counts[0] == 0 {
                    SessionFilter::All
                } else {
                    self.filter
                };
                let query = self.query.trim().to_lowercase();
                let mut cards: Vec<_> = self
                    .hosts
                    .iter()
                    .filter_map(|(id, host)| {
                        let report = host.fresh(now);
                        let tasks: Vec<_> = report
                            .into_iter()
                            .flat_map(|report| &report.tasks)
                            .filter(|row| {
                                agent_item(row)
                                    && filter.matches(status(row), row.updated_at, wall)
                                    && (query.is_empty()
                                        || host
                                            .names
                                            .display(&row.key, &row.title)
                                            .to_lowercase()
                                            .contains(&query)
                                        || [
                                            &host.name,
                                            program(row),
                                            &row.folder,
                                            row.profile_label.as_deref().unwrap_or_default(),
                                        ]
                                        .iter()
                                        .any(|text| text.to_lowercase().contains(&query)))
                            })
                            .collect();
                        (!tasks.is_empty() || (query.is_empty() && filter == SessionFilter::All))
                            .then_some(Card {
                                device: id,
                                host,
                                tasks,
                                setup: report.is_some_and(|report| report.agent_setup),
                                online: report.is_some(),
                            })
                    })
                    .collect();
                cards.sort_by_key(|card| {
                    (
                        card.tasks.is_empty(),
                        !card.online,
                        card.host.name.to_lowercase(),
                    )
                });
                if cards.is_empty() {
                    ui.label(RichText::new("No matching sessions").font(semibold(15.0)));
                    if ui
                        .button(if query.is_empty() {
                            "Show all agents"
                        } else {
                            "Clear search"
                        })
                        .clicked()
                    {
                        clear_query = true;
                    }
                    return;
                }
                let mut paint = |ui: &mut Ui, card: &Card<'_>, group: Option<SessionStatus>| {
                    ui.push_id((card.device, group.map(SessionStatus::heading)), |ui| {
                        if let Some(open) =
                            show_device(ui, card, group, &mut self.folded, &mut retry)
                        {
                            start = Some(Selection {
                                device: card.device.to_owned(),
                                open,
                            });
                        }
                    });
                    if group.is_none() {
                        ui.add_space(12.0);
                    }
                };
                if self.priority && counts[0] > 0 {
                    for state in SessionStatus::ORDER {
                        let count = cards
                            .iter()
                            .flat_map(|card| &card.tasks)
                            .filter(|task| status(task) == state)
                            .count();
                        if count == 0 {
                            continue;
                        }
                        ui.label(
                            RichText::new(format!("{}  {count}", state.heading()))
                                .font(semibold(15.0)),
                        );
                        ui.add_space(4.0);
                        for card in &cards {
                            if card.tasks.iter().any(|row| status(row) == state) {
                                paint(ui, card, Some(state));
                            }
                        }
                    }
                    for card in cards.iter().filter(|card| card.tasks.is_empty()) {
                        paint(ui, card, None);
                    }
                } else {
                    if ui.available_width() >= 780. {
                        for pair in cards.chunks(2) {
                            ui.columns(2, |columns| {
                                for (column, card) in columns.iter_mut().zip(pair) {
                                    paint(column, card, None);
                                }
                            });
                        }
                    } else {
                        for card in &cards {
                            paint(ui, card, None);
                        }
                    }
                }
            });
        if clear_query {
            if self.query.is_empty() {
                self.filter = SessionFilter::All;
            } else {
                self.query.clear();
            }
        }
        if let Some(id) = retry
            && let Some(host) = self.hosts.get_mut(&id)
        {
            host.checked = None;
            host.failed = false;
            self.last = None;
        }
        if start.is_some() {
            self.queued = start;
        }
        super::Header::None
    }
}
