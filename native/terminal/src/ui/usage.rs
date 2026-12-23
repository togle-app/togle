//! Shared desktop and phone presentation of the host's opt-in agent readings.
//! Keep a device's limits separate even when several profiles share its name.
use super::{
    Density, Icon,
    lines::{Passage, paragraph},
    page::{ButtonStyle, Face},
    phone_page::{focus, fold_arrow, panel, tight},
};
use crate::theme::{palette, semibold};
use egui::{
    CornerRadius, FontId, Frame, Id, Margin, Rect, Response, Sense, Ui, Vec2, WidgetInfo,
    WidgetType, pos2, vec2,
};
use std::collections::BTreeMap;
use togle_session::{AgentUsage, LimitWindow, Provider, SessionCost};
mod line;
mod phone;
mod rows;
pub use line::usage_line;

/// The room at both sides of the desktop's box.
const SIDE: f32 = 10.;

/// The room at both sides of what is in a box. A sidebar at its narrowest
/// keeps it for the words.
fn side(density: Density, width: f32) -> f32 {
    match density {
        Density::Desktop if narrow(width) => 6.,
        Density::Desktop => SIDE,
        Density::Touch => phone::SIDE,
    }
}

fn narrow(width: f32) -> bool {
    width < 140.
}

#[derive(Clone, Copy)]
pub enum UsageReading<'a> {
    Loading,
    Private,
    Unavailable,
    /// The device does not answer this phone.
    Offline,
    Report(&'a AgentUsage),
}

pub struct UsageSource<'a> {
    pub device: &'a str,
    pub name: &'a str,
    pub reading: UsageReading<'a>,
}

/// Reload keeps only these display choices. Never serialize a profile or a reading.
#[derive(Clone, Copy, Default, serde::Serialize, serde::Deserialize)]
pub struct UsagePanel {
    pub open: bool,
    by_agent: bool,
    #[serde(skip)]
    expanded: Option<Id>,
}

#[derive(Default)]
struct Combined {
    profiles: BTreeMap<Provider, u128>,
    devices: BTreeMap<Provider, usize>,
    partial: bool,
}

impl Combined {
    fn from_sources(sources: &[UsageSource<'_>]) -> Self {
        let mut combined = Self::default();
        for source in sources {
            let UsageReading::Report(report) = source.reading else {
                continue;
            };
            if report.unavailable {
                continue;
            }
            combined.partial |= report.partial;
            let mut providers = std::collections::BTreeSet::new();
            for profile in &report.profiles {
                if let Some(total) = profile.weekly_tokens {
                    *combined.profiles.entry(profile.provider).or_default() += u128::from(total);
                    combined.partial |= profile.partial;
                    if providers.insert(profile.provider) {
                        *combined.devices.entry(profile.provider).or_default() += 1;
                    }
                }
            }
        }
        combined
    }
}

impl UsagePanel {
    /// The box in the sidebar. One frame holds its heading and, while it is
    /// open, what `contents` adds below.
    pub fn section<R>(
        &mut self,
        ui: &mut Ui,
        contents: impl FnOnce(&mut Self, &mut Ui) -> R,
    ) -> Option<R> {
        panel(ui, 8, |ui| {
            let icon = Some(Icon::Usage);
            if heading(ui, Density::Desktop, icon, "Agent usage", self.open).clicked() {
                self.open = !self.open;
            }
            self.open.then(|| contents(self, ui))
        })
    }

    /// The accounts of one device, for the inside of a box. The caller owns
    /// device access and expiry. Returns whether someone wants a new reading.
    pub fn accounts(&mut self, ui: &mut Ui, source: &UsageSource<'_>, now: u64) -> bool {
        self.device(ui, Density::Desktop, source, now)
    }

    /// All devices, each in a box with its name on top. Returns the device
    /// whose reading someone wants again.
    pub fn devices(
        &mut self,
        ui: &mut Ui,
        sources: &[UsageSource<'_>],
        now: u64,
    ) -> Option<String> {
        self.totals(ui, Density::Desktop, sources);
        let mut retry = None;
        for source in sources {
            ui.add_space(10.);
            panel(ui, 8, |ui| {
                let width = ui.available_width();
                let (id, line) = ui.allocate_space(vec2(width, 34.));
                let ink = palette(ui.visuals()).ink;
                let room = width - 2. * SIDE;
                let name = Passage::clamped(ui, source.name, semibold(13.), ink, 18., room, 1);
                name.show(ui, line.left_center() + vec2(SIDE, -9.), id);
                if self.accounts(ui, source, now) {
                    retry = Some(source.device.to_owned());
                }
            });
        }
        retry
    }

    /// What all devices recorded together, and the share of each program.
    fn totals(&mut self, ui: &mut Ui, density: Density, sources: &[UsageSource<'_>]) {
        let combined = Combined::from_sources(sources);
        if combined.profiles.is_empty() {
            return;
        }
        let colors = palette(ui.visuals());
        let touch = density == Density::Touch;
        let (title, radius, side) = if touch {
            (15., 12, 14)
        } else {
            (13., 8, SIDE as i8)
        };
        Frame::NONE
            .fill(colors.accent_soft)
            .corner_radius(radius)
            .inner_margin(side)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = if touch { 9. } else { 6. };
                let width = ui.available_width();
                let words = tight(ui, "All devices", semibold(title), (20., -0.35), width);
                let (id, place) = ui.allocate_space(vec2(width, words.height()));
                words.show(ui, place.min, id);
                amount(ui, combined.profiles.values().sum(), combined.partial);
                let words =
                    "Recorded usage from connected devices. Account limits are shown separately.";
                paragraph(ui, words, FontId::proportional(12.), colors.muted, 17.);
            });
        if heading(ui, density, None, "By agent", self.by_agent).clicked() {
            self.by_agent = !self.by_agent;
        }
        if !self.by_agent {
            return;
        }
        for (provider, tokens) in combined.profiles {
            let margin = Margin {
                left: side,
                right: side,
                top: if touch { 11 } else { 4 },
                bottom: 12,
            };
            Frame::NONE.inner_margin(margin).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 6.;
                let width = ui.available_width();
                let words = match combined.devices[&provider] {
                    1 => "1 device".to_owned(),
                    count => format!("{count} devices"),
                };
                let meta = FontId::proportional(12.);
                let words = Passage::new(ui, words, meta, colors.muted, 17., width);
                let room = width - 24. - 6. - words.width();
                let name = provider.label();
                let name = tight(ui, name, semibold(title), (20., -0.35), room);
                let (id, line) = ui.allocate_space(vec2(width, name.height() + 6.));
                let middle = line.top() + 10.;
                let mark = pos2(line.left() + 9., middle);
                rows::tile(ui, Icon::from(provider), mark, 18.);
                let end = line.right() - words.width();
                name.show(ui, pos2(line.left() + 24., line.top()), id.with("name"));
                words.show(ui, pos2(end, middle - 8.5), id.with("devices"));
                amount(ui, tokens, false);
            });
        }
    }

    fn device(
        &mut self,
        ui: &mut Ui,
        density: Density,
        source: &UsageSource<'_>,
        now: u64,
    ) -> bool {
        let note = match source.reading {
            UsageReading::Report(report) if !report.unavailable => {
                for (index, profile) in report.profiles.iter().enumerate() {
                    let key = (index, profile.provider.key(), &profile.name);
                    let id = Id::new(("agent-usage", source.device, key));
                    let open = self.expanded == Some(id);
                    let place = rows::Place {
                        id,
                        device: source.name,
                        ruled: index > 0 || density == Density::Desktop,
                        open,
                    };
                    if rows::row(ui, density, &place, profile, now) {
                        self.expanded = (!open).then_some(id);
                    }
                }
                // These stay while the host counts again.
                if !report.profiles.is_empty() {
                    return false;
                }
                if report.pending {
                    "Reading usage…"
                } else {
                    "No agent usage reported yet."
                }
            }
            UsageReading::Loading => "Reading usage…",
            UsageReading::Private => "This device isn’t sharing agent usage.",
            UsageReading::Offline => "Usage is unavailable while this device is offline.",
            UsageReading::Unavailable | UsageReading::Report(_) => {
                "Couldn’t read usage from this device."
            }
        };
        let failed = match source.reading {
            UsageReading::Unavailable => true,
            UsageReading::Report(report) => report.unavailable,
            _ => false,
        };
        let side = side(density, ui.available_width());
        let (size, line) = match density {
            Density::Desktop => (11.5, 15.),
            Density::Touch => (12., 17.),
        };
        let margin = Margin {
            left: side as i8,
            right: side as i8,
            top: 0,
            bottom: 12,
        };
        Frame::NONE
            .inner_margin(margin)
            .show(ui, |ui| {
                let muted = palette(ui.visuals()).muted;
                paragraph(ui, note, FontId::proportional(size), muted, line);
                if !failed {
                    return false;
                }
                ui.add_space(6.);
                let device = if source.name.is_empty() {
                    "this computer"
                } else {
                    source.name
                };
                let again = Face::action(ui, density, "Try again", ButtonStyle::Secondary);
                let again = again.named(format!("Retry usage on {device}"));
                again.show(ui, true).clicked()
            })
            .inner
    }
}

/// The row that opens and closes a part of the box.
fn heading(ui: &mut Ui, density: Density, icon: Option<Icon>, title: &str, open: bool) -> Response {
    let colors = palette(ui.visuals());
    let width = ui.available_width();
    let side = side(density, width);
    let (height, size, radius) = match density {
        Density::Desktop => (34., 12., 7),
        Density::Touch if icon.is_some() => (48., 14., 11),
        Density::Touch => (48., 15., 11),
    };
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    let kind = match density {
        Density::Desktop => WidgetType::CollapsingHeader,
        Density::Touch => WidgetType::Button,
    };
    response.widget_info(|| WidgetInfo::selected(kind, ui.is_enabled(), open, title));
    let lit = match density {
        Density::Desktop => response.hovered(),
        Density::Touch => response.is_pointer_button_down_on(),
    };
    if lit {
        // Below an open heading, the box goes on.
        let below = if open { 0 } else { radius };
        let corners = CornerRadius {
            nw: radius,
            ne: radius,
            sw: below,
            se: below,
        };
        ui.painter().rect_filled(rect, corners, colors.raised);
    }
    let middle = rect.center().y;
    let mut left = rect.left() + side;
    if let Some(icon) = icon.filter(|_| !narrow(width)) {
        let place = Rect::from_center_size(pos2(left + 9., middle), Vec2::splat(18.));
        icon.paint(ui, place, colors.muted);
        left = place.right() + 7.;
    }
    let arrow = pos2(rect.right() - side - 7., middle);
    let room = arrow.x - 11. - left;
    let words = Passage::clamped(ui, title, semibold(size), colors.ink, 20., room, 1);
    words.paint(ui, pos2(left, middle - 10.));
    fold_arrow(ui, response.id, arrow, 14., open);
    focus(ui, &response, rect, radius);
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
        label.height() + 5. + value.height()
    } else {
        16.
    };
    let (id, place) = ui.allocate_space(vec2(width, height));
    let start = if stacked {
        place.left_top() + vec2(0., label.height() + 5.)
    } else {
        pos2(place.right() - value.width(), place.top())
    };
    label.show(ui, place.min, id.with("label"));
    value.show(ui, start, id.with("value"));
}

fn exact(tokens: u128) -> String {
    let digits = tokens.to_string();
    let mut result = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            result.push(',');
        }
        result.push(digit);
    }
    result
}

fn compact(tokens: u64) -> String {
    let (scale, suffix) = match tokens {
        0..10_000 => return exact(tokens.into()),
        10_000..1_000_000 => (1_000., "K"),
        1_000_000..1_000_000_000 => (1_000_000., "M"),
        _ => (1_000_000_000., "B"),
    };
    let value = tokens as f64 / scale;
    let factor = if value >= 100. {
        1.
    } else if value >= 10. {
        10.
    } else {
        100.
    };
    format!("{}{suffix}", (value * factor).round() / factor)
}

/// The limits that still count, the shortest first. One that has started
/// again no longer says anything, and providers change their order.
fn current<'a>(limits: impl Iterator<Item = &'a LimitWindow>, now: u64) -> Vec<&'a LimitWindow> {
    let counts = |window: &&LimitWindow| window.resets_at.is_none_or(|at| at > now);
    let mut limits: Vec<_> = limits.filter(counts).collect();
    limits.sort_by_key(|window| window.duration_mins.filter(|&n| n > 0).unwrap_or(u32::MAX));
    limits
}

fn money(cost: &SessionCost) -> String {
    let SessionCost { amount, currency } = cost;
    if *amount > 0. && *amount < 0.0001 {
        return format!("<0.0001 {currency}");
    }
    let digits = if *amount > 0. && *amount < 0.01 { 4 } else { 2 };
    format!("{amount:.digits$} {currency}")
}

pub(super) fn window_label(window: &LimitWindow) -> String {
    match window.duration_mins {
        Some(10_080) => "Weekly".into(),
        Some(1_440) => "Daily".into(),
        Some(0) | None => "Account limit".into(),
        Some(n) if n % 60 == 0 => format!("{}-hour", n / 60),
        Some(n) => format!("{n}-minute"),
    }
}

pub(super) fn countdown(seconds: u64) -> String {
    let minutes = seconds.div_ceil(60);
    if minutes >= 1440 {
        format!("{}d {}h", minutes / 1440, minutes / 60 % 24)
    } else if minutes >= 60 {
        format!("{}h {}m", minutes / 60, minutes % 60)
    } else {
        format!("{minutes}m")
    }
}

#[cfg(test)]
mod tests;
