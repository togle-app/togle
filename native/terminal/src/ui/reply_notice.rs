//! The compact notice in place of a reply editor. Phone and desktop share
//! the same saved-conversation action. Only the host can offer it.
use super::{
    Density, Icon,
    lines::{Passage, format},
    page::{ButtonStyle, Compact, Face, Words, with_buttons},
};
use crate::theme::{palette, semibold};
use egui::{FontId, Frame, Label, Margin, RichText, Sense, Stroke, Ui, text::LayoutJob, vec2};
use togle_session::TerminalNeed;

pub struct ReplyNotice<'a> {
    pub icon: Icon,
    pub title: &'a str,
    pub detail: &'a str,
}

impl ReplyNotice<'_> {
    pub fn show<R>(&self, ui: &mut Ui, density: Density, contents: impl FnOnce(&mut Ui) -> R) -> R {
        let colors = palette(ui.visuals());
        let touch = density == Density::Touch;
        let inset = if touch { 15 } else { 10 };
        let gap = if touch { 14. } else { 10. };
        let side = if touch { 19. } else { 17. };
        // The strip at the foot of the phone's page has this room already.
        let margin = if touch { 0 } else { 5 };
        Frame::new()
            .fill(colors.bg)
            .stroke(Stroke::new(1_f32, colors.line))
            .corner_radius(10)
            .inner_margin(Margin::symmetric(inset, 7))
            .outer_margin(Margin::symmetric(0, margin))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.set_min_height(40.);
                ui.spacing_mut().item_spacing.x = gap;
                ui.horizontal(|ui| {
                    let (icon, _) = ui.allocate_exact_size(vec2(side, side), Sense::hover());
                    let column = ui.vertical(|ui| {
                        ui.set_width(ui.available_width().max(1.));
                        ui.spacing_mut().item_spacing.y = 1.;
                        ui.add(
                            Label::new(
                                RichText::new(self.title)
                                    .font(semibold(13.))
                                    .color(colors.ink),
                            )
                            .wrap(),
                        );
                        if !self.detail.is_empty() {
                            ui.add(
                                Label::new(
                                    RichText::new(self.detail).size(12.).color(colors.muted),
                                )
                                .wrap(),
                            );
                        }
                        contents(ui)
                    });
                    let center = egui::pos2(icon.center().x, column.response.rect.center().y);
                    self.icon.paint(
                        ui,
                        egui::Rect::from_center_size(center, icon.size()),
                        colors.muted,
                    );
                    column.inner
                })
                .inner
            })
            .inner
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
    density: Density,
    host: Option<ChatHost<'_>>,
    reopen: Reopen,
    problem: Option<&str>,
) -> bool {
    let icon = Icon::host(host.as_ref().is_some_and(|host| host.server));
    let background = host.as_ref().and_then(|host| host.background);
    let title = match background {
        None => "Saved conversation",
        Some(Background::Runs) => "Runs in the background",
        Some(Background::Waits) => "Waits for you in the background",
    };
    let (detail, label) = match host {
        Some(host) if background.is_some() => (
            std::format!("Open this session on {} to reply here.", host.name),
            "Open session",
        ),
        Some(host) if !(host.server && host.codex) => (
            std::format!("Continue this session on {} to reply here.", host.name),
            "Continue session",
        ),
        _ => (
            "Reopen this conversation in Chat and Terminal.".to_owned(),
            "Continue",
        ),
    };
    ReplyNotice {
        icon,
        title,
        detail: &detail,
    }
    .show(ui, density, |ui| {
        let label = match reopen {
            Reopen::Running => "Opening…",
            Reopen::Offered | Reopen::Waits => label,
        };
        if let Some(problem) = problem {
            ui.add_space(4.);
            Words::Problem.show(ui, density, problem);
        }
        ui.add_space(if density == Density::Touch { 7. } else { 4. });
        let face = Face::action(ui, density, label, ButtonStyle::Secondary);
        face.show(ui, reopen == Reopen::Offered).clicked()
    })
}

/// What a person does about a question that waits in the agent's terminal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asks {
    Open,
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
    std::format!("{agent} needs {} in Terminal.{limit}", need.words())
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
    /// Whether the reply box is open, when a reply can wait.
    pub queue: Option<bool>,
    /// Whether the turn is stopping, when one runs that can end.
    pub stop: Option<bool>,
}

impl TerminalQuestion<'_> {
    pub fn show(self, ui: &mut Ui, density: Density) -> Option<Asks> {
        match density {
            Density::Desktop => self.banner(ui),
            Density::Touch => self.bar(ui),
        }
    }

    fn bar(self, ui: &mut Ui) -> Option<Asks> {
        let colors = palette(ui.visuals());
        let mut faces = Vec::new();
        let action = |label, style| Face::action(ui, Density::Touch, label, style);
        if let Some(label) = self.opens {
            faces.push((action(label, ButtonStyle::Primary), Asks::Open, true));
        }
        if let Some(stopping) = self.stop {
            let label = if stopping { "Stopping…" } else { "Stop task" };
            faces.push((action(label, ButtonStyle::Danger), Asks::Stop, !stopping));
        }
        let words = |ui: &Ui, width| {
            let mut job = LayoutJob::default();
            job.wrap.max_width = width;
            job.append(self.text, 0., format(semibold(14.), colors.ink, 20.));
            for (text, color) in [(self.detail, colors.muted), (self.problem, colors.danger)] {
                if !text.is_empty() {
                    let format = format(FontId::proportional(13.), color, 20.);
                    job.append(&std::format!("\n{text}"), 0., format);
                }
            }
            Passage::styled(ui, job, semibold(14.), colors.ink)
        };
        with_buttons(ui, 220., vec2(8., 8.), words, faces)
    }

    fn banner(self, ui: &mut Ui) -> Option<Asks> {
        let colors = palette(ui.visuals());
        let frame = Frame::new()
            .fill(colors.wait_soft)
            .stroke(Stroke::new(1_f32, colors.wait))
            .corner_radius(10)
            .inner_margin(Margin::symmetric(10, 8));
        let shown = frame.show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            let mut faces = Vec::new();
            if let Some(label) = self.opens {
                let open = Face::compact(ui, label, Compact::Main);
                faces.push((open, Asks::Open, true));
            }
            if let Some(open) = self.queue {
                let label = if open {
                    "Hide queue box"
                } else {
                    "Queue for later"
                };
                faces.push((Face::compact(ui, label, Compact::Plain), Asks::Queue, true));
            }
            if let Some(stopping) = self.stop {
                let label = if stopping { "Stopping…" } else { "Stop" };
                let face = Face::compact(ui, label, Compact::Plain);
                faces.push((face, Asks::Stop, !stopping));
            }
            let font = FontId::proportional(12.);
            let words =
                |ui: &Ui, width| Passage::new(ui, self.text, font.clone(), colors.ink, 17.4, width);
            with_buttons(ui, 270., vec2(6., 8.), words, faces)
        });
        shown.inner
    }
}

#[cfg(all(test, feature = "terminal-accessibility"))]
mod tests {
    use super::*;
    use crate::ui::stage::{BOTH, Stage};

    #[test]
    fn the_need_of_an_agent_is_named_in_the_same_words_everywhere() {
        for (need, words) in [
            (TerminalNeed::Approval, "Codex needs approval in Terminal."),
            (TerminalNeed::Answer, "Codex needs an answer in Terminal."),
            (TerminalNeed::SignIn, "Codex needs sign-in in Terminal."),
            (TerminalNeed::Input, "Codex needs your input in Terminal."),
        ] {
            assert_eq!(terminal_need("Codex", need, false), words);
            let limited = std::format!("{words} YOLO can’t answer this prompt.");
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
        assert_eq!(shown.buttons(), [("Open agent", true), ("Stop task", true)]);
        assert_eq!(
            stage.press("Stop task", foot(Some(false))),
            Some(Asks::Stop)
        );
        let stopping = stage.show(foot(Some(true)));
        assert_eq!(
            stopping.buttons(),
            [("Open agent", true), ("Stopping…", false)]
        );
    }

    #[test]
    fn a_saved_conversation_opens_again_once() {
        let saved = |density, host: Option<(bool, bool)>, reopen, problem| {
            move |ui: &mut Ui| {
                let host = host.map(|(server, codex)| ChatHost {
                    name: "Studio Laptop",
                    server,
                    codex,
                    background: None,
                });
                continue_session(ui, density, host, reopen, problem)
            }
        };
        const REMOTE: &str = "Continue this session on Studio Laptop to reply here.";
        const HERE: &str = "Reopen this conversation in Chat and Terminal.";
        for density in BOTH {
            let stage = Stage::new(340.);
            for (host, words, button) in [
                (Some((false, true)), REMOTE, "Continue session"),
                (Some((true, false)), REMOTE, "Continue session"),
                // Codex on a server belongs to the server itself.
                (Some((true, true)), HERE, "Continue"),
                (None, HERE, "Continue"),
            ] {
                let offered = saved(density, host, Reopen::Offered, None);
                let shown = stage.show(offered);
                assert!(shown.has("Saved conversation") && shown.has(words));
                assert_eq!(shown.buttons(), [(button, true)]);
                assert!(!shown.answer && stage.press(button, offered));
                let waits = saved(density, host, Reopen::Waits, None);
                assert_eq!(stage.show(waits).buttons(), [(button, false)]);
                assert!(!stage.press(button, waits));
                let running = saved(density, host, Reopen::Running, Some("It did not open."));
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
                continue_session(ui, Density::Touch, Some(host), Reopen::Offered, None)
            };
            let stage = Stage::new(340.);
            let shown = stage.show(card);
            assert!(shown.has(title) && !shown.has("Saved conversation"));
            assert!(shown.has("Open this session on Studio Server to reply here."));
            assert!(stage.press("Open session", card));
        }
    }
}
