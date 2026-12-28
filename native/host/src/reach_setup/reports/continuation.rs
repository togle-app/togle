//! One explicit Continue action from an authorized paired Chat. The owner
//! holds the actual resume record. The remote device only receives a ticket.
use super::{Control, Peer, REQUEST_WINDOW, Scope, cli, codex, read_id, receipt};
use anyhow::{Context, Result, ensure};
use base64::Engine;
use serde::Deserialize;
use serde_json::Value;
use std::path::Path;
use togle_native_reach::DeviceKind;
use togle_session::{CliContinuation, CliTakeover, Provider, SecretText, Session};

// Terminal input and opening a stopped CLI are different operations. A
// secondary computer may have a keyboard grant without managing the host.
fn may_continue(peer: &Peer<'_>, provider: Provider) -> bool {
    eligible(
        peer.pass.role,
        peer.pass.keys.device == peer.book.owner().device,
        provider,
    )
}

// A verified CLI journal has the same launch checks on desktops and servers.
// Imported records and old archives without a verified binding are excluded
// by ReviewedCli. A new provider must opt in after its resume path is checked.
fn eligible(role: DeviceKind, manager: bool, provider: Provider) -> bool {
    let controller = role == DeviceKind::Phone || (role == DeviceKind::Computer && manager);
    controller
        && matches!(
            provider,
            Provider::Claude
                | Provider::Codex
                | Provider::Hermes
                | Provider::Grok
                | Provider::Antigravity
        )
}

/// Only the computer that manages a server can end a program over there.
fn may_take_over(peer: &Peer<'_>) -> bool {
    takeover_eligible(
        peer.pass.role,
        peer.pass.keys.device == peer.book.owner().device,
        std::env::var_os("TOGLE_NATIVE_HEADLESS").is_some(),
    )
}

fn takeover_eligible(role: DeviceKind, manager: bool, server: bool) -> bool {
    role == DeviceKind::Computer && manager && server
}

/// The program that ends for an offer.
#[derive(PartialEq, Eq)]
struct Program {
    /// Its number, when it began and whether it works.
    seen: (u32, Option<u64>, bool),
    /// What the agent in Togle starts with.
    flags: Vec<String>,
}

pub(super) struct Offer {
    scope: Scope,
    connection: String,
    expires: u64,
    ticket: CliContinuation,
    target: cli::ReviewedCli,
    program: Option<Program>,
}

#[derive(Deserialize)]
#[serde(tag = "what", rename_all = "kebab-case", deny_unknown_fields)]
enum Request {
    ContinueCli {
        task: String,
        token: SecretText,
        conversation: String,
    },
    TakeOverCli {
        task: String,
        token: SecretText,
        conversation: String,
        interrupt: bool,
    },
}

const UNAVAILABLE: &str = "This saved session changed. Check it and try again.";
const CHANGED: &str = "This Claude session changed. Check it and confirm the handoff again.";

impl Control {
    pub(super) fn offer_continuation(
        &mut self,
        peer: &Peer<'_>,
        scope: &Scope,
        session: &Session,
        journal: Option<&cli::Journal>,
        conversation: &str,
    ) -> Option<CliContinuation> {
        if !may_continue(peer, session.cli.as_ref()?.provider) {
            return None;
        }
        let target = cli::ReviewedCli::capture(&codex::dev_home().ok()?, session, journal)?;
        self.ticket(peer, scope, conversation, target, None)
    }

    /// A conversation that Claude Code runs in a terminal here.
    pub(super) fn offer_takeover(
        &mut self,
        peer: &Peer<'_>,
        scope: &Scope,
        session: &Session,
        conversation: &str,
    ) -> Option<CliTakeover> {
        if !may_take_over(peer) || !session.can_move_here() {
            return None;
        }
        let root = codex::dev_home().ok()?;
        let (target, terminal) = cli::ReviewedCli::in_terminal(&root, session)?;
        let program = Program {
            seen: terminal.seen(),
            flags: terminal.flags_for_device(),
        };
        let offer = if terminal.busy {
            None
        } else {
            Some(self.ticket(peer, scope, conversation, target, Some(program))?)
        };
        Some(CliTakeover {
            offer,
            interrupts: terminal.working,
        })
    }

    fn ticket(
        &mut self,
        peer: &Peer<'_>,
        scope: &Scope,
        conversation: &str,
        target: cli::ReviewedCli,
        program: Option<Program>,
    ) -> Option<CliContinuation> {
        self.continuations
            .retain(|_, offer| offer.expires > peer.now);
        let key = (peer.pass.keys.device.clone(), target.session());
        if let Some(offer) = self.continuations.get(&key)
            && offer.scope == *scope
            && offer.connection == peer.connection
            && offer.ticket.conversation == conversation
            && offer.target == target
            && offer.program == program
        {
            return Some(offer.ticket.clone());
        }
        if self.continuations.len() >= 256 {
            return None;
        }
        let mut random = [0; 32];
        getrandom::fill(&mut random).ok()?;
        let ticket = CliContinuation {
            token: SecretText(super::URL_SAFE_NO_PAD.encode(random)),
            conversation: conversation.to_owned(),
        };
        self.continuations.insert(
            key,
            Offer {
                scope: scope.clone(),
                connection: peer.connection.to_owned(),
                expires: peer.now.saturating_add(REQUEST_WINDOW),
                ticket: ticket.clone(),
                target,
                program,
            },
        );
        Some(ticket)
    }

    pub(crate) fn forget_continuation(&mut self, session: u64) {
        self.continuations.retain(|(_, id), _| *id != session);
    }

    /// The offer that a request names, while nothing about it changed.
    /// Returns too whether the request may end a turn.
    fn offer(&self, peer: &Peer<'_>, folder: &Path, note: &Value) -> Result<(&Offer, bool)> {
        let at = note["at"].as_u64().context(UNAVAILABLE)?;
        ensure!(
            note["kind"] == "act"
                && note["n"].as_str().is_some_and(receipt)
                && peer.now.saturating_sub(at) <= REQUEST_WINDOW
                && at <= peer.now.saturating_add(10_000),
            "{UNAVAILABLE}"
        );
        let id = read_id(&note["act"], "task").context(UNAVAILABLE)?;
        let (task, token, conversation, takes, interrupt) =
            match serde_json::from_value(note["act"].clone())? {
                Request::ContinueCli {
                    task,
                    token,
                    conversation,
                } => (task, token, conversation, false, false),
                Request::TakeOverCli {
                    task,
                    token,
                    conversation,
                    interrupt,
                } => (task, token, conversation, true, interrupt),
            };
        let key = (peer.pass.keys.device.clone(), id);
        let current = self.continuations.get(&key).context(UNAVAILABLE)?;
        let allowed = if takes {
            may_take_over(peer)
        } else {
            may_continue(peer, current.target.provider())
        };
        ensure!(
            task == id.to_string()
                && current.scope == Scope::new(peer, folder)
                && current.connection == peer.connection
                && current.expires > peer.now
                && current.target.session() == id
                && current.program.is_some() == takes
                && allowed
                && current.ticket.valid_for(Some(&conversation))
                && token.0 == current.ticket.token.0,
            "{UNAVAILABLE}"
        );
        Ok((current, interrupt))
    }

    /// Whether a device may end this program for the conversation.
    pub(crate) fn review_takeover(
        &self,
        peer: &Peer<'_>,
        folder: &Path,
        note: &Value,
        terminal: &cli::found::Takeover,
    ) -> Result<()> {
        let (offer, interrupt) = self.offer(peer, folder, note)?;
        ensure!(
            !terminal.busy
                && offer
                    .program
                    .as_ref()
                    .is_some_and(|program| program.seen == terminal.seen()),
            CHANGED
        );
        ensure!(
            interrupt || !terminal.working,
            "Confirm that you want to stop the current turn and take control."
        );
        Ok(())
    }

    /// The saved session of a request, and what its agent starts with.
    pub(crate) fn take_continuation(
        &mut self,
        peer: &Peer<'_>,
        folder: &Path,
        note: &Value,
    ) -> Result<(cli::ReviewedCli, Vec<String>)> {
        let (offer, _) = self.offer(peer, folder, note)?;
        let key = (peer.pass.keys.device.clone(), offer.target.session());
        let offer = self.continuations.remove(&key).context(UNAVAILABLE)?;
        let flags = offer.program.map(|program| program.flags);
        Ok((offer.target, flags.unwrap_or_default()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn phones_and_managers_can_continue_each_verified_cli() {
        for provider in Provider::ALL {
            assert!(eligible(DeviceKind::Phone, false, provider));
            assert!(eligible(DeviceKind::Computer, true, provider));
            assert!(!eligible(DeviceKind::Computer, false, provider));
            assert!(!eligible(DeviceKind::Server, true, provider));
        }
    }

    #[test]
    fn continuation_never_grants_takeover_of_a_running_desktop_session() {
        assert!(takeover_eligible(DeviceKind::Computer, true, true));
        assert!(!takeover_eligible(DeviceKind::Computer, true, false));
        for server in [false, true] {
            assert!(!takeover_eligible(DeviceKind::Computer, false, server));
            assert!(!takeover_eligible(DeviceKind::Phone, true, server));
            assert!(!takeover_eligible(DeviceKind::Server, true, server));
        }
    }
}
