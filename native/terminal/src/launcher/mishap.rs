//! Where the window goes when a page keeps failing.
use super::{Launcher, Page};

impl Launcher {
    /// Goes to a page without a terminal. What lay over the page is closed,
    /// because it can be what failed. A task that someone writes there stays
    /// in its box.
    pub(super) fn leave_failing_page(&mut self) {
        self.page = Page::Today;
        self.behind = Page::Today;
        self.settings.open = false;
        self.around.over = None;
        self.geni.open = false;
        if self.quick_task.is_open() {
            self.quick_task.toggle();
        }
    }
}
