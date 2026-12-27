//! The Inbox page: what someone opened there and what they write. The
//! modules below it make the page out of the reports and follow its presses.
use super::{
    ConnectionDraft, LetterKey, ServiceDestination, ServicePanel,
    found::{Found, Place},
};
use crate::launcher::refresh::{Errand, Line};
use chrono_tz::Tz;
use eframe::egui;
use paper::Paper;
use std::{
    collections::{BTreeMap, BTreeSet},
    time::{Duration, Instant},
};
use togle_native_host::Client;
use togle_native_terminal::{
    lend,
    pages::inbox::{InboxFields, Mailbox, show_inbox},
    theme::palette,
    view,
};
use togle_session::{AgentProfile, Service};

mod act;
mod agent;
mod asked;
mod connect;
mod elsewhere;
pub(crate) use elsewhere::{AgentDialog, Assign};
mod letter;
mod list;
mod paper;
mod reply;
mod talk;
#[cfg(test)]
mod tests;

/// What the page needs from the rest of the window.
#[derive(Clone, Copy)]
pub struct Around<'a> {
    /// The agents of this computer that can read a service.
    pub workers: &'a [&'a AgentProfile],
    pub folder: &'a str,
    /// The panel of Geni is open beside the page.
    pub geni: bool,
    /// Geni shows the coordinator of the Inbox.
    pub managing: bool,
    /// Geni has a conversation about the letter that is open.
    pub talked: bool,
}

pub(in crate::services) use asked::Asking;
pub(crate) use asked::{Asked, Offered};

/// What someone sees and writes in the Inbox of this window.
#[derive(Default)]
pub(super) struct Desk {
    mailbox: Mailbox,
    /// None shows all accounts.
    account: Option<String>,
    source: Option<Service>,
    /// The words of the search while it is open.
    search: Option<String>,
    open: Option<Kept>,
    /// The agent whose dialog lies over the settings.
    agent: Option<agent::Shown>,
    /// Someone opened it. The first letter of the list opens by itself, and
    /// then a newer one can take its place.
    chosen: bool,
    /// What is open has the room, where only it or the list fits.
    reading: bool,
    details: bool,
    papers: BTreeMap<LetterKey, Paper>,
    sheet: Option<Sheet>,
    note: Option<Note>,
    /// The letters that someone opened here, until their reports say so.
    seen: BTreeSet<LetterKey>,
    /// The letters whose computers heard that someone opened them.
    told_seen: BTreeSet<LetterKey>,
    /// What someone did to letters, until their computers report it.
    wishes: BTreeMap<LetterKey, Wish>,
    /// The marks that this computer has not taken yet, in their order.
    marked: Vec<(LetterKey, Change, Errand)>,
    marks: Line,
}

/// What someone wants a letter to be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::services) enum Change {
    Handled(bool),
    /// Waits until then, or not at all.
    Later(Option<i64>),
}

/// A mark that its computer does not report yet.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Wish {
    change: Change,
    /// When the request went out.
    told: Option<Instant>,
}

/// Who found a letter.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Home {
    Here(u64),
    /// Another computer, and the name of its agent.
    Paired(String, String),
}

/// A letter that someone opened. The next check can give it another key, and
/// then its home and its title still find it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Kept {
    key: LetterKey,
    home: Home,
    title: String,
}

impl Kept {
    fn of(found: &Found<'_>) -> Self {
        let home = match &found.place {
            Place::Here(job, ..) => Home::Here(job.id),
            Place::Paired(host, item) => Home::Paired(host.id.into(), item.source.clone()),
        };
        Self {
            key: found.key.clone(),
            home,
            title: found.title.into(),
        }
    }

    /// The same letter in the newest reports. One without a key of its own
    /// counts only when nothing else has its title.
    fn find<'a, 'f>(&self, found: &'a [Found<'f>]) -> Option<&'a Found<'f>> {
        let same = found.iter().find(|one| one.key == self.key);
        same.or_else(|| {
            let again = |one: &&Found<'_>| {
                let one = Self::of(one);
                one.title == self.title && one.home == self.home
            };
            let mut again = found.iter().filter(again);
            again.next().filter(|_| again.next().is_none())
        })
    }
}

/// A new email that someone writes.
#[derive(Clone, Debug, Default)]
struct Mail {
    /// The accounts that have email.
    accounts: Vec<String>,
    chosen: usize,
    to: String,
    subject: String,
    words: String,
}

/// What lies over the page.
enum Sheet {
    /// A reply before it leaves the page.
    Review(Kept),
    /// The same reply in a dialog of its own.
    Edit(Kept),
    Compose(Mail),
    /// A new email before it leaves the page.
    Sending(Mail),
    Snooze(Kept),
    /// A task from a letter, with its title.
    Task(Kept, String),
    Connect(ConnectionDraft),
}

impl Desk {
    /// The account and the source that the list shows alone.
    pub(super) fn filter(&self) -> (Option<String>, Option<togle_session::Service>) {
        (self.account.clone(), self.source)
    }
}

/// A few words about what just happened.
struct Note {
    words: String,
    offer: Option<(&'static str, Offer)>,
    since: Instant,
}

#[derive(Clone, Debug, PartialEq)]
enum Offer {
    /// Puts the reply back that was there before.
    Write(LetterKey, String),
    /// Makes a letter what it was before.
    Restore(LetterKey, Change),
    Task(u64),
}

impl Note {
    fn new(words: impl Into<String>) -> Self {
        Self {
            words: words.into(),
            offer: None,
            since: Instant::now(),
        }
    }

    fn offer(self, words: &'static str, offer: Offer) -> Self {
        Self {
            offer: Some((words, offer)),
            ..self
        }
    }

    fn left(&self) -> Duration {
        let stays = if self.offer.is_some() { 5600 } else { 2900 };
        Duration::from_millis(stays).saturating_sub(self.since.elapsed())
    }
}

impl Desk {
    pub fn has_input(&self) -> bool {
        self.writes() || self.saving()
    }

    /// Someone wrote something that is only here.
    pub(super) fn writes(&self) -> bool {
        let written = |mail: &Mail| {
            [&mail.to, &mail.subject, &mail.words]
                .iter()
                .any(|words| !words.trim().is_empty())
        };
        let form = match &self.sheet {
            Some(Sheet::Connect(_)) => true,
            Some(Sheet::Compose(mail) | Sheet::Sending(mail)) => written(mail),
            Some(Sheet::Task(kept, title)) => *title != kept.title,
            _ => false,
        };
        form || self.papers.values().any(Paper::has_input)
    }

    /// A mark that its computer does not have yet.
    pub(super) fn saving(&self) -> bool {
        let waits = self.wishes.values().any(|wish| wish.told.is_none());
        waits || !self.marked.is_empty()
    }

    /// A few words over the page.
    pub fn say(&mut self, words: String) {
        self.note = Some(Note::new(words));
    }

    /// Opens the form for one more agent.
    pub fn connect(&mut self, service: Service) {
        self.sheet = Some(Sheet::Connect(ConnectionDraft::new(service)));
    }

    /// The same with the agent that someone chose.
    fn connect_with(&mut self, profile: String) {
        let draft = ConnectionDraft::new(Service::Email);
        self.sheet = Some(Sheet::Connect(ConnectionDraft { profile, ..draft }));
    }

    /// Someone opened this letter in this window.
    pub fn has_seen(&self, key: &LetterKey) -> bool {
        self.seen.contains(key)
    }

    /// What someone just did to a letter that its report does not have yet.
    pub fn wished(&self, key: &LetterKey) -> Option<Change> {
        self.wishes.get(key).map(|wish| wish.change)
    }

    /// Lets go of what belongs to agents that are gone.
    pub fn keep(&mut self, exists: impl Fn(u64) -> bool) {
        let gone = matches!(&self.open, Some(kept) if matches!(kept.home, Home::Here(job) if !exists(job)));
        if gone {
            self.leave();
            self.reading = false;
        }
        let lives = |key: &LetterKey| {
            let job = key.0.split('/').next().and_then(|job| job.parse().ok());
            job.is_none_or(&exists)
        };
        self.papers.retain(|key, _| lives(key));
        self.wishes.retain(|key, _| lives(key));
        let sheet = match &self.sheet {
            Some(
                Sheet::Review(kept)
                | Sheet::Edit(kept)
                | Sheet::Snooze(kept)
                | Sheet::Task(kept, _),
            ) => match kept.home {
                Home::Here(job) => exists(job),
                Home::Paired(..) => true,
            },
            _ => true,
        };
        if !sheet {
            self.sheet = None;
        }
    }
}

impl ServicePanel {
    /// The letter that someone has in front of them. A narrow window shows
    /// the list until someone opens one.
    pub(super) fn in_front<'a, 'f>(
        &self,
        narrow: bool,
        found: &'a [Found<'f>],
    ) -> Option<&'a Found<'f>> {
        match &self.desk.open {
            Some(kept) if !narrow || self.desk.reading => kept.find(found),
            _ => None,
        }
    }

    pub fn show_inbox(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
        around: Around<'_>,
    ) -> Option<ServiceDestination> {
        self.read(ctx, client, Duration::from_secs(1));
        self.follow(ctx, client);
        self.find_wanted();
        let mut next = if self.starts() {
            self.show_start(ctx, around)
        } else {
            self.show_page(ctx, client, around)
        };
        next = self.show_sheet(ctx, client, around).or(next);
        next = self.show_status(ctx, client, around.workers).or(next);
        self.show_note(ctx).or(next)
    }

    fn show_page(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
        around: Around<'_>,
    ) -> Option<ServiceDestination> {
        let p = palette(&ctx.style().visuals);
        let window = list::Window {
            size: ctx.content_rect().size(),
            narrow: view::narrow(ctx),
            geni: around.geni,
            managing: around.managing,
            talked: around.talked,
            talks: client.supports_inbox_discussion(),
            notes: client.supports_inbox_notes(),
        };
        let shown = self.shown(p, window);
        let key = self.desk.open.as_ref().map(|kept| kept.key.clone());
        // It stays there as well, so a frame that fails loses no words.
        let paper = key.as_ref().and_then(|key| self.desk.papers.get(key));
        let mut paper = paper.cloned().unwrap_or_default();
        let before = paper.reply.clone();
        let mut search = self.desk.search.clone().unwrap_or_default();
        let actions = view::page(ctx, |ui| {
            let fields = InboxFields {
                search: &mut search,
                reply: &mut paper.reply,
            };
            show_inbox(ui, ui.max_rect(), &shown.page, fields)
        });
        if paper.reply != before {
            paper.typed();
            self.desk.chosen = true;
        }
        if let Some(key) = key {
            match paper.is_blank() {
                true => self.desk.papers.remove(&key),
                false => self.desk.papers.insert(key, paper),
            };
        }
        if let Some(words) = &mut self.desk.search
            && *words != search
        {
            *words = search;
            self.relist();
            ctx.request_repaint();
        }
        let mut next = None;
        for action in actions {
            next = self.act(ctx, client, &shown, action).or(next);
            ctx.request_repaint();
        }
        next
    }

    /// Words at the bottom of the window. A read that failed says so until
    /// one works again.
    fn show_note(&mut self, ctx: &egui::Context) -> Option<ServiceDestination> {
        enum Said {
            Dismiss,
            Take(Offer),
        }
        let narrow = view::narrow(ctx);
        let trouble = self.error.as_ref().or(self.group.error.as_ref());
        // A dialog says itself what went wrong.
        let dialog = self.desk.sheet.is_some() || self.status.is_some();
        if let Some(words) = trouble.filter(|_| !dialog) {
            let seen = view::toast(ctx, narrow, words, None, Said::Dismiss);
            if !seen.actions.is_empty() {
                self.error = None;
                self.group.error = None;
            }
            return None;
        }
        if let Some(note) = &self.desk.note {
            let left = note.left();
            if left.is_zero() {
                self.desk.note = None;
                ctx.request_repaint();
                return None;
            }
            ctx.request_repaint_after(left);
            let offer = note.offer.clone();
            let offer = offer.map(|(words, offer)| (words, Said::Take(offer)));
            let mut seen = view::toast(ctx, narrow, &note.words, offer, Said::Dismiss);
            let said = seen.actions.pop()?;
            self.desk.note = None;
            ctx.request_repaint();
            match said {
                Said::Dismiss => {}
                Said::Take(Offer::Task(task)) => return Some(ServiceDestination::Task(task)),
                Said::Take(Offer::Restore(key, change)) => self.restore(ctx, key, change),
                Said::Take(Offer::Write(key, words)) => {
                    let paper = self.desk.papers.entry(key).or_default();
                    paper.writing = true;
                    paper.reply = words;
                    paper.typed();
                }
            }
        } else if self.offline {
            let words = "Could not read your agents. Trying again.";
            view::toast(ctx, narrow, words, None, Said::Dismiss);
        }
        None
    }

    /// The letter that is open on the page.
    pub(crate) fn open_letter_key(&self) -> Option<&LetterKey> {
        self.desk.open.as_ref().map(|kept| &kept.key)
    }

    fn show_sheet(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
        around: Around<'_>,
    ) -> Option<ServiceDestination> {
        let mut next = None;
        lend::open(
            self,
            |panel| &mut panel.desk.sheet,
            |panel, sheet| {
                match sheet {
                    Sheet::Connect(draft) => {
                        let (stays, to) = panel.show_connect(ctx, client, draft, around);
                        next = to;
                        return stays;
                    }
                    Sheet::Review(kept) => panel.show_review(ctx, kept.clone(), around.workers),
                    Sheet::Edit(kept) => panel.show_edit(ctx, kept.clone()),
                    Sheet::Compose(mail) => panel.show_compose(ctx, mail.clone()),
                    Sheet::Sending(mail) => panel.show_sending(ctx, mail.clone()),
                    Sheet::Snooze(kept) => panel.show_snooze(ctx, kept.clone()),
                    Sheet::Task(kept, title) => {
                        panel.show_task(ctx, client, kept.clone(), title.clone());
                    }
                }
                // Each of these has put the next sheet in its place.
                false
            },
        );
        next
    }

    /// The time zone of the reports.
    pub(super) fn zone(&self) -> Tz {
        self.today().0
    }
}
