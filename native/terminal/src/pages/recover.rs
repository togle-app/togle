//! A check on this computer that did not reach its account, and what someone
//! can do about it from the page that says so. A check runs in the background,
//! so no terminal is left from it. "Open terminal" starts a new one with the
//! same profile and folder, and "Retry" runs the check once more.

use crate::{theme::Palette, view::*};
use taffy::prelude::AlignItems;
use togle_session::{Provider, Service};

/// Why there is no terminal to go back to, and what "Open terminal" does.
pub const BACKGROUND: &str = "This check ran in the background without a terminal. Open terminal starts a new one with the same profile and folder, and Togle types nothing in it.";
/// What a check says while it runs again.
pub const CHECKING: &str = "Checking…";

/// What the CLI of a check could use. A terminal in the same profile can use
/// more, so a connection that works there can be out of reach of a check.
pub fn reach(provider: Provider, github: bool) -> &'static str {
    if github {
        return "The check read the repository through GitHub CLI.";
    }
    match provider {
        Provider::Codex => {
            "A check can only use the read tools of the MCP servers in this profile’s Codex settings. Codex apps, plugins and project settings are off. A terminal can use those, so a connection that works there may still be unavailable to a check."
        }
        Provider::Claude => {
            "A check can only use the read tools of the MCP servers that this profile’s settings list for this folder, and of known claude.ai connectors. Servers from plugins or from the folder’s .mcp.json are off. A terminal can use those, so a connection that works there may still be unavailable to a check."
        }
        Provider::Hermes => "A check can only use the MCP servers in this profile’s settings.",
    }
}

/// Whether the check can run now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Retry {
    Ready,
    /// It runs now.
    Checking,
    /// The computer does not answer, or another change of the check waits.
    Blocked,
    /// The account changed, so a new connection comes first.
    Never,
}

/// The failure that someone saw. A press carries it, so that nothing opens or
/// runs for a failure that is over or for another check.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Failure {
    /// The schedule of the check.
    pub job: u64,
    /// The run that failed.
    pub run: u64,
    /// The account and the service that it reads.
    pub source: u64,
    /// The CLI profile and the folder that it uses.
    pub setup: u64,
}

/// One failed check of this computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recovery {
    pub failure: Failure,
    pub account: String,
    pub service: Service,
    /// What the last check said, in Togle's words.
    pub problem: String,
    /// Why the last press did nothing.
    pub note: Option<String>,
    /// A terminal can open for it now.
    pub open: bool,
    pub retry: Retry,
}

/// What someone presses on a failed check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Terminal,
    Retry,
    /// Shows how the check ran.
    Details,
}

impl Recovery {
    /// "Personal · Email"
    pub fn name(&self) -> String {
        format!("{} · {}", self.account, self.service.label())
    }
}

/// The buttons of one failed check.
pub fn buttons<'a, A: Clone + 'a>(
    p: &'static Palette,
    one: &Recovery,
    on: impl Fn(Step, Failure) -> A,
) -> El<'a, A> {
    let small = |look, words: &str, what: &str| {
        btn(p, look, words)
            .px(12.)
            .pad((7., 9.))
            .label(format!("{words} {what} {}", one.name()))
    };
    let failure = one.failure;
    let retry = match one.retry {
        Retry::Never => None,
        Retry::Checking => Some(
            small(Look::Soft, CHECKING, "for")
                .disabled(true)
                .on(on(Step::Retry, failure)),
        ),
        state => Some(
            small(Look::Soft, "Retry", "the check of")
                .disabled(state == Retry::Blocked)
                .on(on(Step::Retry, failure)),
        ),
    };
    let open = small(Look::Soft, "Open terminal", "for")
        .disabled(!one.open)
        .on(on(Step::Terminal, failure));
    let details = small(Look::Text, "Details", "of").on(on(Step::Details, failure));
    let buttons = row().wrap().gap(7.).kid(open).maybe(retry).kid(details);
    let note = one.note.clone();
    let note = note.map(|words| para(words).px(12.).line(1.45).ink(p.muted));
    col()
        .align(AlignItems::STRETCH)
        .gap(6.)
        .maybe(note)
        .kid(buttons)
}

/// The name of the account, what went wrong and the buttons.
pub fn card<'a, A: Clone + 'a>(
    p: &'static Palette,
    one: &Recovery,
    on: impl Fn(Step, Failure) -> A,
) -> El<'a, A> {
    col()
        .align(AlignItems::STRETCH)
        .gap(8.)
        .pad(13.)
        .radius(11.)
        .fill(p.paper)
        .border(1., p.line)
        .kid(text(one.name()).font(13., 610).ink(p.ink))
        .kid(para(one.problem.clone()).px(13.).line(1.55).ink(p.warn))
        .kid(buttons(p, one, on))
}
