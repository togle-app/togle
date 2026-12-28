//! What someone asked this computer for, while its host can still need long: a
//! session starts, an agent installs, an account changes. Each press goes out
//! once, over a connection of its own. The place that it came from rests until
//! the answer is there, and the rest of the window goes on.
use super::{
    Launcher, Page,
    refresh::{Course, Errand},
};
use anyhow::Result;
use eframe::egui::Context;
use std::{collections::VecDeque, io, path::PathBuf};
use togle_native_host::Client;
use togle_session::{
    Action, AgentDirectory, Attention, AttentionId, GroupChange, LocalSetup, Reply, Session, Task,
};

/// Where a press came from. Its answer goes back there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Origin {
    /// The dialog for a new session.
    Dialog,
    /// The terminals without an agent, in the settings.
    Terminals,
    /// The agents and their profiles, in the settings.
    Agents,
    /// A sign-in for Geni.
    Geni,
    /// A page that went to the terminals with the press.
    Page,
}

/// A press, with what follows once its session is there.
pub(super) struct Press {
    from: Origin,
    /// The request that went out for it.
    asked: String,
    /// What someone called the session.
    pub name: Option<String>,
    /// The next session starts in this folder too.
    pub folder: Option<PathBuf>,
    /// The program and its arguments, as they stood in the fields.
    pub program: Option<(String, String)>,
}

impl From<Origin> for Press {
    fn from(from: Origin) -> Self {
        Self {
            from,
            asked: String::new(),
            name: None,
            folder: None,
            program: None,
        }
    }
}

/// The page, the session in front and whether that one is on another computer.
type Stand = (Page, Option<u64>, bool);

/// A session to go to, with the list from after it was asked for.
pub(super) struct Visit {
    pub id: u64,
    pub pid: u32,
    /// It just opened, so its terminal takes the keyboard.
    pub focus: bool,
    /// Its chat in Tasks opens instead, for this task.
    pub chat: Option<u64>,
}

/// A request to go to, such as a permission that an agent asks for.
#[derive(Clone, Copy)]
pub(super) struct Review {
    pub id: AttentionId,
    /// Someone clicked a notification. If it is not about this one request
    /// any more, Geni shows them all.
    pub notice: bool,
}

impl Review {
    /// Whether it is still there. No other request takes its place.
    pub(super) fn waits(&self, alerts: &[Attention]) -> bool {
        let mut alerts = alerts.iter();
        if self.notice {
            let unread = alerts.filter(|alert| alert.unread);
            return unread.map(|alert| alert.id).eq([self.id]);
        }
        alerts.any(|alert| alert.id == self.id)
    }
}

enum Wish {
    Session(Visit),
    Review(Review),
}

/// What is there now, for someone who wants to go somewhere.
struct Listed {
    sessions: io::Result<Reply>,
    /// Only for a request.
    alerts: Option<io::Result<Reply>>,
    /// Only for a chat in Tasks.
    tasks: Option<Result<Vec<Task>, String>>,
}

impl Listed {
    fn ask(client: &mut Client, alerts: bool, tasks: bool) -> Course<Self> {
        Course::read(client, move |host| Self {
            sessions: host.call(Action::List),
            alerts: alerts.then(|| host.call(Action::Attention)),
            tasks: tasks.then(|| host.all_tasks()),
        })
    }
}

/// The agents and profiles of this computer as they are now.
pub(super) struct Known {
    setup: Result<LocalSetup, String>,
    directory: Option<AgentDirectory>,
}

impl Known {
    fn read(host: &mut Client) -> Self {
        let setup = match host.call(Action::LocalSetup) {
            Ok(Reply::LocalSetup(setup)) => Ok(setup),
            Ok(Reply::Error(error)) => Err(error),
            Ok(_) => Err("Could not read local agents and profiles".into()),
            Err(error) => Err(error.to_string()),
        };
        // An older host doesn't know the other agents.
        let directory = if host.supports_agent_directory() {
            match host.call(Action::AgentDirectory) {
                Ok(Reply::AgentDirectory(directory)) => Some(directory),
                _ => None,
            }
        } else {
            None
        };
        Self { setup, directory }
    }
}

/// What the host did.
enum Did {
    Started(Box<Started>),
    Changed(Known),
}

struct Started {
    session: Session,
    /// The list from after the start.
    sessions: io::Result<Reply>,
    /// The groups with its name.
    named: Option<io::Result<Reply>>,
}

fn carry_out(host: &mut Client, action: Action, name: Option<String>) -> Result<Did, String> {
    let unconfirmed = unconfirmed(&action);
    let known = match host.call(action) {
        Ok(Reply::Started(session)) => {
            let named = name.map(|name| name_session(host, session.id, name));
            return Ok(Did::Started(Box::new(Started {
                sessions: host.call(Action::List),
                session,
                named,
            })));
        }
        Ok(Reply::LocalSetup(setup)) => Known {
            setup: Ok(setup),
            directory: None,
        },
        Ok(Reply::Ok | Reply::Profile(_) | Reply::AgentDirectory(_)) => Known::read(host),
        Ok(Reply::Error(error)) => return Err(error),
        Ok(_) => return Err("Togle gave an unknown answer. Update it and try again".into()),
        // It did not even take the request.
        Err(error) if error.kind() == io::ErrorKind::Unsupported => return Err(error.to_string()),
        Err(_) => return Err(unconfirmed.into()),
    };
    Ok(Did::Changed(known))
}

/// Gives a session that just started the name that someone wrote for it.
fn name_session(host: &mut Client, session: u64, name: String) -> io::Result<Reply> {
    match host.call(Action::AgentGroups { known: None })? {
        Reply::AgentGroups(groups) => host.call(Action::ChangeAgentGroups {
            version: groups.version,
            change: GroupChange::Title { session, name },
        }),
        other => Ok(other),
    }
}

/// What goes on until the answer is there.
pub(crate) fn says(action: &Action) -> &'static str {
    match action {
        Action::InstallAgent { .. } => "Starting the installation…",
        Action::SignInCodex { .. } | Action::SignInProfile { .. } => "Opening the sign-in…",
        Action::SaveProfile { .. }
        | Action::DeleteProfile { .. }
        | Action::ChooseProfile { .. }
        | Action::SaveAgentProgram { .. }
        | Action::ListAgent { .. } => "Saving…",
        _ => "Starting…",
    }
}

/// The host took the request and its answer never came.
pub(crate) fn unconfirmed(action: &Action) -> &'static str {
    match action {
        Action::InstallAgent { .. } => {
            "The installation is unconfirmed. Check the agent before trying again."
        }
        Action::SaveProfile { .. }
        | Action::DeleteProfile { .. }
        | Action::ChooseProfile { .. }
        | Action::SaveAgentProgram { .. }
        | Action::ListAgent { .. } => {
            "The change is unconfirmed. Check the agents before trying again."
        }
        _ => "The start is unconfirmed. Check Sessions before trying again.",
    }
}

struct Waiting {
    press: Press,
    stand: Stand,
    /// The request in words, to know the same press again.
    request: String,
    says: &'static str,
    course: Course<Result<Did, String>>,
}

/// A press on something else in the same place. It goes out after the first.
struct Next {
    press: Press,
    stand: Stand,
    request: String,
    action: Action,
}

#[derive(Default)]
pub(super) struct Asked {
    waiting: Vec<Waiting>,
    next: VecDeque<Next>,
    /// The agents and profiles, while they are read again.
    setup: Option<Course<Known>>,
    /// The sessions, for something that just opened over the pages.
    list: Option<Errand>,
    /// Where to go. A later wish takes the place of an earlier one.
    visit: Option<(Wish, Stand, Course<Listed>)>,
    /// What an update still checks, while the host says it again.
    host: Option<Errand>,
}

impl Asked {
    /// What goes on for a press from there. Its buttons rest meanwhile.
    pub(super) fn says(&self, from: Origin) -> Option<&'static str> {
        let mut waiting = self.waiting.iter();
        waiting
            .find(|one| one.press.from == from)
            .map(|one| one.says)
    }

    /// Nothing is on its way that the window still has to act on.
    pub(super) fn idle(&self) -> bool {
        self.waiting.is_empty() && self.next.is_empty()
    }

    fn send(&mut self, client: &mut Client, press: Press, stand: Stand, action: Action) {
        let request = format!("{action:?}");
        let from = press.from;
        if self.says(from).is_none() {
            self.start(client, press, stand, request, action);
            return;
        }
        let known = |place: Origin, own: &str| place == from && own == request;
        let runs = self.waiting.iter();
        let waits = self.next.iter();
        let twice = runs
            .map(|one| known(one.press.from, &one.request))
            .chain(waits.map(|one| known(one.press.from, &one.request)))
            .any(|same| same);
        if !twice {
            self.next.push_back(Next {
                press,
                stand,
                request,
                action,
            });
        }
    }

    fn start(
        &mut self,
        client: &mut Client,
        mut press: Press,
        stand: Stand,
        request: String,
        action: Action,
    ) {
        let says = says(&action);
        press.asked.clone_from(&request);
        let name = press.name.take();
        let course = Course::start(client, move |host| carry_out(host, action, name));
        self.waiting.push(Waiting {
            press,
            stand,
            request,
            says,
            course,
        });
    }

    /// The answers that came, each one once.
    fn take(&mut self, client: &mut Client) -> Vec<(Press, Stand, Result<Did, String>)> {
        let mut came = Vec::new();
        let mut at = 0;
        while let Some(one) = self.waiting.get(at) {
            let Some(end) = one.course.take(client) else {
                at += 1;
                continue;
            };
            let one = self.waiting.remove(at);
            let end = end.unwrap_or_else(|error| Err(error.to_string()));
            came.push((one.press, one.stand, end));
        }
        let mut later = VecDeque::new();
        for one in std::mem::take(&mut self.next) {
            if self.says(one.press.from).is_none() {
                self.start(client, one.press, one.stand, one.request, one.action);
            } else {
                later.push_back(one);
            }
        }
        self.next = later;
        came
    }
}

impl Launcher {
    fn stand(&self) -> Stand {
        (self.page, self.desk.shown(), self.paired.in_use())
    }

    /// Asks the host for something that it can need long for. A quick answer
    /// counts in this frame.
    pub(super) fn request(&mut self, ctx: &Context, press: impl Into<Press>, action: Action) {
        self.send_request(press, action);
        self.settle_asked(ctx);
        ctx.request_repaint();
    }

    /// The same for a dialog that takes its answer after it is drawn.
    pub(super) fn send_request(&mut self, press: impl Into<Press>, action: Action) {
        let stand = self.stand();
        self.asked
            .send(&mut self.client, press.into(), stand, action);
    }

    /// Takes the answers that came, for the places that asked.
    pub(super) fn settle_asked(&mut self, ctx: &Context) {
        for (press, stand, end) in self.asked.take(&mut self.client) {
            ctx.request_repaint();
            match end {
                Ok(Did::Started(started)) => self.started(ctx, press, stand, *started),
                Ok(Did::Changed(known)) => self.saved(press.from, known),
                Err(problem) => {
                    self.terminal_answered(press.from, &press.asked, None);
                    self.refused(press.from, problem);
                }
            }
        }
        self.settle_tasks(ctx);
        self.settle_setup();
        self.settle_list();
        self.settle_visit(ctx);
    }

    fn started(&mut self, ctx: &Context, press: Press, stand: Stand, started: Started) {
        let Started {
            session,
            sessions,
            named,
        } = started;
        if let Some(reply) = named {
            self.agents.named(reply);
        }
        let listed = self.take_list(sessions);
        match press.from {
            Origin::Dialog => self.leading.close_start(),
            Origin::Agents => self.agent_settings.done(),
            Origin::Terminals | Origin::Geni | Origin::Page => {}
        }
        if press.program.as_ref().is_some_and(|(program, arguments)| {
            *program == self.program && *arguments == self.arguments
        }) {
            self.clear_program();
        }
        if let Some(folder) = press.folder {
            self.folder = folder.display().to_string();
        }
        let own = (session.id, session.pid);
        // Someone who went on meanwhile stays there. The list has the session.
        if stand != self.stand() {
            self.terminal_answered(press.from, &press.asked, Some(own));
            self.error = listed.err().map(|error| error.to_string());
            return;
        }
        if press.from != Origin::Page {
            self.page = Page::Agents;
        }
        let focus = session.cli.is_some() || session.program.is_some();
        let opened = listed.and_then(|()| self.show_listed(ctx, session.id, session.pid, focus));
        let own = opened.is_ok().then_some(own);
        self.terminal_answered(press.from, &press.asked, own);
        self.error = opened.err().map(|error| error.to_string());
    }

    fn saved(&mut self, from: Origin, known: Known) {
        if from == Origin::Agents {
            self.agent_settings.done();
            // Geni can lose its CLI here, or get it back.
            self.geni.connect_again();
        }
        if let Err(problem) = self.know(known) {
            self.refused(from, problem);
        }
    }

    fn refused(&mut self, from: Origin, problem: String) {
        match from {
            Origin::Page => self.error = Some(problem),
            Origin::Terminals => self.no_terminal(problem),
            Origin::Agents => self.agent_settings.refused(problem),
            Origin::Geni => self.geni.account_failed(problem),
            Origin::Dialog => {
                // Without the dialog the page behind it says why.
                if let Err(problem) = self.leading.refuse_start(problem) {
                    self.error = Some(problem);
                }
            }
        }
    }

    /// The list from after something that this window did.
    fn take_list(&mut self, sessions: io::Result<Reply>) -> Result<()> {
        // An answer that is still on its way can be from before this.
        self.session_read.cancel();
        self.asked.list = None;
        self.apply_sessions(sessions?)?;
        self.agents.observe(&self.sessions);
        Ok(())
    }

    /// An answer that is still on its way can be from before this one.
    pub(super) fn setup_is_new(&mut self) {
        self.asked.setup = None;
        self.install_reads.0.known();
    }

    fn know(&mut self, known: Known) -> Result<(), String> {
        self.setup_is_new();
        self.install_reads.1.known();
        if let Some(directory) = known.directory {
            self.directory = directory;
        }
        self.setup = known.setup?;
        Ok(())
    }

    /// Reads the agents and profiles again. A quick host answers in this
    /// frame, and until a slow one does the pages show what they know.
    pub(super) fn reload_setup(&mut self) {
        self.asked.setup = Some(Course::read(&mut self.client, Known::read));
        self.settle_setup();
    }

    fn settle_setup(&mut self) {
        let read = self.asked.setup.as_ref();
        let Some(known) = read.and_then(|read| read.take(&self.client)) else {
            return;
        };
        self.asked.setup = None;
        let known = known.map_err(|error| error.to_string());
        if let Err(error) = known.and_then(|known| self.know(known)) {
            self.error = Some(error);
        }
    }

    /// Reads the sessions again, without waiting for a slow host.
    pub(super) fn reload_sessions(&mut self) {
        self.asked.list = Some(Errand::start(&mut self.client, Action::List));
        self.settle_list();
    }

    fn settle_list(&mut self) {
        let read = self.asked.list.as_ref();
        let Some(sessions) = read.and_then(|read| read.take(&self.client)) else {
            return;
        };
        if let Err(error) = self.take_list(sessions) {
            self.error = Some(error.to_string());
        }
    }

    /// Goes to a session that just got its words, once the host says that it
    /// is still there.
    pub(super) fn visit(&mut self, ctx: &Context, visit: Visit) {
        let course = Listed::ask(&mut self.client, false, visit.chat.is_some());
        self.asked.visit = Some((Wish::Session(visit), self.stand(), course));
        self.settle_visit(ctx);
    }

    /// The same for a request. `chat` opens its task instead of its terminal.
    pub(super) fn visit_request(&mut self, ctx: &Context, review: Review, chat: bool) {
        let course = Listed::ask(&mut self.client, true, chat);
        self.asked.visit = Some((Wish::Review(review), self.stand(), course));
        self.settle_visit(ctx);
    }

    /// Asks an update again what it still checks. The answer comes in a later
    /// frame, and the next one says why when this one fails.
    pub(super) fn ask_host(&mut self, due: bool) {
        if due {
            self.asked.host = Some(Errand::look(&mut self.client, Action::HostInfo));
        }
        let asked = self.asked.host.as_ref();
        let Some(info) = asked.and_then(|asked| asked.ready(&self.client)) else {
            return;
        };
        self.asked.host = None;
        if let Ok(info) = info {
            self.client.hear(&info);
        }
    }

    fn settle_visit(&mut self, ctx: &Context) {
        let asked = self.asked.visit.as_ref();
        let Some(listed) = asked.and_then(|(.., course)| course.take(&self.client)) else {
            return;
        };
        let Some((wish, stand, _)) = self.asked.visit.take() else {
            return;
        };
        ctx.request_repaint();
        let shown = listed.map_err(anyhow::Error::from).and_then(|listed| {
            self.take_list(listed.sessions)?;
            if stand != self.stand() {
                return Ok(());
            }
            let tasks = listed.tasks.transpose().map_err(anyhow::Error::msg)?;
            match (&wish, tasks) {
                (Wish::Session(visit), Some(tasks)) => self.show_listed_chat(visit, tasks),
                (Wish::Session(visit), None) => {
                    self.show_listed(ctx, visit.id, visit.pid, visit.focus)
                }
                (Wish::Review(review), tasks) => {
                    self.show_request(ctx, *review, listed.alerts, tasks)
                }
            }
        });
        match (shown, wish) {
            (Ok(()), _) => {}
            (Err(_), Wish::Review(Review { notice: true, .. })) => self.geni.open = true,
            (Err(error), _) => self.error = Some(error.to_string()),
        }
    }
}

#[cfg(test)]
mod tests;
