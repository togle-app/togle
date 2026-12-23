//! Shared desktop and phone presentation of the host's opt-in agent readings.
//! Keep a device's limits separate even when several profiles share its name.
use super::{
    Density, Icon,
    controls::section_heading,
    page::{ButtonStyle, button},
};
use crate::theme::{palette, semibold};
use egui::{Align, Frame, Id, Layout, RichText, Ui, WidgetInfo, WidgetType};
use std::collections::BTreeMap;
use togle_session::{AgentUsage, LimitWindow, Provider};
mod phone;
mod rows;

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
    pub fn heading(&mut self, ui: &mut Ui, density: Density) {
        if section_heading(ui, density, "Agent usage", self.open, true).clicked() {
            self.open = !self.open;
        }
    }

    /// The caller owns device access and expiry. Keep display state only.
    /// Return the specific device whose reading the user wants to retry.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        density: Density,
        sources: &[UsageSource<'_>],
        now: u64,
    ) -> Option<String> {
        let colors = palette(ui.visuals());
        summary(ui, density, sources, &mut self.by_agent);
        let mut retry = None;
        for source in sources {
            ui.push_id(source.device, |ui| {
                if !source.name.is_empty() {
                    ui.add_space(9.0);
                    ui.separator();
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(source.name)
                            .font(semibold(14.0))
                            .color(colors.ink),
                    );
                }
                match source.reading {
                    UsageReading::Loading => {
                        ui.weak("Reading usage…");
                    }
                    UsageReading::Private => {
                        ui.weak("This device isn’t sharing agent usage.");
                    }
                    UsageReading::Report(report) if !report.unavailable => {
                        if report.pending {
                            ui.weak("Reading usage…");
                        } else if report.profiles.is_empty() {
                            ui.weak("No agent usage reported yet.");
                        }
                        for (index, profile) in report.profiles.iter().enumerate() {
                            ui.separator();
                            let id = ui.id().with((index, profile.provider.key(), &profile.name));
                            rows::profile(ui, density, id, profile, now, &mut self.expanded);
                        }
                    }
                    UsageReading::Offline => {
                        ui.weak("Usage is unavailable while this device is offline.");
                    }
                    _ => {
                        ui.weak("Couldn’t read usage from this device.");
                        let again = button(ui, density, "Retry", ButtonStyle::Secondary, true);
                        again.widget_info(|| {
                            WidgetInfo::labeled(
                                WidgetType::Button,
                                true,
                                format!("Retry usage on {}", source.name),
                            )
                        });
                        if again.clicked() {
                            retry = Some(source.device.to_owned());
                        }
                    }
                }
            });
        }
        retry
    }
}

fn amount(ui: &mut Ui, tokens: u128) {
    let colors = palette(ui.visuals());
    let total = format!("{} tokens", exact(tokens));
    let name = RichText::new("Last 7 days").size(12.0).color(colors.muted);
    let value = RichText::new(&total).font(semibold(12.5)).color(colors.ink);
    let width = ui
        .painter()
        .layout_no_wrap(total, semibold(12.5), colors.ink)
        .size()
        .x;
    if width + 85. <= ui.available_width() {
        ui.horizontal(|ui| {
            ui.label(name);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.label(value));
        });
    } else {
        ui.label(name);
        ui.label(value);
    }
}

fn summary(ui: &mut Ui, density: Density, sources: &[UsageSource<'_>], by_agent: &mut bool) {
    if sources.iter().all(|source| source.name.is_empty()) {
        return;
    }
    let colors = palette(ui.visuals());
    let combined = Combined::from_sources(sources);
    Frame::NONE
        .fill(colors.accent_soft)
        .corner_radius(10)
        .inner_margin(12)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("All devices").font(semibold(14.0)));
            if combined.profiles.is_empty() {
                ui.weak("No combined readings yet.");
                return;
            }
            ui.add_space(4.);
            amount(ui, combined.profiles.values().sum());
            if combined.partial {
                ui.colored_label(colors.wait, "Partial total");
            }
            ui.add_space(5.);
            ui.label(
                RichText::new(
                    "Recorded usage from connected devices. Account limits are shown separately.",
                )
                .size(12.0)
                .color(colors.muted),
            );
        });
    if combined.profiles.is_empty() {
        return;
    }
    ui.add_space(6.);
    if section_heading(ui, density, "By agent", *by_agent, false).clicked() {
        *by_agent = !*by_agent;
    }
    if *by_agent {
        for (provider, tokens) in combined.profiles {
            let devices = combined.devices[&provider];
            let caption = if devices == 1 {
                "1 device".to_owned()
            } else {
                format!("{devices} devices")
            };
            ui.horizontal_wrapped(|ui| {
                Icon::from(provider).show(ui, 16., false);
                ui.label(RichText::new(provider.label()).font(semibold(13.5)));
                if ui.available_width() >= 66. {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.small(caption));
                } else {
                    ui.small(caption);
                }
            });
            amount(ui, tokens);
            ui.add_space(10.);
        }
    }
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

pub(super) fn window_label(window: &LimitWindow) -> String {
    match window.duration_mins {
        Some(10_080) => "Weekly".into(),
        Some(1_440) => "Daily".into(),
        Some(0) | None => "Account limit".into(),
        Some(n) if n % 60 == 0 => format!("{}h", n / 60),
        Some(n) => format!("{n}m"),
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
