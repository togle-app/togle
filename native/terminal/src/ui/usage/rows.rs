//! Render one profile as a single focusable row with a separate limit meter.
use super::{compact, countdown, exact, window_label};
use crate::theme::{palette, semibold};
use crate::ui::{Density, Icon};
use egui::{
    Align, Color32, Id, Layout, RichText, Sense, Shape, Stroke, Ui, WidgetInfo, WidgetType, vec2,
};
use togle_session::{LimitWindow, ProfileUsage};

/// What a profile says on the phone. The words are those of `usageSummary`
/// and `usageMeter` in `src/shared/usage-display.ts`.
pub(super) struct Reading<'a> {
    pub name: String,
    pub summary: String,
    /// The limit that ends the work first.
    pub peak: Option<&'a LimitWindow>,
    /// What a press on the row adds.
    pub details: Vec<String>,
}

impl<'a> Reading<'a> {
    pub fn of(profile: &'a ProfileUsage, now: u64) -> Self {
        let limits: Vec<_> = limits(profile, now).collect();
        let peak = limits.iter().copied().max_by_key(|w| w.used_percent);
        let reset = |window: &LimitWindow| {
            let left = window.resets_at?.saturating_sub(now);
            Some(format!("Resets in {}", countdown(left)))
        };
        let summary = match (profile.weekly_tokens, peak) {
            (Some(tokens), _) => format!("{} tokens · Last 7 days", compact(tokens)),
            (None, Some(peak)) => reset(peak).unwrap_or_else(|| "Account limit".into()),
            (None, None) => "Not reported".into(),
        };
        let mut details = Vec::new();
        if let Some(tokens) = profile.weekly_tokens.filter(|&tokens| tokens >= 10_000) {
            details.push(format!("{} tokens · Last 7 days", exact(tokens.into())));
        }
        details.extend(limits.iter().map(|window| {
            let mut words = if limits.len() == 1 {
                format!("{}% left", 100_u16.saturating_sub(window.used_percent))
            } else {
                format!("{} {}% used", window_label(window), window.used_percent)
            };
            if let Some(reset) = reset(window) {
                words = format!("{words} · {reset}");
            }
            words
        }));
        details.extend(profile.session_costs.iter().map(|cost| {
            let amount = format!("{:.2} {}", cost.amount, cost.currency);
            format!("Session · {amount}")
        }));
        Self {
            name: name(profile),
            summary,
            peak,
            details,
        }
    }
}

/// The limits that still count.
fn limits(profile: &ProfileUsage, now: u64) -> impl Iterator<Item = &LimitWindow> {
    let counts = move |window: &&LimitWindow| window.resets_at.is_none_or(|at| at > now);
    profile.limits.iter().filter(counts)
}

fn name(profile: &ProfileUsage) -> String {
    let provider = profile.provider.label();
    if profile.name.is_empty() || profile.name == provider {
        provider.to_owned()
    } else {
        format!("{provider} · {}", profile.name)
    }
}

pub(super) fn tone(ui: &Ui, percent: u16) -> Color32 {
    let colors = palette(ui.visuals());
    match percent {
        95.. => colors.danger,
        80.. => colors.wait,
        _ => colors.accent,
    }
}

pub(super) fn profile(
    ui: &mut Ui,
    density: Density,
    id: Id,
    profile: &ProfileUsage,
    now: u64,
    selection: &mut Option<Id>,
) {
    let colors = palette(ui.visuals());
    let limits = || limits(profile, now);
    let peak = limits().max_by_key(|window| window.used_percent);
    let name = name(profile);
    let touch = density == Density::Touch;
    let summary = if let Some(tokens) = profile.weekly_tokens {
        let period = if touch { "Last 7 days" } else { "7d" };
        format!("{} tokens · {period}", compact(tokens))
    } else if let Some(reset) = peak.and_then(|p| p.resets_at) {
        format!("Resets in {}", countdown(reset.saturating_sub(now)))
    } else {
        "Not reported".to_owned()
    };
    let details = peak.is_some()
        || !profile.session_costs.is_empty()
        || profile.weekly_tokens.is_some_and(|n| n >= 10_000);
    let expanded = *selection == Some(id);
    let stacked = ui.available_width() < if touch { 266. } else { 234. };
    let marker = if details { 14. } else { 0. };
    let row = ui
        .scope(|ui| {
            ui.spacing_mut().item_spacing = vec2(6., 2.);
            ui.set_min_height(if touch { 48. } else { 39. });
            ui.horizontal(|ui| {
                let icon = if touch { 27. } else { 16. };
                let meter_width = if peak.is_some() && !stacked {
                    if touch { 84. } else { 73. }
                } else {
                    0.
                };
                let label_width =
                    (ui.available_width() - icon - meter_width - marker - 12.).max(50.);
                Icon::from(profile.provider).show(ui, icon, touch);
                ui.allocate_ui_with_layout(
                    vec2(label_width, 38.),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_width(label_width);
                        ui.add(
                            egui::Label::new(RichText::new(&name).font(semibold(if touch {
                                14.
                            } else {
                                12.5
                            })))
                            .truncate(),
                        )
                        .on_hover_text(&name);
                        ui.add(
                            egui::Label::new(
                                RichText::new(&summary)
                                    .size(if touch { 12. } else { 11.5 })
                                    .color(colors.muted),
                            )
                            .wrap(),
                        );
                        if profile.partial {
                            ui.colored_label(colors.wait, "Partial reading");
                        }
                    },
                );
                if let Some(window) = peak.filter(|_| !stacked) {
                    ui.allocate_ui_with_layout(
                        vec2(meter_width, 26.),
                        Layout::top_down(Align::Max),
                        |ui| {
                            ui.set_width(meter_width);
                            meter(ui, window);
                        },
                    );
                }
            });
            if let Some(window) = peak.filter(|_| stacked) {
                meter(ui, window);
            }
        })
        .response;
    if !details {
        return;
    }
    let response = ui.interact(row.rect, id, Sense::click());
    response.widget_info(|| {
        WidgetInfo::selected(
            WidgetType::CollapsingHeader,
            ui.is_enabled(),
            expanded,
            format!("{name} usage"),
        )
    });
    let color = if response.hovered() || response.has_focus() {
        colors.accent
    } else {
        colors.muted
    };
    let center = row.rect.right_center() - vec2(6.0, 0.0);
    let points = if expanded {
        [(-3., -1.5), (0., 1.5), (3., -1.5)]
    } else {
        [(-1.5, -3.), (1.5, 0.), (-1.5, 3.)]
    };
    ui.painter().add(Shape::line(
        points.map(|(x, y)| center + vec2(x, y)).to_vec(),
        Stroke::new(1.25_f32, color),
    ));
    if response.has_focus() {
        ui.painter().rect_stroke(
            row.rect,
            5,
            Stroke::new(1.0_f32, color),
            egui::StrokeKind::Inside,
        );
    }
    if response.clicked() {
        *selection = (!expanded).then_some(id);
    }
    if expanded {
        if let Some(tokens) = profile.weekly_tokens.filter(|&n| n >= 10_000) {
            ui.small(format!("{} recorded tokens", exact(tokens.into())));
        }
        for window in limits() {
            let reset = window
                .resets_at
                .map(|at| format!(" · Resets in {}", countdown(at.saturating_sub(now))))
                .unwrap_or_default();
            ui.small(format!(
                "{} · {}% left{reset}",
                window_label(window),
                100_u16.saturating_sub(window.used_percent)
            ));
        }
        for charge in &profile.session_costs {
            ui.small(format!(
                "Session · {:.2} {}",
                charge.amount, charge.currency
            ));
        }
    }
}

fn meter(ui: &mut Ui, peak: &LimitWindow) {
    let colors = palette(ui.visuals());
    let percent = peak.used_percent.min(100);
    let fill = tone(ui, percent);
    let label = if peak.duration_mins.is_some() {
        format!("{} {percent}%", window_label(peak))
    } else {
        format!("{percent}% used")
    };
    ui.label(RichText::new(label).size(11.5).color(colors.ink));
    ui.add(
        egui::ProgressBar::new(f32::from(percent) / 100.0)
            .fill(fill)
            .desired_height(4.0),
    );
}
