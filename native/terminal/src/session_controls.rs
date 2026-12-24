//! Host-only controls for the master CLI. A shell can be active while this
//! toolbar operates on the agent, so it always uses the primary pane's client.
use crate::{Live, Workspace};
use anyhow::{Context, Result, bail, ensure};
use eframe::egui;
use std::path::Path;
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

impl Live {
    fn hand_back(&mut self, endpoint: &Path, pid: u32) -> Result<String> {
        ensure!(
            !self.sending(),
            "Wait for the paste to finish before handing back the terminal."
        );
        match self.client.call(Action::HandBackAgent {
            session: self.session,
            pid,
        })? {
            Reply::AttachProgram(program) => {
                self.input = None;
                self.grid = None;
                self.handed_back = true;
                command(&program, endpoint, self.session, pid)
            }
            Reply::Error(error) => bail!("{error}"),
            _ => bail!("The host could not hand back this agent"),
        }
    }
}

impl Workspace {
    pub(super) fn session_header(&mut self, ui: &mut egui::Ui, live: Option<&mut Live>) {
        use crate::session_header::Intent;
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
        let ready = !matches!(self.controls, Controls::ConfirmFinish | Controls::Finishing);
        let can_return = ready
            && live.as_ref().is_some_and(|live| {
                !live.sending() && live.client.supports_hand_back() && live.host_screen
            })
            && self.master.agent_item()
            && self.master.cli.is_some();
        #[cfg(windows)]
        let can_return = can_return || self.codex.as_ref().is_some_and(|chat| chat.console.ready());
        self.open_task = None;
        self.archive_session = None;
        self.heading.model = self.codex.as_ref().and_then(|chat| chat.model());
        let master = &self.master;
        let permission = self
            .codex
            .as_mut()
            .filter(|_| master.agent_item())
            .map(|chat| {
                |ui: &mut egui::Ui| {
                    if let Some(problem) = chat.yolo_control(ui, &mut self.browser, master) {
                        self.message = Some(problem);
                    }
                }
            });
        match self
            .heading
            .managed(ui, ready && live.is_some(), can_return, permission)
        {
            Some(Intent::Task(id)) => self.open_task = Some(id),
            Some(Intent::Archive(value)) => self.archive_session = Some(value),
            Some(Intent::Stop) => self.controls = Controls::ConfirmFinish,
            Some(Intent::EndCommands) => {
                let Some(live) = live else { return };
                let session = live.session;
                self.heading.commands = false;
                self.message = Some(match live.client.call(Action::EndCommands { session }) {
                    Ok(Reply::CommandsEnded(count)) => crate::session_header::ended(count),
                    Ok(Reply::Error(error)) => error,
                    _ => "The host could not end the command.".to_owned(),
                });
            }
            Some(Intent::HandBack) => {
                #[cfg(windows)]
                if let Some(chat) = &mut self.codex
                    && chat.console.ready()
                {
                    chat.console.released = true;
                    ui.ctx().request_repaint();
                    return;
                }
                let Some(live) = live else { return };
                match live.hand_back(&self.endpoint, self.master.pid) {
                    Ok(line) => {
                        self.controls = Controls::HandedBack {
                            line,
                            copied: false,
                        };
                        self.message = None;
                    }
                    Err(error) => self.message = Some(error.to_string()),
                }
            }
            None => (),
        }
    }

    pub(super) fn finish_confirmation(&mut self, ui: &mut egui::Ui, live: &mut Live) {
        if matches!(self.controls, Controls::ConfirmFinish) {
            ui.label("Other terminals will stay open.");
            if ui
                .button("Finish session")
                .on_hover_text("Let the agent finish and save its session at an empty prompt.")
                .clicked()
            {
                self.message = live
                    .finish_agent(self.master.pid)
                    .err()
                    .map(|error| error.to_string());
                self.controls = if self.message.is_none() {
                    Controls::Finishing
                } else {
                    Controls::Normal
                };
            }
            if ui
                .button("Force stop")
                .on_hover_text("Stops the process immediately. Unsaved work may be lost.")
                .clicked()
            {
                self.message = live.stop().err().map(|error| error.to_string());
                self.controls = Controls::Normal;
            }
            if ui.button("Cancel").clicked() {
                self.controls = Controls::Normal;
            }
        }
    }

    pub(super) fn control_notice(&mut self, ui: &mut egui::Ui, ended: bool) {
        if ended || self.master.ended {
            self.controls = Controls::Normal;
            return;
        }
        if matches!(self.controls, Controls::Finishing) {
            ui.label("Asked the agent to finish. Check Terminal for any final prompt.");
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
        ui.label(format!("Run this command in {shell} on this computer. Ctrl+] detaches and leaves the agent running."));
        let mut close = false;
        ui.horizontal_wrapped(|ui| {
            if ui
                .button(if *copied { "Copied" } else { "Copy command" })
                .clicked()
            {
                ui.ctx().copy_text(line.clone());
                *copied = true;
            }
            close = ui.button("Dismiss").clicked();
        });
        ui.push_id((self.master.id, self.master.pid), |ui| {
            ui.collapsing("View command", |ui| {
                ui.add(
                    egui::Label::new(egui::RichText::new(&*line).monospace())
                        .wrap()
                        .selectable(true),
                );
            });
        });
        if close {
            self.controls = Controls::Normal;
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
