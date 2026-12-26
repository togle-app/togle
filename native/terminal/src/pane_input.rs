//! A session survives a continuation, but its terminal writer must
//! belong to the exact process the user saw. Ordinary shells have unique,
//! non-reusable session IDs and never use the agent attachment action.
use crate::Live;
use anyhow::{Result, bail};
use togle_session::{Action, Reply};

/// What the host says when someone else types there.
const HELD: &str = "Another client holds input";

impl Live {
    pub(super) fn take_input(&mut self) -> Result<()> {
        let next = acquire(self.client.idle()?, self.session, self.agent_pid)?;
        self.input = Some(next);
        self.grid = None;
        self.handed_back = false;
        Ok(())
    }
}

pub(crate) fn acquire(
    client: &mut togle_native_host::Client,
    session: u64,
    agent_pid: Option<u32>,
) -> Result<u64> {
    let mut verify_legacy = None;
    let action = match agent_pid {
        Some(pid) => {
            // The first claim can precede the first screen read, including
            // when restoring an active pane after a Dev window update.
            if !client.supports_hand_back() {
                client.call(Action::HostInfo)?;
            }
            if client.supports_hand_back() {
                Action::AttachAgent { session, pid }
            } else {
                verify_legacy = Some(pid);
                Action::Acquire { session }
            }
        }
        None => Action::Acquire { session },
    };
    match client.call(action)? {
        Reply::Acquired { next_input } => {
            if let Some(pid) = verify_legacy {
                // Earlier hosts can only check the identity after acquiring.
                // Do not send, resize or stop until the writer is verified.
                let current = matches!(client.call(Action::List),
                        Ok(Reply::Sessions(rows)) if rows.iter().any(|row| row.id == session
                        && row.pid == pid && !row.ended && row.agent_item() && row.cli.is_some()));
                if !current {
                    let _ = client.call(Action::Release { session });
                    bail!("The agent terminal changed. Reopen it from Sessions.");
                }
            }
            Ok(next_input)
        }
        Reply::Error(error) if error == HELD => {
            bail!("Another window or terminal is typing here. Try again once it stops.")
        }
        Reply::Error(error) => bail!("{error}"),
        _ => bail!("Could not start typing in this terminal. Try again."),
    }
}
