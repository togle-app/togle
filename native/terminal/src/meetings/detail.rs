//! One meeting beside the list or the week: what is known about it, its brief,
//! its recap, and what this computer has besides.
use super::{
    Along, Around, Asked, Preparation,
    agenda::{Entry, Key},
    brief,
    page::{Scene, account},
    reading::{Part, Reading, written},
    recap, words, writing,
};
use crate::{
    jobs::account_name,
    services::{ListedCalendar, SharedMeeting, SharedStep, Source},
};
use eframe::egui::Color32;
use togle_native_terminal::{
    pages::calendar::{
        Brief, Card, Clip, Devices, Fact, FollowStep, FollowUp, Meeting as Page, MeetingAction,
        More, Play, Prep, Questions, Recap, Recordings, Remove, Running, SILENT, Said, SharedBrief,
        SharedText, Sharing, SharingStep, Starts, Step, Transcribe, Worker, WritingAction,
    },
    pages::settings::voice::size,
    ui::Symbol,
    view::{face_of, initials},
};
use togle_session::{Meeting, MeetingAudio, MeetingClip, MeetingSourceId};

/// So many of the last questions show, and as many more with each press.
const ASKED: usize = 20;

/// What a detail needs besides the meeting.
pub(super) struct Sight<'a> {
    pub scene: &'a Scene<'a>,
    pub around: &'a Around<'a>,
    /// This computer, as its paired ones know it.
    pub computer: &'a str,
}

/// The names of the guests. An address comes with its first name.
const NAMES: usize = 6;

impl Sight<'_> {
    /// The calendar of a meeting among all that the page knows.
    fn calendar(&self, meeting: Option<&Meeting>, entry: &Entry) -> Option<&ListedCalendar> {
        let source = meeting.map(|meeting| match (&meeting.direct, &meeting.calendar) {
            (Some(link), _) => Source::Direct(link.keeper),
            (None, Some(link)) => Source::Agent(link.job),
            (None, None) => Source::Local,
        });
        let mut listed = self.scene.listed.iter();
        listed.find(|row| match &source {
            Some(source) => row.source == *source,
            None => row.account == entry.account,
        })
    }

    fn facts(&self, meeting: Option<&Meeting>, entry: &Entry, talked: bool) -> Vec<Fact> {
        let clock = &self.scene.clock;
        let zone = words::place(clock);
        let when = match entry.row.start {
            _ if entry.row.cancelled => "Off calendar".into(),
            None => "No time yet".into(),
            Some(_) if entry.whole(clock) => format!("All day · {zone}"),
            Some(start) => format!("{} · {zone}", words::range(clock, start, entry.row.minutes)),
        };
        let calendar = self.calendar(meeting, entry);
        let place = match calendar {
            Some(row) => match (&row.source, &row.route) {
                (Source::Agent(_), Some(route)) => format!("Read by {}", route.label()),
                (Source::Local, _) => format!("Only on {}", self.computer),
                _ => row.place.clone(),
            },
            None => entry.calendar.clone(),
        };
        let talk = Fact::Talk(Some(talked));
        let mut facts = vec![Fact::When(when), Fact::Calendar(place), talk];
        if !entry.guests.is_empty() {
            let own = calendar.map(|row| row.place.as_str());
            facts.push(people(own, &entry.guests));
        }
        facts
    }

    /// Where a meeting stands in the calendar, before what is known about it.
    fn page(&self, meeting: Option<&Meeting>, entry: &Entry, talked: bool) -> Page {
        let clock = &self.scene.clock;
        let day = entry.row.start.map(|start| clock.day(start));
        Page {
            account: account(self.scene.p, &entry.account),
            stamp: match day {
                Some(day) => [day.format("%b").to_string(), day.format("%-d").to_string()],
                None => ["Date".into(), "–".into()],
            },
            title: entry.title.clone(),
            date: day.map_or_else(|| "No date yet".into(), |day| words::date(day, clock)),
            facts: self.facts(meeting, entry, talked),
            sent: None,
            note: None,
            edit: None,
            start: None,
            source: meeting
                .filter(|meeting| meeting.request.is_some())
                .map(|_| "Source email".into()),
            running: Running::Nothing,
            cards: Vec::new(),
            shared: None,
            notes: None,
            more: Vec::new(),
            offers: Vec::new(),
        }
    }

    /// An event that a paired computer shares. It has no record here.
    pub(super) fn shared(&self, entry: &Entry, one: &SharedMeeting, talked: bool) -> Page {
        let mut page = self.page(None, entry, talked);
        page.title.clone_from(&one.title);
        if one.start.is_none() {
            page.facts[0] = Fact::When(one.when.clone());
        }
        page.facts[1] = Fact::Calendar(format!("Shared by {}", one.host));
        if one.live {
            page.running = Running::Elsewhere(format!("Meeting in progress on {}.", one.host));
        }
        page.cards.push(Card::Shared(shared_brief(one)));
        page
    }
}

/// What the guests should prepare. A calendar service or an agent does not
/// say what stands on an event, so nothing is said where Togle wrote nothing.
pub(super) fn agenda(meeting: &Meeting) -> Option<String> {
    let own = meeting.direct.is_none() && meeting.calendar.is_none();
    match meeting.agenda.trim() {
        "" => own.then(|| "No agenda added.".to_owned()),
        words => Some(words.to_owned()),
    }
}

/// The letters and the colors of the first people: the person here and the
/// guests.
pub(super) fn faces(own: Option<&str>, guests: &[String]) -> Vec<(String, Color32)> {
    let own = own.filter(|own| own.contains('@')).unwrap_or("You");
    let all = std::iter::once(own).chain(guests.iter().map(String::as_str));
    let faces = all.take(4).map(|name| {
        let short = name.split('@').next().unwrap_or(name);
        let mut letters = initials(short);
        if letters.is_empty() {
            letters = "?".into();
        }
        (letters, face_of(name))
    });
    faces.collect()
}

fn people(own: Option<&str>, guests: &[String]) -> Fact {
    let names = guests
        .iter()
        .take(NAMES)
        .map(|guest| words::first_name(guest));
    let mut names: Vec<_> = std::iter::once("You".to_owned()).chain(names).collect();
    if guests.len() > NAMES {
        names.push(format!("{} more", guests.len() - NAMES));
    }
    Fact::People(faces(own, guests), names.join(", "))
}

/// What the owner of the calendar lets this computer read and ask for.
fn shared_brief(one: &SharedMeeting) -> SharedBrief {
    let host = &one.host;
    let step = one.step;
    let (title, text) = match (&one.preparation, step) {
        (Some(text), _) => ("Shared brief".into(), text.clone()),
        (None, SharedStep::Review) => (
            format!("Brief ready on {host}"),
            format!("The owner can review and share an excerpt from {host}."),
        ),
        (None, SharedStep::Failed) => (
            "Meeting prep".into(),
            format!("{host} couldn’t finish the brief."),
        ),
        (None, SharedStep::Working) => (
            "Meeting prep".into(),
            format!("{host} is preparing the brief…"),
        ),
        _ => (
            "Meeting prep".into(),
            format!("The saved meeting and its sources stay on {host}."),
        ),
    };
    let request = match step {
        SharedStep::Nothing => None,
        SharedStep::Asking => Some("Asking…"),
        SharedStep::Working => Some("Preparing…"),
        SharedStep::Failed => Some("Try again"),
        SharedStep::Review => Some("Request new brief"),
        SharedStep::Able if one.preparation.is_some() => Some("Request new brief"),
        SharedStep::Able => Some("Request brief"),
    };
    let note = match (step, &one.preparation) {
        (SharedStep::Nothing, _) => Some(format!(
            "Enable brief requests on {host} to prepare this meeting from here."
        )),
        (_, Some(_)) => {
            Some("A new request hides this excerpt until the owner shares again.".into())
        }
        _ => None,
    };
    SharedBrief {
        title,
        text,
        ready: matches!(
            step,
            SharedStep::Able | SharedStep::Review | SharedStep::Failed
        ),
        request: request.map(str::to_owned),
        note,
    }
}

/// Who would prepare a meeting now.
pub(super) enum Preparer {
    Geni,
    /// The agent with this key.
    Agent(String),
    /// Nobody can, and why.
    Nobody(String),
}

impl Preparation {
    /// Geni prepares a meeting when it has an AI connection. Without one the
    /// chosen agent does, or the one that reads the calendar.
    pub(super) fn preparer(&self, around: &Around<'_>, meeting: Option<&Meeting>) -> Preparer {
        if self.able.planner && self.able.geni {
            return Preparer::Geni;
        }
        let there = |key: &str| around.workers.iter().any(|one| one.schedule_key() == key);
        let used = self
            .prepared_with
            .as_ref()
            .map(|with| with.profile.as_str());
        let used = used.filter(|_| meeting.is_some());
        let chosen = Some(self.profile.as_str());
        let mut keys = [chosen, used].into_iter().flatten();
        let key = keys.find(|key| there(key)).map(str::to_owned);
        match key.or_else(|| around.workers.first().map(|one| one.schedule_key())) {
            Some(key) => Preparer::Agent(key),
            None => Preparer::Nobody("Connect Geni or add an agent to prepare a meeting.".into()),
        }
    }

    /// Someone prepares this meeting now, and who.
    pub(super) fn preparing(&self, id: u64) -> Option<&'static str> {
        let asked = self.waiting.iter();
        let mut asked = asked.filter(|one| one.meeting == id && matches!(one.asked, Asked::Brief));
        if asked.next().is_some() {
            return Some("Geni is preparing it…");
        }
        if self
            .starts
            .as_ref()
            .is_some_and(|(meeting, _)| *meeting == id)
        {
            return Some("The agent is starting…");
        }
        let run = self.run.as_ref().filter(|_| self.selected == Some(id));
        run.is_some_and(|run| run.state.active())
            .then_some("The agent is preparing it…")
    }

    fn prep(&self, sight: &Sight<'_>, meeting: Option<&Meeting>) -> Prep {
        let sources = meeting.map_or(0, |meeting| meeting.sources.len());
        let preparer = self.preparer(sight.around, meeting);
        let who = match &preparer {
            Preparer::Geni => "Geni".to_owned(),
            Preparer::Agent(key) => {
                let mut workers = sight.around.workers.iter();
                let worker = workers.find(|one| one.schedule_key() == *key);
                worker.map_or_else(|| "The agent".into(), |one| account_name(one))
            }
            Preparer::Nobody(_) => String::new(),
        };
        let busy = meeting.and_then(|meeting| self.preparing(meeting.id));
        let saves = meeting.is_some_and(|meeting| self.changing(meeting.id));
        let words = busy.or_else(|| {
            let id = meeting?.id;
            let loads = self.loads_sources(id).then_some("Reading the sources…");
            loads.or(self.under_way(&Key::Saved(id)))
        });
        let step = match (&preparer, words) {
            (_, Some(words)) => Step::Busy(words.into()),
            (Preparer::Nobody(_), None) => Step::Nothing,
            (_, None) => Step::Offer("Prepare brief".into()),
        };
        let brief = meeting.and_then(|meeting| {
            let text = meeting.preparation.as_ref()?;
            let able = !matches!(preparer, Preparer::Nobody(_));
            Some(Brief {
                parts: brief::parts(text),
                origin: brief::origin(sources),
                links: meeting
                    .sources
                    .iter()
                    .map(|source| {
                        let symbol = match source.id {
                            MeetingSourceId::Agent(_) => Symbol::Terminal,
                            MeetingSourceId::Inbox(_) => Symbol::Mail,
                        };
                        (symbol, source.label.clone())
                    })
                    .collect(),
                sharing: Some(self.sharing(sight, meeting, text)),
                again: Some(able && busy.is_none() && !saves),
            })
        });
        Prep {
            sources: true,
            brief,
            offer: match preparer {
                Preparer::Nobody(why) => why,
                _ => brief::offer(&who, sources),
            },
            step,
        }
    }

    /// Who else reads the brief. Only meetings that an agent reads reach
    /// paired devices.
    fn sharing(&self, sight: &Sight<'_>, meeting: &Meeting, text: &str) -> Sharing {
        let private = format!("Private on {}.", sight.computer);
        let agent = meeting.calendar.is_some();
        let review = self.review.as_ref().filter(|one| one.meeting == meeting.id);
        let (standing, step) = if let Some(on) = self.shares_to_be(meeting.id) {
            // The card says what happens. A refusal brings the review back.
            let words = "Only the excerpt that you reviewed is shared.";
            let words = if on { words } else { private.as_str() };
            (words.to_owned(), SharingStep::Private(false))
        } else if let Some(review) = review {
            let comes = self.preparing(meeting.id).is_some();
            let problem = if review.brief != text {
                Some("A new brief is ready. Cancel and review the new version.".to_owned())
            } else if comes {
                Some("A new brief is being prepared. Cancel and review the new version.".to_owned())
            } else if !self.able.reviews {
                let words = "This version of Togle shares the start of the brief as it is. Update Togle to share your own text.";
                Some(words.to_owned())
            } else {
                None
            };
            let written = !self.view.typed.meeting.excerpt.trim().is_empty();
            let ready = review.brief == text && !comes && written;
            (private, SharingStep::Review { problem, ready })
        } else if meeting.share_preparation {
            let words = "An excerpt is shared. Preparing again makes the new brief private.";
            (words.to_owned(), SharingStep::Shared)
        } else if agent {
            (private, SharingStep::Private(true))
        } else {
            let why = "Paired devices read briefs only for calendars that an agent reads.";
            (format!("{private} {why}"), SharingStep::Private(false))
        };
        Sharing {
            standing,
            to: "paired devices".into(),
            step,
        }
    }

    /// An event that is not saved yet. Whoever does something with it opens
    /// its record first.
    pub(super) fn preview(&self, sight: &Sight<'_>, entry: &Entry) -> Page {
        let mut page = sight.page(None, entry, self.talked(sight.around, &entry.key));
        page.edit = Some(self.changes(entry));
        page.start = self.can_start(sight.around, None);
        page.running = self.running(None);
        let mut prep = self.prep(sight, None);
        if let Some(words) = self.under_way(&entry.key) {
            prep.step = Step::Busy(words.into());
            prep.sources = false;
            page.edit = None;
            if let Some(start) = &mut page.start {
                start.ready = false;
            }
        }
        page.cards.push(Card::Prep(prep));
        page
    }

    /// Whether someone can change a meeting here, or why not.
    pub(super) fn changes(&self, entry: &Entry) -> Result<(), String> {
        if let Some(why) = entry.elsewhere {
            Err(why.to_owned())
        } else if !self.able.planner {
            Err("Update Togle on this computer to change meetings here.".into())
        } else {
            Ok(())
        }
    }

    /// What can start now. None where this computer can't listen, or the
    /// meeting is over.
    fn can_start(&self, around: &Around<'_>, meeting: Option<&Meeting>) -> Option<Starts> {
        let over = meeting.is_some_and(|meeting| meeting.recap.is_some() || meeting.cancelled);
        let here = meeting.is_some_and(|meeting| self.live.runs(meeting.id));
        (self.able.audio && !over && !here).then(|| Starts {
            ready: !self.live.active(),
            live: self.starting(around),
        })
    }

    fn running(&self, meeting: Option<&Meeting>) -> Running {
        if meeting.is_some_and(|meeting| self.live.runs(meeting.id)) {
            if self.live.notes_only() {
                Running::Notes
            } else {
                Running::This
            }
        } else if self.live.active() {
            Running::Other
        } else {
            Running::Nothing
        }
    }

    /// A meeting that this computer keeps something about.
    pub(super) fn saved(&mut self, sight: &Sight<'_>, id: u64, entry: &Entry) -> Option<Page> {
        let notes = self.notes.of(id).to_owned();
        let meeting = self.meetings.iter().find(|meeting| meeting.id == id)?;
        let talked = self.talked(sight.around, &Key::Saved(id));
        let audio = self.audio.as_ref().filter(|(of, _)| *of == id);
        let audio = audio.map(|(_, audio)| audio);
        let live = self.live.runs(id);
        let running = self.running(Some(meeting));

        let mut page = sight.page(Some(meeting), entry, talked);
        page.sent = self.sent.contains(&id).then(|| "Invite sent".to_owned());
        page.note = agenda(meeting);
        page.edit = (!live).then(|| self.changes(entry));
        page.start = self.can_start(sight.around, Some(meeting));
        page.running = running;
        page.notes = Some(notes).filter(|notes| !live && !notes.trim().is_empty());

        let ready = audio.is_some_and(MeetingAudio::can_review_recap) && self.able.recaps;
        let said = audio.map(|audio| self.reading.text(id, audio, Part::After(0)));
        let said = said.filter(|(text, _)| !text.is_empty());
        if let Some(recap) = &meeting.recap {
            page.cards.push(Card::Recap(Recap {
                summary: recap.text.clone(),
                follow_ups: self.follow_ups(meeting, recap),
                edit: ready,
                record: true,
                said: said.map(|(text, pages)| Said {
                    open: self.hears,
                    lines: super::live::lines(&text),
                    pages,
                }),
            }));
        } else if !live || meeting.preparation.is_some() {
            page.cards.push(Card::Prep(self.prep(sight, Some(meeting))));
        }
        // The card with the brief says itself what is shared.
        if meeting.recap.is_some() && meeting.share_preparation {
            let whole = || meeting.preparation.as_deref().map(brief::excerpt);
            let text = meeting.shared_text.clone().or_else(whole);
            let stop = !self.changing(meeting.id);
            page.shared = text.map(|text| SharedText { text, stop });
        }
        page.more = self.more(sight, meeting, audio);

        let mut offer = |action, symbol, words: &str| {
            page.offers.push((action, symbol, words.to_owned()));
        };
        if ready && meeting.recap.is_none() {
            offer(MeetingAction::Recap, Symbol::Pencil, "Write recap");
        }
        let asked = !meeting.geni_history.is_empty() || meeting.holds().chat;
        let about = asked || !self.along(meeting, audio).is_empty();
        if about && !self.asking && !live {
            offer(MeetingAction::Questions, Symbol::Lock, "Private questions");
        }
        if !self.worker && !sight.around.workers.is_empty() && !meeting.cancelled {
            offer(MeetingAction::Worker, Symbol::Agents, "Choose an agent");
        }
        Some(page)
    }

    fn more(
        &self,
        sight: &Sight<'_>,
        meeting: &Meeting,
        audio: Option<&MeetingAudio>,
    ) -> Vec<More> {
        let mut more = Vec::new();
        if let Some(audio) = audio.filter(|_| !self.live.runs(meeting.id)) {
            // The recap has the words of all recordings below it.
            let words = meeting.recap.is_none();
            let reading = words.then_some((&self.reading, meeting.id));
            let mut list = recordings(audio, reading, self.able.live.is_some());
            for (clip, one) in audio
                .clips
                .iter()
                .zip(list.iter_mut().flat_map(|list| &mut list.clips))
            {
                if !self.able.planner || self.removes_clip(meeting.id, clip.id) {
                    one.remove = Remove::Not;
                } else if self.removes == Some((meeting.id, clip.id)) {
                    let appears = self.removal_appears;
                    one.remove = Remove::Asks { appears };
                }
            }
            more.extend(list.map(More::Recordings));
        }
        if self.asking {
            more.push(More::Questions(self.questions(meeting, audio)));
        }
        if self.worker {
            more.push(More::Worker(self.worker(sight, meeting)));
        }
        more
    }

    fn questions(&self, meeting: &Meeting, audio: Option<&MeetingAudio>) -> Questions {
        let mut turns: Vec<(String, Option<String>)> = Vec::new();
        for message in &meeting.geni_history {
            match turns.last_mut() {
                Some((_, reply @ None)) if !message.user => *reply = Some(message.text.clone()),
                _ if message.user => turns.push((message.text.clone(), None)),
                _ => turns.push((String::new(), Some(message.text.clone()))),
            }
        }
        let earlier = turns.len().saturating_sub(ASKED * (self.further + 1));
        turns.drain(..earlier);
        let mut waiting = false;
        for one in self.waiting.iter().filter(|one| one.meeting == meeting.id) {
            waiting = true;
            if let Asked::Question(text) = &one.asked {
                turns.push((text.clone(), None));
            }
        }
        let along = self.along(meeting, audio).into_iter();
        Questions {
            turns,
            earlier: earlier > 0,
            along: along.map(|(_, words, on)| (words, on)).collect(),
            waiting: waiting || !self.able.geni,
        }
    }

    /// What can go along with a question about this meeting.
    pub(super) fn along(
        &self,
        meeting: &Meeting,
        audio: Option<&MeetingAudio>,
    ) -> Vec<(Along, String, bool)> {
        let mut along = Vec::new();
        if !meeting.sources.is_empty() {
            let words = "Selected sources".to_owned();
            along.push((Along::Sources, words, self.with_sources));
        }
        let Some(audio) = audio else { return along };
        let live = audio.live_transcript.as_ref();
        if live.is_some_and(|text| !text.is_empty()) {
            let on = self.with_live == Some(meeting.id);
            along.push((Along::Live, "Live transcript".into(), on));
        }
        for (at, clip) in (1..).zip(&audio.clips) {
            if written(clip).is_none_or(|words| words.trim().is_empty()) {
                continue;
            }
            let words = if clip.live_caption {
                format!("Live captions from recording {at}")
            } else {
                format!("Recording {at}")
            };
            let on = self.with_clip == Some((meeting.id, clip.id));
            along.push((Along::Clip(clip.id), words, on));
        }
        along
    }

    fn worker(&self, sight: &Sight<'_>, meeting: &Meeting) -> Worker {
        let workers = sight.around.workers;
        let by = |key: &str| workers.iter().find(|one| one.schedule_key() == key);
        let chosen = by(&self.profile);
        let run = self.run.as_ref();
        let starts = self.starts.as_ref();
        let starts = starts.is_some_and(|(id, _)| *id == meeting.id);
        let running = starts || run.is_some_and(|run| run.state.active());
        let devices = (meeting.calendar.is_some() && meeting.preparation_current).then(|| {
            let used = self.prepared_with.as_ref();
            let used = used.filter(|used| Some(used.job) == meeting.preparation_job);
            let saved = used.and_then(|used| by(&used.profile));
            let mut notes = Vec::new();
            if let (Some(used), Some(saved)) = (used, saved) {
                notes.push(format!(
                    "Requests run here with {} in {}. Review each brief here before you share it.",
                    account_name(saved),
                    used.folder.display()
                ));
                if chosen.is_some() && self.profile != used.profile {
                    notes.push(
                        "Prepare again to use the new profile. Then allow paired requests again."
                            .into(),
                    );
                }
            } else {
                notes.push(
                    "The saved profile is unavailable. Prepare again to choose another one.".into(),
                );
            }
            let on = meeting.device_preparation;
            Devices {
                on: self.devices_to_be(meeting.id).unwrap_or(on),
                enabled: (on || saved.is_some() && !running) && !self.changing(meeting.id),
                notes,
            }
        });
        Worker {
            agent: chosen.map_or_else(|| "Choose an agent".into(), |one| account_name(one)),
            ready: chosen.is_some() && !running && !meeting.cancelled,
            running,
            notice: run.and_then(|run| run.notice.clone()),
            run: run.is_some_and(|run| run.session.is_some()),
            devices,
        }
    }

    pub(super) fn follow_ups(
        &self,
        meeting: &Meeting,
        saved: &togle_session::MeetingRecap,
    ) -> Vec<FollowUp> {
        let mut rows = recap::follow_ups(meeting, saved, &self.suggestions, &self.tasks);
        for row in &mut rows {
            if matches!(row.step, FollowStep::Offer(_))
                && let Some(words) = self.joins(meeting.id, &row.text)
            {
                row.step = FollowStep::Gone(words.into());
            }
        }
        rows
    }
}

/// How long a recording is, such as "2 h 14 min".
fn length(seconds: u32) -> String {
    let (minutes, rest) = (seconds / 60, seconds % 60);
    match (minutes / 60, minutes % 60) {
        (0, 0) => format!("{rest} s"),
        (0, minutes) if rest == 0 => format!("{minutes} min"),
        (0, minutes) => format!("{minutes} min {rest} s"),
        (hours, 0) => format!("{hours} h"),
        (hours, minutes) => format!("{hours} h {minutes} min"),
    }
}

/// A recording from which on someone can go to another place in it.
const LONG: u32 = 10 * 60;

/// `reading` has the pages of the transcripts of a meeting. Without it only
/// the recordings show.
fn recordings(
    audio: &MeetingAudio,
    reading: Option<(&Reading, u64)>,
    online: bool,
) -> Option<Recordings> {
    let busy = audio.capturing || audio.clips.iter().any(|one| one.transcribing);
    // The rows below offer the account, each for its own recording.
    let writing = writing::writing(audio, 0, online).map(|mut one| {
        one.offers
            .retain(|(action, _)| *action != WritingAction::Online);
        one
    });
    let one_by_one = {
        let offers = writing.iter().flat_map(|one| &one.offers);
        let here = |(action, _): &(WritingAction, _)| *action == WritingAction::Here;
        let open = |clip: &&MeetingClip| clip.seconds > 0 && clip.transcript.is_none();
        offers.clone().any(here) && audio.clips.iter().filter(open).count() > 1
    };
    let clips = (1..).zip(&audio.clips).map(|(number, clip)| {
        let play = if audio.playing == Some(clip.id) {
            if audio.can_stop_playback {
                Play::Playing
            } else {
                Play::Elsewhere
            }
        } else if clip.seconds > 0 && !audio.capturing && audio.playing.is_none() {
            Play::Ready
        } else {
            Play::Not
        };
        let transcribe = if clip.transcribing {
            Transcribe::Working
        } else if clip.transcript.is_some() {
            Transcribe::Done
        } else if busy || clip.seconds == 0 {
            Transcribe::Not
        } else if one_by_one {
            Transcribe::Local { online }
        } else if online {
            Transcribe::Ready
        } else {
            Transcribe::Not
        };
        let above = match (clip.live_caption, clip.so_far.is_some()) {
            (true, true) => {
                Some("Live captions. The rest of this recording has no transcript yet.")
            }
            (true, false) => Some("Live captions from this recording"),
            (false, true) => Some("The rest of this recording has no transcript yet."),
            (false, false) => None,
        };
        let mut title = format!("Recording {number} · {}", length(clip.seconds));
        // An older host doesn't tell it.
        if clip.size > 0 {
            title = format!("{title} · {}", size(clip.size));
        }
        let reading = reading.filter(|_| written(clip).is_some());
        let read = reading.map(|(reading, meeting)| {
            let (text, pages) = reading.text(meeting, audio, Part::Clip(clip.id));
            match text.trim() {
                "" => ((None, SILENT.to_owned()), None),
                _ => ((above.map(str::to_owned), text), pages),
            }
        });
        let (text, pages) = read.unzip();
        let at = audio
            .playing_at
            .filter(|_| play == Play::Playing && clip.seconds >= LONG);
        let clock = |seconds: u32| super::live::clock(seconds.into());
        Clip {
            title,
            play,
            place: at.map(|at| format!("{} of {}", clock(at), clock(clip.seconds))),
            transcribe,
            text,
            pages: pages.flatten(),
            remove: match play {
                Play::Playing | Play::Elsewhere => Remove::Not,
                _ if clip.transcribing || audio.capturing => Remove::Not,
                _ => Remove::Ready,
            },
        }
    });
    let clips: Vec<_> = clips.collect();
    let notice = audio.notice.clone().filter(|_| audio.available);
    // It shows once, beside the buttons that can help.
    let notice = notice.filter(|notice| writing.as_ref().is_none_or(|one| one.text != *notice));
    (!clips.is_empty() || notice.is_some()).then_some(Recordings {
        notice,
        writing,
        clips,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use togle_session::MeetingCalendar;

    #[test]
    fn an_existing_recording_prefers_local_and_presents_cloud_separately() {
        let mut audio = MeetingAudio {
            available: true,
            local_transcription: Some(true),
            local: Some(Default::default()),
            clips: vec![MeetingClip {
                id: 1,
                seconds: 15,
                ..Default::default()
            }],
            ..Default::default()
        };
        let reading = Reading::default();
        let reading = Some((&reading, 7));
        let offers = |audio: &MeetingAudio, online| {
            let page = recordings(audio, reading, online).unwrap();
            let above = page.writing.map(|one| one.offers).unwrap_or_default();
            let above: Vec<_> = above.into_iter().map(|(action, _)| action).collect();
            (above, page.clips[0].transcribe)
        };
        let here = || vec![WritingAction::Here];
        assert_eq!(offers(&audio, false), (here(), Transcribe::Not));
        assert_eq!(offers(&audio, true), (here(), Transcribe::Ready));
        // With several someone can also choose one of them.
        audio.clips.push(MeetingClip {
            id: 2,
            ..audio.clips[0].clone()
        });
        let local = Transcribe::Local { online: true };
        assert_eq!(offers(&audio, true), (here(), local));
        let removal = |audio: &MeetingAudio| {
            let page = recordings(audio, None, false).unwrap();
            page.clips
                .iter()
                .map(|clip| clip.remove)
                .collect::<Vec<_>>()
        };
        assert_eq!(removal(&audio), [Remove::Ready; 2]);
        audio.playing = Some(2);
        assert_eq!(removal(&audio), [Remove::Ready, Remove::Not]);
        audio.playing = None;
        audio.capturing = true;
        assert_eq!(removal(&audio), [Remove::Not; 2]);
        assert_eq!(offers(&audio, true), (vec![], Transcribe::Not));
        audio.capturing = false;
        // An older host only knows its account.
        audio.local = None;
        assert_eq!(offers(&audio, true), (vec![], Transcribe::Ready));
        assert_eq!(offers(&audio, false), (vec![], Transcribe::Not));
        // Nobody spoke in the first one.
        audio.clips[0].transcript = Some(String::new());
        let page = recordings(&audio, reading, true).unwrap();
        let (from, words) = page.clips[0].text.as_ref().unwrap();
        assert_eq!((from, words.as_str()), (&None, SILENT));
    }

    #[test]
    fn a_meeting_shows_its_agenda_when_togle_knows_it() {
        let mut meeting = Meeting::new(1, "Release review".into(), None);
        assert_eq!(agenda(&meeting).as_deref(), Some("No agenda added."));
        meeting.calendar = Some(MeetingCalendar {
            job: 5,
            event: "release".into(),
        });
        assert_eq!(agenda(&meeting), None);
        meeting.agenda = " Agree on the date. ".into();
        assert_eq!(agenda(&meeting).as_deref(), Some("Agree on the date."));
    }

    #[test]
    fn a_whole_day_is_one_recording_with_its_length_and_its_size() {
        let clip = |id, seconds, size| MeetingClip {
            id,
            seconds,
            size,
            ..Default::default()
        };
        let mut audio = MeetingAudio {
            available: true,
            clips: vec![clip(3, 42, 0), clip(1_000, 8_040, 772_096_648)],
            playing: Some(1_000),
            playing_at: Some(760),
            can_stop_playback: true,
            ..Default::default()
        };
        audio.clips[1].so_far = Some("We ship.".into());
        audio.clips[1].live_caption = true;
        audio.clips[1].pages = 4;
        let reading = Reading::default();
        let page = recordings(&audio, Some((&reading, 7)), false).unwrap();
        let [short, long] = &page.clips[..] else {
            panic!("two recordings");
        };
        // The one from before stays as it was.
        assert_eq!(short.title, "Recording 1 · 42 s");
        assert!(short.place.is_none() && short.text.is_none());
        assert_eq!(long.title, "Recording 2 · 2 h 14 min · 772 MB");
        assert_eq!(long.place.as_deref(), Some("12:40 of 2:14:00"));
        assert_eq!(long.pages.map(|pages| (pages.at, pages.of)), Some((0, 4)));
        let (above, text) = long.text.as_ref().unwrap();
        assert!(above.as_ref().unwrap().contains("no transcript yet") && text == "We ship.");
        let words: Vec<_> = [59, 60, 754, 3_600, 57_600].map(length).into();
        assert_eq!(words, ["59 s", "1 min", "12 min 34 s", "1 h", "16 h"]);
        // Another window plays it, so this one can't move in it.
        audio.can_stop_playback = false;
        let page = recordings(&audio, None, false).unwrap();
        assert!(page.clips[1].place.is_none() && page.clips[1].text.is_none());
    }
}
