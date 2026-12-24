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

    /// The small Codex lifecycle reader can see an interruption before the
    /// full conversation has caught up. Never borrow a preceding run's end.
    pub(super) fn report(&self, transcript: Option<Report>) -> Option<Report> {
        let current =
            transcript.filter(|row| row.at == 0 || row.at.saturating_add(2_000) >= self.since);
        let latest = self.turns.as_ref().and_then(|turns| turns.report);
        // Both readers use byte offsets in this rollout. Ordering by the
        // timestamp loses a question or an error emitted in the same tick.
        latest
            .filter(|turn| current.is_none_or(|row| turn.position >= row.position))
            .or(current)
    }

    /// Reads what the program says.
    pub(super) fn look(&mut self, archive: &Archive) {
        if self.looked.is_some_and(|at| at.elapsed() < LOOK) {
            return;
        }
        self.looked = Some(Instant::now());
        self.said = match &archive.session.cli {
            Some(cli) if cli.provider == Provider::Claude => self.claude(&cli.id, archive),
            Some(cli) if cli.provider == Provider::Codex => self.codex(archive),
            _ => None,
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

    fn codex(&mut self, archive: &Archive) -> Option<Said> {
        let source = archive.resume.as_ref()?;
        let same = |turns: &Turns| turns.thread == source.thread;
        if !self.turns.as_ref().is_some_and(same) {
            self.turns = Some(Turns::new(source.file().ok()?, &source.thread, self.after));
        }
        let works = self.turns.as_mut()?.look(self.since)?;
        Some(if works { Said::Works } else { Said::Rests })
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

/// The turns in the record that Codex keeps of a conversation. It writes a
/// line when a turn begins and when it ends.
pub(super) struct Turns {
    path: PathBuf,
    thread: String,
    after: u64,
    at: u64,
    report: Option<Report>,
    questions: Questions,
    displayed: Vec<Displayed>,
    complete: bool,
}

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
        }
    }

    /// Whether a turn runs. None until this program has begun one.
    fn look(&mut self, since: u64) -> Option<bool> {
        if self.follow(since).is_err() {
            // Another program holds the file for a moment, or it moved.
            self.at = self.after;
            self.questions = Questions::default();
            self.displayed.clear();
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
        let mut file = File::open(&self.path)?;
        let size = file.seek(SeekFrom::End(0))?;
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
        assert_eq!(says("shell"), (false, 0, true), "a command still runs");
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
}
