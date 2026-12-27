//! The dialogs of the system that ask for a file or a folder. They run beside
//! the window, so it goes on drawing and its terminals go on running. The
//! answer comes in a later frame, to the place that asked.
#[cfg(windows)]
use crate::tray::WorkspaceWindow;
use eframe::egui::{Context, Id, ViewportId};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender, TryRecvError},
    },
};

#[cfg(test)]
mod tests;
#[cfg(test)]
pub(crate) use tests::MadeUp;

/// What someone chooses in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    File,
    Files,
    Folder,
    /// The place of a new file.
    Save,
}

/// The name of some files, and how their names end.
type Filter = (&'static str, &'static [&'static str]);

/// What a dialog asks for.
#[derive(Debug, PartialEq)]
pub(crate) struct FileDialog {
    kind: Kind,
    title: Option<&'static str>,
    filter: Option<Filter>,
    /// The folder that it shows first.
    folder: Option<PathBuf>,
    /// The name that a new file has at first.
    name: Option<String>,
    /// It does not stand over the window.
    apart: bool,
}

impl FileDialog {
    fn new(kind: Kind) -> Self {
        Self {
            kind,
            title: None,
            filter: None,
            folder: None,
            name: None,
            apart: false,
        }
    }

    pub fn file() -> Self {
        Self::new(Kind::File)
    }

    pub fn files() -> Self {
        Self::new(Kind::Files)
    }

    pub fn folder() -> Self {
        Self::new(Kind::Folder)
    }

    /// The place of a new file, which has this name at first.
    pub fn save(name: &str) -> Self {
        Self {
            name: Some(name.to_owned()),
            ..Self::new(Kind::Save)
        }
    }

    pub fn title(self, title: &'static str) -> Self {
        Self {
            title: Some(title),
            ..self
        }
    }

    /// Only files whose names end like this.
    pub fn only(self, name: &'static str, ends: &'static [&'static str]) -> Self {
        Self {
            filter: Some((name, ends)),
            ..self
        }
    }

    pub fn starts_in(self, folder: impl Into<PathBuf>) -> Self {
        Self {
            folder: Some(folder.into()),
            ..self
        }
    }

    /// For a place with a window of its own, such as the box of a quick task.
    /// The large window can be hidden then, and goes on taking keys.
    pub fn apart(self) -> Self {
        Self {
            apart: true,
            ..self
        }
    }

    /// The same for the system. It opens only once something runs it.
    fn prepared(&self, shared: &Shared) -> rfd::FileDialog {
        let mut dialog = rfd::FileDialog::new();
        if let Some(title) = self.title {
            dialog = dialog.set_title(title);
        }
        if let Some((name, ends)) = self.filter {
            dialog = dialog.add_filter(name, ends);
        }
        if let Some(folder) = &self.folder {
            dialog = dialog.set_directory(folder);
        }
        if let Some(name) = &self.name {
            dialog = dialog.set_file_name(name);
        }
        // Windows keeps it over its owner, and gives the keyboard back to that
        // one afterwards. Meanwhile the owner draws and takes no keys.
        #[cfg(windows)]
        if let Some(owner) = shared.owner.filter(|_| !self.apart) {
            dialog = dialog.set_parent(&owner);
        }
        #[cfg(not(windows))]
        let _ = (shared, self.apart);
        dialog
    }
}

/// Shows the dialog until someone answers it. Without a choice there are no
/// paths.
#[cfg(not(test))]
fn ask(dialog: &FileDialog, shared: &Shared) -> Vec<PathBuf> {
    let system = dialog.prepared(shared);
    let one = |path: Option<PathBuf>| -> Vec<PathBuf> { path.into_iter().collect() };
    match dialog.kind {
        Kind::File => one(system.pick_file()),
        Kind::Files => system.pick_files().unwrap_or_default(),
        Kind::Folder => one(system.pick_folder()),
        Kind::Save => one(system.save_file()),
    }
}

/// No test opens a dialog of the system. Where a test has none of its own,
/// someone cancels it at once.
#[cfg(test)]
fn ask(dialog: &FileDialog, shared: &Shared) -> Vec<PathBuf> {
    let made_up = shared.made_up.as_ref();
    made_up.map_or_else(Vec::new, |made_up| made_up.ask(dialog))
}

/// What the dialogs of one window have in common.
#[derive(Clone, Default)]
struct Shared {
    /// One of them is open.
    open: Arc<AtomicBool>,
    /// The window that they stand over.
    #[cfg(windows)]
    owner: Option<WorkspaceWindow>,
    #[cfg(test)]
    made_up: Option<MadeUp>,
}

impl Shared {
    fn with<R>(ctx: &Context, look: impl FnOnce(&mut Self) -> R) -> R {
        let id = Id::new("file-dialogs");
        ctx.data_mut(|data| look(data.get_temp_mut_or_default(id)))
    }
}

/// The dialogs of this window stand over it from now on.
#[cfg(windows)]
pub(crate) fn stands_over(ctx: &Context, window: Option<WorkspaceWindow>) {
    Shared::with(ctx, |shared| shared.owner = window);
}

/// Whether a dialog of this window is open, whoever asked for it.
pub(crate) fn is_open(ctx: &Context) -> bool {
    Shared::with(ctx, |shared| shared.open.load(Ordering::Acquire))
}

/// The only dialog of a window at this time. The next one can open once it is
/// gone, also when its place is gone or something failed.
struct Turn {
    open: Arc<AtomicBool>,
    ctx: Context,
}

impl Turn {
    fn take(ctx: &Context, shared: &Shared) -> Option<Self> {
        let open = shared.open.clone();
        let taken = open.swap(true, Ordering::AcqRel);
        (!taken).then(|| Self {
            open,
            ctx: ctx.clone(),
        })
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        self.open.store(false, Ordering::Release);
        // The window takes the answer in its next frame. The box of a quick
        // task belongs to its frames too.
        self.ctx.request_repaint_of(ViewportId::ROOT);
    }
}

/// What someone chose, and what the place wanted it for.
pub(crate) struct Answer<T> {
    pub place: T,
    /// Nothing when someone cancelled the dialog.
    pub paths: Vec<PathBuf>,
}

/// The dialog that a place asked for. `T` says what for. The answer waits here
/// until the place takes it, and goes away together with the place.
pub(crate) struct Choosing<T = ()>(Option<(T, Receiver<Vec<PathBuf>>)>);

impl<T> Default for Choosing<T> {
    fn default() -> Self {
        Self(None)
    }
}

impl<T> Choosing<T> {
    /// Opens the dialog. This does nothing while the window has another one.
    pub fn open(&mut self, ctx: &Context, dialog: FileDialog, place: T) {
        if self.0.is_some() {
            return;
        }
        let shared = Shared::with(ctx, |shared| shared.clone());
        let Some(turn) = Turn::take(ctx, &shared) else {
            return;
        };
        let (send, answer) = mpsc::sync_channel(1);
        let run = move || answers(turn, &shared, &dialog, send);
        // macOS shows its dialogs only from the main thread.
        if cfg!(target_os = "macos") && !cfg!(test) {
            run();
        } else {
            let thread = std::thread::Builder::new().name("togle-file-dialog".into());
            if thread.spawn(run).is_err() {
                return;
            }
        }
        self.0 = Some((place, answer));
    }

    /// The dialog is open, or its answer is still here.
    pub fn waits(&self) -> bool {
        self.0.is_some()
    }

    /// What the dialog is for, as long as it waits.
    pub fn place(&self) -> Option<&T> {
        self.0.as_ref().map(|(place, _)| place)
    }

    /// The answer, once.
    pub fn take(&mut self) -> Option<Answer<T>> {
        let (_, answer) = self.0.as_ref()?;
        let paths = match answer.try_recv() {
            Ok(paths) => paths,
            Err(TryRecvError::Empty) => return None,
            // The dialog failed, so nobody chose anything.
            Err(TryRecvError::Disconnected) => Vec::new(),
        };
        let (place, _) = self.0.take()?;
        Some(Answer { place, paths })
    }

    /// The same for a dialog with one answer, when someone chose something.
    pub fn take_path(&mut self) -> Option<(T, PathBuf)> {
        let answer = self.take()?;
        let path = answer.paths.into_iter().next()?;
        Some((answer.place, path))
    }
}

/// Nobody has to be there for the answer any more. The turn ends after it, so
/// the window finds it when it wakes.
fn answers(_turn: Turn, shared: &Shared, dialog: &FileDialog, answer: SyncSender<Vec<PathBuf>>) {
    let _ = answer.send(ask(dialog, shared));
}
