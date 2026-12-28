//! Inbox or Calendar as a whole in Ask Geni, and the accounts' own agents:
//! what is open, what was asked where, and what the window has to do about it.
//! The answers are made from what the agents reported, so nothing here is
//! sent anywhere and no chat reads another one.
mod answers;
pub mod past;
pub mod shared;
pub mod talk;

use crate::{
    pages::{
        accounts::{
            Area, AreaLine, AreaPress, area_label,
            chats::Chats,
            coordinator::{self as co, CoordinatorAction, coordinator},
            panel::{self as direct, PanelAction, Tab, panel},
            reply::Results,
            scope::{self, Context, Recipient, Source, Sources},
        },
        geni::{Send, rows},
        recover::{Failure, Recovery, Step},
        route::Issue,
    },
    ui::GeniMark,
    view,
};
use egui::{Id, Key, Modifiers, Rect, Ui};
use std::{collections::BTreeMap, path::PathBuf};
use togle_session::{Service, planner::agenda::Clock};

pub use answers::Press;

/// What the conversation of an event is asked first.
const PREPARE: &str = "Prepare a brief for this meeting";

/// The checks of one source, here or on a paired computer.
#[derive(Clone, Debug, Default)]
pub struct Check {
    /// The computer that runs them. Empty for this one.
    pub host: String,
    pub account: String,
    pub service: Option<Service>,
    /// Their schedule, when it is on this computer. Also the version of their
    /// source.
    pub job: Option<u64>,
    /// "Scheduled", "Overdue", "Paused", "Checking" or "Not scheduled".
    pub state: String,
    /// "9:14 AM", or that there is no report yet.
    pub updated: String,
    /// "Tomorrow at 9:00 AM", while they start by the clock.
    pub next: Option<String>,
    /// The last one failed.
    pub failed: bool,
}

/// One source as one agent reads it. Two computers, or two agents of this one,
/// can read the same service of the same account.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Place {
    /// The computer that reads it. Empty for this one.
    host: String,
    account: String,
    service: Service,
    version: String,
}

impl Place {
    fn of(source: &Source) -> Self {
        Self {
            host: source.reader.host.clone(),
            account: source.account.clone(),
            service: source.service,
            version: source.version.clone(),
        }
    }

    /// The sources that the agent of an account reads.
    fn all(one: &Recipient) -> Vec<Self> {
        let places = one.inputs.iter().map(|input| Self {
            host: one.reader.host.clone(),
            account: one.account.clone(),
            service: input.service,
            version: input.version.clone(),
        });
        places.collect()
    }
}

/// What the window knows of the accounts now.
#[derive(Default)]
pub struct World {
    /// The area of the page beside the panel.
    pub page: Option<Area>,
    /// The account and the source that the page filters by.
    pub filter: (Option<String>, Option<Service>),
    pub sources: Sources,
    pub results: Results,
    pub checks: Vec<Check>,
    /// The city of the time zone, for days and free times.
    pub city: String,
    /// The name of this computer, which keeps the conversations.
    pub computer: String,
    /// A device that only reads what computers share, so it can't connect an
    /// account.
    pub shared_only: bool,
    /// The time zone here, while this computer keeps what its Inbox agents
    /// said before.
    pub past: Option<chrono_tz::Tz>,
    /// The checks of this computer that failed, with their buttons.
    pub recover: Vec<Recovery>,
}

/// What the window has to do for the panel.
#[derive(Debug, PartialEq, Eq)]
pub enum Want {
    Close,
    Sessions,
    Settings,
    /// Show the conversation about what is open beside the panel.
    Beside,
    OpenLetter(String),
    OpenEvent(String),
    /// Ask these words in the conversation of the message or event.
    AskLetter(String, String),
    AskEvent(String, String),
    /// Plan a meeting: days from today, the start in minutes from midnight and
    /// the length, for this account or for any.
    Plan(u32, u32, u32, Option<String>),
    /// The status of the checks of an area, for one account or for all.
    Checks(Area, Option<String>),
    /// The status of the checks of one source, by its schedule here or by the
    /// computer that runs it.
    Check {
        service: Service,
        account: String,
        job: Option<u64>,
        host: String,
    },
    /// The agent and the tool behind this schedule.
    Connection(Service, u64),
    /// The conversation with the agent of a source that another computer
    /// shares: that computer, the account and the source.
    OpenAgent(String, String, Service),
    ConnectedTools,
    /// Read these parts of what an agent here said before.
    Earlier(String, Vec<past::Part>),
    Messages,
    Meetings,
    /// Turns the panel to the live meeting.
    Live,
    /// A button of a failed check.
    Recover(Step, Service, Failure),
}

/// What showed when someone left the panel for a terminal.
struct Held {
    page: Option<Area>,
    coordinating: Option<Area>,
    direct: Option<Direct>,
    /// Someone went to another page since.
    left: bool,
}

/// The accounts' agents: the list, or the one that someone chose.
#[derive(Clone)]
struct Direct {
    area: Area,
    /// Names the agent as it was when it was chosen.
    ticket: Option<String>,
    tab: Tab,
    /// Opened from "Manage": the coordinator leads the list.
    manage: bool,
    /// Ask Geni was closed before, so going back closes it.
    closes: bool,
    /// Opened from the list of Geni sessions, which lies under it.
    listed: bool,
    /// The agent that reads this service of the account opens as soon as the
    /// accounts are known.
    seeks: Option<(String, Service)>,
}

#[derive(Default)]
pub struct Areas {
    /// "Manage Inbox" or "Manage Calendar": the area shows with all accounts,
    /// whatever page is beside it.
    pub coordinating: Option<Area>,
    direct: Option<Direct>,
    /// The checks of every source of an area, on a device without the status
    /// of the checks.
    checking: Option<Area>,
    /// The source whose checks someone looks at there.
    review: Option<Place>,
    pub world: World,
    /// What the agents here said before.
    pub past: past::Past,
    chats: Chats,
    /// What someone wrote and did not send, by agent or context.
    drafts: BTreeMap<String, String>,
    /// The conversation and its length, as last shown.
    shown: Option<(String, usize)>,
    confirm: bool,
    /// What shows again on its page, after a terminal.
    held: Option<Held>,
    pub wants: Vec<Want>,
    /// The box of the chosen agent takes the keyboard.
    focus: bool,
    /// Where the direct chats are kept. None keeps them in memory only.
    file: Option<PathBuf>,
    loaded: bool,
    sent: u64,
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

impl Areas {
    /// The panel shows an area or an account's agent.
    pub fn holds(&self) -> bool {
        self.direct.is_some()
            || self.checking.is_some()
            || self.coordinating.is_some()
            || self.world.page.is_some()
    }

    /// The coordinator of an area shows, and not the agent of an account.
    pub fn coordinates(&self) -> bool {
        self.direct.is_none() && self.area().is_some()
    }

    /// The area that the coordinator answers for.
    fn area(&self) -> Option<Area> {
        self.coordinating.or(self.world.page)
    }

    /// Shows the whole area with all its accounts.
    pub fn manage(&mut self, area: Area) {
        self.coordinating = Some(area);
        self.direct = None;
        self.checking = None;
        self.confirm = false;
    }

    /// The coordinator of this area shows because someone asked to manage it.
    pub fn manages(&self, area: Area) -> bool {
        self.direct.is_none() && self.coordinating == Some(area)
    }

    /// Lists the agents of the area's accounts.
    pub fn pick(&mut self, area: Area, closed: bool) {
        let manage = self.coordinating == Some(area)
            || self
                .direct
                .as_ref()
                .is_some_and(|one| one.manage && one.area == area);
        self.direct = Some(Direct {
            area,
            ticket: None,
            tab: Tab::Chat,
            manage,
            closes: manage && closed,
            listed: self
                .direct
                .as_ref()
                .is_some_and(|one| one.listed && one.area == area),
            seeks: None,
        });
        self.checking = None;
        self.review = None;
    }

    /// The list of the agents came from "Manage".
    pub fn lists_managed(&self) -> bool {
        self.direct.as_ref().is_some_and(|one| one.manage)
    }

    /// Turns the list to the agent with this ticket.
    pub fn turn_to(&mut self, ticket: String, tab: Tab) {
        if let Some(direct) = &mut self.direct {
            direct.ticket = Some(ticket);
            direct.tab = tab;
        }
    }

    /// Opens the agent that reads this service of the account. The list of the
    /// agents stays while there is none.
    pub fn seek(&mut self, account: String, service: Service) {
        if let Some(direct) = &mut self.direct {
            direct.seeks = Some((account, service));
        }
    }

    fn find_sought(&mut self) {
        let Some(direct) = &mut self.direct else {
            return;
        };
        let Some((account, service)) = direct.seeks.take() else {
            return;
        };
        let found = scope::recipients(&self.world.sources, direct.area);
        let mut found = found.into_iter();
        let one = found.find(|one| one.account == account && one.services().contains(&service));
        if let Some(one) = one {
            direct.ticket = Some(one.ticket);
            direct.tab = Tab::Chat;
            self.focus = true;
        }
    }

    /// Lists the agents for someone who came from the list of Geni sessions.
    /// Going back shows that list again.
    pub fn pick_from_list(&mut self, area: Area) {
        self.pick(area, false);
        if let Some(direct) = &mut self.direct {
            direct.manage = false;
            direct.closes = false;
            direct.listed = true;
        }
    }

    /// The agents lie over the list of Geni sessions.
    pub fn over_list(&self) -> bool {
        self.direct.as_ref().is_some_and(|one| one.listed)
    }

    /// Ask Geni closed, or someone went to another page.
    pub fn close(&mut self) {
        self.coordinating = None;
        self.direct = None;
        self.checking = None;
        self.review = None;
        self.confirm = false;
        self.shown = None;
        self.held = None;
    }

    /// Keeps what shows, so that the panel shows it again on this page after
    /// someone was on another one.
    pub fn hold(&mut self) {
        self.held = Some(Held {
            page: self.world.page,
            coordinating: self.coordinating,
            direct: self.direct.clone(),
            left: false,
        });
    }

    /// The page beside the panel. Going to another one leaves what was opened
    /// over it.
    pub fn page(&mut self, page: Option<Area>) {
        if self.world.page != page {
            self.coordinating = None;
            self.direct = None;
            self.checking = None;
            self.review = None;
            self.confirm = false;
            self.world.page = page;
            self.return_to(page);
        }
    }

    fn return_to(&mut self, page: Option<Area>) {
        let Some(held) = &mut self.held else {
            return;
        };
        if held.page != page {
            held.left = true;
        } else if held.left
            && let Some(held) = self.held.take()
        {
            self.coordinating = held.coordinating;
            self.direct = held.direct;
        }
    }

    /// Asks the window for what someone pressed on a failed check.
    fn recover(&mut self, step: Step, failure: Failure) {
        let mut known = self.world.recover.iter();
        let known = known.find(|one| one.failure.job == failure.job);
        if let Some(service) = known.map(|one| one.service) {
            self.wants.push(Want::Recover(step, service, failure));
        }
    }

    /// The failed checks among the sources of this agent.
    fn failed_of(&self, one: &Recipient) -> Vec<Recovery> {
        let places = Place::all(one);
        let own = places.iter().filter(|place| place.host.is_empty());
        let own = own.filter_map(|place| {
            self.world.recover.iter().find(|failed| {
                place.service == failed.service && place.version == failed.failure.job.to_string()
            })
        });
        own.cloned().collect()
    }

    /// Goes back one step. False when the panel has nowhere to go back to.
    pub fn back(&mut self) -> bool {
        if self.review.take().is_some() || std::mem::take(&mut self.confirm) {
            return true;
        }
        if self.checking.take().is_some() {
            return true;
        }
        if let Some(direct) = &mut self.direct {
            if direct.manage && direct.ticket.is_some() {
                direct.ticket = None;
            } else if direct.closes {
                self.wants.push(Want::Close);
            } else {
                self.direct = None;
            }
            return true;
        }
        if self.coordinating.take().is_some() {
            return self.world.page.is_some();
        }
        false
    }

    /// The words of the way back from the conversation of an item.
    pub fn way_back(&self) -> Option<String> {
        if let Some(direct) = &self.direct
            && let Some(recipient) = self.recipient(direct)
        {
            return Some(format!("Back to {} agent", recipient.account));
        }
        self.area().map(|area| format!("Back to {}", area.name()))
    }

    /// Where this device talks with the agent of a shared Inbox source. That
    /// conversation is on the computer of the source, so it opens there.
    fn shared_agent(&self, one: &Recipient) -> Option<Want> {
        if !self.world.shared_only || one.area != Area::Inbox {
            return None;
        }
        let service = *one.services().first()?;
        Some(Want::OpenAgent(
            one.reader.host.clone(),
            one.account.clone(),
            service,
        ))
    }

    fn recipient(&self, direct: &Direct) -> Option<Recipient> {
        let ticket = direct.ticket.as_deref()?;
        scope::recipient(&self.world.sources, direct.area, ticket)
    }

    /// The filters that the coordinator of the area keeps to.
    fn filters(&self, area: Area) -> (Option<String>, Option<Service>) {
        if self.coordinating.is_some() || self.world.page != Some(area) {
            return (None, None);
        }
        let (account, source) = self.world.filter.clone();
        let source = source.filter(|source| Area::of(*source) == area);
        (account, source)
    }

    fn context(&self, area: Area) -> Option<Context> {
        let (account, source) = self.filters(area);
        let sources = &self.world.sources;
        scope::context(sources, area, account.as_deref(), source)
            .or_else(|| scope::context(sources, area, None, None))
    }

    /// Takes a question to the coordinator of the area. False when nothing
    /// there can take it.
    pub fn ask(&mut self, words: String) -> bool {
        self.direct = None;
        self.checking = None;
        let Some(context) = self.area().and_then(|area| self.context(area)) else {
            return false;
        };
        self.say(&context, &words);
        true
    }

    /// Asks the coordinator in this context. A question that can only be about
    /// one message or meeting goes to the conversation of that.
    fn say(&mut self, context: &Context, words: &str) {
        self.load();
        if let Some(want) = answers::leads(&self.world, context, words) {
            self.wants.push(want);
            return;
        }
        self.chats.say(&context.key, words);
        self.save();
    }

    /// Shows how the checks of the area stand, for one account or for all.
    fn check_sources(&mut self, area: Area, account: Option<String>) {
        if self.world.shared_only {
            self.checking = Some(area);
        } else {
            self.wants.push(Want::Checks(area, account));
        }
    }

    /// Keeps the conversations in this folder.
    pub fn keep_in(&mut self, home: PathBuf) {
        self.file
            .get_or_insert_with(|| home.join("account-chats.json"));
    }

    fn load(&mut self) {
        if std::mem::replace(&mut self.loaded, true) {
            return;
        }
        let text = self.file.as_ref().map(std::fs::read_to_string);
        let kept = text.and_then(|text| serde_json::from_str(&text.ok()?).ok());
        self.chats = kept.unwrap_or_default();
    }

    /// Only a computer keeps the chats.
    fn save(&self) {
        #[cfg(feature = "window")]
        if let Some(file) = &self.file
            && let Ok(text) = serde_json::to_string(&self.chats)
        {
            let _ = crate::theme::save_desktop_setting(file, &text);
        }
    }

    fn post(&mut self, area: Area, ticket: &str, words: &str) -> bool {
        self.sent += 1;
        let at = chrono::Utc::now().timestamp_millis();
        let id = format!("{at}-{}", self.sent);
        let posted = self
            .chats
            .post(&self.world.sources, area, ticket, &id, words, now());
        if posted {
            self.save();
        }
        posted
    }

    /// Asks the account's agent that is open. False when it can't answer.
    pub fn tell(&mut self, words: &str) -> bool {
        self.load();
        self.find_sought();
        let Some(direct) = &self.direct else {
            return false;
        };
        let (area, ticket) = (direct.area, direct.ticket.clone().unwrap_or_default());
        self.post(area, &ticket, words)
    }

    /// Draws what is open into the panel.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        narrow: bool,
        name: &str,
        mark: GeniMark,
        beside: Option<bool>,
    ) {
        self.load();
        let before = self.chats.chats.len();
        self.chats.sweep(&self.world.sources, now());
        if self.chats.chats.len() != before {
            self.save();
        }
        if self.checking.is_some() {
            self.show_checks(ui, rect, narrow);
        } else if self.direct.is_some() {
            self.show_direct(ui, rect, narrow);
        } else if let Some(area) = self.area() {
            self.show_coordinator(ui, rect, narrow, area, name, mark, beside);
        }
    }

    /// The box of a composer: whether Enter sends what is in it.
    fn enter(ui: &Ui, editor: Id) -> bool {
        ui.memory(|memory| memory.has_focus(editor))
            && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter))
    }

    #[allow(clippy::too_many_arguments)]
    fn show_coordinator(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        narrow: bool,
        area: Area,
        name: &str,
        mark: GeniMark,
        beside: Option<bool>,
    ) {
        let Some(context) = self.context(area) else {
            return;
        };
        let key = context.key.clone();
        let editor = Id::new(("area-draft", &key));
        // The words stay here as well until the frame is done, so a frame
        // that fails loses none.
        let mut draft = self.drafts.get(&key).cloned().unwrap_or_default();
        let sends = Self::enter(ui, editor);
        let asked = self.chats.talk(&key);
        let count = asked.len();
        let (turns, presses) = answers::turns(&self.world, &context, asked);
        let (account, source) = self.filters(area);
        let managing = self.coordinating.is_some();
        let line = AreaLine {
            area,
            label: area_label(area, account.as_deref(), source),
            back: managing,
            item: beside.filter(|_| !managing).map(|event| match event {
                true => "event",
                false => "thread",
            }),
            clears: count > 0,
        };
        let welcome = (count == 0).then(|| answers::welcome(&context));
        let reveal = count > 0 && self.shown.as_ref() != Some(&(key.clone(), count));
        let p = view::colors(ui);
        let page = co::Coordinator {
            name: name.to_owned(),
            mark,
            line,
            welcome,
            turns,
            reveal,
            compose: co::Compose {
                id: editor,
                rows: rows(ui, &draft, rect.width()),
                hint: format!("Ask about your {}…", area.name().to_lowercase()),
                focused: ui.memory(|memory| memory.has_focus(editor)),
                ready: !draft.trim().is_empty(),
                note: String::new(),
                draft: &mut draft,
            },
            live: !self.world.shared_only,
            confirm: self.confirm.then(|| {
                let label = area_label(area, account.as_deref(), source);
                answers::clears(&label, &self.world)
            }),
        };
        let seen = view::show(ui, rect, coordinator(p, page, narrow));
        if !ui.is_sizing_pass() {
            self.shown = Some((key.clone(), count));
        }
        let mut send = sends;
        for action in seen.actions {
            ui.ctx().request_repaint();
            match action {
                CoordinatorAction::Close => self.wants.push(Want::Close),
                CoordinatorAction::Sessions => self.wants.push(Want::Sessions),
                CoordinatorAction::Settings => self.wants.push(Want::Settings),
                CoordinatorAction::Line(AreaPress::Pick) => self.pick(area, false),
                CoordinatorAction::Line(AreaPress::Back) => {
                    self.coordinating = None;
                    if self.world.page.is_none() {
                        self.wants.push(Want::Close);
                    }
                }
                CoordinatorAction::Line(AreaPress::Item) => self.wants.push(Want::Beside),
                CoordinatorAction::Line(AreaPress::Clear) => self.confirm = true,
                CoordinatorAction::Clear(yes) => {
                    if yes {
                        self.chats.talks.remove(&key);
                        self.save();
                    }
                    self.confirm = false;
                }
                CoordinatorAction::Suggest(index) => {
                    let words = answers::suggestions(area).get(index).map(|one| one.1);
                    if let Some(words) = words {
                        self.say(&context, words);
                    }
                }
                CoordinatorAction::Send => send = true,
                CoordinatorAction::CheckSources => {
                    self.check_sources(area, account.clone());
                }
                CoordinatorAction::LiveMeeting => self.wants.push(Want::Live),
                CoordinatorAction::Again(index) => {
                    if let Some(words) = self.chats.talk(&key).get(index).cloned() {
                        self.say(&context, &words);
                    }
                }
                CoordinatorAction::Press(index) => {
                    if let Some(press) = presses.get(index) {
                        self.press(&context, press.clone());
                    }
                }
                CoordinatorAction::Recover(step, failure) => self.recover(step, failure),
            }
        }
        if send && !draft.trim().is_empty() {
            let words = std::mem::take(&mut draft);
            self.say(&context, &words);
            ui.ctx().request_repaint();
        }
        self.keep_draft(key, draft);
    }

    fn keep_draft(&mut self, key: String, draft: String) {
        match draft.is_empty() {
            true => self.drafts.remove(&key),
            false => self.drafts.insert(key, draft),
        };
    }

    fn press(&mut self, context: &Context, press: Press) {
        let area = context.area;
        match press {
            Press::Say(words) => self.say(context, &words),
            Press::Letter(id) => self.wants.push(Want::OpenLetter(id)),
            Press::Event(id) => self.wants.push(Want::OpenEvent(id)),
            Press::Draft(id, words) => self.wants.push(Want::AskLetter(id, words)),
            Press::Prepare(id) => self.wants.push(Want::AskEvent(id, PREPARE.to_owned())),
            Press::Plan(day, at, minutes) => {
                let account = context.account.clone();
                self.wants.push(Want::Plan(day, at, minutes, account));
            }
            Press::CheckStatus => self.check_sources(area, context.account.clone()),
            Press::AllAccounts => self.manage(area),
            Press::Area(other, words) => {
                self.manage(other);
                self.ask(words);
            }
            Press::Messages => self.wants.push(Want::Messages),
            Press::Meetings => self.wants.push(Want::Meetings),
        }
    }

    /// The checks of this source, and never those of another agent or computer
    /// that reads the same.
    fn check(&self, place: &Place) -> Option<&Check> {
        let mut checks = self.world.checks.iter();
        checks.find(|one| {
            one.host == place.host
                && one.account == place.account
                && one.service == Some(place.service)
                && one.job.is_none_or(|job| job.to_string() == place.version)
        })
    }

    /// The schedules of this agent whose earlier messages are here.
    fn past_jobs(&self, one: &Recipient) -> Vec<u64> {
        let places = Place::all(one);
        let checks = places
            .iter()
            .filter(|place| place.host.is_empty() && Area::of(place.service) == Area::Inbox);
        checks.filter_map(|place| self.check(place)?.job).collect()
    }

    /// What the chat of this agent shows from before.
    fn past(&self, one: &Recipient) -> Option<direct::Past> {
        let zone = self.world.past?;
        let jobs = self.past_jobs(one);
        let clock = Clock { now: now(), zone };
        (!jobs.is_empty()).then(|| self.past.show(&jobs, |at| past::when(&clock, at)))
    }

    /// The card of a source, as the controls and the answers show it.
    fn card(&self, place: usize, source: &Place, with_account: bool) -> direct::SourceCard {
        let (account, service) = (&source.account, source.service);
        let checks = self.check(source);
        let mut known = self.world.sources.sources.iter();
        let known = known.find(|one| Place::of(one) == *source);
        let issue = known.and_then(|one| match one.online {
            true => one.issue.clone(),
            false => Some(Issue::Offline),
        });
        let updated = match checks {
            Some(one) => {
                let mut words = String::new();
                if one.failed {
                    words.push_str("Last check failed · ");
                }
                words.push_str("Last update · ");
                words.push_str(&one.updated);
                if let Some(next) = &one.next {
                    words.push_str(" · Next ");
                    words.push_str(next);
                }
                words
            }
            None => "Checks run on the computer that connected it.".to_owned(),
        };
        let label = service.label();
        let reviewed = self.review.as_ref() == Some(source);
        // Two computers that read the same are told apart by their names.
        let mut others = self.world.sources.sources.iter();
        let several = others.any(|one| {
            one.account == *account && one.service == service && Place::of(one) != *source
        });
        let away = known.filter(|_| several && !source.host.is_empty());
        direct::SourceCard {
            service,
            title: match (with_account, away) {
                (true, Some(one)) => format!("{account} · {label} · {}", one.reader.host_name),
                (true, None) => format!("{account} · {label}"),
                (false, _) => label.to_owned(),
            },
            place,
            note: reviewed.then(|| "Change these checks on the computer that runs them.".into()),
            state: match (&issue, checks) {
                (Some(_), _) => "Unavailable".to_owned(),
                (None, Some(one)) => one.state.clone(),
                (None, None) => "On another computer".to_owned(),
            },
            review: match issue {
                Some(_) => "Check status".to_owned(),
                None => "Review checks".to_owned(),
            },
            problem: issue.map(|issue| answers::trouble(&issue)),
            updated,
            review_label: format!("Review {label} checks"),
            connection: checks.is_some_and(|one| one.job.is_some()),
        }
    }

    /// The checks of these sources.
    fn cards(&self, sources: &[Place], with_account: bool) -> Vec<direct::SourceCard> {
        sources
            .iter()
            .enumerate()
            .map(|(place, source)| self.card(place, source, with_account))
            .collect()
    }

    /// A press on the card at some place of these sources. The status of the
    /// checks shows everything about them before someone changes any.
    fn card_press(&mut self, action: &PanelAction, sources: &[Place]) {
        match action {
            PanelAction::Recover(step, failure) => self.recover(*step, *failure),
            PanelAction::Review(place) => {
                let Some(source) = sources.get(*place) else {
                    return;
                };
                if self.world.shared_only {
                    self.review = Some(source.clone());
                    return;
                }
                let job = self.check(source).and_then(|one| one.job);
                let source = source.clone();
                self.wants.push(Want::Check {
                    service: source.service,
                    account: source.account,
                    job,
                    host: source.host,
                });
            }
            PanelAction::CloseReview => self.review = None,
            PanelAction::Connection(place) => {
                let source = sources.get(*place);
                let check = source.and_then(|source| self.check(source));
                if let Some((job, service)) = check.and_then(|one| one.job.zip(one.service)) {
                    self.wants.push(Want::Connection(service, job));
                }
            }
            _ => {}
        }
    }

    fn show_checks(&mut self, ui: &mut Ui, rect: Rect, narrow: bool) {
        let Some(area) = self.checking else {
            return;
        };
        let sources: Vec<Place> = self
            .world
            .sources
            .sources
            .iter()
            .filter(|one| Area::of(one.service) == area)
            .map(Place::of)
            .collect();
        let cards = self.cards(&sources, true);
        let p = view::colors(ui);
        let page = direct::Panel {
            title: format!("{} sources", area.name()),
            back: Some("Back".to_owned()),
            body: direct::Body::Sources(direct::Controls {
                account: String::new(),
                facts: String::new(),
                sources: cards,
            }),
        };
        let seen = view::show(ui, rect, panel(p, page, narrow));
        for action in seen.actions {
            ui.ctx().request_repaint();
            match action {
                PanelAction::Back => {
                    self.back();
                }
                PanelAction::Close => self.wants.push(Want::Close),
                other => self.card_press(&other, &sources),
            }
        }
    }

    fn show_direct(&mut self, ui: &mut Ui, rect: Rect, narrow: bool) {
        self.find_sought();
        let Some(direct) = &self.direct else {
            return;
        };
        let (area, manage, closes, tab) = (direct.area, direct.manage, direct.closes, direct.tab);
        let chosen = direct.ticket.is_some();
        let recipient = self.recipient(direct);
        let title = match &recipient {
            Some(one) => one.title(),
            None if manage => format!("Manage {}", area.name()),
            None => format!("{} agents", area.name()),
        };
        let listed_first = direct.listed;
        let back = (!closes || chosen).then(|| {
            if manage && chosen {
                format!("Back to Manage {}", area.name())
            } else if listed_first {
                "Back to Geni sessions".to_owned()
            } else if self.world.page == Some(area) || self.coordinating == Some(area) {
                format!("Back to {} Geni", area.name())
            } else {
                "Back to Ask Geni".to_owned()
            }
        });
        let p = view::colors(ui);
        let listed = scope::recipients(&self.world.sources, area);
        let mut sources: Vec<Place> = Vec::new();
        let mut presses = Vec::new();
        let ticket = direct.ticket.clone().unwrap_or_default();
        let editor = Id::new(("account-draft", &ticket));
        let mut draft = self.drafts.get(&ticket).cloned().unwrap_or_default();
        let sends = Self::enter(ui, editor);
        let mut suggested = Vec::new();
        let body = match (&recipient, chosen) {
            (None, false) => direct::Body::Agents(answers::agents(
                area,
                manage,
                &listed,
                !self.world.shared_only,
            )),
            (None, true) => direct::Body::Changed,
            (Some(one), _) => {
                sources = Place::all(one);
                let content = match tab {
                    Tab::Controls => direct::Content::Controls(direct::Controls {
                        account: one.account.clone(),
                        facts: format!("{} · {}", one.reader.place(), one.standing().words()),
                        sources: self.cards(&sources, false),
                    }),
                    Tab::Chat if !one.ready() => talk::away(one, self.failed_of(one)),
                    Tab::Chat => {
                        self.past.turn_to(&one.ticket);
                        let turns = self.chats.turns(one, now());
                        let count = turns.len();
                        let (chat_turns, warning, cards) = answers::direct(
                            &self.world,
                            one,
                            turns,
                            &mut presses,
                            // The connection is changed from the controls.
                            |place, source| direct::SourceCard {
                                connection: false,
                                ..self.card(place, source, false)
                            },
                        );
                        if !cards.is_empty() {
                            sources = cards;
                        }
                        suggested = answers::account_suggestions(area)
                            .iter()
                            .map(|one| one.1)
                            .collect();
                        let welcome = (count == 0).then(|| answers::account_welcome(one));
                        let key = one.chat_key().to_owned();
                        let reveal =
                            count > 0 && self.shown.as_ref() != Some(&(key.clone(), count));
                        if !ui.is_sizing_pass() {
                            self.shown = Some((key, count));
                        }
                        direct::Content::Chat(direct::Chat {
                            warning,
                            recover: self.failed_of(one),
                            past: self.past(one),
                            welcome,
                            turns: chat_turns,
                            reveal,
                            compose: direct::Compose {
                                id: editor,
                                rows: rows(ui, &draft, rect.width()),
                                hint: format!("Ask the {}…", one.title()),
                                focused: ui.memory(|memory| memory.has_focus(editor)),
                                scope: match one.temporary {
                                    true => "Temporary · 20 minutes".to_owned(),
                                    false => one.sources_words(),
                                },
                                send: match draft.trim().is_empty() {
                                    true => Send::Empty,
                                    false => Send::Ready,
                                },
                                note: String::new(),
                                draft: &mut draft,
                            },
                        })
                    }
                };
                direct::Body::Chat {
                    identity: talk::identity(one),
                    tab,
                    content,
                }
            }
        };
        let page = direct::Panel { title, back, body };
        let seen = view::show(ui, rect, panel(p, page, narrow));
        if std::mem::take(&mut self.focus) && !narrow {
            ui.memory_mut(|memory| memory.request_focus(editor));
        }
        let mut send = sends;
        let mut again = None;
        for action in seen.actions {
            ui.ctx().request_repaint();
            match action {
                PanelAction::Back => {
                    self.back();
                }
                PanelAction::Close => self.wants.push(Want::Close),
                PanelAction::Open(place) | PanelAction::Controls(place) => {
                    let controls = matches!(action, PanelAction::Controls(_));
                    let shared = listed.get(place).filter(|_| !controls);
                    if let Some(want) = shared.and_then(|one| self.shared_agent(one)) {
                        self.wants.push(want);
                    } else if let (Some(one), Some(direct)) = (listed.get(place), &mut self.direct)
                    {
                        direct.ticket = Some(one.ticket.clone());
                        direct.tab = match controls {
                            true => Tab::Controls,
                            false => Tab::Chat,
                        };
                        self.focus = !controls;
                    }
                }
                PanelAction::Coordinator => {
                    self.manage(area);
                }
                PanelAction::ConnectedTools => self.wants.push(Want::ConnectedTools),
                PanelAction::CheckSources => self.check_sources(area, None),
                PanelAction::Switch => self.pick(area, false),
                PanelAction::Tab(Tab::Chat)
                    if recipient
                        .as_ref()
                        .is_some_and(|one| self.shared_agent(one).is_some()) =>
                {
                    let want = recipient.as_ref().and_then(|one| self.shared_agent(one));
                    self.wants.extend(want);
                }
                PanelAction::Tab(tab) => {
                    self.review = None;
                    if let Some(direct) = &mut self.direct {
                        direct.tab = tab;
                    }
                }
                PanelAction::Suggest(index) => {
                    if let Some(words) = suggested.get(index) {
                        self.tell(words);
                    }
                }
                PanelAction::Send => send = true,
                PanelAction::Again(index) => again = Some(index),
                PanelAction::Earlier => {
                    let jobs = recipient.as_ref().map(|one| self.past_jobs(one));
                    let parts = self.past.next(&jobs.unwrap_or_default());
                    if !self.past.reading && !parts.is_empty() {
                        self.past.reading = true;
                        self.wants.push(Want::Earlier(ticket.clone(), parts));
                    }
                }
                PanelAction::Item(index) => {
                    if let Some(press) = presses.get(index) {
                        match press.clone() {
                            Press::Letter(id) => self
                                .wants
                                .push(Want::AskLetter(id, "Summarize this thread".to_owned())),
                            Press::Draft(id, words) => {
                                self.wants.push(Want::AskLetter(id, words));
                            }
                            Press::Event(id) => self.wants.push(Want::OpenEvent(id)),
                            Press::Prepare(id) => {
                                self.wants.push(Want::AskEvent(id, PREPARE.to_owned()));
                            }
                            _ => {}
                        }
                    }
                }
                other => self.card_press(&other, &sources),
            }
        }
        if let Some(index) = again {
            let words = recipient
                .as_ref()
                .and_then(|one| self.chats.turns(one, now()).get(index))
                .map(|turn| turn.text.clone());
            if let Some(words) = words {
                self.tell(&words);
            }
        }
        if send && !draft.trim().is_empty() && self.tell(&draft) {
            draft.clear();
        }
        self.keep_draft(ticket, draft);
    }
}

#[cfg(test)]
mod tests;
