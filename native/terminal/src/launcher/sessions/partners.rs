//! Message history and optional progress sharing. Submit each change once.
//! An unanswered write is never repeated. Read the host's state again.
mod rooms;
use super::super::{Launcher, computers::Place, refresh::Pending};
use eframe::egui::Context;
use std::{
    sync::mpsc::{Receiver, TryRecvError, sync_channel},
    time::{Duration, Instant},
};
use togle_native_host::Client;
use togle_native_terminal::{
    pages::partners::{self, Panel, Press, Selection},
    view,
};
use togle_session::{
    Action, Reply,
    collab::{Letter, Request, Response, View},
};

const UNAVAILABLE: &str = "Couldn’t load agent messages. Togle will try again.";
const UNCONFIRMED: &str =
    "Couldn’t confirm the change. Check progress sharing or the message status.";

#[derive(Default)]
pub(in crate::launcher) struct Partners {
    rooms: rooms::Rooms,
    open: Option<Open>,
    pending: Pending,
    next: Option<Instant>,
    review: Option<Notice>,
    last_message: Option<String>,
    /// Messages that wait for a person, the newest first.
    held: Vec<Letter>,
    unread: Vec<(u64, usize)>,
}

struct Notice {
    session: u64,
    until: Instant,
}

struct Open {
    session: u64,
    selection: Selection,
    view: Option<Box<View>>,
    problem: Option<String>,
    writing: Option<Receiver<Result<(), String>>>,
}

/// The session of this computer where a person decides about the message.
fn shows(letter: &Letter) -> u64 {
    if letter.from.key.host.is_none() {
        letter.from.key.session
    } else {
        letter.to.key.session
    }
}

fn action(request: Request) -> Action {
    Action::SessionPartners { request }
}

/// The UI sends changes over a different connection from the sidebar reads.
/// Losing that connection after sending must not repeat an approval.
fn change(ctx: &Context, client: &Client, request: Request) -> Receiver<Result<(), String>> {
    let (send, receive) = sync_channel(1);
    let path = client.endpoint().to_owned();
    let ctx = ctx.clone();
    let _ = std::thread::Builder::new()
        .name("session-access".into())
        .spawn(move || {
            let reply = Client::connect(&path).and_then(|mut client| {
                client.call(Action::HostInfo)?;
                if !client.supports_session_tools() {
                    return Ok(Reply::Error("Update Togle to view agent messages.".into()));
                }
                client.call(action(request))
            });
            let result = match reply {
                Ok(Reply::SessionPartners(Response::Done)) => Ok(()),
                Ok(Reply::SessionPartners(Response::Refused { text }) | Reply::Error(text)) => {
                    Err(text)
                }
                _ => Err(UNCONFIRMED.to_owned()),
            };
            let _ = send.send(result);
            ctx.request_repaint();
        });
    receive
}

impl Partners {
    fn refresh(&mut self) {
        self.pending.cancel();
        self.next = Some(Instant::now());
    }

    fn visit(&mut self, session: Option<u64>) {
        self.review = None;
        self.open = session.map(|session| Open {
            session,
            view: None,
            selection: Selection::default(),
            writing: None,
            problem: None,
        });
        self.refresh();
    }

    /// The messages that wait for a person, each with the session of this
    /// computer that shows it. They stay among the decisions after the short
    /// notice is gone.
    pub(in crate::launcher) fn held(&self) -> impl Iterator<Item = (u64, &Letter)> {
        self.held.iter().map(|letter| (shows(letter), letter))
    }

    pub(in crate::launcher) fn pending_mail(&self) -> impl Iterator<Item = (u64, usize)> + '_ {
        self.unread.iter().copied()
    }

    pub(in crate::launcher) fn unread(&self, session: u64) -> usize {
        self.unread
            .iter()
            .find(|(id, _)| *id == session)
            .map_or(0, |(_, count)| *count)
    }

    fn notice(&mut self, letters: Vec<Letter>) {
        self.held = letters;
        let letters = &self.held;
        let Some(letter) = letters.first() else {
            self.last_message = None;
            self.review = None;
            return;
        };
        if self.last_message.as_ref() != Some(&letter.id) {
            self.last_message = Some(letter.id.clone());
            self.review = Some(Notice {
                session: shows(letter),
                until: Instant::now() + view::note_stays(true),
            });
        }
    }

    fn poll(&mut self, ctx: &Context, client: &Client) {
        if let Some(page) = self.open.as_mut()
            && let Some(saving) = &page.writing
        {
            page.problem = match saving.try_recv() {
                Ok(result) => result.err(),
                Err(TryRecvError::Disconnected) => Some(UNCONFIRMED.into()),
                Err(TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(100));
                    return;
                }
            };
            page.writing = None;
            page.view = None;
            self.refresh();
        }
        let now = Instant::now();
        let due = *self.next.get_or_insert(now);
        if let Some(delay) = due
            .checked_duration_since(now)
            .filter(|delay| !delay.is_zero())
        {
            ctx.request_repaint_after(delay);
            return;
        }
        let session = self.open.as_ref().map(|page| page.session);
        let browse = self.open.as_ref().and_then(|page| page.selection.browse());
        let reply = self.pending.poll_all(ctx, client, due, || {
            vec![action(match session {
                Some(session) => Request::Open { session, browse },
                None => Request::Held,
            })]
        });
        let Some(reply) = reply.and_then(|mut replies| replies.pop()) else {
            if self.pending.stale()
                && let Some(page) = self.open.as_mut()
            {
                page.problem = Some(UNAVAILABLE.into());
                page.view = None;
            }
            return;
        };
        let interval = Duration::from_secs(if session.is_some() { 2 } else { 6 });
        self.next = Some(now + interval);
        ctx.request_repaint_after(interval);
        if let Some(page) = self.open.as_mut() {
            match reply {
                Reply::SessionPartners(Response::Open { view }) if view.session == page.session => {
                    if page.problem.as_deref() == Some(UNAVAILABLE) {
                        page.problem = None;
                    }
                    if view.setup.checking_paired {
                        let delay = Duration::from_millis(400);
                        self.next = Some(now + delay);
                        ctx.request_repaint_after(delay);
                    }
                    page.selection.searching = false;
                    page.view = Some(view);
                }
                Reply::SessionPartners(Response::Refused { text }) | Reply::Error(text) => {
                    page.problem = Some(text);
                    page.view = None;
                }
                _ => {
                    page.problem = Some(UNAVAILABLE.into());
                    page.view = None;
                }
            }
        } else if let Reply::SessionPartners(Response::Held { letters, unread }) = reply {
            self.unread = unread;
            self.notice(letters);
        }
    }
}

impl Launcher {
    pub(in crate::launcher) fn open_partners(&mut self, ctx: &Context, session: u64) {
        self.partners.visit(Some(session));
        ctx.request_repaint();
    }

    pub(super) fn show_partners(&mut self, ctx: &Context) {
        if !self.client.supports_session_tools() {
            return;
        }
        if self.partners.open.is_none() && !self.sessions.iter().any(|row| row.cli.is_some()) {
            return;
        }
        self.partners.poll(ctx, &self.client);
        let Some(page) = &mut self.partners.open else {
            if let Some(notice) = &self.partners.review {
                let now = Instant::now();
                if now >= notice.until {
                    self.partners.review = None;
                } else if !self.agents.dialogs.has_note() {
                    ctx.request_repaint_after(notice.until - now);
                    let seen = view::toast(
                        ctx,
                        view::narrow(ctx),
                        "An agent message needs your review",
                        Some(("Review", true)),
                        false,
                    );
                    match seen.actions.first() {
                        Some(true) => self.open_partners(ctx, notice.session),
                        Some(false) => self.partners.review = None,
                        None => {}
                    }
                }
            }
            return;
        };
        let session = page.session;
        let title = self
            .sessions
            .iter()
            .find(|row| row.id == session)
            .map(|row| self.agents.title(row))
            .unwrap_or_else(|| "Session".to_owned());
        let filter = page.selection.filter.clone();
        let panel = Panel {
            title: &title,
            view: page.view.as_deref(),
            selection: &mut page.selection,
            busy: page.writing.is_some(),
            problem: page.problem.as_deref(),
        };
        let press = partners::show(ctx, session, panel).into_iter().next();
        if filter != page.selection.filter {
            page.selection.page = 0;
            page.selection.searching = true;
            self.partners.pending.cancel();
            let delay = Duration::from_millis(160);
            self.partners.next = Some(Instant::now() + delay);
            ctx.request_repaint_after(delay);
        }
        let Some(press) = press else {
            return;
        };
        ctx.request_repaint();
        match press {
            Press::Close => self.partners.visit(None),
            Press::Teams => {
                self.partners.visit(None);
                self.partners.rooms.for_session(session);
                self.turn_to(ctx, crate::launcher::Page::Teams);
            }
            Press::Manage => {
                self.partners.visit(None);
                self.make_lead(ctx, Place::Local(session));
            }
            Press::Request(request) => {
                if page.writing.is_none() {
                    page.problem = None;
                    page.writing = Some(change(ctx, &self.client, request));
                    self.partners.pending.cancel();
                }
            }
            press => {
                page.selection.searching = matches!(press, Press::Next | Press::Previous);
                page.selection.choose(press);
                self.partners.refresh();
            }
        }
    }
}
