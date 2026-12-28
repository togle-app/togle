//! Meetings: the page of the Calendar, what this computer prepares for a
//! meeting, how it listens to one, and what is left of it.
mod agenda;
mod asked;
mod brief;
mod changes;
mod checked;
mod detail;
mod finder;
mod live;
mod microphone;
mod notes;
mod opened;
mod page;
mod plan;
mod reading;
mod recap;
mod record;
mod sources;
mod upcoming;
mod writing;

use crate::launcher::refresh::{self, Pending};
use crate::services::{ListedCalendar, ServiceDestination, ServicePanel, SharedEvent};
use agenda::{Entry, Key, Mark, Owner};
use chrono::NaiveDate;
use detail::{Preparer, Sight};
use eframe::egui;
#[allow(unused_imports)]
pub(crate) use opened::OpenEvent;
use page::{Cause, Scene};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use togle_native_host::Client;
use togle_native_terminal::pages::calendar::words;
use togle_native_terminal::{
    lend,
    pages::calendar::{self as design, CalendarAction, CalendarField, Form, MeetingAction, Room},
    theme::palette,
    view,
};
use togle_session::{
    Action, AgentProfile, JobRun, JobState, Meeting, MeetingAudio, MeetingSourceId, Reply,
    ScheduledJobs, Task, TaskSuggestion,
    calls::{CallCommand, CallResult, CallRow},
    geni_connections::{self, Service as Account, Source as Connection},
    geni_threads::Row as Talk,
    planner::{PlannerCommand, PlannerResult, agenda::Clock},
};
pub(crate) use upcoming::{Upcoming, UpcomingKey};

/// What the window knows that a meeting needs.
#[derive(Clone, Copy, Default)]
pub(crate) struct Around<'a> {
    /// The agents that can work in the background on this computer.
    pub workers: &'a [&'a AgentProfile],
    pub folder: &'a str,
    /// The panel of Geni is open.
    pub geni: bool,
    /// The panel shows the coordinator of the calendar.
    pub managing: bool,
    /// The conversations about letters and events.
    pub talks: &'a [Talk],
    /// The Togle account includes private answers during a call. Notes,
    /// captions, the transcript, the recap and its follow-ups never ask that.
    pub answers: bool,
}

struct PreparedWith {
    job: u64,
    profile: String,
    folder: PathBuf,
}

/// What Geni owes an answer to.
enum Asked {
    Question(String),
    Brief,
    Recap,
}

/// Only the connection that asked can get the answer. So each question has a
/// line of its own, and nothing else waits behind it.
struct Waiting {
    meeting: u64,
    asked: Asked,
    /// Nothing until the host took the question.
    ticket: Option<u64>,
    line: refresh::Line,
    /// The question itself, or a look for its answer.
    errand: Option<refresh::Errand>,
    /// When the host last said something about it.
    heard: Instant,
    connection: u64,
}

impl Waiting {
    fn ask(client: &mut Client, meeting: u64, asked: Asked, action: Action) -> Self {
        let mut line = refresh::Line::default();
        let errand = Some(line.ask(client, action));
        Self {
            meeting,
            asked,
            ticket: None,
            line,
            errand,
            heard: Instant::now(),
            connection: client.generation(),
        }
    }

    /// What the host says, once it is there. Only the question itself gives a
    /// quick host the time to answer in this frame.
    fn reply(&mut self, client: &mut Client) -> Option<std::io::Result<Reply>> {
        if let Some(errand) = &self.errand {
            let reply = match self.ticket {
                None => errand.take(client),
                Some(_) => errand.ready(client),
            }?;
            self.errand = None;
            self.heard = Instant::now();
            return Some(reply);
        }
        if self.connection != client.generation() {
            return Some(Err(std::io::ErrorKind::ConnectionReset.into()));
        }
        if self.heard.elapsed() >= POLL {
            let ticket = self.ticket?;
            self.errand = Some(self.line.look(client, Action::GeniAnswer { ticket }));
        }
        None
    }
}

/// What goes along with a question.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Along {
    Sources,
    /// What was said in the meeting that runs.
    Live,
    /// What was said in one recording.
    Clip(u64),
    /// What was said in every recording after this one.
    Said(u64),
    /// What a coding session says now.
    Result(u64),
}

enum Dialog {
    Sources(sources::Choice),
    Recap(recap::Draft),
    Invite(Box<plan::Plan>),
    Consent(Box<live::Consent>),
    Connect(live::Connect),
    /// What this computer keeps of a meeting.
    Record(u64),
    /// All meetings that left something here.
    Records,
}

impl Dialog {
    /// Someone wrote or chose something in it.
    fn holds(&self) -> bool {
        !matches!(self, Self::Record(_) | Self::Records | Self::Connect(_))
    }

    /// Shows another one in its place, or closes. Returns whether it stays.
    fn turns_into(&mut self, next: Option<Self>) -> bool {
        let Some(next) = next else { return false };
        *self = next;
        true
    }
}

/// The text of a brief that someone reviews before others read it.
struct Review {
    meeting: u64,
    /// The brief as it was then.
    brief: String,
}

/// What the host and its AI accounts can do now.
#[derive(Default)]
struct Able {
    planner: bool,
    /// The host has a list of AI accounts.
    accounts_listed: bool,
    recaps: bool,
    reviews: bool,
    calls: bool,
    audio: bool,
    /// Geni can answer.
    geni: bool,
    /// The account that writes captions, such as "OpenAI · Work".
    live: Option<String>,
    /// The connection behind that name, when the host lists its accounts.
    caption_review: Option<geni_connections::CaptionReview>,
    /// The one that would, while it doesn't work.
    down: Option<String>,
    /// The host sends only the tasks that changed.
    task_changes: bool,
    accounts: Option<Instant>,
}

/// A few words about what just worked.
struct Told {
    words: String,
    since: Instant,
}

const TOLD: Duration = Duration::from_millis(2_900);
/// How often a waiting answer is asked for.
const POLL: Duration = Duration::from_millis(350);
const UNFINISHED: &str = "Finish the current meeting edits before switching meetings.";

/// What the calendars say in one frame.
struct Board {
    clock: Clock,
    /// Every meeting, also of a hidden calendar.
    all: Vec<Entry>,
    /// The meetings that show.
    rows: Vec<Entry>,
    listed: Vec<ListedCalendar>,
    notes: Vec<String>,
    connected: bool,
    /// This computer, as its paired ones know it.
    computer: String,
}

impl Board {
    fn known(&self) -> plan::Known<'_> {
        plan::Known {
            clock: self.clock,
            all: &self.all,
            listed: &self.listed,
            computer: &self.computer,
        }
    }
}

#[derive(Default)]
pub struct Preparation {
    meetings: Vec<Meeting>,
    /// The meeting whose details are read.
    selected: Option<u64>,
    shared: Option<SharedEvent>,
    /// The event that is open and has no record yet.
    event: Option<Key>,
    view: page::View,
    finding: finder::Finding,
    /// The page turns to the day of the selected meeting.
    reveal: bool,
    new_title: Option<String>,
    refreshed: Option<Instant>,
    /// The next read is the second one after a change. It knows the open
    /// meeting and asks for what depends on that.
    follows: bool,
    reads: Pending,
    /// The changes that the host still has.
    changes: Vec<changes::Change>,
    /// What waits for the page now that an event has its record.
    wishes: Vec<changes::Wish>,
    /// What a brief can be made from, for the dialog that opens with it.
    loads: Option<sources::Loads>,
    /// The meeting of each open question about recordings, by its place.
    asked: Vec<Option<u64>>,
    able: Able,
    profile: String,
    run: Option<JobRun>,
    /// The meeting whose agent starts now.
    starts: Option<(u64, refresh::Errand)>,
    prepared_with: Option<PreparedWith>,
    error: Option<String>,
    told: Option<Told>,
    waiting: Vec<Waiting>,
    /// What was said in the meeting shows.
    hears: bool,
    /// The pages of long transcripts that someone turned to.
    reading: reading::Reading,
    /// The questions about the meeting show, and the agent for it.
    asking: bool,
    /// How often someone asked for earlier questions.
    further: usize,
    worker: bool,
    with_sources: bool,
    with_live: Option<u64>,
    with_clip: Option<(u64, u64)>,
    /// The recording of a meeting that someone wants to remove.
    removes: Option<(u64, u64)>,
    /// The page has not shown that question yet.
    removal_appears: bool,
    recording: Option<(u64, MeetingAudio)>,
    /// What the microphone does in this meeting.
    sound_read: (Option<u64>, refresh::Watch),
    /// The host did not say what the microphone does.
    recording_unknown: bool,
    audio: Option<(u64, MeetingAudio)>,
    dialog: Option<Dialog>,
    /// The meeting that a message asked for is on the calendar, so the window
    /// goes there.
    arrived: bool,
    review: Option<Review>,
    notes: notes::Notes,
    suggestions: Vec<TaskSuggestion>,
    tasks: Vec<Task>,
    mark: Option<togle_session::TaskMark>,
    calls: Vec<CallRow>,
    /// The meetings whose guests heard about a change from this window.
    sent: BTreeSet<u64>,
    live: live::Live,
    /// What the conversation about a meeting shows of it.
    happened: Vec<(UpcomingKey, String)>,
}

impl Preparation {
    /// Something that another meeting or a new window would lose.
    fn unsaved(&self) -> bool {
        self.new_title.is_some()
            || self.dialog.as_ref().is_some_and(Dialog::holds)
            || self.review.is_some()
            || !self.view.typed.meeting.question.trim().is_empty()
    }

    pub fn has_unfinished_input(&self) -> bool {
        self.unsaved()
            || !self.waiting.is_empty()
            || !self.changes.is_empty()
            || self.starts.is_some()
            || self.live.unfinished()
            || self.notes.waits()
    }

    pub fn is_recording(&self) -> bool {
        self.recording
            .as_ref()
            .is_some_and(|(_, audio)| audio.capturing)
    }

    /// What happened with meetings since the last time.
    pub(crate) fn take_happened(&mut self) -> Vec<(UpcomingKey, String)> {
        std::mem::take(&mut self.happened)
    }

    fn note(&mut self, id: u64, words: &str) {
        let event = UpcomingKey(Key::Saved(id));
        self.happened.push((event, words.to_owned()));
    }

    /// Someone started a meeting or wants to see it, so the panel of Geni
    /// shows it.
    pub(crate) fn take_live(&mut self) -> bool {
        std::mem::take(&mut self.live.opens)
    }

    /// Ends the recording. False leaves it running, so the window must stay.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn release_microphone(&mut self, client: &mut Client) -> bool {
        let stopped = matches!(client.call(Action::ReleaseMicrophone), Ok(Reply::Ok));
        if stopped {
            self.recording = None;
        } else {
            self.error = Some("Could not stop the microphone. Use Stop mic, then close.".into());
        }
        self.refreshed = None;
        stopped
    }

    /// Puts the open meeting away.
    pub fn show_agenda(&mut self) {
        self.read(None);
        self.shared = None;
        self.event = None;
        self.new_title = None;
        self.dialog = None;
        self.view.close();
        self.finding.close();
    }

    /// Whether the page is a list with the open meeting beside it. That list
    /// stays when a Geni session opens over the page.
    pub fn lists(&self) -> bool {
        self.view.lists
    }

    pub fn draft_meeting(&mut self, title: String) {
        if self.has_unfinished_input() {
            self.error = Some("Finish your meeting edits before creating another.".into());
            return;
        }
        self.show_agenda();
        self.new_title = Some(title);
    }

    /// Opens the meeting with this title, when the list has it.
    pub fn select_called(&mut self, title: &str) {
        let found = self.meetings.iter().find(|meeting| meeting.title == title);
        if let Some(id) = found.map(|meeting| meeting.id) {
            self.select(id);
        }
    }

    /// Opens a meeting, with the day that it is on.
    pub fn select(&mut self, id: u64) {
        self.shared = None;
        self.event = None;
        self.read(Some(id));
        self.view.open = true;
        self.reveal = true;
    }

    /// Reads another meeting. What belongs to the last one goes.
    fn read(&mut self, id: Option<u64>) {
        if self.selected == id {
            return;
        }
        self.selected = id;
        self.refreshed = None;
        self.follows = false;
        self.run = None;
        self.prepared_with = None;
        self.review = None;
        self.removes = None;
        self.view.typed.meeting = design::MeetingText::default();
        self.with_sources = false;
        self.hears = false;
        self.asking = false;
        self.further = 0;
        self.worker = false;
    }

    fn tell(&mut self, words: impl Into<String>) {
        self.told = Some(Told {
            words: words.into(),
            since: Instant::now(),
        });
    }

    fn meeting(&self, id: u64) -> Option<&Meeting> {
        self.meetings.iter().find(|meeting| meeting.id == id)
    }

    /// Takes in a meeting that the host just answered with.
    fn keep(&mut self, meeting: Meeting) {
        self.refreshed = None;
        let mut meetings = self.meetings.iter_mut();
        match meetings.find(|one| one.id == meeting.id) {
            // Another change was quicker, and its answer is the newer one.
            Some(one) if one.version > meeting.version => {}
            Some(one) => *one = meeting,
            None => self.meetings.push(meeting),
        }
    }

    /// A row comes without its brief, its recap and its chat. The open meeting
    /// keeps the ones it had until its own read comes back.
    fn take(&mut self, mut rows: Vec<Meeting>) {
        let shown = self
            .meetings
            .iter_mut()
            .find(|meeting| Some(meeting.id) == self.selected);
        if let Some(shown) = shown
            && let Some(row) = rows.iter_mut().find(|row| row.id == shown.id)
        {
            row.geni_history = std::mem::take(&mut shown.geni_history);
            row.preparation = shown.preparation.take();
            row.recap = shown.recap.take();
        }
        self.meetings = rows;
    }

    fn refresh(&mut self, ctx: &egui::Context, client: &mut Client) {
        let interval = Duration::from_secs(1);
        ctx.request_repaint_after(interval);
        self.learn(client);
        // After a change the page shows everything at once. What depends on
        // the open meeting is asked right after that is there.
        let at_once = self.refreshed.is_none() && !self.follows;
        let mut reads = std::mem::take(&mut self.reads);
        let asked = std::cell::RefCell::new(None);
        let asks = || {
            let mut asks = self.asks();
            if !at_once {
                asks.extend(self.asks_of_open());
            }
            let audio = |ask: &Action| match ask {
                Action::MeetingAudio { id } => Some(*id),
                _ => None,
            };
            asked.replace(Some(asks.iter().map(audio).collect()));
            asks
        };
        let mut refreshed = self.refreshed;
        let replies = reads.renew_all(ctx, client, &mut refreshed, interval, asks);
        self.reads = reads;
        self.refreshed = refreshed;
        if let Some(asked) = asked.into_inner() {
            self.asked = asked;
        }
        let Some(replies) = replies else {
            return;
        };
        for (reply, audio) in replies.into_iter().zip(std::mem::take(&mut self.asked)) {
            if let Ok(reply) = reply {
                self.hear(reply, audio);
            }
        }
        self.follows = at_once && !self.asks_of_open().is_empty();
        if self.follows {
            self.refreshed = None;
            ctx.request_repaint();
        }
        if self.preparation().is_none() {
            self.prepared_with = None;
        }
        let audio = self.audio.iter().map(|(id, audio)| (*id, audio));
        for (id, audio) in audio.chain(self.live.last_audio()) {
            self.reading.renew(client, id, audio);
        }
    }

    /// The scheduled job that prepares the open meeting.
    fn preparation(&self) -> Option<u64> {
        let meeting = self.selected.and_then(|id| self.meeting(id));
        meeting?.preparation_job
    }

    /// The meetings that the page and the panel show. The panel can have
    /// another one than the page.
    fn open_meetings(&self) -> impl Iterator<Item = u64> + use<> {
        let ended = self.live.ended().filter(|id| self.selected != Some(*id));
        [self.selected, ended].into_iter().flatten()
    }

    /// What the list, the open meeting and the panel show.
    fn asks(&self) -> Vec<Action> {
        let mut asks = vec![Action::Meetings];
        asks.extend(self.open_meetings().map(|id| Action::Meeting { id }));
        // The recordings of a meeting that just ended can still change.
        let ended = self.live.ended().filter(|_| self.live.records());
        let ended = ended.filter(|id| self.selected != Some(*id));
        let audio = ended.into_iter().chain(self.selected);
        asks.extend(audio.map(|id| Action::MeetingAudio { id }));
        if self.able.calls {
            asks.push(Action::Calls {
                command: CallCommand::List,
            });
        }
        let fresh = |at: Instant| at.elapsed() < Duration::from_secs(5);
        if !self.able.accounts.is_some_and(fresh) {
            asks.push(Action::GeniConnection);
            if self.able.accounts_listed {
                asks.push(Action::GeniConnections {
                    command: geni_connections::Command::List,
                });
            }
        }
        asks
    }

    /// What only an open meeting with a recap or a preparation needs.
    fn asks_of_open(&self) -> Vec<Action> {
        let mut asks = Vec::new();
        let mut open = self.open_meetings().filter_map(|id| self.meeting(id));
        if self.able.recaps && open.any(|meeting| meeting.recap.is_some()) {
            asks.push(Action::TaskSuggestions);
            asks.push(match self.able.task_changes {
                true => Action::TaskChanges { since: self.mark },
                false => Action::Tasks,
            });
        }
        asks.extend(self.preparation().map(|_| Action::ScheduledJobs));
        asks
    }

    /// `audio` is the meeting whose recordings the answer lists.
    fn hear(&mut self, reply: Reply, audio: Option<u64>) {
        match reply {
            Reply::Meetings(meetings) => self.take(meetings),
            Reply::Meeting(detail) => {
                if let Some(meeting) = self.meetings.iter_mut().find(|one| one.id == detail.id) {
                    *meeting = detail;
                }
            }
            Reply::MeetingAudio(clips) => {
                if let Some(id) = audio {
                    self.set_audio(id, clips);
                }
            }
            Reply::Calls(CallResult::List(list)) => self.calls = list.calls,
            Reply::TaskSuggestions(rows) => self.suggestions = rows,
            Reply::Tasks(rows) => self.tasks = rows,
            Reply::TaskChanges(part) => {
                part.apply(&mut self.mark, &mut self.tasks);
            }
            Reply::ScheduledJobs(jobs) => self.follow_run(jobs),
            Reply::GeniConnection(connection) => {
                self.able.accounts = Some(Instant::now());
                self.able.geni = connection.connected();
                // A host without a list has one account, and it is this one.
                if !self.able.accounts_listed {
                    let key = connection.model.is_some();
                    self.able.live = key.then(|| Account::OpenAi.label().to_owned());
                    self.able.caption_review = None;
                    self.able.down = None;
                }
            }
            Reply::GeniConnections(view) => {
                self.able.caption_review = caption_row(&view.rows, true).and_then(|row| {
                    let Connection::Connection(id) = &row.source else {
                        return None;
                    };
                    Some(geni_connections::CaptionReview {
                        connection: id.clone(),
                        at: view.at.clone(),
                    })
                });
                self.able.live = captions(&view.rows, true);
                self.able.down = captions(&view.rows, false);
            }
            _ => {}
        }
    }

    /// The agent that prepared the open meeting, and how far it is.
    fn follow_run(&mut self, jobs: ScheduledJobs) {
        let Some(id) = self.preparation() else {
            return;
        };
        self.prepared_with = None;
        let mut jobs = jobs.jobs.into_iter();
        let job = jobs.find(|job| job.id == id && job.schedule.meeting == self.selected);
        let worked = self.run.as_ref().is_some_and(|run| run.state.active());
        self.run = job.and_then(|job| {
            self.prepared_with = Some(PreparedWith {
                job: id,
                profile: job.schedule.profile,
                folder: job.schedule.folder,
            });
            job.latest
        });
        let done = self.run.as_ref().map(|run| run.state) == Some(JobState::Finished);
        if let Some(id) = self.selected.filter(|_| worked && done) {
            self.prepared(id);
        }
    }

    /// What this host can do.
    fn learn(&mut self, client: &Client) {
        let able = &mut self.able;
        able.planner = client.supports_meeting_planner();
        able.recaps = client.supports_task_suggestions();
        able.reviews = client.supports_meeting_reviews();
        able.calls = client.supports_saved_calls();
        able.accounts_listed = client.supports_geni_connections();
        let heard = self
            .audio
            .as_ref()
            .is_some_and(|(_, audio)| audio.available);
        able.audio = client.supports_voice() || heard;
        able.task_changes = client.supports_task_changes();
    }

    fn entries(&self, calendar: &mut ServicePanel) -> (Clock, Vec<Entry>) {
        let calendars = calendar.calendars();
        let recording = self.recording.as_ref().map(|(id, _)| *id);
        let recording = recording.or(self.live.meeting());
        let found = self.view.found();
        let mut all = agenda::entries(&self.meetings, &calendars, &self.calls, recording, found);
        for entry in &mut all {
            if entry.mark.is_none() && entry.saved().is_some_and(|id| self.sent.contains(&id)) {
                entry.mark = Some(Mark::Sent);
            }
        }
        (calendars.clock, all)
    }

    fn board(&self, calendar: &mut ServicePanel, around: &Around<'_>) -> Board {
        let (clock, all) = self.entries(calendar);
        Board {
            clock,
            rows: agenda::visible(all.clone()),
            all,
            listed: calendar.listed_calendars(around.workers),
            notes: calendar.calendar_notes(),
            connected: calendar.has_calendars() || !self.meetings.is_empty(),
            computer: calendar.computer().to_owned(),
        }
    }

    /// The page of the Calendar.
    pub(crate) fn show(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
        calendar: &mut ServicePanel,
        around: &Around<'_>,
    ) -> Option<ServiceDestination> {
        self.refresh(ctx, client);
        calendar.refresh_calendar(ctx, client);
        self.view.refresh_search(ctx, client);
        let gone = |event: &SharedEvent| !calendar.current_shared(event);
        if self.shared.as_ref().is_some_and(gone) {
            self.shared = None;
            self.view.close();
        }
        let mut board = self.board(calendar, around);
        self.view.keep_scope(&board.listed);
        if let Some(name) = self.view.scope() {
            board.rows.retain(|entry| entry.account == name);
        }
        if let Some(title) = self.new_title.take() {
            self.plan_meeting(title, &board.known());
        }
        view::page(ctx, |ui| self.draw(ui, client, calendar, around, &board))
    }

    fn draw(
        &mut self,
        ui: &mut egui::Ui,
        client: &mut Client,
        calendar: &mut ServicePanel,
        around: &Around<'_>,
        board: &Board,
    ) -> Option<ServiceDestination> {
        let ctx = ui.ctx().clone();
        let p = palette(ui.visuals());
        let rect = ui.max_rect();
        let clock = board.clock;
        let room = Room {
            width: rect.width(),
            window: ctx.content_rect().size().into(),
            narrow: view::narrow(&ctx),
            geni: around.geni,
        };
        let scene = Scene {
            p,
            clock,
            room,
            rows: &board.rows,
            listed: &board.listed,
            notes: &board.notes,
            connected: board.connected,
        };
        if view::goes_back(&ctx) {
            self.leave(|page| page.view.close());
        }
        self.follow_reveal(board);
        let grid = scene.connected && self.view.grid(room);
        let sight = Sight {
            scene: &scene,
            around,
            computer: &board.computer,
        };
        let shown = self.shown(&sight, board, grid);
        let meeting = shown.and_then(|entry| self.meeting_page(&sight, calendar, entry));
        let owners = shown.map_or(&[][..], |entry| owners_of(&board.rows, entry));
        let finding = grid && self.finding.open && !self.view.open;
        let days = togle_session::planner::agenda::week(self.view.day(&clock));
        let (groups, slots, finder) = if finding {
            let own = plan::own(&board.listed);
            let groups = finder::groups(&board.all, &own);
            let slots = finder::slots(&board.all, &days, self.finding.minutes(), &clock);
            let keeper = plan::home(&board.listed, self.view.scope());
            let into = crate::services::short_label(keeper);
            let looked = looked_at(&board.listed);
            let page = self.finding.page(&groups, &slots, &looked, into, &clock);
            (groups, slots, Some(page))
        } else {
            (Vec::new(), Vec::new(), None)
        };
        let mut page = self.view.calendar(&scene, meeting, owners, finder);
        page.manage = Some(around.managing);
        self.view.shown = shown.map(|entry| entry.key.clone());
        self.view.lists = !grid;

        let focused = ctx.memory(egui::Memory::focused);
        let fields = [
            CalendarField::Search,
            CalendarField::Question,
            CalendarField::Excerpt,
        ];
        let focused = fields.into_iter().find(|one| Some(one.id()) == focused);
        let typed = &mut self.view.typed;
        let seen = view::show(ui, rect, design::calendar(p, &page, typed, focused));
        self.removal_appears = false;

        let (scopes, chosen) = self.view.scopes(&board.listed);
        if let Some(at) = view::pick(seen.answer("scope"), &scopes, Some(chosen)) {
            self.leave(|page| page.view.take_scope(scopes.get(at).cloned()));
            self.finding.close();
            ctx.request_repaint();
        }
        if finding {
            let (names, chosen) = self.finding.who(&groups);
            if let Some(at) = view::pick(seen.answer("finder-who"), &names, Some(chosen)) {
                self.finding.take_who(&groups, at);
                ctx.request_repaint();
            }
            let names = finder::LENGTHS.map(|minutes| format!("{minutes} min"));
            let minutes = self.finding.minutes();
            let chosen = finder::LENGTHS.iter().position(|one| *one == minutes);
            if let Some(at) = view::pick(seen.answer("finder-length"), &names, chosen) {
                self.finding.take_minutes(at);
                ctx.request_repaint();
            }
        }
        let names: Vec<_> = around
            .workers
            .iter()
            .map(|one| crate::jobs::account_name(one))
            .collect();
        let mut workers = around.workers.iter();
        let chosen = workers.position(|one| one.schedule_key() == self.profile);
        if let Some(at) = view::pick(seen.answer("worker"), &names, chosen)
            && let Some(worker) = around.workers.get(at)
        {
            self.profile = worker.schedule_key();
            ctx.request_repaint();
        }

        let mut actions = seen.actions;
        let send = CalendarAction::Meeting(MeetingAction::Ask);
        if focused == Some(CalendarField::Question)
            && ui.input(|input| input.key_pressed(egui::Key::Enter))
            && !actions.contains(&send)
        {
            actions.push(send);
        }
        let key = shown.map(|entry| entry.key.clone());
        let mut next = None;
        for action in actions {
            ctx.request_repaint();
            let to = match action {
                CalendarAction::Meeting(action) => key.as_ref().and_then(|key| {
                    self.meeting_action(&ctx, client, calendar, around, key, action)
                }),
                CalendarAction::FindTime if grid => {
                    if self.view.open {
                        self.leave(|page| page.view.close());
                        self.finding.open = !self.view.open;
                    } else {
                        self.finding.toggle();
                    }
                    None
                }
                CalendarAction::Slot(at) => {
                    self.finding.take(slots.get(at), &clock);
                    None
                }
                CalendarAction::ReviewInvite => {
                    if let Some(found) = self.finding.found(&groups, &slots, &clock) {
                        self.error = None;
                        let keeper = plan::home(&board.listed, self.view.scope());
                        let plan = plan::Plan::found(found, keeper, &clock);
                        self.dialog = Some(Dialog::Invite(Box::new(plan)));
                    }
                    None
                }
                action => self.page_action(&ctx, client, calendar, &scene, board, action),
            };
            next = to.or(next);
        }
        self.settle(client);
        // An event has its record now and goes on with what someone wanted.
        if let Some((id, action)) = key.as_ref().and_then(|key| self.wished(key)) {
            ctx.request_repaint();
            let key = Key::Saved(id);
            let to = self.meeting_action(&ctx, client, calendar, around, &key, action);
            next = to.or(next);
        }
        self.show_words(&ctx, calendar);
        next
    }

    /// Takes every answer that is there by now. The page of it can be gone.
    fn settle(&mut self, client: &mut Client) {
        self.settle_changes(client);
        self.settle_sources(client);
        for (id, asks, problem) in self.reading.settle(client) {
            match asks {
                reading::Asks::Page => self.error = Some(problem),
                reading::Asks::Panel => self.live.trouble(id, Some(problem)),
                // The words from before stay.
                reading::Asks::Nobody => {}
            }
        }
    }

    /// Someone opened a meeting from elsewhere, so the page goes to its day.
    fn follow_reveal(&mut self, board: &Board) {
        if !self.reveal {
            return;
        }
        let shared = self.shared.clone().map(Key::Shared);
        let shared = shared.or_else(|| self.event.clone());
        let Some(key) = shared.or(self.selected.map(Key::Saved)) else {
            self.reveal = false;
            return;
        };
        let mut all = board.all.iter();
        let Some(entry) = all.find(|entry| entry.key == key) else {
            return;
        };
        self.reveal = false;
        if let Some(start) = entry.row.start {
            self.view.go(board.clock.day(start), &board.clock);
        }
        self.view.open = true;
    }

    /// The meeting beside the list or the week.
    fn shown<'a>(&mut self, sight: &Sight<'_>, board: &'a Board, grid: bool) -> Option<&'a Entry> {
        let of = |key: &Key| board.all.iter().find(|entry| entry.key == *key);
        // The list can have the record of an event before its answer is here.
        if let Some(id) = self.event.as_ref().and_then(|key| self.record_of(key)) {
            self.event = None;
            self.read(Some(id));
        }
        if self.view.open {
            let shared = self.shared.clone().map(Key::Shared);
            let entry = shared
                .or_else(|| self.event.clone())
                .or(self.selected.map(Key::Saved))
                .and_then(|key| of(&key));
            if entry.is_some() {
                return entry;
            }
            // It is gone. A new one is not in the list yet.
            if !self.reveal {
                self.view.close();
            }
        }
        if grid || sight.scene.room.narrow {
            return None;
        }
        if self.unsaved() && self.dialog.is_none() {
            // Someone types about the meeting that stood there by itself.
            return self.selected.and_then(|id| of(&Key::Saved(id)));
        }
        let clock = &board.clock;
        let days = self.view.days(clock);
        let first = self.view.first(&board.rows, &days, clock);
        if self.dialog.is_none() {
            self.read(first.and_then(Entry::saved));
        }
        first
    }

    fn meeting_page(
        &mut self,
        sight: &Sight<'_>,
        calendar: &ServicePanel,
        entry: &Entry,
    ) -> Option<design::Meeting> {
        match &entry.key {
            Key::Saved(id) => self.saved(sight, *id, entry),
            Key::Shared(event) => {
                let one = calendar.shared_meeting(event)?;
                let talked = self.talked(sight.around, &entry.key);
                Some(sight.shared(entry, &one, talked))
            }
            Key::Direct(_) | Key::Event(_) => Some(self.preview(sight, entry)),
        }
    }

    /// Goes on to something else, unless someone would lose what they typed.
    fn leave(&mut self, go: impl FnOnce(&mut Self)) {
        if self.unsaved() {
            self.error = Some(UNFINISHED.into());
        } else {
            self.error = None;
            self.shared = None;
            self.event = None;
            go(self);
        }
    }

    fn page_action(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
        calendar: &mut ServicePanel,
        scene: &Scene<'_>,
        board: &Board,
        action: CalendarAction,
    ) -> Option<ServiceDestination> {
        let clock = board.clock;
        let day_of = |day: i64| {
            let day = i32::try_from(day).ok()?;
            NaiveDate::from_num_days_from_ce_opt(day)
        };
        match action {
            CalendarAction::Form(form) => self.leave(|page| {
                page.view.take_form(form);
                page.view.close();
                page.finding.close();
            }),
            CalendarAction::Today => self.leave(|page| page.view.go(clock.today(), &clock)),
            CalendarAction::Week(weeks) => self.leave(|page| page.view.go_weeks(weeks, &clock)),
            CalendarAction::Day(day) => {
                let day = day_of(day)?;
                self.leave(|page| page.view.go(day, &clock));
            }
            CalendarAction::OpenDay(day) => {
                let day = day_of(day)?;
                self.leave(|page| {
                    page.view.take_form(Form::Agenda);
                    page.view.go(day, &clock);
                    page.finding.close();
                });
            }
            CalendarAction::Back => self.leave(|page| {
                page.view.close();
                page.finding.close();
            }),
            CalendarAction::CloseFinder => self.finding.close(),
            CalendarAction::Search => self.view.toggle_search(ctx),
            CalendarAction::New => self.plan_meeting(String::new(), &board.known()),
            CalendarAction::Open(at) => {
                view::chosen(ctx);
                let entry = board.rows.get(at)?;
                if self.unsaved() {
                    self.error = Some(UNFINISHED.into());
                } else if let Some(key) = self.view.press(entry) {
                    let day = entry.row.start.map(|start| clock.day(start));
                    self.open(client, &key, day, &clock);
                }
            }
            CalendarAction::FindTime => {
                if self.able.geni {
                    let day = self.view.day(&clock).max(clock.today());
                    let words = format!("Find 30 free minutes {}", on_day(day, &clock));
                    return Some(ServiceDestination::Ask(words));
                }
                self.plan_meeting(String::new(), &board.known());
            }
            CalendarAction::Manage => return Some(ServiceDestination::ManageCalendar),
            CalendarAction::Plan => {
                if self.able.geni {
                    let day = self.view.day(&clock);
                    let words = format!("What’s on my calendar {}?", on_day(day, &clock));
                    return Some(ServiceDestination::Ask(words));
                }
                self.error = Some("Connect Geni to an AI account to plan your day.".into());
            }
            CalendarAction::FindAgent => {
                if self.able.geni {
                    return Some(ServiceDestination::Ask("Connect my calendar".into()));
                }
                calendar.open_calendar_settings();
            }
            CalendarAction::Connections => calendar.open_calendar_settings(),
            CalendarAction::Status => {
                let scope = self.view.scope();
                let mut listed = board.listed.iter();
                let listed = listed.find(|row| Some(row.account.as_str()) == scope);
                if !calendar.open_calendar_status(listed) {
                    calendar.open_calendar_settings();
                }
            }
            CalendarAction::Trouble(at) => {
                let troubles = self.view.troubles(scene);
                match troubles.get(at)?.1 {
                    Cause::Agent(job) => calendar.open_calendar_agent(job),
                    Cause::Calendars => calendar.open_calendar_settings(),
                }
            }
            CalendarAction::Recover(step, failure) => calendar.recover(client, step, failure),
            // The panel of the window has its own button.
            CalendarAction::Geni
            | CalendarAction::Slot(_)
            | CalendarAction::ReviewInvite
            | CalendarAction::Meeting(_) => {}
        }
        None
    }

    /// Opens a meeting from the list. An event without a record gets one.
    fn open(&mut self, client: &mut Client, key: &Key, day: Option<NaiveDate>, clock: &Clock) {
        if !self.turn_to(client, key) {
            return;
        }
        if let Some(day) = day {
            self.view.go(day, clock);
        }
        self.view.open = true;
    }

    /// The page goes to this meeting. An event shows at once with what its
    /// calendar says, and its record comes later.
    fn turn_to(&mut self, client: &mut Client, key: &Key) -> bool {
        if self.unsaved() {
            self.error = Some(UNFINISHED.into());
            return false;
        }
        self.error = None;
        self.finding.close();
        let (selected, shared, event) = match key {
            Key::Saved(id) => (Some(*id), None, None),
            Key::Shared(event) => (None, Some(event.clone()), None),
            Key::Event(_) | Key::Direct(_) => {
                if !self.keep_event(client, key, changes::Then::Kept) {
                    return false;
                }
                (None, None, Some(key.clone()))
            }
        };
        self.read(selected);
        self.shared = shared;
        self.event = event;
        true
    }

    /// Opens a meeting that another page shows. The Calendar turns to its day.
    fn open_elsewhere(&mut self, client: &mut Client, key: &Key) {
        if self.turn_to(client, key) {
            self.view.open = true;
            self.reveal = true;
        }
    }

    /// What gives an event its private record.
    fn record_action(&mut self, client: &Client, key: &Key) -> Option<Action> {
        match key {
            Key::Saved(_) | Key::Shared(_) => None,
            Key::Event(event) => Some(Action::SaveMeeting {
                id: None,
                version: None,
                title: String::new(),
                starts_at: None,
                calendar: Some(event.clone()),
            }),
            Key::Direct(event) if client.supports_meeting_planner() => {
                let event = event.clone();
                let command = PlannerCommand::Open { event };
                Some(Action::Planner { command })
            }
            Key::Direct(_) => {
                self.error = Some("Reconnect to the calendar and open this event again.".into());
                None
            }
        }
    }

    /// The record that an event has already.
    fn record_of(&self, key: &Key) -> Option<u64> {
        let mut meetings = self.meetings.iter();
        let one = meetings.find(|meeting| match key {
            Key::Direct(link) => meeting.direct.as_ref() == Some(link),
            Key::Event(link) => meeting.calendar.as_ref() == Some(link),
            Key::Saved(_) | Key::Shared(_) => false,
        });
        one.map(|meeting| meeting.id)
    }

    /// The private record of a meeting that starts now. The recording goes
    /// into it, so it has to be there first.
    fn record(&mut self, client: &mut Client, key: &Key) -> Option<u64> {
        if let Key::Saved(id) = key {
            return Some(*id);
        }
        let action = self.record_action(client, key)?;
        self.saves(client, key, action)
    }

    /// A meeting without a time that only this computer keeps. It starts now.
    fn create(&mut self, client: &mut Client, title: String) -> Option<u64> {
        let action = Action::SaveMeeting {
            id: None,
            version: None,
            title,
            starts_at: None,
            calendar: None,
        };
        self.saves(client, &Key::Saved(0), action)
    }

    fn saves(&mut self, client: &mut Client, key: &Key, action: Action) -> Option<u64> {
        let reply = client.call(action);
        self.refreshed = None;
        match changes::Then::Kept.read(key, reply) {
            Ok(meeting) => {
                let meeting = meeting?;
                let id = meeting.id;
                self.keep(meeting);
                self.error = None;
                Some(id)
            }
            Err(problem) => {
                self.error = Some(problem);
                None
            }
        }
    }

    /// Changes one thing about a meeting that has a record.
    fn change(&mut self, client: &mut Client, id: u64, then: changes::Then, action: Action) {
        self.send_change(client, Key::Saved(id), then, move |host| host.call(action));
    }

    /// Has the meeting prepared by whoever can do it now.
    fn prepare(&mut self, client: &mut Client, around: &Around<'_>, id: u64) {
        let Some(meeting) = self.meeting(id) else {
            return;
        };
        if self.preparing(id).is_some() {
            return;
        }
        let version = meeting.version;
        let profile = match self.preparer(around, Some(meeting)) {
            Preparer::Nobody(why) => {
                self.error = Some(why);
                return;
            }
            Preparer::Agent(key) => key,
            Preparer::Geni => {
                let command = PlannerCommand::Brief { id, version };
                self.waits(client, id, Asked::Brief, Action::Planner { command });
                return;
            }
        };
        self.work(client, around, id, version, profile);
    }

    /// Has the agent prepare the meeting that someone chose for it.
    fn work_with_chosen(&mut self, client: &mut Client, around: &Around<'_>, id: u64) {
        let Some(version) = self.meeting(id).map(|meeting| meeting.version) else {
            return;
        };
        let mut workers = around.workers.iter();
        if workers.any(|one| one.schedule_key() == self.profile) {
            let profile = self.profile.clone();
            self.work(client, around, id, version, profile);
        }
    }

    /// Has an agent prepare the meeting with a run of its own. The host can
    /// need long to start it, so the page goes on.
    fn work(
        &mut self,
        client: &mut Client,
        around: &Around<'_>,
        id: u64,
        version: u64,
        profile: String,
    ) {
        if self.starts.is_some() {
            self.error = Some("An agent is still starting. Try again soon.".into());
            return;
        }
        let action = Action::PrepareMeeting {
            id,
            version,
            profile,
            folder: PathBuf::from(around.folder),
        };
        self.error = None;
        self.starts = Some((id, refresh::Errand::start(client, action)));
        self.started(client);
    }

    /// Takes what came of the start. It counts for its meeting, whichever one
    /// is open by now.
    fn started(&mut self, client: &Client) {
        let start = self.starts.as_ref();
        let Some(end) = start.and_then(|(_, start)| start.take(client)) else {
            return;
        };
        let Some((id, _)) = self.starts.take() else {
            return;
        };
        self.refreshed = None;
        match end {
            Ok(Reply::JobRun(run)) => {
                if self.selected == Some(id) {
                    self.run = Some(run);
                }
            }
            Ok(Reply::Error(error)) => self.error = Some(error),
            Ok(_) => self.error = Some("Could not update the meeting.".into()),
            Err(_) => {
                let words = "The start is unconfirmed. Check the meeting before you try again.";
                self.error = Some(words.into());
            }
        }
    }

    /// Asks for something that Geni needs long for.
    fn waits(&mut self, client: &mut Client, id: u64, asked: Asked, action: Action) {
        self.error = None;
        self.waiting.push(Waiting::ask(client, id, asked, action));
        self.collect_answers(client);
    }

    /// Hands words about a meeting to Geni. The answer comes later.
    fn ask_geni(
        &mut self,
        client: &mut Client,
        id: u64,
        asked: Asked,
        text: String,
        along: &[Along],
    ) {
        let clip = along.iter().find_map(|one| match one {
            Along::Clip(clip) => Some(*clip),
            _ => None,
        });
        let said_after = along.iter().find_map(|one| match one {
            Along::Said(after) => Some(*after),
            _ => None,
        });
        let result = along.iter().find_map(|one| match one {
            Along::Result(session) => Some(MeetingSourceId::Agent(*session)),
            _ => None,
        });
        // Others read the recap, so no private question goes into it.
        let apart = matches!(asked, Asked::Recap);
        let action = Action::AskMeetingGeni {
            id,
            text,
            include_sources: along.contains(&Along::Sources),
            transcript: clip,
            live_transcript: along.contains(&Along::Live),
            result,
            apart,
            said_after,
        };
        self.waits(client, id, asked, action);
    }

    fn meeting_action(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
        calendar: &mut ServicePanel,
        around: &Around<'_>,
        key: &Key,
        action: MeetingAction,
    ) -> Option<ServiceDestination> {
        if action == MeetingAction::Talk {
            return Some(ServiceDestination::Talk(UpcomingKey(key.clone())));
        }
        if let Key::Shared(event) = key {
            if action == MeetingAction::Request {
                calendar.prepare_shared(client, event);
            }
            return None;
        }
        if action == MeetingAction::Live {
            self.live.opens = true;
            return None;
        }
        // Whoever does something with an event keeps a record of it.
        let Some(id) = key.saved() else {
            self.keep_event(client, key, changes::Then::Act(action));
            return None;
        };
        if self.selected != Some(id) {
            self.read(Some(id));
        }
        let meeting = self.meeting(id)?;
        let version = meeting.version;
        match action {
            MeetingAction::Edit => {
                let clock = calendar.calendars().clock;
                let plan = plan::Plan::edit(meeting, &clock);
                self.error = None;
                self.dialog = Some(Dialog::Invite(Box::new(plan)));
            }
            MeetingAction::Prepare => self.prepare(client, around, id),
            MeetingAction::Start | MeetingAction::Offer => {
                let start = (Some(Key::Saved(id)), meeting.title.clone());
                return self.ask_answers(client, around.answers, start);
            }
            MeetingAction::Notes => {
                let title = meeting.title.clone();
                self.ask_notes(Some(Key::Saved(id)), title);
            }
            MeetingAction::Transcript => self.hears = !self.hears,
            MeetingAction::Sources => self.open_sources(client, id),
            MeetingAction::Link(at) => {
                return Some(match &meeting.sources.get(at)?.id {
                    MeetingSourceId::Agent(session) => ServiceDestination::Run(*session),
                    MeetingSourceId::Inbox(_) => ServiceDestination::Inbox,
                });
            }
            MeetingAction::FollowUp(at) => return self.follow_up(client, id, at, false),
            MeetingAction::LinkTask(at) => return self.follow_up(client, id, at, true),
            MeetingAction::Record => self.open_record(id),
            MeetingAction::Recap => self.dialog = Some(Dialog::Recap(recap::Draft::new(meeting))),
            MeetingAction::Questions => {
                self.asking = !self.asking;
                if self.asking && self.able.geni {
                    let field = CalendarField::Question.id();
                    ctx.memory_mut(|memory| memory.request_focus(field));
                }
            }
            MeetingAction::Include(at) => {
                let audio = self.audio.as_ref().filter(|(of, _)| *of == id);
                let along = self.along(meeting, audio.map(|(_, audio)| audio));
                let (one, _, on) = along.into_iter().nth(at)?;
                match one {
                    Along::Sources => self.with_sources = !on,
                    Along::Live => self.with_live = (!on).then_some(id),
                    Along::Clip(clip) => self.with_clip = (!on).then_some((id, clip)),
                    // Only the meeting that runs has one.
                    Along::Result(_) | Along::Said(_) => {}
                }
            }
            MeetingAction::Ask => {
                // A question during a call is a private answer. Before and
                // after it, Geni just prepares and reviews the meeting.
                if self.live.runs(id) && !self.live.answers() && !around.answers {
                    return Some(ServiceDestination::PrivateAnswers);
                }
                self.ask(ctx, client, id);
            }
            MeetingAction::Earlier => self.further += 1,
            MeetingAction::Worker => self.worker = !self.worker,
            MeetingAction::Work => self.work_with_chosen(client, around, id),
            MeetingAction::OpenRun => {
                let run = self.run.as_ref()?;
                return run.session.map(ServiceDestination::Run);
            }
            MeetingAction::Devices => {
                let allow = !meeting.device_preparation;
                let action = Action::AllowDevicePreparation { id, version, allow };
                self.change(client, id, changes::Then::Devices(allow), action);
            }
            MeetingAction::Review => {
                let brief = meeting.preparation.clone()?;
                self.view.typed.meeting.excerpt = brief::excerpt(&brief);
                self.review = Some(Review { meeting: id, brief });
            }
            MeetingAction::KeepPrivate => self.review = None,
            MeetingAction::Share => {
                let review = self.review.as_ref().filter(|review| review.meeting == id)?;
                if meeting.preparation.as_ref() != Some(&review.brief) {
                    return None;
                }
                let text = self.view.typed.meeting.excerpt.trim().to_owned();
                let action = Action::ShareMeetingPreparation {
                    id,
                    version,
                    share: true,
                    text: self.able.reviews.then_some(text),
                };
                self.change(client, id, changes::Then::Share(true), action);
            }
            MeetingAction::StopSharing => {
                let action = Action::ShareMeetingPreparation {
                    id,
                    version,
                    share: false,
                    text: None,
                };
                self.change(client, id, changes::Then::Share(false), action);
            }
            MeetingAction::Play(at) => {
                let clip = self.clip(id, at)?;
                let from = 0;
                self.audio_action(client, id, Action::PlayMeetingClip { id, clip, from });
            }
            MeetingAction::Skip(at, on) => {
                const STEP: u32 = 5 * 60;
                let clip = self.clip(id, at)?;
                let audio = self.audio_of(id)?;
                let end = audio.clips.iter().find(|one| one.id == clip)?.seconds;
                let now = audio.playing_at?;
                let from = match on {
                    true => (now + STEP).min(end.saturating_sub(1)),
                    false => now.saturating_sub(STEP),
                };
                self.audio_action(client, id, Action::PlayMeetingClip { id, clip, from });
            }
            MeetingAction::Page(at, page) => {
                let part = match at {
                    Some(at) => reading::Part::Clip(self.clip(id, at)?),
                    None => reading::Part::After(0),
                };
                let audio = self.audio_of(id)?.clone();
                self.error = None;
                let asks = reading::Asks::Page;
                self.reading.turn(client, id, &audio, part, page, asks);
            }
            MeetingAction::StopPlaying => {
                self.audio_action(client, id, Action::StopMeetingPlayback { id });
            }
            MeetingAction::Transcribe(at) => {
                let clip = self.clip(id, at)?;
                self.audio_action(client, id, Action::TranscribeMeetingClip { id, clip });
            }
            MeetingAction::TranscribeLocally(at) => {
                let clip = self.clip(id, at)?;
                self.audio_action(
                    client,
                    id,
                    Action::TranscribeMeetingClipLocally { id, clip },
                );
            }
            MeetingAction::Remove(at) => {
                self.removes = Some((id, self.clip(id, at)?));
                self.removal_appears = true;
            }
            MeetingAction::KeepIt => self.removes = None,
            MeetingAction::RemoveIt => self.remove_recording(client, id),
            MeetingAction::Writing(action) => {
                let audio = self.audio_of(id)?;
                let request = writing::request(action, id, audio, 0)?;
                self.audio_action(client, id, request);
            }
            MeetingAction::Source => {
                return meeting.request.clone().map(ServiceDestination::Source);
            }
            MeetingAction::Live | MeetingAction::Request | MeetingAction::Talk => {}
        }
        None
    }

    /// Removes the recording that the page asked about.
    fn remove_recording(&mut self, client: &mut Client, id: u64) {
        let Some((meeting, clip)) = self.removes.take_if(|(of, _)| *of == id) else {
            return;
        };
        let command = PlannerCommand::RemoveRecording { meeting, clip };
        let action = Action::Planner { command };
        self.change(client, id, changes::Then::Removal(clip), action);
    }

    fn clip(&self, id: u64, at: usize) -> Option<u64> {
        let (of, audio) = self.audio.as_ref()?;
        let clip = audio.clips.get(at).filter(|_| *of == id)?;
        Some(clip.id)
    }

    /// Sends the question that someone typed about the open meeting.
    fn ask(&mut self, ctx: &egui::Context, client: &mut Client, id: u64) {
        let text = self.view.typed.meeting.question.trim().to_owned();
        let answers = self.waiting.iter().any(|one| one.meeting == id);
        let Some(meeting) = self.meeting(id).filter(|_| !text.is_empty() && !answers) else {
            return;
        };
        let audio = self.audio.as_ref().filter(|(of, _)| *of == id);
        let along = self.along(meeting, audio.map(|(_, audio)| audio));
        let along: Vec<_> = along
            .into_iter()
            .filter_map(|(one, _, on)| on.then_some(one))
            .collect();
        self.view.typed.meeting.question.clear();
        self.ask_geni(client, id, Asked::Question(text.clone()), text, &along);
        let field = CalendarField::Question.id();
        ctx.memory_mut(|memory| memory.request_focus(field));
    }

    /// Opens the task of a follow-up, makes one, or gives it to one.
    fn follow_up(
        &mut self,
        client: &mut Client,
        id: u64,
        at: usize,
        link: bool,
    ) -> Option<ServiceDestination> {
        let meeting = self.meeting(id)?;
        let saved = meeting.recap.as_ref()?;
        match recap::target(meeting, saved, &self.suggestions, &self.tasks, at)? {
            recap::Target::Open(task) => return Some(ServiceDestination::Task(task)),
            recap::Target::Add { suggestion, there } => match there.filter(|_| link) {
                Some(task) => {
                    self.link_follow_up(client, id, suggestion, task);
                }
                None => {
                    self.add_follow_up(client, id, suggestion);
                }
            },
        }
        None
    }

    fn set_audio(&mut self, id: u64, audio: MeetingAudio) {
        self.live.heard(id, Some(&audio), Instant::now());
        if self
            .recording
            .as_ref()
            .is_some_and(|(active, _)| *active == id)
        {
            self.recording = audio.capturing.then(|| (id, audio.clone()));
        }
        if self.selected == Some(id) {
            self.audio = Some((id, audio));
        }
    }

    fn audio_action(&mut self, client: &mut Client, id: u64, action: Action) {
        let start = matches!(action, Action::StartMeetingCapture { .. });
        self.error = match client.call(action) {
            Ok(Reply::MeetingAudio(audio)) => {
                if start && audio.capturing {
                    self.recording = Some((id, audio.clone()));
                    self.recording_unknown = false;
                }
                // An answer that is on its way can be from before this.
                self.sound_read.1.known();
                self.set_audio(id, audio);
                None
            }
            Ok(Reply::Error(error)) => Some(error),
            _ => Some("Could not update meeting audio.".into()),
        };
        self.refreshed = None;
    }

    /// Asks what the microphone does. A meeting can end on another page or
    /// with its host.
    fn listen(&mut self, ctx: &egui::Context, client: &mut Client) {
        let recording = self.recording.as_ref().map(|(id, _)| *id);
        let Some(id) = recording.or(self.live.meeting()) else {
            return;
        };
        ctx.request_repaint_after(POLL);
        if self.sound_read.0 != Some(id) {
            self.sound_read = (Some(id), refresh::Watch::default());
        }
        let ask = || Action::MeetingAudio { id };
        let Some(reply) = self.sound_read.1.look(client, POLL, ask) else {
            return;
        };
        let status = match reply {
            Ok(Reply::MeetingAudio(status)) => Some(status),
            _ => None,
        };
        self.recording_unknown = status.is_none();
        match status {
            Some(status) => self.set_audio(id, status),
            None => self.live.heard(id, None, Instant::now()),
        }
    }

    /// Looks after what goes on without the page: the microphone, notes that
    /// are not saved yet, and answers. This runs on every frame.
    pub fn collect(&mut self, ctx: &egui::Context, client: &mut Client) {
        self.started(client);
        self.settle(client);
        self.listen(ctx, client);
        if let Some(wait) = self.notes.settle(false) {
            ctx.request_repaint_after(wait);
        }
        self.collect_plan(ctx, client);
        self.turn_to_notes(client);
        self.settle_recap(ctx, client);
        if self.waiting.is_empty() {
            return;
        }
        ctx.request_repaint_after(POLL);
        self.collect_answers(client);
    }

    fn collect_answers(&mut self, client: &mut Client) {
        let mut at = 0;
        while at < self.waiting.len() {
            let reply = self.waiting[at].reply(client);
            let over = reply.is_some_and(|reply| self.heard(at, reply));
            if over {
                // Geni writes its answer into the meeting.
                client.changed();
            } else {
                at += 1;
            }
        }
    }

    /// Takes what the host says about a question. True when that was the end
    /// of it.
    fn heard(&mut self, at: usize, reply: std::io::Result<Reply>) -> bool {
        let waiting = &mut self.waiting[at];
        let answer = match reply {
            Ok(Reply::GeniTicket(ticket) | Reply::Planner(PlannerResult::Asked { ticket }))
                if waiting.ticket.is_none() =>
            {
                waiting.ticket = Some(ticket);
                return false;
            }
            Ok(Reply::GeniPending) if waiting.ticket.is_some() => return false,
            Ok(Reply::GeniAnswer(answer) | Reply::GeniSaved { answer, .. }) => Ok(answer.text),
            Ok(Reply::Error(error)) => Err(error),
            Ok(_) if waiting.ticket.is_none() => Err(match waiting.asked {
                Asked::Brief => "Could not prepare the meeting. Try again.".into(),
                _ => "Could not start the meeting question.".into(),
            }),
            _ => Err("Togle lost its connection before Geni answered.".into()),
        };
        let waiting = self.waiting.remove(at);
        self.refreshed = None;
        self.answered(waiting, answer);
        true
    }

    fn answered(&mut self, waiting: Waiting, answer: Result<String, String>) {
        let id = waiting.meeting;
        match (waiting.asked, answer) {
            (Asked::Question(question), Ok(reply)) => {
                self.live.answered(id, &question, &reply);
                self.error = None;
            }
            // Nobody took it, so it goes back to where someone typed it.
            (Asked::Question(question), Err(problem))
                if waiting.ticket.is_none()
                    && self.selected == Some(id)
                    && !self.live.runs(id)
                    && self.view.typed.meeting.question.is_empty() =>
            {
                self.view.typed.meeting.question = question;
                self.error = Some(problem);
            }
            (Asked::Question(question), Err(problem)) => {
                // The meeting that runs keeps its questions with the answers.
                self.live.answered(id, &question, &problem);
                let place = self
                    .meeting(id)
                    .map_or_else(String::new, |meeting| format!(" about {}", meeting.title));
                self.error = Some(format!(
                    "{problem} You asked{place}: “{}” Ask again when you are ready.",
                    question.trim()
                ));
            }
            (Asked::Brief, Ok(_)) => self.prepared(id),
            (Asked::Brief, Err(problem)) => self.error = Some(problem),
            (Asked::Recap, answer) => {
                self.live
                    .recapped(id, answer.as_deref().map_err(String::clone));
            }
        }
    }

    /// There is a new brief of this meeting.
    fn prepared(&mut self, id: u64) {
        let meeting = self.meeting(id);
        let sources = meeting.is_some_and(|meeting| !meeting.sources.is_empty());
        self.note(
            id,
            if sources {
                "Brief prepared from the selected sources"
            } else {
                "Brief prepared from the invitation"
            },
        );
        self.tell("Meeting brief updated");
    }

    /// The dialogs of this page and of the live meeting, over any page.
    pub(crate) fn show_dialogs(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
        calendar: &mut ServicePanel,
        around: &Around<'_>,
    ) -> Option<ServiceDestination> {
        if self.view.choosing.is_some() {
            let (clock, all) = self.entries(calendar);
            let rows = agenda::visible(all);
            if let Some((key, start)) = self.view.pick_owner(ctx, &rows) {
                self.open(client, &key, start.map(|start| clock.day(start)), &clock);
            }
        }
        let arrived = std::mem::take(&mut self.arrived).then_some(ServiceDestination::Calendar);
        // The page shows something else by now. What needs no page goes on.
        for (id, action) in self.passed() {
            match action {
                MeetingAction::Prepare => self.prepare(client, around, id),
                MeetingAction::Work => self.work_with_chosen(client, around, id),
                _ => {}
            }
        }
        if !self.wishes.is_empty() {
            ctx.request_repaint();
        }
        // The invitation can open from the Inbox, where nothing else reads
        // the calendars.
        if matches!(self.dialog, Some(Dialog::Invite(_))) {
            self.refresh(ctx, client);
            calendar.refresh_calendar(ctx, client);
        }
        if self.dialog.is_none() {
            return arrived;
        }
        let mut next = arrived;
        let closed = lend::open(
            self,
            |page| &mut page.dialog,
            |page, dialog| match dialog {
                Dialog::Sources(choice) => {
                    let (_, all) = page.entries(calendar);
                    page.show_sources(ctx, client, around, &all, choice)
                }
                Dialog::Recap(draft) => page.show_recap(ctx, client, draft),
                Dialog::Invite(plan) => {
                    let board = page.board(calendar, around);
                    page.show_plan(ctx, client, &board.known(), plan)
                }
                Dialog::Consent(one) => {
                    let (stays, to) = page.show_consent(ctx, client, around.answers, one);
                    next = to;
                    stays
                }
                Dialog::Connect(one) => {
                    let (stays, to) = page.show_connect(ctx, one);
                    next = to;
                    stays
                }
                Dialog::Record(id) => {
                    let (shown, to) = page.show_record(ctx, *id);
                    next = to;
                    dialog.turns_into(shown)
                }
                Dialog::Records => {
                    let shown = page.show_records(ctx, calendar);
                    dialog.turns_into(shown)
                }
            },
        );
        if closed.is_some() {
            self.dialog = None;
            ctx.request_repaint();
        }
        // A quick host answers in the frame of the press.
        self.collect_plan(ctx, client);
        self.settle(client);
        next
    }

    /// What went wrong, or what just worked, at the bottom of the window.
    fn show_words(&mut self, ctx: &egui::Context, calendar: &mut ServicePanel) {
        // A dialog says itself what went wrong.
        if self.dialog.is_some() {
            return;
        }
        let narrow = view::narrow(ctx);
        let trouble = self.error.as_deref().or(calendar.shared_problem());
        if let Some(words) = trouble {
            if !view::toast(ctx, narrow, words, None, ()).actions.is_empty() {
                if self.error.take().is_none() {
                    calendar.forget_shared_problem();
                }
                ctx.request_repaint();
            }
            return;
        }
        let Some(told) = &self.told else { return };
        let left = TOLD.saturating_sub(told.since.elapsed());
        ctx.request_repaint_after(left);
        let seen = view::toast(ctx, narrow, &told.words, None, ());
        if left.is_zero() || !seen.actions.is_empty() {
            self.told = None;
            ctx.request_repaint();
        }
    }
}

/// The calendars whose times a search for a free time knows.
fn looked_at(listed: &[ListedCalendar]) -> Vec<String> {
    let rows = listed.iter().filter(|row| {
        !row.hidden && row.trouble.is_none() && row.source != crate::services::Source::Local
    });
    rows.map(|row| row.account.clone()).collect()
}

/// "today", or "on Wed, Sep 16".
fn on_day(day: NaiveDate, clock: &Clock) -> String {
    if day == clock.today() {
        "today".into()
    } else {
        format!("on {}", words::short_date(day))
    }
}

/// The owners of the row that a meeting is in.
fn owners_of<'a>(rows: &'a [Entry], entry: &'a Entry) -> &'a [Owner] {
    let mut rows = rows.iter();
    let row = rows.find(|row| row.owners.iter().any(|owner| owner.key == entry.key));
    &row.unwrap_or(entry).owners
}

/// The account whose key writes captions: the one that Geni answers with, or
/// else the first one of OpenAI. `works` leaves out the ones that can't now, or
/// keeps only those.
fn caption_row(rows: &[geni_connections::Row], works: bool) -> Option<&geni_connections::Row> {
    let mut rows = rows.iter().filter(|row| {
        let key = matches!(row.source, Connection::Connection(_));
        key && row.service == Some(Account::OpenAi) && row.state.usable() == works
    });
    let used = rows.clone().find(|row| row.default);
    used.or_else(|| rows.next())
}

fn captions(rows: &[geni_connections::Row], works: bool) -> Option<String> {
    let row = caption_row(rows, works)?;
    let service = Account::OpenAi.label();
    Some(if row.name.eq_ignore_ascii_case(service) {
        service.to_owned()
    } else {
        format!("{service} · {}", row.name)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use togle_session::{GeniResponse, MeetingRecap, geni_connections::State};

    fn meeting(id: u64, title: &str) -> Meeting {
        Meeting::new(id, title.into(), None)
    }

    fn waits(asked: Asked) -> Waiting {
        Waiting {
            meeting: 7,
            asked,
            ticket: Some(31),
            line: refresh::Line::default(),
            errand: None,
            heard: Instant::now(),
            connection: 2,
        }
    }

    fn asked() -> Preparation {
        Preparation {
            meetings: vec![meeting(7, "Release planning")],
            waiting: vec![waits(Asked::Question("What is open?".into()))],
            ..Default::default()
        }
    }

    #[test]
    fn an_agent_starts_once_and_holds_no_frame() {
        use crate::made_up_host::Held;
        let host = Held::start(|_| Some(Reply::Error("The agent is not installed.".into())));
        let (mut client, _window) = host.client();
        let around = Around {
            workers: &[],
            folder: "project",
            geni: false,
            managing: false,
            talks: &[],
            answers: false,
        };
        let mut page = Preparation {
            meetings: vec![meeting(7, "Release planning"), meeting(8, "Retro")],
            selected: Some(7),
            ..Default::default()
        };
        page.work(&mut client, &around, 7, 1, "codex:work".into());
        page.work(&mut client, &around, 7, 1, "codex:work".into());
        for _ in 0..20 {
            page.started(&client);
            assert_eq!(page.preparing(7), Some("The agent is starting…"));
            assert_eq!(page.preparing(8), None);
            assert!(page.has_unfinished_input());
        }
        host.hold(false);
        Held::until(|| {
            page.started(&client);
            page.starts.is_none().then_some(())
        });
        assert_eq!(page.preparing(7), None);
        assert_eq!(page.error.as_deref(), Some("The agent is not installed."));
        assert_eq!(host.asked(), ["PrepareMeeting"]);
    }

    fn answer(text: &str) -> Reply {
        Reply::GeniAnswer(GeniResponse {
            text: text.into(),
            screen: None,
            work: None,
        })
    }

    #[test]
    fn an_answer_is_collected_without_the_page_and_frees_the_window() {
        let mut page = asked();
        // No meeting is open: the person works on another page.
        assert!(page.selected.is_none() && page.has_unfinished_input());
        assert!(!page.heard(0, Ok(Reply::GeniPending)));
        assert!(page.has_unfinished_input() && page.error.is_none());
        assert!(page.heard(0, Ok(answer("The release date."))));
        assert!(!page.has_unfinished_input() && page.error.is_none());
    }

    #[test]
    fn a_lost_answer_frees_the_window_and_keeps_the_question_readable() {
        use crate::made_up_host::Held;
        // This ticket belongs to an earlier connection.
        let host = Held::start(|_| Some(answer("An answer to someone else.")));
        host.hold(false);
        let (mut client, _window) = host.client();
        let mut restarted = asked();
        restarted.waiting[0].connection = client.generation() + 1;
        restarted.collect_answers(&mut client);
        assert!(host.asked().is_empty());
        let mut closed = asked();
        assert!(closed.heard(0, Err(std::io::ErrorKind::BrokenPipe.into())));
        for page in [restarted, closed] {
            assert!(!page.has_unfinished_input());
            let error = page.error.unwrap();
            assert!(
                error.contains("lost its connection before Geni answered")
                    && error.contains("Release planning")
                    && error.contains("“What is open?”"),
                "{error}"
            );
        }
        let mut refused = asked();
        assert!(refused.heard(0, Ok(Reply::Error("Connect an AI model.".into()))));
        assert!(!refused.has_unfinished_input());
        assert!(refused.error.unwrap().starts_with("Connect an AI model. "));
    }

    #[test]
    fn each_answer_reaches_what_asked_for_it() {
        let mut page = asked();
        page.waiting.push(Waiting {
            ticket: Some(32),
            meeting: 8,
            ..waits(Asked::Brief)
        });
        assert!(!page.heard(0, Ok(Reply::GeniPending)));
        assert!(page.heard(1, Ok(answer("Agree on the date."))));
        assert_eq!(page.waiting.len(), 1);
        assert_eq!(page.waiting[0].ticket, Some(31));
        let told = page.told.as_ref().map(|told| told.words.as_str());
        assert_eq!(told, Some("Meeting brief updated"));
        // A brief that failed asks no question again.
        page.waiting = vec![waits(Asked::Brief)];
        assert!(page.heard(0, Ok(Reply::Error("The meeting changed.".into()))));
        assert_eq!(page.error.as_deref(), Some("The meeting changed."));
    }

    #[test]
    fn a_question_goes_out_once_and_a_refusal_gives_the_words_back() {
        use crate::made_up_host::Held;
        let host = Held::start(|_| Some(Reply::Error("Connect an AI model.".into())));
        let (mut client, _window) = host.client();
        let ctx = egui::Context::default();
        let mut page = Preparation {
            meetings: vec![meeting(7, "Release planning")],
            selected: Some(7),
            ..Default::default()
        };
        page.view.typed.meeting.question = "What is open?".into();
        page.ask(&ctx, &mut client, 7);
        assert!(page.view.typed.meeting.question.is_empty());
        // Another press finds nothing to send, and the first one still counts.
        page.ask(&ctx, &mut client, 7);
        for _ in 0..20 {
            page.collect_answers(&mut client);
            assert!(page.has_unfinished_input() && page.error.is_none());
        }
        host.hold(false);
        Held::until(|| {
            page.collect_answers(&mut client);
            page.waiting.is_empty().then_some(())
        });
        assert_eq!(page.view.typed.meeting.question, "What is open?");
        assert_eq!(page.error.as_deref(), Some("Connect an AI model."));
        assert_eq!(host.asked(), ["AskMeetingGeni"]);
    }

    #[test]
    fn an_answer_comes_over_the_line_that_asked() {
        use crate::made_up_host::Held;
        let host = Held::start(|action| {
            Some(match action {
                Action::GeniAnswer { ticket: 31 } => answer("The release date."),
                Action::AskMeetingGeni { .. } => Reply::GeniTicket(31),
                _ => Reply::GeniPending,
            })
        });
        host.hold(false);
        let (mut client, _window) = host.client();
        let mut page = Preparation {
            meetings: vec![meeting(7, "Release planning")],
            ..Default::default()
        };
        let asked = Asked::Question("What is open?".into());
        page.ask_geni(&mut client, 7, asked, "What is open?".into(), &[]);
        Held::until(|| {
            page.collect_answers(&mut client);
            page.waiting.is_empty().then_some(())
        });
        assert_eq!(page.error, None);
        assert_eq!(host.asked(), ["AskMeetingGeni", "GeniAnswer"]);
    }

    #[test]
    fn the_open_meeting_keeps_its_brief_when_only_its_row_was_read() {
        let rows = || vec![meeting(7, "Planning"), meeting(8, "Planning")];
        let mut page = Preparation::default();
        page.take(rows());
        page.select(7);
        for meeting in &mut page.meetings {
            meeting.preparation = Some("Decide the release date.".into());
        }
        page.take(rows());
        let brief = |page: &Preparation, id: u64| page.meeting(id).unwrap().preparation.clone();
        assert_eq!(brief(&page, 7).as_deref(), Some("Decide the release date."));
        assert_eq!(brief(&page, 8), None);
        // The meeting is gone, and so is its brief.
        page.take(vec![rows().remove(1)]);
        page.take(rows());
        assert_eq!(brief(&page, 7), None);
    }

    #[test]
    fn a_suggested_meeting_only_prefills_a_fresh_draft() {
        let mut page = Preparation::default();
        page.draft_meeting("Discuss the proposal".into());
        assert_eq!(page.new_title.as_deref(), Some("Discuss the proposal"));
        assert!(page.meetings.is_empty());
        page.draft_meeting("Another meeting".into());
        assert_eq!(page.new_title.as_deref(), Some("Discuss the proposal"));
        assert!(page.error.is_some());
    }

    #[test]
    fn typed_words_and_open_forms_hold_the_window_but_an_empty_question_does_not() {
        let mut page = Preparation {
            asking: true,
            ..Default::default()
        };
        assert!(!page.has_unfinished_input());
        page.view.typed.meeting.question = "What did we".into();
        assert!(page.has_unfinished_input());
        page.view.typed.meeting.question = "  ".into();
        assert!(!page.has_unfinished_input());
        page.new_title = Some(String::new());
        assert!(page.has_unfinished_input());
        page.show_agenda();
        assert!(!page.has_unfinished_input());
        let draft = recap::Draft::new(&meeting(7, "Planning"));
        page.dialog = Some(Dialog::Recap(draft));
        assert!(page.has_unfinished_input());
        // Nobody loses anything that is only there to read.
        page.dialog = Some(Dialog::Record(7));
        assert!(!page.has_unfinished_input());
        page.review = Some(Review {
            meeting: 7,
            brief: "Agree on the date.".into(),
        });
        assert!(page.has_unfinished_input());
    }

    #[test]
    fn typed_words_stay_with_their_meeting_and_another_one_starts_empty() {
        let mut page = Preparation::default();
        page.select(7);
        page.asking = true;
        page.view.typed.meeting.question = "Who signs off?".into();
        page.leave(|page| page.view.close());
        assert!(page.view.open && page.error.as_deref() == Some(UNFINISHED));
        // The same meeting again keeps them.
        page.select(7);
        assert_eq!(page.view.typed.meeting.question, "Who signs off?");
        page.select(8);
        assert!(page.view.typed.meeting.question.is_empty() && !page.asking);
    }

    #[test]
    fn captions_use_the_openai_account_that_the_host_takes() {
        let row = |id: &str, name: &str, service, state, default| geni_connections::Row {
            source: Connection::Connection(id.into()),
            name: name.into(),
            service: Some(service),
            local: false,
            address: None,
            model: None,
            state,
            default,
            spaces: Vec::new(),
        };
        let ok = State::Connected;
        let mut rows = vec![
            row("a", "Claude", Account::Claude, ok, true),
            row("b", "Old", Account::OpenAi, State::KeyRefused, false),
            row("c", "Work", Account::OpenAi, ok, false),
            row("d", "Private", Account::OpenAi, ok, false),
        ];
        assert_eq!(captions(&rows, true).as_deref(), Some("OpenAI · Work"));
        assert_eq!(captions(&rows, false).as_deref(), Some("OpenAI · Old"));
        rows[0].default = false;
        rows[3].default = true;
        assert_eq!(captions(&rows, true).as_deref(), Some("OpenAI · Private"));
        rows[3].name = "OpenAI".into();
        assert_eq!(captions(&rows, true).as_deref(), Some("OpenAI"));
        // A ChatGPT plan has no key for captions.
        rows.truncate(2);
        rows.push(geni_connections::Row {
            source: Connection::Profile("default".into()),
            service: None,
            ..row("", "ChatGPT", Account::OpenAi, ok, false)
        });
        assert_eq!(captions(&rows, true), None);
    }

    #[test]
    fn a_meeting_that_is_over_keeps_its_private_record() {
        let mut over = meeting(7, "Release planning");
        over.starts_at = Some(1_797_872_400);
        over.recap = Some(MeetingRecap {
            text: "The date holds.".into(),
            ..MeetingRecap::default()
        });
        let said = |user, text: &str| togle_session::GeniChatMessage {
            user,
            text: text.into(),
        };
        over.geni_history = vec![
            said(true, "Who signs off?"),
            said(false, "Leo does."),
            said(true, live::RECAP),
            said(false, "The date holds."),
        ];
        // The request for the recap is no question of the person.
        assert_eq!(
            record::questions(&over),
            [("Who signs off?".to_owned(), "Leo does.".to_owned())]
        );
        let page = Preparation {
            meetings: vec![meeting(3, "Ideas"), over],
            ..Default::default()
        };
        let all: Vec<_> = page.followed().into_iter().map(|one| one.meeting).collect();
        assert_eq!(all, [7]);
    }
}
