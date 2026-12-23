//! What a conversation has used, and what is left of its account.
use eframe::egui::{self, RichText, Ui};
use togle_native_terminal::{theme, ui::Icon};
use togle_session::{LimitWindow, Usage};

pub(super) fn show(ui: &mut Ui, usage: &Usage) {
    let facts = facts(usage);
    if facts.is_empty() {
        return;
    }
    let colors = theme::palette(ui.visuals());
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 5.;
        let mut limits = false;
        for fact in facts {
            let (label, value) = fact.split_once(" · ").unwrap_or((&fact, ""));
            let limit = value.contains("% used");
            if limit && !limits {
                ui.add_space(8.);
                let (rect, _) = ui.allocate_exact_size(egui::vec2(13., 13.), egui::Sense::hover());
                Icon::Clock.paint(ui, rect, colors.muted);
                ui.label(
                    RichText::new("Account limits")
                        .size(11.5)
                        .color(colors.muted),
                );
                limits = true;
            } else if label == "This session" {
                let (rect, _) = ui.allocate_exact_size(egui::vec2(13., 13.), egui::Sense::hover());
                Icon::Usage.paint(ui, rect, colors.muted);
            }
            if label != "Account limit" {
                ui.label(RichText::new(label).size(11.5).color(colors.muted));
            }
            let (value, reset) = value.split_once(" · ").unwrap_or((value, ""));
            ui.label(
                RichText::new(value)
                    .font(theme::semibold(11.5))
                    .color(colors.ink),
            );
            if !reset.is_empty() {
                ui.label(
                    RichText::new(format!("· {reset}"))
                        .size(11.5)
                        .color(colors.muted),
                );
            }
        }
    });
    ui.add_space(5.);
}

fn facts(usage: &Usage) -> Vec<String> {
    let mut facts = Vec::new();
    if let Some(tokens) = usage.session_tokens {
        facts.push(format!("This session · {} tokens", count(tokens)));
    }
    if let Some(context) = &usage.context {
        if context.capacity > 0 {
            facts.push(format!(
                "Context · {} / {} tokens",
                count(context.used),
                count(context.capacity)
            ));
        } else if context.used > 0 {
            facts.push(format!("Context · {} tokens", context.used));
        }
        if let Some(cost) = &context.cost {
            let amount = amount(cost.amount);
            facts.push(format!(
                "Reported session cost · {amount} {}",
                cost.currency
            ));
        }
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |time| time.as_secs());
    let limits = [&usage.primary, &usage.secondary].into_iter().flatten();
    let current = limits.filter(|limit| limit.resets_at.is_none_or(|resets| resets > now));
    facts.extend(current.map(|window| limit(window, now)));
    facts
}

fn count(tokens: u64) -> String {
    let (unit, suffix) = match tokens {
        0..10_000 => return tokens.to_string(),
        10_000..1_000_000 => (1_000., "K"),
        1_000_000..1_000_000_000 => (1_000_000., "M"),
        _ => (1_000_000_000., "B"),
    };
    format!("{}{suffix}", (tokens as f64 / unit * 10.).round() / 10.)
}

fn limit(limit: &LimitWindow, now: u64) -> String {
    let label = match limit.duration_mins {
        Some(10_080) => "Weekly".to_owned(),
        Some(minutes) if minutes % 60 == 0 => format!("{} h", minutes / 60),
        Some(minutes) => format!("{minutes} min"),
        None => "Account limit".to_owned(),
    };
    let mut text = format!("{label} · {}% used", limit.used_percent);
    if let Some(reset) = limit.resets_at.filter(|at| *at > now) {
        let minutes = (reset - now).div_ceil(60);
        let hours = minutes / 60;
        let left = match hours {
            0 => format!("{minutes} min"),
            1..24 => format!("{hours}h {}m", minutes % 60),
            _ => format!("{}d {}h", hours / 24, hours % 24),
        };
        text.push_str(&format!(" · resets in {left}"));
    }
    text
}

pub(super) fn amount(amount: f64) -> String {
    if amount > 0.0 && amount < 0.0001 {
        return "<0.0001".into();
    }
    let precision = if amount > 0.0 && amount < 0.01 { 4 } else { 2 };
    format!("{amount:.precision$}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_details_include_only_reported_usage() {
        assert!(facts(&Usage::default()).is_empty());
        let view = Usage {
            model: Some(togle_session::agent_work::AgentModel {
                model: "gpt-6.3-astra".into(),
                effort: Some("persistent".into()),
                fast: false,
            }),
            session_tokens: Some(405_123_456),
            ..Usage::default()
        };
        assert_eq!(
            view.model.as_ref().unwrap().line(),
            "GPT 6.3 Astra · persistent"
        );
        assert_eq!(facts(&view), ["This session · 405.1M tokens"]);
        let window = LimitWindow {
            used_percent: 25,
            duration_mins: Some(10080),
            resets_at: Some(91 * 3600),
        };
        assert_eq!(limit(&window, 0), "Weekly · 25% used · resets in 3d 19h");
    }
}
