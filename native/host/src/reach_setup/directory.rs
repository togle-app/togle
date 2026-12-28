//! Suggestions are separate from group authority. The relay and the UI
//! never wait for the account service to refresh a list of display names.
use super::{Connection, now, signed_in, vault::Vault};
use std::{
    path::Path,
    sync::mpsc::{Receiver, TryRecvError, sync_channel},
    time::{Duration, Instant},
};
use togle_native_reach::{Account, NoAnswer};
use togle_session::{AccountDevice, DeviceDirectory};

type Names = Result<Vec<AccountDevice>, NoAnswer>;

#[derive(Default)]
pub(super) struct Directory {
    key: Option<(String, String, String)>,
    pending: Option<Receiver<Names>>,
    checked: Option<Instant>,
    names: Vec<AccountDevice>,
    missing: bool,
    pub(super) state: DeviceDirectory,
}

impl Directory {
    pub(super) fn update(
        &mut self,
        root: &Path,
        connection: Connection,
        email: &str,
        name: &str,
        picking: bool,
    ) -> Vec<AccountDevice> {
        let service = connection.service();
        let key = (service.mark(), email.to_owned(), name.to_owned());
        if self.key.as_ref() != Some(&key) {
            // Dropping the old receiver also discards late replies after a
            // sign-out, service switch or name change.
            *self = Self {
                key: Some(key),
                ..Self::default()
            };
        }
        self.collect();
        let period = match (self.missing, picking) {
            (true, true) => Duration::from_secs(60),
            (true, false) => Duration::from_secs(900),
            (_, true) => Duration::from_secs(5),
            _ => Duration::from_secs(900),
        };
        if self.pending.is_none() && self.checked.is_none_or(|last| last.elapsed() >= period) {
            let (send, answer) = sync_channel(1);
            let root = root.to_owned();
            let email = email.to_owned();
            let name = name.to_owned();
            let lookup = move || -> Names {
                let at = now().map_err(|_| NoAnswer::Unavailable)?;
                let account = Account::new(&connection.account_origin, &connection.public_key)
                    .map_err(|_| NoAnswer::Unavailable)?;
                let vault = Vault::of(&root, &service).map_err(|_| NoAnswer::Unavailable)?;
                let session = signed_in(&vault, &account, at).map_err(|_| NoAnswer::SignIn)?;
                if session.email() != email {
                    return Err(NoAnswer::SignIn);
                }
                account.device_names(&session, at, &service, &name, false)
            };
            self.checked = Some(Instant::now());
            if std::thread::Builder::new()
                .name("togle-device-names".into())
                .spawn(move || {
                    let _ = send.send(lookup());
                })
                .is_ok()
            {
                self.pending = Some(answer);
            } else {
                self.state = DeviceDirectory::Unavailable;
                self.names.clear();
            }
        }
        if picking {
            self.names.clone()
        } else {
            Vec::new()
        }
    }

    fn collect(&mut self) {
        let Some(pending) = &self.pending else { return };
        let names = match pending.try_recv() {
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err(NoAnswer::Unavailable),
            Ok(result) => result,
        };
        self.pending = None;
        self.missing = names == Err(NoAnswer::Missing);
        self.state = if names.is_ok() {
            DeviceDirectory::Ready
        } else {
            DeviceDirectory::Unavailable
        };
        self.names = names.unwrap_or_default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delayed_and_unavailable_lookups_never_mix_accounts() {
        let mut directory = Directory::default();
        let name = AccountDevice {
            name: "Studio PC".into(),
            phone: false,
        };
        let (send, receive) = sync_channel(1);
        directory.pending = Some(receive);
        directory.collect();
        assert_eq!(directory.state, DeviceDirectory::Loading);
        send.send(Ok(vec![name.clone()])).unwrap();
        directory.collect();
        assert_eq!(directory.state, DeviceDirectory::Ready);
        assert_eq!(directory.names, std::slice::from_ref(&name));
        let (send, receive) = sync_channel(1);
        directory.pending = Some(receive);
        send.send(Err(NoAnswer::Missing)).unwrap();
        directory.collect();
        assert!(directory.missing && directory.names.is_empty());
        assert_eq!(directory.state, DeviceDirectory::Unavailable);
        let (send, receive) = sync_channel(1);
        directory.pending = Some(receive);
        // Clearing a signed-out profile drops the receiver immediately.
        directory = Directory::default();
        assert!(send.send(Ok(vec![name])).is_err());
        directory.collect();
        assert!(directory.names.is_empty());
    }
}
