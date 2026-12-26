//! The dialog about Togle Pro, over whatever is open. The page below keeps its
//! place and its drafts.
use super::{Launcher, Page, SettingsSection};
use crate::plans::Feature;
use eframe::egui::Context;
use togle_native_terminal::pages::{plans::OfferAction, settings::Section};
use togle_session::account_plan::{Obstacle, PlanState};

impl Launcher {
    /// Tells what Pro adds to this function, or compares the plans.
    pub(super) fn offer(&mut self, feature: Option<Feature>) {
        self.plans.open(feature);
    }

    /// What is known about the Togle account. `has` tells whether it includes
    /// a function, and an unknown answer is neither a yes nor a no.
    pub(super) fn plan(&self) -> &PlanState {
        self.plans.state()
    }

    /// Tells the pages of the devices what the relay and the account allow. A
    /// host that can't tell the plan leaves both to the relay.
    pub(super) fn follow_access(&mut self) {
        let plan = self.plans.shown().filter(|plan| plan.signed_in());
        let paused = plan.is_some_and(PlanState::remote_paused);
        let adds = plan.is_none_or(PlanState::may_add);
        self.devices.allow(paused, adds);
        let obstacle = plan.and_then(PlanState::obstacle);
        self.devices
            .follow_group(obstacle == Some(Obstacle::GroupChanged));
    }

    pub(super) fn follow_plan(&mut self, ctx: &Context) {
        // A sign-in goes on after someone left its page.
        self.devices.refresh_pending(ctx, &mut self.client);
        if let Some(account) = self.devices.account() {
            self.plans.keep_to(account);
        }
        let settings = self.page == Page::AiConnection;
        let shown = [Section::Account, Section::Devices].map(Some);
        let narrow = togle_native_terminal::view::narrow(ctx);
        let near = settings && shown.contains(&self.settings.place.section(narrow));
        self.plans
            .follow(ctx, &mut self.client, near || self.page == Page::Devices);
    }

    pub(super) fn show_offer(&mut self, ctx: &Context) {
        match self.plans.show(ctx, &mut self.client) {
            Some(OfferAction::SignIn) => self.open_settings(ctx, SettingsSection::Connection),
            Some(OfferAction::Server) => {
                self.leave_settings();
                self.geni.ask("/setup-vps".into());
            }
            _ => {}
        }
    }
}
