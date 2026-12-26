//! What stands beside the shells of a window: the last output as a draft for
//! the agent of the session, and a free port for a server that found its own
//! taken. The person sends the draft and starts the command.
mod ask;
mod port;
#[cfg(test)]
mod tests;

use crate::{
    Pane, PaneId, Window, Workspace,
    chat::{self, Handed},
};
pub(crate) use ask::{Here, Shell, helped};
use eframe::egui::{Context, Rect, Ui, pos2, vec2};
use port::Port;
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};
use togle_native_terminal::{
    pages::{
        shell::{self as page, Press},
        terminal::desk::TOOLS,
    },
    port_help::{Answer, poll},
    terminal_look::over_screen,
    theme::palette,
    ui::{AgentMark, provider_for},
    view,
};
use togle_session::{
    collab::in_sight,
    shell::{Help, Helped, Output, UNCLEAR, seen},
};

const CHANGED: &str = "Your draft changed in another window. Cancel, then ask again.";
/// How long an output waits for the conversation of its agent.
const PATIENCE: Duration = Duration::from_secs(5);
/// How soon it looks again.
const LOOKS: Duration = Duration::from_millis(100);

/// An output that is here before the conversation that it goes into.
struct Came {
    shell: u64,
    name: String,
    output: Output,
    since: Instant,
}

/// An output that someone reads before the agent gets it.
struct Writing {
    number: u64,
    text: String,
    cut: bool,
    /// The draft of the agent that `text` began with, and its quote.
    before: (String, Option<String>),
    problem: Option<String>,
    /// The agent gets it now, or after what it does.
    sent: Option<bool>,
}

fn draft(place: &chat::Place<'_>) -> (String, Option<String>) {
    (place.text.to_owned(), place.quote.map(str::to_owned))
}

#[derive(Default)]
pub(crate) struct ShellHelp {
    /// The shell whose output is on its way, and its name.
    reading: Option<(u64, String)>,
    output: Option<Answer>,
    came: Option<Came>,
    writing: Option<Writing>,
    /// How often that dialog opened.
    opened: u64,
    ports: BTreeMap<u64, Port>,
    /// The host tells what a shell printed. An older one doesn't.
    able: bool,
    /// The agent took the output, for a moment.
    told: Option<(String, Instant)>,
    /// A terminal of another session that someone wants to see.
    pub go: Option<u64>,
}

/// What someone wants from the window. A shell goes by its number there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Wish {
    /// The last output of this shell goes to the agent.
    Ask(u64),
    Go(PaneId),
    /// The keyboard belongs here, as the command stands in the prompt.
    Type(PaneId),
}

/// What the panes of a window share in one frame.
pub(crate) struct Around {
    /// The terminals of this window by their numbers, with their names. Here
    /// a terminal has the number of its session.
    panes: Vec<(u64, PaneId, String)>,
    /// A paired computer calls its terminals by these IDs, and the first one
    /// by none.
    ids: Vec<(Option<String>, u64)>,
    computer: String,
    /// Who the button names, and the mark of that program.
    agent: String,
    mark: Option<AgentMark>,
    /// The first terminal is a shell too.
    only_shells: bool,
}

impl Around {
    pub fn new(workspace: &Workspace, primary: &Pane, shells: &[Pane]) -> Option<Self> {
        let master = &workspace.master;
        if master.sign_in {
            return None;
        }
        let chat = master.has_chat().then(|| chat::provider(master));
        let program = master.program.as_ref();
        let (agent, mark) = match (chat, program) {
            (Some(provider), _) => (provider.label().to_owned(), Some(provider.into())),
            (None, Some(program)) => (
                program.name.clone(),
                Some(AgentMark::of(&program.id, &program.name)),
            ),
            (None, None) => ("agent".to_owned(), None),
        };
        let only_shells = mark.is_none();
        let first = match only_shells {
            true => primary.name(0),
            false => format!("the terminal of {agent}"),
        };
        let mut panes = Vec::new();
        if let Some(live) = &primary.live {
            panes.push((live.session, PaneId::Primary, first));
        }
        for (index, pane) in shells.iter().enumerate() {
            if let Some(live) = &pane.live {
                let id = PaneId::Shell(live.session);
                panes.push((live.session, id, pane.name(index + 1)));
            }
        }
        let computer = match workspace.heading.computer.as_str() {
            "" => "this computer".to_owned(),
            name => name.to_owned(),
        };
        Some(Self {
            panes,
            ids: Vec::new(),
            computer,
            agent,
            mark,
            only_shells,
        })
    }

    /// The same for the session of a paired computer. `agent` is what that
    /// computer calls the program, and the first of `panes` runs it.
    pub fn paired(
        computer: &str,
        agent: &str,
        ids: Vec<(Option<String>, u64)>,
        mut panes: Vec<(u64, PaneId, String)>,
    ) -> Self {
        let mark = AgentMark::reported(agent);
        let agent = match (mark, provider_for(agent)) {
            (None, _) => "agent",
            (_, Some(provider)) => provider.label(),
            (_, None) => agent,
        };
        if mark.is_some()
            && let Some((.., name)) = panes.first_mut()
        {
            *name = format!("the terminal of {agent}");
        }
        Self {
            panes,
            ids,
            computer: computer.to_owned(),
            agent: agent.to_owned(),
            mark,
            only_shells: mark.is_none(),
        }
    }

    fn number(&self, id: Option<&str>) -> Option<u64> {
        let mut ids = self.ids.iter();
        let (_, number) = ids.find(|(one, _)| one.as_deref() == id)?;
        Some(*number)
    }

    pub fn name(&self, number: u64) -> Option<(PaneId, &str)> {
        let mut panes = self.panes.iter();
        let (_, id, name) = panes.find(|(one, ..)| *one == number)?;
        Some((*id, name))
    }
}

impl ShellHelp {
    /// The words in the dialog and the number of the dialog.
    #[cfg(test)]
    pub fn text(&self) -> Option<(&str, u64)> {
        let writing = self.writing.as_ref()?;
        Some((&writing.text, writing.number))
    }

    /// Someone still decides about an output.
    pub fn writes(&self) -> bool {
        self.writing
            .as_ref()
            .is_some_and(|writing| writing.sent.is_none())
    }

    /// Learns what the list of sessions calls the terminals that hold a port
    /// and belong to another session.
    pub fn others(&mut self, name: impl Fn(u64) -> Option<String>) {
        for port in self.ports.values_mut() {
            port.other = port
                .holder()
                .and_then(|session| Some((session, name(session)?)));
        }
    }

    /// Draws over the pane that was drawn just before.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        id: PaneId,
        shell: &mut impl Shell,
        around: &Around,
    ) -> Option<Wish> {
        if id == PaneId::Primary && !around.only_shells {
            return None;
        }
        let number = shell.number()?;
        self.able |= shell.able();
        if !self.able {
            return None;
        }
        let Some((place, foot)) = shell.free() else {
            self.ports.remove(&number);
            return None;
        };
        let mut over = over_screen(ui, ("shell-help", number), place);
        let port = self.ports.entry(number).or_default();
        let mut room = place.shrink2(vec2(12., 0.));
        room.max.y -= foot + 6.;
        let wish = port.show(&mut over, id, shell, room, around);
        if let Some(Wish::Go(PaneId::Shell(other))) = wish
            && around.name(other).is_none()
        {
            self.go = Some(other);
            return None;
        }
        wish.or_else(|| {
            let asked = foot > 0. && button(&mut over, place, foot, around);
            asked.then_some(Wish::Ask(number))
        })
    }
}

/// `.ask-master` near the end of the foot. The state of the terminal and the
/// buttons of the foot need room beside it.
fn button(ui: &mut Ui, place: Rect, foot: f32, around: &Around) -> bool {
    // The foot belongs to the page, whatever colors the terminal has.
    ui.reset_style();
    let p = palette(ui.visuals());
    let laid = view::lay(ui, page::ask(p, &around.agent, around.mark), None, None);
    let size = laid.size();
    if size.x + TOOLS + 100. > place.width() {
        return false;
    }
    let at = pos2(
        place.right() - TOOLS - size.x,
        place.bottom() - (foot + size.y) / 2.,
    );
    !laid.show(ui, at).actions.is_empty()
}

/// Why an output can't go to the agent, as a note with a title.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Refusal {
    pub title: String,
    pub why: String,
    /// It ends by itself, so an output can wait for it.
    pub soon: bool,
}

/// A note for the shell with this number.
pub(crate) type Note = (u64, String, String);

/// The agent that gets an output. It runs on the computer of the shell.
pub(crate) trait Reader {
    fn agent(&self) -> String;
    /// The draft that an output goes into, or why there is none.
    fn place(&self) -> Result<chat::Place<'_>, Refusal>;
    /// Makes these words the draft, and sends them only when `send` says so.
    /// The conversation shows a draft that is kept.
    fn put(&mut self, ctx: &Context, text: &str, send: bool) -> Result<(), String>;
    /// What became of the message, once the host knows. None when the
    /// conversation shows it.
    fn handed(&mut self, ctx: &Context) -> Option<Handed>;
}

impl ShellHelp {
    /// Reads the last output of this shell for the agent. Returns a note when
    /// that can't be.
    pub fn read(
        &mut self,
        ctx: &Context,
        shell: &mut impl Shell,
        name: String,
        place: Result<(), Refusal>,
    ) -> Option<Note> {
        let number = shell.number()?;
        if self.output.is_some() || self.came.is_some() || self.writing.is_some() {
            return None;
        }
        if let Err(refusal) = place
            && !refusal.soon
        {
            return Some((number, refusal.title, refusal.why));
        }
        self.reading = Some((number, name));
        self.output = Some(shell.ask(ctx, Help::Output));
        None
    }

    /// Someone decides about an output, also while the conversation shows.
    pub fn output(&mut self, ctx: &Context, to: &mut impl Reader) -> Option<Note> {
        let mut note = None;
        if let Some(said) = poll(&mut self.output)
            && let Some((shell, name)) = self.reading.take()
        {
            let output = match said {
                Ok(Helped::Output(output)) => Ok(output),
                Ok(_) => Err(UNCLEAR.to_owned()),
                Err(error) => Err(error),
            };
            match output {
                Ok(output) if output.is_empty() && output.command.is_none() => {
                    let title = "This terminal has printed nothing yet.";
                    note = Some((shell, title.to_owned(), String::new()));
                }
                Ok(output) => {
                    self.came = Some(Came {
                        shell,
                        name,
                        output,
                        since: Instant::now(),
                    });
                }
                Err(error) => {
                    note = Some((shell, "Togle couldn’t read the output.".to_owned(), error));
                }
            }
        }
        let note = note.or(self.open(ctx, to));
        if let Some(words) = decide(ctx, &mut self.writing, to) {
            self.told = Some((words, Instant::now()));
        }
        self.tell(ctx);
        note
    }

    /// Says in a few words at the end of the window where the output went.
    fn tell(&mut self, ctx: &Context) {
        let Some((words, at)) = &self.told else {
            return;
        };
        let left = view::note_stays(false).saturating_sub(at.elapsed());
        let gone = left.is_zero() || {
            ctx.request_repaint_after(left);
            let seen = view::toast(ctx, view::narrow(ctx), words, None, ());
            !seen.actions.is_empty()
        };
        if gone {
            self.told = None;
        }
    }

    /// Opens the dialog once the draft of the agent is known. Someone can ask
    /// before the conversation is read.
    fn open(&mut self, ctx: &Context, to: &impl Reader) -> Option<Note> {
        let came = self.came.take()?;
        match to.place() {
            Ok(place) => {
                self.opened += 1;
                self.writing = Some(Writing {
                    number: self.opened,
                    text: came.output.draft(place.text, &came.name),
                    cut: came.output.cut,
                    before: draft(&place),
                    problem: None,
                    sent: None,
                });
                None
            }
            Err(refusal) if refusal.soon && came.since.elapsed() < PATIENCE => {
                ctx.request_repaint_after(LOOKS);
                self.came = Some(came);
                None
            }
            Err(refusal) => Some((came.shell, refusal.title, refusal.why)),
        }
    }
}

/// Shows the output until someone sends, keeps or drops it. Returns what to
/// say once the agent has it.
fn decide(ctx: &Context, open: &mut Option<Writing>, to: &mut impl Reader) -> Option<String> {
    let writing = open.as_mut()?;
    let agent = to.agent();
    if let Some(waits) = writing.sent {
        match to.handed(ctx) {
            Some(Handed::Open) => return None,
            Some(Handed::Refused(why)) => {
                writing.sent = None;
                writing.problem = Some(why);
                if let Ok(place) = to.place() {
                    writing.before = draft(&place);
                }
            }
            Some(Handed::Taken) => {
                let mut words = format!("Sent to {agent}.");
                if waits {
                    words += &format!(" {agent} gets it after what it does now.");
                }
                *open = None;
                return Some(words);
            }
            None => {
                *open = None;
                return None;
            }
        }
    }
    let (mut quote, mut pictures, mut waits, mut keeps) = (None, 0, false, false);
    let refused = match to.place() {
        Ok(place) => {
            quote = place.quote.map(str::to_owned);
            (pictures, waits) = (place.pictures, place.waits);
            keeps = draft(&place) == writing.before;
            (!keeps).then(|| CHANGED.to_owned()).or(place.refused)
        }
        Err(refusal) => Some(refusal.why),
    };
    let pressed = page::show_draft(
        ctx,
        page::Draft {
            number: writing.number,
            agent: &agent,
            text: &mut writing.text,
            cut: writing.cut,
            pictures,
            quote: quote.as_deref(),
            waits,
            problem: writing.problem.as_deref(),
            refused: refused.as_deref(),
            keeps,
        },
    );
    // Pasted words can hold signs that nobody sees.
    if !in_sight(&writing.text) {
        writing.text = seen(&writing.text);
    }
    for press in pressed {
        let send = match press {
            Press::Close => {
                *open = None;
                return None;
            }
            Press::Clear => {
                writing.text.clear();
                (writing.cut, writing.problem) = (false, None);
                continue;
            }
            Press::Keep => false,
            Press::Send => true,
        };
        let said = to.put(ctx, &writing.text, send);
        ctx.request_repaint();
        match said {
            Ok(()) if send => {
                writing.sent = Some(waits);
                writing.problem = None;
                return None;
            }
            Ok(()) => {
                *open = None;
                return None;
            }
            Err(why) => {
                writing.problem = Some(why);
                if let Ok(place) = to.place() {
                    writing.before = draft(&place);
                }
            }
        }
    }
    None
}

/// The pane of this session. The rest of its window stays free.
fn pane_of<'a>(
    primary: &'a mut Pane,
    shells: &'a mut [Pane],
    session: u64,
) -> Option<&'a mut Pane> {
    let mut panes = std::iter::once(primary).chain(shells);
    panes.find(|pane| {
        pane.live
            .as_ref()
            .is_some_and(|live| live.session == session)
    })
}

impl Window {
    /// Someone decides about an output, also while the conversation shows.
    pub(crate) fn output(&mut self, ctx: &Context) {
        let Some(workspace) = &mut self.workspace else {
            return;
        };
        if let Some((shell, title, text)) = self.help.output(ctx, workspace)
            && let Some(pane) = pane_of(&mut self.primary, &mut self.shells, shell)
        {
            pane.tell(&title, &text);
        }
    }

    /// Does what someone pressed beside a shell.
    pub(crate) fn follow_wish(&mut self, ctx: &Context, wish: Wish) {
        ctx.request_repaint();
        match wish {
            Wish::Go(id) | Wish::Type(id) => {
                if matches!(wish, Wish::Go(_)) {
                    self.maximized = None;
                }
                self.active_pane = id;
                self.focus_pane = Some(id);
            }
            Wish::Ask(shell) => {
                let Some(workspace) = &self.workspace else {
                    return;
                };
                let around = Around::new(workspace, &self.primary, &self.shells);
                let name = around.and_then(|around| Some(around.name(shell)?.1.to_owned()));
                let name = name.unwrap_or_else(|| "Terminal".into());
                let place = workspace.place().map(|_| ());
                let Some(pane) = pane_of(&mut self.primary, &mut self.shells, shell) else {
                    return;
                };
                let client = &workspace.browser;
                let mut here = Here { pane, client };
                if let Some((_, title, text)) = self.help.read(ctx, &mut here, name, place) {
                    here.pane.tell(&title, &text);
                }
            }
        }
    }
}

impl Reader for Workspace {
    fn agent(&self) -> String {
        chat::provider(&self.master).label().to_owned()
    }

    fn place(&self) -> Result<chat::Place<'_>, Refusal> {
        if let Some(chat) = self.codex.as_ref().filter(|_| self.master.has_chat()) {
            let agent = chat::provider(&self.master).label();
            return chat.place(&self.master).map_err(|why| Refusal {
                soon: chat.reads(&self.master),
                ..refused(agent, why)
            });
        }
        Err(match &self.master.program {
            Some(program) => no_draft(&program.name),
            None => no_agent(),
        })
    }

    fn put(&mut self, ctx: &Context, text: &str, send: bool) -> Result<(), String> {
        let chat = self.codex.as_mut().ok_or(UNCLEAR)?;
        chat.put(ctx, &self.browser, self.master.id, text, send)?;
        // The draft waits in the reply box, and shows there.
        self.show_chat |= !send;
        Ok(())
    }

    /// None when another conversation shows here now.
    fn handed(&mut self, ctx: &Context) -> Option<Handed> {
        let chat = self.codex.as_mut()?;
        chat.handed(ctx, &self.browser, self.master.id)
    }
}

pub(crate) fn refused(agent: &str, why: impl Into<String>) -> Refusal {
    Refusal {
        title: format!("{agent} can’t take the output now."),
        why: why.into(),
        soon: false,
    }
}

/// Togle reads the terminal of this agent, but not its conversation.
pub(crate) fn no_draft(agent: &str) -> Refusal {
    Refusal {
        title: format!("Togle can’t write a draft for {agent}."),
        why: "Mark the output, copy it and paste it into the terminal of the agent.".into(),
        soon: false,
    }
}

pub(crate) fn no_agent() -> Refusal {
    Refusal {
        title: "This session has no agent.".into(),
        why: "It needs an agent before it can receive output. Start a session with an agent in this folder.".into(),
        soon: false,
    }
}
