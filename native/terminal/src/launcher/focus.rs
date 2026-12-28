//! What stands around the terminal of a session: the list of all sessions, and
//! the focus mode, which gives the terminal the whole page. Someone who types
//! in the terminal goes on typing there after either of them.
use super::{Launcher, computers::Place, keys::terminal_types};
use crate::session_header::Around;
use eframe::egui::Context;
use togle_native_terminal::{pages::session::Press, view};

/// The focus mode hides the navigation, the list of sessions and everything in
/// the header but the name. A Geni session shows its terminal. Leaving it
/// brings all of it back as it was.
#[derive(Default)]
pub(super) struct Focus {
    /// The session whose terminal has the page.
    session: Option<Place>,
    /// Ask Geni was open in the last frame.
    geni: bool,
}

impl Launcher {
    /// The session whose terminal the page shows.
    pub(super) fn in_front(&self) -> Option<Place> {
        if !self.in_view().has_terminal() || self.over().is_some() {
            return None;
        }
        if self.paired.in_use() {
            let (device, key) = self.paired.front()?;
            return Some(Place::Paired { device, key });
        }
        self.desk.shown().map(Place::Local)
    }

    /// Whether the terminal has the page for itself.
    pub(super) fn focused(&self) -> bool {
        self.around.focus.session.is_some()
    }

    /// Runs before anything is drawn. The focus mode ends when another page or
    /// session shows, and when Ask Geni opens.
    pub(super) fn follow_focus(&mut self) {
        let front = self.in_front();
        let open = self.geni.open;
        let focus = &mut self.around.focus;
        let opened = open && !std::mem::replace(&mut focus.geni, open);
        if opened || focus.session != front {
            focus.session = None;
        }
    }

    pub(super) fn leave_focus(&mut self) {
        self.around.focus.session = None;
    }

    pub(super) fn toggle_focus(&mut self, ctx: &Context) {
        // The list of a narrow window has no terminal beside it.
        if self.focused() || view::narrow(ctx) && self.lists_sessions() {
            self.leave_focus();
        } else {
            self.around.focus.session = self.in_front();
        }
        self.type_on(ctx);
    }

    /// The button that someone pressed gives the keyboard back.
    fn type_on(&mut self, ctx: &Context) {
        if !terminal_types(ctx) {
            ctx.memory_mut(|memory| {
                if let Some(id) = memory.focused() {
                    memory.surrender_focus(id);
                }
            });
            self.turned_page();
        }
        ctx.request_repaint();
    }

    /// The buttons at both ends of the header over a session. One that lies
    /// over another page has none.
    pub(super) fn beside_session(&self, ctx: &Context) -> Around<'static> {
        if self.over().is_some() {
            return Around::default();
        }
        let (narrow, focused) = (view::narrow(ctx), self.focused());
        Around {
            back: narrow.then_some("list"),
            list: (!narrow && !focused).then(|| self.lists_sessions()),
            focus: Some(focused),
            ..Around::default()
        }
    }

    pub(super) fn press_beside(&mut self, ctx: &Context, press: Press) {
        match press {
            Press::Back | Press::List => {
                self.browse_sessions(ctx);
                self.type_on(ctx);
            }
            Press::Focus => self.toggle_focus(ctx),
            _ => {}
        }
    }
}
