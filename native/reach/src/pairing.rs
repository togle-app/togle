use crate::{
    BookData, Confirmation, DeviceKeys, DeviceKind, Identity, Invitation, MemberPass, Offer,
    PairRole, Pass, PresenceKey, Roster,
};
use aes_gcm::{
    Aes256Gcm, KeyInit, Nonce,
    aead::{Aead, Payload},
};
use anyhow::{Context, Result, anyhow, bail, ensure};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use zeroize::Zeroizing;

mod invited;
mod legacy_phone;
pub use invited::OpenInvitation;

const ROOM_BYTES: usize = 16 * 1024;
const SEND: &[u8] = b"togle-reach-v1|pairing-new-device|pairing-computer";
const RECEIVE: &[u8] = b"togle-reach-v1|pairing-computer|pairing-new-device";

#[derive(Clone, Deserialize, Serialize)]
pub struct Candidate {
    #[serde(flatten)]
    pub keys: DeviceKeys,
    pub kind: DeviceKind,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub presence: Option<PresenceKey>,
}

#[derive(Deserialize, Serialize)]
struct Welcome {
    pass: Pass,
    adder: Pass,
    book: BookData,
    #[serde(rename = "relayPass")]
    relay_pass: Credential,
}

impl Welcome {
    fn issue(
        roster: &Roster,
        pass: &Pass,
        account: &str,
        manager: &Identity,
        now: u64,
    ) -> Result<Self> {
        let adder = roster
            .trusted(&manager.public_keys().device, now)
            .context("The managing device is unavailable")?;
        Ok(Self {
            pass: pass.clone(),
            adder: adder.clone(),
            book: roster.snapshot(),
            relay_pass: Credential {
                account: account.into(),
                pass: MemberPass::issue(manager, account, pass)?,
            },
        })
    }
}

fn sealed_welcome(key: &[u8; 32], welcome: &Welcome) -> Result<String> {
    let contents = Zeroizing::new(serde_json::to_vec(welcome)?);
    let (nonce, ciphertext) = seal(key, &contents, RECEIVE)?;
    let frame = serde_json::to_string(&Message::Welcome { nonce, ciphertext })?;
    ensure!(
        frame.len() <= ROOM_BYTES,
        "The device roster is too large for this invitation"
    );
    Ok(frame)
}

#[derive(Deserialize, Serialize)]
struct Credential {
    account: String,
    pass: String,
}

#[derive(Deserialize)]
pub struct RosterUpdate {
    book: BookData,
    #[serde(rename = "relayPass")]
    relay_pass: Option<Credential>,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "step", rename_all = "snake_case")]
enum Message {
    Share {
        share: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        confirm: Option<String>,
    },
    Confirm {
        confirm: String,
    },
    Me {
        nonce: String,
        #[serde(rename = "box")]
        ciphertext: String,
    },
    Welcome {
        nonce: String,
        #[serde(rename = "box")]
        ciphertext: String,
    },
    Wrong,
    No,
    Done,
}

enum State {
    Waiting(Offer),
    Confirming(Confirmation),
    Reviewing(Zeroizing<[u8; 32]>),
    Closed,
}

enum InviteState {
    Waiting(Offer),
    Confirmed(Zeroizing<[u8; 32]>),
    Reviewing(Zeroizing<[u8; 32]>, Candidate),
    Welcomed,
    Closed,
}

pub struct InviteExchange(InviteState);

pub enum InviteProgress {
    Reply(String),
    Review,
    Done,
}

impl InviteExchange {
    pub fn open(invitation: Invitation, session: &[u8]) -> Result<(Self, String)> {
        let offer = invitation.offer(session, PairRole::Initiator)?;
        let share = serde_json::to_string(&Message::Share {
            share: offer.share(),
            confirm: None,
        })?;
        Ok((Self(InviteState::Waiting(offer)), share))
    }

    pub fn receive(&mut self, data: &str) -> Result<InviteProgress> {
        let state = std::mem::replace(&mut self.0, InviteState::Closed);
        ensure!(
            data.len() <= ROOM_BYTES,
            "The invitation reply is too large"
        );
        let message = serde_json::from_str(data).context("The invitation response was invalid")?;
        match (state, message) {
            (
                InviteState::Waiting(offer),
                Message::Share {
                    share,
                    confirm: Some(proof),
                },
            ) => {
                let confirmation = offer.receive(&share)?;
                let confirm = confirmation.proof();
                self.0 = InviteState::Confirmed(confirmation.receive(&proof)?);
                Ok(InviteProgress::Reply(serde_json::to_string(
                    &Message::Confirm { confirm },
                )?))
            }
            (InviteState::Confirmed(key), Message::Me { nonce, ciphertext }) => {
                let mut candidate: Candidate =
                    serde_json::from_slice(&unseal(&key, nonce, ciphertext, SEND)?)?;
                candidate.keys.verify_id()?;
                candidate.name = candidate.name.trim().to_owned();
                ensure!(
                    valid_name(&candidate.name),
                    "The other device sent an invalid name"
                );
                self.0 = InviteState::Reviewing(key, candidate);
                Ok(InviteProgress::Review)
            }
            (InviteState::Welcomed, Message::Done) => Ok(InviteProgress::Done),
            _ => bail!("The invitation exchange was out of order"),
        }
    }

    pub fn candidate(&self) -> Option<&Candidate> {
        match &self.0 {
            InviteState::Reviewing(_, candidate) => Some(candidate),
            _ => None,
        }
    }

    pub fn welcome(
        &mut self,
        roster: &Roster,
        pass: &Pass,
        account: &str,
        manager: &Identity,
        now: u64,
    ) -> Result<String> {
        let InviteState::Reviewing(key, candidate) =
            std::mem::replace(&mut self.0, InviteState::Closed)
        else {
            bail!("There is no device waiting for approval");
        };
        ensure!(
            candidate.keys == pass.keys
                && candidate.kind == pass.role
                && roster
                    .trusted(&pass.keys.device, now)
                    .is_some_and(
                        |member| member.keys == pass.keys && member.issued_at == pass.issued_at
                    ),
            "The membership does not match the device being reviewed"
        );
        let welcome = Welcome::issue(roster, pass, account, manager, now)?;
        let frame = sealed_welcome(&key, &welcome)?;
        self.0 = InviteState::Welcomed;
        Ok(frame)
    }
}

fn valid_name(name: &str) -> bool {
    !name.is_empty() && name.encode_utf16().count() <= 60 && !name.chars().any(char::is_control)
}

/// One attempt. A malformed, declined or out-of-order frame consumes the invitation.
pub struct JoinExchange {
    state: State,
    candidate: Candidate,
}

pub enum JoinProgress {
    Reply(String),
    Joined(Box<JoinedDevice>),
}

pub struct JoinedDevice {
    pub roster: Roster,
    pub relay_pass: MemberPass,
    pub acknowledgement: String,
}

#[derive(Serialize)]
struct MembershipSnapshot<'a> {
    format: u8,
    scope: &'a str,
    signing: &'a [u8; 32],
    agreement: &'a [u8; 32],
    owner: &'a DeviceKeys,
    kind: DeviceKind,
    roster: BookData,
    account: &'a str,
    relay_pass: &'a str,
}

#[derive(Deserialize)]
struct SavedMembership {
    format: u8,
    scope: String,
    signing: [u8; 32],
    agreement: [u8; 32],
    owner: DeviceKeys,
    kind: DeviceKind,
    roster: BookData,
    account: String,
    relay_pass: String,
}

impl SavedMembership {
    fn read(data: &str, scope: &str) -> Result<Self> {
        ensure!(
            data.len() <= 256 * 1024,
            "The saved device book is too large"
        );
        let saved: Self =
            serde_json::from_str(data).map_err(|_| anyhow!("Could not read the saved pairing"))?;
        ensure!(
            saved.format == 1 && saved.scope == scope,
            "This pairing belongs to another Togle service"
        );
        Ok(saved)
    }
}

impl Drop for SavedMembership {
    fn drop(&mut self) {
        use zeroize::Zeroize;
        self.signing.zeroize();
        self.agreement.zeroize();
        self.relay_pass.zeroize();
    }
}

impl JoinedDevice {
    /// Verify an Expo phone's original pairing from its protected platform store.
    ///
    /// The caller must authenticate the account and establish the source realm
    /// independently of the two legacy records.
    pub fn migrate_legacy_phone(
        identity: &str,
        book: &str,
        authenticated_user: &str,
        source_scope: &str,
        target_scope: &str,
        now: u64,
    ) -> Result<Zeroizing<String>> {
        legacy_phone::convert_membership(
            identity,
            book,
            authenticated_user,
            source_scope,
            target_scope,
            now,
        )
    }

    pub fn renew_manager(&mut self, identity: &Identity, at: u64) -> Result<bool> {
        let owner = identity.public_keys();
        if self.roster.owner() != &owner {
            return Ok(false);
        }
        let pass = self
            .roster
            .trusted(&owner.device, at)
            .context("The managing membership expired")?;
        if pass.expires_at.saturating_sub(at) > 86_400_000 {
            return Ok(false);
        }
        let roster = self.roster.renew(identity, at, at)?;
        let relay = Self::manager_credential(&roster, self.relay_pass.account_id(), identity, at)?;
        self.roster = roster;
        self.relay_pass = relay;
        Ok(true)
    }

    fn manager_credential(
        roster: &Roster,
        account: &str,
        manager: &Identity,
        at: u64,
    ) -> Result<MemberPass> {
        let owner = manager.public_keys();
        let pass = roster
            .trusted(&owner.device, at)
            .context("Could not renew the managing computer")?;
        let credential = MemberPass::issue(manager, account, pass)?;
        MemberPass::verify(
            owner,
            account.into(),
            credential,
            manager,
            DeviceKind::Computer,
            at,
        )
    }
    pub fn verify_saved_replacement(
        &self,
        previous: &str,
        scope: &str,
        relay: &crate::RelayEndpoint,
        now: u64,
    ) -> Result<()> {
        let saved = SavedMembership::read(previous, scope)?;
        ensure!(
            self.relay_pass.account_id() == saved.account,
            "The replacement belongs to another Togle account"
        );
        // The same computer invites this device again, after it removed it or
        // after the lease ran out. The group keeps its owner.
        if saved.owner == *self.roster.owner() {
            return Ok(());
        }
        let expires = saved
            .roster
            .members
            .iter()
            .find(|pass| pass.keys == saved.owner)
            .context("The saved group has no owner membership")?
            .expires_at;
        // The old lease only anchors the existing recovery proof. It is never
        // restored as a live relay credential.
        let then = now.min(
            expires
                .checked_sub(1)
                .context("The saved membership time is invalid")?,
        );
        let previous = Roster::open(saved.owner.clone(), saved.roster.clone(), then)?;
        let book = previous.replacement(
            self.roster.snapshot(),
            self.relay_pass.account_id(),
            relay.origin(),
            now,
        )?;
        ensure!(
            book.owner() == self.roster.owner(),
            "The invitation does not match the replacement computer"
        );
        Ok(())
    }
    pub fn roster_note(
        &self,
        manager: &Identity,
        device: &str,
        now: u64,
    ) -> Result<serde_json::Value> {
        ensure!(
            manager.public_keys() == *self.roster.owner(),
            "Use the managing computer"
        );
        let member = self
            .roster
            .trusted(device, now)
            .context("The device membership expired")?;
        let account = self.relay_pass.account_id();
        let pass = MemberPass::issue(manager, account, member)?;
        Ok(
            serde_json::json!({ "kind": "book", "book": self.roster.snapshot(), "relayPass": { "account": account, "pass": pass } }),
        )
    }

    /// Renew a lease only for the same membership and account. A removed or
    /// re-added device needs a fresh invitation.
    pub fn update_roster(
        &mut self,
        identity: &Identity,
        source: &str,
        update: RosterUpdate,
        now: u64,
    ) -> Result<bool> {
        let local = identity.public_keys().device;
        let previous = self
            .roster
            .trusted(&local, now)
            .context("The current device membership is unavailable")?
            .membership();
        let revision = self.roster.revision();
        self.roster.merge(update.book, now)?;
        let pass = self
            .roster
            .trusted(&local, now)
            .filter(|member| member.membership() == previous)
            .context("The managing computer must invite this device again")?;
        if self.relay_pass.matches_membership(pass) {
            return Ok(revision != self.roster.revision());
        }
        let credentials = update
            .relay_pass
            .filter(|credential| {
                self.roster.owner().device == source
                    && self.relay_pass.account_id() == credential.account
            })
            .context("Waiting for the managing computer to renew this device")?;
        let renewed = MemberPass::verify(
            self.roster.owner().clone(),
            credentials.account,
            credentials.pass,
            identity,
            pass.role,
            now,
        )?;
        ensure!(
            renewed.matches_membership(pass),
            "The renewed relay pass does not match this device"
        );
        self.relay_pass = renewed;
        Ok(true)
    }

    /// Callers write this value to the operating system's credential store before
    /// acknowledging the invitation. Scope identifies the exact channel and relay.
    pub fn store_payload(
        &self,
        identity: &Identity,
        scope: &str,
        now: u64,
    ) -> Result<Zeroizing<String>> {
        let pass = self
            .roster
            .trusted(&identity.public_keys().device, now)
            .context("The current device membership is unavailable")?;
        ensure!(
            self.relay_pass.matches_membership(pass) && !scope.is_empty() && scope.len() <= 256,
            "This enrollment is not bound to the active Dev channel"
        );
        let (account, relay_pass) = self.relay_pass.credentials();
        let signing = identity.signing_secret();
        let agreement = identity.agreement_secret();
        Ok(Zeroizing::new(serde_json::to_string(
            &MembershipSnapshot {
                format: 1,
                scope,
                signing: &signing,
                agreement: &agreement,
                owner: self.roster.owner(),
                kind: pass.role,
                roster: self.roster.snapshot(),
                account,
                relay_pass,
            },
        )?))
    }

    /// What a device keeps when its membership ended: the computer that
    /// managed its group, and the key that proves a replacement for it. This
    /// opens no connection.
    pub fn ended_payload(&self, scope: &str) -> Result<Zeroizing<String>> {
        ensure!(
            !scope.is_empty() && scope.len() <= 256,
            "This enrollment is not bound to the active Dev channel"
        );
        Ok(Zeroizing::new(serde_json::to_string(
            &MembershipSnapshot {
                format: 1,
                scope,
                signing: &[0; 32],
                agreement: &[0; 32],
                owner: self.roster.owner(),
                kind: self.relay_pass.kind(),
                roster: self.roster.snapshot(),
                account: self.relay_pass.account_id(),
                relay_pass: "",
            },
        )?))
    }

    /// The devices that a saved group names, of any Togle service. This proves
    /// nothing about them and only tells whose group a device is in.
    pub fn named(data: &str) -> Result<BTreeSet<String>> {
        let saved: SavedMembership =
            serde_json::from_str(data).map_err(|_| anyhow!("Could not read the saved pairing"))?;
        let members = saved.roster.members.iter();
        Ok(members.map(|pass| pass.keys.device.clone()).collect())
    }

    /// Whether this is what a device keeps after its membership ended.
    pub fn has_ended(data: &str, scope: &str) -> Result<bool> {
        Ok(SavedMembership::read(data, scope)?.relay_pass.is_empty())
    }

    pub fn restore(data: &str, scope: &str, now: u64) -> Result<(Identity, Self)> {
        let mut saved = SavedMembership::read(data, scope)?;
        let identity = Identity::from_secret(&saved.signing, &saved.agreement);
        let roster = Roster::open(saved.owner.clone(), saved.roster.clone(), now)?;
        let relay_pass = MemberPass::verify(
            saved.owner.clone(),
            std::mem::take(&mut saved.account),
            std::mem::take(&mut saved.relay_pass),
            &identity,
            saved.kind,
            now,
        )?;
        let pass = roster
            .trusted(&identity.public_keys().device, now)
            .context("The saved pairing expired")?;
        ensure!(
            relay_pass.matches_membership(pass),
            "The saved pairing needs a new relay pass"
        );
        Ok((
            identity,
            Self {
                roster,
                relay_pass,
                acknowledgement: String::new(),
            },
        ))
    }

    /// Reopen an expired managing identity. Other devices still need current signed leases.
    pub fn restore_manager(data: &str, scope: &str, now: u64) -> Result<(Identity, Self)> {
        let mut saved = SavedMembership::read(data, scope)?;
        let manager = Identity::from_secret(&saved.signing, &saved.agreement);
        ensure!(
            saved.kind == DeviceKind::Computer && manager.public_keys() == saved.owner,
            "Use the saved managing computer for this Dev channel"
        );
        let expires = saved
            .roster
            .members
            .iter()
            .find(|pass| pass.keys == saved.owner)
            .context("The saved group has no owner membership")?
            .expires_at;
        let trusted_at = expires
            .checked_sub(1)
            .context("The saved membership time is invalid")?;
        ensure!(
            expires <= now,
            "The group needs a valid current managing membership"
        );
        let old = Roster::open(saved.owner.clone(), saved.roster.clone(), trusted_at)?;
        let lease = MemberPass::verify(
            saved.owner.clone(),
            saved.account.clone(),
            std::mem::take(&mut saved.relay_pass),
            &manager,
            DeviceKind::Computer,
            trusted_at,
        )?;
        let pass = old
            .trusted(&saved.owner.device, trusted_at)
            .context("The saved managing membership is invalid")?;
        ensure!(
            lease.matches_membership(pass),
            "The saved managing membership does not match the relay"
        );
        let roster = old.renew(&manager, trusted_at, now)?;
        let relay_pass = Self::manager_credential(&roster, &saved.account, &manager, now)?;
        Ok((
            manager,
            Self {
                roster,
                relay_pass,
                acknowledgement: String::new(),
            },
        ))
    }
}

impl JoinExchange {
    pub fn new(
        invitation: Invitation,
        session: &[u8],
        identity: &Identity,
        kind: DeviceKind,
        name: &str,
        presence: Option<PresenceKey>,
    ) -> Result<Self> {
        let name = name.trim();
        ensure!(valid_name(name), "Choose a device name up to 60 characters");
        let candidate = Candidate {
            keys: identity.public_keys(),
            kind,
            name: name.into(),
            presence,
        };
        Ok(Self {
            state: State::Waiting(invitation.offer(session, PairRole::Responder)?),
            candidate,
        })
    }

    pub fn receive(&mut self, data: &str, identity: &Identity, now: u64) -> Result<JoinProgress> {
        let state = std::mem::replace(&mut self.state, State::Closed);
        ensure!(
            identity.public_keys() == self.candidate.keys && data.len() <= ROOM_BYTES,
            "The pairing message does not belong to this device"
        );
        let message: Message =
            serde_json::from_str(data).context("The invitation response was invalid")?;
        match (state, message) {
            (
                State::Waiting(offer),
                Message::Share {
                    share,
                    confirm: None,
                },
            ) => {
                let ours = offer.share();
                let confirmation = offer.receive(&share)?;
                let reply = Message::Share {
                    share: ours,
                    confirm: Some(confirmation.proof()),
                };
                self.state = State::Confirming(confirmation);
                Ok(JoinProgress::Reply(serde_json::to_string(&reply)?))
            }
            (State::Confirming(awaited), Message::Confirm { confirm }) => {
                let key = awaited.receive(&confirm)?;
                let (nonce, ciphertext) = seal(&key, &serde_json::to_vec(&self.candidate)?, SEND)?;
                self.state = State::Reviewing(key);
                Ok(JoinProgress::Reply(serde_json::to_string(&Message::Me {
                    nonce,
                    ciphertext,
                })?))
            }
            (State::Reviewing(key), Message::Welcome { nonce, ciphertext }) => {
                let welcome: Welcome =
                    serde_json::from_slice(&unseal(&key, nonce, ciphertext, RECEIVE)?)?;
                let verified = self.confirm(identity, welcome, now)?;
                Ok(JoinProgress::Joined(Box::new(verified)))
            }
            (_, Message::No) => bail!("The managing computer declined the invitation"),
            (_, Message::Wrong) => {
                bail!("The invitation did not match. Start with a fresh invitation.")
            }
            _ => bail!("The invitation exchange was out of order"),
        }
    }

    fn confirm(&self, identity: &Identity, welcome: Welcome, now: u64) -> Result<JoinedDevice> {
        let owner = welcome.adder.keys.clone();
        ensure!(
            welcome.pass.keys == self.candidate.keys
                && welcome.pass.role == self.candidate.kind
                && welcome.adder.role == DeviceKind::Computer,
            "The managing computer sent a pass for another device"
        );
        let mut book = welcome.book;
        ensure!(
            book.owner.as_deref().is_none_or(|id| id == owner.device),
            "The invitation names a different managing computer"
        );
        book.owner = Some(owner.device.clone());
        let candidate = welcome.pass.keys.device.clone();
        let expected = serde_json::to_value(&welcome.pass)?;
        let pass = book
            .members
            .iter()
            .find(|pass| pass.keys.device == candidate)
            .context("The device book omitted this membership")?;
        ensure!(
            serde_json::to_value(pass)? == expected,
            "The invitation and device book gave different passes"
        );
        ensure!(
            book.members
                .iter()
                .any(|pass| pass.keys == owner && pass.role == DeviceKind::Computer),
            "The device book omitted its managing computer"
        );
        let roster = Roster::open(owner.clone(), book, now)?;
        ensure!(
            roster.trusted(&candidate, now).is_some(),
            "The invitation membership is unavailable"
        );
        let relay_pass = MemberPass::verify(
            owner,
            welcome.relay_pass.account,
            welcome.relay_pass.pass,
            identity,
            self.candidate.kind,
            now,
        )?;
        ensure!(
            relay_pass.matches_membership(&welcome.pass),
            "Relay admission does not match this pairing"
        );
        Ok(JoinedDevice {
            roster,
            relay_pass,
            acknowledgement: serde_json::to_string(&Message::Done)?,
        })
    }
}

fn seal(key: &[u8; 32], data: &[u8], direction: &[u8]) -> Result<(String, String)> {
    let mut nonce = [0; 12];
    getrandom::fill(&mut nonce).map_err(|_| anyhow!("Could not seal the invitation reply"))?;
    let ciphertext = Aes256Gcm::new(key.into())
        .encrypt(
            &Nonce::from(nonce),
            Payload {
                msg: data,
                aad: direction,
            },
        )
        .map_err(|_| anyhow!("Could not seal the invitation reply"))?;
    Ok((
        URL_SAFE_NO_PAD.encode(nonce),
        URL_SAFE_NO_PAD.encode(ciphertext),
    ))
}

fn unseal(
    key: &[u8; 32],
    nonce: String,
    ciphertext: String,
    direction: &[u8],
) -> Result<Zeroizing<Vec<u8>>> {
    ensure!(
        nonce.len() == 16 && ciphertext.len() <= ROOM_BYTES,
        "Invalid invitation reply"
    );
    let nonce: [u8; 12] = URL_SAFE_NO_PAD
        .decode(nonce)?
        .try_into()
        .map_err(|_| anyhow!("Invalid invitation nonce"))?;
    let body = URL_SAFE_NO_PAD.decode(ciphertext)?;
    let plaintext = Aes256Gcm::new(key.into())
        .decrypt(
            &Nonce::from(nonce),
            Payload {
                msg: &body,
                aad: direction,
            },
        )
        .map_err(|_| anyhow!("The invitation reply did not open"))?;
    Ok(Zeroizing::new(plaintext))
}
