//! A page that Geni opens takes the place of its normal tab. The
//! conversation stays in the panel.
use super::{Client, Density, Destination, Geni, assistant, panel::Surroundings, theme};
use assistant::{OpenPage, OpenPages, SettingsHost, SettingsLink};
use eframe::egui::{CentralPanel, Context, Frame, Margin, Ui};
use togle_session::{GeniConnection, Service};

/// In a narrower window the open panel would cover the page.
const BESIDE_PANEL: f32 = 1000.;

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
            OpenPage::Settings => self.assistant.shown(),
            OpenPage::Skills => self.skills.shown(),
            OpenPage::Models => self.models.shown(),
            OpenPage::Checks => self.checks.shown(),
            OpenPage::Goals => self.goals.shown(),
            OpenPage::Work => self.work.shown(),
            OpenPage::Setup => self.service_setup.shown(),
        }
    }

    /// Why closing this page now would lose something.
    pub(super) fn page_edit(&self, page: OpenPage) -> Option<&'static str> {
        match page {
            OpenPage::Settings if self.assistant.memory.dirty() => {
                Some("Save or discard the preference")
            }
            OpenPage::Settings if self.assistant.dirty() => {
                Some("Save the assistant name or go back")
            }
            OpenPage::Skills if self.skills.dirty() => Some("Save the skill or go back"),
            OpenPage::Models if self.models.writing() => Some("Wait for the chat model to save"),
            OpenPage::Checks if self.checks.dirty() => Some("Save the To-do checks or go back"),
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
                Some("Wait for the service host to confirm")
            }
            _ => None,
        }
    }

    fn close_page(&mut self, page: OpenPage) {
        match page {
            OpenPage::Settings => self.assistant.close(),
            OpenPage::Skills => self.skills.dismiss_unedited(),
            OpenPage::Models => self.models.interrupt(),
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

    pub(super) fn open_settings(&mut self) {
        if self.renew(OpenPage::Settings) {
            self.assistant.open();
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
        self.work.leave_foreground();
        for page in OpenPage::ALL {
            if self.page_shown(page) && self.page_edit(page).is_none() {
                self.close_page(page);
            }
        }
        self.messages.keep();
        // Saved data is read again before anyone can act on it.
        self.assistant.suspend();
        self.checks.suspend();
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
        if leaving_work && tab.is_none() && ctx.content_rect().width() < BESIDE_PANEL {
            self.open = true;
            ctx.request_repaint();
        }
        let moved = tab != std::mem::replace(&mut self.pages.tab, tab);
        let forward = std::mem::take(&mut self.pages.forward);
        let tab = tab.filter(|_| moved || forward)?;
        if ctx.content_rect().width() < BESIDE_PANEL {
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
            OpenPage::Settings => self.show_assistant(ui, client, host),
            OpenPage::Checks => self.show_checks(ui, client, around.folder, host),
            OpenPage::Work => self.show_work(ui, client, host),
            OpenPage::Models => {
                self.models.show(ui, Density::Desktop, host);
                self.model_request(client);
                None
            }
            OpenPage::Skills => {
                self.skills.show(ui, Density::Desktop, host);
                self.skill_request(client);
                None
            }
            OpenPage::Goals => {
                let names = (self.assistant.name(), host);
                let review = self.goals.show(ui, Density::Desktop, names);
                self.goal_request(client);
                let master = self.goals.take_location().map(Destination::Master);
                review.map(Destination::Review).or(master)
            }
        }
    }

    fn show_assistant(
        &mut self,
        ui: &mut Ui,
        client: &mut Client,
        host: &str,
    ) -> Option<Destination> {
        let connected = self.connected();
        let model = self
            .connection
            .as_ref()
            .filter(|_| connected)
            .and_then(GeniConnection::display_model);
        let mut links = vec![SettingsLink::Connection, SettingsLink::Accounts];
        if self.skills.available() {
            links.push(SettingsLink::Skills);
        }
        links.extend([SettingsLink::Calendars, SettingsLink::Devices]);
        let state = if connected {
            "Connected"
        } else {
            "Check your connection"
        };
        let settings = SettingsHost {
            name: host,
            model,
            state,
            links: &links,
            notice: self
                .connection
                .as_ref()
                .and_then(|saved| saved.storage.as_deref()),
        };
        let ready = connected && self.pending.is_none();
        let messages = &mut self.messages;
        let link = self
            .assistant
            .show(ui, Density::Desktop, ready, settings, messages);
        if let Some(change) = self.assistant.take_rename() {
            self.rename_assistant(client, change);
        } else if connected {
            self.history_request(client);
            self.memory_request(client);
        }
        match link? {
            SettingsLink::Connection => Some(Destination::AiConnection),
            SettingsLink::Accounts => Some(Destination::Profiles),
            SettingsLink::Devices => Some(Destination::Devices),
            SettingsLink::Skills => {
                self.skills.open();
                None
            }
            SettingsLink::Calendars if client.supports_service_agents() => {
                self.service_setup.open(Service::Calendar, "");
                None
            }
            SettingsLink::Calendars => Some(Destination::Service(Service::Calendar)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Pos2, RawInput, Rect, vec2};
    use togle_session::geni_work::Place;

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
                assert!(geni.work.open(Place::Decisions));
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
