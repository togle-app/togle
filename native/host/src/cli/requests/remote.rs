//! YOLO for a paired device. It lasts while the device shows the agent's
//! terminal and says so. When the device leaves, it ends by itself.
use super::{Requests, YOLO_CHANGED, YOLO_STOPPED};
use crate::cli::Journal;
use anyhow::{Result, ensure};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use togle_session::{Prompt, SeenRequest, Yolo};

/// How long the device may be silent.
const GRACE: Duration = Duration::from_secs(5);

/// Whether a device can see all of a request. Without that nobody there said
/// yes to it, so it stays for a person at this computer.
pub(crate) type Sees = Box<dyn Fn(&Prompt) -> bool + Send + Sync>;

pub(crate) struct Lease {
    until: Mutex<Option<Instant>>,
    /// Where the agent works.
    pub(super) folder: PathBuf,
    pub(super) sees: Sees,
}

impl Lease {
    fn start(folder: PathBuf, sees: Sees) -> Self {
        Self {
            until: Mutex::new(Some(Instant::now() + GRACE)),
            folder,
            sees,
        }
    }

    /// An ended lease never starts again.
    pub fn sustain(&self, stays: bool) {
        let mut until = self.until.lock().unwrap();
        let now = Instant::now();
        *until = (stays && until.is_some_and(|until| until > now)).then_some(now + GRACE);
    }

    pub(super) fn valid(&self) -> bool {
        let until = self.until.lock().unwrap();
        until.is_some_and(|until| until > Instant::now())
    }

    #[cfg(test)]
    pub(super) fn age(&self, by: Duration) {
        let mut until = self.until.lock().unwrap();
        *until = until.and_then(|until| until.checked_sub(by));
    }
}

impl Requests {
    pub(super) fn set_paired_yolo(
        &self,
        current: Option<&Arc<Lease>>,
        enabled: bool,
        version: u64,
        folder: PathBuf,
        sees: Sees,
        seen: Option<&[SeenRequest]>,
    ) -> Result<Option<Arc<Lease>>> {
        let mut book = self.book();
        let on = book.yolo();
        ensure!(!book.over, YOLO_STOPPED);
        ensure!(
            book.yolo.available && book.yolo.version == version,
            YOLO_CHANGED
        );
        let owned = holds(current, book.lease.as_ref());
        ensure!(!on || owned, "YOLO is controlled by another window.");
        if on || enabled {
            book.switch(enabled);
        }
        if !enabled {
            return Ok(None);
        }
        let lease = Arc::new(Lease::start(folder, sees));
        book.lease = Some(lease.clone());
        book.approve(seen, &lease.folder);
        self.changed.notify_all();
        Ok(Some(lease))
    }

    /// The setting, and whether this device made it.
    pub(super) fn paired_yolo(&self, current: Option<&Arc<Lease>>) -> (Yolo, bool) {
        let mut book = self.book();
        book.yolo();
        (book.yolo, holds(current, book.lease.as_ref()))
    }
}

fn holds(current: Option<&Arc<Lease>>, active: Option<&Arc<Lease>>) -> bool {
    let both = current.zip(active);
    both.is_some_and(|(ours, active)| Arc::ptr_eq(ours, active))
}

impl Journal {
    /// `seen` names the requests that wait and that a person saw on the
    /// device. An earlier one doesn't say it.
    pub(crate) fn set_paired_yolo(
        &self,
        current: Option<&Arc<Lease>>,
        enabled: bool,
        version: u64,
        sees: Sees,
        seen: Option<&[SeenRequest]>,
    ) -> Result<Option<Arc<Lease>>> {
        let folder = self.session.folder.clone();
        let mut state = self.state.lock().unwrap();
        // A prompt that came up after they looked stays for a person.
        state.status(&self.port);
        let lease = self
            .requests
            .set_paired_yolo(current, enabled, version, folder, sees, seen)?;
        state.status(&self.port);
        Ok(lease)
    }

    /// None if this session has no switch for it.
    pub(crate) fn paired_yolo(&self, current: Option<&Arc<Lease>>) -> Option<(Yolo, bool)> {
        let available = self.requests.yolo().available;
        available.then(|| self.requests.paired_yolo(current))
    }
}
