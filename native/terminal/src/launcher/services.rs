//! The Inbox and Calendar pages and where their links lead.
use super::{Launcher, Page, SettingsSection, asked::Origin};
use crate::{
    geni::{Geni, Space, Thing},
    meetings,
    plans::Feature,
    services::{Around, ServiceDestination},
};
use eframe::egui;
use togle_native_terminal::pages::accounts::Area;
use togle_session::{Action, AgentProfile, account_plan::Answer};

/// What the Calendar needs from the rest of the window.
fn around<'a>(
    workers: &'a [&'a AgentProfile],
    folder: &'a str,
    geni: &'a Geni,
    managing: bool,
    answers: bool,
) -> meetings::Around<'a> {
    meetings::Around {
        workers,
        folder,
        geni: geni.open,
        managing,
        talks: geni.conversations(),
        answers,
    }
}

impl Launcher {
    /// Whether the Togle account includes private answers during a call. The
    /// offer tells a no from an account that nobody can check now.
    fn private_answers(&self) -> bool {
        self.plan().has(Feature::LiveAssistance) == Answer::Yes
    }

    pub(super) fn show_inbox(&mut self, ctx: &egui::Context) {
        let workers = self.setup.service_profiles();
        // A letter that asks for a meeting gets times from the calendars.
        let offered = self.inbox.asked().and_then(|asked| {
            let offered = self.preparation.offer(
                ctx,
                &mut self.client,
                &mut self.meetings,
                &workers,
                &asked,
            )?;
            Some((asked.key, offered))
        });
        if self.inbox.offer(offered) {
            ctx.request_repaint();
        }
        let workers = self.setup.known_service_profiles();
        let open = self.inbox.open_letter_key();
        let talked = open.is_some_and(|key| self.geni.has_conversation(key.id()));
        let around = Around {
            workers: &workers,
            folder: &self.folder,
            geni: self.geni.open,
            managing: self.manages(Area::Inbox),
            talked,
        };
        let next = self.inbox.show_inbox(ctx, &mut self.client, around);
        for (key, words) in self.inbox.take_events() {
            self.happened(&Thing::Letter(key), words);
        }
        self.follow_service(ctx, next);
    }

    pub(super) fn show_meetings(&mut self, ctx: &egui::Context) {
        let managing = self.manages(Area::Calendar);
        let answers = self.private_answers();
        let workers = self.setup.known_service_profiles();
        let around = around(&workers, &self.folder, &self.geni, managing, answers);
        let next = self
            .preparation
            .show(ctx, &mut self.client, &mut self.meetings, &around);
        let status = self.meetings.show_status(ctx, &mut self.client, &workers);
        let next = self
            .meetings
            .show_calendar_settings(ctx, &mut self.client, &workers, &self.folder)
            .or(next)
            .or(status);
        self.follow_service(ctx, next);
    }

    /// The dialogs about meetings. A live meeting has some over any page.
    pub(super) fn show_meeting_dialogs(&mut self, ctx: &egui::Context) {
        let managing = self.manages(Area::Calendar);
        let answers = self.private_answers();
        let workers = self.setup.service_profiles();
        let around = around(&workers, &self.folder, &self.geni, managing, answers);
        let next =
            self.preparation
                .show_dialogs(ctx, &mut self.client, &mut self.meetings, &around);
        self.follow_service(ctx, next);
        for (event, words) in self.preparation.take_happened() {
            self.event_happened(event, words);
        }
    }

    /// The live meeting, in the panel of Geni.
    pub(super) fn show_live_meeting(&mut self, ctx: &egui::Context, space: Space) {
        let managing = self.manages(Area::Calendar);
        let answers = self.private_answers();
        let workers = self.setup.service_profiles();
        let around = around(&workers, &self.folder, &self.geni, managing, answers);
        let mut ui = egui::Ui::new(
            ctx.clone(),
            egui::Id::new("live-meeting"),
            egui::UiBuilder::new()
                .layer_id(space.layer)
                .max_rect(space.rect),
        );
        ui.set_clip_rect(space.rect);
        let next = self.preparation.show_live(
            &mut ui,
            &mut self.client,
            &mut self.meetings,
            &around,
            space.room,
        );
        self.follow_service(ctx, next);
    }

    pub(super) fn follow_service(&mut self, ctx: &egui::Context, next: Option<ServiceDestination>) {
        match next {
            Some(ServiceDestination::AskGeni(suggestion)) => {
                self.geni.suggest_service(suggestion);
                ctx.request_repaint();
            }
            Some(ServiceDestination::Ask(words)) => {
                self.geni.ask(words);
                ctx.request_repaint();
            }
            Some(ServiceDestination::ManageCalendar) => self.manage(ctx, Area::Calendar),
            Some(ServiceDestination::Talk(event)) => {
                self.geni.ask_about(Thing::Event(event), "");
                ctx.request_repaint();
            }
            Some(ServiceDestination::AiConnection) => {
                self.page = Page::AiConnection;
                self.settings_jump = Some(SettingsSection::Connection);
            }
            Some(ServiceDestination::PrivateAnswers) => self.offer(Some(Feature::LiveAssistance)),
            Some(ServiceDestination::Inbox) => self.page = Page::Inbox,
            Some(ServiceDestination::Calendar) => self.page = Page::Meetings,
            Some(ServiceDestination::Invite { more }) => {
                if let Some(asked) = self.inbox.asked() {
                    let workers = self.setup.service_profiles();
                    self.preparation
                        .invite(&mut self.meetings, &workers, &asked, more);
                    ctx.request_repaint();
                }
            }
            Some(ServiceDestination::ConnectCalendar) => {
                self.page = Page::Meetings;
                self.meetings.open_calendar_settings();
            }
            Some(ServiceDestination::Meeting(id)) => {
                self.preparation.select(id);
                self.page = Page::Meetings;
            }
            Some(ServiceDestination::Source(request)) => {
                self.inbox.reveal_request(request);
                self.page = Page::Inbox;
            }
            Some(ServiceDestination::AskAbout(key)) => {
                self.geni.ask_about(Thing::Letter(key), "");
                ctx.request_repaint();
            }
            Some(ServiceDestination::Manage) => self.manage(ctx, Area::Inbox),
            Some(ServiceDestination::PickAccount(area)) => self.pick_account(ctx, area),
            Some(ServiceDestination::Account(account, service)) => {
                self.pick_account(ctx, Area::of(service));
                self.geni.areas.seek(account, service);
            }
            Some(ServiceDestination::Tools) => self.show_section(SettingsSection::Tools),
            Some(ServiceDestination::Device(key)) => {
                self.device_in_front = Some(key);
                self.page = Page::Devices;
            }
            Some(ServiceDestination::Terminal) => self.page = Page::Agents,
            Some(ServiceDestination::Profiles) => self.show_section(SettingsSection::Agents),
            Some(ServiceDestination::Computers(service)) => {
                self.geni.review_agents(service, None);
                ctx.request_repaint();
            }
            Some(ServiceDestination::Setup { profile, folder }) => {
                let mut known = self.setup.known_profiles().into_iter();
                let worker = known.find(|worker| worker.schedule_key() == profile);
                let start = worker.map(|worker| Action::LaunchProfile {
                    provider: worker.provider,
                    id: worker.id.clone(),
                    folder,
                });
                self.show_agents();
                self.error = None;
                match start {
                    Some(start) => self.request(ctx, Origin::Page, start),
                    None => {
                        let gone = "The profile of this agent is gone from this computer.";
                        self.error = Some(gone.into());
                    }
                }
            }
            Some(ServiceDestination::Task(id)) => {
                self.page = Page::Tasks;
                self.tasks.open_task(id);
            }
            Some(ServiceDestination::Run(id)) => {
                self.page = Page::Agents;
                self.error = self
                    .refresh()
                    .and_then(|()| self.open(id).map(drop))
                    .err()
                    .map(|error| error.to_string());
            }
            None => {}
        }
    }
}
