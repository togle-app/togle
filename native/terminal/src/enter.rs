//! Someone chose an agent. Its terminal takes the keyboard, and opens first
//! when nothing runs it.
use crate::{
    Pane, PaneId, Window, Workspace,
    chat::{ChatPanel, Go},
};
use eframe::egui::{Context, Id, Rect};

mod early;
mod rest;
#[cfg(test)]
mod tests;
use early::Early;
pub(crate) use early::{ASKS, First, OPENING, Place, SECOND, Says, TOO_MUCH, UNSENT, cursor_row};
pub(crate) use rest::{Rest, interrupts, writes, written};

/// Someone types into a terminal next. What they type before it takes any
/// words waits here.
#[derive(Default)]
pub(crate) struct Wish {
    /// What had the keyboard on the page before still has it in the first
    /// frame of the next one, so this holds for two.
    frames: u8,
    early: Option<Box<Early>>,
}

impl Wish {
    pub fn new(ctx: &Context) -> Self {
        let mut wish = Self::default();
        wish.want(ctx);
        wish
    }

    pub fn want(&mut self, ctx: &Context) {
        self.frames = 2;
        self.hold(ctx);
    }

    /// The terminal gets the keyboard from its page. What someone types until
    /// then waits here. Words that wait already go on waiting.
    pub fn hold(&mut self, ctx: &Context) {
        if !self.waits(ctx) {
            self.early = Some(Box::new(Early::begin(ctx)));
        }
    }

    /// Whether the keys come now. Someone can have gone on to type elsewhere.
    pub fn come(&mut self, ctx: &Context) -> bool {
        if self.frames == 0 {
            return false;
        }
        let free = ctx.memory(|memory| memory.focused()).is_none();
        self.frames = if free { 0 } else { self.frames - 1 };
        if self.frames > 0 {
            ctx.request_repaint();
        }
        free
    }

    /// The terminal gets no keyboard by itself any more.
    pub fn end(&mut self) {
        self.frames = 0;
    }

    /// The terminal that someone opened is not there yet, or has no prompt.
    /// What they type is for that one.
    pub fn waits(&self, ctx: &Context) -> bool {
        self.early.as_ref().is_some_and(|early| early.current(ctx))
    }

    /// The page calls this before it draws the terminal. The words that wait
    /// come into the input of the frame in which that takes them. Returns what
    /// the terminal says about them.
    pub fn follow(&mut self, ctx: &Context, place: &Place) -> Says {
        let Some(early) = &mut self.early else {
            return Says::Nothing;
        };
        let again = early.starts_over();
        let (goes_on, says) = early.step(ctx, place);
        if !goes_on {
            self.early = None;
        } else if again {
            // The keyboard was in the terminal of the process before.
            self.frames = 2;
        }
        says
    }

    /// Someone typed already. The terminal shows its newest lines then.
    pub fn holds(&self) -> bool {
        self.early.as_ref().is_some_and(|early| early.holds())
    }

    /// Another process is in the terminal now. What waits was not for it.
    pub fn replaced(&mut self) {
        if let Some(early) = &mut self.early {
            early.replaced();
        }
    }

    /// Someone left the terminal. What waits goes nowhere.
    pub fn forget(&mut self) {
        self.early = None;
    }
}

impl Workspace {
    /// An agent in its own window or in someone's terminal stays there until
    /// they decide otherwise.
    fn can_start(&self) -> bool {
        let chat = self.codex.as_ref();
        self.master.agent_item()
            // Opening the row to inspect queued mail is not a request to run it.
            && !self.master.queued_start
            && !self.master.elsewhere()
            && chat.is_some_and(|chat| chat.continues(&self.master))
    }

    fn go(&mut self, ctx: &Context, go: Go) {
        self.show_chat = go == Go::Read;
        if let Some(chat) = &mut self.codex {
            chat.go(ctx, &self.browser, &self.master, go);
        }
    }
}

impl Window {
    pub(super) fn pane(&self, id: PaneId) -> Option<&Pane> {
        let PaneId::Shell(shell) = id else {
            return Some(&self.primary);
        };
        let mut shells = self.shells.iter();
        shells.find(|pane| pane.live.as_ref().is_some_and(|live| live.session == shell))
    }

    /// Someone is typing here, or typed words are still on their way.
    pub(crate) fn typing(&self) -> bool {
        let mut panes = std::iter::once(&self.primary).chain(&self.shells);
        self.help.writes() || panes.any(Pane::typing)
    }

    /// Someone still chooses files for one of its terminals or for the reply.
    pub(crate) fn chooses(&self) -> bool {
        let mut panes = std::iter::once(&self.primary).chain(&self.shells);
        let chat = self.workspace.as_ref().and_then(|w| w.codex.as_ref());
        panes.any(Pane::chooses) || chat.is_some_and(ChatPanel::chooses)
    }

    /// With `opens`, the agent opens here if nothing runs it. The keys go into
    /// its terminal as soon as that is there.
    pub(crate) fn enter(&mut self, ctx: &Context, opens: bool) {
        let Some(workspace) = &mut self.workspace else {
            return;
        };
        // A scheduled run has no terminal, only what it said.
        if workspace.master.scheduled_run() {
            return;
        }
        workspace.show_chat = false;
        // The row or the search field that led here has the keyboard.
        ctx.memory_mut(|memory| {
            if let Some(id) = memory.focused() {
                memory.surrender_focus(id);
            }
        });
        self.wants_keys = Wish::new(ctx);
        #[cfg(windows)]
        if let Some(chat) = &mut workspace.codex {
            chat.console.focus = true;
        }
        if self.primary.follow_failed {
            self.primary.reconnect();
        } else if opens && !self.primary.runs() && workspace.can_start() {
            self.start(ctx, Go::Here);
        }
        ctx.request_repaint();
    }

    /// Shows the conversation or the terminal. Returns what it was before.
    pub(crate) fn turn(&mut self, chat: bool) -> bool {
        let workspace = self.workspace.as_mut();
        workspace.is_some_and(|workspace| std::mem::replace(&mut workspace.show_chat, chat))
    }

    pub(super) fn start(&mut self, ctx: &Context, go: Go) {
        if let Some(workspace) = &mut self.workspace {
            workspace.go(ctx, go);
        }
        if matches!(go, Go::Here | Go::TakeOver) {
            self.active_pane = PaneId::Primary;
            self.maximized = None;
            self.wants_keys.want(ctx);
        }
    }

    /// Attaches to an agent that opened, in the frame that learns about it.
    pub(super) fn settle(&mut self, ctx: &Context) {
        let Some(workspace) = &mut self.workspace else {
            return;
        };
        let opened = workspace.codex.as_mut().and_then(|chat| {
            chat.poll_opening();
            chat.take_resumed_cli()
        });
        if let Some(opened) = opened {
            self.wants_keys.want(ctx);
            let live = self.primary.live.as_ref();
            let here =
                self.primary.runs() && live.is_some_and(|live| live.agent_pid == Some(opened.pid));
            if !here {
                match workspace.attach_cli(&opened) {
                    Ok(pane) => {
                        self.primary = pane;
                        workspace.message = None;
                    }
                    Err(error) => workspace.message = Some(error.to_string()),
                }
            }
        }
        if self.primary.runs() && self.wants_keys.come(ctx) {
            // A shell can still be reconnecting. Its keys belong to that
            // shell even while the agent beside it is ready.
            if self.pane(self.active_pane).is_none_or(Pane::ended) {
                self.active_pane = PaneId::Primary;
            }
            self.focus_pane = Some(self.active_pane);
        }
    }

    /// What someone typed while the terminal opened goes into it now, or
    /// waits on.
    pub(super) fn follow_early(&mut self, ctx: &Context, page: Rect) {
        if !self.wants_keys.waits(ctx) {
            return;
        }
        let Some(workspace) = self.workspace.as_ref().filter(|all| !all.show_chat) else {
            return;
        };
        let id = self.focus_pane.unwrap_or(self.active_pane);
        let Some(pane) = self.pane(id) else { return };
        let mut first = pane.first();
        if first == First::Never
            && id == PaneId::Primary
            && workspace.codex.as_ref().is_some_and(ChatPanel::opens)
        {
            first = First::Opens;
        }
        let place = Place {
            terminal: Id::new(("early-words", id)),
            page,
            pane: pane.screen().place(),
            keyboard: pane.screen().keyboard(),
            settled: self.focus_pane.is_none() && !pane.takes_keyboard(),
            first,
            shows: pane.screen().frame.is_some() && first != First::Blank,
            old: pane.old_shell(),
            row: pane.shell_row(),
            most: OPENING,
        };
        let says = self.wants_keys.follow(ctx, &place);
        let holds = self.wants_keys.holds();
        let Some(pane) = self.pane_mut(id) else {
            return;
        };
        pane.hears(says);
        if holds {
            pane.go_to_end(ctx);
        }
    }

    fn pane_mut(&mut self, id: PaneId) -> Option<&mut Pane> {
        let PaneId::Shell(shell) = id else {
            return Some(&mut self.primary);
        };
        let mut shells = self.shells.iter_mut();
        shells.find(|pane| pane.live.as_ref().is_some_and(|live| live.session == shell))
    }
}
