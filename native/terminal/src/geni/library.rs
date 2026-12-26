//! The conversations about letters and events that this computer keeps: the
//! list of them, the pins, and what happened with each item.
use super::{Action, Client, Duration, Geni, Instant, Reply, facts::Opened, talks::About};
use crate::launcher::refresh::{Errand, Pending};
use crate::services::Assignments;
use std::collections::{BTreeMap, BTreeSet};
use togle_session::{
    geni_history::{self, View},
    geni_threads::{Answer, Command, Note, Row, Topic},
};

#[derive(Default)]
pub(super) struct Library {
    /// This computer keeps conversations about items.
    available: bool,
    rows: Vec<Row>,
    /// The computer has more conversations than the ones here. They arrive one
    /// page at a time, while someone looks at the list.
    older: Option<Older>,
    /// The list shows now.
    reads: bool,
    /// This computer can look for a single conversation.
    finds: bool,
    /// The items in front, whose conversations have to be here.
    near: Vec<String>,
    find: Option<Find>,
    /// The computer has no conversation about these, or it is here already.
    looked: BTreeSet<String>,
    revision: Option<String>,
    checked: Option<Instant>,
    listing: Pending,
    /// Changes that this window already shows.
    queued: Vec<Command>,
    /// The one that the host saves now, for this account.
    saving: Option<(Errand, String)>,
    /// The agents that report the sources here and on the paired computers.
    agents: Agents,
}

struct Older {
    context: String,
    generation: u64,
    since: Instant,
    after: Option<String>,
    seen: BTreeSet<String>,
    read: Pending,
}

struct Find {
    id: String,
    since: Instant,
    read: Pending,
}

/// Who reads the sources now: the jobs of this computer with their agents,
/// and what the paired computers say.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Agents {
    pub own: BTreeMap<u64, String>,
    pub paired: Assignments,
}

impl Agents {
    /// Whether another agent than before has the job of this item, or none.
    fn moved(&self, now: &Self, topic: &Topic) -> bool {
        let name = topic.id.strip_prefix("agent/").unwrap_or(&topic.id);
        let job = name.split_once('/').and_then(|(job, _)| job.parse().ok());
        job.is_some_and(|job| {
            let before = self.own.get(&job);
            before.is_some() && before != now.own.get(&job)
        }) || !now.paired.have(&topic.id)
    }
}

impl Library {
    /// Another account has other conversations.
    pub(super) fn disconnect(&mut self) {
        *self = Self {
            available: self.available,
            agents: std::mem::take(&mut self.agents),
            ..Self::default()
        };
    }

    /// The next frame reads the list again.
    pub(super) fn changed(&mut self) {
        if self.older.take().is_some() {
            self.revision = None;
        }
        self.checked = None;
    }

    fn begin(&mut self, context: String, generation: u64, mut rows: Vec<Row>, older: u64) {
        rows.retain(|row| self.agents.paired.have(&row.topic.id));
        self.find = None;
        self.looked.clear();
        self.older = (older > 0).then(|| {
            let seen: BTreeSet<_> = rows.iter().map(|row| row.topic.id.clone()).collect();
            // What is here from earlier pages stays until they come again.
            let known = std::mem::take(&mut self.rows).into_iter();
            rows.extend(known.filter(|row| !seen.contains(&row.topic.id)));
            Older {
                context,
                generation,
                after: None,
                since: Instant::now(),
                seen,
                read: Pending::default(),
            }
        });
        self.rows = rows;
    }

    /// The next conversation of an item in front that is not here yet.
    fn missing(&self) -> Option<&String> {
        let mut near = self.near.iter().filter(|id| !self.looked.contains(*id));
        near.find(|id| !self.rows.iter().any(|row| row.topic.id == **id))
    }

    fn found(&mut self, reply: Option<Reply>) {
        let Some(find) = self.find.take() else {
            return;
        };
        if let Some(Reply::GeniThreads(Answer::List {
            rows: Some(rows), ..
        })) = reply
        {
            let mut rows = rows.into_iter();
            self.rows.extend(rows.find(|row| {
                row.topic.id == find.id
                    && self.agents.paired.have(&find.id)
                    && !self.rows.iter().any(|known| known.topic.id == find.id)
            }));
        }
        self.looked.insert(find.id);
    }

    /// An older page may arrive after an agent, account or list changed.
    /// Its cursor belongs to the host, including rows hidden on this device.
    fn append(&mut self, reply: Reply) {
        let Some(mut page) = self.older.take() else {
            return;
        };
        let Reply::GeniThreads(Answer::List {
            at,
            rows: Some(rows),
            older,
            ..
        }) = reply
        else {
            self.revision = None;
            return;
        };
        if self.revision.as_deref() != Some(&at) {
            self.revision = None;
            self.checked = None;
            return;
        }
        let last = rows.last().map(|row| row.topic.id.clone());
        if older > 0 && last.as_ref().is_none_or(|id| page.seen.contains(id)) {
            // A repeated cursor must not turn a bad reply into an endless read.
            self.revision = None;
            return;
        }
        let known = std::mem::take(&mut self.rows).into_iter();
        let (mut all, mut rest): (Vec<_>, Vec<_>) =
            known.partition(|row| page.seen.contains(&row.topic.id));
        all.extend(rows.into_iter().filter(|row| {
            page.seen.insert(row.topic.id.clone()) && self.agents.paired.have(&row.topic.id)
        }));
        if older > 0 {
            rest.retain(|row| !page.seen.contains(&row.topic.id));
            all.append(&mut rest);
        }
        self.rows = all;
        if older > 0 {
            page.since = Instant::now();
            page.after = last;
            self.older = Some(page);
        }
    }

    pub(super) const fn available(&self) -> bool {
        self.available
    }

    fn row(&mut self, topic: &Topic) -> &mut Row {
        let place = self.rows.iter().position(|row| row.topic.id == topic.id);
        let place = place.unwrap_or_else(|| {
            let row = Row {
                topic: topic.clone(),
                pinned: false,
                at: now(),
                turns: 0,
                last: None,
                notes: Vec::new(),
            };
            self.rows.insert(0, row);
            if let Some(older) = &mut self.older {
                older.seen.insert(topic.id.clone());
            }
            0
        });
        &mut self.rows[place]
    }
}

fn now() -> u64 {
    chrono::Utc::now()
        .timestamp_millis()
        .try_into()
        .unwrap_or(0)
}

impl Geni {
    /// The conversations about letters and events, the newest one first.
    pub(crate) fn conversations(&self) -> &[Row] {
        &self.library.rows
    }

    /// Another agent of a source starts with no conversations, so the list
    /// and the turns are read again as soon as one takes over.
    pub(crate) fn follow_agents(&mut self, agents: Agents) {
        if self.library.agents == agents {
            return;
        }
        let before = std::mem::replace(&mut self.library.agents, agents.clone());
        self.start_over(|topic| before.moved(&agents, topic));
        self.library
            .rows
            .retain(|row| !before.moved(&agents, &row.topic));
        self.library.queued.retain(|command| match command {
            Command::Pin { topic, .. } | Command::Note { topic, .. } => {
                !before.moved(&agents, topic)
            }
            _ => true,
        });
        self.library.revision = None;
        self.library.changed();
    }

    /// The list shows, so the conversations that are not here yet come now.
    pub(crate) fn read_older(&mut self) {
        self.library.reads = true;
    }

    /// The conversation about the open item and the one in front have to be
    /// here, however old they are.
    pub(super) fn keep_near(&mut self, open: Option<&Opened>) {
        let open = open.and_then(Opened::about);
        let near = open.as_ref().into_iter().chain(self.talks.front());
        self.library.near = near.map(|about| about.topic.id.clone()).collect();
    }

    /// Whether someone asked about the letter or the event with this name.
    pub(crate) fn has_conversation(&self, id: &str) -> bool {
        self.library.rows.iter().any(|row| row.topic.id == id)
    }

    pub(super) fn conversation(&self, about: &About) -> Option<&Row> {
        let mut rows = self.library.rows.iter();
        rows.find(|row| row.topic.id == about.topic.id)
    }

    /// Keeps it in the list of sessions, or takes it out.
    pub(crate) fn pin(&mut self, topic: Topic, pinned: bool) {
        if self.library.available {
            self.library.row(&topic).pinned = pinned;
            self.library.queued.push(Command::Pin { topic, pinned });
        }
    }

    /// Something happened with this letter or event. Its conversation shows
    /// it.
    pub(crate) fn happened(&mut self, item: &Opened, text: impl Into<String>) {
        let Some(topic) = item.about().map(|about| about.topic) else {
            return;
        };
        if self.library.available {
            let text = text.into();
            let row = self.library.row(&topic);
            row.notes.push(Note {
                at: now(),
                text: text.clone(),
            });
            self.library.queued.push(Command::Note { topic, text });
        }
    }

    /// Reads the list when it is due, and saves what changed here.
    pub(super) fn sync_library(&mut self, ctx: &eframe::egui::Context, client: &mut Client) {
        self.connect_info(client);
        let connection = self.connection.as_ref().filter(|_| self.keeps_history());
        let context = connection.and_then(|one| one.context.clone().filter(|_| one.history));
        self.library.available = client.supports_geni_threads() && context.is_some();
        let Some(context) = context.filter(|_| self.library.available) else {
            self.library.disconnect();
            return;
        };
        self.save_library(client);
        if self.library.saving.is_some() {
            // A list from before the change would take it back.
            return;
        }
        let library = &mut self.library;
        let list = || {
            let known = library.revision.clone();
            vec![Action::GeniThreads {
                context: context.clone(),
                command: Command::List { known },
            }]
        };
        let every = Duration::from_secs(20);
        let read = (library.listing).renew_all(ctx, client, &mut library.checked, every, list);
        if let Some(reply) = read.and_then(|mut replies| replies.pop()) {
            self.library_answer(client, context, reply);
        }
    }

    /// Saves what changed here, one change after the other.
    pub(super) fn save_library(&mut self, client: &mut Client) {
        self.library_saved(client);
        while self.library.saving.is_none() && !self.library.queued.is_empty() {
            let context = self.connection.as_ref().and_then(|one| one.context.clone());
            let Some(context) = context else {
                return;
            };
            let command = self.library.queued.remove(0);
            let action = Action::GeniThreads {
                context: context.clone(),
                command,
            };
            self.library.checked = Some(Instant::now());
            self.library.saving = Some((self.line.ask(client, action), context));
            self.library_saved(client);
        }
    }

    fn library_saved(&mut self, client: &Client) {
        let sent = self.library.saving.as_ref();
        let Some(reply) = sent.and_then(|(sent, _)| sent.take(client)) else {
            return;
        };
        let Some((_, context)) = self.library.saving.take() else {
            return;
        };
        let saved = matches!(reply, Ok(Reply::GeniThreads(_)));
        if self.library.queued.is_empty() {
            self.library_answer(client, context, reply);
        } else {
            // Its list does not know the changes that still wait here.
            self.library.revision = None;
        }
        if !saved {
            // The list shows again what the computer has.
            self.library.checked = None;
            self.say_now("The last change to a conversation was not saved.".into());
        }
    }

    fn library_answer(&mut self, client: &Client, context: String, reply: std::io::Result<Reply>) {
        match reply {
            Ok(Reply::GeniThreads(Answer::List {
                at,
                rows,
                older,
                finds,
            })) => {
                self.library.revision = Some(at);
                self.library.finds = finds;
                if let Some(rows) = rows {
                    self.library
                        .begin(context, client.generation(), rows, older);
                }
            }
            _ => {
                self.library.older = None;
                self.library.revision = None;
            }
        }
    }

    pub(super) fn poll_older(&mut self, ctx: &eframe::egui::Context, client: &Client) {
        let reads = std::mem::take(&mut self.library.reads);
        let Some(page) = &self.library.older else {
            return;
        };
        let current = self
            .connection
            .as_ref()
            .and_then(|entry| entry.context.as_deref());
        if current != Some(&page.context) || page.generation != client.generation() {
            self.library.disconnect();
            return;
        }
        self.poll_near(ctx, client);
        let Some(page) = self.library.older.as_mut().filter(|_| reads) else {
            return;
        };
        let answer = page.read.poll_all(ctx, client, page.since, || {
            vec![Action::GeniThreads {
                context: page.context.clone(),
                command: Command::Older {
                    after: page.after.clone(),
                },
            }]
        });
        if let Some(reply) = answer.and_then(|mut replies| replies.pop()) {
            self.library.append(reply);
            ctx.request_repaint();
        }
    }

    fn poll_near(&mut self, ctx: &eframe::egui::Context, client: &Client) {
        let library = &mut self.library;
        let Some(page) = library.older.as_ref().filter(|_| library.finds) else {
            return;
        };
        if library.find.is_none() {
            library.find = library.missing().cloned().map(|id| Find {
                id,
                since: Instant::now(),
                read: Pending::default(),
            });
        }
        let Some(find) = &mut library.find else {
            return;
        };
        let answer = find.read.poll_all(ctx, client, find.since, || {
            vec![Action::GeniThreads {
                context: page.context.clone(),
                command: Command::Find {
                    id: find.id.clone(),
                },
            }]
        });
        if let Some(mut replies) = answer {
            library.found(replies.pop());
            ctx.request_repaint();
        }
    }

    /// Reads or clears the turns of the conversation in front.
    pub(super) fn turns_action(&self, context: String, command: geni_history::Command) -> Action {
        match self.talks.front() {
            None => Action::GeniHistory { context, command },
            Some(about) => {
                let topic = about.topic.clone();
                let command = match command {
                    geni_history::Command::Open { known } => Command::Open { topic, known },
                    geni_history::Command::Clear { at } => Command::Clear { topic, at },
                    geni_history::Command::Earlier { before } => Command::Earlier { topic, before },
                };
                Action::GeniThreads { context, command }
            }
        }
    }
}

/// What the host still does with the turns of a conversation.
pub(super) struct Sent {
    pub sent: Errand,
    pub turns: Turns,
    pub about: Option<About>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Turns {
    Read,
    Earlier,
    Cleared,
}

impl Turns {
    pub fn of(command: &geni_history::Command) -> Self {
        match command {
            geni_history::Command::Open { .. } => Self::Read,
            geni_history::Command::Earlier { .. } => Self::Earlier,
            geni_history::Command::Clear { .. } => Self::Cleared,
        }
    }
}

/// The turns that came, or why they did not.
pub(super) fn view(reply: std::io::Result<Reply>) -> Result<View, String> {
    match reply {
        Ok(Reply::GeniHistory(view) | Reply::GeniThreads(Answer::Turns { view })) => Ok(view),
        Ok(Reply::Error(message)) => Err(message),
        _ => Err(geni_history::UNAVAILABLE.to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn topic(id: &str) -> Topic {
        Topic {
            id: id.into(),
            service: None,
            title: id.into(),
            account: "Work".into(),
        }
    }

    fn row(id: &str) -> Row {
        Row {
            topic: topic(id),
            pinned: false,
            at: 1,
            turns: 1,
            last: None,
            notes: Vec::new(),
        }
    }

    fn page(at: &str, rows: &[&str], more: bool) -> Reply {
        Reply::GeniThreads(Answer::List {
            at: at.into(),
            rows: Some(rows.iter().map(|id| row(id)).collect()),
            older: more.into(),
            finds: true,
        })
    }

    fn first() -> Library {
        let mut library = Library {
            revision: Some("v1".into()),
            ..Library::default()
        };
        library.begin("primary".into(), 1, vec![row("current")], 200);
        library
    }

    fn names(library: &Library) -> Vec<&str> {
        library
            .rows
            .iter()
            .map(|row| row.topic.id.as_str())
            .collect()
    }

    #[test]
    fn pages_are_incremental_and_never_repeat_a_conversation() {
        let mut library = first();
        library.append(page("v1", &["current", "middle"], true));
        assert_eq!(names(&library), ["current", "middle"]);
        assert_eq!(
            library.older.as_ref().unwrap().after.as_deref(),
            Some("middle")
        );
        library.append(page("v1", &["middle", "oldest"], false));
        assert_eq!(names(&library), ["current", "middle", "oldest"]);
        assert!(library.older.is_none());
    }

    /// The list doesn't get shorter while the earlier pages come again.
    #[test]
    fn a_changed_list_keeps_the_older_rows_until_they_come_again() {
        let mut library = first();
        library.append(page("v1", &["middle", "gone", "oldest"], false));
        library.revision = Some("v2".into());
        library.begin("primary".into(), 1, vec![row("new"), row("current")], 200);
        let all = ["new", "current", "middle", "gone", "oldest"];
        assert_eq!(names(&library), all);
        library.append(page("v2", &["middle"], true));
        assert_eq!(names(&library), all);
        // A pin of this window is no older page.
        library.row(&topic("pinned here")).pinned = true;
        library.append(page("v2", &["oldest"], false));
        assert_eq!(
            names(&library),
            ["pinned here", "new", "current", "middle", "oldest"]
        );
    }

    #[test]
    fn an_item_in_front_gets_its_conversation_once() {
        let mut library = first();
        let look = |library: &mut Library, reply| {
            library.find = Some(Find {
                id: library.missing().unwrap().clone(),
                since: Instant::now(),
                read: Pending::default(),
            });
            library.found(reply);
        };
        library.near = vec!["current".into(), "old".into(), "never".into()];
        assert_eq!(library.missing().unwrap(), "old");
        look(&mut library, Some(page("v1", &["old"], false)));
        assert_eq!(names(&library), ["current", "old"]);
        assert_eq!(library.missing().unwrap(), "never");
        look(&mut library, Some(page("v1", &[], false)));
        assert!(library.missing().is_none());
        assert!(library.older.is_some(), "the pages still wait for the list");
        // A changed list can have it now.
        library.begin("primary".into(), 1, vec![row("current")], 200);
        assert_eq!(library.missing().unwrap(), "never");
    }

    #[test]
    fn an_old_page_cannot_return_after_sign_out_a_list_change_or_a_repeated_cursor() {
        let mut library = first();
        library.append(page("v2", &["newer"], true));
        assert_eq!(names(&library), ["current"]);
        assert!(library.older.is_none() && library.revision.is_none());
        let mut library = first();
        library.append(page("v1", &["current"], true));
        assert!(library.older.is_none() && library.revision.is_none());
        let mut library = first();
        library.disconnect();
        library.append(page("v1", &["other account"], false));
        assert!(names(&library).is_empty());
    }

    /// The answer to the first pin does not know the second one.
    #[test]
    fn a_late_answer_never_takes_back_a_newer_pin() {
        use crate::made_up_host::Held;
        let saved = std::sync::Mutex::new(Vec::new());
        let host = Held::start(move |action| {
            let Action::GeniThreads {
                command: Command::Pin { topic, .. },
                ..
            } = action
            else {
                return None;
            };
            let mut saved = saved.lock().unwrap();
            saved.push(topic.id);
            let rows = ["a", "b"].map(|id| Row {
                pinned: saved.iter().any(|one| one == id),
                ..row(id)
            });
            Some(Reply::GeniThreads(Answer::List {
                at: saved.len().to_string(),
                rows: Some(rows.into()),
                older: 0,
                finds: true,
            }))
        });
        let (mut client, _window) = host.client();
        let connection = serde_json::json!({ "available": true, "context": "primary" });
        let mut geni = Geni {
            connection: Some(serde_json::from_value(connection).unwrap()),
            library: Library {
                available: true,
                rows: vec![row("a"), row("b")],
                ..Library::default()
            },
            ..Geni::default()
        };
        let pinned = |geni: &Geni| geni.library.rows.iter().all(|row| row.pinned);
        geni.pin(topic("a"), true);
        geni.save_library(&mut client);
        geni.pin(topic("b"), true);
        for _ in 0..20 {
            geni.save_library(&mut client);
            assert!(geni.library.saving.is_some() && pinned(&geni));
        }
        host.hold(false);
        Held::until(|| {
            geni.save_library(&mut client);
            assert!(pinned(&geni));
            geni.library.saving.is_none().then_some(())
        });
        assert_eq!(geni.library.revision.as_deref(), Some("2"));
        assert_eq!(host.asked(), ["GeniThreads", "GeniThreads"]);
    }

    #[test]
    fn reassignment_forgets_queued_notes_pins_and_pending_history_for_that_source() {
        let mut geni = Geni::default();
        let mut library = first();
        library.agents.own.insert(7, "old".into());
        library.rows.push(row("7/item"));
        library.queued = vec![
            Command::Pin {
                topic: topic("7/item"),
                pinned: true,
            },
            Command::Note {
                topic: topic("agent/7/event"),
                text: "Private".into(),
            },
            Command::Pin {
                topic: topic("other"),
                pinned: true,
            },
        ];
        geni.library = library;
        let agents = Agents {
            own: [(7, "new".into())].into_iter().collect(),
            ..Agents::default()
        };
        geni.follow_agents(agents);
        geni.library.append(page("v1", &["7/item"], false));
        assert_eq!(names(&geni.library), ["current"]);
        assert!(geni.library.revision.is_none() && geni.library.older.is_none());
        assert_eq!(geni.library.queued.len(), 1);
    }
}
