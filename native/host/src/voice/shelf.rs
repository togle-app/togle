//! The recordings of a meeting as people see them. The recorder starts a new
//! file every two minutes, so a crash or a damaged disk takes only a part
//! along. What was learned about a finished file stays in memory: looking at
//! a meeting of eight hours then costs as much as looking at a short one.
use super::store::{self, Key, Scope};
use super::{MAX_BYTES, Voice, audio_path, transcript_path};
use anyhow::{Result, ensure};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, SystemTime};

/// The files of one recording count from a thousand of their own. The ones
/// below come from earlier versions, and each is a recording by itself.
const STEP: u64 = 1_000;
/// The most files of one recording: 16 hours. A microphone with 192 kHz
/// fills them in 8.
pub(super) const PARTS: u64 = 480;
pub(super) const PART_SECONDS: u64 = 120;
/// A page of a transcript has at most so many bytes. The first one comes with
/// the state of a meeting.
const PAGE: usize = 12_000;
const SECOND: u64 = 1_000;
/// Stands in a transcript where nobody can hear the recording any more.
pub(super) const GAP: &str = "[A part of the recording can’t be read here.]";
const LOST: &str = "[A part of the transcript can’t be read here.]";
/// A folder that changed just now can change again within the same tick of
/// its clock. Until then it is read again.
const QUIET: Duration = Duration::from_secs(1);

/// The recording that a file belongs to.
pub(super) fn whole(clip: u64) -> u64 {
    if clip < STEP {
        clip
    } else {
        clip - clip % STEP
    }
}

/// Live captions from the first file to the last one that they cover.
pub(super) fn captions_path(folder: &Path, first: u64, last: u64) -> PathBuf {
    folder.join(match first == last {
        true => format!("{first}.tml"),
        false => format!("{first}-{last}.tml"),
    })
}

/// How a file looked. Finished ones never change, but one can take the place
/// of another.
type Look = (u64, SystemTime);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Words {
    /// A transcript of its own.
    Own(Look),
    /// They are in the live captions of the recording.
    Captions,
}

/// One file with sound.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Part {
    pub clip: u64,
    look: Look,
    /// In milliseconds. None when nobody can read it.
    pub length: Option<u64>,
    /// The samples of a second.
    rate: u32,
    pub words: Option<Words>,
}

impl Part {
    /// It has no words yet. Nobody says something in less than a second.
    pub fn open(&self) -> bool {
        self.words.is_none() && self.length.is_some_and(|length| length >= SECOND)
    }
}

/// The first page of what was said, and how many there are.
#[derive(Clone, Default)]
pub(super) struct Head {
    pub text: String,
    pub pages: u32,
}

/// Words from one file. Its size says how many there are, so a page opens
/// only the files that it shows.
enum Source {
    Own(u64),
    Captions(u64),
    Gap,
}

pub(super) struct Entry {
    pub id: u64,
    pub parts: Vec<Part>,
    /// The last file that the live captions cover.
    captions: Option<(u64, Look)>,
    head: OnceLock<Head>,
}

impl Entry {
    /// In milliseconds.
    pub fn length(&self) -> u64 {
        self.parts.iter().filter_map(|part| part.length).sum()
    }

    /// What it takes on the disk.
    pub fn size(&self) -> u64 {
        self.parts.iter().map(|part| part.look.0).sum()
    }

    /// When it began, in seconds.
    pub fn at(&self) -> i64 {
        let first = self
            .parts
            .iter()
            .find_map(|part| Some((part, part.length?)));
        first.map_or(0, |(part, length)| {
            let ended = part.look.1.duration_since(SystemTime::UNIX_EPOCH);
            ended.unwrap_or_default().as_secs() as i64 - (length / SECOND) as i64
        })
    }

    pub fn open(&self) -> impl Iterator<Item = &Part> {
        self.parts.iter().filter(|part| part.open())
    }

    pub fn captioned(&self) -> bool {
        self.captions.is_some()
    }

    #[cfg(feature = "geni-api")]
    pub fn captions_path(&self, folder: &Path) -> Option<PathBuf> {
        let (last, _) = self.captions?;
        Some(captions_path(folder, self.id, last))
    }

    /// Somebody wrote down at least a part of it.
    pub fn has_words(&self) -> bool {
        self.captioned() || self.parts.iter().any(|part| part.words.is_some())
    }

    /// Where its words are, with their bytes. Files without any are left out.
    fn sources(&self) -> Vec<(Source, usize)> {
        let bytes = |(sealed, _): Look| sealed.saturating_sub(store::SEALED) as usize;
        let captions = self
            .captions
            .map(|(last, look)| (Source::Captions(last), bytes(look)));
        let mut all: Vec<_> = captions.into_iter().collect();
        for part in &self.parts {
            match part.words {
                Some(Words::Own(look)) => all.push((Source::Own(part.clip), bytes(look))),
                // One gap stands for all the files that follow each other.
                None if part.length.is_none() && !matches!(all.last(), Some((Source::Gap, _))) => {
                    all.push((Source::Gap, GAP.len()));
                }
                _ => {}
            }
        }
        all.retain(|(_, bytes)| *bytes > 0);
        all
    }

    /// The words from every file that has some of these bytes, and the byte
    /// that they start with.
    fn words(
        &self,
        folder: &Path,
        meeting: u64,
        key: &Key,
        from: usize,
        to: usize,
    ) -> (String, usize) {
        let mut at = 0;
        let places = self.sources().into_iter().map(|(source, bytes)| {
            let began = at;
            at += bytes + 1;
            (source, began, bytes)
        });
        let places: Vec<_> = places
            .filter(|(_, began, bytes)| began + bytes >= from && *began < to)
            .collect();
        let read = |path: PathBuf, clip, bytes: usize| {
            let words = File::open(path).ok();
            let words = words.and_then(|file| key.transcript(file, meeting, clip).ok());
            // The places of everything behind it stay the same.
            words
                .filter(|words| words.len() == bytes)
                .unwrap_or_else(|| match bytes.checked_sub(LOST.len()) {
                    Some(rest) => LOST.to_owned() + &" ".repeat(rest),
                    None => " ".repeat(bytes),
                })
        };
        let words = each(&places, |(source, _, bytes)| match source {
            Source::Own(clip) => read(transcript_path(folder, *clip), *clip, *bytes),
            Source::Captions(last) => read(captions_path(folder, self.id, *last), self.id, *bytes),
            Source::Gap => GAP.to_owned(),
        });
        let start = places.first().map_or(0, |(_, began, _)| *began);
        (words.join("\n"), start)
    }

    /// Everything that was said.
    pub fn text(&self, folder: &Path, meeting: u64, key: &Key) -> String {
        tidy(&self.words(folder, meeting, key, 0, usize::MAX).0)
    }

    pub fn pages(&self) -> u32 {
        let sources = self.sources();
        let bytes: usize = sources.iter().map(|(_, bytes)| bytes + 1).sum();
        bytes.saturating_sub(1).div_ceil(PAGE).max(1) as u32
    }

    /// One page of what was said. It starts and ends between two lines.
    pub fn page(&self, folder: &Path, meeting: u64, key: &Key, page: u32) -> String {
        let from = page as usize * PAGE;
        let to = from + PAGE;
        let (text, start) = self.words(folder, meeting, key, from.saturating_sub(PAGE), to);
        let place = |at: usize| {
            if at == 0 || at >= start + text.len() {
                return at.saturating_sub(start).min(text.len());
            }
            let end = text.floor_char_boundary(at.saturating_sub(start));
            let before = text.floor_char_boundary(end.saturating_sub(PAGE));
            // Someone who never makes a pause has no line that ends here.
            text[before..end]
                .rfind('\n')
                .map_or(end, |line| before + line + 1)
        };
        let (from, to) = (place(from), place(to));
        tidy(&text[from..to.max(from)])
    }

    /// The first page, read once.
    pub fn head(&self, folder: &Path, meeting: u64, key: &Key) -> &Head {
        self.head.get_or_init(|| Head {
            text: self.page(folder, meeting, key, 0),
            pages: self.pages(),
        })
    }

    /// Nothing changed in what was said.
    fn same(&self, other: &Self) -> bool {
        (self.id, self.captions, &self.parts) == (other.id, other.captions, &other.parts)
    }
}

/// Without the space that stands for words that nobody can read.
fn tidy(text: &str) -> String {
    let lines = text.lines().map(str::trim_end);
    let lines: Vec<_> = lines.filter(|line| !line.is_empty()).collect();
    lines.join("\n")
}

/// What the folder of a meeting has.
#[derive(Default)]
struct Folder {
    /// When it changed the last time. None while it can still change without
    /// a sign of that.
    quiet: Option<SystemTime>,
    /// The recording that was being made. Its files count when it is over.
    running: Option<u64>,
    entries: Arc<Vec<Entry>>,
    last: u64,
    /// The files that were new.
    #[cfg(test)]
    read: usize,
}

#[derive(Default)]
pub(super) struct Shelf {
    meetings: BTreeMap<u64, Folder>,
    /// How many files somebody had to open.
    #[cfg(test)]
    read: usize,
}

/// The sound of a file, the words of one, or the captions of several.
enum Kind {
    Sound,
    Words,
    Captions(u64),
}

fn kind(name: &str) -> Option<(u64, Kind)> {
    let (name, end) = name.rsplit_once('.')?;
    Some(match end {
        "tma" => (name.parse().ok()?, Kind::Sound),
        "tmt" => (name.parse().ok()?, Kind::Words),
        "tml" => {
            let (first, last) = name.split_once('-').unwrap_or((name, name));
            (first.parse().ok()?, Kind::Captions(last.parse().ok()?))
        }
        _ => return None,
    })
}

impl Folder {
    fn read(path: &Path, meeting: u64, running: Option<u64>, before: &Self) -> Result<Self> {
        let changed = match fs::metadata(path) {
            Ok(info) => info.modified()?,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(error.into()),
        };
        let quiet = changed.elapsed().is_ok_and(|since| since > QUIET);
        let known: BTreeMap<_, _> = before
            .entries
            .iter()
            .flat_map(|entry| &entry.parts)
            .map(|part| ((part.clip, part.look), (part.rate, part.length)))
            .collect();
        let mut sounds = BTreeMap::new();
        let mut words = BTreeMap::new();
        let mut captions = BTreeMap::new();
        let mut last = 0;
        for file in fs::read_dir(path)? {
            let file = file?;
            let name = file.file_name();
            let Some((clip, kind)) = name.to_str().and_then(kind) else {
                continue;
            };
            last = last.max(clip);
            // It can go away meanwhile.
            let Ok(info) = file.metadata() else { continue };
            let look = (info.len(), info.modified()?);
            match kind {
                Kind::Sound if running == Some(whole(clip)) => {}
                Kind::Sound => {
                    sounds.insert(clip, look);
                }
                Kind::Words => {
                    words.insert(clip, look);
                }
                Kind::Captions(last) => {
                    captions.insert(clip, (last, look));
                }
            }
        }
        let mut entries: Vec<Entry> = Vec::new();
        #[cfg(test)]
        let mut read = 0;
        for (clip, look) in sounds {
            let id = whole(clip);
            if entries.last().is_none_or(|entry| entry.id != id) {
                entries.push(Entry {
                    id,
                    parts: Vec::new(),
                    captions: captions.get(&id).copied(),
                    head: OnceLock::new(),
                });
            }
            let Some(entry) = entries.last_mut() else {
                continue;
            };
            // The size of a full file says all about it, once another file of
            // the recording told its rate.
            let rate = entry
                .parts
                .iter()
                .map(|part| part.rate)
                .find(|rate| *rate > 0);
            let full = rate.map(|rate| (rate, full(rate)));
            let (rate, length) = match (known.get(&(clip, look)), full) {
                (Some(known), _) => *known,
                (None, Some((rate, (size, length)))) if size == look.0 => (rate, Some(length)),
                _ => {
                    #[cfg(test)]
                    {
                        read += 1;
                    }
                    length(&audio_path(path, clip), meeting, clip)
                }
            };
            let covered = entry.captions.is_some_and(|(last, _)| clip <= last);
            entry.parts.push(Part {
                clip,
                look,
                length,
                rate,
                words: match words.get(&clip) {
                    Some(look) => Some(Words::Own(*look)),
                    None => covered.then_some(Words::Captions),
                },
            });
        }
        // Nobody can play or remove what has no readable sound at all.
        entries.retain(|entry| entry.parts.iter().any(|part| part.length.is_some()));
        for entry in &entries {
            let mut before = before.entries.iter();
            if let Some(head) = before
                .find(|one| one.same(entry))
                .and_then(|one| one.head.get())
            {
                let _ = entry.head.set(head.clone());
            }
        }
        Ok(Self {
            quiet: quiet.then_some(changed),
            running,
            entries: Arc::new(entries),
            last,
            #[cfg(test)]
            read,
        })
    }

    fn holds(&self, path: &Path, running: Option<u64>) -> bool {
        let changed = || fs::metadata(path).and_then(|info| info.modified()).ok();
        self.running == running && self.quiet.is_some_and(|quiet| changed() == Some(quiet))
    }
}

/// The rate of a file and how long its sound is, in milliseconds.
fn length(path: &Path, meeting: u64, clip: u64) -> (u32, Option<u64>) {
    let scope = Scope {
        meeting,
        clip,
        rate: 0,
    };
    let sound = File::open(path).map_err(Into::into);
    match sound.and_then(|file| store::length(file, scope)) {
        Ok((rate, bytes)) => (rate, Some(bytes * SECOND / (u64::from(rate) * 2))),
        Err(_) => (0, None),
    }
}

/// The size of a file that the recorder filled, and its milliseconds.
fn full(rate: u32) -> (u64, u64) {
    let second = u64::from(rate) * 2;
    let sound = MAX_BYTES.min(second * PART_SECONDS);
    let blocks = sound.div_ceil(second);
    (8 + sound + blocks * store::SEALED, sound * SECOND / second)
}

/// Does the same with many files. One after the other they would hold up
/// everything else that this computer does for its windows.
pub(super) fn each<T: Sync, R: Send>(all: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    const THREADS: usize = 8;
    let some = all.len().div_ceil(THREADS).max(4);
    std::thread::scope(|scope| {
        let work = &work;
        let parts = all.chunks(some).skip(1);
        let parts: Vec<_> = parts
            .map(|part| scope.spawn(move || part.iter().map(work).collect::<Vec<_>>()))
            .collect();
        let mut done: Vec<R> = all.iter().take(some).map(work).collect();
        for part in parts {
            done.extend(
                part.join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic)),
            );
        }
        done
    })
}

impl Voice {
    fn folder(&mut self, meeting: u64) -> Result<&Folder> {
        let path = self.directory(meeting);
        let running = self.recording.as_ref().filter(|row| row.meeting == meeting);
        let running = running.map(|row| whole(row.clip.load(Ordering::Acquire)));
        let folder = self.shelf.meetings.entry(meeting).or_default();
        if !folder.holds(&path, running) {
            *folder = Folder::read(&path, meeting, running, folder)?;
            #[cfg(test)]
            {
                self.shelf.read += folder.read;
            }
        }
        Ok(folder)
    }

    /// The recordings of a meeting in their order, without the one that runs.
    pub(super) fn shelf(&mut self, meeting: u64) -> Result<Arc<Vec<Entry>>> {
        Ok(self.folder(meeting)?.entries.clone())
    }

    /// Where the next recording of a meeting starts. It never takes the place
    /// of an earlier one, so the later one always has the higher number.
    pub(super) fn next_recording(&mut self, meeting: u64) -> Result<u64> {
        let last = self.folder(meeting)?.last;
        ensure!(last < u64::MAX - 2 * STEP, "Unknown recording");
        Ok((last / STEP + 1) * STEP)
    }

    /// One recording of a meeting.
    pub(super) fn entry(entries: &[Entry], recording: u64) -> Option<&Entry> {
        entries.iter().find(|entry| entry.id == recording)
    }
}

#[cfg(test)]
mod tests;
