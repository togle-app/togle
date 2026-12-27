//! Live support: a meeting that this window listens to, what someone asks
//! meanwhile, and the recap after it. Nobody but the person here sees the
//! questions and the notes.
use super::{
    Along, Around, Asked, Board, Dialog, POLL, Preparation,
    agenda::{Entry, Key, Mark},
    checked::{Checked, Finds},
    detail::{agenda, faces},
    reading::{Asks, Part, written},
    recap, words, writing,
};
use crate::services::{ServiceDestination, ServicePanel};
use eframe::egui;
use std::time::{Duration, Instant};
use togle_native_host::Client;
use togle_native_terminal::{
    pages::{
        calendar::{
            ConnectAction, ConnectLive, Consent as Page, ConsentAction, ConsentChoice, FollowStep,
            FollowUp, Said, StartLive, WritingAction, connect_live, consent,
        },
        geni::Room,
        live::{
            Live as Panel, LiveAction, LiveCall, LiveField, LiveNotice, LiveReady, LiveRecap,
            LiveRecording, LiveSummary, LiveSupport, LiveTab, LiveText, Question, Speech, live,
        },
        settings::voice::size,
    },
    theme::palette,
    view,
};
use togle_session::{
    Action, Meeting, MeetingAudio, MeetingCalendar, MeetingClip, Reply,
    geni_connections::CaptionReview, planner::agenda::Clock, transcripts::RecordingRoom,
};

/// What a meeting without an invitation is called.
const UNSCHEDULED: &str = "Unscheduled meeting";
const QUICK: [&str; 2] = ["Catch me up", "Next steps"];
/// The third one, when a result was shared.
const RESULT: &str = "Latest result";
/// How long the last captions may take to arrive after the end.
const LAST_WORDS: Duration = Duration::from_secs(40);
/// How many meetings the list has.
const MOST: usize = 40;
pub(super) const RECAP: &str = "Write a short recap of this meeting for everyone who took part. Say what was decided and what is still open. Then write the line “Follow-ups:” and below it one line for each open task, each with a dash in front. Leave that list out when nothing is open.";

#[derive(Default)]
pub(super) struct Live {
    call: Option<Call>,
    ended: Option<Ended>,
    /// What someone chose to start with. The outer None is the next meeting,
    /// the inner one a meeting without an invitation.
    chosen: Option<Option<Key>>,
    typed: LiveText,
    tab: LiveTab,
    /// Someone wants to see it, wherever they are.
    pub opens: bool,
}

/// A meeting that runs.
struct Call {
    meeting: u64,
    title: String,
    /// The microphone goes to the account that writes the captions.
    captions: bool,
    /// A restart after a lost recording must keep the reviewed account.
    review: Option<CaptionReview>,
    /// It started with private answers. What the Togle account says later
    /// doesn't end them. Without them these are only notes.
    answers: bool,
    /// What private answers can use besides what was said.
    result: Option<Checked>,
    /// Someone goes on with notes. Since when, and when the host was last
    /// asked: it first has to end the captions.
    turns: Option<(Instant, Option<Instant>)>,
    timer: Timer,
    /// The host has no recording of it now. Going on starts another one.
    lost: bool,
    /// The host does not answer.
    away: bool,
    /// What the host says about the microphone.
    notice: Option<String>,
    /// How much longer its recording can go on.
    room: Option<RecordingRoom>,
    questions: Vec<Question>,
    /// The last recording of this meeting from before the call.
    before: u64,
}

/// The last meeting, until someone goes on to the next one.
struct Ended {
    meeting: u64,
    title: String,
    seconds: u64,
    /// Since when Geni has to write the recap, before it could be asked.
    wants: Option<Instant>,
    looked: Option<Instant>,
    /// The last recording from before the call.
    before: u64,
    /// The recordings of it, as the host last told.
    audio: Option<MeetingAudio>,
    /// What was said shows.
    open: bool,
    draft: Option<Drafted>,
    /// Why there is no draft.
    problem: Option<String>,
}

/// What Geni suggests as the recap.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Drafted {
    pub text: String,
    pub follow_ups: Vec<String>,
}

/// Counts the time in which the meeting was heard. A computer's clock can go
/// back, this one can't.
#[derive(Clone, Copy, Debug, Default)]
struct Timer {
    before: Duration,
    since: Option<Instant>,
}

impl Timer {
    fn run(&mut self, runs: bool, now: Instant) {
        match (self.since, runs) {
            (None, true) => self.since = Some(now),
            (Some(since), false) => {
                self.before += now.saturating_duration_since(since);
                self.since = None;
            }
            _ => {}
        }
    }

    fn seconds(&self, now: Instant) -> u64 {
        let since = self.since.map(|since| now.saturating_duration_since(since));
        (self.before + since.unwrap_or_default()).as_secs()
    }
}

/// "00:24", and "1:02:03" for a long one.
pub(super) fn clock(seconds: u64) -> String {
    let (hours, minutes, rest) = (seconds / 3_600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{rest:02}")
    } else {
        format!("{minutes:02}:{rest:02}")
    }
}

/// Splits an answer into the recap and its follow-ups.
fn drafted(answer: &str) -> Drafted {
    let mut text = Vec::new();
    let mut follow_ups = Vec::new();
    let mut below = false;
    for line in answer.lines() {
        let plain = line.trim().trim_matches(['#', '*', ' ']);
        let name = plain.to_lowercase();
        let title = name.trim_end_matches([':', '*', ' ']);
        if matches!(
            title,
            "follow-ups" | "follow-up" | "follow ups" | "suggested follow-ups"
        ) {
            below = true;
            continue;
        }
        if !below {
            text.push(line.replace("**", ""));
            continue;
        }
        let task = line.trim().trim_start_matches(['-', '*', '•', ' ']);
        let task = task.replace("**", "");
        let task: String = task.trim().chars().take(300).collect();
        let none = matches!(task.to_lowercase().trim_end_matches('.'), "" | "none");
        if !none && follow_ups.len() < 20 && !follow_ups.contains(&task) {
            follow_ups.push(task);
        }
    }
    let text = text.join("\n").trim().chars().take(6_000).collect();
    Drafted { text, follow_ups }
}

impl Live {
    /// This window listens to a meeting, also while it is paused.
    pub fn active(&self) -> bool {
        self.call.is_some()
    }

    pub fn runs(&self, meeting: u64) -> bool {
        self.call
            .as_ref()
            .is_some_and(|call| call.meeting == meeting)
    }

    /// Something that nobody has sent or saved yet.
    pub fn unfinished(&self) -> bool {
        let draft = |ended: &Ended| ended.draft.is_some() || ended.wants.is_some();
        !self.typed.question.trim().is_empty() || self.ended.as_ref().is_some_and(draft)
    }

    /// The last meeting, as long as the panel shows its recap.
    pub fn ended(&self) -> Option<u64> {
        self.ended.as_ref().map(|ended| ended.meeting)
    }

    /// The recordings of the last meeting, as the host last told.
    pub fn last_audio(&self) -> Option<(u64, &MeetingAudio)> {
        let ended = self.ended.as_ref()?;
        Some((ended.meeting, ended.audio.as_ref()?))
    }

    /// Whether the recordings of the last meeting can still change.
    pub fn records(&self) -> bool {
        let Some(ended) = &self.ended else {
            return false;
        };
        ended.audio.as_ref().is_none_or(|audio| {
            let mut clips = audio.clips.iter().filter(|clip| clip.id > ended.before);
            let open = |clip: &MeetingClip| {
                // Captions that ended early leave a rest, and it waits for
                // someone to ask for it.
                clip.transcribing || clip.live_caption && written(clip).is_none()
            };
            audio.capturing
                || writing::changes(audio)
                || clips.clone().next().is_none()
                || clips.any(open)
        })
    }

    /// Whether this meeting only has notes.
    pub fn notes_only(&self) -> bool {
        let only = |call: &Call| !call.answers || !call.captions;
        self.call.as_ref().is_some_and(only)
    }

    /// Whether the meeting that runs has private answers.
    pub fn answers(&self) -> bool {
        self.call.as_ref().is_some_and(|call| call.answers)
    }

    /// `ask` is live support: private answers, and maybe a result for them.
    fn begin(
        &mut self,
        meeting: u64,
        title: String,
        captions: bool,
        review: Option<CaptionReview>,
        ask: Option<Option<Checked>>,
        before: u64,
    ) {
        self.ended = None;
        self.chosen = None;
        self.typed = LiveText::default();
        // Nobody writes along without captions, so the notes come first.
        self.tab = if captions {
            LiveTab::Transcript
        } else {
            LiveTab::Notes
        };
        self.opens = true;
        self.call = Some(Call {
            meeting,
            title,
            captions,
            review,
            answers: ask.is_some(),
            result: ask.flatten(),
            turns: None,
            timer: Timer::default(),
            lost: false,
            away: false,
            notice: None,
            room: None,
            questions: Vec::new(),
            before,
        });
    }

    /// Takes in what the host says about the microphone. None is a host that
    /// does not answer.
    pub fn heard(&mut self, meeting: u64, audio: Option<&MeetingAudio>, now: Instant) {
        let ended = self.ended.as_mut().filter(|ended| ended.meeting == meeting);
        if let (Some(ended), Some(audio)) = (ended, audio) {
            ended.audio = Some(audio.clone());
        }
        let Some(call) = self.call.as_mut().filter(|call| call.meeting == meeting) else {
            return;
        };
        call.away = audio.is_none();
        let Some(audio) = audio else {
            call.timer.run(false, now);
            return;
        };
        call.lost = !audio.capturing;
        call.notice.clone_from(&audio.notice);
        call.room = audio.room;
        call.timer.run(audio.capturing && !audio.paused, now);
    }

    /// An answer for a question of this meeting, or why there is none.
    pub fn answered(&mut self, meeting: u64, question: &str, reply: &str) {
        let call = self.call.as_mut().filter(|call| call.meeting == meeting);
        let mut questions = call.into_iter().flat_map(|call| &mut call.questions);
        let waits = |one: &&mut Question| one.reply.is_none() && one.text == question;
        if let Some(one) = questions.find(waits) {
            one.reply = Some(reply.trim().to_owned());
        }
    }

    /// What Geni wrote as the recap, or why there is none.
    pub fn recapped(&mut self, meeting: u64, answer: Result<&str, String>) {
        let ended = self.ended.as_mut().filter(|ended| ended.meeting == meeting);
        let Some(ended) = ended else { return };
        match answer.map(drafted) {
            Ok(draft) if !draft.text.is_empty() => {
                ended.draft = Some(draft);
                ended.problem = None;
            }
            Ok(_) => ended.problem = Some("Geni wrote no recap.".into()),
            Err(problem) => ended.problem = Some(problem),
        }
    }

    /// Why something about the last meeting did not work. A new press starts
    /// without it.
    pub fn trouble(&mut self, meeting: u64, problem: Option<String>) {
        if let Some(ended) = self.ended.as_mut().filter(|ended| ended.meeting == meeting) {
            ended.problem = problem;
        }
    }

    /// The meeting that this window listens to.
    pub fn meeting(&self) -> Option<u64> {
        self.call.as_ref().map(|call| call.meeting)
    }

    /// The recap was saved, here or in its dialog.
    pub fn saved(&mut self, meeting: u64) {
        if let Some(ended) = self.ended.as_mut().filter(|ended| ended.meeting == meeting) {
            ended.draft = None;
            ended.wants = None;
            ended.problem = None;
        }
    }
}

/// The question before a meeting is heard.
pub(super) struct Consent {
    key: Option<Key>,
    title: String,
    /// The saved meeting as this dialog first showed it.
    seen: Option<Invitation>,
    /// Live support, and not only notes.
    live: bool,
    /// Live support has them. Someone can choose them for notes.
    captions: bool,
    review: Option<CaptionReview>,
    /// What private answers could use, and whether someone chose that.
    result: Option<(Checked, bool)>,
    /// Togle still looks for that.
    finds: Option<Finds>,
    problem: Option<String>,
}

impl Consent {
    /// Live support always needs the reviewed account. Notes start locally
    /// unless someone explicitly enables captions for this account.
    fn refresh_captions(
        &mut self,
        available: bool,
        current: Option<&CaptionReview>,
    ) -> Option<&'static str> {
        let same = available && self.review.as_ref() == current;
        if self.live {
            self.captions = same;
            if !available {
                return Some("Live answers are unavailable. You can still start notes.");
            }
            if !same {
                return Some(
                    "The meeting AI account changed. Reopen live support to review it, or start notes.",
                );
            }
        } else if self.captions && !same {
            self.captions = false;
            self.review = None;
            self.problem = Some("The caption account changed. Live captions are off.".into());
        }
        None
    }

    fn notes_only(&mut self) {
        self.live = false;
        self.captions = false;
        self.review = None;
        self.result = None;
        self.finds = None;
        self.problem = None;
    }
}

/// What an invitation says: its title, its time and the calendar it is from.
type Invitation = (String, Option<i64>, Option<MeetingCalendar>);

/// A change of this sends someone back to review the meeting before they
/// start. A new brief or note does not.
fn invitation(meeting: &Meeting) -> Invitation {
    let calendar = meeting.calendar.clone();
    (meeting.title.clone(), meeting.starts_at, calendar)
}

/// A meeting that someone wants to start. One without an invitation has no
/// key.
pub(super) type Start = (Option<Key>, String);

/// Someone wants captions, and no account can write them.
pub(super) struct Connect {
    title: String,
}

impl Preparation {
    /// How a meeting can start. Notes always can.
    pub(super) fn starting(&self, around: &Around<'_>) -> StartLive {
        if !around.answers {
            StartLive::Offer
        } else if self.able.live.is_none() && self.able.down.is_some() {
            StartLive::Down
        } else {
            StartLive::Able
        }
    }

    /// Someone wants to start a meeting with private answers.
    pub(super) fn ask_answers(
        &mut self,
        client: &mut Client,
        answers: bool,
        (key, title): Start,
    ) -> Option<ServiceDestination> {
        if !answers {
            return Some(ServiceDestination::PrivateAnswers);
        }
        self.ask_start(client, key, title);
        None
    }

    /// Asks before notes start. They need no account.
    pub(super) fn ask_notes(&mut self, key: Option<Key>, title: String) {
        self.error = None;
        self.dialog = Some(Dialog::Consent(Box::new(Consent {
            key,
            title,
            seen: None,
            live: false,
            captions: false,
            review: None,
            result: None,
            finds: None,
            problem: None,
        })));
    }

    /// Asks before live support starts. Without an account for the captions
    /// someone connects one first.
    fn ask_start(&mut self, client: &mut Client, key: Option<Key>, title: String) {
        self.error = None;
        self.dialog = Some(if self.able.live.is_some() {
            let id = key.as_ref().and_then(Key::saved);
            let finds = id.and_then(|id| self.find_checked(client, id));
            Dialog::Consent(Box::new(Consent {
                key,
                title,
                seen: None,
                live: true,
                captions: true,
                review: self.able.caption_review.clone(),
                result: None,
                finds,
                problem: None,
            }))
        } else {
            Dialog::Connect(Connect { title })
        });
    }

    /// Returns whether the dialog stays, and where the window goes.
    pub(super) fn show_connect(
        &self,
        ctx: &egui::Context,
        one: &Connect,
    ) -> (bool, Option<ServiceDestination>) {
        let p = palette(&ctx.style().visuals);
        let page = ConnectLive {
            title: one.title.clone(),
            text: "Your account includes live answers. Connect a meeting AI account to use them. Your meeting prep stays in its own Geni conversation.".into(),
            note: "You can start notes without an account. Togle then records on this computer.".into(),
            connect: "Connect an OpenAI account".into(),
        };
        let id = egui::Id::new("meeting-connect");
        let seen = view::dialog(ctx, id, view::narrow(ctx), connect_live(p, &page));
        match seen.actions.first() {
            None => (true, None),
            Some(ConnectAction::Close) => (false, None),
            Some(ConnectAction::Connect) => (false, Some(ServiceDestination::AiConnection)),
        }
    }

    /// Returns whether the dialog stays, and where the window goes.
    pub(super) fn show_consent(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
        answers: bool,
        one: &mut Consent,
    ) -> (bool, Option<ServiceDestination>) {
        let p = palette(&ctx.style().visuals);
        let id = one.key.as_ref().and_then(Key::saved);
        if let Some(result) = self.found_checked(client, &mut one.finds, id) {
            one.result = Some((result, false));
        }
        let account = self.able.live.clone();
        let gone = one.refresh_captions(account.is_some(), self.able.caption_review.as_ref());
        let saved = match &one.key {
            Some(Key::Saved(id)) => self.meeting(*id),
            _ => None,
        };
        let changed = saved.is_some_and(|meeting| {
            let now = invitation(meeting);
            *one.seen.get_or_insert_with(|| now.clone()) != now
        });
        let blocked = if self.live.active() {
            Some("Finish the current meeting before starting another.".to_owned())
        } else if saved.is_some_and(|meeting| meeting.recap.is_some()) {
            Some("This meeting already has a recap.".to_owned())
        } else {
            changed.then(|| {
                "The invitation or calendar connection changed. Reopen the meeting to review it."
                    .to_owned()
            })
        };
        let ready = blocked.is_none();
        let [text, after, note] = about(one.live, one.captions, account.is_some(), self.able.geni);
        let captions = account.as_ref().filter(|_| !one.live);
        let captions = captions.map(|name| ConsentChoice {
            words: "Live captions".into(),
            detail: format!("Send the microphone audio to {name} and follow what people say."),
            text: String::new(),
            on: one.captions,
        });
        let result = one.result.as_ref().filter(|_| one.live);
        let result = result.map(|(result, on)| ConsentChoice {
            words: format!("Use “{}”", result.title),
            detail:
                "Include its latest result in private answers. It stays out of the shared recap."
                    .into(),
            text: result.says.clone(),
            on: *on,
        });
        let page = Page {
            notes: !one.live,
            title: one.title.clone(),
            account: account
                .as_ref()
                .filter(|_| one.live)
                .map(|name| format!("{name} · Live support only")),
            text: text.into(),
            after: after.into(),
            input: "Input · Default microphone of this computer".into(),
            choices: captions.or(result).into_iter().collect(),
            note: note.into(),
            start: if one.live && gone.is_none() {
                "Start live support"
            } else {
                "Start notes"
            }
            .into(),
            ready,
            problem: blocked
                .or_else(|| gone.map(str::to_owned))
                .or_else(|| one.problem.clone()),
        };
        let id = egui::Id::new("meeting-consent");
        let seen = view::dialog(ctx, id, view::narrow(ctx), consent(p, &page));
        for action in seen.actions {
            ctx.request_repaint();
            match action {
                ConsentAction::Close => return (false, None),
                ConsentAction::Choose(_) if !one.live => {
                    one.captions = !one.captions && account.is_some();
                    one.review = self.able.caption_review.clone().filter(|_| one.captions);
                    one.problem = None;
                }
                ConsentAction::Choose(_) => {
                    if let Some((_, on)) = &mut one.result {
                        *on = !*on;
                    }
                }
                // The same dialog then asks about the notes.
                ConsentAction::Start if gone.is_some() => one.notes_only(),
                // The Togle account said something else in the meantime.
                ConsentAction::Start if one.live && !answers => {
                    return (false, Some(ServiceDestination::PrivateAnswers));
                }
                ConsentAction::Start => match self.start(client, one) {
                    Ok(()) => {
                        if !one.captions {
                            let field = LiveField::Notes.id();
                            ctx.memory_mut(|memory| memory.request_focus(field));
                        }
                        return (false, None);
                    }
                    Err(problem) => one.problem = Some(problem),
                },
            }
        }
        (true, None)
    }

    fn start(&mut self, client: &mut Client, one: &mut Consent) -> Result<(), String> {
        let chosen = one.result.as_ref().filter(|(_, on)| *on);
        let result = chosen.map(|(result, _)| result.clone());
        let saved = one.key.as_ref().and_then(Key::saved);
        if let (Some(result), Some(id)) = (&result, saved)
            && !self.still_shared(client, id, result)
        {
            one.result = None;
            return Err(format!(
                "Access to “{}” changed. Review the meeting’s sources, or start without it.",
                result.title
            ));
        }
        let meeting = match &one.key {
            Some(key) => self.record(client, key),
            None => self.create(client, UNSCHEDULED.into()),
        };
        let failed = |page: &mut Self, words: &str| page.error.take().unwrap_or(words.into());
        let Some(id) = meeting else {
            return Err(failed(self, "Could not open this meeting. Try again."));
        };
        let live = one.captions;
        let review = one.review.clone().filter(|_| live);
        self.audio_action(
            client,
            id,
            Action::StartMeetingCapture {
                id,
                live,
                review: review.clone(),
            },
        );
        if !self.is_recording() {
            return Err(failed(self, "Could not start the microphone. Try again."));
        }
        let meeting = self.meeting(id);
        let title = meeting.map_or_else(|| one.title.clone(), |meeting| meeting.title.clone());
        let audio = self.recording.as_ref().map(|(_, audio)| audio);
        let clips = audio.into_iter().flat_map(|audio| &audio.clips);
        let before = clips.map(|clip| clip.id).max().unwrap_or_default();
        let ask = one.live.then_some(result);
        self.live.begin(id, title, live, review, ask, before);
        self.notes_of(id);
        Ok(())
    }

    /// The notes of a meeting go into the field for them.
    fn notes_of(&mut self, id: u64) {
        self.live.typed.notes = self.notes.of(id).to_owned();
    }

    /// Asks for the recap once the last captions are there.
    pub(super) fn settle_recap(&mut self, ctx: &egui::Context, client: &mut Client) {
        let Some(ended) = &mut self.live.ended else {
            return;
        };
        let (id, before, Some(since)) = (ended.meeting, ended.before, ended.wants) else {
            return;
        };
        ctx.request_repaint_after(POLL);
        let asks = self.waiting.iter().any(|one| one.meeting == id);
        if asks || ended.looked.is_some_and(|last| last.elapsed() < POLL) {
            return;
        }
        ended.looked = Some(Instant::now());
        let (along, works) = match client.call(Action::MeetingAudio { id }) {
            Ok(Reply::MeetingAudio(audio)) => {
                let busy = audio.clips.iter().any(|clip| clip.transcribing);
                let along = spoken(&audio, before).filter(|_| !busy);
                let works = writing::changes(&audio);
                self.set_audio(id, audio);
                (along, works)
            }
            _ => (None, false),
        };
        let Some(along) = along else {
            // This computer can need a while for the rest of the words.
            if !works
                && since.elapsed() > LAST_WORDS
                && let Some(ended) = &mut self.live.ended
            {
                ended.wants = None;
                ended.problem = Some("There are no captions of this meeting.".into());
            }
            return;
        };
        if let Some(ended) = &mut self.live.ended {
            ended.wants = None;
        }
        self.ask_geni(client, id, Asked::Recap, RECAP.into(), &[along]);
    }

    /// The panel below the header of Geni.
    pub(crate) fn show_live(
        &mut self,
        ui: &mut egui::Ui,
        client: &mut Client,
        calendar: &mut ServicePanel,
        around: &Around<'_>,
        room: Room,
    ) -> Option<ServiceDestination> {
        let ctx = ui.ctx().clone();
        self.refresh(&ctx, client);
        calendar.refresh_calendar(&ctx, client);
        let board = self.board(calendar, around);
        let p = palette(ui.visuals());
        if self.live.active() {
            // The seconds of the clock.
            ctx.request_repaint_after(Duration::from_millis(500));
        }
        let choices = choices(&board.rows, &board.clock);
        let page = if self.live.call.is_some() {
            Panel::Call(self.call_page(&board))
        } else if let Some(page) = self.finished_page() {
            Panel::Finished(page)
        } else {
            Panel::Ready(self.ready_page(&board, &choices, around))
        };
        let focused = ui.memory(egui::Memory::focused);
        let fields = [LiveField::Question, LiveField::Notes];
        let focused = fields.into_iter().find(|one| Some(one.id()) == focused);
        let rect = ui.max_rect();
        let typed = &mut self.live.typed;
        let seen = view::show(ui, rect, live(p, &page, typed, focused, room));
        if let Some(call) = &self.live.call {
            let id = call.meeting;
            self.notes.write(id, &self.live.typed.notes);
        }
        let mut names = vec![UNSCHEDULED.to_owned()];
        names.extend(choices.iter().map(|entry| entry.title.clone()));
        let chosen = self.chosen(&board, &choices);
        let place = match chosen {
            Chosen::None => Some(0),
            Chosen::Gone => None,
            Chosen::One(entry) => {
                let mut all = choices.iter();
                all.position(|one| one.key == entry.key).map(|at| at + 1)
            }
        };
        if let Some(at) = view::pick(seen.answer("live-meeting"), &names, place) {
            let key = at.checked_sub(1).and_then(|at| choices.get(at));
            self.live.chosen = Some(key.map(|entry| entry.key.clone()));
            ctx.request_repaint();
        }
        let enter = focused == Some(LiveField::Question)
            || ui.memory(|memory| memory.has_focus(LiveField::Question.id()));
        let enter = enter && ui.input(|input| input.key_pressed(egui::Key::Enter));
        let mut actions = seen.actions;
        if enter && !actions.contains(&LiveAction::Send) {
            actions.push(LiveAction::Send);
        }
        let mut next = None;
        for action in actions {
            ctx.request_repaint();
            next = self
                .live_action(&ctx, client, around.answers, &board, &choices, action)
                .or(next);
        }
        // A quick host answers in the frame of the press.
        self.settle(client);
        next
    }

    fn chosen<'a>(&self, board: &'a Board, choices: &[&'a Entry]) -> Chosen<'a> {
        let by = |key: &Key| board.rows.iter().find(|entry| entry.key == *key);
        match &self.live.chosen {
            Some(None) => Chosen::None,
            Some(Some(key)) => by(key).map_or(Chosen::Gone, Chosen::One),
            None => {
                let open = self.selected.filter(|_| self.view.open).map(Key::Saved);
                let open = open.and_then(|key| choices.iter().find(|entry| entry.key == key));
                let first = open.or(choices.first());
                first.map_or(Chosen::None, |entry| Chosen::One(entry))
            }
        }
    }

    fn ready_page(&self, board: &Board, choices: &[&Entry], around: &Around<'_>) -> LiveReady {
        let clock = &board.clock;
        let support = match (self.starting(around), &self.able.live, &self.able.down) {
            _ if !self.able.audio => {
                LiveSupport::Never("Togle can’t use a microphone on this computer.".into())
            }
            (StartLive::Offer, ..) => LiveSupport::Offer,
            (_, Some(name), _) => LiveSupport::Account(name.clone()),
            (_, None, Some(name)) => LiveSupport::Down(name.clone()),
            _ => LiveSupport::Connect("Connect an OpenAI account".into()),
        };
        let intro = if self.able.live.is_some() {
            "Follow the transcript, take private notes and review next steps."
        } else {
            "Record the meeting, take private notes and review next steps."
        };
        let mut page = LiveReady {
            meeting: UNSCHEDULED.into(),
            missing: false,
            when: None,
            people: None,
            text: String::new(),
            intro: intro.into(),
            support,
            history: board
                .rows
                .iter()
                .any(|entry| entry.mark == Some(Mark::Notes)),
            note:
                "Togle asks before it opens the microphone. The recording stays on this computer."
                    .into(),
        };
        match self.chosen(board, choices) {
            Chosen::None => {
                page.text = "Start without a calendar invitation. No event will be added.".into();
            }
            Chosen::Gone => {
                page.meeting = "Meeting unavailable".into();
                page.missing = true;
                page.text = "That meeting is unavailable. Choose another meeting or select an unscheduled meeting.".into();
            }
            Chosen::One(entry) => {
                page.meeting = entry.title.clone();
                page.when = entry.row.start.map(|start| {
                    let day = clock.day_name(clock.day(start));
                    format!("{day} · {}", words::range(clock, start, entry.row.minutes))
                });
                let people = faces(None, &entry.guests);
                page.people = Some((people, entry.account.clone()));
                let saved = entry.saved().and_then(|id| self.meeting(id));
                page.text = saved.and_then(agenda).unwrap_or_default();
            }
        }
        page
    }

    fn call_page(&self, board: &Board) -> LiveCall {
        let mut page = LiveCall {
            title: String::new(),
            state: "Live".into(),
            paused: false,
            clock: String::new(),
            pausing: None,
            faces: Vec::new(),
            source: String::new(),
            answers: false,
            notice: None,
            tab: self.live.tab,
            speech: Vec::new(),
            silence: (String::new(), String::new()),
            questions: Vec::new(),
            hint: None,
            quick: QUICK.map(str::to_owned).into(),
            asks: false,
            deaf: None,
        };
        let Some(call) = &self.live.call else {
            return page;
        };
        let id = call.meeting;
        let audio = self.audio_of(id);
        let paused = call.away || call.lost || audio.is_some_and(|audio| audio.paused);
        page.title = call.title.clone();
        page.paused = paused;
        if paused {
            page.state = "Paused".into();
        }
        page.clock = clock(call.timer.seconds(Instant::now()));
        let control = call.lost || audio.is_none_or(|audio| audio.can_control);
        // Captions go on only with the account that writes them.
        let same = call.review == self.able.caption_review;
        let mute = call.captions && (self.able.live.is_none() || call.lost && !same);
        let stuck = call.away || call.turns.is_some() || paused && mute;
        page.pausing = control.then_some(!stuck);
        let entry = board.all.iter().find(|entry| entry.saved() == Some(id));
        page.faces = faces(None, entry.map_or(&[], |entry| entry.guests.as_slice()));
        page.answers = call.answers;
        if page.tab == LiveTab::Ask && !page.answers {
            page.tab = LiveTab::Transcript;
        }
        page.source = match (self.able.live.as_ref().filter(|_| same), call.captions) {
            (Some(name), true) => format!("{name} · Default microphone"),
            (None, true) => "Live captions · Default microphone".into(),
            (_, false) => "Local notes · Default microphone".into(),
        };
        if let Some(room) = call.room {
            page.source = format!("{} · {} an hour", page.source, size(room.hour));
        }
        if call.result.is_some() {
            page.quick.push(RESULT.to_owned());
        }
        page.notice = notice(call, mute, &board.computer);
        page.speech = speech(audio, call);
        page.silence = if !call.captions {
            (
                "No live transcript".into(),
                "Togle records on this computer. It can write the transcript here after the meeting."
                    .into(),
            )
        } else if paused {
            ("Paused".into(), "Nobody is heard until you resume.".into())
        } else {
            (
                "Waiting for speech".into(),
                "What people say shows here a moment later.".into(),
            )
        };
        page.questions = call
            .questions
            .iter()
            .map(|one| Question {
                text: one.text.clone(),
                reply: one.reply.clone(),
            })
            .collect();
        let waits = self.waiting.iter().any(|one| one.meeting == id);
        page.asks = self.able.geni && !call.away && !waits;
        page.deaf = (!self.able.geni && !call.away)
            .then(|| "Connect Geni to an AI account to ask about this meeting.".into());
        page
    }

    fn finished_page(&self) -> Option<LiveRecap> {
        let ended = self.live.ended.as_ref()?;
        let id = ended.meeting;
        let meeting = self.meeting(id)?;
        let writes = ended.wants.is_some()
            || self
                .waiting
                .iter()
                .any(|one| one.meeting == id && matches!(one.asked, Asked::Recap));
        let mut follow_ups = Vec::new();
        let recap = if let Some(saved) = &meeting.recap {
            follow_ups = self.follow_ups(meeting, saved);
            LiveSummary::Saved(saved.text.clone())
        } else if self.saves_recap(id) {
            LiveSummary::Working("Saving the recap…".into())
        } else if writes {
            LiveSummary::Working("Geni writes the recap…".into())
        } else if let Some(draft) = &ended.draft {
            follow_ups = draft
                .follow_ups
                .iter()
                .map(|text| FollowUp {
                    text: text.clone(),
                    step: FollowStep::Nothing,
                })
                .collect();
            LiveSummary::Draft(draft.text.clone())
        } else {
            let why = ended.problem.clone();
            let why = why.unwrap_or_else(|| "Write down what you agreed on.".into());
            let audio = ended.audio.as_ref();
            let words = audio.is_some_and(|audio| longest(audio, ended.before).is_some());
            LiveSummary::Nothing(why, self.able.geni && words)
        };
        let said = ended.audio.as_ref().map(|audio| {
            let part = Part::After(ended.before);
            self.reading.text(id, audio, part)
        });
        let said = said.filter(|(text, _)| !text.is_empty());
        let notes = self.live.typed.notes.trim();
        // A page without a recap says it there.
        let there = !matches!(recap, LiveSummary::Nothing(..));
        Some(LiveRecap {
            problem: ended.problem.clone().filter(|_| there),
            state: format!("Meeting finished · {}", clock(ended.seconds)),
            title: ended.title.clone(),
            recap,
            follow_ups,
            notes: (!notes.is_empty()).then(|| notes.to_owned()),
            said: said.map(|(text, pages)| Said {
                open: ended.open,
                lines: lines(&text),
                pages,
            }),
            recording: self.recording_of(ended),
            private: true,
        })
    }

    /// The recording that nobody wrote down yet.
    fn recording_of(&self, ended: &Ended) -> LiveRecording {
        let Some(audio) = ended.audio.as_ref().filter(|_| ended.wants.is_none()) else {
            return LiveRecording::Nothing;
        };
        if let Some(one) = writing::writing(audio, ended.before, self.able.live.is_some()) {
            return LiveRecording::Here(one);
        }
        let mut clips = audio.clips.iter().filter(|clip| clip.id > ended.before);
        if clips.any(|clip| clip.transcribing) {
            return LiveRecording::Working;
        }
        if writing::silent(audio, ended.before) {
            return LiveRecording::Silent;
        }
        if unwritten(audio, ended.before).is_none() {
            return LiveRecording::Nothing;
        }
        if self.able.live.is_some() {
            let kept =
                "Choosing OpenAI sends this recording to OpenAI for transcription.".to_owned();
            let note = audio.notice.clone().unwrap_or(kept);
            LiveRecording::Ready(note, "Transcribe with OpenAI".into())
        } else if self.able.down.is_some() {
            LiveRecording::Unable(
                "The recording is on this computer. Your OpenAI account can’t transcribe it now."
                    .into(),
                "Review account".into(),
            )
        } else {
            let why = "The recording is on this computer. An OpenAI account can transcribe it.";
            LiveRecording::Unable(why.into(), "Connect an OpenAI account".into())
        }
    }

    fn live_action(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
        answers: bool,
        board: &Board,
        choices: &[&Entry],
        action: LiveAction,
    ) -> Option<ServiceDestination> {
        match action {
            LiveAction::Start | LiveAction::Offer | LiveAction::Notes => {
                let (key, title) = match self.chosen(board, choices) {
                    Chosen::None => (None, UNSCHEDULED.to_owned()),
                    Chosen::One(entry) => (Some(entry.key.clone()), entry.title.clone()),
                    Chosen::Gone => return None,
                };
                if action == LiveAction::Notes {
                    self.ask_notes(key, title);
                } else {
                    return self.ask_answers(client, answers, (key, title));
                }
            }
            LiveAction::Connect | LiveAction::Manage => {
                return Some(ServiceDestination::AiConnection);
            }
            LiveAction::Help => self.continue_with_notes(client),
            LiveAction::History => self.dialog = Some(Dialog::Records),
            LiveAction::Pause => self.pause(client),
            LiveAction::Finish => self.finish(client),
            LiveAction::Tab(tab) => {
                self.live.tab = tab;
                let field = match tab {
                    LiveTab::Transcript => return None,
                    LiveTab::Ask => LiveField::Question,
                    LiveTab::Notes => LiveField::Notes,
                };
                ctx.memory_mut(|memory| memory.request_focus(field.id()));
            }
            LiveAction::Quick(at) => {
                let result = self.live.call.as_ref()?.result.as_ref();
                let words = match QUICK.get(at) {
                    Some(words) => (*words).to_owned(),
                    None => format!("What does the latest result of “{}” say?", result?.title),
                };
                self.ask_live(client, words);
            }
            LiveAction::Send => {
                let words = self.live.typed.question.trim().to_owned();
                if !words.is_empty() && self.live.answers() {
                    self.live.typed.question.clear();
                    self.ask_live(client, words);
                }
                let field = LiveField::Question.id();
                ctx.memory_mut(|memory| memory.request_focus(field));
            }
            LiveAction::FollowUp(at) | LiveAction::LinkTask(at) => {
                let id = self.live.ended.as_ref()?.meeting;
                let link = matches!(action, LiveAction::LinkTask(_));
                return self.follow_up(client, id, at, link);
            }
            LiveAction::Said => {
                let ended = self.live.ended.as_mut()?;
                ended.open = !ended.open;
            }
            LiveAction::Page(page) => {
                let ended = self.live.ended.as_mut()?;
                ended.problem = None;
                let part = Part::After(ended.before);
                let (id, audio) = (ended.meeting, ended.audio.as_ref()?);
                let asks = Asks::Panel;
                self.reading.turn(client, id, audio, part, page, asks);
            }
            LiveAction::Transcribe | LiveAction::Writing(_) => {
                let ended = self.live.ended.as_ref()?;
                let id = ended.meeting;
                let write = match action {
                    LiveAction::Writing(action) => action,
                    _ => WritingAction::Online,
                };
                let request = writing::request(write, id, ended.audio.as_ref()?, ended.before)?;
                self.audio_action(client, id, request);
                if let Some(ended) = &mut self.live.ended {
                    ended.problem = self.error.take();
                }
            }
            LiveAction::Draft => {
                if let Some(ended) = &mut self.live.ended {
                    ended.problem = None;
                    ended.wants = Some(Instant::now());
                }
            }
            LiveAction::Write => {
                let ended = self.live.ended.as_ref()?;
                let meeting = self.meeting(ended.meeting)?;
                let draft = recap::Draft::new(meeting).with(ended.draft.as_ref());
                self.dialog = Some(Dialog::Recap(draft));
            }
            LiveAction::Save => {
                let ended = self.live.ended.as_ref()?;
                let drafted = ended.draft.as_ref()?;
                let meeting = self.meeting(ended.meeting)?;
                let draft = recap::Draft::new(meeting).with(Some(drafted));
                self.save_recap(client, &draft);
            }
            LiveAction::Private => {
                let id = self.live.ended()?;
                self.open_record(id);
            }
            LiveAction::New => {
                self.live.ended = None;
                self.live.chosen = None;
                self.live.typed = LiveText::default();
            }
        }
        None
    }

    fn pause(&mut self, client: &mut Client) {
        let Some(call) = &self.live.call else { return };
        let (id, lost, live) = (call.meeting, call.lost, call.captions);
        let action = if lost {
            // The host has ended the last recording, so this starts the next
            // one of the same meeting.
            Action::StartMeetingCapture {
                id,
                live,
                review: call.review.clone(),
            }
        } else {
            let paused = self
                .recording
                .as_ref()
                .is_some_and(|(_, audio)| !audio.paused);
            Action::PauseMeetingCapture { id, paused }
        };
        self.audio_action(client, id, action);
    }

    /// The captions can't go on, so the meeting goes on without them. The host
    /// ends their recording, and the next one stays here.
    fn continue_with_notes(&mut self, client: &mut Client) {
        let Some(call) = self.live.call.as_mut().filter(|call| call.captions) else {
            return;
        };
        call.captions = false;
        call.review = None;
        // Geni can answer with another account.
        call.answers &= self.able.geni;
        call.result.take_if(|_| !call.answers);
        call.turns = Some((Instant::now(), None));
        self.live.tab = LiveTab::Transcript;
        self.turn_to_notes(client);
    }

    /// Starts the recording for the notes once the captions are at their end.
    /// When that takes too long, someone can still resume.
    pub(super) fn turn_to_notes(&mut self, client: &mut Client) {
        let Some(call) = &mut self.live.call else {
            return;
        };
        let Some((since, last)) = call.turns else {
            return;
        };
        if last.is_some_and(|last| last.elapsed() < POLL) {
            return;
        }
        call.turns = Some((since, Some(Instant::now())));
        let id = call.meeting;
        if self.is_recording() {
            self.audio_action(client, id, Action::StopMeetingCapture { id });
        }
        let stopped = !self.is_recording();
        if stopped {
            self.audio_action(
                client,
                id,
                Action::StartMeetingCapture {
                    id,
                    live: false,
                    review: None,
                },
            );
        }
        let problem = self.error.take();
        let done = stopped && self.is_recording();
        let late = since.elapsed() > LAST_WORDS;
        if (done || late)
            && let Some(call) = &mut self.live.call
        {
            call.turns = None;
            self.error = problem.filter(|_| !done);
        }
    }

    fn finish(&mut self, client: &mut Client) {
        let Some(call) = &self.live.call else { return };
        let (id, lost) = (call.meeting, call.lost || call.away);
        if !lost {
            self.audio_action(client, id, Action::StopMeetingCapture { id });
            if self.is_recording() {
                return;
            }
        }
        let Some(mut call) = self.live.call.take() else {
            return;
        };
        let now = Instant::now();
        call.timer.run(false, now);
        let audio = self.audio_of(id).cloned();
        self.recording = None;
        self.live.ended = Some(Ended {
            meeting: id,
            title: call.title,
            seconds: call.timer.seconds(now),
            // Someone agreed to this when the meeting started.
            wants: (call.captions && self.able.geni).then_some(now),
            looked: None,
            before: call.before,
            audio,
            open: false,
            draft: None,
            problem: None,
        });
        self.refreshed = None;
    }

    /// A question that only the person here sees, with what was said so far.
    /// It stands among the questions at once.
    fn ask_live(&mut self, client: &mut Client, text: String) {
        let Some(call) = self.live.call.as_ref().filter(|call| call.answers) else {
            return;
        };
        let (id, before) = (call.meeting, call.before);
        let audio = self.audio_of(id);
        let said = |audio: &MeetingAudio| {
            let live = audio.live_transcript.as_ref();
            if live.is_some_and(|text| !text.is_empty()) {
                Some(Along::Live)
            } else {
                spoken(audio, before)
            }
        };
        let result = call.result.as_ref();
        let result = result.map(|result| Along::Result(result.session));
        let along: Vec<_> = audio.and_then(said).into_iter().chain(result).collect();
        if let Some(call) = &mut self.live.call {
            let text = text.clone();
            call.questions.push(Question { text, reply: None });
        }
        self.live.tab = LiveTab::Ask;
        self.ask_geni(client, id, Asked::Question(text.clone()), text, &along);
    }
}

impl Preparation {
    /// What is known about the microphone and the recordings of a meeting.
    pub(super) fn audio_of(&self, id: u64) -> Option<&MeetingAudio> {
        let all = [self.recording.as_ref(), self.audio.as_ref()];
        let mut all = all.into_iter().flatten();
        all.find(|(of, _)| *of == id).map(|(_, audio)| audio)
    }
}

enum Chosen<'a> {
    /// A meeting without an invitation.
    None,
    One(&'a Entry),
    /// It is not there any more.
    Gone,
}

/// The meetings that someone can start: the ones that are not over, by time.
fn choices<'a>(rows: &'a [Entry], clock: &Clock) -> Vec<&'a Entry> {
    let mut rows: Vec<_> = rows
        .iter()
        .filter(|entry| entry.current(clock.now) && !entry.whole(clock))
        .filter(|entry| entry.mark != Some(Mark::Notes))
        // A paired computer listens to its own meetings.
        .filter(|entry| !matches!(entry.key, Key::Shared(_)))
        .collect();
    rows.sort_by_key(|entry| entry.row.start.unwrap_or(i64::MAX));
    rows.truncate(MOST);
    rows
}

/// What someone agrees to: what happens meanwhile, what comes after it, and
/// what everyone in the meeting has to know.
fn about(live: bool, captions: bool, account: bool, geni: bool) -> [&'static str; 3] {
    [
        match (live, captions) {
            (true, _) => "Live questions, private notes and the recording stay on this computer.",
            (false, true) => "Follow the transcript and take private notes on this computer.",
            (false, false) => {
                "Take private notes while Togle records on this computer. Live AI stays off."
            }
        },
        match (live || captions, account) {
            (true, _) if geni => {
                "After you finish, Geni drafts a recap and suggested follow-ups for your review. Both stay on this computer."
            }
            (true, _) => "After you finish, you can write the recap. It stays on this computer.",
            (false, true) => {
                "After you finish, this computer can write the transcript, or you choose OpenAI for it. The recap stays on this computer."
            }
            (false, false) => {
                "After you finish, this computer can write the transcript. The recording, the transcript and the recap stay here."
            }
        },
        if live || captions {
            "Get everyone’s consent before you start. Live captions send microphone audio to OpenAI."
        } else {
            "Get everyone’s consent before you start recording."
        },
    ]
}

/// The first recording after `before` that has no words yet.
fn unwritten(audio: &MeetingAudio, before: u64) -> Option<u64> {
    let mut clips = audio.clips.iter().filter(|clip| clip.id > before);
    let clip = clips.find(|clip| clip.seconds > 0 && clip.transcript.is_none())?;
    Some(clip.id)
}

/// A line for each phrase.
pub(super) fn lines(text: &str) -> Vec<String> {
    let lines = text.lines().map(str::trim);
    let lines = lines.filter(|line| !line.is_empty());
    lines.map(str::to_owned).collect()
}

/// What was said after `before`. An older host takes only one recording.
fn spoken(audio: &MeetingAudio, before: u64) -> Option<Along> {
    let clip = longest(audio, before)?;
    let all = audio.local.is_some();
    Some(if all {
        Along::Said(before)
    } else {
        Along::Clip(clip)
    })
}

/// The recording with the most words, of the ones after `before`.
fn longest(audio: &MeetingAudio, before: u64) -> Option<u64> {
    let clips = audio.clips.iter().filter(|clip| clip.id > before);
    let clips = clips.filter_map(|clip| {
        let words = written(clip)?.len();
        (words > 0).then_some((clip.pages, words, clip.id))
    });
    clips.max().map(|(_, _, id)| id)
}

fn notice(call: &Call, mute: bool, computer: &str) -> Option<LiveNotice> {
    let warning = |text: String| {
        Some(LiveNotice {
            text,
            warning: true,
            help: None,
        })
    };
    if call.away {
        return warning(format!(
            "{computer} is offline. Reconnect to resume. You can still take notes or finish."
        ));
    }
    if call.turns.is_some() {
        return Some(LiveNotice {
            text: "Starting the recording for your notes…".into(),
            warning: false,
            help: None,
        });
    }
    if mute {
        return Some(LiveNotice {
            text: if call.answers {
                "Live answers are unavailable. Your notes are safe."
            } else {
                "Live captions are unavailable. Your notes are safe."
            }
            .into(),
            warning: true,
            help: Some("Continue with notes".into()),
        });
    }
    if let Some(text) = call.room.filter(|_| !call.lost).and_then(ends) {
        return warning(text);
    }
    match (&call.notice, call.lost) {
        (Some(words), true) => {
            let words = words.trim_end_matches('.');
            warning(format!("{words}. Resume to go on with a new recording."))
        }
        (None, true) => warning("The recording stopped. Resume to go on with a new one.".into()),
        (Some(words), false) => Some(LiveNotice {
            text: words.clone(),
            warning: false,
            help: None,
        }),
        (None, false) => None,
    }
}

/// A recording that ends soon says so while there is still time to do
/// something about it.
fn ends(room: RecordingRoom) -> Option<String> {
    const SOON: u64 = 15 * 60;
    if room.seconds > SOON {
        return None;
    }
    let left = match room.seconds.div_ceil(60) {
        0 | 1 => "in a minute".to_owned(),
        minutes => format!("in about {minutes} minutes"),
    };
    Some(if room.disk {
        format!(
            "The disk of this computer is almost full. The recording stops {left} and stays saved. Free some space to go on."
        )
    } else {
        format!(
            "This recording gets too long and stops {left}. It stays saved, and you can go on with a new one."
        )
    })
}

/// What was said, a line for each phrase. Captions don't say who spoke.
fn speech(audio: Option<&MeetingAudio>, call: &Call) -> Vec<Speech> {
    let Some(audio) = audio else {
        return Vec::new();
    };
    // Someone went on after an interruption, so the meeting has more than one.
    let earlier = audio.clips.iter();
    let earlier = earlier.filter(|clip| clip.live_caption && clip.id > call.before);
    let earlier = earlier.flat_map(|clip| {
        let more =
            (clip.pages > 1).then_some("[The rest of these captions shows after the meeting.]");
        written(clip).into_iter().chain(more)
    });
    let now = audio.live_transcript.as_deref();
    let lines = earlier.chain(now).flat_map(str::lines).map(str::trim);
    let lines = lines.filter(|line| !line.is_empty());
    lines
        .map(|line| Speech {
            who: None,
            name: String::new(),
            time: String::new(),
            text: line.to_owned(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn audio(capturing: bool, paused: bool) -> MeetingAudio {
        MeetingAudio {
            available: true,
            capturing,
            paused,
            can_control: true,
            ..Default::default()
        }
    }

    #[test]
    fn a_pause_and_a_lost_computer_take_no_time() {
        let start = Instant::now();
        let after = |seconds| start + Duration::from_secs(seconds);
        let mut live = Live::default();
        live.begin(7, "Standup".into(), true, None, Some(None), 0);
        assert!(live.active() && live.runs(7) && !live.runs(8) && live.opens);
        live.heard(7, Some(&audio(true, false)), start);
        live.heard(7, Some(&audio(true, false)), after(10));
        live.heard(7, Some(&audio(true, true)), after(24));
        let seconds = |live: &Live, at| live.call.as_ref().unwrap().timer.seconds(after(at));
        assert_eq!(seconds(&live, 500), 24);
        // It goes on, then the host is gone for a while.
        live.heard(7, Some(&audio(true, false)), after(600));
        live.heard(7, None, after(606));
        assert_eq!(seconds(&live, 900), 30);
        let call = live.call.as_ref().unwrap();
        assert!(call.away && notice(call, false, "Studio PC").unwrap().warning);
        // When it is back it has no recording any more, and someone decides
        // whether to go on.
        live.heard(7, Some(&audio(false, false)), after(900));
        let call = live.call.as_ref().unwrap();
        assert!(!call.away && call.lost);
        let words = notice(call, false, "Studio PC").unwrap().text;
        assert!(words.contains("Resume"), "{words}");
        assert_eq!(seconds(&live, 1_000), 30);
        // What another meeting says changes nothing.
        live.heard(8, Some(&audio(true, false)), after(1_000));
        assert_eq!(seconds(&live, 2_000), 30);
        assert_eq!(
            (clock(24), clock(3_723)),
            ("00:24".into(), "1:02:03".into())
        );
    }

    #[test]
    fn a_meeting_goes_on_with_notes_when_its_account_stops_working() {
        let result = Checked {
            session: 11,
            title: "Friday release".into(),
            says: "47 of 48 checks passed.".into(),
        };
        let mut live = Live::default();
        live.begin(7, "Standup".into(), true, None, Some(Some(result)), 0);
        assert!(!live.notes_only() && live.tab == LiveTab::Transcript);
        let mut heard = audio(true, false);
        heard.live_transcript = Some("We ship on Friday.".into());
        live.heard(7, Some(&heard), Instant::now());
        let call = live.call.as_mut().unwrap();
        let stuck = notice(call, true, "Studio PC").unwrap();
        assert_eq!(
            stuck.text,
            "Live answers are unavailable. Your notes are safe."
        );
        assert_eq!(stuck.help.as_deref(), Some("Continue with notes"));

        // While the host ends the captions, nothing asks for a decision.
        call.captions = false;
        call.answers = false;
        call.turns = Some((Instant::now(), None));
        let turning = notice(call, false, "Studio PC").unwrap();
        assert!(!turning.warning && turning.help.is_none());
        call.turns = None;
        // What was said with the captions stays in the transcript.
        heard.live_transcript = None;
        heard.clips.push(MeetingClip {
            id: 1,
            seconds: 9,
            transcript: Some("We ship on Friday.".into()),
            live_caption: true,
            ..Default::default()
        });
        assert_eq!(speech(Some(&heard), call).len(), 1);
        assert!(live.notes_only());
    }

    #[test]
    fn live_consent_survives_only_the_same_caption_account_returning() {
        let work = CaptionReview {
            connection: "work".into(),
            at: "1".into(),
        };
        let mut one = Consent {
            key: None,
            title: "Standup".into(),
            seen: None,
            live: true,
            captions: true,
            review: Some(work.clone()),
            result: None,
            finds: None,
            problem: None,
        };
        assert!(one.refresh_captions(true, Some(&work)).is_none());
        assert!(one.captions);
        assert!(one.refresh_captions(false, None).is_some());
        assert!(!one.captions);
        assert!(one.refresh_captions(true, Some(&work)).is_none());
        assert!(one.captions);

        // A different account, or a replacement key under the same name,
        // requires another review. The alternative is always local notes.
        let other = CaptionReview {
            connection: "home".into(),
            ..work.clone()
        };
        let replaced = CaptionReview {
            at: "2".into(),
            ..work.clone()
        };
        for missing in [&other, &replaced] {
            assert!(one.refresh_captions(true, Some(missing)).is_some());
            assert!(!one.captions);
        }
        one.notes_only();
        assert!(one.refresh_captions(true, Some(&work)).is_none());
        assert!(!one.live && !one.captions && one.review.is_none());

        // Choosing captions for notes doesn't authorize another account,
        // or restore that opt-in after a disconnection.
        one.captions = true;
        one.review = Some(work.clone());
        assert!(one.refresh_captions(true, Some(&other)).is_none());
        assert!(!one.captions && one.review.is_none());
        assert!(one.refresh_captions(true, Some(&work)).is_none());
        assert!(!one.captions);
    }

    #[test]
    fn only_an_account_that_includes_private_answers_starts_with_them() {
        let mut page = Preparation::default();
        let starts = |page: &Preparation, answers| {
            page.starting(&Around {
                answers,
                ..Around::default()
            })
        };
        // A key that works is no answer about the Togle account.
        page.able.live = Some("OpenAI · Work".into());
        assert_eq!(starts(&page, false), StartLive::Offer);
        assert_eq!(starts(&page, true), StartLive::Able);
        page.able.live = None;
        page.able.down = Some("OpenAI · Work".into());
        assert_eq!(starts(&page, false), StartLive::Offer);
        assert_eq!(starts(&page, true), StartLive::Down);
        // Without any key it asks for one.
        page.able.down = None;
        assert_eq!(starts(&page, true), StartLive::Able);
    }

    #[test]
    fn a_meeting_with_notes_only_opens_on_them() {
        let mut live = Live::default();
        live.begin(7, "Standup".into(), false, None, None, 4);
        assert!(live.notes_only() && live.tab == LiveTab::Notes && !live.answers());
        // Captions are free too, and then there is something to follow.
        live.begin(7, "Standup".into(), true, None, None, 4);
        assert!(live.notes_only() && live.tab == LiveTab::Transcript && !live.answers());
        let clip = |id, seconds, transcript: Option<&str>| MeetingClip {
            id,
            seconds,
            transcript: transcript.map(str::to_owned),
            ..Default::default()
        };
        let mut kept = audio(false, false);
        // The first one is from before the meeting, and the last one is empty.
        kept.clips = vec![
            clip(4, 9, None),
            clip(5, 30, Some("Leo checks.\n\n Maya writes. ")),
            clip(6, 12, None),
            clip(7, 0, None),
        ];
        assert_eq!(unwritten(&kept, 4), Some(6));
        let reading = crate::meetings::reading::Reading::default();
        let said = reading.text(7, &kept, Part::After(4)).0;
        assert_eq!(lines(&said), ["Leo checks.", "Maya writes."]);
        kept.clips.remove(2);
        assert_eq!(unwritten(&kept, 4), None);

        // The host is asked again only while a recording can change.
        assert!(!live.records());
        live.ended = Some(Ended {
            meeting: 7,
            title: "Standup".into(),
            seconds: 30,
            wants: None,
            looked: None,
            before: 4,
            audio: None,
            open: false,
            draft: None,
            problem: None,
        });
        assert!(live.records());
        live.heard(7, Some(&kept), Instant::now());
        assert!(!live.records());
        kept.clips[1].transcribing = true;
        live.heard(7, Some(&kept), Instant::now());
        assert!(live.records());
    }

    #[test]
    fn saved_audio_offers_local_transcription_without_an_account() {
        let mut page = Preparation::default();
        let mut saved = audio(false, false);
        saved.clips.push(MeetingClip {
            id: 1,
            seconds: 30,
            ..Default::default()
        });
        let mut ended = Ended {
            meeting: 7,
            title: "Standup".into(),
            seconds: 30,
            before: 0,
            wants: None,
            looked: None,
            audio: Some(saved),
            open: false,
            draft: None,
            problem: None,
        };
        assert!(matches!(
            page.recording_of(&ended),
            LiveRecording::Unable(..)
        ));
        ended.audio.as_mut().unwrap().local = Some(Default::default());
        let offers = |page: &Preparation, ended: &Ended| match page.recording_of(ended) {
            LiveRecording::Here(one) => one.offers.into_iter().map(|(one, _)| one).collect(),
            _ => Vec::new(),
        };
        assert_eq!(offers(&page, &ended), [WritingAction::Here]);
        page.able.live = Some("OpenAI".into());
        let both = [WritingAction::Here, WritingAction::Online];
        assert_eq!(offers(&page, &ended), both);
        ended.audio.as_mut().unwrap().clips[0].transcribing = true;
        assert!(matches!(page.recording_of(&ended), LiveRecording::Working));
        assert!(ended.wants.is_none());

        // The recap and the questions get every recording of this meeting.
        let audio = ended.audio.as_mut().unwrap();
        audio.clips[0].transcribing = false;
        audio.clips[0].transcript = Some("We ship.".into());
        assert_eq!(spoken(audio, 0), Some(Along::Said(0)));
        audio.local = None;
        assert_eq!(spoken(audio, 0), Some(Along::Clip(1)));
        audio.clips[0].transcript = Some(String::new());
        assert_eq!(spoken(audio, 0), None);
        assert!(matches!(page.recording_of(&ended), LiveRecording::Silent));
    }

    #[test]
    fn notes_ask_for_no_account_and_live_support_says_where_the_sound_goes() {
        let words = |live, captions, account, geni| about(live, captions, account, geni).join(" ");
        let notes = words(false, false, false, false);
        assert!(notes.contains("Live AI stays off."), "{notes}");
        for asks in ["OpenAI", "Pro", "account", "Geni"] {
            assert!(!notes.contains(asks), "{notes}");
        }
        let sends = "send microphone audio to OpenAI";
        assert!(words(true, true, true, true).contains(sends));
        assert!(words(false, true, true, false).contains(sends));
        assert!(!words(false, false, true, true).contains(sends));
    }

    #[test]
    fn a_changed_invitation_needs_another_look_and_a_new_brief_does_not() {
        let mut meeting = Meeting::new(7, "Standup".into(), Some(100));
        let seen = invitation(&meeting);
        meeting.preparation = Some("Ask about staging.".into());
        meeting.version += 1;
        assert_eq!(invitation(&meeting), seen);
        meeting.starts_at = Some(200);
        assert_ne!(invitation(&meeting), seen);
        meeting.starts_at = Some(100);
        meeting.title = "Planning".into();
        assert_ne!(invitation(&meeting), seen);
    }

    #[test]
    fn a_draft_has_the_recap_and_its_follow_ups_apart() {
        let answer = "We ship on **Friday**.\nThe export is still open.\n\n**Follow-ups:**\n- Confirm the CSV export with Leo\n- Confirm the CSV export with Leo\n• Tell the team\n";
        let draft = drafted(answer);
        assert_eq!(draft.text, "We ship on Friday.\nThe export is still open.");
        assert_eq!(
            draft.follow_ups,
            ["Confirm the CSV export with Leo", "Tell the team"]
        );
        let none = drafted("Nothing is open.\n\n## Follow-ups\n- None.");
        assert_eq!(none.text, "Nothing is open.");
        assert!(none.follow_ups.is_empty());
        let long = drafted(&format!("Done.\nFollow-ups:\n{}", "- a\n- b\n".repeat(40)));
        assert_eq!(long.follow_ups, ["a", "b"]);
    }

    #[test]
    fn an_answer_goes_to_its_own_question() {
        let mut live = Live::default();
        live.begin(7, "Standup".into(), true, None, Some(None), 0);
        let ask = |text: &str| Question {
            text: text.into(),
            reply: None,
        };
        let call = live.call.as_mut().unwrap();
        call.questions = vec![ask("Catch me up"), ask("Next steps")];
        live.answered(8, "Next steps", "Nothing");
        live.answered(7, "Next steps", " Ask for an owner. ");
        let replies = live.call.as_ref().unwrap().questions.iter();
        let replies: Vec<_> = replies.map(|one| one.reply.as_deref()).collect();
        assert_eq!(replies, [None, Some("Ask for an owner.")]);
    }

    #[test]
    fn the_recap_comes_from_the_recording_with_the_most_words() {
        let clip = |id, transcript: Option<&str>| MeetingClip {
            id,
            seconds: 5,
            transcript: transcript.map(str::to_owned),
            live_caption: true,
            ..Default::default()
        };
        let mut audio = audio(false, false);
        assert_eq!(longest(&audio, 0), None);
        audio.clips = vec![
            clip(1, Some("We ship on Friday.")),
            clip(2, Some("Bye.")),
            clip(3, None),
            clip(4, Some("")),
        ];
        assert_eq!(longest(&audio, 0), Some(1));
        // The first one is older than the meeting that ends now.
        assert_eq!(longest(&audio, 1), Some(2));
        // Only the first page of a long one is here.
        audio.clips[1].pages = 4;
        audio.clips[1].so_far = audio.clips[1].transcript.take();
        assert_eq!(longest(&audio, 0), Some(2));
    }

    #[test]
    fn a_recording_says_in_time_that_it_ends() {
        let mut live = Live::default();
        live.begin(7, "Workshop".into(), false, None, None, 0);
        let mut heard = audio(true, false);
        let mut words = |seconds, disk| {
            let hour = 345_715_200;
            heard.room = Some(RecordingRoom {
                seconds,
                disk,
                hour,
            });
            live.heard(7, Some(&heard), Instant::now());
            notice(live.call.as_ref().unwrap(), false, "Studio PC")
        };
        assert!(words(16 * 3_600, false).is_none() && words(901, true).is_none());
        let full = words(700, true).unwrap();
        assert!(full.warning && full.text.contains("disk") && full.text.contains("12 minutes"));
        assert!(full.text.contains("stays saved"));
        let long = words(59, false).unwrap().text;
        assert!(long.contains("stops in a minute") && long.contains("a new one"));
    }

    #[test]
    fn captions_that_ended_early_are_not_asked_for_again_and_again() {
        let mut live = Live::default();
        live.begin(7, "Workshop".into(), true, None, None, 0);
        live.ended = Some(Ended {
            meeting: 7,
            title: "Workshop".into(),
            seconds: 9_000,
            wants: None,
            looked: None,
            before: 0,
            audio: None,
            open: false,
            draft: None,
            problem: None,
        });
        let mut kept = audio(false, false);
        kept.clips.push(MeetingClip {
            id: 1_000,
            seconds: 9_000,
            live_caption: true,
            ..Default::default()
        });
        live.heard(7, Some(&kept), Instant::now());
        // The last captions are still on their way.
        assert!(live.records());
        kept.clips[0].so_far = Some("We ship on Friday.".into());
        live.heard(7, Some(&kept), Instant::now());
        assert!(!live.records());
        assert_eq!(unwritten(&kept, 0), Some(1_000));
    }
}
