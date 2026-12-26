//! What the device connection asks of this host. It has a thread of its own,
//! so it takes the lock of the host for each question.
use super::{Host, Mutex, conversations, device_shell, gate_closed};
use crate::reach_setup::{Answers, Caller, News, Peer, Service, TerminalAccess, View, now};
use crate::save;
use anyhow::{Result, ensure};
use serde_json::Value;
use std::{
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
        let notes = {
            let mut host = host.lock().unwrap();
            host.device_request(folder, from.book, from.device, from.connection, request)?
        };
        Ok(Answers {
            notes,
            saves: saves.later(),
        })
    }

    fn news(&self, folder: &Path, book: &Roster, room: usize) -> Result<News> {
        let Some(host) = self.0.upgrade() else {
            return Ok(News::default());
        };
        let _saves = save::Scope::open();
        host.lock().unwrap().paired_news(folder, book, room)
    }

    fn left(&self, view: &View) {
        if let Some(host) = self.0.upgrade() {
            host.lock().unwrap().device_terminals.left(view);
        }
    }
}

impl Host {
    /// What paired devices hear now about the terminals that they follow.
    fn paired_news(&mut self, folder: &Path, book: &Roster, room: usize) -> Result<News> {
        ensure!(
            !self.shutting_down && !gate_closed(self.update_gate.as_deref()),
            "The native host is restarting"
        );
        let now = now()?;
        let mut notes = Vec::new();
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
            let access = TerminalAccess {
                input: self.reach_setup.access.terminal(book, pass)?,
                yolo: self.reach_setup.access.yolo(book, pass)?,
                agents: &self.cli,
            };
            let room = room.saturating_sub(notes.len());
            let news = self
                .device_terminals
                .news(&self.sessions, folder, &peer, &access, room);
            notes.extend(news.into_iter().map(|note| (view.clone(), note)));
        }
        let next = self.device_terminals.due(Instant::now());
        Ok(News { notes, next })
    }
}
