//! A session has one primary action (its CLI when available) and one focus target.
//! The full title and status stay available even when the visual label is shortened.
use togle_session::Provider;

/// Older hosts may omit the provider on a saved conversation. A project
/// shell is never an agent, even when the host permits terminal access.
pub fn is_agent_report(program: &str, can_read: bool) -> bool {
    let program = program.trim();
    !program.eq_ignore_ascii_case("terminal") && (!program.is_empty() || can_read)
}

pub fn provider_for(program: &str) -> Option<Provider> {
    match program.to_ascii_lowercase().as_str() {
        "claude" | "claude-code" | "claude code" => Some(Provider::Claude),
        "codex" => Some(Provider::Codex),
        "hermes" => Some(Provider::Hermes),
        "grok" | "grok-build" | "grok build" => Some(Provider::Grok),
        "agy" | "antigravity" | "antigravity-cli" | "antigravity cli" => {
            Some(Provider::Antigravity)
        }
        _ => None,
    }
}

/// Use only where the provider is already visible alongside the title.
/// Leave the stored title and the accessible name of the agent intact.
pub fn title_without_provider(title: &str, provider: Option<Provider>) -> &str {
    match (title.rsplit_once(" · "), provider) {
        (Some((name, suffix)), Some(p)) if !name.trim().is_empty() && suffix == p.label() => name,
        _ => title,
    }
}

/// An explicit account label can contain separator characters. Keep it
/// intact and avoid repeating a label that already serves as the title.
pub fn account_badge<'a>(
    name: Option<&'a str>,
    title: &str,
    provider: Option<Provider>,
) -> Option<&'a str> {
    let provider = provider?;
    name.filter(|value| {
        !value.trim().is_empty()
            && *value != provider.label()
            && *value != title_without_provider(title, Some(provider))
    })
}

pub fn agent_caption(provider: Provider, name: Option<&str>) -> String {
    if let Some(name) = name.filter(|name| !name.trim().is_empty() && *name != provider.label()) {
        format!("{} · {name}", provider.label())
    } else {
        provider.label().to_owned()
    }
}

pub fn age(updated: u64, now: u64) -> String {
    if updated == 0 || updated > now.saturating_add(60_000) {
        return String::new();
    }
    match now.saturating_sub(updated) / 60_000 {
        0 => "now".into(),
        m @ 1..60 => format!("{m}m ago"),
        m @ 60..1440 => format!("{}h ago", m / 60),
        m => format!("{}d ago", m / 1440),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_profile_label_is_whole_and_is_never_inferred_from_a_title() {
        let provider = Some(Provider::Claude);
        let name = Some("Design · Team");
        assert_eq!(account_badge(name, "Release", provider), name);
        assert_eq!(
            account_badge(name, "Design · Team · Claude Code", provider),
            None
        );
        assert_eq!(account_badge(None, "Design · Team", provider), None);
        assert_eq!(
            agent_caption(Provider::Claude, name),
            "Claude Code · Design · Team"
        );
    }

    #[test]
    fn provider_badge_only_replaces_its_exact_suffix() {
        let provider = Some(Provider::Claude);
        let title = "My project · Work · Claude Code";
        assert_eq!(title_without_provider(title, provider), "My project · Work");
        for keep in [
            "Claude Code",
            " · Claude Code",
            "My project · Codex",
            "Claude Code notes",
        ] {
            assert_eq!(title_without_provider(keep, provider), keep);
        }
        assert_eq!(title_without_provider(title, None), title);
    }

    #[test]
    fn providers_and_age_match_the_same_session_across_hosts() {
        assert_eq!(provider_for("Claude Code"), provider_for("claude"));
        assert_eq!(provider_for("HERMES"), Some(Provider::Hermes));
        assert!(provider_for("terminal").is_none());
        assert_eq!(age(0, 30_000), "");
        assert_eq!(age(1_000, 60_000), "now");
        assert_eq!(age(10, 120_010), "2m ago");
        assert_eq!(age(10, 86_400_010), "1d ago");
    }
}
