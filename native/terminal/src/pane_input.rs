//! An Agents item survives a continuation, but its terminal writer must
//! belong to the exact process the user saw. Ordinary shells have unique,
//! non-reusable session IDs and never use the agent attachment action.
use crate::Live;
use anyhow::{Result, bail};
use togle_session::{Action, Reply};

/// What the host says when someone else types there.
const HELD: &str = "Another client holds input";

impl Live {
    pub(super) fn take_input(&mut self) -> Result<()> {
        let session = self.session;
        let mut verify_legacy = None;
        let action = match self.agent_pid {
            Some(pid) => {
                // The first claim can precede the first screen read, including
                // when restoring an active pane after a Dev window update.
                if !self.client.supports_hand_back() {
                    self.client.call(Action::HostInfo)?;
                }
                if self.client.supports_hand_back() {
                    Action::AttachAgent { session, pid }
                } else {
                    verify_legacy = Some(pid);
                    Action::Acquire { session }
                }
            }
            None => Action::Acquire { session },
        };
        match self.client.call(action)? {
            Reply::Acquired { next_input } => {
                if let Some(pid) = verify_legacy {
                    // Earlier hosts can only check the identity after acquiring.
                    // Do not send, resize or stop until the writer is verified.
                    let current = matches!(self.client.call(Action::List),
                        Ok(Reply::Sessions(rows)) if rows.iter().any(|row| row.id == session
                        && row.pid == pid && !row.ended && row.agent_item() && row.cli.is_some()));
                    if !current {
                        let _ = self.release();
                        bail!("The agent terminal changed. Reopen it from Agents.");
                    }
                }
                self.input = Some(next_input);
                self.grid = None;
                self.handed_back = false;
                Ok(())
            }
            Reply::Error(error) if error == HELD => {
                bail!("Another window or terminal is typing here. Try again once it stops.")
            }
            Reply::Error(error) => bail!("{error}"),
            _ => bail!("Could not acquire input"),
        }
    }
}
