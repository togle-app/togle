//! What the window does when Geni names a place or opens a page.
use super::{Launcher, Page, SettingsSection};
use crate::geni::{Destination, Surroundings, Tab};
use anyhow::{Result, bail};
use eframe::egui;
use togle_native_terminal::ui::assistant::SessionLocation;
use togle_session::{Action, AttentionId, Reply, Service};

impl Page {
    /// Inbox never gives its place to a page of Geni.
    const fn tab(self) -> Option<Tab> {
        match self {
            Self::Tasks => Some(Tab::Tasks),
            Self::Agents => Some(Tab::Agents),
            Self::Meetings => Some(Tab::Meetings),
            Self::AiConnection => Some(Tab::Settings),
            Self::Inbox => None,
        }
    }
}

impl From<Tab> for Page {
    fn from(tab: Tab) -> Self {
        match tab {
            Tab::Tasks => Self::Tasks,
            Tab::Agents => Self::Agents,
            Tab::Meetings => Self::Meetings,
            Tab::Settings => Self::AiConnection,
        }
    }
}

impl Launcher {
    /// A page of Geni takes the place of what this tab shows.
    pub(super) fn covered(&self) -> bool {
        let page = self.geni.page_tab();
        page.is_some() && page == self.page.tab()
    }

    /// The panel. `chosen` says that someone pressed a tab.
    pub(super) fn show_geni(&mut self, ctx: &egui::Context, chosen: bool) {
        if chosen {
            self.geni.choose_tab(self.page.tab());
        }
        let around = Surroundings {
            names: &self.agents.names,
            folder: &self.folder,
            paired: &self.paired,
        };
        if let Some(next) = self.geni.show(ctx, &mut self.client, &around) {
            self.follow(ctx, next);
        }
        if let Some(tab) = self.geni.take_tab(ctx) {
            self.page = tab.into();
            ctx.request_repaint();
        }
    }

    /// The page that covers this tab.
    pub(super) fn show_geni_page(&mut self, ctx: &egui::Context) {
        self.refresh_sessions(ctx);
        let around = Surroundings {
            names: &self.agents.names,
            folder: &self.folder,
            paired: &self.paired,
        };
        if let Some(next) = self.geni.show_page(ctx, &mut self.client, &around) {
            self.follow(ctx, next);
        }
    }

    fn follow(&mut self, ctx: &egui::Context, destination: Destination) {
        self.geni.reveal_destination(ctx);
        ctx.request_repaint();
        match destination {
            Destination::Agents => self.page = Page::Agents,
            Destination::Usage => {
                self.page = Page::Agents;
                self.usage.active = true;
            }
            Destination::Tasks => self.page = Page::Tasks,
            Destination::Inbox => self.page = Page::Inbox,
            Destination::Meetings => self.page = Page::Meetings,
            Destination::Meeting(id) => {
                self.page = Page::Meetings;
                if self.preparation.has_unfinished_input() {
                    self.error = Some("Finish your meeting edits before changing meetings.".into());
                } else {
                    self.preparation.select(id);
                }
            }
            Destination::NewMeeting(title) => {
                self.page = Page::Meetings;
                self.preparation.draft_meeting(title);
            }
            Destination::Calendars => {
                self.page = Page::Meetings;
                self.meetings.open_calendar_settings();
            }
            Destination::AiConnection => self.show_section(SettingsSection::Connection),
            Destination::Preferences(place) => {
                use togle_session::geni_work::Place;
                self.show_section(match place {
                    Place::Keys => SettingsSection::Keys,
                    _ => SettingsSection::Agents,
                })
            }
            Destination::Devices => self.show_section(SettingsSection::Devices),
            Destination::Profiles => {
                self.page = Page::Agents;
                self.active = None;
                self.local = true;
                self.paired.show_local();
            }
            Destination::Service(Service::Calendar) => {
                self.page = Page::Meetings;
                if !self.preparation.has_unfinished_input() {
                    self.preparation.show_agenda();
                }
                self.meetings.configure(Service::Calendar);
            }
            Destination::Service(service) => {
                self.page = Page::Inbox;
                self.inbox.configure(service);
            }
            Destination::ScheduleTask(instructions) => {
                self.page = Page::Tasks;
                self.tasks.schedule_task(instructions, true);
            }
            Destination::Scheduled => {
                self.page = Page::Tasks;
                self.tasks.open_scheduled();
            }
            Destination::Master(link) => {
                self.page = Page::Agents;
                let opened = self.open_geni_master(link);
                self.error = opened.err().map(|error| error.to_string());
            }
            Destination::Review(review) => {
                self.page = Page::Agents;
                let opened = self.open_geni_review(review);
                self.error = opened.err().map(|error| error.to_string());
            }
        }
    }

    fn show_section(&mut self, section: SettingsSection) {
        self.page = Page::AiConnection;
        self.settings_jump = Some(section);
    }

    pub(super) fn open_geni_review(&mut self, review: AttentionId) -> Result<()> {
        self.refresh()?;
        let found = self
            .sessions
            .iter()
            .any(|row| row.id == review.session && row.agent_item() && !row.ended);
        if !found
            || !matches!(self.client.call(Action::Attention)?,
            Reply::Attention(alerts) if alerts.iter().any(|alert| alert.id == review))
        {
            bail!("This request is no longer waiting. Refresh Ask Geni.")
        }
        self.open(review.session)?;
        if let Some((active, window)) = &mut self.active
            && *active == review.session
            && let Some(workspace) = &mut window.workspace
        {
            if workspace.terminal_history {
                window.focus_cli();
            } else if let Some(chat) = &mut workspace.codex {
                chat.review(review.request);
                workspace.show_chat = true;
            }
        }
        Ok(())
    }

    fn open_geni_master(&mut self, link: SessionLocation) -> Result<()> {
        if let Some(device) = link.host {
            if link.process.is_some() || self.paired.has_unfinished_input() {
                bail!("Finish the pending input before opening another agent.");
            }
            self.suspend_local();
            self.paired
                .reveal_master(&mut self.client, device, link.session, link.terminal);
            return Ok(());
        }
        self.refresh()?;
        if !link.terminal
            || !self.sessions.iter().any(|row| {
                row.id == link.session
                    && Some(row.pid) == link.process
                    && row.agent_item()
                    && row.cli.is_some()
                    && !row.ended
            })
        {
            bail!("This agent changed. Open the session list again.")
        }
        self.open(link.session)?;
        if let Some((id, window)) = &mut self.active
            && *id == link.session
            && window
                .workspace
                .as_ref()
                .is_some_and(|w| Some(w.master.pid) == link.process && !w.master.ended)
            && !window.primary.ended()
        {
            window.focus_cli();
            Ok(())
        } else {
            bail!("Could not open the original agent terminal.")
        }
    }
}
