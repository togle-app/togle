//! Shared desktop and phone presentation of the host's opt-in agent readings.
//! Keep a device's limits separate even when several profiles share its name.
use togle_session::{AgentUsage, LimitWindow, SessionCost};
mod line;
pub use line::usage_line;

#[derive(Clone, Copy)]
pub enum UsageReading<'a> {
    Loading,
    Private,
    Unavailable,
    /// The device does not answer this phone.
    Offline,
    Report(&'a AgentUsage),
}

pub fn exact(tokens: u128) -> String {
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
pub fn current<'a>(
    limits: impl Iterator<Item = &'a LimitWindow>,
    now: u64,
) -> Vec<&'a LimitWindow> {
    let counts = |window: &&LimitWindow| window.resets_at.is_none_or(|at| at > now);
    let mut limits: Vec<_> = limits.filter(counts).collect();
    limits.sort_by_key(|window| window.duration_mins.filter(|&n| n > 0).unwrap_or(u32::MAX));
    limits
}

pub fn money(cost: &SessionCost) -> String {
    let SessionCost { amount, currency } = cost;
    if *amount > 0. && *amount < 0.0001 {
        return format!("<0.0001 {currency}");
    }
    let digits = if *amount > 0. && *amount < 0.01 { 4 } else { 2 };
    format!("{amount:.digits$} {currency}")
}

pub fn window_label(window: &LimitWindow) -> String {
    match window.duration_mins {
        Some(10_080) => "Weekly".into(),
        Some(1_440) => "Daily".into(),
        Some(0) | None => "Account limit".into(),
        Some(n) if n % 60 == 0 => format!("{}-hour", n / 60),
        Some(n) => format!("{n}-minute"),
    }
}

pub fn countdown(seconds: u64) -> String {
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
