//! The words above the terminal of an agent without a Chat. They say where
//! it asks, and hold the task until the person types it in.
use crate::{Live, Workspace, terminal_pane::Order};
use eframe::egui::Ui;
use togle_native_terminal::view::{self, *};
use togle_session::{AgentProgram, ProgramExit, Provider, agent_program_id};

/// A window can still be connected to a host from before these profiles existed.
pub(crate) fn profile_for_program(id: &str) -> Option<Provider> {
    [Provider::Grok, Provider::Antigravity]
        .into_iter()
        .find(|provider| agent_program_id(provider.label()) == id)
}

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
        _ if profile_for_program(&program.id).is_some() => format!(
            "{name} ended in terminal-only mode. For Chat and Continue, choose a {name} profile in New session."
        ),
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

/// The line above the terminal. Its buttons rest while `ready` is off.
fn show(ui: &mut Ui, program: &AgentProgram, ended: bool, ready: bool) -> Option<Press> {
    let p = view::colors(ui);
    let name = &program.name;
    let task = program.words.as_deref().filter(|_| !ended);
    let words = match task {
        Some(task) => format!(
            "When {name} is ready, type your words in and press Enter: “{}”",
            shortened(task)
        ),
        None if ended => ending(program),
        None => format!(
            "{name} runs in this terminal. It asks here, and you answer here, as in any terminal."
        ),
    };
    let types = task.map(|_| btn(p, Look::Primary, "Type them in").on(Press::Type));
    let ends = btn(p, Look::Outline, "End it")
        .tip("Ends the agent and what it started")
        .on(Press::End);
    let buttons = types.into_iter().chain((!ended).then_some(ends));
    let line = row()
        .id("agent-terminal")
        .wide()
        .wrap()
        .gaps(8., 10.)
        .pad((9., 17.))
        .fill(p.raised)
        .ink(if task.is_some() { p.body } else { p.muted })
        .px(13.)
        .line(1.4)
        // Below this width the buttons get a row of their own.
        .kid(text(words).flexes(1., 1., 240.).min_w(0.))
        .kids(buttons.map(|button| button.disabled(!ready)));
    view::show_flow(ui, line).actions.into_iter().next()
}

impl Workspace {
    /// Returns whether the terminal should take the keyboard.
    pub(super) fn agent_terminal(&mut self, ui: &mut Ui, live: Option<&mut Live>) -> bool {
        let Some(program) = &self.master.program else {
            return false;
        };
        let Some(live) = live else { return false };
        let ended = live.ended || self.master.ended;
        let order = match show(ui, program, ended, live.ordered().is_none()) {
            None => return false,
            Some(Press::End) => Order::Stop,
            Some(Press::Type) => Order::Type,
        };
        self.give_order(ui.ctx(), live, order)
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
                assert_eq!(show(ui, program, ended, true), None);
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
    fn ended_terminal_only_agents_explain_how_to_get_continue() {
        for provider in [Provider::Grok, Provider::Antigravity] {
            let mut agent = program(None, Some(ProgramExit::Stopped));
            agent.id = agent_program_id(provider.label());
            agent.name = provider.label().into();
            let done = text(&agent, true);
            assert!(done.contains("terminal-only") && done.contains("New session"));
            assert!(!done.contains("End it"));
        }
    }

    #[test]
    fn a_long_task_is_shortened_above_the_terminal_only() {
        assert_eq!(shortened("a  b\n\tc"), "a b c");
        let long = "word ".repeat(200);
        assert!(shortened(&long).chars().count() <= 300);
    }
}
