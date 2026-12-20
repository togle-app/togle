use crate::{
    DeviceKeys, DeviceKind, EncryptedBox, Identity, PeerChannel, PeerContext, PendingHandshake,
    Roster, RosterUpdate,
};
use aes_gcm::{
    Aes256Gcm, KeyInit, Nonce,
    aead::{Aead, Payload},
};
use anyhow::{Context, Result, anyhow, bail, ensure};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use hkdf::Hkdf;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use x25519_dalek::{PublicKey, StaticSecret};
use zeroize::Zeroizing;

const HELLO: &str = "togle-reach-noise-hello-v1";
const HYBRID: &str = "togle-reach-noise-hybrid-v1";
const BOOTSTRAP_LIMIT: usize = 24 * 1024;

#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "kind")]
enum Note {
    #[serde(rename = "noise-hello")]
    Hello {
        token: String,
        signature: String,
        hybrid: Option<String>,
    },
    #[serde(rename = "noise-hybrid-offer")]
    Offer {
        initiator: String,
        responder: String,
        message: String,
    },
    #[serde(rename = "noise-hybrid-answer")]
    Answer {
        initiator: String,
        responder: String,
        offer: String,
        message: String,
    },
    #[serde(rename = "noise-confirm")]
    Confirm,
}

struct SentOffer {
    note: Note,
    pending: PendingHandshake,
    name: String,
}

struct SentAnswer {
    note: Note,
    name: String,
    channel: PeerChannel,
}

pub enum PeerMessage {
    Ignore,
    Send(Vec<EncryptedBox>),
    Application(serde_json::Value),
    Roster(Box<RosterUpdate>),
}

pub struct PeerExchange {
    peer: DeviceKeys,
    me: String,
    group: String,
    revision: u64,
    cipher: Aes256Gcm,
    hello: Note,
    token: String,
    other_token: Option<String>,
    offer: Option<SentOffer>,
    answer: Option<SentAnswer>,
    channel: Option<PeerChannel>,
    acknowledged: Option<(String, String)>,
    closed: bool,
}

impl PeerExchange {
    pub fn begin(
        own: &Identity,
        roster: &Roster,
        peer: &str,
        now: u64,
    ) -> Result<(Self, EncryptedBox)> {
        let local = own.public_keys();
        let own_pass = roster
            .trusted(&local.device, now)
            .context("The local device needs a current membership")?;
        let remote = roster
            .trusted(peer, now)
            .context("This device has no current membership")?;
        ensure!(
            local == own_pass.keys
                && local.device != peer
                && (own_pass.role != DeviceKind::Server || remote.role != DeviceKind::Server),
            "These two devices cannot share a connection"
        );
        let group = roster.owner().device.clone();
        let mut random = [0; 16];
        getrandom::fill(&mut random)
            .map_err(|_| anyhow!("Could not prepare the device connection"))?;
        let token = URL_SAFE_NO_PAD.encode(random);
        let context = token_body(&group, &local.device, peer, &token)?;
        let exchange = Self {
            cipher: pair_cipher(own, &local.device, &remote.keys)?,
            peer: remote.keys.clone(),
            me: local.device,
            group,
            revision: roster.revision(),
            hello: Note::Hello {
                token: token.clone(),
                signature: own.sign_text(&format!("{HELLO}\n{context}")),
                hybrid: Some(own.sign_text(&format!("{HYBRID}\n{context}"))),
            },
            token,
            other_token: None,
            offer: None,
            answer: None,
            channel: None,
            acknowledged: None,
            closed: false,
        };
        let hello = exchange.seal_bootstrap(&exchange.hello)?;
        Ok((exchange, hello))
    }

    pub fn ready(&self) -> bool {
        self.channel.is_some() && !self.closed
    }

    pub fn connection_id(&self) -> &str {
        &self.token
    }

    pub fn greet(&mut self, roster: &Roster, now: u64) -> Result<EncryptedBox> {
        self.check(roster, now)?;
        self.seal_bootstrap(&self.hello)
    }

    pub fn seal(
        &mut self,
        message: &impl Serialize,
        roster: &Roster,
        now: u64,
    ) -> Result<EncryptedBox> {
        self.check(roster, now)?;
        let channel = self
            .channel
            .as_mut()
            .context("The secure device connection is still opening")?;
        channel.seal(&serde_json::to_vec(message)?)
    }

    pub fn receive(
        &mut self,
        own: &Identity,
        roster: &Roster,
        now: u64,
        packet: EncryptedBox,
    ) -> Result<PeerMessage> {
        self.check(roster, now)?;
        ensure!(
            own.public_keys().device == self.me
                && packet.from == self.peer.device
                && packet.to == self.me,
            "This device message belongs to a different pairing"
        );
        if let Some(channel) = &mut self.channel
            && channel.accepts(&packet)
        {
            return application(&channel.open(packet)?);
        }
        if let Some(answer) = &mut self.answer
            && answer.channel.accepts(&packet)
        {
            let raw = answer.channel.open(packet)?;
            let event = application(&raw)?;
            self.channel = self.answer.take().map(|answer| answer.channel);
            return Ok(event);
        }
        let raw = self.open_bootstrap(packet)?;
        let Ok(note) = serde_json::from_slice(&raw) else {
            return match serde_json::from_slice::<serde_json::Value>(&raw) {
                Ok(value) if value["kind"] == "book" => {
                    let book = serde_json::from_value(value)?;
                    Ok(PeerMessage::Roster(Box::new(book)))
                }
                _ => Ok(PeerMessage::Ignore),
            };
        };
        match note {
            Note::Hello {
                token,
                signature,
                hybrid,
            } => self.hello_received(own, token, &signature, hybrid.as_deref()),
            Note::Offer {
                initiator,
                responder,
                message,
            } => self.offer_received(own, initiator, responder, &message),
            Note::Answer {
                initiator,
                responder,
                offer,
                message,
            } => self.answer_received(initiator, responder, &offer, &message),
            Note::Confirm => Ok(PeerMessage::Ignore),
        }
    }

    fn hello_received(
        &mut self,
        own: &Identity,
        token: String,
        signature: &str,
        hybrid: Option<&str>,
    ) -> Result<PeerMessage> {
        ensure!(
            token.len() == 22 && URL_SAFE_NO_PAD.decode(&token)?.len() == 16,
            "Invalid handshake token"
        );
        let context = token_body(&self.group, &self.peer.device, &self.me, &token)?;
        self.peer
            .verify_text(&format!("{HELLO}\n{context}"), signature)?;
        let hybrid = hybrid.context("Update the paired device to enable secure device access")?;
        self.peer
            .verify_text(&format!("{HYBRID}\n{context}"), hybrid)?;
        let first_hello = self.other_token.as_ref() != Some(&token);
        if first_hello {
            if self.ready() {
                self.close();
                bail!("The other device reconnected. Open a fresh secure connection.");
            }
            self.other_token = Some(token);
            self.offer = None;
            self.answer = None;
        } else if self.ready() {
            return Ok(PeerMessage::Ignore);
        }

        let mut out = Vec::new();
        if first_hello {
            out.push(self.seal_bootstrap(&self.hello)?);
        }
        if self.me < self.peer.device {
            if self.offer.is_none() {
                let context = self.context(true)?;
                let (pending, message) = PendingHandshake::offer(own, &self.peer, context)?;
                let name = offer_name(&message);
                let note = Note::Offer {
                    initiator: self.token.clone(),
                    responder: self.remote_token()?.into(),
                    message,
                };
                self.offer = Some(SentOffer {
                    note,
                    pending,
                    name,
                });
            }
            if let Some(offer) = &self.offer {
                out.push(self.seal_bootstrap(&offer.note)?);
            }
        } else if let Some(answer) = &self.answer {
            out.push(self.seal_bootstrap(&answer.note)?);
        }
        Ok(PeerMessage::Send(out))
    }

    fn offer_received(
        &mut self,
        own: &Identity,
        initiator: String,
        responder: String,
        message: &str,
    ) -> Result<PeerMessage> {
        if self.me < self.peer.device
            || self.ready()
            || initiator != self.remote_token()?
            || responder != self.token
        {
            return Ok(PeerMessage::Ignore);
        }
        let name = offer_name(message);
        if let Some(answer) = &self.answer {
            ensure!(
                answer.name == name,
                "The device changed its handshake offer"
            );
            return Ok(PeerMessage::Send(vec![self.seal_bootstrap(&answer.note)?]));
        }
        let (channel, message) =
            PendingHandshake::answer(own, &self.peer, self.context(false)?, message)?;
        let note = Note::Answer {
            initiator,
            responder,
            offer: name.clone(),
            message,
        };
        let packet = self.seal_bootstrap(&note)?;
        self.answer = Some(SentAnswer {
            note,
            name,
            channel,
        });
        Ok(PeerMessage::Send(vec![packet]))
    }

    fn answer_received(
        &mut self,
        initiator: String,
        responder: String,
        name: &str,
        message: &str,
    ) -> Result<PeerMessage> {
        if self.me > self.peer.device
            || initiator != self.token
            || responder != self.remote_token()?
        {
            return Ok(PeerMessage::Ignore);
        }
        let confirm = serde_json::to_vec(&Note::Confirm)?;
        if let Some(channel) = &mut self.channel
            && self
                .acknowledged
                .as_ref()
                .is_some_and(|(offer, answer)| offer == name && answer == message)
        {
            return Ok(PeerMessage::Send(vec![channel.seal(&confirm)?]));
        }
        let Some(offer) = self.offer.take_if(|offer| offer.name == name) else {
            return Ok(PeerMessage::Ignore);
        };
        let mut channel = offer.pending.finish(message)?;
        let confirm = channel.seal(&confirm)?;
        self.acknowledged = Some((name.into(), message.into()));
        self.channel = Some(channel);
        Ok(PeerMessage::Send(vec![confirm]))
    }

    fn check(&mut self, roster: &Roster, now: u64) -> Result<()> {
        let live = !self.closed
            && roster.revision() == self.revision
            && roster.owner().device == self.group
            && roster.trusted(&self.me, now).is_some()
            && roster
                .trusted(&self.peer.device, now)
                .is_some_and(|pass| pass.keys == self.peer);
        if !live {
            self.close();
            bail!("The device membership changed. Open a fresh secure connection.");
        }
        Ok(())
    }

    fn close(&mut self) {
        self.closed = true;
        self.channel = None;
        self.answer = None;
        self.offer = None;
        self.acknowledged = None;
    }

    fn context(&self, initiator: bool) -> Result<PeerContext<'_>> {
        let remote = self.remote_token()?;
        let (first, second) = if initiator {
            (self.token.as_str(), remote)
        } else {
            (remote, self.token.as_str())
        };
        Ok(PeerContext {
            group: &self.group,
            initiator_token: first,
            responder_token: second,
        })
    }

    fn remote_token(&self) -> Result<&str> {
        self.other_token
            .as_deref()
            .context("The other device has not finished its greeting")
    }

    fn seal_bootstrap(&self, note: &Note) -> Result<EncryptedBox> {
        let mut nonce = [0; 12];
        getrandom::fill(&mut nonce)
            .map_err(|_| anyhow!("Could not prepare the device greeting"))?;
        let plain = serde_json::to_vec(note)?;
        let body = self
            .cipher
            .encrypt(
                &Nonce::from(nonce),
                Payload {
                    msg: &plain,
                    aad: bootstrap_aad(&self.me, &self.peer.device).as_bytes(),
                },
            )
            .map_err(|_| anyhow!("Could not seal the device greeting"))?;
        Ok(EncryptedBox {
            from: self.me.clone(),
            to: self.peer.device.clone(),
            nonce: URL_SAFE_NO_PAD.encode(nonce),
            ciphertext: URL_SAFE_NO_PAD.encode(body),
        })
    }

    fn open_bootstrap(&self, packet: EncryptedBox) -> Result<Zeroizing<Vec<u8>>> {
        ensure!(
            packet.nonce.len() == 16 && packet.ciphertext.len() <= BOOTSTRAP_LIMIT,
            "The device greeting is invalid"
        );
        let nonce: [u8; 12] = URL_SAFE_NO_PAD
            .decode(packet.nonce)?
            .try_into()
            .map_err(|_| anyhow!("Invalid greeting nonce"))?;
        let body = URL_SAFE_NO_PAD.decode(packet.ciphertext)?;
        self.cipher
            .decrypt(
                &Nonce::from(nonce),
                Payload {
                    msg: &body,
                    aad: bootstrap_aad(&self.peer.device, &self.me).as_bytes(),
                },
            )
            .map(Zeroizing::new)
            .map_err(|_| anyhow!("The device greeting did not open"))
    }
}

fn pair_cipher(own: &Identity, local: &str, peer: &DeviceKeys) -> Result<Aes256Gcm> {
    let private = StaticSecret::from(*own.agreement_secret());
    let public = PublicKey::from(peer.agreement_bytes()?);
    let shared = private.diffie_hellman(&public);
    ensure!(shared.was_contributory(), "Invalid device agreement key");
    let pair = if local < peer.device.as_str() {
        format!("{local}|{}", peer.device)
    } else {
        format!("{}|{local}", peer.device)
    };
    let mut key = Zeroizing::new([0; 32]);
    Hkdf::<Sha256>::new(Some(pair.as_bytes()), shared.as_bytes())
        .expand(b"togle-reach-lock-v1", key.as_mut())
        .map_err(|_| anyhow!("Could not prepare the pairing key"))?;
    Ok(Aes256Gcm::new((&*key).into()))
}

fn bootstrap_aad(from: &str, to: &str) -> String {
    format!("togle-reach-v1|{from}|{to}")
}

fn token_body(group: &str, from: &str, to: &str, token: &str) -> Result<String> {
    Ok(serde_json::to_string(&[group, from, to, token])?)
}

fn offer_name(message: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(message.as_bytes()))
}

fn application(bytes: &[u8]) -> Result<PeerMessage> {
    let message: serde_json::Value = serde_json::from_slice(bytes)?;
    let kind = message["kind"].as_str().context("Invalid device message")?;
    Ok(if kind.starts_with("noise-") {
        PeerMessage::Ignore
    } else if kind == "book" {
        PeerMessage::Roster(serde_json::from_value(message)?)
    } else {
        PeerMessage::Application(message)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    #[test]
    fn peer_actions_require_an_authenticated_channel_and_current_membership() -> Result<()> {
        let owner = Identity::fixture(9);
        let phone = Identity::fixture(23);
        let mut roster = crate::roster::tests::fixture(&owner, &phone)?;
        let (mut first, first_hello) =
            PeerExchange::begin(&owner, &roster, &phone.public_keys().device, 100)?;
        let (mut second, second_hello) =
            PeerExchange::begin(&phone, &roster, &owner.public_keys().device, 100)?;
        let note = serde_json::json!({ "kind": "fixture" });
        assert!(first.seal(&note, &roster, 100).is_err());
        let mut pending = VecDeque::from([(false, first_hello), (true, second_hello)]);
        for _ in 0..20 {
            let Some((send_to_first, message)) = pending.pop_front() else {
                break;
            };
            let event = if send_to_first {
                first.receive(&owner, &roster, 100, message)?
            } else {
                second.receive(&phone, &roster, 100, message)?
            };
            if let PeerMessage::Send(frames) = event {
                pending.extend(frames.into_iter().map(|frame| (!send_to_first, frame)));
            }
        }
        assert!(first.ready() && second.ready());
        let sent = first.seal(&note, &roster, 100)?;
        assert!(
            matches!(second.receive(&phone, &roster, 100, sent)?, PeerMessage::Application(received) if received == note)
        );
        let queued = second.seal(&note, &roster, 100)?;
        roster.remove(&owner, &phone.public_keys().device, 101)?;
        assert!(first.receive(&owner, &roster, 101, queued).is_err());
        assert!(!first.ready());
        Ok(())
    }
}
