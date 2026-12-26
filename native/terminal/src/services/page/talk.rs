//! What is open on the page, while reports come and go, and the private
//! conversation about it. That conversation writes drafts and keeps the reply
//! that someone writes, and the computer of the letter keeps both.
use super::{Change, Desk, Kept, LetterKey, Mailbox, Note, Offer, Paper, ServicePanel, Wish};
use crate::services::{
    found::{Found, Place},
    talks::{Refused, Target},
};
use eframe::egui;
use std::time::{Duration, Instant};
use togle_native_host::Client;
use togle_native_terminal::pages::inbox::{asks_for, write_reply};
use togle_session::{
    Action, InboxCommand, InboxDiscussion, InboxRole, InboxTarget, InboxUpdateRef, Reply,
};

/// How long the list shows what someone did before its computer says so.
const PATIENCE: Duration = Duration::from_secs(12);

/// The conversation about what is open.
#[derive(Clone, Copy, Default)]
pub(super) struct Talk<'a> {
    pub view: Option<&'a InboxDiscussion>,
    /// Someone waits for an answer.
    pub busy: bool,
    /// Why the last read failed.
    pub problem: Option<&'a str>,
}

impl Desk {
    /// Shows another part of the list, from its first letter.
    pub(super) fn turn(&mut self, mailbox: Mailbox) {
        self.mailbox = mailbox;
        self.leave();
    }

    /// Lets go of what is open. The first letter of the list has its place.
    pub(super) fn leave(&mut self) {
        self.open = None;
        self.chosen = false;
        self.details = false;
    }

    /// Someone opened it, so it counts as read.
    pub(super) fn choose(&mut self, kept: Kept) {
        self.seen.insert(kept.key.clone());
        self.open = Some(kept);
        self.chosen = true;
        self.details = false;
    }

    /// What someone writes about the letter that is open.
    pub(super) fn paper(&mut self) -> Option<&mut Paper> {
        let key = self.open.as_ref()?.key.clone();
        self.chosen = true;
        Some(self.papers.entry(key).or_default())
    }
}

impl ServicePanel {
    /// Keeps to what is open and reads its conversation.
    pub(super) fn follow(&mut self, ctx: &egui::Context, client: &mut Client) {
        self.settle_open();
        let wanted = self.wanted();
        let keys: Vec<LetterKey> = wanted.iter().map(|(key, _)| key.clone()).collect();
        for refused in self.talks.follow(ctx, client, &mut self.group, &wanted) {
            self.refused(refused);
        }
        self.settle_replies(client, &keys);
        self.settle_drafts();
        self.see(client);
        self.settle_wishes(ctx, client);
    }

    /// The conversations that have to be read now: the one of the open letter
    /// first, then those of letters that someone just marked and those of
    /// replies that wait.
    fn wanted(&self) -> Vec<(LetterKey, Target)> {
        let found = self.found();
        let mut keys: Vec<&LetterKey> = Vec::new();
        if let Some(kept) = &self.desk.open
            && let Some(one) = kept.find(&found)
        {
            keys.push(&one.key);
        }
        let marked = self.desk.wishes.iter();
        keys.extend(marked.filter_map(|(key, wish)| wish.told.is_none().then_some(key)));
        let writes = self.desk.papers.iter();
        keys.extend(
            writes.filter_map(|(key, paper)| {
                (paper.waits() || paper.drafting.is_some()).then_some(key)
            }),
        );
        self.targets(&found, &keys)
    }

    /// Where the conversations of these letters live, once each.
    fn targets(&self, found: &[Found<'_>], keys: &[&LetterKey]) -> Vec<(LetterKey, Target)> {
        let mut wanted: Vec<(LetterKey, Target)> = Vec::new();
        for key in keys {
            if wanted.iter().any(|(known, _)| known == *key) {
                continue;
            }
            let target = found
                .iter()
                .find(|one| one.key == **key)
                .and_then(|one| self.target(one));
            wanted.extend(target.map(|target| ((*key).clone(), target)));
        }
        wanted
    }

    /// Where the conversation about a letter lives. None while nobody can
    /// ask there, such as for an old report of another computer.
    pub(super) fn target(&self, one: &Found<'_>) -> Option<Target> {
        match &one.place {
            Place::Here(job, update, item) => {
                let (report, _) = self.inbox.report(job.id)?;
                Some(Target::Here(InboxTarget {
                    job: job.id,
                    version: job.version,
                    update: Some(InboxUpdateRef {
                        job: job.id,
                        checked_at: update.checked_at,
                        published_run: report.published_run,
                        index: update.index,
                        version: item.state_version,
                    }),
                }))
            }
            Place::Paired(host, item) => {
                let access = item.access.as_ref()?;
                let live = self.group.feed.inbox(Instant::now());
                let mut items = live.items.iter();
                items
                    .any(|row| row.host.id == host.id && row.data.access.as_ref() == Some(access))
                    .then(|| Target::Paired(host.id.to_owned(), access.clone()))
            }
        }
    }

    /// The conversation of the open letter.
    pub(super) fn talk(&self) -> Talk<'_> {
        let Some(kept) = &self.desk.open else {
            return Talk::default();
        };
        let found = self.found();
        let Some(one) = kept.find(&found) else {
            return Talk::default();
        };
        if self.target(one).is_none() {
            return Talk::default();
        }
        match self.talks.get(&one.key) {
            Some(talk) => Talk {
                view: talk.view(),
                busy: talk.busy(),
                problem: talk.problem(),
            },
            None => Talk::default(),
        }
    }

    /// Sends a request about the open letter. Returns whether its computer
    /// took it. Another computer answers later.
    pub(super) fn tell(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
        command: InboxCommand,
    ) -> bool {
        let Some(key) = self.desk.open.as_ref().map(|kept| kept.key.clone()) else {
            return false;
        };
        ctx.request_repaint();
        match self.talks.tell(client, &key, command) {
            Ok(()) => {
                self.error = None;
                true
            }
            Err(words) => {
                self.error = Some(words);
                false
            }
        }
    }

    /// Takes what this computer said to what someone did with the letters.
    pub(in crate::services) fn settle_talks(&mut self, ctx: &egui::Context, client: &mut Client) {
        for refused in self.talks.settle(client) {
            self.refused(refused);
            ctx.request_repaint();
        }
        if self.talks.needs_report() {
            self.refreshed = None;
            self.inbox.stale();
            ctx.request_repaint();
        }
        self.made_tasks();
        self.settle_waiting(ctx, client);
    }

    /// A mark that waited for the one before it goes out once the letter has
    /// its new state, also while another page is open.
    fn settle_waiting(&mut self, ctx: &egui::Context, client: &mut Client) {
        let waits = self.desk.wishes.iter();
        let waits = waits.filter(|(key, wish)| wish.told.is_none() && self.talks.is_here(key));
        let keys: Vec<LetterKey> = waits.map(|(key, _)| key.clone()).collect();
        if keys.is_empty() {
            return;
        }
        self.read(ctx, client, Duration::from_secs(1));
        let wanted = {
            let keys: Vec<&LetterKey> = keys.iter().collect();
            self.targets(&self.found(), &keys)
        };
        for refused in self.talks.follow(ctx, client, &mut self.group, &wanted) {
            self.refused(refused);
        }
        for key in &keys {
            self.settle_wish(ctx, client, key);
        }
    }

    /// Says that a letter has its task, with the way there while it is open.
    pub(super) fn made_tasks(&mut self) {
        for key in self.talks.made_tasks() {
            self.events.push((key.clone(), "Created a task"));
            let open = self.desk.open.as_ref().is_some_and(|open| open.key == key);
            let task = self.talks.view(&key).and_then(|view| view.task);
            if let Some(task) = task.filter(|_| open) {
                let note = Note::new("Task created").offer("Open", Offer::Task(task));
                self.desk.note = Some(note);
            }
        }
    }

    pub(super) fn refused(&mut self, refused: Refused) {
        match refused.command {
            InboxCommand::Write { .. } => {
                if let Some(paper) = self.desk.papers.get_mut(&refused.key) {
                    paper.refused();
                }
            }
            // The next read shows that nothing changed. What someone wanted
            // meanwhile did not go out yet.
            InboxCommand::SetHandled { .. } | InboxCommand::Snooze { .. } => {
                let wish = self.desk.wishes.get(&refused.key);
                if wish.is_some_and(|wish| wish.told.is_some()) {
                    self.desk.wishes.remove(&refused.key);
                }
                self.desk.note = Some(Note::new(refused.words));
            }
            InboxCommand::Seen | InboxCommand::Read => {}
            _ => self.error = Some(refused.words),
        }
    }

    /// Tells the computer of the open letter that someone opened it.
    fn see(&mut self, client: &mut Client) {
        if !self.desk.chosen {
            return;
        }
        let Some(key) = self.desk.open.as_ref().map(|kept| kept.key.clone()) else {
            return;
        };
        if !self.desk.seen.contains(&key) || self.desk.told_seen.contains(&key) {
            return;
        }
        let known = self.talks.view(&key);
        if !known.is_some_and(|view| view.note.is_some()) {
            return;
        }
        let seen = self.reported().iter().any(|one| one.key == key && one.seen);
        if seen || self.talks.tell(client, &key, InboxCommand::Seen).is_ok() {
            self.desk.told_seen.insert(key);
        }
    }

    /// Puts a draft into the empty box, or lets the agent write one. With a
    /// text in the box, the agent writes it better.
    pub(super) fn draft(&mut self, ctx: &egui::Context, client: &mut Client) {
        let Some((words, count)) = self.fill(ctx) else {
            return;
        };
        let key = self.desk.open.as_ref().map(|kept| kept.key.clone());
        let Some(key) = key else {
            return;
        };
        self.write_reply_now(client, &key);
        if self.ask(ctx, client, words, true)
            && let Some(paper) = self.desk.paper()
        {
            paper.drafting = Some(count);
        }
    }

    fn ask(&mut self, ctx: &egui::Context, client: &mut Client, text: String, draft: bool) -> bool {
        let view = self.talk().view;
        let Some(revision) = view.map(|view| view.revision.clone()) else {
            return false;
        };
        let command = InboxCommand::Ask {
            revision,
            text,
            draft,
        };
        self.tell(ctx, client, command)
    }

    /// Fills the empty box with the draft that is there, or returns what to ask
    /// the agent for and how many drafts it wrote so far.
    pub(super) fn fill(&mut self, ctx: &egui::Context) -> Option<(String, usize)> {
        let (ready, count, service, key) = {
            let kept = self.desk.open.as_ref()?;
            let found = self.found();
            let one = kept.find(&found)?;
            let talk = self.talk();
            if talk.busy {
                return None;
            }
            let turns = talk.view.iter().flat_map(|view| &view.turns);
            let mut drafts = turns.filter(|turn| turn.role == InboxRole::Draft);
            let count = drafts.clone().count();
            let last = drafts.next_back().map(|turn| turn.text.clone());
            let ready = last.or_else(|| one.draft.map(str::to_owned));
            (ready, count, one.service, one.key.clone())
        };
        let paper = self.desk.paper()?;
        paper.writing = true;
        let words = paper.reply.trim().to_owned();
        if words.is_empty()
            && let Some(ready) = ready
        {
            let old = paper.take(&ready);
            self.filled(key, old, &ready);
            write_reply(ctx);
            return None;
        }
        Some((asks_for(service, &words), count))
    }

    /// Marks a letter as done or puts it back, and says so with the way back.
    pub(super) fn handle(&mut self, ctx: &egui::Context, key: LetterKey, handled: bool) {
        let words = if handled {
            "Marked as handled"
        } else {
            "Returned to Priority"
        };
        self.mark(ctx, key, Change::Handled(handled), words.into());
    }

    /// Lets a letter wait until a time, or brings it back.
    pub(super) fn snooze(
        &mut self,
        ctx: &egui::Context,
        key: LetterKey,
        until: Option<i64>,
        words: String,
    ) {
        self.mark(ctx, key, Change::Later(until), words);
    }

    /// The change shows at once, and goes to the computer of the letter as soon
    /// as its conversation is there.
    fn mark(&mut self, ctx: &egui::Context, key: LetterKey, change: Change, words: String) {
        let before = {
            let found = self.found();
            let Some(one) = found.iter().find(|one| one.key == key) else {
                return;
            };
            match (one.handled, one.snoozed) {
                (true, _) => Change::Handled(true),
                (false, Some(until)) => Change::Later(Some(until)),
                (false, None) if matches!(change, Change::Handled(_)) => Change::Handled(false),
                (false, None) => Change::Later(None),
            }
        };
        let wish = Wish { change, told: None };
        self.desk.wishes.insert(key.clone(), wish);
        // Bringing a letter back needs no words.
        if !words.is_empty() {
            let undo = Offer::Restore(key, before);
            self.desk.note = Some(Note::new(words).offer("Undo", undo));
        }
        self.relist();
        ctx.request_repaint();
    }

    /// The undo of a mark.
    pub(super) fn restore(&mut self, ctx: &egui::Context, key: LetterKey, change: Change) {
        let wish = Wish { change, told: None };
        self.desk.wishes.insert(key, wish);
        self.desk.note = None;
        ctx.request_repaint();
    }

    /// Sends what someone marked, and lets go of it when the report says so.
    pub(super) fn settle_wishes(&mut self, ctx: &egui::Context, client: &mut Client) {
        let keys: Vec<LetterKey> = self.desk.wishes.keys().cloned().collect();
        for key in keys {
            self.settle_wish(ctx, client, &key);
        }
    }

    fn settle_wish(&mut self, ctx: &egui::Context, client: &mut Client, key: &LetterKey) {
        let Some(wish) = self.desk.wishes.get(key).cloned() else {
            return;
        };
        // This computer still works on the last mark of the letter. The next one
        // is about what comes of it.
        if self.desk.marked.iter().any(|(one, ..)| one == key) {
            return;
        }
        let Some(told) = wish.told else {
            return self.send_wish(ctx, client, key, wish.change);
        };
        let real = {
            let found = self.reported();
            let one = found.iter().find(|one| one.key == *key);
            one.map(|one| (one.handled, one.snoozed))
        };
        let done = match (wish.change, real) {
            (_, None) => true,
            (Change::Handled(handled), Some((done, _))) => done == handled,
            (Change::Later(until), Some((_, later))) => later == until,
        };
        if done || told.elapsed() > PATIENCE {
            self.desk.wishes.remove(key);
        }
    }

    /// A mark names the state of the letter that it is about. It waits while
    /// the computer of the letter still works on another change of it, and until
    /// a report brought what came of that.
    fn send_wish(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
        key: &LetterKey,
        change: Change,
    ) {
        if self.talks.get(key).is_some_and(|talk| talk.changes()) {
            return;
        }
        // This computer can mark a letter without its conversation.
        let (update, target) = {
            let found = self.found();
            let Some(one) = found.iter().find(|one| one.key == *key) else {
                self.desk.wishes.remove(key);
                return;
            };
            let target = self.target(one);
            let update = match &target {
                Some(Target::Here(target)) => target.update,
                _ => None,
            };
            (update, target)
        };
        if let (Change::Handled(handled), Some(update), true) =
            (change, update, client.supports_inbox_handling())
        {
            self.error = None;
            let mark = Action::SetInboxHandled { update, handled };
            let mark = self.desk.marks.ask(client, mark);
            self.desk.marked.push((key.clone(), change, mark));
            self.told(key);
            self.marked(ctx, client);
            ctx.request_repaint();
            return;
        }
        let Some(target) = target else {
            self.desk.wishes.remove(key);
            self.desk.note = Some(Note::new("This message changed. Open it again."));
            return;
        };
        let talk = self.talks.get(key);
        let talk = talk.filter(|talk| !talk.busy() && talk.is_about(&target));
        let Some(view) = talk.and_then(|talk| talk.current()) else {
            return;
        };
        let revision = view.revision.clone();
        let command = match change {
            Change::Handled(handled) => InboxCommand::SetHandled { revision, handled },
            Change::Later(until) => InboxCommand::Snooze { revision, until },
        };
        match self.talks.tell(client, key, command) {
            Ok(()) => self.told(key),
            Err(words) => {
                self.desk.wishes.remove(key);
                self.desk.note = Some(Note::new(words));
            }
        }
        ctx.request_repaint();
    }

    /// Takes what this computer said to the marks. A refused one goes back, and
    /// what someone wanted meanwhile goes out, whatever page is open.
    pub(in crate::services) fn marked(&mut self, ctx: &egui::Context, client: &mut Client) {
        let mut ends = Vec::new();
        self.desk.marked.retain(|(key, change, mark)| {
            let end = mark.take(client);
            let waits = end.is_none();
            ends.extend(end.map(|end| (key.clone(), *change, end)));
            waits
        });
        for (key, change, end) in ends {
            let error = match end {
                Ok(Reply::InboxHandled { report, .. }) => {
                    if let Some(cached) = self.inbox.reports.get_mut(&report.job) {
                        cached.report = Some(report);
                    }
                    None
                }
                Ok(Reply::Error(words)) => Some(words),
                Ok(_) => Some("Could not mark this message.".into()),
                Err(_) => Some("The mark is unconfirmed. Check the message again.".into()),
            };
            // Someone can have changed it again meanwhile.
            let wish = self.desk.wishes.get(&key);
            let newest = wish.is_some_and(|wish| wish.change == change && wish.told.is_some());
            if error.is_some() {
                self.error = error;
                if newest {
                    self.desk.wishes.remove(&key);
                }
            }
            if newest {
                self.told(&key);
            }
            let next = self.desk.wishes.get(&key);
            if let Some(next) = next.filter(|wish| wish.told.is_none()).copied() {
                self.send_wish(ctx, client, &key, next.change);
            }
        }
    }

    fn told(&mut self, key: &LetterKey) {
        if let Some(wish) = self.desk.wishes.get_mut(key) {
            wish.told = Some(Instant::now());
        }
        // This computer has it at once.
        self.refreshed = None;
        self.inbox.stale();
    }

    /// Finds the open letter in the newest reports. One that someone opened
    /// never makes room for another by itself, not even when it is gone.
    pub(super) fn settle_open(&mut self) {
        let next = {
            let found = self.found();
            let first = || self.rows(&found).first().copied().map(Kept::of);
            match &self.desk.open {
                Some(kept) => match kept.find(&found) {
                    Some(one) if one.key == kept.key => return,
                    Some(one) => Some(Kept::of(one)),
                    None if self.desk.chosen => return,
                    None => first(),
                },
                None => first(),
            }
        };
        if let (Some(old), Some(new)) = (&self.desk.open, &next)
            && (&old.home, &old.title) == (&new.home, &new.title)
            && let Some(paper) = self.desk.papers.remove(&old.key)
        {
            self.desk.papers.insert(new.key.clone(), paper);
        }
        self.desk.open = next;
    }

    /// After someone changed what the list shows: the open letter stays as
    /// long as the list has it.
    pub(super) fn relist(&mut self) {
        let listed = {
            let found = self.found();
            let rows = self.rows(&found);
            match &self.desk.open {
                Some(kept) => rows.iter().any(|row| row.key == kept.key),
                None => true,
            }
        };
        if !listed {
            self.desk.leave();
        }
    }
}
