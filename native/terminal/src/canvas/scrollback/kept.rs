//! The last screens of the terminals that someone opened on this device. A
//! terminal that is opened again is there at once, until the host answers.
//! They stay in memory only.
use super::Scrollback;
use std::{
    ops::{Deref, DerefMut},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

/// More than someone goes back and forth between.
const MOST: usize = 12;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerminalKey {
    pub host: String,
    pub task: String,
    /// None is the terminal of the agent itself.
    pub pane: Option<String>,
}

struct Kept {
    key: TerminalKey,
    /// None while the terminal is open.
    screen: Option<Scrollback>,
    /// Tells apart who opened it.
    open: u64,
}

#[derive(Default)]
struct Shelf {
    /// The one that was used last is the last.
    kept: Vec<Kept>,
    opened: u64,
}

#[derive(Clone, Default)]
pub struct KeptScreens(Arc<Mutex<Shelf>>);

impl KeptScreens {
    fn shelf(&self) -> MutexGuard<'_, Shelf> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Opens a terminal with its last screen, if this device still has it.
    pub fn open(&self, key: TerminalKey) -> OpenScreen {
        let mut shelf = self.shelf();
        let before = shelf.kept.iter().position(|kept| kept.key == key);
        let before = before.map(|index| shelf.kept.remove(index));
        let screen = before.and_then(|kept| kept.screen).unwrap_or_default();
        shelf.opened += 1;
        let open = shelf.opened;
        shelf.kept.push(Kept {
            key,
            screen: None,
            open,
        });
        while shelf.kept.len() > MOST {
            shelf.kept.remove(0);
        }
        OpenScreen {
            shelf: self.clone(),
            screen,
            open,
            stays: false,
        }
    }

    /// Lets go of these screens for good, also of the ones that are open.
    pub fn forget(&self, gone: impl Fn(&TerminalKey) -> bool) {
        self.shelf().kept.retain(|kept| !gone(&kept.key));
    }
}

/// A terminal that is open. Its screen goes back to the others at the end.
pub struct OpenScreen {
    shelf: KeptScreens,
    screen: Scrollback,
    open: u64,
    stays: bool,
}

impl OpenScreen {
    /// A page may have already taken its cached screen when the previous
    /// connection reports that this device may no longer show it.
    pub fn is_kept(&self) -> bool {
        self.shelf
            .shelf()
            .kept
            .iter()
            .any(|kept| kept.open == self.open)
    }

    /// The same terminal opens again right away. Whoever reads further up
    /// stays there.
    pub fn stay(&mut self) {
        self.stays = true;
    }

    /// This device may not show it any more, or it is closed.
    pub fn forget(&mut self) {
        self.screen = Scrollback::default();
        self.shelf
            .shelf()
            .kept
            .retain(|kept| kept.open != self.open);
    }

    /// Another terminal takes its place, with the last screen of that one.
    pub fn turn(&mut self, key: TerminalKey) {
        self.put_back();
        *self = self.shelf.open(key);
    }

    fn put_back(&mut self) {
        if self.screen.is_empty() {
            return;
        }
        self.screen.rest(self.stays);
        let screen = std::mem::take(&mut self.screen);
        let mut shelf = self.shelf.shelf();
        let kept = shelf.kept.iter_mut().find(|kept| kept.open == self.open);
        if let Some(kept) = kept {
            kept.screen = Some(screen);
        }
    }
}

impl Deref for OpenScreen {
    type Target = Scrollback;

    fn deref(&self) -> &Scrollback {
        &self.screen
    }
}

impl DerefMut for OpenScreen {
    fn deref_mut(&mut self) -> &mut Scrollback {
        &mut self.screen
    }
}

impl Drop for OpenScreen {
    fn drop(&mut self) {
        self.put_back();
    }
}
