//! The panel on the phone's Agents page, as `DeviceUsage` in
//! `mobile/src/Agents.tsx`.
use super::{
    Combined, UsagePanel, UsageReading, UsageSource, exact,
    rows::{Reading, tone},
    window_label,
};
use crate::{
    theme::{palette, semibold},
    ui::{
        Density, Icon,
        lines::{Passage, paragraph},
        page::{ButtonStyle, Face},
        phone_page::{focus, fold_arrow, panel, rule, tight},
        roster::RosterDevice,
    },
};
use egui::{
    FontId, Frame, Id, Margin, Rect, Response, Sense, Ui, Vec2, WidgetInfo, WidgetType, pos2, vec2,
};
use togle_session::{AgentUsage, ProfileUsage};

/// The room at both sides of the panel.
const SIDE: f32 = 13.;

impl UsagePanel {
    /// The whole panel. Returns the device whose reading someone wants again.
    pub fn phone<'a>(
        &mut self,
        ui: &mut Ui,
        devices: &'a [RosterDevice<'a>],
        now: u64,
    ) -> Option<&'a str> {
        panel(ui, 12, |ui| {
            if heading(ui, Some(Icon::Usage), "Agent usage", 14., self.open).clicked() {
                self.open = !self.open;
            }
            if !self.open {
                return None;
            }
            self.totals(ui, devices);
            let mut retry = None;
            for device in devices {
                if self.device(ui, device, now) {
                    retry = Some(device.id);
                }
            }
            retry
        })
    }

    fn totals(&mut self, ui: &mut Ui, devices: &[RosterDevice<'_>]) {
        let sources = devices.iter().map(|device| UsageSource {
            device: device.id,
            name: device.name,
            reading: device.usage,
        });
        let combined = Combined::from_sources(&sources.collect::<Vec<_>>());
        if combined.profiles.is_empty() {
            return;
        }
        let colors = palette(ui.visuals());
        Frame::NONE
            .fill(colors.accent_soft)
            .corner_radius(12)
            .inner_margin(14)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 9.;
                let width = ui.available_width();
                let title = tight(ui, "All devices", semibold(15.), (20., -0.35), width);
                let (id, place) = ui.allocate_space(vec2(width, title.height()));
                title.show(ui, place.min, id);
                amount(ui, combined.profiles.values().sum(), combined.partial);
                let words =
                    "Recorded usage from connected devices. Account limits are shown separately.";
                paragraph(ui, words, FontId::proportional(12.), colors.muted, 17.);
            });
        if heading(ui, None, "By agent", 15., self.by_agent).clicked() {
            self.by_agent = !self.by_agent;
        }
        if !self.by_agent {
            return;
        }
        for (provider, tokens) in combined.profiles {
            let margin = Margin {
                left: 14,
                right: 14,
                top: 11,
                bottom: 12,
            };
            Frame::NONE.inner_margin(margin).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 6.;
                let width = ui.available_width();
                let (id, line) = ui.allocate_space(vec2(width, 26.));
                let middle = line.top() + 10.;
                let mark = pos2(line.left() + 9., middle);
                mark_of(ui, Icon::from(provider), mark, 18.);
                let words = match combined.devices[&provider] {
                    1 => "1 device".to_owned(),
                    count => format!("{count} devices"),
                };
                let meta = FontId::proportional(12.);
                let words = Passage::new(ui, words, meta, colors.muted, 17., width);
                let end = line.right() - words.width();
                let name = provider.label();
                let room = end - 6. - line.left() - 24.;
                let name = tight(ui, name, semibold(15.), (20., -0.35), room);
                name.show(ui, pos2(line.left() + 24., line.top()), id.with("name"));
                words.show(ui, pos2(end, middle - 8.5), id.with("devices"));
                amount(ui, tokens, false);
            });
        }
    }

    fn device(&mut self, ui: &mut Ui, device: &RosterDevice<'_>, now: u64) -> bool {
        let colors = palette(ui.visuals());
        let meta = FontId::proportional(12.);
        let width = ui.available_width();
        let (id, line) = ui.allocate_space(vec2(width, 1. + 11. + 17. + 6.));
        rule(ui, line);
        let report = match device.usage {
            UsageReading::Report(report) if !report.unavailable => Some(report),
            _ => None,
        };
        let limited = report.is_some_and(|report| {
            let mut profiles = report.profiles.iter();
            profiles.any(|profile| !profile.limits.is_empty())
        });
        let middle = line.top() + 12. + 8.5;
        let place = pos2(line.left() + SIDE + 7., middle);
        let place = Rect::from_center_size(place, Vec2::splat(14.));
        Icon::host(device.server).paint(ui, place, colors.muted);
        let mut end = line.right() - SIDE;
        if limited {
            let words = Passage::new(ui, "Limit used", meta.clone(), colors.muted, 17., width);
            end -= 22. + words.width();
            words.show(ui, pos2(end, middle - 8.5), id.with("limit"));
            end -= 6.;
        }
        let start = place.right() + 6.;
        let font = semibold(12.);
        let name = Passage::clamped(ui, device.name, font, colors.muted, 17., end - start, 1);
        name.show(ui, pos2(start, middle - 8.5), id.with("name"));

        let note = match device.usage {
            UsageReading::Report(report) if !report.unavailable => {
                self.profiles(ui, device, report, now);
                if report.pending {
                    "Reading usage…"
                } else if report.profiles.is_empty() {
                    "No agent usage reported yet."
                } else {
                    ui.add_space(4.);
                    return false;
                }
            }
            UsageReading::Loading => "Reading usage…",
            UsageReading::Private => "This device isn’t sharing agent usage.",
            UsageReading::Offline => "Usage is unavailable while this device is offline.",
            UsageReading::Unavailable | UsageReading::Report(_) => {
                "Couldn’t read usage from this device."
            }
        };
        let margin = Margin {
            left: SIDE as i8,
            right: SIDE as i8,
            top: 0,
            bottom: 12,
        };
        let failed = matches!(
            device.usage,
            UsageReading::Unavailable
                | UsageReading::Report(AgentUsage {
                    unavailable: true,
                    ..
                })
        );
        Frame::NONE
            .inner_margin(margin)
            .show(ui, |ui| {
                paragraph(ui, note, meta, colors.muted, 17.);
                if !failed {
                    return false;
                }
                ui.add_space(6.);
                let again = Face::action(ui, Density::Touch, "Try again", ButtonStyle::Secondary);
                let again = again.named(format!("Retry usage on {}", device.name));
                again.show(ui, true).clicked()
            })
            .inner
    }

    fn profiles(&mut self, ui: &mut Ui, device: &RosterDevice<'_>, report: &AgentUsage, now: u64) {
        for (index, profile) in report.profiles.iter().enumerate() {
            let id = ui.id().with(("usage", device.id, index));
            let id = id.with((profile.provider.key(), &profile.name));
            let open = self.expanded == Some(id);
            if row(ui, id, device.name, profile, now, (index > 0, open)) {
                self.expanded = (!open).then_some(id);
            }
        }
    }
}

fn mark_of(ui: &Ui, icon: Icon, center: egui::Pos2, side: f32) {
    let colors = palette(ui.visuals());
    let tile = Rect::from_center_size(center, Vec2::splat(side));
    let radius = (side * 0.28).round() as u8;
    ui.painter().rect_filled(tile, radius, colors.raised);
    let icon_side = Vec2::splat((side * 0.64).round());
    icon.paint(ui, Rect::from_center_size(center, icon_side), colors.ink);
}

fn heading(ui: &mut Ui, icon: Option<Icon>, title: &str, size: f32, open: bool) -> Response {
    let colors = palette(ui.visuals());
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(vec2(width, 48.), Sense::click());
    response.widget_info(|| WidgetInfo::selected(WidgetType::Button, ui.is_enabled(), open, title));
    if response.is_pointer_button_down_on() {
        ui.painter().rect_filled(rect, 11, colors.raised);
    }
    let middle = rect.center().y;
    let mut left = rect.left() + SIDE;
    if let Some(icon) = icon {
        let place = Rect::from_center_size(pos2(left + 9., middle), Vec2::splat(18.));
        icon.paint(ui, place, colors.muted);
        left = place.right() + 7.;
    }
    let words = Passage::new(ui, title, semibold(size), colors.ink, 20., width);
    words.paint(ui, pos2(left, middle - 10.));
    let arrow = pos2(rect.right() - SIDE - 7., middle);
    fold_arrow(ui, response.id, arrow, 14., open);
    focus(ui, &response, rect, 11);
    response
}

/// What the agents of one kind used in a week.
fn amount(ui: &mut Ui, tokens: u128, partial: bool) {
    let colors = palette(ui.visuals());
    let label = if partial {
        "Last 7 days · Partial"
    } else {
        "Last 7 days"
    };
    let value = format!("{} tokens", exact(tokens));
    let width = ui.available_width();
    let part = |text: &str, ink| Passage::new(ui, text, semibold(12.), ink, 16., width);
    let (label, value) = (part(label, colors.muted), part(&value, colors.ink));
    let stacked = label.width() + 5. + value.width() > width;
    let height = if stacked {
        16. + 5. + value.height()
    } else {
        16.
    };
    let (id, place) = ui.allocate_space(vec2(width, height));
    label.show(ui, place.min, id.with("label"));
    let start = if stacked {
        place.left_top() + vec2(0., 21.)
    } else {
        pos2(place.right() - value.width(), place.top())
    };
    value.show(ui, start, id.with("value"));
}

/// One account. Returns whether someone pressed it.
fn row(
    ui: &mut Ui,
    id: Id,
    device: &str,
    profile: &ProfileUsage,
    now: u64,
    (ruled, open): (bool, bool),
) -> bool {
    const MARK: f32 = 29.;
    const GAP: f32 = 9.;
    let colors = palette(ui.visuals());
    let reading = Reading::of(profile, now);
    let width = ui.available_width();
    let inside = width - 2. * SIDE;
    let meter = reading
        .peak
        .map_or(0., |_| (inside * 0.26).min(108.).floor());
    let spare = if meter > 0. { meter + GAP } else { 0. };
    let room = inside - MARK - 2. * GAP - 13. - spare;
    let name = Passage::new(ui, &reading.name, semibold(14.), colors.ink, 19., room);
    let mut secondary = reading.summary.clone();
    if profile.partial {
        secondary += " · Partial";
    }
    let meta = FontId::proportional(12.);
    let summary = Passage::new(ui, &secondary, meta.clone(), colors.muted, 17., room);
    let text = name.height() + 2. + summary.height();
    let (_, rect) = ui.allocate_space(vec2(width, (18. + text).max(58.)));
    let folds = !reading.details.is_empty();
    let sense = if folds {
        Sense::click()
    } else {
        Sense::hover()
    };
    let response = ui.interact(rect, id, sense);
    let about = if profile.limits.is_empty() {
        "usage"
    } else {
        "account limits"
    };
    let label = format!("{} {about} on {device}", reading.name);
    let kind = if folds {
        WidgetType::CollapsingHeader
    } else {
        WidgetType::Label
    };
    response.widget_info(|| WidgetInfo::selected(kind, ui.is_enabled(), open, &label));
    #[cfg(feature = "terminal-accessibility")]
    ui.ctx()
        .accesskit_node_builder(response.id, |node| node.set_description(secondary.as_str()));
    if response.is_pointer_button_down_on() {
        ui.painter().rect_filled(rect, 0, colors.raised);
    }
    if ruled {
        rule(ui, rect.shrink2(vec2(SIDE, 0.)));
    }
    let middle = rect.center().y;
    let left = rect.left() + SIDE;
    let mark = pos2(left + MARK / 2., middle);
    mark_of(ui, Icon::from(profile.provider), mark, MARK);
    let start = pos2(left + MARK + GAP, middle - text / 2.);
    let below = start + vec2(0., name.height() + 2.);
    name.paint(ui, start);
    summary.paint(ui, below);
    let end = rect.right() - SIDE;
    if let Some(window) = reading.peak {
        let right = end - 13. - GAP;
        let percent = window.used_percent.min(100);
        let ink = colors.ink;
        let words = format!("{percent}%");
        let words = Passage::new(ui, words, semibold(12.), ink, 16., meter);
        let top = middle - 13.;
        let start = right - words.width();
        words.paint(ui, pos2(start, top));
        if window.duration_mins.is_some_and(|minutes| minutes > 0) {
            let room = start - 4. - (right - meter);
            let label = window_label(window);
            let label = Passage::clamped(ui, label, meta.clone(), colors.muted, 16., room, 1);
            let left = start - 4. - label.width();
            label.paint(ui, pos2(left, top));
        }
        let track = Rect::from_min_size(pos2(right - meter, middle + 9.), vec2(meter, 4.));
        ui.painter().rect_filled(track, 2, colors.raised);
        let mut used = track;
        used.set_width(meter * f32::from(percent) / 100.);
        ui.painter().rect_filled(used, 2, tone(ui, percent));
    }
    if folds {
        fold_arrow(ui, id, pos2(end - 6.5, middle), 13., open);
    }
    focus(ui, &response, rect, 0);
    if open && folds {
        let margin = Margin {
            left: (SIDE + 38.) as i8,
            right: SIDE as i8,
            top: 0,
            bottom: 12,
        };
        Frame::NONE.inner_margin(margin).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 3.;
            for line in &reading.details {
                paragraph(ui, line, meta.clone(), colors.muted, 17.);
            }
        });
    }
    response.clicked()
}
