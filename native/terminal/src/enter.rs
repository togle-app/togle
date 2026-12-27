//! Someone chose an agent. Its terminal takes the keyboard, and opens first
//! when nothing runs it.
use crate::{
    Pane, PaneId, Window, Workspace,
    chat::{ChatPanel, Go},
};
use eframe::egui::Context;

/// Someone types into a terminal next. What had the keyboard on the page
/// before still has it in the first frame of the next one, so this holds for
/// two.
#[derive(Clone, Copy, Default)]
pub(crate) struct Wish(u8);

impl Wish {
    pub fn new() -> Self {
        Self(2)
    }

    pub fn want(&mut self) {
        *self = Self::new();
    }

    /// Whether the keys come now. Someone can have gone on to type elsewhere.
    pub fn come(&mut self, ctx: &Context) -> bool {
        if self.0 == 0 {
            return false;
        }
        let free = ctx.memory(|memory| memory.focused()).is_none();
        self.0 = if free { 0 } else { self.0 - 1 };
        if self.0 > 0 {
            ctx.request_repaint();
        }
        free
    }
}

impl Workspace {
    /// An agent in its own window or in someone's terminal stays there until
    /// they decide otherwise.
    fn can_start(&self) -> bool {
        let chat = self.codex.as_ref();
        self.master.agent_item()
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
        if workspace.master.background_job.is_some() {
            return;
        }
        workspace.show_chat = false;
        // The row or the search field that led here has the keyboard.
        ctx.memory_mut(|memory| {
            if let Some(id) = memory.focused() {
                memory.surrender_focus(id);
            }
        });
        self.wants_keys.want();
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
            self.wants_keys.want();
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
            self.wants_keys.want();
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
            let active = self.active_pane;
            let runs = self.pane(active).is_some_and(Pane::runs);
            self.active_pane = if runs { active } else { PaneId::Primary };
            self.focus_pane = Some(self.active_pane);
        }
    }
}
