//! The first steps: which agent reaches an account, and a briefing before
//! the day starts. Only what someone chose in a form is set up, and only
//! after they said so there.
use super::{Client, Destination, Geni, Surroundings};
use crate::launcher::refresh::Course;
use crate::services::{Reader, Standing};
use assistant::Known;
use chrono::NaiveTime;
use eframe::egui::Id;
use std::path::PathBuf;
use togle_native_terminal::{pages::setup::SetupAction, ui::assistant};
use togle_session::{
    Action, AgentProfile, LocalSetup, Provider, Repeat, Reply, Schedule, ScheduledJob,
    ScheduledJobs, Service, service_agents,
};

/// What someone gets when they don't choose another time.
const MORNING: &str = "8:30 AM";
const INSTRUCTIONS: &str = "Prepare my morning brief as one private summary. Use the connected tools of this profile. Read the email that came in since the last working day and today's calendar events. Start with the messages that need a reply from me, then list today's agenda in order. Do not send a message, and do not change or answer an event.";

/// The tools in the order that every plan names them.
pub(crate) const TOOLS: [Service; 5] = [
    Service::Email,
    Service::Slack,
    Service::Jira,
    Service::Github,
    Service::Calendar,
];

/// The profiles on this computer that have the same name, such as "Work".
pub(crate) struct Account<'a> {
    pub name: &'a str,
    pub profiles: Vec<&'a AgentProfile>,
}

pub(crate) fn accounts(setup: &LocalSetup) -> Vec<Account<'_>> {
    let mut accounts: Vec<Account<'_>> = Vec::new();
    for profile in setup.background_profiles() {
        match accounts.iter_mut().find(|one| one.name == profile.name) {
            Some(account) => account.profiles.push(profile),
            None => accounts.push(Account {
                name: &profile.name,
                profiles: vec![profile],
            }),
        }
    }
    accounts
}

/// The agent on this computer that reads this for the account.
pub(super) fn reader<'a>(
    readers: &'a [Reader],
    account: &str,
    service: Service,
) -> Option<&'a Reader> {
    readers
        .iter()
        .find(|one| one.device.is_none() && one.service == service && one.account == account)
}

/// A form and what someone changed in it.
#[derive(Default)]
pub(super) struct Form {
    /// The turn that shows it. The plan before the first question has none.
    turn: Option<Id>,
    pub account: Option<String>,
    /// The profile that someone chose.
    agent: Option<String>,
    /// The tools that someone turned on or off.
    tools: Vec<(Service, bool)>,
    /// Someone wants to go on another time.
    pub later: bool,
    /// The first setup is on its second screen.
    pub connecting: bool,
    /// The line with the chosen agent or the connected sources is open.
    pub settings: bool,
    /// The list of the tools that a check may use is open.
    pub listed: bool,
    pub brief: bool,
    pub time: String,
    pub problem: Option<String>,
    /// The time of a briefing that is on the schedule now.
    pub done: Option<String>,
}

#[derive(Default)]
pub(super) struct Start {
    pub form: Form,
    /// The plan stands in the panel instead of the conversation.
    pub launch: bool,
    /// Nobody saw the plan on this computer yet.
    fresh: bool,
    file: Option<PathBuf>,
    /// The turn that tells which account has its tools now.
    connected: Option<(Id, String)>,
    /// The account whose briefing goes on once its tools are connected.
    resume: Option<String>,
    /// What the host sets up now.
    sent: Option<Sent>,
}

/// What someone chose in a form, on its way to the host.
struct Sent {
    course: Course<Result<Option<String>, String>>,
    after: After,
    account: String,
    /// The turn that shows the form.
    turn: Option<Id>,
}

/// What the panel does once it is set up.
#[derive(Clone, Copy)]
enum After {
    /// Says what needs attention.
    Attention,
    /// Goes on with the briefing.
    Resume,
    /// Shows the day. The first steps are over.
    Day,
    /// Tells the time in the form.
    Briefing,
}

/// What one press asks of the host, in this order.
struct Order {
    /// The tools that the agent has to check once.
    tools: Vec<Service>,
    profile: String,
    folder: PathBuf,
    brief: Option<Brief>,
}

/// A briefing for the schedule.
struct Brief {
    /// The one that gets another time.
    old: Option<(u64, u64)>,
    schedule: Schedule,
    /// The time as people write it.
    at: String,
}

impl Order {
    /// Returns the time of the briefing, or why something is missing.
    fn run(self, client: &mut Client) -> Result<Option<String>, String> {
        for service in self.tools {
            let reply = client.call(Action::ConnectService {
                service,
                profile: self.profile.clone(),
                folder: self.folder.clone(),
                recurring: false,
            });
            let name = service.label();
            match reply {
                Ok(Reply::ServiceConnected { .. }) => {}
                Ok(Reply::Error(problem)) => return Err(problem),
                Ok(_) => return Err(format!("The check of {name} did not start. Try again.")),
                Err(_) => {
                    return Err(format!(
                        "Togle did not confirm the check of {name}. Look in Scheduled before you try again."
                    ));
                }
            }
        }
        self.brief.map(|brief| brief.save(client)).transpose()
    }
}

impl Brief {
    fn save(self, client: &mut Client) -> Result<String, String> {
        const FAILED: &str =
            "Togle did not confirm the briefing. Look in Scheduled before you try again.";
        let saved = client.call(Action::SaveScheduledJob {
            id: self.old.map(|(id, _)| id),
            version: self.old.map(|(_, version)| version),
            schedule: self.schedule,
        });
        let job = match saved {
            Ok(Reply::ScheduledJob(job)) => job,
            Ok(Reply::Error(problem)) => return Err(problem),
            _ => return Err(FAILED.to_owned()),
        };
        if !job.enabled {
            let (id, version) = (job.id, job.version);
            let on = Action::SetScheduleEnabled {
                id,
                version,
                enabled: true,
            };
            match client.call(on) {
                Ok(Reply::ScheduledJob(_) | Reply::Ok) => {}
                Ok(Reply::Error(problem)) => return Err(problem),
                _ => return Err(FAILED.to_owned()),
            }
        }
        Ok(self.at)
    }
}

impl Start {
    /// The host still sets up what someone chose.
    pub fn waits(&self) -> bool {
        self.sent.is_some()
    }

    /// Whether this computer still has to offer the first steps.
    pub fn load(&mut self) {
        if let Ok(home) = togle_native_host::dev_home() {
            let file = home.join("desktop-geni-started");
            self.fresh = !file.exists();
            self.file = Some(file);
        }
    }

    /// As on a computer that never offered them. Tours share one home, so
    /// they can't go by its file.
    #[cfg(test)]
    pub fn renew(&mut self) {
        *self = Self {
            fresh: true,
            ..Self::default()
        };
    }

    pub fn undecided(&self) -> bool {
        self.fresh && !self.launch
    }

    /// The first steps are over, also after the next start.
    fn settle(&mut self) {
        self.fresh = false;
        self.launch = false;
        self.form = Form::default();
        if let Some(file) = &self.file {
            let _ = std::fs::write(file, "1");
        }
    }

    /// Another turn has a form of its own. One that goes on with a briefing
    /// keeps its account.
    pub fn follow(&mut self, turn: Option<(Id, Option<Known>)>) {
        let (turn, known) = turn.unzip();
        if self.form.turn != turn {
            let goes_on = matches!(known.flatten(), Some(Known::Connect(_) | Known::Briefing));
            self.resume = self.resume.take().filter(|_| goes_on);
            self.form = Form {
                turn,
                account: self.resume.clone(),
                ..Form::default()
            };
        }
        if self.form.time.is_empty() && self.form.done.is_none() {
            self.form.time = MORNING.to_owned();
        }
    }

    /// A briefing waits for the tools of an account.
    pub fn briefing_waits(&self) -> bool {
        self.resume.is_some()
    }

    /// The next form is about this account, and its briefing comes after it.
    pub fn resume(&mut self, account: Option<String>) {
        self.resume = account;
    }

    /// The account whose tools were set up just before this turn.
    pub fn connected(&self, turn: Id) -> Option<&str> {
        let (key, account) = self.connected.as_ref()?;
        (*key == turn).then_some(account.as_str())
    }
}

/// What a plan does with one tool.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Use {
    /// Nobody reads it yet. Someone wants it, or leaves it out.
    New(bool),
    /// The chosen agent has it already.
    Set(Standing),
    /// Another agent keeps it.
    Kept(String),
}

/// One agent for the tools of an account.
pub(super) struct Plan<'a> {
    pub account: Account<'a>,
    pub agent: &'a AgentProfile,
    pub tools: Vec<(Service, Use)>,
}

impl Plan<'_> {
    /// What still has to be connected.
    pub(super) fn chosen(&self) -> Vec<Service> {
        let new = self.tools.iter().filter(|(_, how)| *how == Use::New(true));
        new.map(|(service, _)| *service).collect()
    }

    fn has(&self, service: Service) -> bool {
        let how = self.tools.iter().find(|(one, _)| *one == service);
        how.is_some_and(|(_, how)| *how != Use::New(false))
    }

    /// It reads the mail and the calendar, so it can bring both together.
    pub fn can_brief(&self) -> bool {
        self.has(Service::Email) && self.has(Service::Calendar)
    }

    pub fn ready(&self) -> bool {
        !self.chosen().is_empty()
    }
}

impl Form {
    pub fn plan<'a>(
        &self,
        setup: &'a LocalSetup,
        readers: &[Reader],
        only: &[Service],
    ) -> Option<Plan<'a>> {
        let mut accounts = accounts(setup);
        let place = match &self.account {
            Some(name) => accounts.iter().position(|one| one.name == name)?,
            None => 0,
        };
        if place >= accounts.len() {
            return None;
        }
        let account = accounts.swap_remove(place);
        // The agent that reads most of it already. Codex comes first among
        // equals, because only its checks can repeat on their own.
        let rank = |profile: &&&AgentProfile| {
            let key = profile.schedule_key();
            let own = readers.iter().filter(|one| one.account == account.name);
            let reads = own.filter(|one| one.profile.as_ref() == Some(&key));
            (reads.count(), profile.provider == Provider::Codex)
        };
        let named = |key: &String| {
            let mut own = account.profiles.iter();
            own.find(|profile| profile.schedule_key() == *key)
        };
        let agent = self.agent.as_ref().and_then(named);
        // The last of the best ones wins, so they are turned around.
        let usual = || account.profiles.iter().rev().max_by_key(rank);
        let agent = *agent.or_else(usual)?;
        let key = agent.schedule_key();
        let tools = TOOLS.iter().filter(|service| only.contains(service));
        let tools = tools.map(|service| {
            let how = match reader(readers, account.name, *service) {
                Some(one) if one.profile.as_ref() == Some(&key) => Use::Set(one.standing.clone()),
                Some(one) => Use::Kept(match one.agent {
                    Some(agent) => agent.label().to_owned(),
                    None => one.host.clone(),
                }),
                None => {
                    let hand = self.tools.iter().find(|(one, _)| one == service);
                    let usual = only.len() < TOOLS.len()
                        || matches!(service, Service::Email | Service::Calendar);
                    Use::New(hand.map_or(usual, |(_, on)| *on))
                }
            };
            (*service, how)
        });
        Some(Plan {
            tools: tools.collect(),
            account,
            agent,
        })
    }

    /// Takes the agent of one of the profiles.
    pub fn use_agent(&mut self, key: String) {
        self.agent = Some(key);
        self.problem = None;
    }

    pub fn use_account(&mut self, name: String) {
        self.account = Some(name);
        self.agent = None;
        self.tools.clear();
        self.problem = None;
        self.done = None;
        // Another account has a briefing of its own.
        self.brief = false;
        self.time = MORNING.to_owned();
    }

    fn toggle(&mut self, service: Service, on: bool) {
        // A briefing needs both of these.
        self.brief &= on || !matches!(service, Service::Email | Service::Calendar);
        self.tools.retain(|(one, _)| *one != service);
        self.tools.push((service, on));
        self.problem = None;
    }
}

/// What a briefing for this account still needs, or none when it can start.
pub(super) fn missing(readers: &[Reader], account: &str) -> Option<String> {
    let ready = |service| {
        let one = reader(readers, account, service);
        one.is_some_and(|one| !matches!(one.standing, Standing::Trouble(_)))
    };
    (!ready(Service::Email) || !ready(Service::Calendar))
        .then(|| format!("Connect {account} email and calendar to schedule a brief."))
}

pub(crate) fn brief<'a>(jobs: &'a ScheduledJobs, account: &str) -> Option<&'a ScheduledJob> {
    let title = service_agents::brief_title(account);
    let mut own = jobs
        .jobs
        .iter()
        .filter(|job| job.schedule.service.is_none());
    own.find(|job| job.schedule.title == title)
}

/// "8:30 AM", "8 am" and "08:30".
pub(super) fn time(words: &str) -> Option<NaiveTime> {
    let words = words.trim().to_uppercase();
    let half = |words: &str, name: &str| {
        let hour = words.strip_suffix(name)?.trim();
        let hour = if hour.contains(':') {
            hour.to_owned()
        } else {
            format!("{hour}:00")
        };
        NaiveTime::parse_from_str(&format!("{hour} {name}"), "%I:%M %p").ok()
    };
    half(&words, "AM")
        .or_else(|| half(&words, "PM"))
        .or_else(|| NaiveTime::parse_from_str(&words, "%H:%M").ok())
}

/// "Berlin" in "Europe/Berlin".
pub(super) fn city(zone: &str) -> String {
    let name = zone.rsplit('/').next().unwrap_or(zone);
    name.replace('_', " ")
}

impl Geni {
    /// Offers the first steps once on a computer that has agents, but no
    /// account for them yet.
    pub(crate) fn offer_start(
        &mut self,
        setup: &LocalSetup,
        readers: Option<&[Reader]>,
        calendars: bool,
    ) {
        let Some(readers) = readers.filter(|_| self.start.undecided()) else {
            return;
        };
        if !readers.is_empty() || calendars {
            self.start.settle();
        } else if !accounts(setup).is_empty() {
            self.start.launch = true;
            // The terminal keeps the keyboard.
            self.restore(true);
        }
    }

    /// Whether the window has to find out if the first steps are due.
    pub(crate) fn start_undecided(&self) -> bool {
        self.start.undecided()
    }

    #[cfg(test)]
    pub(crate) fn renew_start(&mut self) {
        self.start.renew();
    }

    /// Ends the plan before the first question.
    pub(super) fn end_launch(&mut self) {
        if self.start.launch {
            self.start.settle();
        }
    }

    pub(super) fn set_up(
        &mut self,
        client: &mut Client,
        around: &Surroundings<'_>,
        action: SetupAction,
        only: &[Service],
    ) -> Option<Destination> {
        let readers = around.around.readers.as_deref().unwrap_or_default();
        let form = &mut self.start.form;
        match action {
            SetupAction::Account(index) => {
                if let Some(account) = accounts(around.setup).get(index) {
                    form.use_account(account.name.to_owned());
                }
            }
            SetupAction::Switch => {
                form.account = None;
                form.problem = None;
            }
            SetupAction::Tool(index) => {
                let plan = form.plan(around.setup, readers, only);
                let tool = plan.and_then(|plan| plan.tools.get(index).cloned());
                if let Some((service, Use::New(on))) = tool {
                    form.toggle(service, !on);
                }
            }
            SetupAction::Briefing => form.brief = !form.brief,
            SetupAction::Later => form.later = true,
            SetupAction::Skip => {
                self.start.settle();
                self.close();
            }
            SetupAction::Find => {
                let words = assistant::CONNECT_BOTH.to_owned();
                self.answer_here(words, Known::Connect(assistant::Tools::Both));
            }
            SetupAction::Apply => return self.apply(client, around, only),
            SetupAction::Connect => form.connecting = true,
            SetupAction::Back => form.connecting = false,
            SetupAction::Settings => form.settings = !form.settings,
            SetupAction::Limits => form.listed = !form.listed,
            // The panel sends these.
            SetupAction::Goal | SetupAction::Submit | SetupAction::Fix(_) => {}
        }
        None
    }

    /// Connects the chosen tools, and goes on once the host did that.
    fn apply(
        &mut self,
        client: &mut Client,
        around: &Surroundings<'_>,
        only: &[Service],
    ) -> Option<Destination> {
        if self.start.waits() {
            return None;
        }
        let launch = self.start.launch;
        let readers = around.around.readers.as_deref().unwrap_or_default();
        let form = &mut self.start.form;
        let plan = form.plan(around.setup, readers, only)?;
        let account = plan.account.name.to_owned();
        let mut order = Order {
            tools: plan.chosen(),
            profile: plan.agent.schedule_key(),
            folder: around.folder.trim().into(),
            brief: None,
        };
        let brief = launch && form.brief && plan.can_brief();
        form.problem = None;
        if brief {
            match self.start.form.schedule(around, &account) {
                Ok(brief) => order.brief = Some(brief),
                Err(problem) => {
                    self.start.form.problem = Some(problem);
                    return None;
                }
            }
        }
        let after = match self.start.resume {
            _ if launch => After::Day,
            Some(_) => After::Resume,
            None => After::Attention,
        };
        self.start_order(client, order, after, account)
    }

    /// Puts the briefing on the schedule, or gives it another time.
    pub(super) fn schedule_brief(&mut self, client: &mut Client, around: &Surroundings<'_>) {
        if self.start.waits() {
            return;
        }
        let form = &mut self.start.form;
        let Some(account) = form.account.clone() else {
            return;
        };
        form.problem = None;
        match form.schedule(around, &account) {
            Ok(brief) => {
                let order = Order {
                    tools: Vec::new(),
                    profile: String::new(),
                    folder: PathBuf::new(),
                    brief: Some(brief),
                };
                self.start_order(client, order, After::Briefing, account);
            }
            Err(problem) => form.problem = Some(problem),
        }
    }

    fn start_order(
        &mut self,
        client: &mut Client,
        order: Order,
        after: After,
        account: String,
    ) -> Option<Destination> {
        self.start.sent = Some(Sent {
            course: Course::start(client, |host| order.run(host)),
            after,
            account,
            turn: self.start.form.turn,
        });
        self.start_answer(client)
    }

    /// Goes on after the host set up what someone chose.
    pub(super) fn start_answer(&mut self, client: &Client) -> Option<Destination> {
        let end = self.start.sent.as_ref()?.course.take(client)?;
        let Sent {
            after,
            account,
            turn,
            ..
        } = self.start.sent.take()?;
        // Someone can have another form in front of them by now.
        let launch = matches!(after, After::Day);
        let same = self.start.form.turn == turn && self.start.launch == launch;
        let end = end.unwrap_or_else(|_| {
            Err("Togle did not answer, so nothing was set up. Try again.".to_owned())
        });
        let time = match end {
            Ok(time) => time,
            Err(problem) => {
                match same {
                    true => self.start.form.problem = Some(problem),
                    false => self.prompt_error = Some(problem),
                }
                return None;
            }
        };
        match after {
            After::Attention => {
                let words = "What needs my attention?";
                self.in_talk(None, |geni| {
                    geni.answer_here(words.to_owned(), Known::Attention);
                    let turn = geni.messages.past().next_back().map(|turn| turn.key);
                    geni.start.connected = turn.map(|turn| (turn, account));
                });
            }
            After::Resume => {
                let words = "Set up my morning briefing";
                self.in_talk(None, |geni| {
                    geni.answer_here(words.to_owned(), Known::Briefing);
                });
            }
            After::Day if same => {
                let shows = self.open;
                self.start.settle();
                self.close();
                return shows.then_some(Destination::Today);
            }
            After::Briefing if same => self.start.form.done = time,
            After::Day | After::Briefing => {}
        }
        None
    }
}

impl Form {
    /// The briefing for this account at the chosen time.
    fn schedule(&self, around: &Surroundings<'_>, account: &str) -> Result<Brief, String> {
        const FAILED: &str = "The briefing was not scheduled. Try again.";
        let at = time(&self.time).ok_or("Enter a time such as 8:30 AM.")?;
        let jobs = around
            .jobs
            .ok_or("Togle still reads your schedules. Try again.")?;
        let readers = around.around.readers.as_deref().unwrap_or_default();
        let plan = self.plan(around.setup, readers, &TOOLS);
        let key = reader(readers, account, Service::Email).and_then(|one| one.profile.clone());
        let key = key.or_else(|| plan.map(|plan| plan.agent.schedule_key()));
        let schedule = Schedule {
            title: service_agents::brief_title(account),
            instructions: INSTRUCTIONS.to_owned(),
            profile: key.ok_or(FAILED)?,
            folder: around.folder.trim().into(),
            first_day: jobs.today.clone(),
            time: at.format("%H:%M").to_string(),
            timezone: jobs.timezone.clone(),
            repeat: Repeat::Weekdays,
            service: None,
            meeting: None,
        };
        Ok(Brief {
            old: brief(jobs, account).map(|job| (job.id, job.version)),
            schedule,
            at: at.format("%-I:%M %p").to_string(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use togle_session::InstalledAgent;

    fn setup() -> LocalSetup {
        let agent = |provider: Provider| -> InstalledAgent {
            let agent = serde_json::json!({ "provider": provider, "executable": "agent" });
            serde_json::from_value(agent).unwrap()
        };
        let profile = |provider, id: &str, name: &str| AgentProfile {
            provider,
            id: id.into(),
            name: name.into(),
        };
        LocalSetup {
            can_delete_profiles: false,
            agents: vec![agent(Provider::Codex), agent(Provider::Claude)],
            profiles: vec![
                profile(Provider::Claude, "claude-work", "Work"),
                profile(Provider::Codex, "codex-work", "Work"),
                profile(Provider::Claude, "claude-home", "Personal"),
            ],
            hidden: Default::default(),
            defaults: None,
        }
    }

    fn reads(service: Service, profile: &str, standing: Standing) -> Reader {
        Reader {
            account: "Work".into(),
            service,
            agent: Some(Provider::Codex),
            profile: Some(profile.into()),
            device: None,
            host: "Studio PC".into(),
            job: Some(1),
            standing,
            held: true,
        }
    }

    #[test]
    fn one_agent_takes_the_mail_and_the_calendar_at_first() {
        let setup = setup();
        let mut form = Form::default();
        let plan = form.plan(&setup, &[], &TOOLS).unwrap();
        assert_eq!(plan.account.name, "Work");
        assert_eq!(plan.agent.id, "codex-work");
        assert_eq!(plan.chosen(), [Service::Email, Service::Calendar]);
        assert!(plan.can_brief());

        form.toggle(Service::Calendar, false);
        form.toggle(Service::Slack, true);
        let plan = form.plan(&setup, &[], &TOOLS).unwrap();
        assert_eq!(plan.chosen(), [Service::Email, Service::Slack]);
        assert!(!plan.can_brief());

        form.use_account("Personal".into());
        let plan = form.plan(&setup, &[], &TOOLS).unwrap();
        assert_eq!(plan.agent.id, "claude-home");
        assert_eq!(plan.chosen(), [Service::Email, Service::Calendar]);
        assert!(
            Form::default()
                .plan(&LocalSetup::default(), &[], &TOOLS)
                .is_none()
        );
    }

    #[test]
    fn a_plan_leaves_what_another_agent_reads() {
        let setup = setup();
        let mail = reads(Service::Email, "codex-work", Standing::Ready);
        let slack = reads(Service::Slack, "claude:claude-work", Standing::Ready);
        let readers = [mail, slack];
        let plan = Form::default().plan(&setup, &readers, &TOOLS).unwrap();
        assert_eq!(plan.tools[0].1, Use::Set(Standing::Ready));
        assert_eq!(plan.tools[1].1, Use::Kept("Codex".into()));
        assert_eq!(plan.chosen(), [Service::Calendar]);
        assert!(plan.can_brief());
        assert!(missing(&readers, "Work").is_some(), "no calendar yet");
        let trouble = Standing::Trouble("The last check failed.".into());
        let calendar = |standing| reads(Service::Calendar, "codex-work", standing);
        let mail = || reads(Service::Email, "codex-work", Standing::Checking);
        assert!(missing(&[mail(), calendar(trouble)], "Work").is_some());
        assert_eq!(missing(&[mail(), calendar(Standing::Paused)], "Work"), None);
    }

    #[test]
    fn a_time_reads_the_way_people_write_it() {
        let at = |hour, minute| NaiveTime::from_hms_opt(hour, minute, 0);
        for (words, time_) in [
            ("8:30 AM", at(8, 30)),
            ("8 am", at(8, 0)),
            ("8pm", at(20, 0)),
            ("12:15 am", at(0, 15)),
            (" 08:30 ", at(8, 30)),
            ("17:05", at(17, 5)),
            ("25:00", None),
            ("noon", None),
            ("", None),
        ] {
            assert_eq!(time(words), time_, "{words}");
        }
        assert_eq!(city("Europe/Berlin"), "Berlin");
        assert_eq!(city("America/New_York"), "New York");
    }

    #[test]
    fn a_briefing_needs_email_and_calendar_of_one_account() {
        let mut start = Start::default();
        start.form.brief = true;
        start.form.toggle(Service::Slack, false);
        assert!(start.form.brief);
        start.form.toggle(Service::Calendar, false);
        assert!(!start.form.brief);
        start.form.brief = true;
        start.form.time = "7:00 AM".into();
        start.form.use_account("Personal".into());
        assert!(!start.form.brief);
        assert_eq!(start.form.time, MORNING);
    }

    #[test]
    fn tools_are_connected_beside_the_window_until_the_host_refuses_one() {
        use crate::made_up_host::Held;
        let host = Held::start(|_| Some(Reply::Error("Codex has no email tool.".into())));
        let (mut client, _window) = host.client();
        let mut geni = Geni::default();
        let order = Order {
            tools: vec![Service::Email, Service::Calendar],
            profile: "codex-work".into(),
            folder: PathBuf::new(),
            brief: None,
        };
        geni.start_order(&mut client, order, After::Attention, "Work".into());
        for _ in 0..20 {
            assert!(geni.start_answer(&client).is_none());
            assert!(geni.start.waits() && geni.start.form.problem.is_none());
        }
        host.hold(false);
        Held::until(|| {
            geni.start_answer(&client);
            (!geni.start.waits()).then_some(())
        });
        let problem = geni.start.form.problem.as_deref();
        assert_eq!(problem, Some("Codex has no email tool."));
        assert_eq!(host.asked(), ["ConnectService"]);
    }

    #[test]
    fn another_turn_starts_with_a_new_form() {
        let mut start = Start::default();
        start.follow(None);
        assert_eq!(start.form.time, MORNING);
        start.form.use_account("Work".into());
        start.follow(None);
        assert_eq!(start.form.account.as_deref(), Some("Work"));
        let turn = |name: &str, known| Some((Id::new(name), Some(known)));
        start.follow(turn("next", Known::Attention));
        assert_eq!(start.form.account, None);

        start.resume(Some("Work".into()));
        start.follow(turn("connect", Known::Connect(assistant::Tools::Both)));
        assert_eq!(start.form.account.as_deref(), Some("Work"));
        start.follow(turn("brief", Known::Briefing));
        assert_eq!(start.form.account.as_deref(), Some("Work"));
        start.follow(turn("other", Known::Work));
        assert_eq!(start.form.account, None);
        start.follow(turn("again", Known::Briefing));
        assert_eq!(start.form.account, None);
    }

    #[test]
    fn the_first_steps_come_once_and_only_without_an_account() {
        let home = tempfile::tempdir().unwrap();
        let file = home.path().join("desktop-geni-started");
        let new = || {
            let mut geni = Geni::default();
            geni.start.fresh = !file.exists();
            geni.start.file = Some(file.clone());
            geni
        };
        let mut geni = new();
        geni.offer_start(&setup(), None, false);
        assert!(!geni.open, "nobody knows the accounts yet");
        geni.offer_start(&LocalSetup::default(), Some(&[]), false);
        assert!(!geni.open, "nobody knows the profiles yet");
        geni.offer_start(&setup(), Some(&[]), false);
        assert!(geni.open && geni.start.launch && !geni.take_focus);
        geni.end_launch();
        assert!(!geni.start.launch && file.exists());

        let mut geni = new();
        geni.offer_start(&setup(), Some(&[]), false);
        assert!(!geni.open && !geni.start.launch);

        std::fs::remove_file(&file).unwrap();
        let mut geni = new();
        let mail = reads(Service::Email, "codex-work", Standing::Ready);
        geni.offer_start(&setup(), Some(&[mail]), false);
        assert!(!geni.open && file.exists());
    }
}
