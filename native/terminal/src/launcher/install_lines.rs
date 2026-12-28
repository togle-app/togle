//! What a computer without any agent can run to get one, as the makers'
//! own pages give it.
use togle_session::Provider;

struct Install {
    provider: Provider,
    windows: &'static str,
    unix: &'static str,
    page: &'static str,
}

const INSTALLS: [Install; 3] = [
    Install {
        provider: Provider::Claude,
        windows: "irm https://claude.ai/install.ps1 | iex",
        unix: "curl -fsSL https://claude.ai/install.sh | bash",
        page: "https://code.claude.com/docs/en/setup",
    },
    Install {
        provider: Provider::Codex,
        windows: "powershell -ExecutionPolicy ByPass -c \"irm https://chatgpt.com/codex/install.ps1 | iex\"",
        unix: "curl -fsSL https://chatgpt.com/codex/install.sh | sh",
        page: "https://github.com/openai/codex",
    },
    Install {
        provider: Provider::Hermes,
        windows: "iex (irm https://hermes-agent.nousresearch.com/install.ps1)",
        unix: "curl -fsSL https://hermes-agent.nousresearch.com/install.sh | bash",
        page: "https://github.com/NousResearch/hermes-agent",
    },
];

impl Install {
    const fn line(&self) -> &'static str {
        if cfg!(windows) {
            self.windows
        } else {
            self.unix
        }
    }
}

/// The line that installs an agent, and the page of its maker about it.
pub(super) fn line(provider: Provider) -> Option<(&'static str, &'static str)> {
    let install = INSTALLS.iter().find(|row| row.provider == provider)?;
    Some((install.line(), install.page))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_provider_has_a_line_and_the_page_of_its_maker() {
        for provider in [Provider::Codex, Provider::Claude, Provider::Hermes] {
            let install = INSTALLS
                .iter()
                .find(|row| row.provider == provider)
                .unwrap();
            assert!(install.page.starts_with("https://"));
            for line in [install.windows, install.unix] {
                assert!(line.contains("https://") && !line.contains(['\n', '\r']));
            }
        }
    }
}
