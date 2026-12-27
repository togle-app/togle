//! New session on a paired computer. The dialog is the one of this computer,
//! and the other one says what can start there.
use super::Launcher;
use crate::{
    devices::Reach,
    launcher::{agents::Spot, refresh},
};
use eframe::egui::Context;
use std::{
    io,
    time::{Duration, Instant},
};
use togle_native_host::Client;
use togle_native_terminal::{
    lend,
    new_session::{Around, Asker, Carried, Done, Fixed, NewSession},
    pages::tree::start::Kind,
};
use togle_session::{Action, Reply};

/// How soon the answer of the computer is looked for again.
const AGAIN: Duration = Duration::from_millis(200);
/// How long its answer can take.
const PATIENCE: Duration = Duration::from_secs(42);
/// How often the dialog looks what the computer reported.
const LOOK: Duration = Duration::from_secs(1);

pub(super) struct Elsewhere {
    dialog: NewSession,
    /// The name of the computer when it answered last.
    computer: String,
    /// The request on its way, and since when.
    ticket: Option<(u64, Instant)>,
    /// Someone closed the dialog while the session starts. It shows again when
    /// the computer refuses it.
    closed: bool,
}

/// What the dialog says about a request without an answer.
fn problem(reply: io::Result<Reply>) -> Option<String> {
    match reply {
        Ok(Reply::Error(error)) => Some(error),
        _ => None,
    }
}

impl Elsewhere {
    /// Sends what the dialog needs next and takes the answer. Returns the key
    /// of the session once it runs.
    fn follow(&mut self, ctx: &Context, client: &mut Client) -> Option<String> {
        if self.ticket.is_none()
            && let Some(request) = self.dialog.next(Instant::now())
        {
            let device = self.dialog.host().to_owned();
            let action = Action::StartDeviceAgentRequest { device, request };
            match refresh::change(client, action) {
                Ok(Reply::DeviceReadTicket(ticket)) => {
                    self.ticket = Some((ticket, Instant::now()));
                }
                reply => self.dialog.failed(problem(reply)),
            }
        }
        let (ticket, since) = self.ticket?;
        ctx.request_repaint_after(AGAIN);
        let reply = refresh::call(client, Action::DeviceRead { ticket });
        if matches!(reply, Ok(Reply::DeviceReadPending)) && since.elapsed() < PATIENCE {
            return None;
        }
        self.ticket = None;
        ctx.request_repaint();
        match reply {
            Ok(Reply::DeviceAgentResult(answer)) => self.dialog.answered(answer),
            reply => {
                self.dialog.failed(problem(reply));
                None
            }
        }
    }
}

impl super::Leading {
    /// A session starts on another computer, or a folder is made there.
    pub(in crate::launcher) fn changes_elsewhere(&self) -> bool {
        self.elsewhere
            .as_ref()
            .is_some_and(|open| open.dialog.changes())
    }
}

impl Launcher {
    /// Opens New session for a paired computer. `spot` says where it starts.
    pub(super) fn open_elsewhere(&mut self, ctx: &Context, device: String, spot: Spot, kind: Kind) {
        // Only the names inside the folder that the computer shares count.
        let path = spot.path.map(|path| path.replace('\\', "/"));
        let path = path.map(|path| path.trim_matches('/').to_owned());
        if kind == Kind::Geni && self.geni_computers().contains(&device) {
            let there = (device, path.unwrap_or_default());
            self.lead_elsewhere(ctx, there, Carried::default());
            return;
        }
        let carried = Carried {
            terminal: kind == Kind::Terminal,
            ..Carried::default()
        };
        let dialog = NewSession::with(device, carried);
        self.show_there(
            ctx,
            match (path, spot.group) {
                (Some(path), _) => dialog.at(Fixed::Folder {
                    path,
                    account: spot.account.unwrap_or_default(),
                }),
                (None, Some(target)) => dialog.at(Fixed::Project {
                    name: target.group.name,
                    member: target.group.member,
                    revision: target.revision,
                }),
                (None, None) => dialog,
            },
        );
    }

    /// The same with what someone chose for this computer or for Geni.
    pub(super) fn start_elsewhere(
        &mut self,
        ctx: &Context,
        device: String,
        folder: Option<String>,
        carried: Carried,
    ) {
        let dialog = NewSession::with(device, carried);
        let dialog = match folder {
            Some(folder) => dialog.inside(folder),
            None => dialog,
        };
        self.show_there(ctx, dialog);
    }

    fn show_there(&mut self, ctx: &Context, dialog: NewSession) {
        ctx.request_repaint();
        // One start at a time, so that nobody starts a session twice.
        if let Some(open) = &mut self.leading.elsewhere
            && open.closed
            && open.dialog.host() == dialog.host()
        {
            open.closed = false;
            return;
        }
        self.leading.form = None;
        self.leading.elsewhere = Some(Elsewhere {
            computer: self.paired_name(dialog.host()),
            dialog,
            ticket: None,
            closed: false,
        });
    }

    /// Shows the dialog. It stays until the computer says that the session
    /// runs, so nothing that someone chose gets lost.
    pub(super) fn show_elsewhere(&mut self, ctx: &Context) {
        lend::open(
            self,
            |window| &mut window.leading.elsewhere,
            |window, open| window.draw_elsewhere(ctx, open),
        );
    }

    /// Returns whether the dialog stays.
    fn draw_elsewhere(&mut self, ctx: &Context, open: &mut Elsewhere) -> bool {
        let device = open.dialog.host().to_owned();
        if let Some(key) = open.follow(ctx, &mut self.client) {
            // Someone went on meanwhile and stays there.
            if open.closed {
                let words = format!("Session started on {}", open.computer);
                self.leading.say(words);
                return false;
            }
            self.reveal_session(ctx);
            self.paired.reveal(&mut self.client, device, key);
            self.suspend_local();
            return false;
        }
        ctx.request_repaint_after(LOOK);
        open.closed &= open.dialog.starting();
        if open.closed {
            return true;
        }
        let project = open.dialog.project();
        let target = project.and_then(|member| self.paired.project(&device, member));
        let gone = project.is_some() && target.is_none();
        if let Some(target) = target {
            open.dialog.renew(target.revision);
        }
        let (mut server, mut taken) = (false, Vec::new());
        let listed = self.paired.listed(true);
        let closed = match listed.iter().find(|one| one.host.device == device) {
            None => Some(format!(
                "{} is not paired with this computer any more.",
                open.computer
            )),
            Some(one) => {
                let name = &one.host.name;
                open.computer.clone_from(name);
                server = one.host.server;
                let titles = one.rows.iter();
                let titles = titles.map(|row| one.names.display(&row.key, &row.title).to_owned());
                taken.extend(titles);
                match one.reach {
                    Reach::Online if !one.starts => Some(format!(
                        "{name} does not let this computer start an agent now."
                    )),
                    Reach::Online if gone => Some(format!(
                        "{name} does not share this project with this computer any more."
                    )),
                    Reach::Online | Reach::Connecting => None,
                    Reach::Offline => Some(format!("{name} is offline.")),
                    Reach::Update => Some(format!(
                        "Update Togle on {name} and on this computer to start a session there."
                    )),
                }
            }
        };
        drop(listed);
        // This computer comes first.
        let mut others = vec![(None, self.here())];
        let hosts = self.paired.session_hosts().into_iter();
        let hosts = hosts.filter(|(id, ..)| *id != device);
        others.extend(hosts.map(|(id, name, _)| (Some(id.to_owned()), name.to_owned())));
        let names: Vec<_> = others.iter().map(|(_, name)| name.clone()).collect();
        let around = Around {
            computer: &open.computer,
            server,
            asker: Asker::Computer,
            others: &names,
            geni: self.geni_computers().contains(&device),
            closed,
            taken: &taken,
        };
        match open.dialog.show(ctx, &around) {
            None => return true,
            Some(Done::Closed) if open.dialog.starting() => {
                open.closed = true;
                return true;
            }
            Some(Done::Closed) => {}
            Some(Done::Profiles) => self.open_profiles(ctx, Some(device)),
            Some(Done::Geni) => {
                let folder = open.dialog.folder().unwrap_or_default().to_owned();
                self.lead_elsewhere(ctx, (device, folder), open.dialog.carries());
            }
            Some(Done::Computer(index)) => {
                let carried = open.dialog.carries();
                match others.into_iter().nth(index) {
                    Some((Some(other), _)) => self.start_elsewhere(ctx, other, None, carried),
                    _ => self.start_here(ctx, carried),
                }
            }
        }
        false
    }
}
