//! What a shell printed last, and the command of a taken port in its prompt.
use super::{Line, Transcript};
use crate::{
    commands,
    renderer::Renderer,
    shell::{self, Printed, Shells},
};
use anyhow::{Context, Result, ensure};
use std::sync::{Arc, Mutex};
use togle_session::shell::{Conflict, Offer, Output};

/// Someone typed since the last command. Nobody but them knows what for.
const TYPED: &str =
    "You have typed at this prompt. Press Ctrl+C there, then choose the port again.";
const CHANGED: &str = "The terminal changed. Look at it and try again.";

/// A shell without its session table. It can't outlive its program.
pub(crate) struct ShellRead {
    renderer: Renderer,
    transcript: Arc<Mutex<Transcript>>,
    pid: u32,
}

impl ShellRead {
    fn printed(&self) -> Result<(u64, Printed)> {
        let revision = {
            let output = self.transcript.lock().unwrap();
            ensure!(output.exit_code.is_none(), "This terminal has ended.");
            output.revision
        };
        Ok((revision, self.renderer.printed()?))
    }

    pub fn output(&self) -> Result<Output> {
        Ok(self.printed()?.1.output())
    }

    pub fn conflict(&self, sessions: Shells<'_>) -> Result<Option<Conflict>> {
        Ok(self.found(sessions)?.1)
    }

    fn found(&self, sessions: Shells<'_>) -> Result<(u64, Option<Conflict>)> {
        let (revision, printed) = self.printed()?;
        let idle = || !commands::has_started(self.pid);
        Ok((revision, shell::conflict(&printed, idle, sessions)))
    }

    /// Checks everything again and gives the command for a prompt that is
    /// still empty, with the state in which it was.
    pub fn free_port(&self, sessions: Shells<'_>, number: u64, port: u16) -> Result<(u64, String)> {
        ensure!(!self.transcript.lock().unwrap().manual_edit, TYPED);
        let (revision, conflict) = self.found(sessions)?;
        let conflict = conflict
            .filter(|conflict| conflict.number == number)
            .context(CHANGED)?;
        match conflict.offer {
            Offer::Command {
                port: free,
                command,
            } if free == port => Ok((revision, command)),
            Offer::Command { port: free, .. } => {
                anyhow::bail!("Port {port} is taken by now. Port {free} is free.")
            }
            _ => anyhow::bail!("Port {port} is taken by now."),
        }
    }
}

impl Line {
    /// Only for a shell. An agent answers in its own words.
    pub(crate) fn shell_read(&self, pid: u32) -> Option<ShellRead> {
        Some(ShellRead {
            renderer: self.renderer.clone()?,
            transcript: self.transcript.clone(),
            pid,
        })
    }

    /// Whether this program, or one that it started, has that number.
    pub(crate) fn holds(&self, pid: u32) -> bool {
        let live = self.live.lock().unwrap();
        live.as_ref().is_some_and(|live| live.runs(pid))
    }

    /// Puts words into an empty prompt without Enter, unless anything
    /// happened in this terminal since `revision`.
    pub(crate) fn type_words(&self, revision: u64, words: String) -> Result<()> {
        ensure!(self.live.lock().unwrap().is_some(), "Session ended");
        let mut output = self.transcript.lock().unwrap();
        ensure!(!output.manual_edit, TYPED);
        ensure!(output.revision == revision && !output.feeding, CHANGED);
        if let Some(renderer) = &self.renderer {
            renderer.begin();
        }
        self.sender()?
            .try_send(words.into_bytes())
            .map_err(|_| anyhow::anyhow!("Terminal input is busy. Try again."))?;
        output.revision = output.revision.wrapping_add(1);
        output.used = true;
        output.pending_input = true;
        output.manual_edit = true;
        Ok(())
    }
}
