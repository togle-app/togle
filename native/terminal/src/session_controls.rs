//! Host-only controls for the master CLI. A shell can be active while the
//! header operates on the agent, so it always uses the primary pane's client.
use crate::{
    Live, Workspace,
    launcher::refresh::Errand,
    notes::{self, Tone},
    session_header::{self as header, Around, Intent},
    terminal_pane::Order,
};
use anyhow::{Context, Result, ensure};
use eframe::egui;
use std::path::Path;
use togle_native_terminal::{
    theme::palette,
    view::{self, *},
};
use togle_session::{Action, Reply};

#[derive(Default)]
pub(super) enum Controls {
    #[default]
    Normal,
    ConfirmFinish,
    Finishing,
    HandedBack {
        line: String,
        copied: bool,
    },
}

/// How a session ends.
enum End {
    /// The agent finishes and saves it.
    Well,
    Now,
    Never,
}

fn quoted(path: &Path, powershell: bool) -> Result<String> {
    let text = path.to_str().context("This terminal path is not Unicode")?;
    ensure!(
        !text.is_empty()
            && !text.chars().any(char::is_control)
            && !text.contains(['\u{2028}', '\u{2029}']),
        "Use a single-line terminal path"
    );
    if powershell {
        ensure!(
            !text.contains(['‘', '’', '‚', '‛', '“', '”', '„', '‟']),
            "PowerShell cannot safely quote this terminal path"
        );
        Ok(format!("'{}'", text.replace('\'', "''")))
    } else {
        Ok(format!("'{}'", text.replace('\'', "'\\''")))
    }
}

fn command(program: &Path, endpoint: &Path, session: u64, pid: u32) -> Result<String> {
    ensure!(
        program.is_absolute() && program.is_file(),
        "The running host executable is unavailable"
    );
    let ps = cfg!(windows);
    let run = if ps { "& " } else { "" };
    let exe = quoted(program, ps)?;
    #[cfg(unix)]
    let endpoint = &std::path::absolute(endpoint)?;
    let address = quoted(endpoint, ps)?;
    Ok(format!("{run}{exe} {address} attach {session} {pid}"))
}

impl Workspace {
    /// The header over the terminals. What reaches beyond this session goes
    /// to the caller.
    pub(super) fn session_header(
        &mut self,
        ui: &mut egui::Ui,
        live: Option<&mut Live>,
        around: Around<'_>,
    ) -> Option<Intent> {
        let live = live.filter(|live| {
            self.terminal_history
                && self.master.background_job.is_none()
                && self.codex.is_some()
                && !live.ended
                && live.session == self.master.id
        });
        if matches!(self.controls, Controls::HandedBack { .. })
            && live.as_ref().is_some_and(|l| l.input.is_some())
        {
            self.controls = Controls::Normal;
        }
        let ready = !matches!(self.controls, Controls::ConfirmFinish | Controls::Finishing)
            && live.as_ref().is_none_or(|live| live.ordered().is_none());
        let can_return = ready
            && live.as_ref().is_some_and(|live| {
                !live.sending() && live.client.supports_hand_back() && live.host_screen
            })
            && self.master.agent_item()
            && self.master.cli.is_some();
        #[cfg(windows)]
        let can_return = can_return || self.codex.as_ref().is_some_and(|chat| chat.console.ready());
        self.heading.model = self.codex.as_ref().and_then(|chat| chat.model());
        let master = &self.master;
        let below = self.foot;
        let permission = self
            .codex
            .as_mut()
            .filter(|_| master.agent_item() && !below)
            .map(|chat| {
                Box::new(|ui: &mut egui::Ui| {
                    if let Some(problem) = chat.yolo_control(ui, &mut self.browser, master) {
                        self.message = Some(problem);
                    }
                }) as _
            });
        let can = header::Controls {
            stop: ready && live.is_some(),
            hand_back: can_return,
            permission,
        };
        match self.heading.show(ui, around, can)? {
            Intent::Stop => self.controls = Controls::ConfirmFinish,
            Intent::EndCommands => {
                let session = live?.session;
                if self.ending.is_none() {
                    let end = Action::EndCommands { session };
                    self.heading.commands = false;
                    self.message = Some("Ending the command…".to_owned());
                    self.ending = Some(Errand::start(&mut self.browser, end));
                    self.settle_ending();
                }
            }
            Intent::HandBack => {
                #[cfg(windows)]
                if let Some(chat) = &mut self.codex
                    && chat.console.ready()
                {
                    chat.console.released = true;
                    ui.ctx().request_repaint();
                    return None;
                }
                let order = Order::HandBack(self.master.pid);
                self.give_order(ui.ctx(), live?, order);
            }
            other => return Some(other),
        }
        None
    }

    /// Asks something of the agent. The controls rest until the host has done
    /// it. Returns whether the terminal takes the keyboard.
    pub(super) fn give_order(
        &mut self,
        ctx: &egui::Context,
        live: &mut Live,
        order: Order,
    ) -> bool {
        self.message = None;
        self.controls = Controls::Normal;
        if let Err(error) = live.order(ctx, order) {
            self.message = Some(error.to_string());
            return false;
        }
        self.settle_order(live)
    }

    /// Shows what the host did with the last order.
    pub(super) fn settle_order(&mut self, live: &mut Live) -> bool {
        let Some((order, result)) = live.told() else {
            return false;
        };
        let (endpoint, session) = (&self.endpoint, live.session);
        let done = result.and_then(|program| match (order, program) {
            (Order::HandBack(pid), Some(program)) => Ok(Controls::HandedBack {
                line: command(&program, endpoint, session, pid)?,
                copied: false,
            }),
            (Order::Finish(_), _) => Ok(Controls::Finishing),
            _ => Ok(Controls::Normal),
        });
        self.message = done.as_ref().err().map(ToString::to_string);
        self.controls = done.unwrap_or_default();
        let typed = order == Order::Type && self.message.is_none();
        if typed && let Some(program) = &mut self.master.program {
            program.words = None;
        }
        typed
    }

    /// Says what became of the commands that someone ended.
    pub(super) fn settle_ending(&mut self) {
        let ending = self.ending.as_ref();
        let Some(reply) = ending.and_then(|ending| ending.take(&self.browser)) else {
            return;
        };
        self.ending = None;
        self.message = Some(match reply {
            Ok(Reply::CommandsEnded(count)) => crate::session_header::ended(count),
            Ok(Reply::Error(error)) => error,
            _ => "Togle did not confirm the end of the command. Check the terminal.".to_owned(),
        });
    }

    /// Asks how the session should end.
    pub(super) fn finish_confirmation(&mut self, ctx: &egui::Context, live: &mut Live) {
        if !matches!(self.controls, Controls::ConfirmFinish) {
            return;
        }
        let p = palette(&ctx.style().visuals);
        let dialog = Dialog {
            title: "Finish this session?".to_owned(),
            width: 478.,
            body: para(
                "At an empty prompt, the agent finishes and saves its session. Other terminals stay open.",
            ),
            footer: vec![
                btn(p, Look::Plain, "Cancel").on(End::Never),
                btn(p, Look::Danger, "Force stop")
                    .tip("Stops the process immediately. Unsaved work may be lost.")
                    .on(End::Now),
                btn(p, Look::Primary, "Finish session").on(End::Well),
            ],
            close: End::Never,
        };
        let id = egui::Id::new(("finish-session", self.master.id));
        let seen = view::dialog(ctx, id, view::narrow(ctx), dialog);
        match seen.actions.first() {
            Some(End::Well) => {
                self.give_order(ctx, live, Order::Finish(self.master.pid));
            }
            Some(End::Now) => {
                self.give_order(ctx, live, Order::Stop);
            }
            Some(End::Never) => self.controls = Controls::Normal,
            None => {}
        }
    }

    /// `order` is what the host still works on.
    pub(super) fn control_notice(&mut self, ui: &mut egui::Ui, ended: bool, order: Option<Order>) {
        if ended || self.master.ended {
            self.controls = Controls::Normal;
            return;
        }
        if let Some(order) = order {
            notes::line(ui, Tone::Quiet, order.says(), notes::NONE);
            return;
        }
        if matches!(self.controls, Controls::Finishing) {
            let words = "Asked the agent to finish. Check Terminal for any final prompt.";
            notes::line(ui, Tone::Quiet, words, notes::NONE);
            return;
        }
        let Controls::HandedBack { line, copied } = &mut self.controls else {
            return;
        };
        let shell = if cfg!(windows) {
            "PowerShell"
        } else {
            "your terminal"
        };
        let ctx = ui.ctx().clone();
        let p = palette(ui.visuals());
        let words = format!(
            "Run this command in {shell} on this computer. Ctrl+] detaches and leaves the agent running."
        );
        let command = block()
            .mt(12.)
            .pad((11., 13.))
            .radius(9.)
            .fill(p.field)
            .border(1., p.line)
            .kid(
                text(line.as_str())
                    .face(Face::Mono)
                    .px(12.)
                    .line(1.6)
                    .selectable(),
            );
        let copy = if *copied { "Copied" } else { "Copy command" };
        let dialog = Dialog {
            title: "Continue in another terminal".to_owned(),
            width: 478.,
            body: block().kids([para(words), command]),
            footer: vec![
                btn(p, Look::Plain, "Done").on(false),
                btn(p, Look::Primary, copy).on(true),
            ],
            close: false,
        };
        let id = egui::Id::new(("handed-back", self.master.id, self.master.pid));
        let seen = view::dialog(&ctx, id, view::narrow(&ctx), dialog);
        match seen.actions.first() {
            Some(true) => {
                ctx.copy_text(line.clone());
                *copied = true;
            }
            Some(false) => self.controls = Controls::Normal,
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copied_command_quotes_paths_without_expansion() {
        let path = Path::new("a b'$(report);$home");
        assert_eq!(quoted(path, false).unwrap(), "'a b'\\''$(report);$home'");
        assert_eq!(quoted(path, true).unwrap(), "'a b''$(report);$home'");
        for bad in ["", "name\rnew", "line\nbreak", "quote\u{2028}next"] {
            assert!(quoted(Path::new(bad), false).is_err());
            assert!(quoted(Path::new(bad), true).is_err());
        }
        assert!(quoted(Path::new("smart’quote"), true).is_err());
    }
}
