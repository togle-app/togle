//! The Inbox of every computer in the group on a phone. The list and one
//! message take turns. The conversation about a message, its reply and its
//! marks stay on the computer of the message.
#[path = "inbox/agent.rs"]
mod agent;
#[path = "inbox/data.rs"]
mod data;
pub(super) use data::your_turn;
#[path = "inbox/sheets.rs"]
mod sheets;
#[path = "inbox/talk.rs"]
mod talk;

use super::{DRAFT_LIMIT, checks::Check, meetings::Offered, projects::Sharing, task_list::Origin};
use eframe::egui;
use serde::{Deserialize, Serialize};
use std::{
    cmp::Reverse,
    collections::BTreeMap,
    time::{Duration, Instant},
};
use togle_native_terminal::{
    lend,
    pages::{
        accounts::scope::Recipient,
        inbox::{
            self as page, Card, CardAction, InboxAction, InboxFields, Mailbox, TimesAction,
            asks_for,
        },
    },
    ui::{
        assistant::setup,
        group::{InboxList, PairedInbox},
    },
    view,
};
use togle_session::{
    DeviceInboxRequest, DeviceInboxResult, InboxAccess, InboxCommand, InboxDiscussion, InboxRole,
    REPLY_LIMIT, Service,
    group_reports::{Page, ProjectInboxItem},
    planner::MeetingRequest,
};

/// A reply goes to the computer of its message once someone rests this long.
const RESTS: Duration = Duration::from_millis(1500);
/// It goes out this often without an answer. Every second time only looks what
/// its computer has.
const TRIES: u8 = 6;
/// The bytes that all replies may take in the vault. The drafts of the chats
/// are in the same record.
const ROOM: usize = 256 * 1024;

pub(super) enum Effect {
    /// Shows the shared connections in the settings.
    Connections,
    /// Opens Ask Geni with a question that someone can change.
    Setup(setup::Suggestion),
    /// Opens Ask Geni and asks this.
    Ask(String),
    /// Shows when the sources were checked.
    Status,
    /// Opens Ask Geni.
    Geni,
    /// Opens Ask Geni on the whole Inbox.
    Manage,
    /// Opens the agents of the Inbox there, below "Manage Inbox" or not.
    Agents(bool),
    /// The same with the controls of the agent that this ticket names.
    Controls(String, bool),
    /// The conversations and the settings of Geni.
    Sessions,
    Settings,
    Message(String, DeviceInboxRequest),
    /// Opens the form of a new task that comes from a message.
    MakeTask(Box<Origin>),
    /// Opens a task of a computer.
    OpenTask(String, u64),
    /// Something on the card of a letter that asks for a meeting.
    Meeting {
        host: String,
        subject: String,
        request: MeetingRequest,
        action: TimesAction,
    },
    /// Opens the form of a new meeting about a letter with this subject.
    FindTime(String),
}

/// The card that the Calendar makes for a letter of a computer, by its id and
/// its name.
pub(super) type Offer<'a> = dyn Fn((&str, &str), &MeetingRequest) -> Option<Offered> + 'a;

/// What the rest of the phone knows about the messages.
pub(super) struct Around<'a> {
    /// The reports are current, and nothing else is on its way.
    pub ready: bool,
    pub shared: Sharing,
    pub offer_setup: bool,
    pub offer: &'a Offer<'a>,
    /// A computer lets this phone put meetings into its calendar.
    pub plans: bool,
    /// Whether this computer shares this task with the phone.
    pub has_task: &'a dyn Fn(&str, u64) -> bool,
    /// "Geni", or the name that someone gave it.
    pub name: &'a str,
    /// The agent whose conversation is open, while its computer shares it.
    pub agent: Option<&'a Recipient>,
}

#[derive(Default)]
pub(super) struct Inbox {
    talk: PairedInbox,
    mailbox: Mailbox,
    search: Option<String>,
    account: Option<String>,
    source: Option<Service>,
    /// The message on the screen, by its key.
    open: Option<String>,
    details: bool,
    /// What someone writes, for each message.
    papers: Papers,
    /// The message whose reply went out last, by its key, and where to.
    asked: Option<(String, String, InboxAccess)>,
    /// Geni's conversation about the message is on the screen.
    conversation: bool,
    /// The conversation with an agent is.
    agent: Option<agent::Open>,
    /// The end of the conversation when it was last drawn: its channel, the
    /// time of the last turn, and whether an answer was on its way.
    revealed: Option<(String, Option<i64>, bool)>,
    sheet: Option<sheets::Sheet>,
    /// A new email that someone wrote and put away.
    mail: Option<sheets::Mail>,
    /// What just happened, such as a copied reply.
    note: Option<String>,
    /// The last mark that moved a message.
    moved: Option<Moved>,
    /// Someone put Geni's wording in the place of their own.
    replaced: Option<Replaced>,
}

/// The words that made room for Geni's wording, which someone can take back.
struct Replaced {
    /// The key of the message.
    key: String,
    before: String,
    after: String,
}

/// A mark that moved a message, which someone can take back.
struct Moved {
    host: String,
    /// The name of its conversation, when its service has one.
    id: Option<String>,
    /// As it was before the mark. A mark makes another version.
    access: InboxAccess,
    words: String,
    back: Back,
    /// The computer of the message made the mark.
    done: bool,
    /// When someone asked to take it back.
    undo: Option<Instant>,
}

/// The mark that a message had before.
#[derive(Clone, Copy)]
enum Back {
    Handled(bool),
    Later(Option<i64>),
}

impl Back {
    fn command(self, revision: String) -> InboxCommand {
        match self {
            Self::Handled(handled) => InboxCommand::SetHandled { revision, handled },
            Self::Later(until) => InboxCommand::Snooze { revision, until },
        }
    }
}

/// What someone writes, by the key of its message.
pub(super) type Papers = BTreeMap<String, Paper>;

/// What someone writes about one message. The vault has it as well until the
/// computer of the message does.
#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub(super) struct Paper {
    reply: String,
    /// What the computer of the message has, and its version.
    saved: String,
    version: Option<u64>,
    /// The last text that went to it, until it says what it has.
    sent: Option<String>,
    /// What another device made of the reply while someone wrote here.
    other: Option<String>,
    /// When someone wrote last, in milliseconds.
    at: u64,
    #[serde(skip)]
    open: bool,
    /// When something went to its computer that has no answer yet.
    #[serde(skip)]
    out: Option<Instant>,
    /// How often something went out for the same text.
    #[serde(skip)]
    tries: u8,
    /// Its computer keeps text in the draft that this phone may not see.
    #[serde(skip)]
    locked: bool,
    #[serde(skip)]
    typed: Option<Instant>,
    /// The drafts that were there when someone asked for one.
    #[serde(skip)]
    drafting: Option<usize>,
    /// What Geni wrote while the box had words. Only a press puts it there.
    #[serde(skip)]
    suggested: Option<String>,
    /// The vault has an older state of it.
    #[serde(skip)]
    changed: bool,
}

impl Paper {
    /// Its computer has another text, or did not say yet what it has.
    fn unsaved(&self) -> bool {
        self.sent.is_some() || self.reply.trim() != self.saved.trim()
    }

    /// The bytes of all its texts.
    fn size(&self) -> usize {
        let others = [&self.sent, &self.other].into_iter().flatten();
        let others: usize = others.map(String::len).sum();
        self.reply.len() + self.saved.len() + others
    }

    /// Someone changed the text in the box.
    fn typed(&mut self) {
        self.hurry();
        self.typed = Some(Instant::now());
        self.at = super::now().unwrap_or_default();
        self.changed = true;
    }

    /// The text goes out next, also after tries that failed.
    fn hurry(&mut self) {
        self.typed = None;
        self.out = None;
        self.tries = 0;
    }

    /// The text still goes to its computer by itself.
    fn waits(&self) -> bool {
        let free = self.other.is_none() && !self.locked && !self.too_long();
        free && self.unsaved() && self.tries < TRIES
    }

    /// Nothing is on its way, or its answer got lost.
    fn idle(&self) -> bool {
        self.out.is_none_or(|at| at.elapsed() > 4 * RESTS)
    }

    /// What its computer gets now. Only at an open message someone may still
    /// write.
    fn next(&mut self, open: bool) -> Option<InboxCommand> {
        let writes = |at: Instant| open && at.elapsed() < RESTS;
        if !self.waits() || !self.idle() || self.typed.is_some_and(writes) {
            return None;
        }
        self.typed = None;
        self.tries += 1;
        self.out = Some(Instant::now());
        // Without an answer, the text before may be there or not. The next one
        // needs the version that is there now.
        let known = self.version.filter(|_| self.sent.is_none());
        let Some(version) = known else {
            return Some(InboxCommand::Read);
        };
        let text = self.reply.trim().to_owned();
        self.sent = Some(text.clone());
        Some(InboxCommand::Write { version, text })
    }

    /// The last try failed as well. True only once.
    fn gives_up(&mut self) -> bool {
        let last = self.tries == TRIES && self.idle() && self.unsaved();
        self.tries += u8::from(last);
        last
    }

    /// The computer of the message says what it has now.
    fn answered(&mut self, view: &InboxDiscussion) {
        self.follow(view);
        self.out = None;
        self.changed |= self.sent.take().is_some();
        if view.note.is_none() {
            // This computer keeps no replies.
            self.tries = self.tries.max(TRIES);
        }
    }

    /// Only this phone has the text, because it is too long to share.
    fn too_long(&self) -> bool {
        self.reply.trim().chars().count() > REPLY_LIMIT
    }

    /// Takes what the computer of the message has. What someone wrote here and
    /// it does not have yet stays.
    fn follow(&mut self, view: &InboxDiscussion) {
        self.locked = view.note.as_ref().is_some_and(|note| note.locked);
        if let Some(note) = &view.note
            && self.version != Some(note.version)
        {
            // The text from this phone, or the one from before it.
            let known = self.sent.as_ref() == Some(&note.reply) || self.saved == note.reply;
            if !self.unsaved() {
                self.reply.clone_from(&note.reply);
            } else {
                if !known && note.reply.trim() != self.reply.trim() {
                    self.other = Some(note.reply.clone());
                }
                self.changed = true;
            }
            self.version = Some(note.version);
            self.saved.clone_from(&note.reply);
        }
        let Some(before) = self.drafting else {
            return;
        };
        let mut drafts = drafts(view);
        if drafts.clone().count() > before {
            let words = drafts.next_back().unwrap_or_default();
            self.open = true;
            self.drafting = None;
            if self.reply.trim().is_empty() {
                self.reply = words.to_owned();
                self.typed();
            } else if self.reply.trim() != words.trim() {
                self.suggested = Some(words.to_owned());
            }
        } else if view.notice.is_some() && !view.waiting {
            self.drafting = None;
        }
    }
}

fn drafts(view: &InboxDiscussion) -> impl DoubleEndedIterator<Item = &str> + Clone {
    let turns = view.turns.iter();
    let drafts = turns.filter(|turn| turn.role == InboxRole::Draft);
    drafts.map(|turn| turn.text.as_str())
}

impl Inbox {
    pub fn selected(&self) -> Option<(&str, &InboxAccess)> {
        self.talk.selected()
    }

    /// A message or a conversation is on the screen in place of the list.
    pub fn reading(&self) -> bool {
        self.open.is_some() || self.talks()
    }

    /// A conversation is on the screen, which takes all of it.
    pub fn talks(&self) -> bool {
        self.conversation || self.agent.is_some()
    }

    /// Goes back from a conversation to its message, or to the list.
    fn leave_talk(&mut self) {
        self.conversation = false;
        self.agent = None;
        self.revealed = None;
    }

    /// Opens the conversation with the agent of a shared source. `manage` says
    /// that someone chose it below "Manage Inbox".
    pub fn open_agent(&mut self, host: &str, access: &InboxAccess, manage: bool) {
        self.leave();
        self.talk.select(host, access);
        self.agent = Some(agent::Open {
            host: host.to_owned(),
            access: access.clone(),
            manage,
            before: false,
        });
    }

    /// The agent whose conversation is open.
    pub fn agent(&self) -> Option<(&str, &InboxAccess)> {
        let open = self.agent.as_ref()?;
        Some((&open.host, &open.access))
    }

    /// Says over a conversation what just happened.
    fn show_note(&mut self, ctx: &egui::Context) {
        if let Some(words) = &self.note {
            let seen = view::passing(ctx, true, words, None, || ());
            if !seen.actions.is_empty() {
                self.note = None;
            }
        }
    }

    pub fn cancel_pending(&mut self) {
        self.talk.cancel_pending();
    }

    /// Opens the message that another page points to.
    pub fn open_letter(&mut self, host: &str, access: &InboxAccess) {
        self.close();
        self.open = Some(data::exact(host, access));
    }

    /// Opens the letter that asked for a meeting.
    pub fn open_request(&mut self, report: &InboxList<'_>, host: &str, request: &str) {
        let mut rows = report.items.iter().filter(|row| row.host.id == host);
        let asks = |row: &&data::Item<'_>| {
            row.data
                .meeting
                .as_ref()
                .is_some_and(|one| one.id == request)
        };
        self.close();
        match rows.find(asks) {
            Some(row) => self.open = Some(data::key(row)),
            None => self.note = Some("The message is no longer in the Inbox".to_owned()),
        }
    }

    /// Goes back to the list. What someone wrote stays with its message.
    pub fn close(&mut self) {
        self.talk.close();
        self.leave();
    }

    /// The app lost the front. A new email stays open, because someone may
    /// look up an address in another app.
    pub fn away(&mut self) {
        let mail = self.sheet.take_if(|sheet| sheet.mail().is_some());
        self.close();
        self.sheet = mail;
    }

    fn leave(&mut self) {
        self.open = None;
        self.details = false;
        self.leave_talk();
        if let Some(mail) = self.sheet.take().as_ref().and_then(sheets::Sheet::mail) {
            self.put_away(mail.clone());
        }
    }

    /// Keeps a new email for the next time that someone writes one.
    fn put_away(&mut self, mail: sheets::Mail) {
        self.mail = Some(mail).filter(sheets::Mail::written);
    }

    #[cfg(any(target_os = "android", test))]
    pub fn has_input(&self) -> bool {
        let open = self.sheet.as_ref().and_then(sheets::Sheet::mail);
        let mail = self.mail.is_some() || open.is_some_and(sheets::Mail::written);
        mail || self.talk.has_input() || self.papers.values().any(|paper| paper.changed)
    }

    /// The Inbox with what this phone kept from the last time.
    pub fn restore(papers: Papers, listed: impl Fn(&str) -> bool) -> Self {
        let mut inbox = Self {
            papers,
            ..Self::default()
        };
        inbox.keep(listed);
        inbox
    }

    /// Forgets the computers that are not in the group any more. True when
    /// someone wrote about a message there.
    pub fn keep(&mut self, listed: impl Fn(&str) -> bool) -> bool {
        if self.selected().is_some_and(|(host, _)| !listed(host)) {
            self.close();
        }
        self.talk.keep(&listed);
        self.moved.take_if(|one| !listed(&one.host));
        let before = self.papers.len();
        self.papers.retain(|key, _| listed(data::host(key)));
        self.papers.len() != before
    }

    /// The replies that their computers do not have yet, for the vault. It has
    /// room for the newest ones.
    pub fn unsaved(&self) -> Papers {
        let papers = self.papers.iter().filter(|(_, paper)| paper.unsaved());
        let mut papers: Vec<_> = papers.collect();
        papers.sort_by_key(|(_, paper)| Reverse(paper.at));
        let mut room = ROOM;
        let papers = papers.into_iter().filter(|(_, paper)| {
            let left = room.checked_sub(paper.size());
            room = left.unwrap_or(room);
            left.is_some()
        });
        let papers = papers.take(DRAFT_LIMIT);
        papers
            .map(|(key, paper)| (key.clone(), paper.clone()))
            .collect()
    }

    /// The vault needs [`unsaved`](Self::unsaved) again. True only once.
    pub fn changed(&mut self) -> bool {
        let mut changed = false;
        for paper in self.papers.values_mut() {
            changed |= std::mem::take(&mut paper.changed);
        }
        changed
    }

    /// A reply still goes to its computer by itself.
    pub fn waits(&self) -> bool {
        self.papers.values().any(Paper::waits)
    }

    /// The next request for a reply that its computer does not have. Only the
    /// newest report knows the way to a message.
    pub fn next_reply(&mut self, report: &InboxList<'_>) -> Option<(String, DeviceInboxRequest)> {
        let mut papers = self.papers.iter_mut();
        if papers.any(|(key, paper)| self.open.as_ref() != Some(key) && paper.gives_up()) {
            self.note = Some("Draft kept on this phone.".to_owned());
        }
        // An open conversation is read first. It says whether the draft
        // changed on another device.
        let reads = self.talk.selected().is_some() && self.talk.view().is_none();
        if reads || !self.waits() {
            return None;
        }
        let rows = report.items.iter();
        let rows = rows.filter_map(|row| Some((data::key(row), row, row.data.access.as_ref()?)));
        let mut rows: Vec<_> = rows.collect();
        // Someone waits at the open one.
        rows.sort_by_key(|(key, ..)| self.open.as_ref() != Some(key));
        rows.into_iter().find_map(|(key, row, access)| {
            let open = self.open.as_ref() == Some(&key);
            let command = self.papers.get_mut(&key)?.next(open)?;
            let host = row.host.id.to_owned();
            let access = access.clone();
            self.asked = Some((key, host.clone(), access.clone()));
            Some((host, DeviceInboxRequest { access, command }))
        })
    }

    /// Nobody waits for the answer to this request. It goes out again later.
    pub fn is_quiet(&self, host: &str, request: &DeviceInboxRequest) -> bool {
        let open = self.selected() == Some((host, &request.access));
        !self.talk.waits() && (!open || matches!(request.command, InboxCommand::Read))
    }

    pub fn receive(
        &mut self,
        host: &str,
        request: DeviceInboxRequest,
        result: DeviceInboxResult,
    ) -> Result<bool, &'static str> {
        let moved = matches!(
            request.command,
            InboxCommand::SetHandled { .. } | InboxCommand::Snooze { .. }
        );
        let shown = self.selected() == Some((host, &request.access));
        let key = self.open.clone().filter(|_| shown).or_else(|| {
            let asked = self.asked.as_ref();
            let asked = asked.filter(|(_, to, access)| to == host && *access == request.access);
            asked.map(|(key, ..)| key.clone())
        });
        let mut refused = false;
        if let Some(paper) = key.and_then(|key| self.papers.get_mut(&key)) {
            match &result {
                // A part from before knows nothing about the reply.
                DeviceInboxResult::Discussion(_)
                    if matches!(request.command, InboxCommand::Earlier { .. }) => {}
                DeviceInboxResult::Discussion(view) => paper.answered(view),
                // The next report may name another version of the message.
                DeviceInboxResult::Denied | DeviceInboxResult::Unavailable => refused = true,
            }
        }
        let changed = self.talk.receive(host, request, result)? || refused;
        // A message that moved is not on the screen anymore.
        if moved && self.talk.selected().is_none() {
            self.leave();
            if let Some(one) = &mut self.moved {
                one.done = true;
            }
        }
        Ok(changed)
    }

    /// Remembers how the message was, before a mark moves it.
    fn moves(&mut self, item: &ProjectInboxItem, handles: bool, words: String) {
        let Some((host, access)) = self.talk.selected() else {
            return;
        };
        let back = if item.handled {
            Back::Handled(true)
        } else if data::snoozed(item) {
            Back::Later(item.snoozed)
        } else if handles {
            Back::Handled(false)
        } else {
            Back::Later(None)
        };
        self.moved = Some(Moved {
            host: host.to_owned(),
            id: item.id.clone(),
            access: access.clone(),
            words,
            back,
            done: false,
            undo: None,
        });
    }

    /// Opens the conversation of a moved message again and puts its mark back.
    fn take_back_mark(&mut self, report: &InboxList<'_>) {
        let Some(one) = &self.moved else {
            return;
        };
        let Some(asked) = one.undo else {
            return;
        };
        if self.open.is_some() {
            self.moved = None;
            return;
        }
        let mut rows = report.items.iter().filter(|row| row.host.id == one.host);
        let row = rows.find(|row| data::same(row, one.id.as_deref(), &one.access));
        let Some(access) = row.and_then(|row| row.data.access.as_ref()) else {
            self.moved = None;
            self.note = Some("The message is no longer in the Inbox".to_owned());
            return;
        };
        // Its computer refuses the version from before the mark. The next
        // report has the new one.
        if *access == one.access && asked.elapsed() < 4 * RESTS {
            return;
        }
        if self.talk.selected() != Some((one.host.as_str(), access)) {
            self.talk.select(&one.host, access);
        } else if let Some(view) = self.talk.view()
            && !self.talk.waits()
        {
            let command = one.back.command(view.revision.clone());
            self.talk.tell(command);
            self.moved = None;
        }
    }

    /// Puts Geni's wording in the place of the reply, or drops it.
    fn suggestion(&mut self, replace: bool) {
        let Some(key) = self.open.clone() else {
            return;
        };
        let Some(paper) = self.papers.get_mut(&key) else {
            return;
        };
        if let Some(words) = paper.suggested.take().filter(|_| replace) {
            let before = std::mem::replace(&mut paper.reply, words.clone());
            paper.typed();
            self.replaced = Some(Replaced {
                key,
                before,
                after: words,
            });
        }
    }

    /// Ends the offer to take the last wording back. With `undo` the words
    /// from before return, unless someone changed the reply since.
    fn put_back(&mut self, undo: bool) {
        if let Some(one) = self.replaced.take().filter(|_| undo)
            && let Some(paper) = self.papers.get_mut(&one.key)
            && paper.reply == one.after
        {
            paper.reply = one.before;
            paper.typed();
        }
    }

    /// The reply of the message on the screen.
    fn paper(&mut self) -> Option<&mut Paper> {
        let key = self.open.clone()?;
        Some(self.papers.entry(key).or_default())
    }

    /// Lets the reply go out without a rest.
    fn save(&mut self, key: &str) {
        if let Some(paper) = self.papers.get_mut(key) {
            paper.hurry();
        }
    }

    /// Someone wants this for the message on the screen. Its reply goes out
    /// before that.
    fn tell(&mut self, command: InboxCommand) {
        if let Some(key) = self.open.clone() {
            self.save(&key);
        }
        self.talk.tell(command);
    }
}

pub(super) fn show(
    inbox: &mut Inbox,
    ui: &mut egui::Ui,
    report: &InboxList<'_>,
    checks: &[Check<'_>],
    around: &Around<'_>,
) -> Option<Effect> {
    let ctx = ui.ctx().clone();
    let ready = around.ready;
    if inbox.agent.is_some() {
        return agent::show(inbox, ui, report, around);
    }
    if inbox.conversation {
        return talk::show(inbox, ui, report, around);
    }
    if inbox.open.is_some() && togle_native_terminal::ui::take_back(&ctx) {
        let key = inbox.open.clone().unwrap_or_default();
        inbox.save(&key);
        inbox.leave();
    }
    let mut shown = data::shown(inbox, ui, report, checks, around);
    // The meeting that a letter asks for takes the place of the summary's
    // card, and the summary stands above it.
    if let Some(row) = shown.open
        && let Some(request) = &row.data.meeting
        && let page::Detail::Message(message) = &mut shown.page.detail
        && !matches!(message.card, Some(Card::Unavailable(_)))
        && let Some(offered) = (around.offer)((row.host.id, row.host.name), request)
    {
        message.text = vec![row.data.next.clone()];
        // The bar at the top has the task when the card has no place for it.
        if let Some(Card::Said(said)) = message.card.replace(Card::Times(offered.times)) {
            message.task = message.task.take().or(said.task);
        }
    }
    let rect = ui.available_rect_before_wrap();
    ui.allocate_rect(rect, egui::Sense::hover());
    // A letter that someone typed also counts when the page fails after it.
    let before = inbox.paper().map(|paper| paper.reply.clone());
    let actions = lend::taken(
        inbox,
        before,
        |inbox, _| {
            let mut no_search = String::new();
            let mut no_reply = String::new();
            let reply = match &inbox.open {
                Some(key) => &mut inbox.papers.entry(key.clone()).or_default().reply,
                None => &mut no_reply,
            };
            let fields = InboxFields {
                search: inbox.search.as_mut().unwrap_or(&mut no_search),
                reply,
            };
            page::show_inbox(ui, rect, &shown.page, fields)
        },
        |inbox, before| {
            if let Some((paper, before)) = inbox.paper().zip(before)
                && paper.reply != before
            {
                paper.typed();
            }
        },
    );
    let mut effect = None;
    for action in actions {
        ctx.request_repaint();
        effect = act(inbox, &ctx, &shown, action).or(effect);
    }
    sheets::show(inbox, &ctx, &shown);
    if let Some(one) = inbox
        .moved
        .as_mut()
        .filter(|one| one.done && one.undo.is_none())
    {
        let seen = view::passing(&ctx, true, &one.words, Some(("Undo", true)), || false);
        match seen.actions.first() {
            Some(true) => {
                one.undo = Some(Instant::now());
                ctx.request_repaint();
            }
            Some(false) => inbox.moved = None,
            None => {}
        }
    } else if let Some(words) = &inbox.note {
        let seen = view::passing(&ctx, true, words, None, || ());
        if !seen.actions.is_empty() {
            inbox.note = None;
        }
    } else if inbox.replaced.is_some() {
        let seen = view::passing(&ctx, true, "Draft added", Some(("Undo", true)), || false);
        if let Some(undo) = seen.actions.first() {
            inbox.put_back(*undo);
            ctx.request_repaint();
        }
    }
    effect.or_else(|| follow(inbox, &ctx, report, ready))
}

/// Sends the replies that rest and asks the computer of the message for what
/// is next.
fn follow(
    inbox: &mut Inbox,
    ctx: &egui::Context,
    report: &InboxList<'_>,
    ready: bool,
) -> Option<Effect> {
    if ready && let Some((host, request)) = inbox.next_reply(report) {
        return Some(Effect::Message(host, request));
    }
    if let Some(key) = &inbox.open {
        let paper = inbox.papers.get(key);
        let typed = paper.and_then(|paper| paper.typed);
        if let Some(left) = typed.and_then(|at| RESTS.checked_sub(at.elapsed())) {
            ctx.request_repaint_after(left);
        }
        // What someone did to the message comes after its reply.
        let first = paper.is_some_and(|paper| paper.version.is_some() && paper.waits());
        if first && inbox.talk.waits() {
            inbox.talk.hold();
            ctx.request_repaint_after(Duration::from_millis(250));
            return None;
        }
    } else if inbox.moved.as_ref().is_some_and(|one| one.undo.is_some()) {
        inbox.take_back_mark(report);
        ctx.request_repaint_after(RESTS);
    } else if !inbox.talks() && !inbox.talk.waits() && inbox.talk.selected().is_some() {
        inbox.talk.close();
    }
    match inbox.talk.poll(ctx, ready) {
        Ok(request) => request.map(|(host, request)| Effect::Message(host, request)),
        Err(words) => {
            inbox.note = Some(words.to_owned());
            None
        }
    }
}

fn act(
    inbox: &mut Inbox,
    ctx: &egui::Context,
    shown: &data::Shown<'_>,
    action: InboxAction,
) -> Option<Effect> {
    let view = inbox.talk.view();
    let revision = view.map(|view| view.revision.clone());
    let handled = shown.open.is_some_and(|row| row.data.handled);
    let key = inbox.open.clone();
    let save = |inbox: &mut Inbox| {
        if let Some(key) = &key {
            inbox.save(key);
        }
    };
    match action {
        InboxAction::Open(next) => {
            save(inbox);
            inbox.leave();
            inbox.open = Some(next);
        }
        InboxAction::Back => {
            save(inbox);
            inbox.leave();
        }
        InboxAction::Step(by) => {
            let at = key
                .as_ref()
                .and_then(|key| shown.order.iter().position(|one| one == key));
            let next = at
                .and_then(|at| at.checked_add_signed(by))
                .and_then(|at| shown.order.get(at));
            if let Some(next) = next.cloned() {
                save(inbox);
                inbox.leave();
                inbox.open = Some(next);
            }
        }
        InboxAction::Search(open) => inbox.search = open.then(String::new),
        InboxAction::Mailbox(mailbox) => inbox.mailbox = mailbox,
        InboxAction::Account(at) => {
            let account = at.checked_sub(1).and_then(|at| shown.accounts.get(at));
            inbox.account = account.cloned();
            inbox.source = None;
        }
        InboxAction::Source(at) => {
            let source = at.checked_sub(1).and_then(|at| shown.sources.get(at));
            inbox.source = source.copied();
        }
        InboxAction::ShowAll => {
            inbox.search = None;
            inbox.account = None;
            inbox.source = None;
            inbox.mailbox = Mailbox::All;
        }
        InboxAction::ShowMatches => inbox.mailbox = Mailbox::All,
        InboxAction::Details => inbox.details = !inbox.details,
        InboxAction::Handle => {
            if let Some(revision) = revision
                && let Some(row) = shown.open
            {
                let handled = !handled;
                let words = if handled {
                    "Marked as handled"
                } else {
                    "Returned to Priority"
                };
                inbox.moves(row.data, true, words.to_owned());
                inbox.tell(InboxCommand::SetHandled { revision, handled });
            }
        }
        InboxAction::Snooze => {
            let snoozed = shown.open.is_some_and(|row| data::snoozed(row.data));
            match revision {
                Some(revision) if snoozed => {
                    inbox.moved = None;
                    let until = None;
                    inbox.tell(InboxCommand::Snooze { revision, until });
                }
                Some(_) => inbox.sheet = Some(sheets::Sheet::Snooze),
                None => {}
            }
        }
        InboxAction::Reply => {
            if let Some(paper) = inbox.paper() {
                paper.open = true;
                page::write_reply(ctx);
            }
        }
        InboxAction::Fold => {
            if let Some(paper) = inbox.paper() {
                paper.open = false;
            }
        }
        InboxAction::Discard => {
            if let Some(paper) = inbox.paper() {
                paper.reply.clear();
                paper.typed();
                paper.suggested = None;
                paper.open = false;
                save(inbox);
            }
        }
        InboxAction::CopyDraft => {
            if let Some(paper) = inbox.paper() {
                ctx.copy_text(paper.reply.clone());
                inbox.note = Some("Draft copied.".to_owned());
            }
        }
        InboxAction::Draft => draft(inbox, ctx, shown),
        InboxAction::Review => {
            save(inbox);
            inbox.sheet = Some(sheets::Sheet::Review);
        }
        InboxAction::Retry => {
            inbox.talk.close();
        }
        InboxAction::Thread => inbox.conversation = true,
        InboxAction::Keep(mine) => {
            if let Some(paper) = inbox.paper()
                && let Some(other) = paper.other.take()
            {
                if !mine {
                    paper.reply = other;
                }
                paper.typed();
                save(inbox);
            }
        }
        InboxAction::Card(CardAction::Times(action)) => {
            let row = shown.open?;
            return Some(Effect::Meeting {
                host: row.host.id.to_owned(),
                subject: row.data.title.clone(),
                request: row.data.meeting.clone()?,
                action,
            });
        }
        InboxAction::Suggestion(replace) => {
            inbox.suggestion(replace);
            save(inbox);
        }
        InboxAction::Card(_) => {}
        InboxAction::Compose => {
            let mail = inbox.mail.take();
            let from = mail.as_ref().and_then(sheets::Mail::from);
            let from = from.or(inbox.account.as_deref());
            let chosen = shown
                .mail
                .iter()
                .position(|name| Some(name.as_str()) == from);
            inbox.sheet = Some(sheets::Sheet::Compose(sheets::Mail {
                accounts: shown.mail.clone(),
                chosen: chosen.unwrap_or(0),
                ..mail.unwrap_or_default()
            }));
        }
        InboxAction::CheckStatus | InboxAction::Trouble(_) => return Some(Effect::Status),
        // Only a computer draws these buttons.
        InboxAction::Recover(..) => {}
        InboxAction::Manage | InboxAction::Agents => return Some(Effect::Manage),
        InboxAction::Task => {
            save(inbox);
            return shown.task.clone().map(|task| match task {
                data::Task::Open(host, id) => Effect::OpenTask(host, id),
                data::Task::Make(origin) => Effect::MakeTask(origin),
            });
        }
        InboxAction::Connections => return Some(Effect::Connections),
        InboxAction::Connect | InboxAction::Find => {
            return Some(Effect::Setup(Page::Inbox.into()));
        }
        InboxAction::Summarize => {
            let source = inbox.source.map_or("my inbox", Service::label);
            return Some(Effect::Ask(format!("Summarize {source}")));
        }
        InboxAction::Geni => return Some(Effect::Geni),
    }
    None
}

/// Puts a draft into the empty box, or lets the agent of the message write
/// one. With a text in the box, the agent writes it better.
fn draft(inbox: &mut Inbox, ctx: &egui::Context, shown: &data::Shown<'_>) {
    let Some(row) = shown.open else {
        return;
    };
    let Some(view) = inbox.talk.view() else {
        return;
    };
    let ready = drafts(view).next_back().map(str::to_owned);
    let count = drafts(view).count();
    let revision = view.revision.clone();
    let service = data::service(row, &[]);
    let Some(paper) = inbox.paper() else {
        return;
    };
    paper.open = true;
    let words = paper.reply.trim().to_owned();
    if words.is_empty()
        && let Some(ready) = ready
    {
        paper.reply = ready;
        paper.typed();
        page::write_reply(ctx);
        return;
    }
    paper.drafting = Some(count);
    let text = asks_for(service, &words);
    inbox.tell(InboxCommand::Ask {
        revision,
        text,
        draft: true,
    });
}

#[cfg(test)]
#[path = "inbox/tests.rs"]
mod tests;
