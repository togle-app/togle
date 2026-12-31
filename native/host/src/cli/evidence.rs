//! What an agent does right now. Claude Code and Codex write that down as it
//! changes, and their word counts. A screen is drawn piece by piece, so the
//! line about a turn is often gone for a moment. The screen still says what
//! the programs leave out: an approval that Codex asks for, the pages before
//! a conversation, and all about Hermes.
use super::status::{self, Event, Report};
use super::{Archive, prompt::Prompt};
use serde_json::Value;
use std::{
    fs::File,
    io::{BufRead, BufReader, Read, Seek, SeekFrom},
    path::PathBuf,
    sync::mpsc::{Receiver, TryRecvError, sync_channel},
    time::{Duration, Instant, SystemTime},
};
use togle_session::{
    Provider,
    codex_questions::{self, Pending, Questions},
};

/// How often the program's own record is read.
const LOOK: Duration = Duration::from_millis(120);
/// How often to look for the note of a program that a script started.
const SEARCH: Duration = Duration::from_secs(2);
/// How long the screen has to show the end of a turn when nothing else tells.
const SETTLE: Duration = Duration::from_secs(1);
/// The same for a question that the program does not write down.
const SOON: Duration = Duration::from_millis(300);
/// An earlier Claude Code says only that it works while it asks.
const LATE: Duration = Duration::from_secs(3);
/// How long a message may take to begin a turn.
const BEGINS: Duration = Duration::from_secs(2);
/// The most of a single line held while following a rollout.
const MOST: u64 = 4 * 1024 * 1024;
/// Bound the cost of joining a turn or catching up after a large burst.
const CATCH_UP: u64 = 16 * MOST;
/// Only a short append belongs in a list or badge read. Large image and
/// tool records can otherwise make every terminal wait for the same disk.
const INLINE: u64 = 128 * 1024;

/// What the program itself says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Said {
    Works,
    Asks,
    /// One of its own pages is open, such as its settings.
    Page,
    Rests,
    /// Its turn is over, and a command that it started still runs.
    Commands,
}

impl Said {
    /// The status in the note of a running Claude Code.
    pub(super) fn note(row: &Value) -> Option<Self> {
        Some(match row["status"].as_str()? {
            "busy" => Self::Works,
            "waiting" if row["waitingFor"] == "dialog open" => Self::Page,
            "waiting" => Self::Asks,
            "shell" => Self::Commands,
            "idle" => Self::Rests,
            _ => return None,
        })
    }

    pub(super) fn rests(self) -> bool {
        matches!(self, Self::Rests | Self::Commands)
    }
}

#[derive(Default)]
pub(super) struct Evidence {
    /// When Togle started the program, in milliseconds since 1970.
    since: u64,
    /// The last record already read before this program began.
    after: u64,
    said: Option<Said>,
    /// When its first turn began. What it started before that, such as a tool
    /// server, is not a command of a turn.
    first: Option<SystemTime>,
    looked: Option<Instant>,
    /// Where Claude Code keeps its files.
    home: Option<PathBuf>,
    /// The Claude Code that a script started.
    behind: Option<u32>,
    searched: Option<Instant>,
    turns: Option<Turns>,
    reading: Option<Receiver<Turns>>,
    /// Whether a structured OSC status report arrived on the PTY.
    osc_report: Option<Report>,
    /// What counted last.
    state: Prompt,
    /// What does not count yet, and since when it is there.
    next: Option<(Prompt, Instant)>,
    /// A message went in then, and the program has not said yet that it
    /// works on it.
    began: Option<Instant>,
}

impl Evidence {
    pub(super) fn starting(after: u64) -> Self {
        Self {
            since: super::transcript::now(),
            after,
            ..Self::default()
        }
    }

    /// Since when it can have started the command that it says still runs.
    pub(super) fn commands_since(&self) -> Option<SystemTime> {
        self.first.filter(|_| self.said == Some(Said::Commands))
    }

    /// Whether the program itself says that it has nothing to do.
    pub(super) fn rests(&self) -> bool {
        self.said.is_some_and(Said::rests)
    }

    pub(super) fn works(&self) -> bool {
        self.said == Some(Said::Works)
    }

    pub(super) fn allows_idle_hint(&self) -> bool {
        matches!(self.said, None | Some(Said::Rests)) && self.began.is_none()
    }

    /// The small Codex lifecycle reader can see an interruption before the
    /// full conversation has caught up. Never borrow a preceding run's end.
    pub(super) fn report(&self, transcript: Option<Report>) -> Option<Report> {
        let current =
            transcript.filter(|row| row.at == 0 || row.at.saturating_add(2_000) >= self.since);
        if self.turns.is_none() {
            let osc = self.osc_report;
            if let Some(osc) = osc
                && (current.is_none()
                    || (self.said == Some(Said::Works) && osc.event == Event::Work)
                    || ((osc.event.ended() || osc.event.waiting())
                        && current.is_none_or(|c| c.event == Event::Work)))
            {
                return Some(osc);
            }
            return current.or(osc);
        }
        let latest = self.turns.as_ref().and_then(|turns| turns.report);
        // Both readers use byte offsets in this rollout. Ordering by the
        // timestamp loses a question or an error emitted in the same tick.
        latest
            .filter(|turn| current.is_none_or(|row| turn.position >= row.position))
            .or(current)
    }

    /// The status badge tolerates a small clock overlap on resume and uses
    /// Interrupted for a structured "idle" signal. Neither is a Stop from
    /// this run. Real keyboard and Chat stops are tracked independently.
    pub(super) fn stopped(&self, transcript: Option<Report>) -> bool {
        self.report(transcript).is_some_and(|row| {
            row.event == Event::Interrupted && row.at != 0 && row.at >= self.since
        })
    }

    /// Reads what the program says.
    pub(super) fn look(
        &mut self,
        archive: &Archive,
        osc: Option<(togle_session::AgentStatus, bool, u64)>,
    ) {
        if self.looked.is_some_and(|at| at.elapsed() < LOOK) {
            return;
        }
        self.looked = Some(Instant::now());
        // A direct operation (e.g. confirming an answer) supersedes the
        // outstanding display sample. It must not later rewind the cursor.
        self.reading = None;
        self.osc_report = osc.and_then(|(status, structured, rev)| {
            if !structured {
                return None;
            }
            let event = match status {
                togle_session::AgentStatus::Working => Event::Work,
                togle_session::AgentStatus::Waiting => Event::Question(None),
                togle_session::AgentStatus::Ready => Event::Answer,
                togle_session::AgentStatus::Failed => Event::Failed,
                togle_session::AgentStatus::Idle => Event::Interrupted,
                _ => return None,
            };
            Some(Report {
                event,
                at: 0,
                position: rev,
            })
        });
        let osc_said = osc.and_then(|(status, _, _)| match status {
            togle_session::AgentStatus::Working => Some(Said::Works),
            togle_session::AgentStatus::Waiting => Some(Said::Asks),
            togle_session::AgentStatus::Idle
            | togle_session::AgentStatus::Ready
            | togle_session::AgentStatus::Failed => Some(Said::Rests),
            _ => None,
        });
        self.said = match &archive.session.cli {
            Some(cli) if cli.provider == Provider::Claude => {
                self.claude(&cli.id, archive).or(osc_said)
            }
            Some(cli) if cli.provider == Provider::Codex => self.codex(archive).or(osc_said),
            Some(_) => osc_said,
            None => None,
        };
        if self.said == Some(Said::Works) {
            self.first.get_or_insert_with(SystemTime::now);
        }
    }

    fn claude(&mut self, profile: &str, archive: &Archive) -> Option<Said> {
        if self.home.is_none() {
            self.home = crate::local::home(Provider::Claude, profile).ok();
        }
        let home = self.home.as_deref()?;
        let pid = self.behind.unwrap_or(archive.session.pid);
        let said = super::found::said(home, pid, self.since);
        // A script can stand in between, such as claude.cmd.
        if said.is_none()
            && let Some(source) = &archive.resume
            && self.searched.is_none_or(|at| at.elapsed() >= SEARCH)
        {
            self.searched = Some(Instant::now());
            self.behind = super::found::program(home, &source.thread);
        }
        said
    }

    fn bind_turns(&mut self, archive: &Archive) -> Option<()> {
        if let (Some(turns), Some(source)) = (&self.turns, &archive.resume)
            && turns.thread == source.thread
            && (self.reading.is_none() || source.file().as_ref().ok() == Some(&turns.path))
        {
            return Some(());
        }
        self.reading = None;
        self.turns = None;
        let source = archive.resume.as_ref()?;
        self.turns = Some(Turns::new(source.file().ok()?, &source.thread, self.after));
        Some(())
    }

    /// It was just given something, and its record does not show that yet.
    pub(super) fn began(&self) -> bool {
        self.began.is_some()
    }

    fn codex(&mut self, archive: &Archive) -> Option<Said> {
        self.bind_turns(archive)?;
        let works = self.turns.as_mut()?.look(self.since)?;
        Some(if works { Said::Works } else { Said::Rests })
    }

    /// A tool call can arrive entirely within the display sampling interval.
    /// Refresh the bound rollout before comparing turns. An older badge read
    /// must not be able to replace this observation afterwards.
    #[cfg(feature = "geni-api")]
    pub(super) fn edit_checkpoint(
        &mut self,
        archive: &Archive,
        osc: Option<(togle_session::AgentStatus, bool, u64)>,
    ) -> anyhow::Result<Option<Report>> {
        if !archive
            .session
            .cli
            .as_ref()
            .is_some_and(|cli| cli.provider == Provider::Codex)
            || archive.resume.is_none()
        {
            return Ok(None);
        }
        self.looked = None;
        self.look(archive, osc);
        let turns = self.turns.as_ref().filter(|turns| turns.complete);
        anyhow::ensure!(
            turns.is_some(),
            "Turn evidence is incomplete. Retry the same request."
        );
        Ok(turns.and_then(|turns| turns.report))
    }

    /// False asks a display-only caller to reuse its last status. No worker
    /// can write to the program, approve an action or acquire a journal lock.
    pub(super) fn display_ready(&mut self, archive: &Archive) -> bool {
        if self.looked.is_some_and(|at| at.elapsed() < LOOK)
            || !archive
                .session
                .cli
                .as_ref()
                .is_some_and(|cli| cli.provider == Provider::Codex)
            || self.bind_turns(archive).is_none()
        {
            return true;
        }
        self.poll_turns()
    }

    fn poll_turns(&mut self) -> bool {
        let Some(turns) = &mut self.turns else {
            return true;
        };
        if let Some(worker) = self.reading.take() {
            match worker.try_recv() {
                Err(TryRecvError::Empty) => {
                    self.reading = Some(worker);
                    return false;
                }
                Ok(next) if next.path == turns.path && next.thread == turns.thread => *turns = next,
                _ => {}
            }
        }
        // A locked file can still advertise its size. Let the screen settle
        // while waiting to retry, even if the writer keeps appending to it.
        if turns
            .retry_after
            .is_some_and(|until| Instant::now() < until)
        {
            self.said = None;
            self.looked = Some(Instant::now());
            return true;
        }
        let Ok(data) = turns.path.metadata() else {
            return true;
        };
        let stamp = Stamp::new(&data);
        // An append after the worker finished must be sampled before the
        // result is displayed. A replacement also invalidates old questions.
        turns.invalidate_replacement(stamp);
        // Re-check a partial line after the writer appends or after a short
        // timeout (some Windows writers do not update the modification time).
        if turns.stamp == Some(stamp)
            && (turns.complete || turns.partial.is_some_and(|at| at.elapsed() < SEARCH))
        {
            self.said = turns.report.map(|report| {
                if report.event == Event::Work {
                    Said::Works
                } else {
                    Said::Rests
                }
            });
            if self.said == Some(Said::Works) {
                self.first.get_or_insert_with(SystemTime::now);
            }
            self.looked = Some(Instant::now());
            return true;
        }
        if data.len().saturating_sub(turns.at) <= INLINE {
            return true;
        }
        let mut next = turns.clone();
        let since = self.since;
        let (tell, read) = sync_channel(1);
        if std::thread::Builder::new()
            .name("codex-turns".into())
            .spawn(move || {
                next.look(since);
                let _ = tell.send(next);
            })
            .is_err()
        {
            // Running out of workers must not permanently hide a question.
            return true;
        }
        self.reading = Some(read);
        false
    }

    pub(super) fn questions(&self) -> &[Pending] {
        self.turns
            .as_ref()
            .map_or(&[], |turns| turns.questions.pending())
    }

    pub(super) fn hide_question_copies(&self, chat: &mut super::Chat) {
        if let Some(turns) = &self.turns {
            turns.hide_question_copies(chat);
        }
    }

    /// Refresh again at the point of sending. A stale card or the first part
    /// of a reply is never enough to press a key.
    pub(super) fn still_asks(&mut self, question: &Pending) -> bool {
        self.reading = None;
        let Some(turns) = &mut self.turns else {
            return false;
        };
        turns.follow(self.since).is_ok()
            && turns.complete
            && turns.questions.pending().contains(question)
    }

    /// Togle sent a message.
    pub(super) fn begins(&mut self) {
        self.began = Some(Instant::now());
    }

    /// Everything stays like it is for this long.
    #[cfg(test)]
    pub(super) fn age(&mut self, by: Duration) {
        let earlier = |at: Instant| at.checked_sub(by).unwrap_or(at);
        self.looked = self.looked.map(earlier);
        self.began = self.began.map(earlier);
        self.next = self.next.map(|(state, since)| (state, earlier(since)));
    }

    /// What counts now. `sees_request` is set while the screen shows all of a
    /// request, which no half-drawn screen does.
    pub(super) fn settle(
        &mut self,
        provider: Option<Provider>,
        screen: Prompt,
        sees_request: bool,
        now: Instant,
    ) -> Prompt {
        self.began = self.began.filter(|began| {
            self.said != Some(Said::Works)
                && screen != Prompt::Waiting
                && now.saturating_duration_since(*began) < BEGINS
        });
        let (meanwhile, then, after) = if self.began.is_some() {
            (Prompt::Working, Prompt::Working, Duration::ZERO)
        } else {
            self.weigh(provider, screen, sees_request)
        };
        self.state = if meanwhile == then {
            self.next = None;
            then
        } else {
            let since = match self.next {
                Some((next, since)) if next == then => since,
                _ => now,
            };
            self.next = Some((then, since));
            if now.saturating_duration_since(since) >= after {
                then
            } else {
                meanwhile
            }
        };
        self.state
    }

    /// What counts in the meantime, what counts later, and how long that has
    /// to stay.
    fn weigh(
        &self,
        provider: Option<Provider>,
        screen: Prompt,
        sees_request: bool,
    ) -> (Prompt, Prompt, Duration) {
        use Prompt::{Ready, Typed, Unknown, Waiting, Working};
        let sure = |state| (state, state, Duration::ZERO);
        let asked = self.state == Waiting;
        match self.said {
            Some(Said::Works) => match screen {
                Waiting if provider == Some(Provider::Claude) => (Working, Waiting, LATE),
                Waiting if sees_request || asked => sure(Waiting),
                Waiting => (Working, Waiting, SOON),
                _ if asked && provider != Some(Provider::Claude) => (Waiting, Working, SOON),
                _ => sure(Working),
            },
            Some(Said::Asks) => sure(Waiting),
            // Someone can open one of its pages for a moment.
            Some(Said::Page) if asked => sure(Waiting),
            Some(Said::Page) => (Unknown, Waiting, SETTLE),
            Some(Said::Rests | Said::Commands) => match screen {
                Ready | Typed => sure(screen),
                Waiting if sees_request || asked => sure(Waiting),
                Waiting => (Unknown, Waiting, SETTLE),
                // Words in the conversation, or a screen that is not redrawn.
                Working | Unknown => sure(Unknown),
            },
            None => match screen {
                Working => sure(Working),
                Waiting if sees_request || self.state != Working => sure(Waiting),
                Waiting => (Working, Waiting, SOON),
                _ if self.state == Working => (Working, screen, SETTLE),
                _ if asked => (Waiting, screen, SOON),
                _ => sure(screen),
            },
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Stamp {
    size: u64,
    changed: Option<SystemTime>,
    created: Option<SystemTime>,
}

impl Stamp {
    fn new(data: &std::fs::Metadata) -> Self {
        Self {
            size: data.len(),
            changed: data.modified().ok(),
            created: data.created().ok(),
        }
    }
}

/// The turns in the record that Codex keeps of a conversation. It writes a
/// line when a turn begins and when it ends.
#[derive(Clone)]
pub(super) struct Turns {
    path: PathBuf,
    thread: String,
    after: u64,
    at: u64,
    report: Option<Report>,
    questions: Questions,
    displayed: Vec<Displayed>,
    complete: bool,
    partial: Option<Instant>,
    retry_after: Option<Instant>,
    stamp: Option<Stamp>,
}

#[derive(Clone)]
struct Displayed {
    at: u64,
    text: String,
    ids: Vec<String>,
}

impl Turns {
    pub(super) fn new(path: PathBuf, thread: &str, after: u64) -> Self {
        Self {
            path,
            thread: thread.to_owned(),
            at: after,
            after,
            report: None,
            questions: Questions::default(),
            displayed: Vec::new(),
            complete: false,
            partial: None,
            retry_after: None,
            stamp: None,
        }
    }

    fn invalidate_replacement(&mut self, current: Stamp) {
        if self.stamp.is_some_and(|old| {
            old.created != current.created
                || old.size > current.size
                || old.size == current.size && old.changed != current.changed
        }) {
            *self = Self::new(self.path.clone(), &self.thread, self.after);
        }
    }

    /// Whether a turn runs. None until this program has begun one.
    fn look(&mut self, since: u64) -> Option<bool> {
        if self.follow(since).is_err() {
            // Another program holds the file for a moment, or it moved.
            *self = Self::new(self.path.clone(), &self.thread, self.after);
            self.retry_after = Some(Instant::now() + SEARCH);
        }
        self.report.map(|report| report.event == Event::Work)
    }

    fn follow(&mut self, since: u64) -> std::io::Result<()> {
        self.follow_bytes(since, if self.at == 0 { MOST } else { CATCH_UP })
    }

    /// A newer Windows viewer can join a turn already in progress on a
    /// previous host. Read a larger tail once, then only the appended bytes.
    #[cfg(windows)]
    pub(super) fn current_questions(&mut self, since: u64) -> std::io::Result<(&[Pending], bool)> {
        self.follow_bytes(since, CATCH_UP)?;
        Ok((self.questions.pending(), self.complete))
    }

    fn follow_bytes(&mut self, since: u64, limit: u64) -> std::io::Result<()> {
        self.complete = false;
        self.partial = None;
        let mut file = File::open(&self.path)?;
        let stamp = Stamp::new(&file.metadata()?);
        self.retry_after = None;
        self.invalidate_replacement(stamp);
        self.stamp = Some(stamp);
        let size = stamp.size;
        if size < self.at {
            (self.at, self.report) = (self.after, None);
            self.questions = Questions::default();
            self.displayed.clear();
            if size < self.after {
                return Ok(());
            }
        }
        let from = self.at.max(size.saturating_sub(limit));
        if from == size {
            self.complete = true;
            return Ok(());
        }
        file.seek(SeekFrom::Start(from))?;
        let mut file = BufReader::with_capacity(64 * 1024, file.take(size - from));
        let mut position = from;
        if from > self.at {
            // A skipped region could contain a reply or the end of the turn.
            self.questions = Questions::default();
            self.displayed.clear();
            position += file.skip_until(b'\n')? as u64;
            if position >= size {
                self.partial = Some(Instant::now());
                return Ok(());
            }
        }
        let mut line = Vec::new();
        'rows: while position < size {
            // A single image or tool result can be larger than MOST. Consume
            // it in chunks, but never advance past an incomplete record.
            let mut length = 0;
            loop {
                line.clear();
                let n = file.by_ref().take(MOST).read_until(b'\n', &mut line)? as u64;
                length += n;
                if line.last() == Some(&b'\n') {
                    break;
                }
                if n < MOST {
                    break 'rows;
                }
            }
            if length <= MOST && codex_questions::relevant(&line) {
                self.record(&line, since, position);
            }
            position += length;
        }
        self.at = position;
        self.complete = position == size;
        if !self.complete {
            self.partial = Some(Instant::now());
        }
        Ok(())
    }

    /// An earlier program's turn is over, however its record ends.
    fn record(&mut self, line: &[u8], since: u64, position: u64) {
        let Ok(row) = serde_json::from_slice::<Value>(line) else {
            return;
        };
        if [&row["thread_id"], &row["payload"]["thread_id"]]
            .into_iter()
            .any(|id| !id.is_null() && id != &self.thread)
        {
            return;
        }
        let Some(at) = row["timestamp"]
            .as_str()
            .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
            .and_then(|at| u64::try_from(at.timestamp_millis()).ok())
        else {
            return;
        };
        let current = at.saturating_add(2_000) >= since;
        if current {
            self.questions.record(&row, &self.thread);
            if !self.displayed.is_empty() {
                self.displayed.retain(|copy| {
                    copy.ids
                        .iter()
                        .all(|id| self.questions.pending().iter().any(|q| q.id() == *id))
                });
            }
            if row["type"] == "event_msg"
                && row["payload"]["type"] == "item_completed"
                && let Some((text, ids)) = self.questions.displayed(&row["payload"]["item"])
                && !self.displayed.iter().any(|copy| copy.ids == ids)
            {
                self.displayed.push(Displayed {
                    at,
                    text: text.to_owned(),
                    ids,
                });
            }
        }
        if row["type"] == "event_msg"
            && let Some(event) = status::codex_turn(&row["payload"])
        {
            self.report = current.then_some(Report {
                event,
                at,
                position,
            });
        }
    }

    /// Edit only the copy returned to this viewer. The original transcript
    /// stays visible once the cards have been answered or dismissed.
    pub(super) fn hide_question_copies(&self, chat: &mut super::Chat) {
        if self.displayed.is_empty() || chat.pending.is_empty() {
            return;
        }
        let offered = |id: &String| {
            chat.pending.iter().any(|request| {
                matches!(&request.prompt, togle_session::Prompt::Questions { questions }
                if questions.iter().any(|q| q.id == *id))
            })
        };
        chat.messages.retain_mut(|message| {
            if message.user
                || !message.images.is_empty()
                || !self.displayed.iter().any(|copy| {
                    message.meta.at == Some(copy.at)
                        && message.text == copy.text
                        && copy.ids.iter().all(offered)
                })
            {
                return true;
            }
            // The transcript often attaches the preceding tool activity to
            // this very row. Keep a steps-only row with its stable page id.
            message.text.clear();
            !message.meta.steps.is_empty()
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Prompt::{Ready, Typed, Unknown, Waiting, Working};
    use serde_json::json;
    use std::io::Write;

    const CLAUDE: Option<Provider> = Some(Provider::Claude);
    const CODEX: Option<Provider> = Some(Provider::Codex);
    const HERMES: Option<Provider> = Some(Provider::Hermes);

    #[test]
    fn large_codex_updates_defer_badges_and_reuse_partial_reads() -> anyhow::Result<()> {
        let mut file = tempfile::NamedTempFile::new()?;
        let mut evidence = Evidence {
            since: 100_000,
            turns: Some(Turns::new(file.path().to_owned(), "main", 0)),
            ..Evidence::default()
        };
        let emit = |kind| {
            json!({
                "type":"event_msg","timestamp":"1970-01-01T00:01:40Z",
                "payload":{"type":kind,"thread_id":"main"}
            })
        };
        let wait = |evidence: &mut Evidence| {
            let started = Instant::now();
            while !evidence.poll_turns() {
                assert!(started.elapsed() < Duration::from_secs(3));
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        writeln!(file, "{}", emit("task_started"))?;
        let first = file.as_file().metadata()?.len();
        write!(file, "{}", "x".repeat(INLINE as usize + 1))?;
        assert!(!evidence.poll_turns());
        wait(&mut evidence);
        assert!(evidence.works());
        let turns = evidence.turns.as_ref().unwrap();
        assert_eq!(turns.at, first);
        assert!(!turns.complete);
        assert!(evidence.poll_turns());
        assert!(evidence.reading.is_none());
        writeln!(file, "\n{}", emit("turn_complete"))?;
        assert!(!evidence.poll_turns());
        wait(&mut evidence);
        assert!(evidence.rests());
        assert!(evidence.turns.unwrap().complete);
        Ok(())
    }

    #[test]
    fn failed_codex_read_falls_back_to_the_screen_until_retry() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("locked.jsonl");
        let mut turns = Turns::new(path.clone(), "main", 0);
        let started = json!({
            "type":"event_msg","timestamp":"1970-01-01T00:01:40Z",
            "payload":{"type":"task_started","thread_id":"main"}
        });
        let question = json!({
            "type":"response_item","timestamp":"1970-01-01T00:01:42Z",
            "payload":{"type":"function_call","name":"request_user_input_async",
            "arguments":r#"{"questions":[{"title":"Which device?","options":["Desktop","Phone"]}]}"#,
            "call_id":"before"}
        });
        std::fs::write(&path, format!("{started}\n{question}\n"))?;
        assert_eq!(turns.look(100_000), Some(true));
        let pending = turns.questions.pending()[0].clone();
        // File-open failure in the worker, but metadata succeeds next time.
        // Removing and restoring works even on systems that ignore file ACLs.
        std::fs::remove_file(&path)?;
        assert_eq!(turns.look(100_000), None);
        let (tx, rx) = sync_channel(1);
        tx.send(turns)?;
        let mut evidence = Evidence {
            since: 100_000,
            turns: Some(Turns::new(path.clone(), "main", 0)),
            reading: Some(rx),
            said: Some(Said::Works),
            ..Evidence::default()
        };
        std::fs::write(
            &path,
            format!("{}\n{started}\n", "x".repeat(INLINE as usize)),
        )?;
        for _ in 0..3 {
            assert!(evidence.poll_turns());
            assert!(evidence.reading.is_none());
            assert!(evidence.questions().is_empty());
            assert!(!evidence.turns.as_ref().unwrap().complete);
            assert_eq!(evidence.settle(CODEX, Ready, false, Instant::now()), Ready);
        }
        evidence.turns.as_mut().unwrap().retry_after = Some(Instant::now());
        assert!(!evidence.poll_turns());
        let start = Instant::now();
        while !evidence.poll_turns() {
            assert!(start.elapsed() < Duration::from_secs(3));
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(evidence.works());
        assert!(!evidence.still_asks(&pending));
        Ok(())
    }

    #[test]
    fn a_replaced_or_appended_rollout_invalidates_the_deferred_status() -> anyhow::Result<()> {
        use std::io::Seek;
        let mut file = tempfile::NamedTempFile::new()?;
        let emit = |kind| {
            json!({
                "type":"event_msg","timestamp":"1970-01-01T00:01:40Z",
                "payload":{"type":kind,"thread_id":"main"}
            })
            .to_string()
        };
        let mut evidence = Evidence {
            since: 100_000,
            turns: Some(Turns::new(file.path().to_owned(), "main", 0)),
            ..Default::default()
        };
        for replace in [true, false] {
            file.as_file_mut().set_len(0)?;
            file.rewind()?;
            writeln!(file, "{:<256}", emit("turn_started"))?;
            let mut stale = Turns::new(file.path().to_owned(), "main", 0);
            assert_eq!(stale.look(evidence.since), Some(true));
            let (tx, rx) = sync_channel(1);
            tx.send(stale)?;
            evidence.reading = Some(rx);
            if replace {
                file.rewind()?;
            }
            writeln!(file, "{:<256}", emit("turn_complete"))?;
            if replace {
                file.as_file()
                    .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(120))?;
            }
            evidence.looked = None;
            assert!(evidence.poll_turns());
            assert!(evidence.looked.is_none(), "new bytes must still be read");
            assert_eq!(
                evidence.turns.as_mut().unwrap().look(evidence.since),
                Some(false)
            );
        }
        Ok(())
    }

    /// Goes through what an agent said and showed, with the milliseconds
    /// since the start, and returns what counted each time.
    fn play(
        provider: Option<Provider>,
        steps: &[(u64, Option<Said>, Prompt)],
    ) -> Vec<(u64, Prompt)> {
        let start = Instant::now();
        let mut evidence = Evidence::default();
        let mut seen: Vec<(u64, Prompt)> = Vec::new();
        for (at, said, screen) in steps {
            evidence.said = *said;
            let now = start + Duration::from_millis(*at);
            let state = evidence.settle(provider, *screen, false, now);
            if seen.last().is_none_or(|(_, last)| *last != state) {
                seen.push((*at, state));
            }
        }
        seen
    }

    #[test]
    fn a_turn_does_not_flicker_while_the_screen_is_drawn() {
        let works = Some(Said::Works);
        let rests = Some(Said::Rests);
        for provider in [CLAUDE, CODEX] {
            let steps = [
                (0, rests, Ready),
                (100, works, Ready),
                (200, works, Working),
                (300, works, Ready),
                (400, works, Unknown),
                (500, works, Typed),
                (600, works, Working),
                // It is over before its line leaves the screen.
                (700, rests, Working),
                (800, rests, Ready),
            ];
            assert_eq!(
                play(provider, &steps),
                [(0, Ready), (100, Working), (700, Unknown), (800, Ready)]
            );
        }
    }

    #[test]
    fn a_message_counts_as_work_until_the_program_says_so() {
        let start = Instant::now();
        let mut evidence = Evidence {
            said: Some(Said::Rests),
            began: Some(start),
            ..Evidence::default()
        };
        let mut at = |ms: u64, said: Said, screen: Prompt| {
            evidence.said = Some(said);
            evidence.settle(CLAUDE, screen, false, start + Duration::from_millis(ms))
        };
        assert_eq!(at(10, Said::Rests, Typed), Working);
        assert_eq!(at(60, Said::Rests, Ready), Working);
        assert_eq!(at(120, Said::Works, Ready), Working);
        assert_eq!(at(400, Said::Rests, Ready), Ready, "a short answer");
        // Nothing came of it.
        evidence.began = Some(start);
        let mut at = |ms: u64| {
            let now = start + Duration::from_millis(ms);
            evidence.settle(CLAUDE, Ready, false, now)
        };
        assert_eq!((at(1_900), at(2_000)), (Working, Ready));
    }

    #[test]
    fn without_a_record_the_screen_has_to_stay_the_same() {
        let steps = [
            (0, None, Ready),
            (100, None, Working),
            (200, None, Ready),
            (300, None, Working),
            (400, None, Waiting),
            (500, None, Unknown),
            (600, None, Ready),
            (1_500, None, Ready),
            (1_600, None, Ready),
            (1_700, None, Waiting),
            (1_800, None, Unknown),
            (1_900, None, Waiting),
            (2_000, None, Ready),
            (2_300, None, Ready),
        ];
        assert_eq!(
            play(HERMES, &steps),
            [
                (0, Ready),
                (100, Working),
                (1_600, Ready),
                (1_700, Waiting),
                (2_300, Ready)
            ]
        );
    }

    #[test]
    fn claude_says_itself_that_it_asks() {
        let steps = [
            (0, Some(Said::Works), Working),
            (100, Some(Said::Asks), Working),
            (200, Some(Said::Asks), Unknown),
            // The answer went in. Its question leaves the screen later.
            (300, Some(Said::Works), Waiting),
            (400, Some(Said::Works), Working),
        ];
        assert_eq!(
            play(CLAUDE, &steps),
            [(0, Working), (100, Waiting), (300, Working)]
        );
        // An earlier version goes on saying that it works.
        let steps = [0, 100, 2_900, 3_100].map(|at| (at, Some(Said::Works), Waiting));
        assert_eq!(play(CLAUDE, &steps), [(0, Working), (3_100, Waiting)]);
    }

    #[test]
    fn codex_shows_its_questions_only_on_the_screen() {
        let works = Some(Said::Works);
        let steps = [
            (0, works, Working),
            (100, works, Waiting),
            (200, works, Working),
            (300, works, Waiting),
            (600, works, Waiting),
            // The screen is drawn again. The question is still there.
            (700, works, Unknown),
            (800, works, Waiting),
            (900, works, Working),
            (1_200, works, Working),
        ];
        assert_eq!(
            play(CODEX, &steps),
            [(0, Working), (600, Waiting), (1_200, Working)]
        );
        // A request that is there in full needs no second look.
        let mut evidence = Evidence {
            said: works,
            ..Evidence::default()
        };
        let state = evidence.settle(CODEX, Waiting, true, Instant::now());
        assert_eq!(state, Waiting);
    }

    #[test]
    fn a_page_of_the_program_counts_when_it_stays_open() {
        let page = Some(Said::Page);
        let steps = [
            (0, Some(Said::Rests), Ready),
            (100, page, Unknown),
            (900, page, Unknown),
            (1_000, Some(Said::Rests), Ready),
            (1_100, page, Unknown),
            (2_100, page, Unknown),
            (2_200, page, Working),
        ];
        assert_eq!(
            play(CLAUDE, &steps),
            [
                (0, Ready),
                (100, Unknown),
                (1_000, Ready),
                (1_100, Unknown),
                (2_100, Waiting)
            ]
        );
    }

    #[test]
    fn a_running_claude_says_what_it_does() -> anyhow::Result<()> {
        use crate::cli::scripted::{Cli, Mode};
        let cli = Cli::new(Mode::Idle);
        let home = cli.program.root.path().to_owned();
        std::fs::create_dir(home.join("sessions"))?;
        let note = home.join("sessions").join("21.json");
        let started = super::super::transcript::now();
        cli.journal.state.lock().unwrap().evidence.home = Some(home);
        // What a list shows right after the program wrote its note.
        let says = |status: &str| {
            let row = json!({"pid": 21, "status": status, "startedAt": started});
            std::fs::write(&note, row.to_string()).unwrap();
            cli.journal.state.lock().unwrap().evidence.looked = None;
            let session = cli.journal.live();
            (session.working, session.waiting, session.commands_running)
        };
        let (works, waits, rests) = ((true, 0, false), (false, 1, false), (false, 0, false));
        let show = |mode| cli.program.act(|script| script.mode = mode);
        assert_eq!(says("idle"), rests);
        assert!(!cli.journal.take_finished_turn(), "nothing ran yet");
        assert_eq!(says("busy"), works);
        for mode in [Mode::Working, Mode::Idle, Mode::Working, Mode::Idle] {
            show(mode);
            assert_eq!(says("busy"), works);
            assert!(!cli.journal.take_finished_turn());
        }
        show(Mode::Asking);
        assert_eq!(says("waiting"), waits);
        show(Mode::Working);
        assert_eq!(says("waiting"), waits);
        // The answer went in. The question leaves the screen later.
        show(Mode::Asking);
        assert_eq!(says("busy"), works);
        assert!(!cli.journal.take_finished_turn());
        show(Mode::Working);
        assert_eq!(says("idle"), rests);
        show(Mode::Idle);
        let left = (false, 0, true);
        assert_eq!(says("shell"), left, "a command still runs");
        // The screen shows no prompt that Togle knows. The command still runs.
        show(Mode::Working);
        assert_eq!(says("shell"), left);
        let status = cli.journal.live().agent_status;
        assert_eq!(status, Some(togle_session::AgentStatus::Watching));
        // A question that only the screen shows counts once it stays there.
        show(Mode::Asking);
        assert_eq!(says("shell"), left);
        cli.journal.state.lock().unwrap().evidence.age(SETTLE);
        assert_eq!(says("shell"), (false, 1, false), "a question comes first");
        show(Mode::Idle);
        assert_eq!(says("shell"), left);
        assert_eq!(says("idle"), rests);
        assert!(cli.journal.take_finished_turn());
        assert!(!cli.journal.take_finished_turn(), "one turn, one notice");
        Ok(())
    }

    #[test]
    fn a_note_says_what_claude_does() {
        let said = |note: Value| Said::note(&note);
        assert_eq!(said(json!({"status": "busy"})), Some(Said::Works));
        assert_eq!(said(json!({"status": "idle"})), Some(Said::Rests));
        assert_eq!(said(json!({"status": "shell"})), Some(Said::Commands));
        for (reason, expected) in [
            ("permission prompt", Said::Asks),
            ("input needed", Said::Asks),
            ("dialog open", Said::Page),
        ] {
            let note = json!({"status": "waiting", "waitingFor": reason});
            assert_eq!(said(note), Some(expected));
        }
        assert_eq!(said(json!({"status": "waiting"})), Some(Said::Asks));
        assert_eq!(said(json!({"status": "new"})), None);
        assert_eq!(said(json!({"pid": 1})), None);
    }

    #[test]
    fn a_status_from_before_resume_is_history_even_inside_the_display_tolerance() {
        let evidence = Evidence {
            since: 100_000,
            ..Evidence::default()
        };
        let ended = |at| {
            Some(Report {
                event: Event::Interrupted,
                at,
                position: 1,
            })
        };
        for at in [0, 99_999] {
            assert_eq!(evidence.report(ended(at)), ended(at));
            assert!(!evidence.stopped(ended(at)));
        }
        assert!(evidence.stopped(ended(100_001)));
    }

    #[test]
    fn current_rollout_offsets_break_ties_and_reject_a_previous_run() -> anyhow::Result<()> {
        let mut file = tempfile::NamedTempFile::new()?;
        let mut evidence = Evidence {
            since: 100_000,
            turns: Some(Turns::new(file.path().to_owned(), "main", 0)),
            ..Evidence::default()
        };
        let emit = |kind| {
            json!({
                "type":"event_msg","timestamp":"1970-01-01T00:01:40Z",
                "payload":{"type":kind,"thread_id":"main"}
            })
        };
        writeln!(file, "{}", emit("task_started"))?;
        let position = file.as_file().metadata()?.len();
        writeln!(file, "{}", emit("request_user_input"))?;
        assert_eq!(
            evidence.turns.as_mut().unwrap().look(evidence.since),
            Some(true)
        );
        let current = Some(Report {
            event: Event::Question(None),
            at: 100_000,
            position,
        });
        assert_eq!(evidence.report(current), current);
        let position = file.as_file().metadata()?.len();
        writeln!(file, "{}", emit("turn_cancelled"))?;
        writeln!(file, "{}", emit("exec_command_end"))?;
        assert_eq!(
            evidence.turns.as_mut().unwrap().look(evidence.since),
            Some(false)
        );
        let stopped = evidence.report(current).unwrap();
        assert_eq!(stopped.event, Event::Interrupted);
        assert_eq!(stopped.position, position);
        let mut resumed = Turns::new(
            file.path().to_owned(),
            "main",
            file.as_file().metadata()?.len(),
        );
        assert!(resumed.look(evidence.since).is_none());
        writeln!(file, "{}", emit("turn_started"))?;
        assert_eq!(resumed.look(evidence.since), Some(true));
        evidence.turns = None;
        assert_eq!(
            evidence.report(Some(Report {
                at: 40_000,
                ..stopped
            })),
            None
        );
        Ok(())
    }

    #[test]
    fn codex_async_questions_follow_complete_lines_from_this_run_only() -> anyhow::Result<()> {
        let mut file = tempfile::NamedTempFile::new()?;
        let row = |payload: Value| json!({"type":"response_item","timestamp":"1970-01-01T00:01:42Z","payload":payload});
        let call = |id: &str| {
            row(
                json!({"type":"function_call","name":"request_user_input_async",
            "arguments":r#"{"questions":[{"title":"Which device?","options":["Desktop","Phone"]}]}"#,
            "call_id":id}),
            )
        };
        writeln!(file, "{}", call("before"))?;
        let after = file.as_file().metadata()?.len();
        let mut evidence = Evidence {
            since: 100_000,
            turns: Some(Turns::new(file.path().to_owned(), "main", after)),
            ..Evidence::default()
        };
        let poll = |evidence: &mut Evidence| {
            evidence.turns.as_mut().unwrap().look(evidence.since);
        };
        let mut old = call("old");
        old["timestamp"] = json!("1970-01-01T00:00:12Z");
        writeln!(file, "{old}")?;
        write!(file, "{}", call("current"))?;
        poll(&mut evidence);
        assert!(evidence.questions().is_empty());
        writeln!(file)?;
        writeln!(
            file,
            "{}",
            row(json!({"type":"function_call_output","call_id":"current",
            "output":r#"{"accepted":true}"#}))
        )?;
        // An unrelated result pushes the question well out of a small tail.
        writeln!(
            file,
            "{}",
            row(json!({"type":"function_call_output","call_id":"other",
            "output":"x".repeat(MOST as usize + 512)}))
        )?;
        poll(&mut evidence);
        let [current] = evidence.questions() else {
            panic!("one live question")
        };
        let current = current.clone();
        assert!(current.id().contains("current"));
        assert!(evidence.still_asks(&current));
        let reply = row(json!({"type":"message","role":"user",
            "content":[{"type":"input_text","text":current.reply("Phone")}]}));
        write!(file, "{reply}")?;
        assert!(
            !evidence.still_asks(&current),
            "a partial line prevents input"
        );
        assert_eq!(evidence.questions().len(), 1, "no premature dismissal");
        writeln!(file)?;
        assert!(!evidence.still_asks(&current));
        assert!(evidence.questions().is_empty());
        writeln!(file, "{}", call("again"))?;
        poll(&mut evidence);
        assert_eq!(evidence.questions().len(), 1);
        file.as_file().set_len(0)?;
        poll(&mut evidence);
        assert!(evidence.questions().is_empty());
        Ok(())
    }

    #[test]
    fn the_record_of_codex_tells_when_its_turn_runs() -> anyhow::Result<()> {
        let mut file = tempfile::NamedTempFile::new()?;
        let mut turns = Turns::new(file.path().to_owned(), "main", 0);
        let started = 1_000_000_000_000;
        let time = |after: i64| {
            let at = i64::try_from(started).unwrap() + after;
            chrono::DateTime::from_timestamp_millis(at)
                .unwrap()
                .to_rfc3339()
        };
        let line = |after: i64, payload: Value| {
            json!({"timestamp": time(after), "type": "event_msg", "payload": payload}).to_string()
        };
        // The program before this one ended in the middle of a turn.
        writeln!(file, "{}", line(-60_000, json!({"type": "task_started"})))?;
        assert_eq!(turns.look(started), None);
        writeln!(file, "{}", line(10, json!({"type": "task_started"})))?;
        assert_eq!(turns.look(started), Some(true));
        let long = "x".repeat(200_000);
        writeln!(
            file,
            "{}",
            line(20, json!({"type": "agent_message", "message": long}))
        )?;
        let words = r#"It printed "task_complete" and "turn_aborted"."#;
        writeln!(
            file,
            "{}",
            line(30, json!({"type": "agent_message", "message": words}))
        )?;
        let other = json!({"type": "task_complete", "thread_id": "other"});
        writeln!(file, "{}", line(40, other))?;
        assert_eq!(turns.look(started), Some(true));
        // Half a line does not count yet.
        let end = line(50, json!({"type": "turn_aborted"}));
        write!(file, "{}", &end[..40])?;
        assert_eq!(turns.look(started), Some(true));
        writeln!(file, "{}", &end[40..])?;
        assert_eq!(turns.look(started), Some(false));
        writeln!(file, "{}", line(60, json!({"type": "turn_started"})))?;
        writeln!(file, "{}", line(70, json!({"type": "task_complete"})))?;
        writeln!(file, "{}", line(80, json!({"type": "task_started"})))?;
        assert_eq!(turns.look(started), Some(true));
        // A shorter file is another one.
        file.as_file().set_len(0)?;
        assert_eq!(turns.look(started), None);
        Ok(())
    }

    #[test]
    fn structured_osc_updates_agy_and_grok_evidence_and_report() {
        let mut archive = super::super::Archive {
            session: togle_session::Session {
                id: 1,
                pid: 1,
                folder: std::path::PathBuf::from("/tmp"),
                parent: None,
                ended: false,
                codex_profile: None,
                label: None,
                sign_in: false,
                waiting: 0,
                commands_running: false,
                new_turn: None,
                agent_status: None,
                working: false,
                background_job: None,
                account_agent: false,
                queued_start: false,
                can_resume: false,
                legacy_chat: false,
                cli: Some(togle_session::AgentProfile {
                    provider: Provider::Antigravity,
                    id: "default".into(),
                    name: "Default".into(),
                }),
                updated_at: 0,
                imported: None,
                outside: None,
                program: None,
            },
            draft: Default::default(),
            messages: Vec::new(),
            progress: Default::default(),
            queue: Vec::new(),
            delivered_replies: Vec::new(),
            context_usage: None,
            next: 0,
            next_review: 0,
            resume: None,
            empty_start: None,
            imported_images: Default::default(),
            native_images: Default::default(),
            legacy_loaded: false,
            copied_messages: 0,
            binding: None,
        };
        for provider in [Provider::Antigravity, Provider::Grok] {
            archive.session.cli.as_mut().unwrap().provider = provider;
            let mut evidence = Evidence::starting(0);
            evidence.look(
                &archive,
                Some((togle_session::AgentStatus::Working, true, 1)),
            );
            assert!(evidence.works());
            assert_eq!(evidence.report(None).map(|r| r.event), Some(Event::Work));
            evidence.age(LOOK);
            evidence.look(
                &archive,
                Some((togle_session::AgentStatus::Waiting, true, 2)),
            );
            assert_eq!(evidence.said, Some(Said::Asks));
            assert_eq!(
                evidence
                    .report(Some(Report {
                        event: Event::Work,
                        at: 0,
                        position: 1,
                    }))
                    .map(|r| r.event),
                Some(Event::Question(None))
            );
            evidence.age(LOOK);
            evidence.look(&archive, Some((togle_session::AgentStatus::Ready, true, 3)));
            assert!(evidence.rests());
            assert_eq!(evidence.report(None).map(|r| r.event), Some(Event::Answer));
            // Unstructured title hint sets `said` without overriding `osc_report`.
            evidence.age(LOOK);
            evidence.look(
                &archive,
                Some((togle_session::AgentStatus::Working, false, 4)),
            );
            assert!(evidence.works());
            assert_eq!(evidence.osc_report, None);
        }
    }
}
