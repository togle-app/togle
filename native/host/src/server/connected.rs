//! What the device connection asks of this host. It has a thread of its own,
//! so it takes the lock of the host for each question. It writes the text of
//! the screens without that lock, and in the order in which they came.
use super::{Host, Mutex, conversations, device_shell, gate_closed};
use crate::reach_setup::{
    Answers, Caller, News, Peer, Room, Service, TerminalAccess, Terminals, Unsent, View, now,
};
use crate::save;
use anyhow::{Result, ensure};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    path::Path,
    sync::{Arc, Weak},
    time::Instant,
};
use togle_native_reach::Roster;

pub(super) struct Paired(Weak<Mutex<Host>>);

impl Paired {
    pub fn new(host: &Arc<Mutex<Host>>) -> Self {
        Self(Arc::downgrade(host))
    }
}

/// The host goes on meanwhile. A view whose device can't show its screen ends.
fn written(host: &Mutex<Host>, unsent: Unsent) -> Vec<Value> {
    let (notes, over) = unsent.written();
    if let Some(lease) = over {
        host.lock().unwrap().device_terminals.close(&lease);
    }
    notes
}

impl Service for Paired {
    fn respond(&self, folder: &Path, from: &Caller<'_>, request: Value) -> Result<Answers> {
        let Some(host) = self.0.upgrade() else {
            return Ok(Answers::default());
        };
        conversations::prepare_paired(&host, &request);
        if let Some(refusal) = conversations::end_for_device(&host, folder, from, &request) {
            return Ok(vec![refusal].into());
        }
        if let Some(answer) = device_shell::answer(&host, folder, from, &request) {
            return Ok(vec![answer].into());
        }
        let saves = save::Scope::open();
        let unsent = {
            let mut host = host.lock().unwrap();
            host.device_request(folder, from.book, from.device, from.connection, request)?
        };
        Ok(Answers {
            notes: written(&host, unsent),
            saves: saves.later(),
        })
    }

    fn news(&self, folder: &Path, book: &Roster, room: Room) -> Result<News> {
        let Some(host) = self.0.upgrade() else {
            return Ok(News::default());
        };
        let _saves = save::Scope::open();
        let news = host.lock().unwrap().paired_news(folder, book, room)?;
        let mut notes = Vec::new();
        for (view, unsent) in news.notes {
            let own = written(&host, unsent).into_iter();
            notes.extend(own.map(|note| (view.clone(), note)));
        }
        Ok(News {
            notes,
            next: news.next,
            rest: news.rest,
        })
    }

    fn left(&self, view: &View) {
        if let Some(host) = self.0.upgrade() {
            host.lock().unwrap().device_terminals.left(view);
        }
    }
}

impl Host {
    /// What paired devices hear now about the terminals that they follow.
    fn paired_news(&mut self, folder: &Path, book: &Roster, room: Room) -> Result<News<Unsent>> {
        ensure!(
            !self.shutting_down && !gate_closed(self.update_gate.as_deref()),
            "The native host is restarting"
        );
        let now = now()?;
        let mut notes = Vec::new();
        let mut views = BTreeMap::new();
        for view in self.device_terminals.views() {
            let Some(pass) = book.trusted(&view.device, now) else {
                self.device_terminals.left(&view);
                continue;
            };
            let peer = Peer {
                book,
                pass,
                now,
                connection: &view.connection,
            };
            let input = self.reach_setup.access.terminal(book, pass)?;
            let yolo = self.reach_setup.access.yolo(book, pass)?;
            let over = self.device_terminals.over(&peer, input);
            notes.extend(
                over.into_iter()
                    .map(|note| (view.clone(), Unsent::from(note))),
            );
            views.insert(view, (pass, input, yolo));
        }
        let clock = Instant::now();
        self.device_terminals.notice(&self.sessions, clock);
        let room = room.less(notes.len());
        let say = |terminals: &mut Terminals, view: &View, id: &str| {
            let &(pass, input, yolo) = views.get(view)?;
            let peer = Peer {
                book,
                pass,
                now,
                connection: &view.connection,
            };
            let access = TerminalAccess {
                input,
                yolo,
                agents: &self.cli,
            };
            terminals.news(&self.sessions, folder, &peer, &access, id)
        };
        notes.extend(self.device_terminals.speak(clock, room, say));
        let (next, rest) = self.device_terminals.due(Instant::now());
        Ok(News { notes, next, rest })
    }
}
