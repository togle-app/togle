//! What the window does when Geni names a place or opens a page.
mod facts;
mod updates;

use super::{Launcher, Page, SettingsSection, asked::Review};
use crate::{
    geni::{Agents, Around, Destination, Surroundings, Tab, Thing},
    services::{LetterKey, Standing},
};
use anyhow::{Result, bail};
use eframe::egui;
use togle_native_terminal::ui::assistant::{Known, SessionLocation, TaskList};
use togle_session::{AttentionId, Service, geni_threads::Topic};

impl Page {
    /// The other pages never give their place to a page of Geni.
    pub(super) const fn tab(self) -> Option<Tab> {
        match self {
            Self::Tasks => Some(Tab::Tasks),
            Self::Agents | Self::Sessions => Some(Tab::Agents),
            Self::Meetings => Some(Tab::Meetings),
            Self::AiConnection => Some(Tab::Settings),
            Self::Today | Self::Inbox | Self::Devices | Self::Teams => None,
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

    /// The panel, beside the page or over it.
    pub(super) fn show_geni(&mut self, ctx: &egui::Context) {
        if self.preparation.take_live() {
            self.geni.open_live();
        }
        self.offer_start(ctx);
        self.settle_assistant();
        let (open, unsaved) = self.tasks.adding();
        self.geni.task_form(open, unsaved);
        self.feed_areas(ctx);
        self.follow_agents();
        let library = self.library_shows();
        self.geni.lent = library;
        let around = self.around_geni(ctx);
        let around = Surroundings {
            names: &self.agents.names,
            folder: &self.folder,
            paired: &self.paired,
            setup: &self.setup,
            jobs: self.inbox.schedules(),
            around: &around,
        };

        if let Some(next) = self.geni.show(ctx, &mut self.client, &around) {
            self.follow(ctx, next);
        }
        self.serve_areas(ctx);
        if let Some(space) = self.geni.take_live() {
            self.show_live_meeting(ctx, space);
        }
        if library {
            self.show_library(ctx);
        }
        if let Some(tab) = self.geni.take_tab(ctx) {
            self.page = tab.into();
            ctx.request_repaint();
        }
    }

    /// Tells Geni which agents read the sources now, once the host said so.
    fn follow_agents(&mut self) {
        let lists = [&self.inbox, &self.meetings].map(|panel| panel.schedules());
        if lists.iter().all(Option::is_none) {
            return;
        }
        // One of the two can be a moment behind.
        let mut jobs: Vec<_> = lists
            .into_iter()
            .flatten()
            .flat_map(|all| &all.jobs)
            .collect();
        jobs.sort_by_key(|job| job.version);
        let own = jobs.into_iter().filter_map(|job| {
            let plan = &job.schedule;
            let reads = (plan.service?, &plan.profile, &plan.folder);
            Some((job.id, format!("{reads:?}")))
        });
        self.geni.follow_agents(Agents {
            own: own.collect(),
            paired: self.inbox.assignments(),
        });
    }

    /// The first start on a computer shows how to give Geni its tools.
    fn offer_start(&mut self, ctx: &egui::Context) {
        if self.geni.start_undecided() {
            self.inbox.refresh_letters(ctx, &mut self.client);
            let readers = self.inbox.own_readers();
            let calendars = !self.meetings.calendars().direct.is_empty();
            self.geni
                .offer_start(&self.setup, readers.as_deref(), calendars);
        }
    }

    /// Whether a source of this kind did not answer the last time. It could
    /// hold another meeting or message, so someone chooses then.
    fn misses(&self, kind: impl Fn(Service) -> bool) -> bool {
        let own = self.inbox.own_readers().unwrap_or_default();
        let paired = [&self.inbox, &self.meetings].map(|panel| panel.paired_readers());
        let mut readers = own.iter().chain(paired.iter().flatten());
        readers.any(|reader| {
            kind(reader.service) && matches!(reader.standing, Standing::Away | Standing::Trouble(_))
        })
    }

    /// The page that covers this tab.
    pub(super) fn show_geni_page(&mut self, ctx: &egui::Context) {
        self.refresh_sessions(ctx);
        let around = Surroundings {
            names: &self.agents.names,
            folder: &self.folder,
            paired: &self.paired,
            setup: &self.setup,
            jobs: None,
            around: &Around::default(),
        };
        if let Some(next) = self.geni.show_page(ctx, &mut self.client, &around) {
            self.follow(ctx, next);
        }
    }

    pub(super) fn follow(&mut self, ctx: &egui::Context, destination: Destination) {
        self.geni.reveal_destination(ctx);
        if self.over().is_some() {
            self.leave_over();
            self.give_back();
        }
        ctx.request_repaint();
        match destination {
            Destination::TaskList(list) => {
                match list {
                    TaskList::All => self.tasks.show_all(),
                    TaskList::Suggested => self.tasks.turn_to(crate::tasks::TaskTab::Suggested),
                }
                self.page = Page::Tasks;
            }
            // A title with a time becomes a schedule in the dialog of Tasks.
            Destination::NewTask(request) => {
                self.page = Page::Tasks;
                self.tasks.add_named(request.title, request.account);
            }
            Destination::NextMeeting(words) => {
                let events = self
                    .preparation
                    .upcoming(ctx, &mut self.client, &mut self.meetings);
                let now = self.meetings.calendars().clock.now;
                let starts: Vec<i64> = events.iter().map(|event| event.start).collect();
                let next = next_start(&starts, now)
                    .filter(|_| !self.misses(|service| service == Service::Calendar));
                match next.and_then(|at| events.get(at)) {
                    Some(event) => {
                        let thing = Thing::Event(event.key.clone());
                        self.geni.ask_about(thing, "Prepare me for this meeting");
                    }
                    None => self.geni.answer_here(words, Known::Prepare),
                }
            }
            Destination::ReplyTo(name, words) => {
                let name = name.to_lowercase();
                let letters = match name.is_empty() {
                    true => self.inbox.your_turn(),
                    false => self.inbox.every_letter(),
                };
                let mut found = letters
                    .into_iter()
                    .filter(|letter| meant(&name, letter.who.as_deref().unwrap_or_default()));
                match (found.next(), found.next()) {
                    (Some(one), None) if !name.is_empty() && !self.misses(Service::is_inbox) => {
                        self.geni.ask_about(Thing::Letter(one.key), "Draft a reply");
                    }
                    _ => self.geni.answer_here(words, Known::Reply(name)),
                }
            }
            Destination::UseReply(key, words) => {
                self.inbox.use_reply(&key, &words);
                self.page = Page::Inbox;
            }
            Destination::AccountAgents(area) => self.pick_account(ctx, area),
            Destination::Agents if self.lists_sessions() => {}
            Destination::Agents => self.browse_sessions(ctx),
            Destination::Usage => self.open_settings(ctx, SettingsSection::Usage),
            Destination::Tasks => self.page = Page::Tasks,
            Destination::Today => self.page = Page::Today,
            Destination::Thing(thing) => self.open_thing(ctx, thing),
            Destination::Sessions => self.browse_leads(ctx),
            Destination::Accounts => self.show_section(SettingsSection::Tools),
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
            Destination::Assistant => self.show_section(SettingsSection::Geni),
            Destination::Remembered => {
                self.show_section(SettingsSection::Geni);
                self.settings.assistant.show_habits();
            }
            Destination::Skills => {
                self.show_section(SettingsSection::Geni);
                self.settings.assistant.show_skills();
            }
            Destination::Preferences(place) => {
                use togle_session::geni_work::Place;
                self.show_section(match place {
                    Place::Keys => SettingsSection::Keys,
                    Place::AgentSettings => SettingsSection::Agents,
                    _ => SettingsSection::General,
                })
            }
            Destination::Devices => self.show_section(SettingsSection::Devices),
            Destination::Overview { activity } => self.open_overview(ctx, activity),
            Destination::PlanGoal(words) => self.plan_goal(ctx, &words),
            Destination::Profiles => self.show_section(SettingsSection::Agents),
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
            Destination::ScheduleWords(words) => self.schedule_in_chat(ctx, &words),
            Destination::Master(link) => {
                self.page = Page::Agents;
                let opened = self.open_geni_master(ctx, link);
                self.error = opened.err().map(|error| error.to_string());
            }
            Destination::Review(review) => {
                self.page = Page::Agents;
                self.open_geni_review(ctx, review);
            }
        }
    }

    /// Opens a saved conversation, with its letter or its event beside it
    /// while Togle still has that.
    #[allow(dead_code)]
    pub(super) fn open_conversation(&mut self, ctx: &egui::Context, topic: &Topic) {
        let calendar = topic.service == Some(Service::Calendar);
        let thing = if calendar {
            let calendars = self.meetings.calendars();
            let key = self.preparation.event_named(&calendars, &topic.id);
            key.map(Thing::Event)
        } else {
            let letter = self.inbox.find_letter(&LetterKey::from_id(&topic.id));
            letter.map(|letter| Thing::Letter(letter.key))
        };
        let thing = match thing {
            Some(thing) => {
                self.open_thing(ctx, thing.clone());
                thing
            }
            None => Thing::Past(topic.clone()),
        };
        self.geni.ask_about(thing, "");
    }

    /// Something happened with a letter or an event, such as a reply that
    /// went out. Its conversation with Geni shows it.
    #[allow(dead_code)]
    pub(super) fn happened(&mut self, thing: &Thing, words: &str) {
        if let Some(item) = self.named(thing, &[]) {
            self.geni.happened(&item, words);
        }
    }

    pub(super) fn show_section(&mut self, section: SettingsSection) {
        self.page = Page::AiConnection;
        self.settings_jump = Some(section);
    }

    /// Opens the session of a request at once if the list has it. The request
    /// itself shows when the host says that it still waits.
    fn open_geni_review(&mut self, ctx: &egui::Context, id: AttentionId) {
        self.error = None;
        if self.reviews(id.session, false) {
            if let Err(error) = self.open(id.session) {
                self.error = Some(error.to_string());
                return;
            }
            self.last.keep(self.desk.shown());
        }
        self.visit_request(ctx, Review { id, notice: false }, false);
    }

    /// Whether requests of this session can open here.
    pub(super) fn reviews(&self, session: u64, notice: bool) -> bool {
        let mut rows = self.sessions.iter();
        rows.any(|row| {
            row.id == session && row.agent_item() && !row.ended && (!notice || row.cli.is_some())
        })
    }

    /// Shows a request that still waits, in the session that asks.
    pub(super) fn open_request(&mut self, ctx: &egui::Context, review: AttentionId) -> Result<()> {
        let window = self.open(review.session)?;
        if let Some(workspace) = &mut window.workspace {
            if workspace.terminal_history {
                window.focus_cli();
                window.wants_keys.hold(ctx);
            } else if let Some(chat) = &mut workspace.codex {
                chat.review(review.request);
                workspace.show_chat = true;
            }
        }
        self.last.keep(self.desk.shown());
        Ok(())
    }

    fn open_geni_master(&mut self, ctx: &egui::Context, link: SessionLocation) -> Result<()> {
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
        let window = self.open(link.session)?;
        let same = window
            .workspace
            .as_ref()
            .is_some_and(|w| Some(w.master.pid) == link.process && !w.master.ended);
        if !same || window.primary.ended() {
            bail!("Could not open the original agent terminal.")
        }
        self.enter(ctx, link.session)
    }
}

/// The meeting that "my next meeting" means: the first one that has not
/// started. Two that start together leave the choice to someone.
fn next_start(starts: &[i64], now: i64) -> Option<usize> {
    let mut later = starts.iter().enumerate().filter(|(_, at)| **at >= now);
    let (index, first) = later.next()?;
    later
        .next()
        .is_none_or(|(_, second)| second != first)
        .then_some(index)
}

/// Whether someone who says `name`, in lower case, means this sender. A first
/// name or the whole name does.
fn meant(name: &str, sender: &str) -> bool {
    let sender = sender.to_lowercase();
    !name.is_empty() && (sender == name || sender.split_whitespace().next() == Some(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_next_meeting_has_not_started_and_shares_its_start_with_no_other() {
        assert_eq!(next_start(&[480, 570, 600], 555), Some(1));
        assert_eq!(next_start(&[480, 555], 555), Some(1));
        assert_eq!(next_start(&[570, 570], 555), None);
        assert_eq!(next_start(&[570, 600, 600], 555), Some(0));
        assert_eq!(next_start(&[480], 555), None);
        assert_eq!(next_start(&[], 555), None);
    }

    #[test]
    fn a_first_name_or_the_whole_name_means_a_sender() {
        assert!(meant("maya", "Maya Lin"));
        assert!(meant("mina patel", "Mina Patel"));
        assert!(!meant("patel", "Mina Patel"));
        assert!(!meant("may", "Maya Lin"));
        assert!(!meant("", "Maya Lin"));
    }
}
