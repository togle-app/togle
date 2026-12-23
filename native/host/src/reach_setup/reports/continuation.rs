//! One explicit Continue action from an authorized paired Chat. The owner
//! holds the actual resume record. The remote device only receives a ticket.
use super::{Control, Peer, REQUEST_WINDOW, Scope, cli, codex, read_id, receipt};
use anyhow::{Context, Result, ensure};
use base64::Engine;
use serde::Deserialize;
use serde_json::Value;
use std::path::Path;
use togle_native_reach::DeviceKind;
use togle_session::{CliContinuation, Provider, SecretText, Session};

// Terminal input and opening a stopped CLI are different operations. A
// secondary computer may have a keyboard grant without managing the host.
fn may_continue(peer: &Peer<'_>, provider: Provider) -> bool {
    eligible(
        peer.pass.role,
        peer.pass.keys.device == peer.book.owner().device,
        std::env::var_os("TOGLE_NATIVE_HEADLESS").is_some(),
        provider,
    )
}

fn eligible(role: DeviceKind, manager: bool, server: bool, provider: Provider) -> bool {
    let controller = role == DeviceKind::Phone || (role == DeviceKind::Computer && manager);
    controller
        && match provider {
            Provider::Claude => true,
            Provider::Codex => server,
            Provider::Hermes => false,
        }
}

pub(super) struct Offer {
    scope: Scope,
    connection: String,
    expires: u64,
    ticket: CliContinuation,
    target: cli::ReviewedCli,
}

#[derive(Deserialize)]
#[serde(tag = "what", rename_all = "kebab-case", deny_unknown_fields)]
enum Request {
    ContinueCli {
        task: String,
        token: SecretText,
        conversation: String,
    },
}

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
        self.continuations
            .retain(|_, offer| offer.expires > peer.now);
        let key = (peer.pass.keys.device.clone(), session.id);
        if let Some(offer) = self.continuations.get(&key)
            && offer.scope == *scope
            && offer.connection == peer.connection
            && offer.ticket.conversation == conversation
            && offer.target == target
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
            },
        );
        Some(ticket)
    }

    pub(crate) fn forget_continuation(&mut self, session: u64) {
        self.continuations.retain(|(_, id), _| *id != session);
    }

    pub(crate) fn take_continuation(
        &mut self,
        peer: &Peer<'_>,
        folder: &Path,
        note: &Value,
    ) -> Result<cli::ReviewedCli> {
        let unavailable = "This saved session changed. Check it and try again.";
        let at = note["at"].as_u64().context(unavailable)?;
        ensure!(
            note["kind"] == "act"
                && note["n"].as_str().is_some_and(receipt)
                && peer.now.saturating_sub(at) <= REQUEST_WINDOW
                && at <= peer.now.saturating_add(10_000),
            "{unavailable}"
        );
        let id = read_id(&note["act"], "task").context(unavailable)?;
        let Request::ContinueCli {
            task,
            token,
            conversation,
        } = serde_json::from_value(note["act"].clone())?;
        let key = (peer.pass.keys.device.clone(), id);
        let current = self.continuations.get(&key).context(unavailable)?;
        ensure!(
            task == id.to_string()
                && current.scope == Scope::new(peer, folder)
                && current.connection == peer.connection
                && current.expires > peer.now
                && current.target.session() == id
                && may_continue(peer, current.target.provider())
                && current.ticket.valid_for(Some(&conversation))
                && token.0 == current.ticket.token.0,
            "{unavailable}"
        );
        Ok(self.continuations.remove(&key).context(unavailable)?.target)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_supported_saved_handoffs_are_eligible() {
        for server in [false, true] {
            for provider in [Provider::Codex, Provider::Claude, Provider::Hermes] {
                let allowed =
                    provider == Provider::Claude || (server && provider == Provider::Codex);
                assert_eq!(
                    eligible(DeviceKind::Phone, false, server, provider),
                    allowed
                );
                assert_eq!(
                    eligible(DeviceKind::Computer, true, server, provider),
                    allowed
                );
                assert!(!eligible(DeviceKind::Computer, false, server, provider));
                assert!(!eligible(DeviceKind::Server, true, server, provider));
            }
        }
    }
}
