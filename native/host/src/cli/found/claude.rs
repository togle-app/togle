//! Claude Code writes one file per conversation, in a folder per project.
//! The start says where it ran and what was asked first, the end has the name
//! it goes by now.
use super::{Head, Heads, Record, Row, files::Files, heads, millis, number, open, title};
use crate::cli::{legacy_claude, status, transcript::claude::asked};
use serde_json::Value;
use std::{
    collections::HashMap,
    fs::File,
    io::{BufRead, BufReader, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};
use togle_session::{AgentProfile, AgentStatus, Provider};

const START: u64 = 64 * 1024;
const END: [u64; 3] = [64 * 1024, 1024 * 1024, 4 * 1024 * 1024];
/// A pasted picture can make the first request very long.
const FAR: u64 = 64 * 1024 * 1024;
const LONGEST: usize = 24 * 1024 * 1024;

fn records(home: &Path, running: &HashMap<String, open::Open>, files: &mut Files) -> Vec<Record> {
    let folders = std::fs::read_dir(home.join("projects"));
    let listed = folders
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|folder| std::fs::read_dir(folder.path()).ok())
        .flatten()
        .flatten();
    listed
        .filter_map(|file| {
            let path = file.path();
            let thread = path.file_name()?.to_str()?.strip_suffix(".jsonl")?;
            legacy_claude::valid_thread(thread).then_some(())?;
            let stamp = files.stamp(&file, &path, running.contains_key(thread))?;
            (stamp.size > 0).then_some(())?;
            Some(Record {
                thread: thread.to_owned(),
                stamp,
                path,
            })
        })
        .collect()
}

pub(super) fn rows(
    home: &Path,
    profile: &AgentProfile,
    before: &Heads,
    kept: &mut Heads,
    files: &mut Files,
) -> Vec<Row> {
    let running = open::claude(home);
    heads(records(home, &running, files), before, kept, |record| {
        head(record, running.contains_key(&record.thread))
    })
    .into_iter()
    .map(|(record, head)| Row {
        codex_fork: false,
        id: number(Provider::Claude, &profile.id, &record.thread),
        profile: profile.clone(),
        open: running.get(&record.thread).cloned(),
        result: head.result,
        home: home.to_owned(),
        file: record.path.strip_prefix(home).ok().map(Path::to_owned),
        thread: record.thread,
        folder: head.folder,
        title: head.title,
        created: head.created,
        updated: millis(record.stamp.changed),
        continues: head.continues,
    })
    .collect()
}

/// A conversation that only a program had, such as `claude -p` in a script.
fn program(entrypoint: &str) -> bool {
    entrypoint.strip_prefix("sdk").is_some_and(|rest| {
        rest.is_empty()
            || rest
                .strip_prefix('-')
                .is_some_and(|name| !name.is_empty() && name.bytes().all(plain))
    })
}

fn plain(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_')
}

#[derive(Default)]
struct Start {
    folder: Option<PathBuf>,
    /// The folder whose name the conversation is kept under.
    kept: Option<PathBuf>,
    created: u64,
    first: String,
    entrypoint: String,
    helper: bool,
    person: bool,
}

impl Start {
    /// Returns true when the start has told everything.
    fn read(&mut self, row: &Value, thread: &str, bucket: &str) -> bool {
        let session = row["sessionId"].as_str().unwrap_or_default();
        // A fork begins with what was said in the conversation before it.
        if !session.is_empty() && session != thread {
            return false;
        }
        if row["isSidechain"] == true {
            self.helper = true;
            return false;
        }
        if let Some(folder) = row["cwd"].as_str() {
            let folder = PathBuf::from(folder);
            if self.kept.is_none() && belongs(&folder, bucket) {
                self.kept = Some(folder.clone());
            }
            self.folder.get_or_insert(folder);
        }
        if self.created == 0 {
            self.created = time(row);
        }
        let entrypoint = row["entrypoint"].as_str().unwrap_or_default();
        if self.first.is_empty() && self.entrypoint.is_empty() && program(entrypoint) {
            self.entrypoint = entrypoint.to_owned();
        }
        if let Some(words) = asked(row) {
            if self.first.is_empty() {
                self.first = words;
                if !entrypoint.is_empty() {
                    self.entrypoint = entrypoint.to_owned();
                }
            }
            self.person |= !entrypoint.is_empty() && !program(entrypoint);
        }
        self.folder.is_some()
            && !self.first.is_empty()
            && (!program(&self.entrypoint) || self.person)
    }
}

fn time(row: &Value) -> u64 {
    row["timestamp"]
        .as_str()
        .and_then(|raw| chrono::DateTime::parse_from_rfc3339(raw).ok())
        .and_then(|time| u64::try_from(time.timestamp_millis()).ok())
        .unwrap_or_default()
}

/// Claude Code names the folder of a project after its path.
fn belongs(folder: &Path, bucket: &str) -> bool {
    legacy_claude::project_bucket(folder).is_ok_and(|name| {
        if cfg!(windows) {
            name.eq_ignore_ascii_case(bucket)
        } else {
            name == bucket
        }
    })
}

/// Check only the already-loaded tail of a running CLI. A new user turn
/// invalidates the previous answer even before the assistant speaks.
fn result(end: &str, thread: &str) -> Option<(u64, AgentStatus)> {
    let mut remaining = START as usize;
    for line in end.lines().rev() {
        remaining = remaining.checked_sub(line.len() + 1)?;
        let row = object(line)?;
        if row["sessionId"] != thread || row["isSidechain"] == true || row["isMeta"] == true {
            continue;
        }
        if let Some(event) = status::claude(&row) {
            let at = time(&row);
            return (event.ended() && at > 0).then(|| (at, event.status()));
        }
        if matches!(row["type"].as_str(), Some("user" | "call-started")) {
            return None;
        }
    }
    None
}

fn head(record: &Record, running: bool) -> Option<Head> {
    let bucket = record.path.parent()?.file_name()?.to_str()?;
    let mut file = File::open(&record.path).ok()?;
    let size = record.stamp.size;
    let mut begin = vec![0; usize::try_from(size.min(START)).ok()?];
    file.read_exact(&mut begin).ok()?;
    let mut start = Start::default();
    let begin = String::from_utf8_lossy(&begin);
    let whole = whole(&begin, size > START, false);
    let _ = whole
        .lines()
        .filter_map(object)
        .any(|row| start.read(&row, &record.thread, bucket));
    if start.first.is_empty() && size > START {
        start = Start::default();
        further(&mut file, |row| start.read(row, &record.thread, bucket))?;
    }
    let mut end = String::new();
    for bytes in END {
        if size <= START {
            break;
        }
        end = tail(&mut file, size, bytes)?;
        if end.contains("-title\"") || end.contains("\"summary\"") || bytes >= size {
            break;
        }
    }
    let end = if end.is_empty() { whole } else { &end };
    if (program(&start.entrypoint) || start.helper && start.first.is_empty()) && !start.person {
        // Someone can take over what a script began.
        let person = end.lines().filter_map(object).any(|row| {
            let entrypoint = row["entrypoint"].as_str().unwrap_or_default();
            row["sessionId"] == record.thread.as_str()
                && !entrypoint.is_empty()
                && !program(entrypoint)
                && asked(&row).is_some()
        });
        if !person {
            return None;
        }
    }
    // Somebody opened Claude Code and asked nothing.
    if start.first.is_empty() {
        return None;
    }
    let names = Names::read(end);
    let earlier = Names::read(whole);
    let name = [
        names.given,
        earlier.given,
        names.made,
        names.summary,
        earlier.made,
        earlier.summary,
    ]
    .into_iter()
    .flatten()
    .next()
    .unwrap_or(start.first);
    let continues = start.kept.as_ref().is_some_and(|folder| folder.is_dir());
    Some(Head {
        title: title(&name),
        folder: start.kept.or(start.folder)?,
        created: start.created,
        continues,
        window: false,
        codex_fork: false,
        result: running.then(|| result(end, &record.thread)).flatten(),
    })
}

/// The names in one end of a file: given with /rename, or made by Claude Code.
#[derive(Default)]
struct Names {
    given: Option<String>,
    made: Option<String>,
    summary: Option<String>,
}

impl Names {
    fn read(text: &str) -> Self {
        let mut names = Self::default();
        let marked = |line: &&str| line.contains("-title\"") || line.contains("\"summary\"");
        for row in text.lines().filter(marked).filter_map(object) {
            let (field, name) = match row["type"].as_str() {
                Some("custom-title") => (&row["customTitle"], &mut names.given),
                Some("ai-title") => (&row["aiTitle"], &mut names.made),
                Some("summary") => (&row["summary"], &mut names.summary),
                _ => continue,
            };
            if let Some(text) = field.as_str().filter(|text| !text.trim().is_empty()) {
                *name = Some(text.to_owned());
            }
        }
        names
    }
}

fn object(line: &str) -> Option<Value> {
    let line = line.trim_start_matches('\u{feff}');
    line.starts_with('{')
        .then(|| serde_json::from_str(line).ok())?
}

/// Whole lines only. The one at a cut edge is left out.
fn whole(text: &str, cut_end: bool, cut_start: bool) -> &str {
    let text = if cut_end {
        text.rfind('\n').map_or("", |end| &text[..end])
    } else {
        text
    };
    if cut_start {
        text.find('\n').map_or("", |start| &text[start + 1..])
    } else {
        text
    }
}

fn tail(file: &mut File, size: u64, bytes: u64) -> Option<String> {
    let length = size.min(bytes);
    let mut end = vec![0; usize::try_from(length).ok()?];
    file.seek(SeekFrom::Start(size - length)).ok()?;
    file.read_exact(&mut end).ok()?;
    let end = String::from_utf8_lossy(&end);
    Some(whole(&end, false, length < size).to_owned())
}

/// Read on until the first request, without the longest lines.
fn further(file: &mut File, mut done: impl FnMut(&Value) -> bool) -> Option<()> {
    file.seek(SeekFrom::Start(0)).ok()?;
    let mut lines = BufReader::new(file.take(FAR));
    let mut line = Vec::new();
    loop {
        line.clear();
        let read = (&mut lines)
            .take(LONGEST as u64)
            .read_until(b'\n', &mut line)
            .ok()?;
        if read == 0 {
            return Some(());
        }
        if line.last() != Some(&b'\n') {
            lines.skip_until(b'\n').ok()?;
            continue;
        }
        if let Ok(row) = serde_json::from_slice(&line)
            && done(&row)
        {
            return Some(());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_scripts_count_as_programs() {
        for name in ["sdk", "sdk-cli", "sdk-ts", "sdk-py"] {
            assert!(program(name), "{name}");
        }
        for name in ["", "cli", "claude-vscode", "sdk-", "sdkman", "sdk cli"] {
            assert!(!program(name), "{name}");
        }
    }

    #[test]
    fn a_cut_line_at_the_edge_is_left_out() {
        assert_eq!(whole("one\ntwo\nthr", true, false), "one\ntwo");
        assert_eq!(whole("e\ntwo\nthree", false, true), "two\nthree");
        assert_eq!(whole("one line", true, false), "");
    }
}
