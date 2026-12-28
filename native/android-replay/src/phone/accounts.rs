//! Ask Geni over the Inbox or the Calendar shows the whole area. It answers
//! from the summaries that computers share with this phone, so it has no
//! account's own chat and no control over any checks.

use super::{Phone, ProjectPage, navigation::Tab};
use eframe::egui;
use std::collections::BTreeMap;
use togle_native_terminal::{
    areas::{Areas, Want, shared::Shared},
    pages::accounts::{Area, panel::Tab as View},
    ui::{GeniMark, group::EventKey},
};
use togle_session::{InboxAccess, group_reports::Page};

#[derive(Default)]
pub(super) struct Accounts {
    areas: Areas,
    /// The computer of each message in an answer, and how to open it there.
    letters: BTreeMap<String, (String, Option<InboxAccess>)>,
    events: BTreeMap<String, EventKey>,
    agents: BTreeMap<(String, String, &'static str), InboxAccess>,
    /// Someone asked for Geni's own sessions or settings, so the area stands
    /// aside until Ask Geni closes.
    aside: bool,
}

impl Accounts {
    /// Turns the list to the controls of the agent that this ticket names.
    pub(super) fn show_controls(&mut self, ticket: String) {
        self.areas.turn_to(ticket, View::Controls);
    }

    /// One step back inside the panel. False when there is none.
    #[cfg(target_os = "android")]
    pub(super) fn back(&mut self) -> bool {
        !self.aside && self.areas.holds() && self.areas.back()
    }
}

impl Phone {
    /// What the computers share with this phone, for the page of this area.
    fn read_accounts(&mut self, area: Area) {
        let shared = Shared::read(
            self.services.feed(Page::Inbox),
            self.services.feed(Page::Meetings),
            self.account.clone().unwrap_or_default(),
        );
        self.accounts.letters = shared.letters;
        self.accounts.events = shared.events;
        self.accounts.agents = shared.agents;
        let mut world = shared.world;
        world.page = Some(area);
        self.accounts.areas.page(Some(area));
        self.accounts.areas.world = world;
    }

    /// A question from the Calendar page is for the Calendar coordinator. It
    /// goes to Geni while no computer shares a calendar.
    pub(super) fn ask_calendar(&mut self, ctx: &egui::Context, words: String) {
        self.read_accounts(Area::Calendar);
        if !self.accounts.areas.ask(words.clone()) {
            self.accounts.areas.close();
            self.ask_geni(ctx, words);
            return;
        }
        self.accounts.aside = false;
        self.select_tab(ctx, Tab::Geni);
    }

    /// "Manage Inbox" or "Manage Calendar": opens Ask Geni on the whole area,
    /// over the area's page.
    pub(super) fn manage_area(&mut self, ctx: &egui::Context, area: Area) {
        self.accounts.aside = false;
        let page = match area {
            Area::Inbox => ProjectPage::Inbox,
            Area::Calendar => ProjectPage::Meetings,
        };
        self.select_tab(ctx, Tab::Project(page));
        self.select_tab(ctx, Tab::Geni);
        self.accounts.areas.page(Some(area));
        self.accounts.areas.manage(area);
        ctx.request_repaint();
    }

    /// Opens the agents of the area's accounts the same way.
    pub(super) fn pick_account(&mut self, ctx: &egui::Context, area: Area) {
        self.manage_area(ctx, area);
        self.accounts.areas.pick(area, true);
    }

    /// Leads from the conversation with an agent back to the agents of the
    /// Inbox. `manage` says that "Manage Inbox" is what leads on from there.
    pub(super) fn pick_inbox_agent(&mut self, ctx: &egui::Context, manage: bool) {
        self.manage_area(ctx, Area::Inbox);
        if !manage {
            self.accounts.areas.coordinating = None;
        }
        self.accounts.areas.pick(Area::Inbox, false);
    }

    /// The area that Ask Geni stands for: the Inbox or the Calendar below it,
    /// with nothing of them open and nothing else that Geni was called for.
    fn area_below(&self) -> Option<Area> {
        if !self.geni.open || self.geni.called_for_something() {
            return None;
        }
        match self.project? {
            ProjectPage::Inbox if !self.inbox.reading() && self.inbox.selected().is_none() => {
                Some(Area::Inbox)
            }
            ProjectPage::Meetings if !self.meetings.has_selection() => Some(Area::Calendar),
            _ => None,
        }
    }

    /// Draws the area in place of Geni's own screen. False when Ask Geni
    /// stands for something else.
    pub(super) fn show_accounts(&mut self, ui: &mut egui::Ui) -> bool {
        if !self.geni.open {
            self.accounts.areas.close();
            self.accounts.aside = false;
        }
        let area = self.area_below();
        self.accounts.areas.page(area);
        let Some(area) = area.filter(|_| !self.accounts.aside) else {
            return false;
        };
        self.read_accounts(area);
        let name = self.geni.name().to_owned();
        let rect = ui.available_rect_before_wrap();
        let mark = GeniMark::Online { turning: true };
        self.accounts.areas.show(ui, rect, true, &name, mark, None);
        ui.allocate_rect(rect, egui::Sense::hover());
        for want in std::mem::take(&mut self.accounts.areas.wants) {
            self.account_want(ui.ctx(), want);
        }
        true
    }

    fn account_want(&mut self, ctx: &egui::Context, want: Want) {
        let below = self.project.map_or(Tab::Agents, Tab::Project);
        let manage = self.accounts.areas.lists_managed();
        match want {
            Want::Close => self.select_tab(ctx, below),
            Want::Sessions => {
                self.accounts.aside = true;
                self.browse_geni(ctx);
            }
            Want::Settings | Want::Beside => self.accounts.aside = true,
            // The page of the message has what answers it.
            Want::OpenLetter(id) | Want::AskLetter(id, _) => {
                let letter = self.accounts.letters.get(&id).cloned();
                self.select_tab(ctx, Tab::Project(ProjectPage::Inbox));
                if let Some((host, Some(access))) = letter {
                    self.inbox.open_letter(&host, &access);
                }
            }
            Want::OpenAgent(host, account, service) => {
                let key = (host, account, service.label());
                let access = self.accounts.agents.get(&key).cloned();
                self.select_tab(ctx, Tab::Project(ProjectPage::Inbox));
                if let Some(access) = access {
                    self.inbox.open_agent(&key.0, &access, manage);
                }
            }
            Want::OpenEvent(id) | Want::AskEvent(id, _) => {
                let event = self.accounts.events.get(&id).cloned();
                self.select_tab(ctx, Tab::Project(ProjectPage::Meetings));
                if let Some(event) = event {
                    self.meetings.open(event);
                }
            }
            Want::ConnectedTools => {
                self.select_tab(ctx, Tab::Project(ProjectPage::Devices));
            }
            Want::Messages => self.select_tab(ctx, Tab::Project(ProjectPage::Inbox)),
            Want::Meetings => self.select_tab(ctx, Tab::Project(ProjectPage::Meetings)),
            // The panel shows the sources itself, and only the computer that
            // runs their checks changes them. A computer plans the meetings
            // and records a live one. It also keeps the earlier messages with
            // an agent of the Inbox, and the Inbox page shows the newest.
            Want::Earlier(..) => {}
            Want::Checks(..) | Want::Check { .. } | Want::Connection(..) => {}
            Want::Plan(..) | Want::Live | Want::Recover(..) => {}
        }
        ctx.request_repaint();
    }
}
