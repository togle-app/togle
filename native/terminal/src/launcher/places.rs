//! Where the window is: the page in view, the settings over it, and the list of
//! all sessions beside the terminal.
use super::{Launcher, Page};
use eframe::egui;
use togle_native_terminal::{pages::frame::Tab, view};

impl Page {
    /// Whether it shows the terminal of an agent.
    pub(super) const fn has_terminal(self) -> bool {
        matches!(self, Self::Agents | Self::Sessions)
    }

    /// Whether it has a list, and an entry of it beside the list or in its
    /// place.
    pub(super) const fn has_list(self) -> bool {
        matches!(
            self,
            Self::Tasks | Self::Inbox | Self::Meetings | Self::Sessions
        )
    }
}

impl Launcher {
    /// The page in view. The settings are a dialog over it.
    pub(super) fn in_view(&self) -> Page {
        match self.page {
            Page::AiConnection => self.behind,
            page => page,
        }
    }

    /// Someone chose a place of the navigation, also when it was open before.
    pub(super) fn go(&mut self, ctx: &egui::Context, tab: Tab) {
        match tab {
            Tab::Today => self.turn_to(ctx, Page::Today),
            Tab::Tasks => self.turn_to(ctx, Page::Tasks),
            Tab::Sessions => self.browse_sessions(ctx),
            Tab::Inbox => self.turn_to(ctx, Page::Inbox),
            Tab::Calendar => self.turn_to(ctx, Page::Meetings),
            Tab::Teams => self.turn_to(ctx, Page::Teams),
            Tab::Devices => {
                self.device_in_front = None;
                self.turn_to(ctx, Page::Devices);
            }
        }
    }

    /// Opens a page. What lies over it goes away.
    pub(super) fn turn_to(&mut self, ctx: &egui::Context, page: Page) {
        self.leave_over();
        self.leave_focus();
        self.geni.reveal_destination(ctx);
        self.page = page;
        self.geni.choose_tab(page.tab());
        self.turned_page();
        ctx.request_repaint();
    }

    /// Goes to the sessions and not to one of them. The list of all of them
    /// opens beside the terminal, or instead of it in a narrow window. When it
    /// is open already, it closes.
    pub(super) fn browse_sessions(&mut self, ctx: &egui::Context) {
        // The focus mode hides an open list.
        let open = self.lists_sessions() && !self.focused();
        self.leave_over();
        self.leave_focus();
        self.geni.reveal_destination(ctx);
        self.show_agents();
        if !open {
            self.page = Page::Sessions;
        }
        self.geni.choose_tab(self.page.tab());
        ctx.request_repaint();
    }

    /// Whether the list of all sessions is open.
    pub(super) fn lists_sessions(&self) -> bool {
        self.in_view() == Page::Sessions
    }

    /// Goes to the terminal of a session that someone chose in a list. The
    /// wide list stays beside it where there is room.
    pub(super) fn reveal_session(&mut self, ctx: &egui::Context) {
        self.leave_over();
        self.leave_focus();
        let stays = self.lists_sessions() && !view::narrow(ctx);
        self.page = if stays { Page::Sessions } else { Page::Agents };
        self.geni.reveal_destination(ctx);
        ctx.request_repaint();
    }

    /// Opens the settings over the page.
    pub(super) fn show_preferences(&mut self, ctx: &egui::Context) {
        self.geni.reveal_destination(ctx);
        self.page = Page::AiConnection;
        self.geni.choose_tab(self.page.tab());
        ctx.request_repaint();
    }

    /// Closes the settings. The page behind them takes the keys again.
    #[allow(dead_code)]
    pub(super) fn leave_settings(&mut self) {
        if self.page == Page::AiConnection {
            self.page = self.behind;
            self.turned_page();
        }
    }
}
