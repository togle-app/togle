//! The "Add device" sheet. A worker holds the invitation open on its own
//! connection, so it goes on while someone sends the code from another app.
use super::{Operation, Phone, now, share};
use anyhow::Result;
use eframe::egui::{Context, Id};
use std::{
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};
use togle_native_reach::{DeviceInvite, DeviceReader, DeviceUpdateRequired, InviteStep};
use togle_native_terminal::{
    pages::{
        route::warning,
        tree::form::{Choices, Fields, Took},
    },
    view::{self, Dialog, Look},
};
use zeroize::Zeroizing;

const AGAIN: &str = "Try creating a new invitation.";

/// How far the invitation got. It holds the code, so it is never logged.
#[derive(Clone)]
enum Stage {
    Creating,
    Open {
        code: Zeroizing<String>,
        expires: u64,
    },
    /// Another device entered the code.
    Checking,
    Review(String),
    Adding(String),
    Added(String),
    Failed(String),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Wish {
    Wait,
    Add,
    Cancel,
}

/// Suggestions exist only while this invitation is open. A search is
/// not a pairing decision. Only tapping a result pins its name for review.
#[derive(Default)]
struct Computers {
    query: String,
    chosen: Option<String>,
    names: Vec<String>,
    checked: Option<Instant>,
    looking: bool,
}

impl Computers {
    fn field() -> Id {
        Id::new("add-device").with("computer")
    }

    fn options(&mut self, names: Vec<String>, members: &[(String, String)]) {
        self.names.clear();
        for name in names {
            let used = members
                .iter()
                .map(|(_, name)| name.as_str())
                .chain(self.names.iter().map(String::as_str));
            if togle_session::device_name_problem(&name, used).is_none() {
                self.names.push(name);
            }
        }
        self.looking = false;
    }

    fn pick(&mut self, ctx: &Context, place: Option<eframe::egui::Rect>) {
        if self.chosen.as_ref() != Some(&self.query) {
            self.chosen = None;
        }
        let at = self
            .names
            .iter()
            .position(|name| Some(name) == self.chosen.as_ref());
        let choices = Choices::new(self.names.iter().cloned(), at);
        let query = self.query.trim().to_lowercase();
        let fits = |name: &str| self.chosen.is_some() || name.to_lowercase().contains(&query);
        if let Some(Took::One(index)) = choices.suggest(ctx, Self::field(), place, fits) {
            self.query.clone_from(&choices.options[index]);
            self.chosen = Some(self.query.clone());
            ctx.memory_mut(|m| m.surrender_focus(Self::field()));
            ctx.request_repaint();
        }
    }
}

struct Progress {
    stage: Stage,
    computers: Computers,
    wish: Wish,
    /// The worker has it.
    started: bool,
    /// Something went wrong beside the invitation, which stays open.
    problem: Option<String>,
}

/// Shared by the sheet and the worker that holds the invitation open.
#[derive(Clone)]
pub(super) struct Invitation {
    /// The name of the managing computer.
    owner: Arc<str>,
    progress: Arc<Mutex<Progress>>,
}

/// What the worker needs from an open invitation.
trait Held {
    fn poll(&mut self) -> Result<Option<InviteStep>>;
    fn approve(&mut self) -> Result<()>;
    fn cancel(self);
}

impl Held for DeviceInvite {
    fn poll(&mut self) -> Result<Option<InviteStep>> {
        DeviceInvite::poll(self)
    }

    fn approve(&mut self) -> Result<()> {
        DeviceInvite::approve(self)
    }

    fn cancel(self) {
        DeviceInvite::cancel(self);
    }
}

impl Invitation {
    fn new(owner: &str) -> Self {
        Self {
            owner: owner.into(),
            progress: Arc::new(Mutex::new(Progress {
                stage: Stage::Creating,
                computers: Computers::default(),
                wish: Wish::Wait,
                started: false,
                problem: None,
            })),
        }
    }

    fn progress(&self) -> MutexGuard<'_, Progress> {
        self.progress.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The worker reports a step. After "Cancel" nothing changes any more.
    fn step(&self, stage: Stage) {
        let mut progress = self.progress();
        if progress.wish != Wish::Cancel {
            progress.stage = stage;
            progress.problem = None;
        }
    }

    /// The person agreed to the device on the screen.
    fn add(&self) {
        let mut progress = self.progress();
        if let Stage::Review(name) = &progress.stage {
            progress.stage = Stage::Adding(name.clone());
            progress.wish = Wish::Add;
        }
    }

    fn cancel(&self) {
        self.progress().wish = Wish::Cancel;
    }

    /// Ends the invitation and says why.
    pub(super) fn fail(&self, problem: &str) {
        let mut progress = self.progress();
        progress.stage = Stage::Failed(problem.to_owned());
        progress.wish = Wish::Cancel;
        progress.problem = None;
    }

    /// The worker still has it.
    pub(super) fn is_running(&self) -> bool {
        let progress = self.progress();
        progress.started && !matches!(progress.stage, Stage::Added(_) | Stage::Failed(_))
    }

    /// Runs until the device is in, someone cancels or it fails. Says whether
    /// the group has a new device.
    pub(super) fn run(&self, connected: Result<DeviceReader>) -> bool {
        let opened = connected.and_then(DeviceReader::invite);
        let result = opened.and_then(|invite| {
            self.step(Stage::Open {
                code: Zeroizing::new(invite.code().to_owned()),
                expires: invite.expires(),
            });
            self.hold(invite)
        });
        result.unwrap_or_else(|error| {
            self.step(Stage::Failed(self.words(&error)));
            false
        })
    }

    fn hold(&self, mut invite: impl Held) -> Result<bool> {
        let mut asked = false;
        loop {
            let wish = self.progress().wish;
            match wish {
                Wish::Cancel => {
                    invite.cancel();
                    return Ok(false);
                }
                Wish::Add if !asked => {
                    invite.approve()?;
                    asked = true;
                }
                Wish::Add | Wish::Wait => {}
            }
            match invite.poll()? {
                Some(InviteStep::Joined) => self.step(Stage::Checking),
                Some(InviteStep::Review { name, kind }) => {
                    let selected = self.progress().computers.chosen.clone();
                    if let Some(expected) = selected
                        && (expected != name || kind != togle_native_reach::DeviceKind::Computer)
                    {
                        invite.cancel();
                        self.fail(&format!("You chose “{expected}”. The reply didn’t match. Check the computer name and try again."));
                        return Ok(false);
                    }
                    self.step(Stage::Review(name));
                }
                Some(InviteStep::Added) => {
                    let name = match &self.progress().stage {
                        Stage::Adding(name) | Stage::Review(name) => name.clone(),
                        _ => "The device".into(),
                    };
                    self.step(Stage::Added(name));
                    return Ok(true);
                }
                None => {}
            }
        }
    }

    fn words(&self, error: &anyhow::Error) -> String {
        let owner = &self.owner;
        let text = error.to_string();
        if error.is::<DeviceUpdateRequired>() {
            format!("Update Togle on {owner} to add a device.")
        } else if matches!(
            text.as_str(),
            "This host is offline" | "The host did not reply"
        ) {
            format!("Open Togle on {owner} to add a device.")
        } else if text.is_empty() {
            AGAIN.into()
        } else {
            text
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Press {
    Share,
    Add,
    Close,
}

/// The dialog of this step. `problem` is what went wrong meanwhile.
fn dialog<'a>(
    form: Fields,
    stage: &Stage,
    problem: Option<&str>,
    computers: &'a mut Computers,
) -> Dialog<'a, Press> {
    let p = form.p;
    let button = |look, words: &str, press| view::btn(p, look, words).reach(44.).on(press);
    let main = |words: &str, press| button(Look::Primary, words, press);
    let cancel = || button(Look::Outline, "Cancel invitation", Press::Close);
    let done = || button(Look::Soft, "Done", Press::Close);
    let asks = |name: &str| {
        let shares = "It will share this phone’s access to your devices.";
        vec![format!("Add {name}?"), shares.to_owned()]
    };
    let (words, footer) = match stage {
        Stage::Creating => (vec!["Creating an invitation…".to_owned()], vec![cancel()]),
        Stage::Open { .. } => (
            vec!["Open Togle on the other device and paste this invitation.".to_owned()],
            vec![cancel(), main("Share invitation", Press::Share)],
        ),
        Stage::Checking => (vec!["Checking the new device…".to_owned()], vec![cancel()]),
        Stage::Review(name) => (asks(name), vec![cancel(), main("Add device", Press::Add)]),
        // The managing computer decides now.
        Stage::Adding(name) => (
            asks(name),
            vec![
                cancel().disabled(true),
                main("Adding…", Press::Add).disabled(true),
            ],
        ),
        Stage::Added(name) => (vec![format!("{name} was added.")], vec![done()]),
        Stage::Failed(_) => (Vec::new(), vec![done()]),
    };
    let failed = match stage {
        Stage::Failed(why) => Some(why.as_str()),
        _ => problem,
    };
    let title = match stage {
        Stage::Added(_) => "Device added",
        _ => "Add device",
    };
    let mut body = form.rows();
    if matches!(stage, Stage::Open { .. })
        && (!computers.names.is_empty() || computers.chosen.is_some())
    {
        let label = "Computer (optional)";
        let names = form.input(
            Computers::field(),
            label,
            &mut computers.query,
            "Find a signed-in computer",
        );
        body = body.kid(view::para(label)).kid(names.id("computer"));
        if let Some(expected) = &computers.chosen {
            body = body.kid(form.quiet(format!("Check the reply against “{expected}”.")));
        }
    }
    Dialog {
        title: title.to_owned(),
        width: 478.,
        body: body
            .kids(words.into_iter().map(view::para))
            .maybe(failed.map(|why| warning(p, why).m(0.).alert())),
        footer,
        close: Press::Close,
    }
}

impl Phone {
    pub(super) fn add_device(&mut self) {
        let owner = self.drafts_scope.as_ref().map(|scope| scope[1].as_str());
        let name = self.agents.host(owner.unwrap_or_default()).name;
        self.invite = Some(Invitation::new(name));
    }

    /// Opens the invitation once no other request uses the connection.
    pub(super) fn start_invitation(&mut self) {
        let Some(invite) = self.invite.clone() else {
            return;
        };
        if self.pending.is_some() || invite.progress().started {
            return;
        }
        invite.progress().started = true;
        let Some(scope) = &self.drafts_scope else {
            invite.fail("Connect this phone to Togle before creating an invitation.");
            return;
        };
        let owner = scope[1].clone();
        self.run(Operation::Invite(owner, invite.clone()));
        self.refresh_in_background = self.pending.is_some();
        if self.pending.is_none() {
            invite.fail(AGAIN);
        }
    }

    /// Refreshing suggestions never holds up creating or sharing the code.
    fn find_computers(&self, ctx: &Context, invite: &Invitation) {
        let Some(scope) = &self.drafts_scope else {
            return;
        };
        let delay = Duration::from_secs(5);
        let mut progress = invite.progress();
        if !matches!(progress.stage, Stage::Creating | Stage::Open { .. }) {
            return;
        }
        let chooser = &mut progress.computers;
        if chooser.looking || chooser.chosen.is_some() {
            return;
        }
        ctx.request_repaint_after(delay);
        if chooser.checked.is_some_and(|at| at.elapsed() < delay) {
            return;
        }
        chooser.checked = Some(Instant::now());
        let member = invite.clone();
        let members = self.devices.clone();
        let (root, user, ctx) = (self.store.clone(), scope[0].clone(), ctx.clone());
        chooser.looking = std::thread::Builder::new()
            .name("togle-signed-in-computers".into())
            .spawn(move || {
                let names = super::connection::account_computers(&root, &user).unwrap_or_default();
                member.progress().computers.options(names, &members);
                ctx.request_repaint();
            })
            .is_ok();
    }

    pub(super) fn show_invitation(&mut self, ctx: &Context, frame: &eframe::Frame) {
        let Some(invite) = self.invite.clone() else {
            return;
        };
        self.find_computers(ctx, &invite);
        let (stage, press) = {
            let mut progress = invite.progress();
            let stage = progress.stage.clone();
            let problem = progress.problem.clone();
            let form = Fields::new(ctx);
            let computers = &mut progress.computers;
            let shown = dialog(form, &stage, problem.as_deref(), computers);
            let seen = view::dialog(ctx, Id::new("add-device"), form.narrow, shown);
            if matches!(stage, Stage::Open { .. }) {
                computers.pick(ctx, seen.place("computer"));
            }
            (stage, seen.actions.into_iter().next())
        };
        match press {
            Some(Press::Add) => invite.add(),
            Some(Press::Share) => {
                if let Stage::Open { code, expires } = &stage {
                    if now().is_ok_and(|now| *expires <= now) {
                        invite.fail("This invitation expired. Create a new one.");
                    } else if let Err(error) = self.share_text(frame, code) {
                        invite.progress().problem = Some(error.to_string());
                    }
                }
            }
            // The answer of the managing computer still has to reach the device.
            Some(Press::Close) if !matches!(stage, Stage::Adding(_)) => {
                invite.cancel();
                self.invite = None;
            }
            Some(Press::Close) | None => {}
        }
        if press.is_some() {
            ctx.request_repaint();
        }
    }

    fn share_text(&self, frame: &eframe::Frame, text: &str) -> Result<()> {
        #[cfg(target_os = "android")]
        let shared = {
            let _ = frame;
            share::text(&self.android, text)
        };
        #[cfg(target_os = "ios")]
        let shared = share::text(frame, text);
        shared
    }
}

#[cfg(test)]
#[path = "invite/tests.rs"]
mod tests;
