//! What Geni's panel shows of the window around it: the page beside it, and
//! what its own answers are about. Only what an open panel needs is read.
use super::super::{
    Launcher, Page,
    asked::Origin,
    computers::{self, Agent, Computer, Place},
};
use crate::{
    geni::{Around, Beside, Facts, Item, Opened, Thing, symbol},
    meetings::{OpenEvent, UpcomingKey},
    services::{Letter, OpenLetter},
    tasks::{SessionSources, TaskTarget},
};
use eframe::egui;
use togle_native_terminal::{
    pages::geni::Mark,
    ui::{Symbol, assistant::Known},
    view::{self, State, face_of, initials},
};
use togle_session::{
    Action, Service, Session, geni_threads::Topic, group_reports, planner::agenda::Clock,
};

impl Launcher {
    pub(super) fn around_geni(&mut self, ctx: &egui::Context) -> Around {
        if !self.geni.open {
            return Around::default();
        }
        // The schedules say whether any agent reads an account at all.
        self.inbox.refresh_letters(ctx, &mut self.client);
        let wants = self.geni.wants();
        if wants.is_some() {
            self.sync_shared(ctx);
        }
        let mut computers = self.computers();
        if matches!(wants, Some(Known::Computer(_) | Known::Work)) {
            self.read_schedules(ctx, &mut computers);
        }
        let others = || computers.iter().filter(|row| row.device.is_some());
        let server = others().find(|row| row.server);
        let other = server.or_else(|| others().next());
        let readers = self.inbox.own_readers().map(|mut readers| {
            readers.extend(self.inbox.paired_readers());
            readers.extend(self.meetings.paired_readers());
            readers
        });
        let about = self.geni.about().cloned();
        let host = computers
            .first()
            .map_or(String::new(), |one| one.name.clone());
        Around {
            beside: self.beside(),
            open: self.opened(ctx, &computers),
            about: about.and_then(|thing| self.named(&thing, &computers)),
            other: other.map(|computer| computer.name.clone()),
            calendars: !self.meetings.calendars().direct.is_empty(),
            readers,
            records: self.preparation.call().is_some(),
            tasks: (self.beside() == Beside::Tasks)
                .then(|| self.tasks.listed(&self.sessions, &host)),
            project: self.project(),
            facts: wants.map_or_else(Facts::default, |known| self.facts(ctx, &known, computers)),
        }
    }

    /// The project of the first agent here, or the folder of the window.
    fn project(&self) -> String {
        let mut agents = self.sessions.iter().filter(|row| row.agent_item());
        let agent = agents.find(|row| !row.ended).map(folder);
        agent.unwrap_or_else(|| {
            let folder = std::path::Path::new(self.folder.trim());
            let name = folder.file_name().unwrap_or(folder.as_os_str());
            name.to_string_lossy().into_owned()
        })
    }

    /// What this computer does by the clock, and the accounts it reads. The
    /// other ones share their own.
    fn read_schedules(&mut self, ctx: &egui::Context, computers: &mut [Computer]) {
        let schedules = self.tasks.schedules(ctx, &mut self.client);
        let (reached, routines) = (schedules.reached(), schedules.routines());
        if let Some(own) = computers.iter_mut().find(|one| one.device.is_none()) {
            let accounts = reached.into_iter();
            own.accounts = accounts.map(|row| (row.service, row.words)).collect();
            own.routines = routines.into_iter().map(|row| row.words).collect();
        }
    }

    /// What paired computers share is read while the panel tells it, also
    /// behind a page that doesn't show it.
    fn sync_shared(&mut self, ctx: &egui::Context) {
        use group_reports::Page as Shared;
        for (panel, page) in [
            (&mut self.inbox, Shared::Inbox),
            (&mut self.meetings, Shared::Meetings),
        ] {
            panel.sync_group(ctx, &mut self.client, &self.paired, page, true);
        }
    }

    fn beside(&self) -> Beside {
        match self.in_view() {
            Page::Inbox => Beside::Inbox,
            Page::Meetings => Beside::Calendar,
            Page::Tasks => Beside::Tasks,
            Page::Agents => Beside::Agents,
            Page::Devices => Beside::Devices,
            Page::Today | Page::Sessions | Page::Teams | Page::AiConnection => Beside::Other,
        }
    }

    /// What someone has open on the page. The settings and a page of Geni
    /// cover it.
    fn opened(&mut self, ctx: &egui::Context, computers: &[Computer]) -> Option<Opened> {
        if self.covered() || self.page == Page::AiConnection {
            return None;
        }
        let narrow = view::narrow(ctx);
        match self.beside() {
            Beside::Inbox => self.inbox.opened(narrow).map(open_letter),
            Beside::Calendar => {
                let calendars = self.meetings.calendars();
                let event = self.preparation.opened(&calendars)?;
                Some(open_meeting(event, &calendars.clock))
            }
            Beside::Tasks => {
                let task = self.tasks.opened(narrow, &self.sessions)?;
                let linked = task.session.map(|session| match &task.device {
                    None => Thing::Session(session),
                    Some(device) => Thing::Paired(device.clone(), session.to_string()),
                });
                Some(open_work(Thing::Task(task.key), task.title, linked))
            }
            Beside::Agents => {
                let thing = match self.paired.opened() {
                    Some((device, key)) => Thing::Paired(device.to_owned(), key.to_owned()),
                    None => Thing::Session(self.desk.shown()?),
                };
                self.named(&thing, computers)
            }
            Beside::Devices | Beside::Other => None,
        }
    }

    /// The conversation about an event shows what happened with it.
    pub(in crate::launcher) fn event_happened(&mut self, event: UpcomingKey, words: String) {
        if let Some(event) = self.named(&Thing::Event(event), &[]) {
            self.geni.happened(&event, words);
        }
    }

    /// What this is now. None when it is no longer there.
    pub(super) fn named(&mut self, thing: &Thing, computers: &[Computer]) -> Option<Opened> {
        match thing {
            Thing::Letter(key) => self.inbox.find_letter(key).map(open_letter),
            Thing::Event(key) => {
                let calendars = self.meetings.calendars();
                let event = self.preparation.event(&calendars, key)?;
                Some(open_meeting(event, &calendars.clock))
            }
            Thing::Past(topic) => Some(open_past(topic)),
            Thing::Task(key) => {
                let title = self.tasks.title(key)?;
                Some(open_work(thing.clone(), title, None))
            }
            Thing::Session(id) => {
                let session = self.sessions.iter().find(|row| row.id == *id)?;
                let task = self.tasks.task_of(None, *id);
                let title = self.title_of(session);
                Some(open_work(thing.clone(), title, task.map(Thing::Task)))
            }
            Thing::Paired(device, key) => {
                let mut agents = computers.iter().flat_map(|computer| &computer.agents);
                let agent = agents.find(|agent| {
                    matches!(&agent.place, Place::Paired { device: on, key: name }
                        if on == device && name == key)
                })?;
                let session = key.parse().ok();
                let task = session.and_then(|id| self.tasks.task_of(Some(device), id));
                Some(open_work(
                    thing.clone(),
                    agent.title.clone(),
                    task.map(Thing::Task),
                ))
            }
            Thing::Device(_)
            | Thing::Job(_)
            | Thing::Suggestions
            | Thing::Account(_)
            | Thing::NewTerminal => None,
        }
    }

    fn title_of(&self, session: &Session) -> String {
        if session.agent_item() {
            return computers::local(session, &self.agents.names, &self.tasks).title;
        }
        let label = session.label.clone();
        label.unwrap_or_else(|| "Terminal".into())
    }

    /// What an answer needs that Geni gives without a model.
    fn facts(&mut self, ctx: &egui::Context, known: &Known, computers: Vec<Computer>) -> Facts {
        let clock = self.meetings.calendars().clock;
        let mut facts = Facts {
            date: clock.today().format("%A, %B %-d").to_string(),
            ..Facts::default()
        };
        match known {
            Known::Attention => {
                self.refresh_sessions(ctx);
                self.follow_tasks(ctx);
                self.waiting(&computers, &mut facts);
                facts.letters = self.letters();
                facts.events = self.events(ctx, &clock);
            }
            Known::Letters => facts.letters = self.letters(),
            Known::Agenda | Known::Prepare | Known::NextMeeting => {
                facts.events = self.events(ctx, &clock);
            }
            Known::Reply(name) => facts.letters = self.replies(name),
            Known::Work => {
                self.refresh_sessions(ctx);
                let count = |state| {
                    let agents = computers.iter().flat_map(|one| &one.agents);
                    agents.filter(|agent| agent.state == state).count()
                };
                facts.working = count(State::Working);
                let agents = computers.iter().flat_map(|one| &one.agents);
                facts.asking = agents.filter(|agent| agent.asks()).count();
                facts.left = count(State::Watching);
                let away = self.gone_away();
                facts.offline = away.len();
                facts.agents = agents_of(&computers);
                facts.agents.extend(away);
                facts.routines = self.routines(ctx, &computers);
            }
            Known::Terminal => {
                self.refresh_sessions(ctx);
                facts.sessions = self.shells(&computers);
                facts.sessions.extend(agents_of(&computers));
            }
            Known::Computer(_) => facts.computers = computers,
            Known::Updates(words) => {
                self.refresh_sessions(ctx);
                facts.sessions = self.matching(words);
            }
            Known::Tools
            | Known::Briefing
            | Known::Connect(_)
            | Known::Goal(_)
            | Known::Sources
            | Known::TaskReview
            | Known::TaskExplain
            | Known::TaskUpcoming
            | Known::TaskGuard
            | Known::Asleep
            | Known::Todos { .. }
            | Known::Scheduled(_) => {}
        }
        facts
    }

    fn follow_tasks(&mut self, ctx: &egui::Context) {
        let sources = SessionSources {
            local: &self.sessions,
            archived: self.agents.archived(),
            names: &self.agents.names,
            paired: &mut self.paired,
        };
        let attention = self.geni.attention();
        self.tasks
            .follow(ctx, &mut self.client, &sources, attention);
    }

    /// Tasks that wait for an answer, agents without a task that do, and work
    /// to look at.
    fn waiting(&self, computers: &[Computer], facts: &mut Facts) {
        let here = computers.first().map_or("", |computer| &computer.name);
        let mut known = Vec::new();
        let mut asks = Vec::new();
        let mut reviews = Vec::new();
        for task in self.tasks.pending(&self.sessions) {
            known.extend(task.session.map(|session| match &task.target {
                TaskTarget::Local(_) => Place::Local(session),
                TaskTarget::Shared(device, _) => Place::paired(device, session),
            }));
            let (state, rows) = if task.waits {
                (State::Waiting, &mut asks)
            } else {
                (State::Ready, &mut reviews)
            };
            let computer = task.computer.as_deref().unwrap_or(here);
            rows.push(Item {
                mark: Mark::State(state, view::phase(&task.target)),
                title: task.title,
                detail: if task.offline {
                    format!("{computer} · Offline")
                } else {
                    computer.to_owned()
                },
                opens: Thing::Task(task.target),
            });
        }
        for computer in computers {
            for agent in &computer.agents {
                if agent.asks() && !known.contains(&agent.place) {
                    asks.push(item(computer, agent));
                    known.push(agent.place.clone());
                }
            }
        }
        let local = |place: &Place| match place {
            Place::Local(id) => Some(*id),
            Place::Paired { .. } => None,
        };
        facts.covered = known.iter().filter_map(local).collect();
        facts.waiting = asks.into_iter().chain(reviews).collect();
    }

    fn letters(&self) -> Vec<Item> {
        self.inbox.your_turn().iter().map(letter).collect()
    }

    /// The conversations with someone of this name, or those that need a
    /// reply when nobody is named.
    fn replies(&self, name: &str) -> Vec<Item> {
        if name.is_empty() {
            return self.letters();
        }
        let name = name.to_lowercase();
        let named = |who: &str| {
            let who = who.to_lowercase();
            who == name || who.split_whitespace().any(|part| part == name)
        };
        let all = self.inbox.every_letter();
        let found = all
            .iter()
            .filter(|one| one.who.as_deref().is_some_and(named));
        found.map(letter).collect()
    }

    fn events(&mut self, ctx: &egui::Context, clock: &Clock) -> Vec<Item> {
        let events = self
            .preparation
            .upcoming(ctx, &mut self.client, &mut self.meetings);
        let row = |event: crate::meetings::Upcoming| Item {
            mark: Mark::Time(clock.time(event.start)),
            title: event.title,
            detail: event.account,
            opens: Thing::Event(event.key),
        };
        events.into_iter().map(row).collect()
    }

    /// The terminals of this computer that no agent uses.
    fn shells(&self, computers: &[Computer]) -> Vec<Item> {
        let here = computers.first().map_or("", |computer| &computer.name);
        let shells = self.sessions.iter().filter(|row| {
            row.parent.is_none() && !row.ended && row.background_job.is_none() && !row.agent_item()
        });
        let row = |row: &Session| Item {
            mark: Mark::Icon(Symbol::Terminal),
            title: self.title_of(row),
            detail: format!("{here} · {}", folder(row)),
            opens: Thing::Session(row.id),
        };
        shells.map(row).collect()
    }

    /// The schedules of this computer that run without a person.
    fn routines(&mut self, ctx: &egui::Context, computers: &[Computer]) -> Vec<Item> {
        let here = computers.iter().find(|one| one.device.is_none());
        let here = here.map_or("", |computer| &computer.name);
        let routines = self.tasks.schedules(ctx, &mut self.client).routines();
        let rows = routines.into_iter().map(|routine| Item {
            mark: Mark::Icon(Symbol::Clock),
            title: routine.title,
            detail: format!("{here} · {}", routine.words),
            opens: Thing::Job(routine.job),
        });
        rows.collect()
    }

    /// Goes where a press in the panel leads.
    pub(super) fn open_thing(&mut self, ctx: &egui::Context, thing: Thing) {
        match thing {
            Thing::Task(target) => {
                self.tasks.open_target(target);
                self.page = Page::Tasks;
            }
            Thing::Letter(key) => {
                self.inbox.open_letter(&key);
                self.page = Page::Inbox;
            }
            Thing::Past(_) => {}
            Thing::Event(key) => {
                self.preparation.open_upcoming(ctx, &mut self.client, &key);
                self.page = Page::Meetings;
            }
            Thing::Session(id) => self.enter_place(ctx, Place::Local(id)),
            Thing::Paired(device, key) => self.enter_place(ctx, Place::Paired { device, key }),
            Thing::Device(key) => {
                self.device_in_front = Some(key);
                self.page = Page::Devices;
            }
            Thing::Job(job) => {
                self.tasks.reveal_schedule(job);
                self.page = Page::Tasks;
            }
            Thing::Suggestions => {
                self.tasks.turn_to(crate::tasks::TaskTab::Suggested);
                self.page = Page::Tasks;
            }
            Thing::Account(Service::Calendar) => self.page = Page::Meetings,
            Thing::Account(_) => self.page = Page::Inbox,
            Thing::NewTerminal => {
                self.page = Page::Agents;
                let folder = self.folder.trim().into();
                self.error = None;
                let title = None;
                let start = Action::StartProjectShell { folder, title };
                self.request(ctx, Origin::Page, start);
            }
        }
    }
}

fn folder(session: &Session) -> String {
    let name = session.folder.file_name();
    name.map_or_else(
        || session.folder.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// Those that wait come first, then those that work.
fn agents_of(computers: &[Computer]) -> Vec<Item> {
    let rank = |state| match state {
        State::Waiting => 0,
        State::Working | State::Watching => 1,
        State::Ready => 2,
        _ => 3,
    };
    let mut rows = Vec::new();
    for computer in computers {
        rows.extend(computer.agents.iter().map(|agent| (computer, agent)));
    }
    rows.sort_by_key(|(_, agent)| rank(agent.state));
    let rows = rows.into_iter();
    rows.map(|(computer, agent)| item(computer, agent))
        .collect()
}

fn item(computer: &Computer, agent: &Agent) -> Item {
    let account = agent.account.as_ref().unwrap_or(&agent.maker);
    Item {
        mark: Mark::State(agent.state, view::phase(&agent.place)),
        title: agent.title.clone(),
        detail: if computer.online {
            format!("{} · {account}", computer.name)
        } else {
            format!("{} · {account} · Offline", computer.name)
        },
        opens: match &agent.place {
            Place::Local(id) => Thing::Session(*id),
            Place::Paired { device, key } => Thing::Paired(device.clone(), key.clone()),
        },
    }
}

fn letter(letter: &Letter) -> Item {
    let who = letter.who.as_deref().unwrap_or(&letter.account);
    let place = letter.place.as_deref().unwrap_or(letter.service.label());
    let parts = [letter.who.as_deref(), Some(place), Some(&letter.account)];
    let parts = parts.into_iter().flatten().filter(|part| !part.is_empty());
    Item {
        mark: Mark::Face(initials(who), face_of(who)),
        title: letter.title.clone(),
        detail: parts.collect::<Vec<_>>().join(" · "),
        opens: Thing::Letter(letter.key.clone()),
    }
}

/// " at 9:30 AM today", or " on Fri, Sep 18 at 9:30 AM" on another day.
fn when(clock: &Clock, at: i64) -> String {
    let day = clock.day(at);
    let time = clock.time(at);
    if day == clock.today() {
        format!(" at {time} today")
    } else if Some(day) == clock.today().succ_opt() {
        format!(" at {time} tomorrow")
    } else {
        format!(" on {} at {time}", clock.day_name(day))
    }
}

/// A letter for the panel.
fn open_letter(letter: OpenLetter) -> Opened {
    let (kind, thread) = match letter.service {
        Some(Service::Email) => ("email", false),
        Some(Service::Jira | Service::Github) => ("ticket", true),
        _ => ("message", true),
    };
    let from = letter.who.map(|who| format!(" from {who}"));
    let from = from.unwrap_or_default();
    let place = match letter.service {
        Some(service) => format!("{} ({})", service.label(), letter.account),
        None => letter.account.clone(),
    };
    let said = match letter.text.as_str() {
        "" => String::new(),
        text => format!(". Its agent says: “{}”", text.replace('\n', " ")),
    };
    Opened {
        id: letter.key.id().to_owned(),
        thing: Thing::Letter(letter.key),
        named: format!("the {kind} “{}”{from} in {place}{said}", letter.title),
        title: letter.title,
        place: letter.account,
        service: letter.service,
        symbol: letter.service.map_or(Symbol::Inbox, symbol),
        thread,
        linked: None,
        drafted: letter.drafted,
    }
}

/// A saved conversation for the panel. The question says that its message or
/// event is gone, so that the answer doesn't promise to open or to send it.
fn open_past(topic: &Topic) -> Opened {
    let event = topic.service == Some(Service::Calendar);
    let (kind, left) = match topic.service {
        _ if event => ("meeting", "the calendar"),
        Some(Service::Email) => ("email", "the Inbox"),
        Some(Service::Jira | Service::Github) => ("ticket", "the Inbox"),
        _ => ("message", "the Inbox"),
    };
    let title = &topic.title;
    Opened {
        id: topic.id.clone(),
        thing: Thing::Past(topic.clone()),
        named: format!("the {kind} “{title}”, which is no longer in {left}"),
        title: title.clone(),
        place: topic.account.clone(),
        service: topic.service,
        symbol: topic.service.map_or(Symbol::Inbox, symbol),
        thread: !event && topic.service != Some(Service::Email),
        linked: None,
        drafted: false,
    }
}

/// How much of a brief goes along with a question about its meeting.
const MOST_OF_BRIEF: usize = 2_400;

/// A meeting for the panel.
fn open_meeting(event: OpenEvent, clock: &Clock) -> Opened {
    let when = event.start.map(|at| when(clock, at)).unwrap_or_default();
    let with = match event.guests.as_slice() {
        [] => String::new(),
        guests => format!(" with {}", guests.join(", ")),
    };
    let brief = event.brief.map(|text| {
        let text: String = text.chars().take(MOST_OF_BRIEF).collect();
        format!(". Its brief says: “{}”", text.replace('\n', " "))
    });
    let brief = brief.unwrap_or_default();
    Opened {
        id: event.key.id(),
        thing: Thing::Event(event.key),
        named: format!("the meeting “{}”{when}{with}{brief}", event.title),
        title: event.title,
        place: event.account,
        service: Some(Service::Calendar),
        symbol: Symbol::Calendar2,
        thread: false,
        linked: None,
        drafted: false,
    }
}

/// A task or a session for the panel.
fn open_work(thing: Thing, title: String, linked: Option<Thing>) -> Opened {
    let (kind, symbol) = match thing {
        Thing::Task(_) => ("task", Symbol::Tasks),
        _ => ("session", Symbol::Terminal),
    };
    Opened {
        id: format!("{thing:?}"),
        thing,
        named: format!("the {kind} “{title}”"),
        title,
        place: String::new(),
        service: None,
        symbol,
        thread: false,
        linked,
        drafted: false,
    }
}
