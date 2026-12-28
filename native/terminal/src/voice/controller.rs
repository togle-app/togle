//! What happens between a key and the words in someone's field. Keys, clicks,
//! the host's answers and the typing results go in. What the computer should
//! do comes out through `System`, so all of it runs in a test.
use super::field::{Entered, Target, one_line};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use togle_native_terminal::ui::{
    keys::Hotkey,
    voice_bar::{BarPhase, BarView, PASTE, Wave},
};
use togle_session::voice::{
    DictationPhase, DictationStatus, Press, Receipt, SpeechPlace, SpeechState, VoiceCommand,
    VoiceSettings, VoiceState,
};

/// A page of Settings that a press opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    /// Nothing on this computer can hear speech yet.
    Speech,
    Keys,
    Microphone,
}

/// The rest of the computer. Nothing here waits: what takes time answers
/// later, with the ticket it was asked with.
pub trait System {
    fn host(&mut self, command: VoiceCommand);
    /// Look which field has the cursor.
    fn note(&mut self, ticket: u64, picture: bool);
    fn enter(&mut self, ticket: u64, target: &Target, text: &str);
    fn enter_picture(&mut self, ticket: u64, target: &Target, file: &Path);
    fn copy(&mut self, ticket: u64, text: &str, picture: Option<&Path>);
    /// Take Esc from every app while it cancels something here.
    fn escape(&mut self, on: bool);
    fn open(&mut self, page: Page);
    fn quick_task(&mut self);
    /// Freeze the screen and let the person draw on it.
    fn freeze(&mut self, ticket: u64);
    /// Take the picture as it is drawn now, for the dictation `id`.
    fn take_picture(&mut self, id: u64);
    fn drop_picture(&mut self);
}

/// The last dictations stay within reach until Togle closes.
const RECENT: usize = 10;
/// A key whose state can't be read seems to go up at once. A press this short
/// keeps listening until the next one.
const TAP: Duration = Duration::from_millis(300);
/// The microphone is open and nothing was heard.
const QUIET: Duration = Duration::from_secs(4);
/// "No speech heard" is a short note, not a result.
const EMPTY: Duration = Duration::from_millis(2_500);
/// The host answers many times a second while someone dictates.
const SILENT_HOST: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Listening,
    /// The last words are heard and cleaned up.
    Finishing,
    Entering,
    EnteringPicture,
    Copying,
}

#[derive(Clone, Debug, Default)]
struct Words {
    heard: String,
    text: String,
    /// Why they were not cleaned up.
    note: Option<String>,
}

#[derive(Clone, Debug)]
enum Picture {
    Drawing,
    /// The person is done with it, and it is being saved.
    Finishing,
    Saved(PathBuf),
}

struct Job {
    /// The number the host knows this dictation by.
    id: u64,
    step: Step,
    /// The key is still down.
    held: bool,
    began: Instant,
    /// The newest question about the field. Older answers don't count.
    ticket: u64,
    target: Option<Target>,
    words: Option<Words>,
    answered: Instant,
    opened: Option<Instant>,
    picture: Option<Picture>,
    picture_sent: bool,
    /// Speech failed. The picture and the words so far still count.
    problem: Option<String>,
}

/// One dictation at a time, for every app.
pub struct Controller {
    /// Whether a key's release can be seen on this system.
    holds: bool,
    settings: VoiceSettings,
    speech_missing: bool,
    view: BarView,
    wave: Wave,
    clock: Instant,
    job: Option<Job>,
    /// F8 went down here: the field is noted before the screen freezes.
    pointed: Option<(u64, Option<Target>)>,
    /// The key ends this one with its next press, not when it goes up.
    tapped: Option<u64>,
    count: u64,
    recent: Vec<String>,
    /// What the result on screen holds, for another copy.
    held: Option<(String, Option<PathBuf>, bool)>,
    copying: Option<u64>,
    empty_until: Option<Instant>,
    in_call: bool,
    escape: bool,
}

impl Controller {
    pub fn new(holds: bool, now: Instant) -> Self {
        Self {
            holds,
            settings: VoiceSettings::default(),
            speech_missing: false,
            view: BarView::default(),
            wave: Wave::default(),
            clock: now,
            job: None,
            pointed: None,
            tapped: None,
            count: 0,
            recent: Vec::new(),
            held: None,
            copying: None,
            empty_until: None,
            in_call: false,
            escape: false,
        }
    }

    pub fn view(&self) -> &BarView {
        &self.view
    }

    pub fn wave(&self) -> &Wave {
        &self.wave
    }

    pub fn active(&self) -> bool {
        self.job.is_some()
    }

    /// A picture is being drawn on.
    pub fn showing(&self) -> bool {
        let picture = self.job.as_ref().and_then(|job| job.picture.as_ref());
        matches!(picture, Some(Picture::Drawing))
    }

    /// The screen is frozen, and the field from before is known. A window in
    /// front of it would hide which field that was.
    pub fn draws(&self) -> bool {
        self.showing() && self.job.as_ref().is_some_and(|job| job.target.is_some())
    }

    /// Something is on the clipboard until the person pastes it.
    pub fn waits_for_paste(&self) -> bool {
        self.view.copied && matches!(self.view.phase, BarPhase::Ready | BarPhase::Done)
    }

    /// Newest first.
    pub fn recent(&self) -> &[String] {
        &self.recent
    }

    /// The voice thread failed before, and this one goes on. An answer to the
    /// old one has a lower ticket, so it never counts here.
    pub fn go_on(&mut self, restarts: u64, recent: Vec<String>) {
        self.count = restarts << 32;
        self.recent = recent;
    }

    pub fn known(&mut self, state: &VoiceState) {
        self.settings = state.settings.clone();
        self.speech_missing = match state.settings.place {
            SpeechPlace::Computer => matches!(state.speech, SpeechState::Missing { .. }),
            SpeechPlace::Online => false,
        };
        // A dictation that is under way ends as it began.
        if self.job.is_none() {
            self.view.hold = self.holds && self.settings.press == Press::Hold;
        }
    }

    /// The keys as Settings writes them, and whether another app has them.
    pub fn keys(&mut self, keys: String, taken: bool) {
        self.view.keys = keys;
        self.view.taken = taken;
    }

    /// Others hear what the person says now.
    pub fn in_call(&mut self, on: bool) {
        self.in_call = on;
        if self.view.phase != BarPhase::Listening {
            self.view.in_call = on;
        }
    }

    fn ticket(&mut self) -> u64 {
        self.count += 1;
        self.count
    }

    pub fn press(&mut self, key: Hotkey, now: Instant, system: &mut dyn System) {
        match key {
            Hotkey::Task => system.quick_task(),
            Hotkey::Show => self.press_show(now, system),
            Hotkey::Talk if self.showing() => {}
            Hotkey::Talk if !self.active() && self.speech_missing => system.open(Page::Speech),
            Hotkey::Talk if self.view.hold => {
                let tapped = self.tapped.take();
                match &self.job {
                    Some(job) if tapped == Some(job.id) => self.stop(now, system),
                    Some(_) => {}
                    None => self.start(now, true, None, system),
                }
            }
            Hotkey::Talk => self.toggle(now, system),
        }
    }

    pub fn release(&mut self, key: Hotkey, now: Instant, system: &mut dyn System) {
        match key {
            Hotkey::Show => {
                let Some((ticket, target)) = self.pointed.take() else {
                    return;
                };
                if self.active() {
                    return;
                }
                self.start(now, false, Some((ticket, target)), system);
                system.freeze(ticket);
            }
            Hotkey::Talk => {
                let Some(job) = self.job.as_mut().filter(|job| job.held) else {
                    return;
                };
                job.held = false;
                if !cfg!(windows) && now.duration_since(job.began) < TAP {
                    self.tapped = Some(job.id);
                    self.view.hold = false;
                    return;
                }
                self.stop(now, system);
            }
            Hotkey::Task => {}
        }
    }

    fn press_show(&mut self, now: Instant, system: &mut dyn System) {
        if self.showing() {
            let Some(job) = &mut self.job else {
                return;
            };
            job.picture = Some(Picture::Finishing);
            let heard = job.words.is_some();
            system.take_picture(job.id);
            // The picture and the sentence end together.
            self.stop(now, system);
            if heard {
                self.busy("Saving screenshot…");
            }
            return;
        }
        if self.active() {
            return;
        }
        // The field is noted while the key is down, before anything of
        // Togle's comes to the front.
        let ticket = self.ticket();
        self.pointed = Some((ticket, None));
        system.note(ticket, true);
    }

    /// The button on the bar and the key that starts and ends with a press.
    pub fn toggle(&mut self, now: Instant, system: &mut dyn System) {
        match &self.job {
            Some(job) if job.step == Step::Listening => self.stop(now, system),
            // A second press while the words are on their way must not lose
            // them.
            Some(_) => {}
            None if self.speech_missing => system.open(Page::Speech),
            None => self.start(now, false, None, system),
        }
    }

    fn start(
        &mut self,
        now: Instant,
        held: bool,
        show: Option<(u64, Option<Target>)>,
        system: &mut dyn System,
    ) {
        let id = self.ticket();
        let picture = show.is_some();
        let (ticket, target) = match show {
            Some(show) => show,
            None => {
                let ticket = self.ticket();
                system.note(ticket, false);
                (ticket, None)
            }
        };
        system.host(VoiceCommand::Dictate { id, picture });
        self.tapped = None;
        self.held = None;
        self.copying = None;
        self.empty_until = None;
        self.wave = Wave::default();
        self.view = BarView {
            phase: BarPhase::Listening,
            keys: std::mem::take(&mut self.view.keys),
            taken: self.view.taken,
            hold: held,
            show: picture,
            in_call: self.in_call,
            destination: target
                .as_ref()
                .map(|target| target.label.clone())
                .unwrap_or_default(),
            ..BarView::default()
        };
        self.job = Some(Job {
            id,
            step: Step::Listening,
            held,
            began: now,
            ticket,
            target,
            words: None,
            answered: now,
            opened: None,
            picture: picture.then_some(Picture::Drawing),
            picture_sent: false,
            problem: None,
        });
        self.take_escape(true, system);
    }

    fn take_escape(&mut self, on: bool, system: &mut dyn System) {
        if self.escape != on {
            self.escape = on;
            system.escape(on);
        }
    }

    /// Ends the sentence. What was said is heard to its end.
    fn stop(&mut self, now: Instant, system: &mut dyn System) {
        let Some(id) = self
            .job
            .as_ref()
            .filter(|job| job.step == Step::Listening)
            .map(|job| job.id)
        else {
            return;
        };
        system.host(VoiceCommand::Finish { id });
        self.finishing(now, system);
    }

    fn finishing(&mut self, now: Instant, system: &mut dyn System) {
        let ticket = self.ticket();
        let hold = self.view.hold;
        let Some(job) = &mut self.job else {
            return;
        };
        job.step = Step::Finishing;
        job.held = false;
        job.answered = now;
        // With a held key the person may have moved to another field while
        // they spoke. The words go where the cursor is when they let go.
        if hold && job.picture.is_none() {
            job.ticket = ticket;
            job.target = None;
            system.note(ticket, false);
        }
        self.busy("Transcribing…");
    }

    fn busy(&mut self, message: &str) {
        self.view.phase = BarPhase::Busy;
        self.view.message = message.into();
    }

    /// Esc, and the cross on the bar.
    pub fn cancel(&mut self, system: &mut dyn System) {
        if let Some(job) = &self.job {
            // Words that are going in can't be called back.
            if matches!(job.step, Step::Entering | Step::EnteringPicture) {
                return;
            }
            system.host(VoiceCommand::Cancel { id: job.id });
            if job.picture.is_some() {
                system.drop_picture();
            }
        }
        self.rest(system);
    }

    /// There is nothing to draw on, so nobody listens either.
    pub fn no_screen(&mut self, system: &mut dyn System) {
        self.cancel(system);
        self.view.phase = BarPhase::Failed;
        self.view.message = "Togle couldn't take a picture of the screen.".into();
    }

    /// Nothing is going on and nothing waits.
    fn rest(&mut self, system: &mut dyn System) {
        self.job = None;
        self.pointed = None;
        self.tapped = None;
        self.held = None;
        self.copying = None;
        self.empty_until = None;
        self.view = BarView {
            keys: std::mem::take(&mut self.view.keys),
            taken: self.view.taken,
            hold: self.holds && self.settings.press == Press::Hold,
            in_call: self.in_call,
            ..BarView::default()
        };
        self.take_escape(false, system);
    }

    /// The person pasted the words that waited on the clipboard.
    pub fn pasted(&mut self, system: &mut dyn System) {
        if self.waits_for_paste() && !self.active() {
            self.rest(system);
        }
    }

    pub fn noted(&mut self, ticket: u64, target: Target, system: &mut dyn System) {
        if let Some((wanted, noted)) = &mut self.pointed
            && *wanted == ticket
        {
            *noted = Some(target);
            return;
        }
        let Some(job) = self.job.as_mut().filter(|job| job.ticket == ticket) else {
            return;
        };
        self.view.destination = target.label.clone();
        job.target = Some(target);
        self.proceed(system);
    }

    /// The host's newest word about the dictation.
    pub fn status(&mut self, status: DictationStatus, now: Instant, system: &mut dyn System) {
        let Some(job) = self.job.as_mut().filter(|job| job.id == status.id) else {
            return;
        };
        job.answered = now;
        if job.words.is_some() || job.problem.is_some() {
            return;
        }
        let listening = job.step == Step::Listening;
        match status.phase {
            DictationPhase::Opening => {}
            DictationPhase::Listening => {
                if !listening {
                    return;
                }
                if status.microphone.is_some() {
                    job.opened.get_or_insert(now);
                }
                self.view.microphone = status.microphone;
                self.view.muted = status.muted;
                let level = if status.muted {
                    0.
                } else {
                    f32::from(status.level) / 100.
                };
                let time = now.duration_since(self.clock).as_secs_f64();
                self.wave.push(level, time);
                if self.wave.heard {
                    self.view.quiet = false;
                }
            }
            DictationPhase::Hearing => {
                // It was long enough, or the host ended it.
                if listening && !self.showing() {
                    self.finishing(now, system);
                }
            }
            DictationPhase::CleaningUp => {
                if listening && !self.showing() {
                    self.finishing(now, system);
                }
                self.view.message = "Cleaning up your text…".into();
            }
            DictationPhase::Ready => {
                if listening && !self.showing() {
                    self.finishing(now, system);
                }
                let text = status.text.unwrap_or_default();
                let words = Words {
                    heard: status.heard.unwrap_or_else(|| text.clone()),
                    text,
                    note: status.as_heard,
                };
                if let Some(job) = &mut self.job {
                    job.words = Some(words);
                }
                self.proceed(system);
            }
            DictationPhase::Failed => {
                let problem = status.problem.unwrap_or_default();
                self.failed(problem, status.text.unwrap_or_default(), system);
            }
            DictationPhase::Gone => {
                self.failed(
                    "Dictation stopped. Try again.".into(),
                    String::new(),
                    system,
                );
            }
        }
    }

    /// The connection to the host is gone.
    pub fn lost(&mut self, problem: &str, system: &mut dyn System) {
        if self
            .job
            .as_ref()
            .is_some_and(|job| job.words.is_none() && job.problem.is_none())
        {
            self.failed(problem.into(), String::new(), system);
        }
    }

    fn failed(&mut self, problem: String, text: String, system: &mut dyn System) {
        self.remember(&text);
        let words = Words {
            heard: text.clone(),
            text: text.clone(),
            note: None,
        };
        // A finished picture is worth delivering without the words.
        if let Some(job) = &mut self.job
            && job.picture.is_some()
        {
            job.words = Some(words);
            job.problem = Some(problem.clone());
            self.view.phase = BarPhase::Failed;
            self.view.message = problem;
            self.view.text = text;
            self.proceed(system);
            return;
        }
        self.job = None;
        self.take_escape(false, system);
        self.view.phase = BarPhase::Failed;
        self.view.message = problem;
        self.held = (!text.is_empty()).then(|| (text.clone(), None, false));
        self.view.text = text;
    }

    /// The picture is saved, or None when that failed. Gives the file back
    /// when nobody waits for it any more.
    pub fn picture(
        &mut self,
        id: u64,
        file: Option<PathBuf>,
        system: &mut dyn System,
    ) -> Option<PathBuf> {
        let Some(job) = self
            .job
            .as_mut()
            .filter(|job| job.id == id && matches!(job.picture, Some(Picture::Finishing)))
        else {
            return file;
        };
        let Some(file) = file else {
            self.cancel(system);
            return None;
        };
        job.picture = Some(Picture::Saved(file));
        self.proceed(system);
        None
    }

    /// Delivers once the words, the field and the picture are there.
    fn proceed(&mut self, system: &mut dyn System) {
        let Some(job) = &mut self.job else {
            return;
        };
        let Some(words) = &job.words else {
            return;
        };
        if job.step != Step::Finishing && job.problem.is_none() {
            return;
        }
        let picture = match &job.picture {
            Some(Picture::Drawing | Picture::Finishing) => return,
            Some(Picture::Saved(file)) => Some(file.clone()),
            None => None,
        };
        let text = words.text.clone();
        if text.is_empty() && picture.is_none() {
            self.nothing_said(system);
            return;
        }
        let Some(target) = job.target.clone() else {
            self.busy("Finding your text box…");
            return;
        };
        let open = target.own || target.field.is_some();
        let (ticket, partial) = (job.ticket, job.problem.is_some() && !text.is_empty());
        if !text.is_empty() {
            self.remember(&text);
        }
        let Some(file) = picture else {
            if open {
                self.step(Step::Entering, "Entering text…", system);
                system.enter(ticket, &target, &text);
            } else {
                self.copy_result(system);
            }
            return;
        };
        // After a failure the person decides what to do with half a sentence.
        if open && !partial {
            self.step(Step::EnteringPicture, "Inserting screenshot…", system);
            system.enter_picture(ticket, &target, &file);
        } else {
            self.copy_result(system);
        }
    }

    fn step(&mut self, step: Step, message: &str, system: &mut dyn System) {
        if let Some(job) = &mut self.job {
            job.step = step;
        }
        self.busy(message);
        self.take_escape(false, system);
    }

    fn nothing_said(&mut self, system: &mut dyn System) {
        self.job = None;
        self.take_escape(false, system);
        self.view.phase = BarPhase::Ready;
        self.view.message = "No speech heard. Try again.".into();
        self.view.text.clear();
        self.empty_until = Some(Instant::now() + EMPTY);
    }

    fn remember(&mut self, text: &str) {
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        self.recent.retain(|old| old != text);
        self.recent.insert(0, text.to_owned());
        self.recent.truncate(RECENT);
    }

    pub fn entered(&mut self, ticket: u64, entered: Entered, system: &mut dyn System) {
        let Some(job) = self.job.as_mut().filter(|job| job.ticket == ticket) else {
            return;
        };
        let words = job.words.clone().unwrap_or_default();
        match (job.step, entered) {
            (Step::EnteringPicture, Entered::Yes(_)) if !words.text.is_empty() => {
                job.picture_sent = true;
                let target = job.target.clone().unwrap_or_default();
                self.step(Step::Entering, "Entering text…", system);
                system.enter(ticket, &target, &words.text);
            }
            (Step::EnteringPicture, Entered::Yes(_)) => {
                job.picture_sent = true;
                let message = match &job.problem {
                    Some(problem) => format!("Picture entered. {problem}"),
                    None => "Picture entered".into(),
                };
                self.done(message, system);
            }
            (Step::Entering, Entered::Yes(note)) => {
                let entered = if job.picture_sent {
                    "Screenshot and text entered"
                } else {
                    "Text entered"
                };
                let message = note.or(words.note).unwrap_or_else(|| entered.into());
                self.receipt(true, system);
                self.done(message, system);
            }
            (Step::Entering | Step::EnteringPicture, Entered::No(reason)) => {
                if let Some(target) = &mut job.target {
                    target.reason = Some(reason);
                }
                self.copy_result(system);
            }
            _ => {}
        }
    }

    fn done(&mut self, message: String, system: &mut dyn System) {
        self.job = None;
        self.take_escape(false, system);
        self.view.phase = BarPhase::Done;
        self.view.copied = false;
        self.view.message = message;
        self.view.text.clear();
    }

    /// No field took the words: they go to the clipboard once, and the bar
    /// keeps them.
    fn copy_result(&mut self, system: &mut dyn System) {
        let Some(job) = &mut self.job else {
            return;
        };
        job.step = Step::Copying;
        let terminal = job.target.as_ref().is_some_and(|target| target.terminal);
        let words = job.words.clone().unwrap_or_default();
        let text = if terminal {
            one_line(&words.text)
        } else {
            words.text
        };
        let file = match &job.picture {
            Some(Picture::Saved(file)) => Some(file.clone()),
            _ => None,
        };
        let ticket = job.ticket;
        self.busy(if file.is_some() {
            "Copying screenshot…"
        } else {
            "Preparing text…"
        });
        system.copy(ticket, &text, file.as_deref());
        self.held = Some((text, file, terminal));
    }

    pub fn copied(&mut self, ticket: u64, copied: bool, system: &mut dyn System) {
        if self.copying == Some(ticket) {
            self.copying = None;
            self.view.copying = false;
            self.view.copy_failed = !copied;
            if copied {
                self.view.phase = BarPhase::Done;
                self.view.copied = true;
                self.view.message = if self.held.as_ref().is_some_and(|held| held.1.is_some()) {
                    "Copied to clipboard.".into()
                } else {
                    format!("Copied. Press {PASTE} to paste.")
                };
            }
            return;
        }
        let Some(job) = self
            .job
            .as_ref()
            .filter(|job| job.ticket == ticket && job.step == Step::Copying)
        else {
            return;
        };
        let target = job.target.clone().unwrap_or_default();
        let picture = job.picture.is_some();
        let sent = job.picture_sent;
        let problem = job.problem.clone();
        let paste = format!("Press {PASTE} to paste.");
        self.view.message = if picture {
            let state = if copied {
                paste
            } else {
                "The clipboard is unavailable. Use Copy to try again.".into()
            };
            let sent = if sent {
                "The screenshot was already sent to the original field."
            } else {
                ""
            };
            join([sent.into(), problem.unwrap_or_default(), state])
        } else if copied {
            match (&target.copy, &target.reason) {
                (Some(why), _) => format!("Copied: {why} {paste}"),
                (None, Some(_)) if target.field.is_some() => {
                    format!("Check the original field before pasting. {paste}")
                }
                _ => paste,
            }
        } else if target.copy.is_some() {
            "That window runs as administrator, so Togle can't type there, and the clipboard didn't take the words. Copy them from here.".into()
        } else {
            "The clipboard didn't take the words. Copy them from here.".into()
        };
        // An administrator's window needs nothing more than the paste.
        let brief = copied && target.copy.is_some() && !picture;
        self.view.phase = if brief {
            BarPhase::Done
        } else {
            BarPhase::Ready
        };
        self.view.copied = copied;
        self.view.text = self
            .held
            .as_ref()
            .map(|held| held.0.clone())
            .unwrap_or_default();
        self.receipt(false, system);
        self.job = None;
        self.take_escape(false, system);
    }

    /// "Copy text" on the bar.
    pub fn copy_again(&mut self, system: &mut dyn System) {
        if self.active() || self.copying.is_some() {
            return;
        }
        let Some((text, file, _)) = self.held.clone() else {
            return;
        };
        let ticket = self.ticket();
        self.copying = Some(ticket);
        self.view.copying = true;
        self.view.copy_failed = false;
        system.copy(ticket, &text, file.as_deref());
    }

    /// The picture that waits with the words.
    pub fn held_picture(&self) -> Option<&Path> {
        self.held.as_ref()?.1.as_deref()
    }

    fn receipt(&mut self, entered: bool, system: &mut dyn System) {
        let Some(job) = &self.job else {
            return;
        };
        let words = job.words.clone().unwrap_or_default();
        if words.text.is_empty() {
            return;
        }
        let at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |time| time.as_secs() as i64);
        let destination = job
            .target
            .as_ref()
            .map(|target| target.label.clone())
            .unwrap_or_default();
        system.host(VoiceCommand::Delivered(Receipt {
            id: 0,
            at,
            heard: words.heard,
            text: words.text,
            destination,
            entered,
        }));
    }

    /// When `tick` has something to do next.
    pub fn next(&self) -> Option<Instant> {
        let quiet = self.job.as_ref().and_then(|job| {
            let open = job.step == Step::Listening && !self.wave.heard && !self.view.quiet;
            job.opened.filter(|_| open).map(|opened| opened + QUIET)
        });
        let host = self.job.as_ref().and_then(|job| {
            let waits = job.words.is_none() && job.problem.is_none();
            waits.then_some(job.answered + SILENT_HOST)
        });
        [quiet, host, self.empty_until].into_iter().flatten().min()
    }

    pub fn tick(&mut self, now: Instant, system: &mut dyn System) {
        if self.empty_until.is_some_and(|until| until <= now) {
            self.rest(system);
        }
        let Some(job) = &self.job else {
            return;
        };
        if job.words.is_none() && job.problem.is_none() && now >= job.answered + SILENT_HOST {
            system.host(VoiceCommand::Cancel { id: job.id });
            self.lost("Dictation took too long to answer. Try again.", system);
        } else if job.step == Step::Listening
            && !self.wave.heard
            && job.opened.is_some_and(|opened| now >= opened + QUIET)
        {
            self.view.quiet = true;
        }
    }
}

fn join<const N: usize>(parts: [String; N]) -> String {
    let parts = parts.into_iter().filter(|part| !part.is_empty());
    parts.collect::<Vec<_>>().join(" ")
}

/// A dictation as one line of a menu.
pub fn recent_label(text: &str) -> String {
    const LONGEST: usize = 48;
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= LONGEST {
        return flat;
    }
    let cut: String = flat.chars().take(LONGEST - 1).collect();
    format!("{}…", cut.trim_end())
}

#[cfg(test)]
mod tests {
    use super::super::field;
    use super::*;

    #[derive(Default)]
    struct Pretend {
        log: Vec<String>,
        ticket: u64,
    }

    impl Pretend {
        fn take(&mut self) -> String {
            std::mem::take(&mut self.log).join(" | ")
        }
    }

    impl System for Pretend {
        fn host(&mut self, command: VoiceCommand) {
            self.log.push(match command {
                VoiceCommand::Dictate { picture, .. } => format!("dictate {picture}"),
                VoiceCommand::Finish { .. } => "finish".into(),
                VoiceCommand::Cancel { .. } => "cancel".into(),
                VoiceCommand::Delivered(receipt) => format!(
                    "receipt {} → {} in {} {}",
                    receipt.heard, receipt.text, receipt.destination, receipt.entered
                ),
                other => format!("{other:?}"),
            });
        }
        fn note(&mut self, ticket: u64, picture: bool) {
            self.ticket = ticket;
            self.log.push(format!("note {picture}"));
        }
        fn enter(&mut self, ticket: u64, target: &Target, text: &str) {
            self.ticket = ticket;
            self.log.push(format!("enter {text} in {}", target.label));
        }
        fn enter_picture(&mut self, ticket: u64, _: &Target, file: &Path) {
            self.ticket = ticket;
            self.log.push(format!("enter picture {}", file.display()));
        }
        fn copy(&mut self, ticket: u64, text: &str, picture: Option<&Path>) {
            self.ticket = ticket;
            let picture = picture.map(|file| format!(" and {}", file.display()));
            self.log
                .push(format!("copy {text}{}", picture.unwrap_or_default()));
        }
        fn escape(&mut self, on: bool) {
            self.log.push(format!("esc {on}"));
        }
        fn open(&mut self, page: Page) {
            self.log.push(format!("open {page:?}"));
        }
        fn quick_task(&mut self) {
            self.log.push("quick task".into());
        }
        fn freeze(&mut self, _: u64) {
            self.log.push("freeze".into());
        }
        fn take_picture(&mut self, _: u64) {
            self.log.push("take picture".into());
        }
        fn drop_picture(&mut self) {
            self.log.push("drop picture".into());
        }
    }

    fn state(press: Press) -> VoiceState {
        VoiceState {
            settings: VoiceSettings {
                press,
                ..VoiceSettings::default()
            },
            vocabulary: Default::default(),
            speech: SpeechState::Asleep,
            online: None,
            editor: None,
            setup: None,
        }
    }

    struct Stage {
        controller: Controller,
        system: Pretend,
        now: Instant,
    }

    impl Stage {
        fn new(press: Press) -> Self {
            let now = Instant::now();
            let mut controller = Controller::new(true, now);
            controller.known(&state(press));
            Self {
                controller,
                system: Pretend::default(),
                now,
            }
        }

        fn later(&mut self, time: u64) {
            self.now += Duration::from_millis(time);
            self.controller.tick(self.now, &mut self.system);
        }

        fn picture(&mut self, file: Option<&Path>) -> Option<PathBuf> {
            let id = self.controller.job.as_ref().map_or(0, |job| job.id);
            let file = file.map(Path::to_owned);
            self.controller.picture(id, file, &mut self.system)
        }

        fn press(&mut self, key: Hotkey) -> String {
            self.controller.press(key, self.now, &mut self.system);
            self.system.take()
        }

        fn release(&mut self, key: Hotkey) -> String {
            self.controller.release(key, self.now, &mut self.system);
            self.system.take()
        }

        fn status(&mut self, phase: DictationPhase, text: &str) -> String {
            self.tell(DictationStatus {
                phase,
                microphone: Some("Desk microphone".into()),
                text: (!text.is_empty()).then(|| text.to_owned()),
                ..DictationStatus::gone(0)
            })
        }

        fn tell(&mut self, status: DictationStatus) -> String {
            let id = self.controller.job.as_ref().map_or(0, |job| job.id);
            let status = DictationStatus { id, ..status };
            self.controller.status(status, self.now, &mut self.system);
            self.system.take()
        }

        fn noted(&mut self, target: Target) -> String {
            let ticket = self.system.ticket;
            self.controller.noted(ticket, target, &mut self.system);
            self.system.take()
        }

        fn entered(&mut self, entered: Entered) -> String {
            let ticket = self.system.ticket;
            self.controller.entered(ticket, entered, &mut self.system);
            self.system.take()
        }

        fn copied(&mut self, copied: bool) -> String {
            let ticket = self.system.ticket;
            self.controller.copied(ticket, copied, &mut self.system);
            self.system.take()
        }

        fn shows(&self) -> (BarPhase, &str) {
            let view = self.controller.view();
            (view.phase, &view.message)
        }
    }

    fn notepad() -> Target {
        field::note(&field::fixture::Pretend::with(Default::default()), false)
    }

    fn hidden() -> Target {
        Target::unknown("Focus an editable text field before dictating.")
    }

    #[test]
    fn words_go_to_the_field_under_the_cursor_when_the_key_goes_up() {
        let mut stage = Stage::new(Press::Hold);
        assert_eq!(
            stage.press(Hotkey::Talk),
            "note false | dictate false | esc true"
        );
        assert_eq!(stage.shows().0, BarPhase::Listening);
        stage.noted(hidden());
        stage.status(DictationPhase::Listening, "");
        // A key that repeats does nothing.
        assert_eq!(stage.press(Hotkey::Talk), "");
        stage.later(900);
        // They moved to another field while they spoke: it is noted again.
        assert_eq!(stage.release(Hotkey::Talk), "finish | note false");
        assert_eq!(stage.shows(), (BarPhase::Busy, "Transcribing…"));
        assert_eq!(stage.status(DictationPhase::CleaningUp, "two boxes"), "");
        assert_eq!(stage.shows().1, "Cleaning up your text…");
        let ready = DictationStatus {
            phase: DictationPhase::Ready,
            text: Some("Two boxes.".into()),
            heard: Some("two boxes".into()),
            ..DictationStatus::gone(0)
        };
        assert_eq!(stage.tell(ready), "");
        assert_eq!(stage.shows().1, "Finding your text box…");
        assert_eq!(
            stage.noted(notepad()),
            "esc false | enter Two boxes. in notepad"
        );
        // Too late to call the words back.
        stage.controller.cancel(&mut stage.system);
        assert!(stage.controller.active());
        assert_eq!(
            stage.entered(Entered::Yes(None)),
            "receipt two boxes → Two boxes. in notepad true"
        );
        assert_eq!(stage.shows(), (BarPhase::Done, "Text entered"));
        assert_eq!(stage.controller.recent(), ["Two boxes."]);
        assert!(!stage.controller.active());
    }

    /// After a restart the settings come later than the first press.
    #[test]
    fn settings_that_arrive_during_a_dictation_keep_its_field() {
        let mut stage = Stage::new(Press::Hold);
        stage.controller.toggle(stage.now, &mut stage.system);
        stage.system.take();
        stage.noted(notepad());
        stage.controller.known(&state(Press::Hold));
        stage.controller.toggle(stage.now, &mut stage.system);
        assert_eq!(stage.system.take(), "finish");
        assert_eq!(
            stage.status(DictationPhase::Ready, "words"),
            "esc false | enter words in notepad"
        );
    }

    #[test]
    fn a_press_starts_and_the_next_one_ends_and_no_press_loses_words() {
        let mut stage = Stage::new(Press::Once);
        stage.press(Hotkey::Talk);
        assert_eq!(stage.release(Hotkey::Talk), "");
        stage.noted(notepad());
        // The field stays the one from the start.
        assert_eq!(stage.press(Hotkey::Talk), "finish");
        assert_eq!(stage.press(Hotkey::Talk), "");
        assert_eq!(stage.release(Hotkey::Talk), "");
        let asked = stage.status(DictationPhase::Ready, "words");
        assert_eq!(asked, "esc false | enter words in notepad");
        // Why the words were not cleaned up counts more than "Text entered".
        let mut stage = Stage::new(Press::Once);
        stage.press(Hotkey::Talk);
        stage.noted(notepad());
        stage.press(Hotkey::Talk);
        stage.tell(DictationStatus {
            phase: DictationPhase::Ready,
            text: Some("words".into()),
            as_heard: Some("Typed as heard: no internet connection.".into()),
            ..DictationStatus::gone(0)
        });
        stage.entered(Entered::Yes(None));
        assert_eq!(stage.shows().1, "Typed as heard: no internet connection.");
    }

    #[test]
    fn esc_cancels_and_a_late_answer_changes_nothing() {
        let mut stage = Stage::new(Press::Once);
        stage.press(Hotkey::Talk);
        let late = stage.controller.job.as_ref().unwrap().id;
        stage.controller.cancel(&mut stage.system);
        assert_eq!(stage.system.take(), "cancel | esc false");
        assert_eq!(stage.shows().0, BarPhase::Idle);
        let status = DictationStatus {
            phase: DictationPhase::Ready,
            text: Some("late words".into()),
            ..DictationStatus::gone(late)
        };
        stage
            .controller
            .status(status, stage.now, &mut stage.system);
        assert_eq!(stage.noted(notepad()), "");
        assert_eq!(stage.shows().0, BarPhase::Idle);
        assert!(stage.controller.recent().is_empty());
    }

    #[test]
    fn words_without_a_field_are_copied_and_stay_in_the_bar() {
        let mut stage = Stage::new(Press::Once);
        stage.press(Hotkey::Talk);
        stage.noted(hidden());
        stage.press(Hotkey::Talk);
        assert_eq!(stage.status(DictationPhase::Ready, "words"), "copy words");
        assert_eq!(
            stage.copied(true),
            "receipt words → words in Your text box false | esc false"
        );
        assert_eq!(
            stage.shows(),
            (BarPhase::Ready, format!("Press {PASTE} to paste.").as_str())
        );
        assert!(stage.controller.view().copied && stage.controller.waits_for_paste());
        assert_eq!(stage.controller.view().text, "words");
        stage.controller.pasted(&mut stage.system);
        assert_eq!(stage.shows().0, BarPhase::Idle);

        // The clipboard refuses: the bar keeps the words and copies again.
        stage.press(Hotkey::Talk);
        stage.noted(notepad());
        stage.press(Hotkey::Talk);
        stage.status(DictationPhase::Ready, "words");
        assert_eq!(stage.entered(Entered::No("It moved.".into())), "copy words");
        stage.copied(false);
        assert!(stage.shows().1.starts_with("The clipboard didn't take"));
        stage.controller.pasted(&mut stage.system);
        assert_eq!(stage.shows().0, BarPhase::Ready);
        stage.controller.copy_again(&mut stage.system);
        assert!(stage.controller.view().copying);
        assert!(stage.system.take().ends_with("copy words"));
        stage.copied(false);
        assert!(stage.controller.view().copy_failed);
        stage.controller.copy_again(&mut stage.system);
        stage.copied(true);
        assert_eq!(
            stage.shows(),
            (
                BarPhase::Done,
                format!("Copied. Press {PASTE} to paste.").as_str()
            )
        );
    }

    #[test]
    fn an_administrators_terminal_gets_one_line_to_paste() {
        let mut stage = Stage::new(Press::Once);
        stage.press(Hotkey::Talk);
        stage.noted(Target {
            label: "pwsh".into(),
            copy: Some("that window runs as administrator, so Togle can't type there.".into()),
            terminal: true,
            ..Target::default()
        });
        stage.press(Hotkey::Talk);
        let asked = stage.status(DictationPhase::Ready, "git status\ngit diff");
        assert_eq!(asked, "copy git status git diff");
        stage.copied(true);
        assert_eq!(stage.shows().0, BarPhase::Done);
        assert!(
            stage
                .shows()
                .1
                .starts_with("Copied: that window runs as administrator")
        );
    }

    #[test]
    fn silence_and_trouble_are_said_and_a_dead_host_does_not_hold_the_person() {
        let mut stage = Stage::new(Press::Once);
        stage.press(Hotkey::Talk);
        stage.status(DictationPhase::Listening, "");
        stage.later(4_100);
        assert!(stage.controller.view().quiet);
        let loud = DictationStatus {
            phase: DictationPhase::Listening,
            level: 60,
            microphone: Some("Desk microphone".into()),
            ..DictationStatus::gone(0)
        };
        stage.tell(loud);
        assert!(!stage.controller.view().quiet);
        stage.press(Hotkey::Talk);
        stage.status(DictationPhase::Ready, "");
        assert_eq!(
            stage.shows(),
            (BarPhase::Ready, "No speech heard. Try again.")
        );
        assert!(stage.controller.next().is_some());
        stage.now = Instant::now() + EMPTY + Duration::from_millis(10);
        stage.later(0);
        assert_eq!(stage.shows().0, BarPhase::Idle);

        stage.press(Hotkey::Talk);
        let failed = DictationStatus {
            phase: DictationPhase::Failed,
            text: Some("half a".into()),
            problem: Some("Microphone disconnected.".into()),
            ..DictationStatus::gone(0)
        };
        assert_eq!(stage.tell(failed), "esc false");
        assert_eq!(
            stage.shows(),
            (BarPhase::Failed, "Microphone disconnected.")
        );
        assert_eq!(stage.controller.view().text, "half a");
        assert_eq!(stage.controller.recent(), ["half a"]);

        stage.press(Hotkey::Talk);
        stage.later(10_100);
        assert!(!stage.controller.active());
        assert!(stage.shows().1.contains("took too long"));
    }

    #[test]
    fn a_press_without_speech_on_this_computer_opens_its_setup() {
        let mut stage = Stage::new(Press::Hold);
        stage.controller.speech_missing = true;
        assert_eq!(stage.press(Hotkey::Talk), "open Speech");
        assert_eq!(stage.release(Hotkey::Talk), "");
        assert!(!stage.controller.active());
        assert_eq!(stage.press(Hotkey::Task), "quick task");
    }

    #[test]
    fn a_picture_and_its_words_land_in_the_field_from_before() {
        let mut stage = Stage::new(Press::Hold);
        assert_eq!(stage.press(Hotkey::Show), "note true");
        assert_eq!(
            stage.release(Hotkey::Show),
            "dictate true | esc true | freeze"
        );
        assert!(stage.controller.showing() && !stage.controller.draws());
        // Only now may a window cover the field.
        stage.noted(notepad());
        assert!(stage.controller.draws());
        assert_eq!(stage.press(Hotkey::Talk), "");
        assert_eq!(stage.press(Hotkey::Show), "take picture | finish");
        assert!(!stage.controller.showing());
        assert_eq!(stage.press(Hotkey::Show), "");
        // The words are there first and wait for the picture.
        assert_eq!(stage.status(DictationPhase::Ready, "this one"), "");
        let file = PathBuf::from("show.png");
        assert_eq!(stage.picture(Some(&file)), None);
        assert_eq!(stage.system.take(), "esc false | enter picture show.png");
        assert_eq!(
            stage.entered(Entered::Yes(None)),
            "enter this one in notepad"
        );
        stage.entered(Entered::Yes(None));
        assert_eq!(
            stage.shows(),
            (BarPhase::Done, "Screenshot and text entered")
        );

        // Nothing was said: the picture still lands.
        stage.press(Hotkey::Show);
        stage.noted(notepad());
        stage.release(Hotkey::Show);
        stage.press(Hotkey::Show);
        assert_eq!(stage.picture(Some(&file)), None);
        assert_eq!(stage.system.take(), "");
        stage.status(DictationPhase::Ready, "");
        stage.entered(Entered::Yes(None));
        assert_eq!(stage.shows(), (BarPhase::Done, "Picture entered"));

        // Given up: nothing is said, copied or typed.
        stage.press(Hotkey::Show);
        stage.release(Hotkey::Show);
        stage.press(Hotkey::Show);
        stage.picture(None);
        assert_eq!(stage.system.take(), "cancel | drop picture | esc false");
        assert_eq!(stage.shows().0, BarPhase::Idle);
        // A picture that nobody waits for comes back, to be deleted.
        assert_eq!(stage.picture(Some(&file)), Some(file));
    }

    #[test]
    fn a_picture_survives_a_broken_microphone_and_a_field_that_closed() {
        let mut stage = Stage::new(Press::Hold);
        stage.press(Hotkey::Show);
        stage.noted(notepad());
        stage.release(Hotkey::Show);
        stage.tell(DictationStatus {
            phase: DictationPhase::Failed,
            problem: Some("No microphone was found.".into()),
            ..DictationStatus::gone(0)
        });
        // The person draws on.
        assert!(stage.controller.showing());
        let file = PathBuf::from("show.png");
        stage.press(Hotkey::Show);
        assert_eq!(stage.shows(), (BarPhase::Busy, "Saving screenshot…"));
        stage.picture(Some(&file));
        assert!(stage.system.take().ends_with("enter picture show.png"));
        stage.entered(Entered::Yes(None));
        assert_eq!(stage.shows().1, "Picture entered. No microphone was found.");

        stage.press(Hotkey::Show);
        stage.noted(notepad());
        stage.release(Hotkey::Show);
        stage.press(Hotkey::Show);
        stage.picture(Some(&file));
        stage.status(DictationPhase::Ready, "this one");
        stage.system.take();
        stage.entered(Entered::Yes(None));
        let asked = stage.entered(Entered::No("It closed.".into()));
        assert_eq!(asked, "copy this one and show.png");
        stage.copied(true);
        assert_eq!(
            stage.shows().1,
            format!(
                "The screenshot was already sent to the original field. Press {PASTE} to paste."
            )
        );
        assert_eq!(stage.controller.held_picture(), Some(Path::new("show.png")));
    }

    #[test]
    fn ten_dictations_stay_within_reach() {
        let mut controller = Controller::new(true, Instant::now());
        for number in 0..12 {
            controller.remember(&format!("line {number}"));
        }
        controller.remember("line 5");
        controller.remember("  ");
        assert_eq!(controller.recent().len(), 10);
        assert_eq!(controller.recent()[0], "line 5");
        assert_eq!(controller.recent()[1], "line 11");
        assert_eq!(recent_label("two\n  lines"), "two lines");
        assert_eq!(recent_label(&"word ".repeat(30)).chars().count(), 48);
    }
}
