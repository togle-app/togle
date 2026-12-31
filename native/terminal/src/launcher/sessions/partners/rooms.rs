//! The Teams page has its own read connection. Leaving a terminal open
//! or changing rooms must not replace its draft or duplicate a send.
use super::{
    Client, Context, Duration, Instant, Launcher, Pending, Place, Receiver, Reply, Response,
    TryRecvError, action, change,
    partners::{RoomAction, TeamRooms},
};
use eframe::egui;
use togle_session::teams::Setup;

const OFFLINE: &str = "Waiting for the session host. Your draft is here.";
const UNCERTAIN: &str = "Checking whether the host saved your change. Your draft is here.";

#[derive(Default)]
pub(super) struct Rooms {
    page: TeamRooms,
    setup: Option<Box<Setup>>,
    loading: Pending,
    next: Option<Instant>,
    writing: Option<Receiver<Result<(), String>>>,
    waiting_for_read: bool,
    problem: Option<String>,
    stale: bool,
}

impl Rooms {
    fn refresh(&mut self) {
        self.loading.cancel();
        self.next = None;
        self.waiting_for_read = true;
    }

    pub(super) fn for_session(&mut self, session: u64) {
        self.page.for_session(session);
        self.refresh();
    }

    fn poll(&mut self, ctx: &Context, client: &Client) {
        if let Some(writing) = &self.writing {
            match writing.try_recv() {
                Err(TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(100));
                    return;
                }
                Ok(Ok(())) => {
                    self.page.acknowledged();
                    self.problem = None;
                }
                Ok(Err(reason)) => self.problem = Some(reason),
                Err(TryRecvError::Disconnected) => self.problem = Some(UNCERTAIN.into()),
            }
            self.writing = None;
            self.refresh();
        }
        let now = Instant::now();
        let due = *self.next.get_or_insert(now);
        if due > now {
            ctx.request_repaint_after(due - now);
            return;
        }
        let request = self.page.request();
        let replies = self
            .loading
            .poll_all(ctx, client, due, || vec![action(request.clone())]);
        let Some(reply) = replies.and_then(|mut r| r.pop()) else {
            if self.loading.stale() {
                self.stale = true;
            }
            return;
        };
        let mut delay = Duration::from_secs(2);
        match reply {
            Reply::SessionPartners(Response::TeamRooms {
                setup,
                info,
                older,
                active,
            }) => {
                self.page.room_info(*info);
                self.stale = false;
                self.waiting_for_read = false;
                if self.page.refreshed(&setup, older, active) {
                    self.problem = None;
                }
                if self.page.request() != request {
                    self.refresh();
                    ctx.request_repaint();
                } else if setup.checking_paired || active {
                    delay = Duration::from_millis(650);
                }
                self.setup = Some(setup);
            }
            Reply::SessionPartners(Response::Refused { text }) | Reply::Error(text) => {
                self.problem = Some(text);
                self.stale = true;
            }
            _ => self.stale = true,
        }
        self.next = Some(if self.waiting_for_read && !self.stale {
            now
        } else {
            now + delay
        });
        ctx.request_repaint_after(delay);
    }
}

impl Launcher {
    pub(in crate::launcher) fn show_teams(&mut self, ctx: &Context) {
        let rooms = &mut self.partners.rooms;
        let supported = self.client.supports_session_tools();
        if supported {
            rooms.poll(ctx, &self.client);
        }
        let before = rooms.page.request();
        let event = egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| {
                if !supported || rooms.setup.is_none() {
                    ui.vertical_centered(|ui| {
                        ui.add_space(ui.available_height() * 0.32);
                        ui.heading("Teams");
                        if !supported {
                            ui.label("Update Togle and the session host to open Teams.");
                        } else if rooms.stale {
                            ui.label(rooms.problem.as_deref().unwrap_or(OFFLINE));
                        } else {
                            ui.spinner();
                        }
                    });
                    return None;
                }
                let problem = if rooms.stale {
                    Some(OFFLINE)
                } else {
                    rooms.problem.as_deref()
                };
                rooms.page.show(
                    ui,
                    rooms.setup.as_deref()?,
                    rooms.stale || rooms.waiting_for_read || rooms.writing.is_some(),
                    problem,
                )
            })
            .inner;
        if before != rooms.page.request() {
            rooms.refresh();
            ctx.request_repaint();
        }
        match event {
            Some(RoomAction::Change(request)) if rooms.writing.is_none() => {
                rooms.problem = None;
                rooms.loading.cancel();
                rooms.writing = Some(change(ctx, &self.client, request));
                ctx.request_repaint();
            }
            Some(RoomAction::OpenLead(session)) => self.show_place(ctx, Place::Local(session)),
            _ => {}
        }
    }
}
