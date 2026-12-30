//! What the device connection asks of this host. It has a thread of its own,
//! so it takes the lock of the host for each question. It waits for a renderer
//! without that lock, and then asks the host once more. It also writes the text
//! of the screens without it, and in the order in which they came. After that
//! it takes the lock again only if someone ended a view meanwhile.
use super::{Host, Mutex, conversations, device_shell, gate_closed, terminals};
use crate::reach_setup::{
    Answers, Caller, News, Peer, Room, Service, SharedFolder, TerminalAccess, Terminals, Unsent,
    View, Written, now,
};
use crate::{process::picture::Coming, renderer::patience, save};
use anyhow::{Result, ensure};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    sync::{Arc, Weak},
    time::{Duration, Instant},
};
use togle_native_reach::Roster;

/// A picture that takes longer than this comes in a later round, and the other
/// terminals go on. A test has more time, because its computer can be busy.
const ROUND: Duration = Duration::from_millis(if cfg!(test) { 20_000 } else { 40 });

pub(super) struct Paired(Weak<Mutex<Host>>, terminals::Terminals);

impl Paired {
    pub fn new(host: &Arc<Mutex<Host>>) -> Self {
        let terminals = host.lock().unwrap().terminals.clone();
        Self(Arc::downgrade(host), terminals)
    }
}

/// Writes the text of the screens while the host goes on. Someone can end a
/// view in that time. Then the host looks once more, and also if a device can't
/// show its picture. All other notes go out without another wait for the host.
fn written(host: &Mutex<Host>, book: &Roster, notes: Vec<(View, Unsent)>) -> Vec<(View, Value)> {
    let notes = notes.into_iter();
    let notes: Vec<_> = notes.map(|(view, note)| (view, note.written())).collect();
    let settled = notes.iter().all(|(_, note)| note.settled());
    let mut host = (!settled).then(|| host.lock().unwrap());
    let mut out = Vec::new();
    for (view, note) in notes {
        let from = Caller {
            book,
            device: &view.device,
            connection: &view.connection,
        };
        let note = match &mut host {
            Some(host) => host.still_shown(&from, note),
            None => note.notes(),
        };
        out.extend(note.into_iter().map(|note| (view.clone(), note)));
    }
    out
}

impl Service for Paired {
    fn respond(&self, folder: &SharedFolder, from: &Caller<'_>, request: Value) -> Result<Answers> {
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
        // Other requests can carry an act for an agent. That one needs a look
        // at its screen of that moment.
        let shows = matches!(request["kind"].as_str(), Some("want" | "phone-read"))
            || request["kind"] == "native-geni"
                && request["request"]["operation"] == "read_attention";
        let ask = |host: &mut Host, request| {
            host.device_request(folder, from.book, from.device, from.connection, request)
        };
        let answer = || {
            if request["kind"] != "terminal-request" {
                return ask(&mut host.lock().unwrap(), request);
            }
            let mut ready = None;
            loop {
                let mut host = host.lock().unwrap();
                host.device_terminals.ready(ready);
                let said = ask(&mut host, request.clone());
                let Some(mut needs) = host.device_terminals.needs() else {
                    return said;
                };
                // Nothing happened yet. The same request comes once more, with
                // what it needs.
                drop(host);
                needs.here(Instant::now() + patience());
                ready = Some(needs);
            }
        };
        let unsent = match shows {
            true => self.1.ahead(None, answer)?,
            false => answer()?,
        };
        let view = View {
            device: from.device.to_owned(),
            connection: from.connection.to_owned(),
        };
        let notes = written(&host, from.book, vec![(view, unsent)]);
        Ok(Answers {
            notes: notes.into_iter().map(|(_, note)| note).collect(),
            saves: saves.later(),
        })
    }

    #[cfg(feature = "geni-api")]
    fn mailbox(&self, from: &Caller<'_>, request: Value) -> Result<Answers> {
        use crate::geni::goals::peer::{Fresh, Report};
        let Some(host) = self.0.upgrade() else {
            return Ok(Answers::default());
        };
        ensure!(
            request["kind"] == "native-goal-sources",
            "Unsupported device request"
        );
        togle_native_reach::check_device_protocol(&request)?;
        let saves = save::Scope::open();
        let mut host = host.lock().unwrap();
        ensure!(
            !host.shutting_down && !gate_closed(host.update_gate.as_deref()),
            "Host is restarting"
        );
        host.recover_workspace()?;
        let now = now()?;
        let Some(pass) = from.book.trusted(from.device, now) else {
            anyhow::bail!("This device’s access has ended");
        };
        let peer = Peer {
            book: from.book,
            pass,
            now,
            connection: from.connection,
        };
        let fresh = Fresh::read(&request, now)?;
        let id = fresh.id;
        let response = host
            .partner_request_from_device(None, &peer, fresh)
            .unwrap_or(Report::Denied);
        drop(host);
        Ok(Answers {
            notes: vec![
                serde_json::json!({"kind":"native-goal-sources-report","n":id,"response":response}),
            ],
            saves: saves.later(),
        })
    }

    fn news(&self, book: &Roster, room: Room) -> Result<News> {
        let Some(host) = self.0.upgrade() else {
            return Ok(News::default());
        };
        let _saves = save::Scope::open();
        let mut table = host.lock().unwrap();
        let mut asked = table.paired_asks(room);
        if !asked.is_empty() {
            drop(table);
            let until = Instant::now() + ROUND;
            for coming in asked.values_mut() {
                coming.here(until);
            }
            table = host.lock().unwrap();
        }
        let news = table.paired_news(book, room, asked)?;
        drop(table);
        Ok(News {
            notes: written(&host, book, news.notes),
            next: news.next,
            rest: news.rest,
        })
    }

    fn left(&self, view: &View) {
        if let Some(host) = self.0.upgrade() {
            let mut host = host.lock().unwrap();
            host.device_terminals.left(view);
            host.settle_terminal_sizes();
        }
    }
}

impl Host {
    /// The notes, if the device still has the view of the screen in them.
    /// Its right only decides which refusal it hears instead.
    fn still_shown(&mut self, from: &Caller<'_>, note: Written) -> Vec<Value> {
        let Some(lease) = note.lease() else {
            return note.notes();
        };
        if self.device_terminals.holds(lease, from) {
            if note.ends() {
                self.device_terminals.close(lease);
                self.settle_terminal_sizes();
            }
            return note.notes();
        }
        let pass = now().ok().and_then(|at| from.book.trusted(from.device, at));
        let input = pass.is_some_and(|pass| {
            let may = self.reach_setup.access.terminal(from.book, pass);
            may.unwrap_or(false)
        });
        note.withheld(input)
    }

    /// What `paired_news` needs first. That one looks at the rights.
    fn paired_asks(&mut self, room: Room) -> BTreeMap<String, Coming> {
        if self.shutting_down || gate_closed(self.update_gate.as_deref()) {
            return BTreeMap::new();
        }
        let terminals = &mut self.device_terminals;
        terminals.asks(&self.sessions, Instant::now(), room)
    }

    /// What paired devices hear now about the terminals that they follow.
    fn paired_news(
        &mut self,
        book: &Roster,
        room: Room,
        mut asked: BTreeMap<String, Coming>,
    ) -> Result<News<Unsent>> {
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
                self.clear_paired_grids(&view.device);
                self.settle_terminal_sizes();
                continue;
            };
            let Some(folder) = SharedFolder::for_peer(book, pass) else {
                self.device_terminals.left(&view);
                self.clear_paired_grids(&view.device);
                self.settle_terminal_sizes();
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
            let agent_usage = self
                .reach_setup
                .access
                .project(
                    book,
                    pass,
                    &folder,
                    togle_session::WorkspaceView::AgentUsage,
                )
                .unwrap_or(false);
            let over = self.device_terminals.over(&peer, input);
            notes.extend(
                over.into_iter()
                    .map(|note| (view.clone(), Unsent::from(note))),
            );
            views.insert(view, (pass, input, yolo, agent_usage, folder));
        }
        let clock = Instant::now();
        let room = room.less(notes.len());
        let say = |terminals: &mut Terminals, view: &View, id: &str| {
            let &(pass, input, yolo, agent_usage, ref folder) = views.get(view)?;
            let peer = Peer {
                book,
                pass,
                now,
                connection: &view.connection,
            };
            let access = TerminalAccess {
                input,
                yolo,
                agent_usage,
                agents: &self.cli,
            };
            terminals.news(&self.sessions, folder, &peer, &access, id, asked.remove(id))
        };
        notes.extend(self.device_terminals.speak(clock, room, say));
        let (next, rest) = self.device_terminals.due(Instant::now());
        Ok(News { notes, next, rest })
    }
}
