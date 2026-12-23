use super::{DeviceKind, Invitation, Record, Vault, now};
use anyhow::{Context, Result, ensure};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use togle_native_reach::{
    Account, AccountSession, Identity, JoinExchange, JoinProgress, RelayEndpoint,
};
use zeroize::Zeroizing;

const WAITING: u8 = 0;
const CANCELED: u8 = 1;
const SAVING: u8 = 2;

/// Cancellation and saving a replacement must be mutually exclusive. Once saving
/// has started the phone waits for its result, even if the user taps Cancel.
#[derive(Clone, Default)]
pub(super) struct Attempt(Arc<AtomicU8>);

impl Attempt {
    pub(super) fn cancel(&self) -> bool {
        self.0
            .compare_exchange(WAITING, CANCELED, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }

    pub(super) fn canceled(&self) -> bool {
        self.0.load(Ordering::Acquire) == CANCELED
    }

    fn check(&self) -> Result<()> {
        ensure!(!self.canceled(), "Pairing canceled");
        Ok(())
    }

    fn begin_save(&self) -> Result<()> {
        ensure!(
            self.0
                .compare_exchange(WAITING, SAVING, Ordering::AcqRel, Ordering::Acquire)
                .is_ok(),
            "Pairing canceled"
        );
        Ok(())
    }
}

pub(super) struct Request {
    pub invitation: Zeroizing<String>,
    pub name: String,
    pub replace: bool,
    pub attempt: Attempt,
}

impl Request {
    pub(super) fn join(
        self,
        vault: &Vault,
        account: &Account,
        mut signed_in: AccountSession,
        scope: &str,
        relay: &RelayEndpoint,
    ) -> Result<AccountSession> {
        self.attempt.check()?;
        let invitation = Invitation::parse(self.invitation.trim())?;
        let previous = vault.read(Record::Membership)?;
        ensure!(
            self.replace == previous.is_some(),
            if previous.is_some() {
                "Use a replacement invitation for this phone's saved group"
            } else {
                "This phone does not have an existing device group"
            }
        );
        if signed_in.access(now()?).is_none() {
            signed_in = account
                .refresh(&signed_in, now()?)?
                .context("Sign in to Togle again")?;
            vault.save(Record::Account, &signed_in.store_payload()?)?;
        }
        self.attempt.check()?;
        let identity = Identity::generate()?;
        let access = signed_in
            .access(now()?)
            .context("The Togle sign-in expired")?;
        let mut room = relay.enter_invitation(&identity, &invitation, DeviceKind::Phone, access)?;
        self.attempt.check()?;
        let mut exchange = JoinExchange::new(
            invitation,
            room.session(),
            &identity,
            DeviceKind::Phone,
            self.name.trim(),
            None,
        )?;
        loop {
            let frame = room.receive_interruptible(|| self.attempt.canceled())?;
            self.attempt.check()?;
            match exchange.receive(&frame, &identity, now()?)? {
                JoinProgress::Reply(frame) => {
                    self.attempt.check()?;
                    room.say(&frame)?;
                }
                JoinProgress::Joined(joined) => {
                    ensure!(
                        joined.relay_pass.account_id() == signed_in.user(),
                        "The invitation belongs to a different Togle account"
                    );
                    if let Some(previous) = &previous {
                        joined.verify_saved_replacement(previous, scope, relay, now()?)?;
                    }
                    let payload = joined.store_payload(&identity, scope, now()?)?;
                    self.attempt.begin_save()?;
                    vault.save(Record::Membership, &payload)?;
                    // A lost final acknowledgement must not leave the screen
                    // showing the old group after the vault has been updated.
                    if room.say(&joined.acknowledgement).is_err() {
                        log::warn!("Pairing saved but confirmation did not reach the computer");
                    }
                    return Ok(signed_in);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancellation_and_saving_never_both_win() {
        let canceled = Attempt::default();
        assert!(canceled.cancel());
        assert!(canceled.begin_save().is_err());
        let approved = Attempt::default();
        approved.begin_save().unwrap();
        assert!(!approved.cancel());
        assert!(!approved.canceled());
        for _ in 0..32 {
            let attempt = Attempt::default();
            let worker = attempt.clone();
            let saving = std::thread::spawn(move || worker.begin_save().is_ok());
            assert_ne!(attempt.cancel(), saving.join().unwrap());
        }
    }
}
