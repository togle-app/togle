//! Moving the plain files of earlier versions into sealed ones. A file that can't move stays as it is, Geni keeps
//! reading it, and the person hears why.
use super::*;
use crate::geni::{Geni, assistant, checks, goals, memory, models, skills};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::geni) enum Kept {
    /// The system refused the device key, or the disk refused the sealed file.
    NotSealed,
    /// An earlier version ran once more, and both records together are too large.
    NoRoom,
    Unreadable,
    Changed,
    NotRemoved,
}

type Reasons = BTreeMap<(String, String), (Kind, Kept)>;
static KEPT: LazyLock<Mutex<BTreeMap<PathBuf, Reasons>>> = LazyLock::new(Mutex::default);

fn reasons() -> std::sync::MutexGuard<'static, BTreeMap<PathBuf, Reasons>> {
    KEPT.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(super) fn kept(record: &Record, reason: Kept) {
    let key = (record.kind.shape().file.to_owned(), record.owner.clone());
    let mut all = reasons();
    let here = all.entry(record.root.clone()).or_default();
    if here.insert(key, (record.kind, reason)) != Some((record.kind, reason)) {
        // A VPS has no window. Its service log takes this line, which names no account and no content.
        eprintln!("Geni: {}", sentence(reason, record.kind.shape().words));
    }
}

pub(super) fn settled(record: &Record) {
    let mut all = reasons();
    if let Some(here) = all.get_mut(&record.root) {
        here.remove(&(record.kind.shape().file.to_owned(), record.owner.clone()));
    }
}

fn sentence(reason: Kept, words: &str) -> String {
    match reason {
        Kept::NotSealed => format!(
            "Couldn’t encrypt {words}. What was saved before stays as it is and Geni still uses it, but changes can’t be saved. Check the system keychain and restart Togle."
        ),
        Kept::NoRoom => format!(
            "An earlier version of Togle saved {words} again, and there is no room for both. Geni uses the encrypted copy. The other one stays in Togle’s data folder."
        ),
        Kept::Unreadable => format!(
            "Couldn’t read an older file with {words}. It stays as it is in Togle’s data folder."
        ),
        Kept::Changed => format!(
            "An older file with {words} changed while it was being imported. Geni kept both copies and will try again when it next reads the file."
        ),
        Kept::NotRemoved => format!(
            "Geni encrypted {words} but couldn’t remove the older unencrypted file from Togle’s data folder."
        ),
    }
}

fn listed(words: &BTreeSet<&str>) -> String {
    let words: Vec<_> = words.iter().copied().collect();
    match words.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => words.concat(),
    }
}

/// Why files of earlier versions are still there, for the settings.
fn notice(root: &Path) -> Option<String> {
    let all = reasons();
    let here = all.get(root)?;
    let mut kinds: BTreeMap<Kept, BTreeSet<&str>> = BTreeMap::new();
    for (kind, reason) in here.values() {
        kinds.entry(*reason).or_default().insert(kind.shape().words);
    }
    let sentences: Vec<_> = kinds
        .iter()
        .map(|(reason, words)| sentence(*reason, &listed(words)))
        .collect();
    (!sentences.is_empty()).then(|| sentences.join(" "))
}

/// The plain files that were there at the start, also those of accounts that nobody uses now.
#[derive(Default)]
pub(in crate::geni) struct Takeover(Option<Vec<(Kind, String)>>);

const KINDS: [Kind; 6] = [
    Kind::Name,
    Kind::Model,
    Kind::Memory,
    Kind::Skills,
    Kind::Goal,
    Kind::Checks,
];

impl Geni {
    /// One file at a time, on the host's own thread, so that it never meets an edit.
    pub(crate) fn seal_older_files(&mut self) {
        let waiting = self.takeover.0.get_or_insert_with(|| {
            let owners = |kind| plain_owners(&self.root, kind).into_iter();
            KINDS
                .into_iter()
                .flat_map(|kind| owners(kind).map(move |owner| (kind, owner)))
                .collect()
        });
        let Some((kind, owner)) = waiting.pop() else {
            return;
        };
        let record = Record::new(&self.root, kind, &owner);
        // What went wrong is kept for the settings.
        let _ = match kind {
            Kind::Name => assistant::take_over(&record),
            Kind::Model => models::take_over(&record),
            Kind::Memory => memory::take_over(&record),
            Kind::Skills => skills::take_over(&record),
            Kind::Goal => goals::take_over(&record),
            Kind::Checks => checks::take_over(&record),
            Kind::Connections
            | Kind::Teams
            | Kind::Talk
            | Kind::Rights
            | Kind::TeamHistory
            | Kind::Letters => Ok(()),
        };
    }

    /// What a person should know about the files of an earlier version.
    pub(in crate::geni) fn storage_notice(&self) -> Option<String> {
        notice(&self.root)
    }
}
