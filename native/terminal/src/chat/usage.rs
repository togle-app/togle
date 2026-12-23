//! What a conversation has used, and what is left of its account.
use eframe::egui::Ui;
use togle_session::{LimitWindow, Usage};

pub(super) fn show(ui: &mut Ui, usage: &Usage) {
    let facts = facts(usage);
    if facts.is_empty() {
        return;
    }
    ui.horizontal_wrapped(|ui| {
        for fact in facts {
            ui.small(fact);
        }
    });
}

fn facts(usage: &Usage) -> Vec<String> {
    let mut facts = Vec::new();
    if let Some(tokens) = usage.session_tokens {
        facts.push(format!("This session · {tokens} tokens"));
    }
    if let Some(context) = &usage.context {
        if context.capacity > 0 {
            facts.push(format!(
                "Context · {} / {} tokens",
                context.used, context.capacity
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
    facts.extend(current.map(limit));
    facts
}

fn limit(limit: &LimitWindow) -> String {
    let label = match limit.duration_mins {
        Some(10_080) => "Weekly".to_owned(),
        Some(minutes) if minutes % 60 == 0 => format!("{} h", minutes / 60),
        Some(minutes) => format!("{minutes} min"),
        None => "Account limit".to_owned(),
    };
    format!("{label} · {}% used", limit.used_percent)
}

pub(super) fn amount(amount: f64) -> String {
    if amount > 0.0 && amount < 0.0001 {
        return "<0.0001".into();
    }
    let precision = if amount > 0.0 && amount < 0.01 { 4 } else { 2 };
    format!("{amount:.precision$}")
}
