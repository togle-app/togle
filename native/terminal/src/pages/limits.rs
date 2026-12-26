//! What an agent gets in a check that nobody watches. Every setup shows it
//! before the first check.
use crate::{
    pages::route::{note, warning},
    theme::Palette,
    ui::Symbol,
    view::{El, col, small},
};
use taffy::prelude::AlignItems;
use togle_session::{
    Provider, Service,
    github::ABOUT,
    reading::{Hold, OLDER, hold, promise, tools},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Limits {
    pub words: String,
    /// It can only read.
    pub held: bool,
    /// Each service with the tools that the agent may use there.
    pub tools: Vec<(&'static str, String)>,
}

impl Limits {
    /// `limited` is whether the host of the check limits its agents. One that
    /// runs since before an update may not.
    pub fn of(
        provider: Provider,
        services: impl IntoIterator<Item = Service>,
        limited: bool,
    ) -> Self {
        let held = limited && hold(provider) == Hold::Tools;
        let services = services.into_iter().filter(|_| held);
        Self {
            words: if limited { promise(provider) } else { OLDER }.to_owned(),
            held,
            tools: services
                .map(|service| (service.label(), tools(service).join(", ")))
                .collect(),
        }
    }

    /// Of a check that Togle reads through GitHub CLI.
    pub fn through_github() -> Self {
        Self {
            words: ABOUT.to_owned(),
            held: true,
            tools: Vec::new(),
        }
    }

    /// Everything as plain lines.
    pub fn lines(&self) -> Vec<String> {
        let tools = self.tools.iter();
        let tools = tools.map(|(service, tools)| format!("{service} tools: {tools}"));
        std::iter::once(self.words.clone()).chain(tools).collect()
    }
}

pub fn limits<'a, A: 'a>(p: &'static Palette, limits: &Limits) -> El<'a, A> {
    if !limits.held {
        return warning(p, &limits.words);
    }
    let mut lines = limits.lines().into_iter();
    let words = lines.next().unwrap_or_default();
    col()
        .align(AlignItems::STRETCH)
        .gap(6.)
        .kid(note(p, Symbol::Shield, words))
        .kids(lines.map(|line| small(p, line).px(11.5).pad((0., 0., 0., 26.))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_setup_names_each_tool_or_says_that_nothing_limits_the_agent() {
        let services = [Service::Email, Service::Calendar];
        for provider in [Provider::Codex, Provider::Claude] {
            let limits = Limits::of(provider, services, true);
            let lines = limits.lines();
            assert!(limits.held && lines.len() == 3);
            assert!(lines[1].starts_with("Email tools: search_threads, "));
            assert!(!lines[1].contains("send"));
        }
        let hermes = Limits::of(Provider::Hermes, services, true);
        assert!(!hermes.held && hermes.lines() == [promise(Provider::Hermes)]);
        let older = Limits::of(Provider::Codex, services, false);
        assert!(!older.held && older.lines() == [OLDER]);
    }
}
