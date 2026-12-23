//! The words above the terminal of an agent without a Chat. They say where
//! it asks, and hold the task until the person types it in.
use crate::{Live, Workspace};
use anyhow::{Result, bail};
use eframe::egui::Ui;
use togle_native_terminal::ui::{
    Density,
    page::{SmallStyle, Tip, Words, small_button},
};
use togle_session::{Action, AgentProgram, ProgramExit, Reply};

const DESK: Density = Density::Desktop;

/// What a person can press above the terminal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Press {
    End,
    Type,
}

fn ending(program: &AgentProgram) -> String {
    let name = &program.name;
    match program.exit {
        Some(ProgramExit::Failed(code)) => {
            format!("{name} stopped (exit code {code}). What it printed stays here.")
        }
        _ => format!("{name} has ended. What it printed stays here."),
    }
}

/// The words of a task on one line, as they go into the terminal.
fn shortened(words: &str) -> String {
    let line = words.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= 300 {
        return line;
    }
    let start: String = line.chars().take(299).collect();
    format!("{}…", start.trim_end())
}

fn show(ui: &mut Ui, program: &AgentProgram, ended: bool) -> Option<Press> {
    let name = &program.name;
    if ended {
        Words::Note.show(ui, DESK, ending(program));
        return None;
    }
    let mut press = None;
    let (line, action) = match &program.words {
        Some(words) => (
            format!(
                "When {name} is ready, type your words in and press Enter: “{}”",
                shortened(words)
            ),
            Some("Type them in"),
        ),
        None => (
            format!(
                "{name} runs in this terminal. It asks here, and you answer here, as in any terminal."
            ),
            None,
        ),
    };
    if action.is_some() {
        Tip::Note.show(ui, DESK, line);
    } else {
        Words::Note.show(ui, DESK, line);
    }
    ui.horizontal(|ui| {
        if let Some(action) = action
            && small_button(ui, DESK, action, SmallStyle::Main, true).clicked()
        {
            press = Some(Press::Type);
        }
        if small_button(ui, DESK, "End it", SmallStyle::Plain, true)
            .on_hover_text("Ends the agent and what it started")
            .clicked()
        {
            press = Some(Press::End);
        }
    });
    press
}

impl Live {
    fn type_task(&mut self) -> Result<()> {
        match self.client.call(Action::TypeAgentTask {
            session: self.session,
        })? {
            Reply::Ok => Ok(()),
            Reply::Error(error) => bail!("{error}"),
            _ => bail!("Could not type the task"),
        }
    }
}

impl Workspace {
    /// Returns whether the terminal should take the keyboard.
    pub(super) fn agent_terminal(&mut self, ui: &mut Ui, live: Option<&mut Live>) -> bool {
        let Some(program) = &mut self.master.program else {
            return false;
        };
        let Some(live) = live else { return false };
        let result = match show(ui, program, live.ended || self.master.ended) {
            None => return false,
            Some(Press::End) => live.stop().map(|()| false),
            Some(Press::Type) => live.type_task().map(|()| {
                program.words = None;
                true
            }),
        };
        match result {
            Ok(focus) => {
                self.message = None;
                focus
            }
            Err(error) => {
                self.message = Some(error.to_string());
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn program(words: Option<&str>, exit: Option<ProgramExit>) -> AgentProgram {
        AgentProgram {
            id: "term-aider".into(),
            name: "Aider".into(),
            words: words.map(Into::into),
            exit,
        }
    }

    fn text(program: &AgentProgram, ended: bool) -> String {
        let ctx = eframe::egui::Context::default();
        togle_native_terminal::theme::apply_desktop(&ctx);
        ctx.enable_accesskit();
        let output = ctx.run(Default::default(), |ctx| {
            eframe::egui::CentralPanel::default().show(ctx, |ui| {
                assert_eq!(show(ui, program, ended), None);
            });
        });
        let update = output.platform_output.accesskit_update.unwrap();
        let words = update.nodes.iter().filter_map(|(_, node)| {
            (node.role() != eframe::egui::accesskit::Role::TextRun)
                .then(|| node.label().or(node.value()))
                .flatten()
        });
        words.collect::<Vec<_>>().join("|")
    }

    #[test]
    fn the_words_follow_the_state_of_the_program() {
        let running = text(&program(None, None), false);
        assert!(running.contains("Aider runs in this terminal."));
        assert!(running.contains("End it") && !running.contains("Type them in"));
        let waiting = text(&program(Some("Fix it\nand test"), None), false);
        assert!(waiting.contains("press Enter: “Fix it and test”"));
        assert!(waiting.contains("Type them in") && waiting.contains("End it"));
        let done = text(&program(None, Some(ProgramExit::Done)), true);
        assert!(done.contains("Aider has ended.") && !done.contains("End it"));
        let failed = text(&program(None, Some(ProgramExit::Failed(3))), true);
        assert!(failed.contains("Aider stopped (exit code 3)."));
    }

    #[test]
    fn a_long_task_is_shortened_above_the_terminal_only() {
        assert_eq!(shortened("a  b\n\tc"), "a b c");
        let long = "word ".repeat(200);
        assert!(shortened(&long).chars().count() <= 300);
    }
}
