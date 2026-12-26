//! The compact notice in place of a reply editor. Phone and desktop share
//! the same saved-conversation action. Only the host can offer it.
use super::{
    Density, Symbol,
    banner::{BannerButton, place, warning},
    page::SmallStyle,
};
use crate::view::{self, block, icon, row, small, strong, text};
use egui::{Color32, Ui};
use taffy::prelude::AlignItems;
use togle_session::TerminalNeed;

#[derive(Clone, Copy, Debug)]
pub struct ReplyNotice<'a> {
    pub symbol: Symbol,
    pub title: &'a str,
    pub detail: &'a str,
    /// Why the last try did not work.
    pub problem: Option<&'a str>,
}

impl ReplyNotice<'_> {
    /// Returns the action of the button that was pressed.
    pub fn show<T>(self, ui: &mut Ui, buttons: Vec<BannerButton<'_, T>>) -> Option<T> {
        let p = view::colors(ui);
        let presses = buttons.into_iter().map(|button| button.draw(p));
        let presses: Vec<_> = presses.collect();
        let words = block()
            .grow()
            .kid(strong(p, self.title).px(13.5).line(1.4))
            .kid_if(!self.detail.is_empty(), || {
                small(p, self.detail).line(1.5).mt(3.)
            })
            .maybe(
                self.problem
                    .map(|problem| small(p, problem).line(1.5).ink(p.danger).mt(5.)),
            )
            .kid_if(!presses.is_empty(), || {
                row().wrap().gap(8.).mt(9.).kids(presses)
            });
        let card = row()
            .align(AlignItems::START)
            .gap(12.)
            .pad((12., 14.))
            .radius(12.)
            .border(1., p.line)
            .fill(p.raised)
            .kids([icon(self.symbol, 18.).ink(p.muted).mt(1.), words]);
        place(ui, "reply-notice", card)
    }
}

/// The mark of the computer that a conversation is on.
pub fn host_symbol(server: bool) -> Symbol {
    if server {
        Symbol::Server
    } else {
        Symbol::Monitor
    }
}

pub struct ChatHost<'a> {
    pub name: &'a str,
    pub server: bool,
    pub codex: bool,
    /// The agent runs there without a window.
    pub background: Option<Background>,
}

/// What an agent without a window does now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Background {
    Runs,
    Waits,
}

/// Whether a saved conversation can open again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reopen {
    Offered,
    /// Something else must end first.
    Waits,
    /// It is on its way.
    Running,
}

/// Offers to open a saved conversation again. `problem` says why the last try
/// did not.
pub fn continue_session(
    ui: &mut Ui,
    host: Option<ChatHost<'_>>,
    reopen: Reopen,
    problem: Option<&str>,
) -> bool {
    let symbol = host_symbol(host.as_ref().is_some_and(|host| host.server));
    let background = host.as_ref().and_then(|host| host.background);
    let title = match background {
        None => "Saved conversation",
        Some(Background::Runs) => "Runs in the background",
        Some(Background::Waits) => "Waits for you in the background",
    };
    let (detail, label) = match host {
        Some(host) if background.is_some() => (
            format!("Open this session on {} to reply here.", host.name),
            "Open session",
        ),
        Some(host) if !(host.server && host.codex) => (
            format!("Continue this session on {} to reply here.", host.name),
            "Continue session",
        ),
        _ => (
            "Reopen this conversation in Chat and Terminal.".to_owned(),
            "Continue",
        ),
    };
    let label = match reopen {
        Reopen::Running => "Opening…",
        Reopen::Offered | Reopen::Waits => label,
    };
    let button = BannerButton {
        label,
        style: SmallStyle::Plain,
        enabled: reopen == Reopen::Offered,
        action: (),
    };
    let notice = ReplyNotice {
        symbol,
        title,
        detail: &detail,
        problem,
    };
    notice.show(ui, vec![button]).is_some()
}

/// What a person does about a question that waits in the agent's terminal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asks {
    Open,
    /// Says no to a command that shows only in the terminal.
    Refuse,
    /// Shows or hides the reply box, for words that wait.
    Queue,
    Stop,
}

/// What the agent needs, in the words of both clients.
pub fn terminal_need(agent: &str, need: TerminalNeed, yolo: bool) -> String {
    let limit = if yolo {
        " YOLO can’t answer this prompt."
    } else {
        ""
    };
    format!("{agent} needs {} in Terminal.{limit}", need.words())
}

fn refusal(sending: bool) -> &'static str {
    if sending { "Refusing…" } else { "Refuse" }
}

/// Stands in place of the reply box while the agent asks something that only
/// its terminal can answer.
#[derive(Clone, Copy, Debug, Default)]
pub struct TerminalQuestion<'a> {
    pub text: &'a str,
    /// More about it, below the text on a phone.
    pub detail: &'a str,
    /// What went wrong with the last press, on a phone.
    pub problem: &'a str,
    /// The button that shows the terminal, when this device can.
    pub opens: Option<&'a str>,
    /// Whether a no is on its way, when this device can give one.
    pub refuse: Option<bool>,
    /// Whether the reply box is open, when a reply can wait.
    pub queue: Option<bool>,
    /// Whether the turn is stopping, when one runs that can end.
    pub stop: Option<bool>,
}

impl TerminalQuestion<'_> {
    pub fn show(self, ui: &mut Ui, density: Density) -> Option<Asks> {
        let p = view::colors(ui);
        let touch = density == Density::Touch;
        let more = |words: &str, ink: Color32| small(p, words).px(12.5).line(1.5).ink(ink).mt(2.);
        let words = block()
            .kid(text(self.text))
            .kid_if(touch && !self.detail.is_empty(), || {
                more(self.detail, p.muted)
            })
            .kid_if(touch && !self.problem.is_empty(), || {
                more(self.problem, p.danger)
            });
        warning(ui, "terminal-question", words, self.buttons(touch))
    }

    fn buttons(&self, touch: bool) -> Vec<BannerButton<'_, Asks>> {
        let button = |label, action, enabled| BannerButton {
            label,
            style: match action {
                Asks::Open => SmallStyle::Main,
                Asks::Stop if touch => SmallStyle::Danger,
                Asks::Refuse | Asks::Queue | Asks::Stop => SmallStyle::Plain,
            },
            enabled,
            action,
        };
        let mut buttons = Vec::new();
        if let Some(label) = self.opens {
            buttons.push(button(label, Asks::Open, true));
        }
        if let Some(refusing) = self.refuse {
            buttons.push(button(refusal(refusing), Asks::Refuse, !refusing));
        }
        // The phone has no box to hide.
        if let Some(open) = self.queue.filter(|_| !touch) {
            let label = if open {
                "Hide queue box"
            } else {
                "Queue for later"
            };
            buttons.push(button(label, Asks::Queue, true));
        }
        if let Some(stopping) = self.stop {
            let label = match (stopping, touch) {
                (true, _) => "Stopping…",
                (false, true) => "Stop working",
                (false, false) => "Stop",
            };
            buttons.push(button(label, Asks::Stop, !stopping));
        }
        buttons
    }
}

#[cfg(all(test, feature = "terminal-accessibility"))]
mod tests {
    use super::*;
    use crate::ui::stage::Stage;

    #[test]
    fn the_need_of_an_agent_is_named_in_the_same_words_everywhere() {
        for (need, words) in [
            (TerminalNeed::Approval, "Codex needs approval in Terminal."),
            (TerminalNeed::Answer, "Codex needs an answer in Terminal."),
            (TerminalNeed::SignIn, "Codex needs sign-in in Terminal."),
            (TerminalNeed::Input, "Codex needs your input in Terminal."),
        ] {
            assert_eq!(terminal_need("Codex", need, false), words);
            let limited = format!("{words} YOLO can’t answer this prompt.");
            assert_eq!(terminal_need("Codex", need, true), limited);
        }
    }

    #[test]
    fn a_question_in_the_terminal_leads_there_and_lets_words_wait() {
        let asks = |queue, stop| TerminalQuestion {
            text: "Claude Code needs approval in Terminal.",
            detail: "Its messages wait.",
            problem: "The computer did not answer.",
            opens: Some("Open agent"),
            refuse: None,
            queue,
            stop,
        };
        for width in [250., 720.] {
            let stage = Stage::new(width);
            let bar = |queue, stop| move |ui: &mut Ui| asks(queue, stop).show(ui, Density::Desktop);
            let shown = stage.show(bar(Some(false), Some(false)));
            let words = shown.at("Claude Code needs approval in Terminal.");
            let open = shown.at("Open agent");
            assert_eq!(open.top() >= words.bottom(), width < 300., "{open:?}");
            let buttons = [
                ("Open agent", true),
                ("Queue for later", true),
                ("Stop", true),
            ];
            assert_eq!(shown.buttons(), buttons);
            for (name, asked) in [
                ("Open agent", Asks::Open),
                ("Queue for later", Asks::Queue),
                ("Stop", Asks::Stop),
            ] {
                let pressed = stage.press(name, bar(Some(false), Some(false)));
                assert_eq!(pressed, Some(asked));
            }
            let stopping = stage.show(bar(Some(true), Some(true)));
            let buttons = [
                ("Open agent", true),
                ("Hide queue box", true),
                ("Stopping…", false),
            ];
            assert_eq!(stopping.buttons(), buttons);
            let pressed = stage.press("Stopping…", bar(Some(true), Some(true)));
            assert_eq!(pressed, None);
            // Nothing runs that could end, and nothing can wait.
            let shown = stage.show(bar(None, None));
            assert_eq!(shown.buttons(), [("Open agent", true)]);
        }
        let stage = Stage::new(360.);
        let foot = |stop| move |ui: &mut Ui| asks(Some(false), stop).show(ui, Density::Touch);
        let shown = stage.show(foot(Some(false)));
        // The phone says all of it, and it has no box to hide.
        assert!(shown.says("Its messages wait.") && shown.says("did not answer."));
        assert_eq!(
            shown.buttons(),
            [("Open agent", true), ("Stop working", true)]
        );
        assert_eq!(
            stage.press("Stop working", foot(Some(false))),
            Some(Asks::Stop)
        );
        let stopping = stage.show(foot(Some(true)));
        assert_eq!(
            stopping.buttons(),
            [("Open agent", true), ("Stopping…", false)]
        );
    }

    #[test]
    fn a_command_that_shows_only_there_can_be_refused_from_here() {
        for density in [Density::Desktop, Density::Touch] {
            let stage = Stage::new(360.);
            let part = |refusing| {
                move |ui: &mut Ui| {
                    let banner = TerminalQuestion {
                        text: "Claude Code needs approval in Terminal.",
                        opens: Some("Open session"),
                        refuse: Some(refusing),
                        ..TerminalQuestion::default()
                    };
                    banner.show(ui, density)
                }
            };
            let shown = stage.show(part(false));
            assert_eq!(shown.buttons(), [("Open session", true), ("Refuse", true)]);
            assert_eq!(stage.press("Refuse", part(false)), Some(Asks::Refuse));
            assert_eq!(stage.press("Open session", part(false)), Some(Asks::Open));
            // One no is on its way.
            let sending = stage.show(part(true));
            assert_eq!(
                sending.buttons(),
                [("Open session", true), ("Refusing…", false)]
            );
            assert_eq!(stage.press("Refusing…", part(true)), None);
        }
    }

    #[test]
    fn a_saved_conversation_opens_again_once() {
        let saved = |host: Option<(bool, bool)>, reopen, problem| {
            move |ui: &mut Ui| {
                let host = host.map(|(server, codex)| ChatHost {
                    name: "Studio Laptop",
                    server,
                    codex,
                    background: None,
                });
                continue_session(ui, host, reopen, problem)
            }
        };
        const REMOTE: &str = "Continue this session on Studio Laptop to reply here.";
        const HERE: &str = "Reopen this conversation in Chat and Terminal.";
        for width in [340., 760.] {
            let stage = Stage::new(width);
            for (host, words, button) in [
                (Some((false, true)), REMOTE, "Continue session"),
                (Some((true, false)), REMOTE, "Continue session"),
                // Codex on a server belongs to the server itself.
                (Some((true, true)), HERE, "Continue"),
                (None, HERE, "Continue"),
            ] {
                let offered = saved(host, Reopen::Offered, None);
                let shown = stage.show(offered);
                assert!(shown.has("Saved conversation") && shown.has(words));
                assert_eq!(shown.buttons(), [(button, true)]);
                assert!(!shown.answer && stage.press(button, offered));
                let waits = saved(host, Reopen::Waits, None);
                assert_eq!(stage.show(waits).buttons(), [(button, false)]);
                assert!(!stage.press(button, waits));
                let running = saved(host, Reopen::Running, Some("It did not open."));
                let shown = stage.show(running);
                assert_eq!(shown.buttons(), [("Opening…", false)]);
                assert!(shown.has("It did not open."));
            }
        }
    }

    #[test]
    fn an_agent_without_a_window_opens_on_its_device() {
        for (background, title) in [
            (Background::Runs, "Runs in the background"),
            (Background::Waits, "Waits for you in the background"),
        ] {
            let card = |ui: &mut Ui| {
                let host = ChatHost {
                    name: "Studio Server",
                    server: true,
                    codex: false,
                    background: Some(background),
                };
                continue_session(ui, Some(host), Reopen::Offered, None)
            };
            let stage = Stage::new(340.);
            let shown = stage.show(card);
            assert!(shown.has(title) && !shown.has("Saved conversation"));
            assert!(shown.has("Open this session on Studio Server to reply here."));
            assert!(stage.press("Open session", card));
        }
    }
}
