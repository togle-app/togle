//! What an agent waits for a person to decide, and the switch that says yes
//! for them. Claude Code posts its requests to Togle (hook.rs). Codex and
//! Hermes show approvals on the screen (screen.rs). Codex can also leave
//! asynchronous questions in the running turn while the editor stays open.
mod claude;
mod danger;
mod hook;
#[cfg(feature = "reach-setup")]
mod remote;
mod screen;
#[cfg(test)]
mod tests;

use super::{Journal, State, prompt::Prompt};
use anyhow::{Context, Result, ensure};
pub(super) use hook::Address;
#[cfg(feature = "reach-setup")]
pub(crate) use remote::Lease;
pub(super) use screen::Shown;
use serde_json::Value;
use std::{
    path::Path,
    sync::{Arc, Condvar, Mutex, MutexGuard},
    time::{Duration, Instant},
};
use togle_session::{
    ChatRequest, Frame, Prompt as Asked, Provider, Yolo, codex_questions::Pending,
};

/// How long an answer may take to reach the agent. What still stands on the
/// screen after that can be answered again.
const TAKES: Duration = Duration::from_secs(4);
/// The agent goes on without the answer. Its next prompt can follow at once.
const GOES: Duration = Duration::from_secs(1);
/// The same until Claude Code draws a prompt that was left to it.
const DRAWS: Duration = Duration::from_secs(3);
/// A window that shows a terminal asks for its screen more often than this.
const VIEWED: Duration = Duration::from_secs(1);
const CHANGED: &str = "That permission request changed or was answered. Check the current request.";
const YOLO_CHANGED: &str =
    "The session’s YOLO setting changed or is unavailable. Check the session and try again.";
const YOLO_STOPPED: &str = "Continue this session before enabling YOLO.";

enum Ask {
    /// The hook of Claude Code waits for the answer.
    Posted(Box<claude::Request>),
    Shown(Shown),
}

struct Open {
    id: u64,
    ask: Ask,
    /// What Claude Code gets.
    answer: Option<Value>,
    /// When a key was pressed for it.
    pressed: Option<Instant>,
    /// Its prompt was on the screen.
    seen: bool,
    /// Since when the prompt is gone from there.
    gone: Option<Instant>,
}

impl Open {
    fn new(id: u64, ask: Ask) -> Self {
        Self {
            id,
            ask,
            answer: None,
            pressed: None,
            seen: false,
            gone: None,
        }
    }

    /// Claude Code draws the prompt for a helper only after Togle left it to
    /// the terminal. A prompt on the screen is another one.
    fn apart(&self) -> bool {
        matches!(&self.ask, Ask::Posted(request) if request.helper)
    }

    fn answered(&self) -> bool {
        self.answer.is_some() || self.pressed.is_some_and(|at| at.elapsed() < TAKES)
    }

    /// What a card shows. None if only the terminal shows all of it.
    fn prompt(&self, folder: &Path) -> Option<Asked> {
        match &self.ask {
            Ask::Posted(request) => request.prompt.clone(),
            Ask::Shown(shown) => shown
                .request
                .clone()
                .map(|(command, details)| Asked::Command {
                    command,
                    folder: folder.display().to_string(),
                    approve: true,
                    deny: true,
                    details,
                }),
        }
    }

    fn has_card(&self) -> bool {
        match &self.ask {
            Ask::Posted(request) => request.prompt.is_some(),
            Ask::Shown(shown) => shown.request.is_some(),
        }
    }

    /// Whether it still waits. Once its prompt has left the screen, someone
    /// answered it there.
    fn asks(&self) -> bool {
        self.has_card() && !self.answered() && self.gone.is_none()
    }
}

struct CodexQuestion {
    id: u64,
    item: Pending,
    /// The PTY accepted an answer. Never retry while the rollout catches up.
    sent: bool,
}

struct Book {
    /// The number that was given last.
    last: u64,
    open: Vec<Open>,
    questions: Vec<CodexQuestion>,
    /// The number of a prompt that only the terminal can answer.
    other: Option<u64>,
    /// A prompt is on the screen.
    waits: bool,
    /// When the last answer went to the agent.
    answered: Option<Instant>,
    /// When someone had the terminal in view last.
    viewed: Option<Instant>,
    /// When a request was left to the terminal that has not drawn it yet.
    left: Option<Instant>,
    yolo: Yolo,
    #[cfg(feature = "reach-setup")]
    lease: Option<Arc<Lease>>,
    /// The session ended. Nothing may be allowed any more.
    over: bool,
}

impl Book {
    fn unanswered(&self) -> impl Iterator<Item = &CodexQuestion> {
        self.questions.iter().filter(|item| !item.sent)
    }

    fn next(&mut self) -> u64 {
        self.last = self.last.saturating_add(1);
        self.last
    }

    fn number(&mut self) -> u64 {
        self.other.take().unwrap_or_else(|| self.next())
    }

    fn draws(&self) -> bool {
        self.left.is_some_and(|at| at.elapsed() < DRAWS)
    }

    fn switch(&mut self, enabled: bool) {
        #[cfg(feature = "reach-setup")]
        if let Some(lease) = self.lease.take() {
            lease.sustain(false);
        }
        self.yolo.enabled = enabled;
        self.yolo.version = self.yolo.version.wrapping_add(1);
    }

    /// Whether YOLO is on now. A paired device has to stay for it.
    fn yolo(&mut self) -> bool {
        #[cfg(feature = "reach-setup")]
        if self.lease.as_ref().is_some_and(|lease| !lease.valid()) {
            self.switch(false);
        }
        self.yolo.enabled && !self.over
    }

    /// Says yes to what already waits. Prompts on the screen get their key
    /// when it is read again.
    fn approve(&mut self) {
        for open in &mut self.open {
            if let Ask::Posted(request) = &open.ask
                && request.eligible
                && open.answer.is_none()
            {
                open.answer = Some(request.decide(true, false));
                self.answered = Some(Instant::now());
            }
        }
    }

    /// Requests that were answered in the terminal go.
    fn tidy(&mut self) {
        self.open.retain(|open| {
            open.answer.is_some() || open.gone.is_none_or(|since| since.elapsed() < GOES)
        });
    }

    fn find(&mut self, id: u64) -> Result<&mut Open> {
        self.tidy();
        let open = self.open.iter_mut().find(|open| open.id == id);
        open.filter(|open| open.asks()).context(CHANGED)
    }
}

/// The requests of one session.
pub(super) struct Requests {
    book: Mutex<Book>,
    changed: Condvar,
}

impl Requests {
    /// `last` is the number of its last request. Without a way to hear or to
    /// answer the agent, there is no YOLO.
    pub fn new(last: u64, available: bool) -> Self {
        // A window that knew the session before must read the setting again.
        let mut version = [0u8; 4];
        let _ = getrandom::fill(&mut version);
        Self {
            book: Mutex::new(Book {
                last,
                open: Vec::new(),
                questions: Vec::new(),
                other: None,
                waits: false,
                answered: None,
                viewed: None,
                left: None,
                yolo: Yolo {
                    enabled: false,
                    version: u32::from_be_bytes(version).into(),
                    available,
                },
                #[cfg(feature = "reach-setup")]
                lease: None,
                over: false,
            }),
            changed: Condvar::new(),
        }
    }

    fn book(&self) -> MutexGuard<'_, Book> {
        self.book.lock().unwrap()
    }

    /// Keep the same card number across screen redraws, unrelated work and
    /// replies to other questions in the same call.
    pub(super) fn codex(&self, pending: &[Pending]) -> u64 {
        let mut book = self.book();
        if !book.over {
            book.questions.retain(|q| pending.contains(&q.item));
            for item in pending {
                if !book.questions.iter().any(|q| &q.item == item) {
                    let id = book.next();
                    book.questions.push(CodexQuestion {
                        id,
                        item: item.clone(),
                        sent: false,
                    });
                }
            }
        }
        book.last
    }

    pub(super) fn question(&self, id: u64) -> Option<Pending> {
        self.book()
            .unanswered()
            .find(|q| q.id == id)
            .map(|q| q.item.clone())
    }

    pub(super) fn sent(&self, id: u64) {
        if let Some(question) = self.book().questions.iter_mut().find(|q| q.id == id) {
            question.sent = true;
        }
    }

    pub(super) fn has_questions(&self) -> bool {
        self.book().unanswered().next().is_some()
    }

    /// Waits for the answer to a request that Claude Code posted. None leaves
    /// it to the prompt in the terminal.
    fn wait(&self, request: claude::Request, left: impl Fn() -> bool) -> Option<Value> {
        let mut book = self.book();
        if request.eligible && book.yolo() {
            book.answered = Some(Instant::now());
            return Some(request.decide(true, false));
        }
        if book.over || request.prompt.is_none() {
            return None;
        }
        let apart = request.helper;
        let id = if apart { book.next() } else { book.number() };
        let mut open = Open::new(id, Ask::Posted(Box::new(request)));
        // Its prompt may be there first.
        open.seen = book.waits && !apart;
        book.open.push(open);
        loop {
            book.tidy();
            let place = book.open.iter().position(|open| open.id == id)?;
            let answered = book.open[place].answer.is_some();
            // Whoever looks at the terminal would wait there for nothing.
            let there = apart && book.viewed.is_some_and(|at| at.elapsed() < VIEWED);
            if !answered && there {
                book.left = Some(Instant::now());
                book.other.get_or_insert(id);
            }
            if answered || there || left() {
                return book.open.remove(place).answer;
            }
            let pause = Duration::from_millis(250);
            book = self.changed.wait_timeout(book, pause).unwrap().0;
        }
    }

    /// Someone looks at the terminal.
    pub fn viewed(&self) {
        let mut book = self.book();
        book.viewed = Some(Instant::now());
        if book.open.iter().any(Open::apart) {
            self.changed.notify_all();
        }
    }

    /// The agent does something else now, or its screen changed. Returns the
    /// number of the last request.
    pub fn look(&self, status: Prompt, shown: Option<Shown>) -> u64 {
        let mut book = self.book();
        if status != Prompt::Unknown {
            book.waits = status == Prompt::Waiting;
        }
        match status {
            Prompt::Waiting => {
                book.left = None;
                for open in book.open.iter_mut().filter(|open| !open.apart()) {
                    open.seen = true;
                    open.gone = None;
                }
                let same = |open: &Open| matches!((&open.ask, &shown), (Ask::Shown(old), Some(new)) if old == new);
                if !book.open.iter().any(same) {
                    book.open.retain(|open| matches!(open.ask, Ask::Posted(_)));
                    if let Some(shown) = shown {
                        let id = book.number();
                        book.open.push(Open::new(id, Ask::Shown(shown)));
                    }
                }
                let settles = book.answered.is_some_and(|at| at.elapsed() < TAKES);
                let own = book.open.iter().any(|open| !open.apart());
                if !own && !settles && book.other.is_none() {
                    let id = book.number();
                    book.other = Some(id);
                }
            }
            Prompt::Working | Prompt::Ready | Prompt::Typed => {
                if !book.draws() {
                    book.other = None;
                }
                book.open.retain_mut(|open| {
                    if open.seen && !open.apart() {
                        open.gone.get_or_insert_with(Instant::now);
                    }
                    matches!(open.ask, Ask::Posted(_))
                });
            }
            Prompt::Unknown => {}
        }
        book.last
    }

    /// What a person sees of it: a request takes the place of its prompt, and
    /// an answer needs a moment to reach the screen.
    pub fn status(&self, screen: Prompt) -> Prompt {
        let mut book = self.book();
        book.tidy();
        if book.over {
            screen
        } else if book.open.iter().any(Open::asks)
            || book.draws()
            || book.unanswered().next().is_some()
        {
            Prompt::Waiting
        } else if screen == Prompt::Waiting && book.answered.is_some_and(|at| at.elapsed() < TAKES)
        {
            Prompt::Working
        } else {
            screen
        }
    }

    pub fn asks(&self) -> bool {
        self.status(Prompt::Unknown) == Prompt::Waiting
    }

    /// The requests that have a card, oldest first.
    pub fn pending(&self, folder: &Path) -> Vec<ChatRequest> {
        let mut book = self.book();
        book.tidy();
        let open = book.open.iter().filter(|open| open.asks());
        let shown = open.filter_map(|open| {
            Some(ChatRequest {
                id: open.id,
                prompt: open.prompt(folder)?,
            })
        });
        shown
            .chain(book.unanswered().map(|q| ChatRequest {
                id: q.id,
                prompt: Asked::Questions {
                    questions: vec![q.item.question()],
                },
            }))
            .collect()
    }

    /// The number that a notice about it carries, and whether it is a
    /// question.
    pub fn notice(&self) -> (u64, bool) {
        let mut book = self.book();
        let open = book.open.iter().find(|open| open.asks());
        let open = open.or_else(|| book.open.iter().find(|open| !open.answered()));
        if let Some(open) = open {
            let question = matches!(&open.ask, Ask::Posted(request)
                if matches!(request.prompt, Some(Asked::Questions { .. })));
            return (open.id, question);
        }
        if let Some(q) = book.unanswered().next() {
            return (q.id, true);
        }
        let id = book.number();
        book.other = Some(id);
        (id, false)
    }

    /// Returns the key for a prompt on the screen.
    fn decide(&self, id: u64, allow: bool, always: bool) -> Result<Option<u8>> {
        const ONCE: &str = "This one can only be allowed once.";
        let mut book = self.book();
        let open = book.find(id)?;
        match &open.ask {
            Ask::Posted(request) => {
                let Some(Asked::Command { details, .. }) = &request.prompt else {
                    anyhow::bail!(CHANGED);
                };
                ensure!(!always || details.always.is_some(), ONCE);
                open.answer = Some(request.decide(allow, always));
            }
            Ask::Shown(shown) => {
                ensure!(!always, ONCE);
                return Ok(Some(if allow { shown.allow } else { shown.deny }));
            }
        }
        book.answered = Some(Instant::now());
        self.changed.notify_all();
        Ok(None)
    }

    fn answer(&self, id: u64, answers: &[(String, String)]) -> Result<()> {
        let mut book = self.book();
        let open = book.find(id)?;
        let Ask::Posted(request) = &open.ask else {
            anyhow::bail!(CHANGED);
        };
        let Some(Asked::Questions { questions }) = &request.prompt else {
            anyhow::bail!(CHANGED);
        };
        let given = |id: &str| {
            let mut rows = answers.iter().filter(|(question, _)| question == id);
            rows.any(|(_, words)| !words.trim().is_empty() && words.len() <= 16_000)
        };
        ensure!(
            questions.iter().all(|question| given(&question.id)),
            "Answer every question first."
        );
        open.answer = Some(request.reply(answers));
        book.answered = Some(Instant::now());
        self.changed.notify_all();
        Ok(())
    }

    /// The key that YOLO presses on this screen.
    fn automatic(&self) -> Option<u8> {
        let mut book = self.book();
        if !book.yolo() {
            return None;
        }
        book.open.iter().find_map(|open| match &open.ask {
            Ask::Shown(shown) if !open.answered() => Some(shown.allow),
            _ => None,
        })
    }

    /// The agent got a key for the prompt on its screen.
    fn pressed(&self) {
        let mut book = self.book();
        let now = Some(Instant::now());
        book.answered = now;
        for open in &mut book.open {
            if matches!(open.ask, Ask::Shown(_)) {
                open.pressed = now;
            }
        }
    }

    pub fn yolo(&self) -> Yolo {
        let mut book = self.book();
        book.yolo();
        Yolo {
            available: book.yolo.available && !book.over,
            ..book.yolo
        }
    }

    fn set_yolo(&self, enabled: bool, version: u64) -> Result<()> {
        let mut book = self.book();
        let on = book.yolo();
        ensure!(!book.over, YOLO_STOPPED);
        ensure!(
            book.yolo.available && book.yolo.version == version,
            YOLO_CHANGED
        );
        if on != enabled {
            book.switch(enabled);
        }
        if enabled {
            book.approve();
            self.changed.notify_all();
        }
        Ok(())
    }

    pub fn end_yolo(&self) {
        let mut book = self.book();
        if book.yolo.enabled {
            book.switch(false);
        }
    }

    /// The session ended. What still waits gets no answer.
    pub fn close(&self) {
        self.end_yolo();
        let mut book = self.book();
        book.over = true;
        book.open.clear();
        book.questions.clear();
        book.other = None;
        book.left = None;
        self.changed.notify_all();
    }

    #[cfg(test)]
    pub fn age(&self, by: Duration) {
        let mut book = self.book();
        let earlier = |at: &mut Option<Instant>| *at = at.and_then(|at| at.checked_sub(by));
        earlier(&mut book.answered);
        earlier(&mut book.viewed);
        earlier(&mut book.left);
        for open in &mut book.open {
            earlier(&mut open.pressed);
            earlier(&mut open.gone);
        }
    }
}

/// How Togle hears what one agent asks.
pub(super) struct Hearing {
    pub requests: Arc<Requests>,
    pub address: Option<Address>,
}

impl Hearing {
    /// An attached CLI has already loaded its own hook configuration.
    pub fn terminal_only(last: u64) -> Self {
        Self {
            requests: Arc::new(Requests::new(last, false)),
            address: None,
        }
    }

    /// `root` is Togle's own folder, and `last` the number of the last request
    /// of this session. Without an address, Claude Code asks in its terminal
    /// only.
    pub fn open(root: &Path, provider: Provider, folder: &Path, last: u64) -> Self {
        let requests = Arc::new(Requests::new(last, true));
        if provider != Provider::Claude {
            return Self {
                requests,
                address: None,
            };
        }
        match Address::open(root, folder, &requests) {
            Ok(address) => Self {
                requests,
                address: Some(address),
            },
            Err(_) => Self::terminal_only(last),
        }
    }

    pub fn arguments(&self) -> Vec<String> {
        let address = self.address.as_ref();
        address.map_or_else(Vec::new, |address| address.arguments().to_vec())
    }
}

/// The approval that this agent shows on its screen.
pub(super) fn shown(frame: &Frame, provider: Provider) -> Option<Shown> {
    screen::read(frame, provider)
}

impl State {
    pub(super) fn confirm_question(&mut self, id: u64) -> Result<()> {
        let item = self.requests.question(id).context(CHANGED)?;
        ensure!(
            self.status == Prompt::Working
                && self.shown.is_none()
                && self.archive.resume.is_some()
                && self.evidence.still_asks(&item),
            "That Codex question changed or was already answered."
        );
        Ok(())
    }

    /// YOLO answers the prompt on the screen that was just read.
    pub(super) fn answer_for_person(&self, port: &super::AgentPort, revision: u64) {
        if self.observed == Some(revision)
            && let Some(key) = self.requests.automatic()
            && port.paste_if_current(revision, vec![key]).unwrap_or(false)
        {
            self.requests.pressed();
        }
    }
}

impl Journal {
    #[cfg(feature = "reach-setup")]
    pub fn pending(&self) -> Vec<ChatRequest> {
        self.requests.pending(&self.session.folder)
    }

    pub fn decide(&self, request: u64, allow: bool, always: bool) -> Result<()> {
        let mut state = self.state.lock().unwrap();
        let (revision, _) = state.status(&self.port);
        let Some(key) = state.requests.decide(request, allow, always)? else {
            return Ok(());
        };
        ensure!(state.observed == Some(revision), CHANGED);
        ensure!(
            self.port.paste_if_current(revision, vec![key])?,
            "The terminal is busy. Try again."
        );
        state.requests.pressed();
        Ok(())
    }

    pub fn answer(&self, request: u64, answers: &[(String, String)]) -> Result<()> {
        if self
            .session
            .cli
            .as_ref()
            .is_some_and(|cli| cli.provider == Provider::Codex)
        {
            let mut state = self.state.lock().unwrap();
            state.status(&self.port);
            let item = state.requests.question(request).context(CHANGED)?;
            let [(id, answer)] = answers else {
                anyhow::bail!("Answer one question at a time.")
            };
            ensure!(id == &item.id(), CHANGED);
            ensure!(
                togle_session::QuestionAnswer::valid_text(answer),
                "Enter a valid answer first."
            );
            self.answer_codex(&mut state, request, item.reply(answer))?;
            state.requests.sent(request);
            state.follow.now();
            return Ok(());
        }
        self.requests.answer(request, answers)
    }

    pub fn set_yolo(&self, enabled: bool, version: u64) -> Result<()> {
        self.requests.set_yolo(enabled, version)?;
        let mut state = self.state.lock().unwrap();
        state.status(&self.port);
        Ok(())
    }

    /// Someone looks at its terminal now. Never waits for the agent.
    pub fn viewed(&self) {
        self.requests.viewed();
    }
}
