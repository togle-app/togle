//! "Check status": the sources of the Inbox or the calendar, when each one was
//! checked last, and what someone can do with its checks.
use crate::{
    pages::{
        accounts::symbol,
        jobs::check_times,
        recover::{ACCESS, BACKGROUND, Failure},
    },
    theme::Palette,
    ui::{AgentMark, Symbol},
    view::*,
};
use egui::Color32;
use taffy::prelude::{AlignItems, AlignSelf, Dimension, JustifyContent};
use togle_session::{
    Service,
    github::GithubSource,
    service_agents::{Candidate, Change, REVIEW_SECONDS, Report, State},
};

pub use crate::pages::jobs::review::CHANGED;

/// A review is good for this long.
pub const REVIEW: std::time::Duration = std::time::Duration::from_secs(REVIEW_SECONDS as u64);
pub const EXPIRED: &str = "The five-minute review expired. Check the latest details.";
/// Why someone can't change the checks of another device.
pub const ELSEWHERE: &str = "Manage this check on the device that set it up.";
pub const READING: &str = "Reading this agent’s details…";

/// What the dialog shows.
pub struct Status {
    /// "Inbox" or "Calendar".
    pub area: &'static str,
    /// The list of all sources is one press away.
    pub back: bool,
    pub body: Body,
    /// The button to the connected tools.
    pub tools: bool,
    pub foot: String,
}

pub enum Body {
    Nothing(String),
    List(Vec<Source>),
    Source(Box<Details>),
}

/// One source and what its last check brought.
#[derive(Clone)]
pub struct Source {
    pub symbol: Symbol,
    /// Such as "Email".
    pub name: String,
    /// The account and the computer, such as "Work · Desk PC".
    pub place: String,
    /// Such as "3 items · 9:14 AM".
    pub found: String,
    /// The next check, or that the last one failed.
    pub next: String,
    pub failed: bool,
}

/// How the checks of one source stand. The list and the source's own view say
/// it in their words.
#[derive(Clone, Debug)]
pub struct Standing {
    pub service: Service,
    pub account: String,
    /// The name of its computer.
    pub computer: String,
    /// When the report that is there was made.
    pub updated: Option<String>,
    /// How many items that report has.
    pub count: Option<usize>,
    /// Whether the last check failed, and when it ran if that is known.
    pub last: Option<(bool, String)>,
    pub checking: bool,
    pub next: String,
    /// The time of a check passed without one, as when the computer slept.
    pub overdue: bool,
    /// Its computer can’t be reached now.
    pub away: bool,
    /// It reads this repository through the GitHub CLI of its computer.
    pub github: Option<GithubSource>,
    /// Its agent can only read.
    pub held: bool,
}

/// The line below the sources. It promises only what holds for all of them.
pub fn foot(held: bool, zone: &str) -> String {
    let only = if held { "Checks only read. " } else { "" };
    format!("{only}Times are shown in {zone}.")
}

impl Standing {
    pub fn failed(&self) -> bool {
        self.last.as_ref().is_some_and(|(failed, _)| *failed)
    }

    pub fn source(&self) -> Source {
        let found = match (&self.updated, self.count) {
            (Some(at), Some(count)) => format!("{} · {at}", items(count)),
            (Some(at), None) => at.clone(),
            _ => "No report yet".into(),
        };
        let next = if self.away {
            "Offline".to_owned()
        } else if self.checking {
            "Checking…".into()
        } else if self.failed() {
            "Last check failed".into()
        } else {
            self.next.clone()
        };
        Source {
            symbol: symbol(self.service),
            name: self.service.label().into(),
            place: format!("{} · {}", self.account, self.computer),
            found,
            next,
            failed: self.failed() || self.overdue,
        }
    }

    pub fn facts(&self) -> Vec<(&'static str, String, bool)> {
        let updated = match (self.updated.clone(), self.count) {
            (Some(at), Some(count)) => format!("{at} · {}", items(count)),
            (Some(at), None) => at,
            (None, _) => "No report yet".into(),
        };
        let mut facts = Vec::new();
        if let Some(source) = &self.github {
            facts.push((
                "Source",
                format!("GitHub CLI · {}", source.repository),
                false,
            ));
        }
        facts.push(("Last update", updated, false));
        if self.checking {
            facts.push(("Last check", "Checking now".into(), false));
        } else if let Some((failed, at)) = &self.last {
            let words = if *failed { "Failed" } else { "Successful" };
            let words = match at.is_empty() {
                true => words.to_owned(),
                false => format!("{words} · {at}"),
            };
            facts.push(("Last check", words, *failed));
        }
        facts.push(("Next check", self.next.clone(), false));
        facts
    }

    /// Why the last report says nothing about now, and when it was made. Checks
    /// that someone paused aren’t late.
    pub fn warning(&self) -> Option<String> {
        let why = if self.away {
            format!("{} is offline.", self.computer)
        } else if self.checking {
            return None;
        } else if self.failed() {
            let source = self.github.as_ref();
            let why = source
                .and_then(|source| Some(source.trouble?.words(&source.repository, &self.computer)));
            why.unwrap_or_else(|| "The check failed.".into())
        } else if self.overdue {
            "The check is overdue.".into()
        } else {
            return None;
        };
        Some(match &self.updated {
            Some(at) => {
                let at = at.replacen("Yesterday", "yesterday", 1);
                format!(
                    "{why} The latest status isn’t verified. The report from {at} is still available."
                )
            }
            None => format!("{why} No report was published."),
        })
    }
}

fn items(count: usize) -> String {
    format!("{count} {}", if count == 1 { "item" } else { "items" })
}

pub struct Details {
    pub source: Source,
    /// A name, a value and whether it is bad news.
    pub facts: Vec<(&'static str, String, bool)>,
    pub warning: Option<String>,
    /// This phone has only summaries of the source.
    pub summary_only: bool,
    pub control: Control,
    /// The words of the button to the account's own agent.
    pub agent: Option<String>,
    pub geni: bool,
    /// How a failed check of this computer ran.
    pub failed: Option<Box<FailedCheck>>,
    /// The way to the account agent of a check that did not fail.
    pub terminal: Option<Entry>,
}

/// Where Togle keeps the conversation of a check, "Open terminal" shows it.
/// Elsewhere a sentence says why there is none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entry {
    Open(Failure),
    Without(&'static str),
}

/// What is safe to show about a failed check: no words of the CLI and nothing
/// that it read.
pub struct FailedCheck {
    pub failure: Failure,
    /// What Togle says about the run.
    pub problem: String,
    /// What the check could use.
    pub reach: &'static str,
    /// The program and the profile, such as "Codex · Work".
    pub profile: String,
    pub folder: String,
    /// Why the last press on "Open terminal" opened nothing.
    pub note: Option<String>,
    pub open: bool,
}

pub enum Control {
    /// Why nobody can change the checks here.
    Reason(String),
    /// The review is old or no longer fits.
    Stale(String),
    /// The review is being read.
    Waiting(String),
    Checks(Box<Checks>),
}

pub struct Checks {
    pub mark: AgentMark,
    /// The program and the profile, such as "Codex · Work".
    pub tool: String,
    /// Such as "Run on Desk PC · togle".
    pub run: String,
    pub reading: Option<String>,
    /// Such as "Weekdays at 9:00 AM" and the time zone. None when this agent
    /// checks only once.
    pub cadence: Option<(String, String)>,
    pub warning: Option<String>,
    pub problem: Option<String>,
    /// Whether "Check once" can be pressed.
    pub once: bool,
    /// The words of the other button and whether it can be pressed.
    pub primary: Option<(String, bool)>,
    pub hint: String,
}

impl Checks {
    /// What a computer offers for its Codex agent. `tool` names the agent and
    /// `computer` the place where it works.
    pub fn offered(
        service: Service,
        report: &Report,
        offer: &Candidate,
        tool: String,
        computer: &str,
    ) -> Self {
        let change = offer.offers();
        let words = match change {
            Change::Pause => "Pause checks",
            Change::Resume => "Resume checks",
            _ if offer.state == State::Reauthorize => "Verify again and schedule",
            _ => "Check now and schedule",
        };
        let once = "One-time checks leave the schedule unchanged.";
        Self {
            mark: AgentMark::of("codex", "Codex"),
            tool,
            run: format!("Run on {computer} · {}", report.folder),
            reading: offer
                .remaining
                .map(|left| format!("{left}% remaining · {}% reserve", report.reserve)),
            cadence: Some((check_times(service).into(), report.timezone.clone())),
            warning: (offer.state == State::Reauthorize).then(|| {
                "Setup access changed. Checks stay paused until the original connection is verified again.".into()
            }),
            problem: match offer.state {
                State::Checking => Some("This check runs now.".into()),
                _ => problem(offer, report.reading, report.reserve),
            },
            once: offer.allows(Change::CheckOnce),
            primary: Some((words.into(), offer.allows(change))),
            hint: if change == Change::Schedule {
                format!("Scheduling starts only after a successful check. {once}")
            } else {
                once.into()
            },
        }
    }
}

/// Why a Codex agent can't check now.
fn problem(offer: &Candidate, reading: bool, reserve: u16) -> Option<String> {
    if offer.ready {
        return None;
    }
    Some(match offer.remaining {
        _ if reading => "Reading the Codex allowance…".into(),
        None => "A current Codex subscription reading is required.".into(),
        Some(left) if left <= reserve => {
            format!("Wait for the Codex allowance to rise above the {reserve}% reserve.")
        }
        Some(_) => {
            "The assigned agent is busy or waiting for input. Finish that turn first.".into()
        }
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusAction {
    All,
    /// One of the sources, by its place in the list.
    Source(usize),
    Once,
    Primary,
    Refresh,
    Agent,
    Geni,
    Tools,
    Close,
    /// Opens the terminal of the account agent for this check.
    Terminal(Failure),
}

type Part<'a> = El<'a, StatusAction>;

/// `app` is the width of the whole window.
pub fn status<'a>(p: &'static Palette, page: &'a Status, app: f32) -> Dialog<'a, StatusAction> {
    let narrow = app < 740.;
    let mut body = col().align(AlignItems::STRETCH).gap(14.);
    if page.back {
        let all = format!("All {} sources", page.area);
        body = body.kid(
            btn_with(p, Look::Text, Symbol::Left, all)
                .css(|css| css.align_self = Some(AlignSelf::START))
                .on(StatusAction::All),
        );
    }
    body = body.kid(match &page.body {
        Body::Nothing(words) => para(words).px(13.).ink(p.muted),
        Body::List(rows) => list(p, rows, narrow),
        Body::Source(details) => detail(p, details, narrow),
    });
    if page.tools {
        body = body.kid(
            btn_with(p, Look::Text, Symbol::Settings, "Connected tools")
                .css(|css| css.align_self = Some(AlignSelf::START))
                .on(StatusAction::Tools),
        );
    }
    let foot = flex()
        .align(AlignItems::START)
        .gap(6.)
        .pad((12., 0., 0.))
        .border_t(1., p.line)
        .font(12., 450)
        .line(1.5)
        .ink(p.muted)
        .kids([icon(Symbol::Shield, 15.).mt(1.), text(&page.foot)]);
    Dialog {
        title: "Check status".to_owned(),
        // With the usual width, a dialog fills a narrow window.
        width: if narrow { 478. } else { 522. },
        body: body.kid(foot),
        footer: Vec::new(),
        close: StatusAction::Close,
    }
}

/// The name of a source with its account and computer.
fn name<'a>(p: &'static Palette, source: &'a Source, icons: bool) -> Part<'a> {
    let tile = flex()
        .center()
        .square(34.)
        .fixed()
        .radius(10.)
        .fill(p.tint)
        .ink(p.accent)
        .kid(icon(source.symbol, 19.));
    let place = text(&source.place)
        .font(if icons { 12. } else { 11. }, 450)
        .line(1.5)
        .ink(p.muted);
    row().gap(9.).grow().min_w(0.).kid_if(icons, || tile).kid(
        block()
            .grow()
            .kids([text(&source.name).px(14.).weight(610).ink(p.ink), place]),
    )
}

fn list<'a>(p: &'static Palette, rows: &'a [Source], narrow: bool) -> Part<'a> {
    let small = |words: &'a str, ink: Color32| text(words).font(12., 450).line(1.5).ink(ink);
    let entries = rows.iter().enumerate().map(|(index, source)| {
        let next = if source.failed { p.warn } else { p.muted };
        let times = block()
            .fixed()
            .text_align(egui::Align::Max)
            .when(narrow, |el| el.max_w_part(0.46))
            .kids([small(&source.found, p.muted), small(&source.next, next)]);
        press(p)
            .css(|css| css.justify_self = Some(AlignSelf::STRETCH))
            .justify(JustifyContent::FLEX_START)
            .gap(if narrow { 5. } else { 8. })
            .pad(if narrow { (11., 8.) } else { (13., 12.) })
            .radius(12.)
            .border(1., p.line)
            .fill(p.paper)
            .hover(|skin| {
                skin.fill(p.raised).edge(p.border);
            })
            .kids([
                name(p, source, !narrow),
                times,
                icon(Symbol::Right, 15.).ink(p.muted),
            ])
            .label(format!(
                "{} {} check status. {}. {}",
                source.place, source.name, source.found, source.next
            ))
            .on(StatusAction::Source(index))
    });
    let intro = para("Select a source to review its latest update and check schedule.")
        .px(13.)
        .ink(p.muted);
    col()
        .align(AlignItems::STRETCH)
        .gap(12.)
        .kid(intro)
        .kids(entries)
}

fn warned<'a>(p: &'static Palette, words: impl Into<String>) -> Part<'a> {
    text(words)
        .px(13.)
        .line(1.55)
        .pad(12.)
        .radius(9.)
        .fill(p.warn_bg)
        .ink(p.warn)
}

fn detail<'a>(p: &'static Palette, details: &'a Details, narrow: bool) -> Part<'a> {
    let facts = details.facts.iter().map(|(fact, value, bad)| {
        row().gap(12.).px(13.).kids([
            text(*fact).ink(p.muted).fixed(),
            text(value)
                .grow()
                .min_w(0.)
                .weight(540)
                .ink(if *bad { p.warn } else { p.ink })
                .text_align(egui::Align::Max),
        ])
    });
    let facts = col()
        .align(AlignItems::STRETCH)
        .gap(7.)
        .pad((13., 14.))
        .radius(12.)
        .border(1., p.line)
        .fill(p.paper)
        .kids(facts);
    let mut all = col()
        .align(AlignItems::STRETCH)
        .gap(12.)
        .kid(name(p, &details.source, true))
        .kid(facts)
        .maybe(details.warning.as_ref().map(|words| warned(p, words)))
        .kid_if(details.summary_only, || {
            para("This phone has summary access. Private conversations stay on the host.")
                .px(13.)
                .ink(p.muted)
        });
    all = all.kid(match &details.control {
        Control::Reason(words) => warned(p, words),
        Control::Stale(words) => flex()
            .wrap()
            .align(AlignItems::CENTER)
            .gap(4.)
            .pad(12.)
            .radius(9.)
            .fill(p.warn_bg)
            .kids([
                text(words).px(13.).line(1.55).ink(p.warn),
                btn(p, Look::Text, "Refresh review")
                    .ink(p.warn)
                    .on(StatusAction::Refresh),
            ]),
        Control::Waiting(words) => para(words).px(13.).ink(p.muted),
        Control::Checks(checks) => controls(p, checks, narrow),
    });
    all = all.maybe(details.failed.as_ref().map(|one| ran(p, one)));
    // These are as wide as the box around them, with their words in the middle.
    let link = |symbol, words: &str, action| btn_with(p, Look::Text, symbol, words).on(action);
    all = all.maybe(details.terminal.map(|entry| match entry {
        Entry::Open(check) => link(
            Symbol::Terminal,
            "Open terminal",
            StatusAction::Terminal(check),
        ),
        Entry::Without(words) => para(words).px(12.).line(1.5).ink(p.muted),
    }));
    all.maybe(
        details
            .agent
            .as_ref()
            .map(|words| link(Symbol::Bot, words, StatusAction::Agent)),
    )
    .kid_if(details.geni, || {
        link(Symbol::GeniSpark, "Manage with Geni", StatusAction::Geni)
    })
}

/// How the failed check ran, and the way to a terminal.
fn ran<'a>(p: &'static Palette, one: &'a FailedCheck) -> Part<'a> {
    let quiet = |words: &str| para(words.to_owned()).px(12.).line(1.5).ink(p.muted);
    let fact = |name: &str, value: &str| {
        row().gap(12.).px(13.).kids([
            text(name.to_owned()).ink(p.muted).fixed(),
            text(value.to_owned()).ink(p.ink).grow(),
        ])
    };
    let open = btn(p, Look::Soft, "Open terminal")
        .disabled(!one.open)
        .on(StatusAction::Terminal(one.failure));
    col()
        .align(AlignItems::STRETCH)
        .gap(9.)
        .kid(warned(p, &one.problem))
        .maybe(one.note.as_deref().map(quiet))
        .kid(fact("Profile", &one.profile))
        .kid(fact("Folder", &one.folder))
        .kid(quiet(BACKGROUND))
        .kid(quiet(ACCESS))
        .kid(quiet(one.reach))
        .kid(open)
}

fn controls<'a>(p: &'static Palette, checks: &'a Checks, narrow: bool) -> Part<'a> {
    let small = |words: &'a str| text(words).font(12., 450).line(1.5).ink(p.muted);
    let worker = col()
        .align(AlignItems::STRETCH)
        .gap(3.)
        .pad((13., 14.))
        .radius(12.)
        .border(1., p.line)
        .fill(p.field)
        .line(1.5)
        .kid(row().kids([
            tool_mark(p, checks.mark, 17.),
            text(&checks.tool).font(13., 580).ink(p.ink),
        ]))
        .kid(small(&checks.run))
        .maybe(checks.reading.as_deref().map(small));
    let cadence = match &checks.cadence {
        Some((when, zone)) => rich([
            span(when).weight(610).ink(p.ink),
            span(format!(" · {zone}")),
        ])
        .px(13.)
        .line(1.6)
        .ink(p.muted),
        None => para("One-time checks only. Recurring checks require a Codex subscription.")
            .px(13.)
            .ink(p.muted),
    };
    // Each one is as wide as its words, and they share the rest of the line.
    let wide = |el: Part<'a>| {
        el.grow()
            .min_h(36.)
            .css(|css| css.flex_basis = Dimension::auto())
    };
    let once = btn(
        p,
        if checks.cadence.is_some() {
            Look::Outline
        } else {
            Look::Primary
        },
        "Check once",
    )
    .disabled(!checks.once)
    .on(StatusAction::Once);
    let primary = checks.primary.as_ref().map(|(words, ready)| {
        let look = if words == "Pause checks" {
            Look::Soft
        } else {
            Look::Primary
        };
        wide(btn(p, look, words))
            .disabled(!ready)
            .on(StatusAction::Primary)
    });
    let operations = if narrow {
        col().align(AlignItems::STRETCH).gap(9.)
    } else {
        row().wrap()
    };
    col()
        .align(AlignItems::STRETCH)
        .gap(12.)
        .kid(worker)
        .kid(cadence)
        .maybe(checks.warning.as_ref().map(|words| warned(p, words)))
        .maybe(checks.problem.as_ref().map(|words| warned(p, words)))
        .kid(operations.kid(wide(once)).maybe(primary))
        .kid(small(&checks.hint))
}

#[cfg(test)]
mod tests {
    use super::*;
    use togle_session::github::Trouble;

    fn work() -> Standing {
        Standing {
            service: Service::Github,
            account: "Work".into(),
            computer: "Studio PC".into(),
            updated: Some("9:00 AM".into()),
            count: Some(2),
            last: Some((false, "9:00 AM".into())),
            checking: false,
            next: "Tomorrow at 9:00 AM".into(),
            overdue: false,
            away: false,
            github: None,
            held: true,
        }
    }

    #[test]
    fn an_old_report_says_that_nothing_verified_it_since() {
        assert_eq!(work().warning(), None);
        let rest = "The latest status isn’t verified. The report from 9:00 AM is still available.";
        let failed = Standing {
            last: Some((true, "9:30 AM".into())),
            ..work()
        };
        assert_eq!(failed.warning(), Some(format!("The check failed. {rest}")));
        let overdue = Standing {
            overdue: true,
            next: "Overdue · 9:30 AM".into(),
            ..work()
        };
        let words = format!("The check is overdue. {rest}");
        assert_eq!(overdue.warning(), Some(words));
        let row = overdue.source();
        assert!(row.failed && row.next == "Overdue · 9:30 AM" && row.found == "2 items · 9:00 AM");
        // The computer that sleeps answers nobody.
        let away = Standing {
            away: true,
            updated: Some("Yesterday 9:00 AM".into()),
            ..overdue.clone()
        };
        assert_eq!(away.source().next, "Offline");
        assert_eq!(
            away.warning().as_deref(),
            Some(
                "Studio PC is offline. The latest status isn’t verified. The report from yesterday 9:00 AM is still available."
            )
        );
        // The check that runs now answers it.
        let checking = Standing {
            checking: true,
            ..overdue
        };
        assert_eq!(checking.warning(), None);
    }

    #[test]
    fn a_failed_look_through_github_cli_says_why() {
        for trouble in Trouble::ALL {
            let failed = Standing {
                last: Some((true, "9:30 AM".into())),
                github: Some(GithubSource {
                    repository: "acme/app".into(),
                    trouble: Some(trouble),
                }),
                ..work()
            };
            let why = trouble.words("acme/app", "Studio PC");
            let words = format!(
                "{why} The latest status isn’t verified. The report from 9:00 AM is still available."
            );
            assert_eq!(failed.warning(), Some(words));
            let source = ("Source", "GitHub CLI · acme/app".to_owned(), false);
            assert_eq!(failed.facts()[0], source);
            // A look that went well says nothing of an earlier one.
            let good = Standing {
                last: Some((false, "9:30 AM".into())),
                ..failed
            };
            assert_eq!(good.warning(), None);
        }
    }

    #[test]
    fn nothing_is_said_about_a_report_that_never_came() {
        let away = Standing {
            away: true,
            updated: None,
            count: None,
            last: None,
            ..work()
        };
        let words = "Studio PC is offline. No report was published.";
        assert_eq!(away.warning().as_deref(), Some(words));
        assert_eq!(away.source().found, "No report yet");
    }
}
