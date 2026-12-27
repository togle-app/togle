//! The agents that are open in this window. The last ones stay open behind
//! the one that shows, so going back to one of them is instant.
use crate::{PaneId, Window, chat::ChatPanel, pane_sync::requested_pane};
use anyhow::Result;
use std::path::PathBuf;
use togle_native_terminal::theme;
use togle_session::Session;

/// How many stay behind. Each one keeps its connections to the host, which
/// serves a limited number of them.
const BEHIND: usize = 5;
/// Their terminals together.
const PANES: usize = 8;

pub(crate) struct Desk {
    pub ghostty: PathBuf,
    pub endpoint: PathBuf,
    pub active: Option<(u64, Window)>,
    /// The agent in front is on the screen in this frame.
    drawn: bool,
    /// The last frame did not have it.
    hidden: bool,
    /// The agent that Sessions shows, while a task has its own in front.
    home: Option<Option<u64>>,
    /// The last one was in front last.
    behind: Vec<(u64, Window)>,
}

fn panes(window: &Window) -> usize {
    window.shells.len() + 1
}

fn unfinished(window: &Window) -> bool {
    let chat = window.workspace.as_ref().and_then(|w| w.codex.as_ref());
    chat.is_some_and(ChatPanel::has_unfinished_input) || window.typing() || window.chooses()
}

/// The places of the ones that close, when each has this many terminals.
/// The first was left the longest time ago. One that someone still has to
/// finish stays, and so does the one that Sessions shows again.
fn surplus(open: &[(usize, bool)]) -> Vec<usize> {
    let mut count = open.len();
    let mut panes: usize = open.iter().map(|(panes, _)| panes).sum();
    let mut closing = Vec::new();
    for (index, (own, stays)) in open.iter().enumerate() {
        if count <= BEHIND && panes <= PANES {
            break;
        }
        if !stays {
            closing.push(index);
            count -= 1;
            panes -= own;
        }
    }
    closing
}

impl Desk {
    pub fn new(ghostty: PathBuf, endpoint: PathBuf) -> Self {
        Self {
            ghostty,
            endpoint,
            active: None,
            drawn: false,
            hidden: true,
            home: None,
            behind: Vec::new(),
        }
    }

    pub fn window(&mut self) -> Option<&mut Window> {
        self.active.as_mut().map(|(_, window)| window)
    }

    pub fn shown(&self) -> Option<u64> {
        self.active.as_ref().map(|(id, _)| *id)
    }

    /// Runs before each frame. An agent that the last one did not show, such
    /// as on another page, leaves the typing to a phone or another window.
    pub fn next_frame(&mut self, ctx: &eframe::egui::Context) {
        self.hidden = !std::mem::take(&mut self.drawn);
        if self.hidden
            && let Some(window) = self.window()
        {
            window.suspend_input(Some(ctx));
        }
        for (_, window) in &mut self.behind {
            // A hidden fallback read can still hold the original connection.
            // Collect it for lease release without treating it as a draft.
            if window.typing()
                || std::iter::once(&window.primary)
                    .chain(&window.shells)
                    .any(|pane| pane.live.as_ref().is_some_and(|live| live.sending()))
            {
                window.suspend_input(Some(ctx));
            }
        }
    }

    /// The agent in front, for the page that draws it now. After a time out
    /// of sight it takes the keys again, unless someone types elsewhere.
    pub fn draw(&mut self, ctx: &eframe::egui::Context) -> Option<&mut Window> {
        self.drawn = true;
        let back = std::mem::take(&mut self.hidden);
        let window = self.window()?;
        if back {
            window.wants_keys.want(ctx);
        }
        Some(window)
    }

    /// The terminal in front is not ready for what someone types.
    pub fn expects_words(&self, ctx: &eframe::egui::Context) -> bool {
        let window = self.active.as_ref();
        window.is_some_and(|(_, window)| window.wants_keys.waits(ctx))
    }

    /// Another page shows now. The agent on it takes the keys, also when the
    /// page before had one too.
    pub fn wake(&mut self) {
        self.hidden = true;
    }

    /// The agent that this frame has on the screen.
    pub fn on_screen(&self) -> Option<&Window> {
        let (_, window) = self.active.as_ref()?;
        self.drawn.then_some(window)
    }

    fn all(&self) -> impl Iterator<Item = &(u64, Window)> {
        self.active.iter().chain(self.behind.iter().rev())
    }

    /// Puts the agent of this session in front. `requested` can also be one
    /// of its project terminals.
    pub fn open(&mut self, sessions: &[Session], requested: u64) -> Result<&mut Window> {
        let (session, pane) = requested_pane(sessions, requested)?;
        let id = session.id;
        if self.active.as_ref().is_none_or(|(active, _)| *active != id) {
            let kept = self.behind.iter().position(|(kept, _)| *kept == id);
            let mut window = match kept {
                Some(place) => self.behind.remove(place).1,
                None => Window::open(&self.ghostty, &self.endpoint, sessions, session, pane)?,
            };
            window.follow_shells(sessions);
            self.put_back();
            self.active = Some((id, window));
        }
        let (_, window) = self.active.as_mut().expect("opened above");
        if let PaneId::Shell(shell) = pane {
            window.reveal_shell(shell)?;
        }
        Ok(window)
    }

    /// The same for the page of a task. Sessions gets back what it showed.
    pub fn visit(&mut self, sessions: &[Session], id: u64) -> Result<&mut Window> {
        let before = self.home;
        if self.shown() != Some(id) {
            self.home = before.or(Some(self.shown()));
            if let Err(error) = self.open(sessions, id) {
                self.home = before;
                return Err(error);
            }
        }
        Ok(self.window().expect("opened above"))
    }

    /// Someone goes back to Sessions.
    pub fn come_home(&mut self, sessions: &[Session]) {
        let Some(home) = self.home.take() else {
            return;
        };
        if home != self.shown() && home.is_none_or(|id| self.open(sessions, id).is_err()) {
            self.put_back();
        }
    }

    /// Sessions shows the agent in front now, whoever brought it.
    pub fn stay(&mut self) {
        self.home = None;
    }

    /// The agent in front goes behind, and gives its keyboard back.
    pub fn put_back(&mut self) {
        if let Some((id, mut window)) = self.active.take() {
            window.wants_keys.forget();
            window.suspend_input(None);
            self.behind.push((id, window));
        }
        let open: Vec<_> = self
            .behind
            .iter()
            .map(|(id, window)| {
                let stays = self.home == Some(Some(*id)) || unfinished(window);
                (panes(window), stays)
            })
            .collect();
        for index in surplus(&open).into_iter().rev() {
            self.behind.remove(index);
        }
    }

    /// The host started again, so no connection works any more.
    pub fn clear(&mut self) {
        self.active = None;
        self.behind.clear();
    }

    /// The list of the host changed.
    pub fn follow(&mut self, sessions: &[Session]) {
        self.behind
            .retain(|(id, _)| sessions.iter().any(|row| row.id == *id));
        if let Some(window) = self.window() {
            window.follow_shells(sessions);
        }
    }

    pub fn suspend(&mut self) {
        if let Some(window) = self.window() {
            window.suspend_input(None);
        }
    }

    /// An agent whose conversation holds a draft or an answer that only this
    /// window has.
    pub fn draft(&self) -> Option<u64> {
        let drafts = |(_, window): &&(u64, Window)| {
            let chat = window.workspace.as_ref().and_then(|w| w.codex.as_ref());
            chat.is_some_and(ChatPanel::has_unfinished_input)
        };
        self.all().find(drafts).map(|(id, _)| *id)
    }

    pub fn typing(&self) -> bool {
        self.all().any(|(_, window)| window.typing())
    }
}

/// The agent that was in front last. After a restart its terminal comes back
/// with the page of the agents.
#[derive(Default)]
pub(super) struct Last {
    file: Option<PathBuf>,
    id: Option<u64>,
    comes_back: bool,
}

impl Last {
    pub fn load() -> Self {
        let home = togle_native_host::dev_home().ok();
        Self::read(home.map(|home| home.join("desktop-last-agent")))
    }

    fn read(file: Option<PathBuf>) -> Self {
        let text = file.as_ref().map(std::fs::read_to_string);
        let id = text.and_then(|text| text.ok()?.trim().parse().ok());
        Self {
            file,
            id,
            comes_back: id.is_some(),
        }
    }

    /// Someone chose this one, or the page for a new one.
    pub fn keep(&mut self, id: Option<u64>) {
        self.comes_back = false;
        if self.id != id {
            self.id = id;
            let text = id.map(|id| id.to_string()).unwrap_or_default();
            if let Some(file) = &self.file {
                let _ = theme::save_desktop_setting(file, &text);
            }
        }
    }

    /// Only once, and only before someone chose another one.
    pub fn take(&mut self) -> Option<u64> {
        self.id.filter(|_| std::mem::take(&mut self.comes_back))
    }
}

#[cfg(test)]
mod early_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_agent_comes_back_once_after_a_restart() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("desktop-last-agent");
        let read = || Last::read(Some(file.clone()));
        assert_eq!(read().take(), None);
        let mut last = read();
        last.keep(Some(12));
        assert_eq!(last.take(), None, "it is already here");
        let mut last = read();
        assert_eq!((last.take(), last.take()), (Some(12), None));
        // Someone was faster and chose another one.
        let mut last = read();
        last.keep(Some(14));
        assert_eq!(last.take(), None);
        read().keep(None);
        assert_eq!(read().take(), None);
        std::fs::write(&file, "twelve").unwrap();
        assert_eq!(read().take(), None);
    }

    #[test]
    fn the_longest_left_agents_close_and_unfinished_ones_stay() {
        assert!(surplus(&[]).is_empty());
        assert!(surplus(&[(1, false); BEHIND]).is_empty());
        assert_eq!(surplus(&[(1, false); BEHIND + 2]), [0, 1]);
        // One with many terminals leaves less room for the others.
        assert_eq!(surplus(&[(1, false), (6, false), (3, false)]), [0, 1]);
        assert_eq!(surplus(&[(1, true), (6, false), (3, false)]), [1]);
        assert!(surplus(&[(1, true); BEHIND + 2]).is_empty());
    }
}
