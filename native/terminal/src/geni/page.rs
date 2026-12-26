//! A page that Geni opens takes the place of its normal tab. The
//! conversation stays in the panel.
use super::{Client, Destination, Geni, assistant, panel::Surroundings, theme};
use assistant::{OpenPage, OpenPages};
use eframe::egui::{CentralPanel, Context, Frame, Margin, Ui};
use togle_session::Service;

/// The tab that a page belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Tasks,
    Agents,
    Meetings,
    Settings,
}

/// The open pages and the tab that shows them.
#[derive(Default)]
pub(super) struct Pages {
    open: OpenPages,
    /// Someone chose another place. A page with edits waits for its tab.
    parked: bool,
    /// The tab that came forward last.
    tab: Option<Tab>,
    /// The tab comes forward again, although the page was open before.
    forward: bool,
}

impl Geni {
    fn page_shown(&self, page: OpenPage) -> bool {
        match page {
            OpenPage::Checks => self.checks.shown(),
            OpenPage::Goals => self.goals.shown(),
            OpenPage::Work => self.work.shown(),
            OpenPage::Setup => self.service_setup.shown(),
        }
    }

    /// Why closing this page now would lose something.
    pub(super) fn page_edit(&self, page: OpenPage) -> Option<&'static str> {
        match page {
            OpenPage::Checks if self.checks.dirty() => Some("Save the automatic tasks or go back"),
            OpenPage::Goals => self.goals.reload_reason(),
            OpenPage::Work => self.work.reload_reason(),
            OpenPage::Setup if self.enrollment.pending() => Some("Wait for VPS setup to finish"),
            OpenPage::Setup if self.enrollment.edited() => {
                Some("Finish the VPS sign-in or clear the code")
            }
            OpenPage::Setup if self.enrollment.editing_sharing() => {
                Some("Review or discard the VPS permissions")
            }
            OpenPage::Setup if self.service_setup.writing() => {
                Some("Wait for the computer to confirm")
            }
            _ => None,
        }
    }

    fn close_page(&mut self, page: OpenPage) {
        match page {
            OpenPage::Checks => self.checks.interrupt(),
            OpenPage::Goals => self.goals.close(),
            OpenPage::Work => self.work.close(),
            OpenPage::Setup => {
                self.service_setup.close();
                self.enrollment.clear();
            }
        }
    }

    fn settle(&mut self) {
        let mut pages = std::mem::take(&mut self.pages.open);
        if pages.update(|page| self.page_shown(page)) || pages.top().is_none() {
            self.pages.parked = false;
        }
        self.pages.open = pages;
    }

    fn bring_forward(&mut self, page: OpenPage) {
        self.settle();
        self.pages.open.raise(page);
        self.pages.parked = false;
        self.pages.forward = true;
    }

    /// Makes room for a page that opens anew. One with edits comes forward
    /// instead.
    pub(super) fn renew(&mut self, page: OpenPage) -> bool {
        if self.page_edit(page).is_none() {
            self.close_page(page);
            return true;
        }
        self.bring_forward(page);
        self.prompt_error =
            Some("Save or discard this edit before you open the page again.".into());
        false
    }

    /// Someone can review the agents of paired computers here.
    pub(crate) fn reaches_computers(&self, client: &Client) -> bool {
        self.connected() && client.supports_paired_services()
    }

    /// Opens the review of the agents that can read a service: those of the
    /// computer with this name, or of all of them.
    pub(crate) fn review_agents(&mut self, service: Service, host: Option<&str>) {
        if self.renew(OpenPage::Setup) {
            let label = service.label();
            let request = host.map(|host| format!("Manage my {label} checks on {host}"));
            let request = request.unwrap_or_default();
            self.service_setup.open(service, &request);
        }
    }

    /// Shows the page that holds an edit. Returns whether there is one.
    pub(super) fn reveal_page_edit(&mut self) -> bool {
        let mut pages = OpenPage::ALL.into_iter();
        let edited = pages.find(|page| self.page_edit(*page).is_some());
        if edited == Some(OpenPage::Goals) {
            // Unsent messages are kept even while no page shows them.
            self.goals.reveal_edit();
        }
        if let Some(page) = edited {
            self.bring_forward(page);
        }
        edited.is_some()
    }

    /// Someone chose another place. A page without edits closes. One with
    /// edits waits until its tab is chosen again.
    pub fn leave_page(&mut self) {
        self.meeting_sent = None;
        self.work.leave_foreground();
        for page in OpenPage::ALL {
            if self.page_shown(page) && self.page_edit(page).is_none() {
                self.close_page(page);
            }
        }
        // Saved data is read again before anyone can act on it.
        if !self.saves_checks() {
            self.checks.suspend();
        }
        self.settle();
        self.pages.parked = self.pages.open.top().is_some();
    }

    /// A tab was chosen, even if it was in view before. It shows its page
    /// with edits.
    pub fn choose_tab(&mut self, tab: Option<Tab>) {
        self.leave_page();
        if tab.is_some() && self.tab_of_page() == tab {
            self.pages.parked = false;
        }
    }

    fn tab_of_page(&self) -> Option<Tab> {
        Some(match self.pages.open.top()? {
            OpenPage::Checks => Tab::Tasks,
            OpenPage::Goals => Tab::Agents,
            OpenPage::Work => match self.work.place() {
                Some(
                    togle_session::geni_work::Place::Todo | togle_session::geni_work::Place::Calls,
                ) => Tab::Tasks,
                Some(togle_session::geni_work::Place::Meetings) => Tab::Meetings,
                Some(_) => Tab::Settings,
                None => Tab::Agents,
            },
            OpenPage::Setup if self.service_setup.service() == Some(Service::Calendar) => {
                Tab::Meetings
            }
            _ => Tab::Settings,
        })
    }

    /// The tab whose place the page takes now.
    pub fn page_tab(&self) -> Option<Tab> {
        self.tab_of_page().filter(|_| !self.pages.parked)
    }

    /// The tab that has to come forward, because a page opened there.
    pub fn take_tab(&mut self, ctx: &Context) -> Option<Tab> {
        let leaving_work = !self.pages.parked
            && self.pages.open.top() == Some(OpenPage::Work)
            && !self.work.shown();
        self.settle();
        let tab = self.page_tab();
        if leaving_work && tab.is_none() && self.dock.over(ctx) {
            self.open = true;
            ctx.request_repaint();
        }
        let moved = tab != std::mem::replace(&mut self.pages.tab, tab);
        let forward = std::mem::take(&mut self.pages.forward);
        let tab = tab.filter(|_| moved || forward)?;
        if self.dock.over(ctx) {
            self.open = false;
        }
        Some(tab)
    }

    /// Draws the page instead of the content of its tab.
    pub fn show_page(
        &mut self,
        ctx: &Context,
        client: &mut Client,
        around: &Surroundings<'_>,
    ) -> Option<Destination> {
        let margin = Margin {
            left: 16,
            right: 8,
            top: 14,
            bottom: 0,
        };
        let frame = Frame::NONE
            .fill(theme::palette(&ctx.style().visuals).surface)
            .inner_margin(margin);
        CentralPanel::default()
            .frame(frame)
            .show(ctx, |ui| self.page(ui, client, around))
            .inner
    }

    fn page(
        &mut self,
        ui: &mut Ui,
        client: &mut Client,
        around: &Surroundings<'_>,
    ) -> Option<Destination> {
        let host = around.paired.computer();
        match self.pages.open.top()? {
            OpenPage::Setup => {
                let connected = self.connected();
                self.show_setup(ui, client, around.paired, around.folder, connected);
                None
            }
            OpenPage::Checks => self.show_checks(ui, client, around.folder, host),
            OpenPage::Work => self.show_work(ui, client, host),
            OpenPage::Goals => {
                let names = (self.assistant.name(), host);
                let review = self.goals.show(ui, names);
                self.goal_request(client);
                let master = self.goals.take_location().map(Destination::Master);
                review.map(Destination::Review).or(master)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Pos2, RawInput, Rect, vec2};
    use togle_session::goals::GoalTarget;

    #[test]
    fn the_agents_of_a_service_open_where_its_messages_are() {
        let ctx = Context::default();
        let _ = ctx.run(RawInput::default(), |ctx| {
            for (service, tab) in [
                (Service::Email, Tab::Settings),
                (Service::Calendar, Tab::Meetings),
            ] {
                let mut geni = Geni::default();
                geni.review_agents(service, Some("Remote PC"));
                assert_eq!(geni.service_setup.service(), Some(service));
                assert_eq!(geni.take_tab(ctx), Some(tab));
            }
        });
    }

    #[test]
    fn narrow_review_returns_to_chat_only_when_the_user_stays_here() {
        let ctx = Context::default();
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(650., 630.))),
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| {
            for away in [true, false] {
                let mut geni = Geni {
                    open: true,
                    ..Default::default()
                };
                geni.work.configure(true);
                geni.work.session(GoalTarget {
                    host: None,
                    session: 1,
                    version: "v1".into(),
                });
                assert_eq!(geni.take_tab(ctx), Some(Tab::Agents));
                assert!(!geni.open);
                if away {
                    geni.leave_page();
                } else {
                    geni.work.back();
                }
                assert_eq!(geni.take_tab(ctx), None);
                assert_eq!(geni.open, !away);
            }
        });
    }
}
