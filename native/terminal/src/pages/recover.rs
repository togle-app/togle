//! A check on this computer that did not reach its account, and what someone
//! can do about it from the page that says so. A check runs in the background.
//! "Open terminal" shows the account agent of that check, "Retry" runs the
//! check once more, and a connected app with several accounts asks here which
//! one the check reads.

use crate::{theme::Palette, view::*};
use taffy::prelude::AlignItems;
use togle_session::{Provider, Service};

/// Why there is no terminal to go back to, and what "Open terminal" does.
pub const BACKGROUND: &str = "This check ran in the background. Where Togle keeps its conversation, Open terminal shows it with the same CLI profile and with mail and calendar tools off.";
/// What Togle can't hold to, which someone should know.
pub const ACCESS: &str = "Changing permissions in that terminal, or resuming its conversation outside Togle, can give it more access.";
/// What a check says while it runs again.
pub const CHECKING: &str = "Checking…";
/// The same as [`BACKGROUND`] where Togle keeps no conversation to show.
const RAN: &str = "This check ran in the background.";

/// What the CLI of a check could use. A terminal in the same profile can use
/// more, so a connection that works there can be out of reach of a check.
pub fn reach(provider: Provider, github: bool) -> &'static str {
    if github {
        return "The check read the repository through GitHub CLI.";
    }
    match provider {
        Provider::Codex => {
            "A check uses the read tools of the MCP servers in this profile’s Codex settings. For mail or a calendar without such a server, Togle reads the profile’s Gmail or Google Calendar app itself. Plugins and project settings are off. An ordinary session can use more, so a connection that works there may still be unavailable to a check."
        }
        Provider::Claude => {
            "A check can only use the read tools of the MCP servers that this profile’s settings list for this folder, and of known claude.ai connectors. Servers from plugins or from the folder’s .mcp.json are off. An ordinary session can use those, so a connection that works there may still be unavailable to a check."
        }
        Provider::Hermes => "A check can only use the MCP servers in this profile’s settings.",
        Provider::Grok | Provider::Antigravity => "This agent works in interactive sessions.",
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
    /// Togle keeps a conversation of this account, so a terminal can show it.
    pub terminal: bool,
    /// The terminal can open now.
    pub open: bool,
    pub retry: Retry,
    /// The check waits until the person says which account it reads.
    pub choose: Option<Choose>,
}

/// The accounts of a connected app. None of them is picked for the person.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choose {
    /// What the CLI saves of what a check reads, when it saves it.
    pub keeps: Option<&'static str>,
    /// A number for each one, and its address.
    pub choices: Vec<(u64, String)>,
    /// A press counts now.
    pub ready: bool,
}

/// What someone presses on a failed check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Terminal,
    Retry,
    /// The check reads the account with this number.
    Choose(u64),
    /// Shows how the check ran.
    Details,
}

impl Recovery {
    /// "Personal · Email"
    pub fn name(&self) -> String {
        format!("{} · {}", self.account, self.service.label())
    }

    /// What the person has to do while the check waits for their choice.
    pub fn pick(&self) -> Option<&'static str> {
        self.choose.as_ref()?;
        Some(match self.service {
            Service::Email => "Choose a mailbox",
            Service::Calendar => "Choose a calendar",
            _ => "Choose an account",
        })
    }
}

/// The words over a page or a list that has nothing but these checks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Heading {
    pub title: &'static str,
    /// Under the title on the page.
    pub page: &'static str,
    /// Under the title in the list beside it.
    pub list: &'static str,
}

/// What stands in the place of "unavailable" where nothing failed: each check
/// waits until the person picks its account, or runs now.
pub fn waiting(recover: &[Recovery]) -> Option<Heading> {
    if recover.is_empty() {
        return None;
    }
    let mut idle = recover.iter().filter(|one| one.retry != Retry::Checking);
    let Some(first) = idle.next() else {
        let words = "New messages show here after the check.";
        return Some(Heading {
            title: "Checking your accounts",
            page: words,
            list: words,
        });
    };
    let title = idle.try_fold(first.pick()?, |title, one| {
        let next = one.pick()?;
        Some(if next == title {
            title
        } else {
            "Choose an account"
        })
    })?;
    Some(Heading {
        title,
        page: "Togle reads only the one that you pick.",
        list: "Pick one to run the check.",
    })
}

/// What to do about checks that failed, from the buttons that they show.
pub fn ways(recover: &[Recovery]) -> &'static str {
    let terminal = recover.iter().any(|one| one.terminal);
    let again = |one: &Recovery| one.choose.is_none() && one.retry != Retry::Never;
    match (terminal, recover.iter().any(again)) {
        (true, true) => "Open a terminal or retry the check.",
        (false, true) => "Retry the check.",
        (true, false) => "Open a terminal to look at the check.",
        (false, false) => "Details shows what happened.",
    }
}

/// Why there is no terminal to go back to, and where there is one.
pub fn behind(recover: &[Recovery]) -> &'static str {
    match recover.iter().any(|one| one.terminal) {
        true => BACKGROUND,
        false => RAN,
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
    let keeps = one.choose.as_ref().and_then(|choose| choose.keeps);
    let keeps = keeps.map(|words| para(words).px(12.).line(1.45).ink(p.muted));
    let choices = one.choose.as_ref().map(|choose| {
        let choices = choose.choices.iter().map(|(number, name)| {
            btn(p, Look::Soft, format!("Use {name}"))
                .px(12.)
                .pad((7., 9.))
                .label(format!("Use {name} for {}", one.name()))
                .disabled(!choose.ready)
                .on(on(Step::Choose(*number), failure))
        });
        row().wrap().gap(7.).kids(choices)
    });
    let retry = match one.retry {
        _ if choices.is_some() => None,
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
    let open = one.terminal.then(|| {
        small(Look::Soft, "Open terminal", "for")
            .disabled(!one.open)
            .on(on(Step::Terminal, failure))
    });
    let details = small(Look::Text, "Details", "of").on(on(Step::Details, failure));
    let buttons = row().wrap().gap(7.).maybe(open).maybe(retry).kid(details);
    let note = one.note.clone();
    let note = note.map(|words| para(words).px(12.).line(1.45).ink(p.muted));
    col()
        .align(AlignItems::STRETCH)
        .gap(6.)
        .maybe(note)
        .maybe(keeps)
        .maybe(choices)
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
