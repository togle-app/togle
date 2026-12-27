//! Settings → Connected tools: which agent reads each tool of an account, on
//! this computer and on the paired ones. A tool gets its agent as the check
//! that the Inbox shows, so every change goes through the services there.
use super::{Launcher, Page as Tab, show};
use crate::services::{AgentDialog, Assign, Reader, Standing};
use eframe::egui::{Context, Id};
use togle_native_terminal::{
    lend,
    pages::{
        accounts::{Area, symbol},
        limits::Limits,
        settings::{
            self as kit, Block, Button, Line, More, Page, Part, Section,
            account_agent::{AccountAction, AccountAgent, account_agent},
        },
        setup::{AgentPlan, PlanTool, SetupAction},
    },
    theme::palette,
    ui::{AgentMark, Symbol},
    view::{self, Look},
};
use togle_session::{AgentProfile, Provider, Service, reading::access};

const LEAD: &str =
    "One agent can handle every tool in an account. Open individual tools to make an exception.";
const NOTE: &str =
    "The agent keeps your credentials on its computer. Your phone can request actions.";
const FIND: &str = "Use one agent for my tools";
const NONE: &str = "No agent profile is set up on this computer. Add one under Agent profiles.";
const CHOOSE: &str = "Choose an agent";

/// The tools that every account can have. GitHub joins an account that an
/// agent reads it for.
const TOOLS: [Service; 4] = [
    Service::Email,
    Service::Slack,
    Service::Jira,
    Service::Calendar,
];

/// What the page keeps between two frames.
#[derive(Default)]
pub(super) struct ToolsPage {
    open: Option<Open>,
    /// What changed, or why something can't.
    notice: Option<String>,
}

enum Open {
    Plan(Plan),
    /// The dialog of one agent, which the Inbox keeps.
    Agent,
}

/// One agent for some tools of an account.
struct Plan {
    account: String,
    /// The schedule key of the chosen agent.
    agent: String,
    tools: Vec<(Service, bool)>,
    /// The list of the tools that a check may use is open.
    listed: bool,
    error: Option<String>,
    /// The number of the change that is on its way.
    sent: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Press {
    /// Chooses one agent for the tools of an account.
    Account(String),
    Tool(Named),
    Profiles,
    Find,
}

/// One agent that reads a tool, or a tool that nobody reads. Two computers, or
/// two agents of this one, can read the same tool of an account.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Named {
    account: String,
    service: Service,
    /// The paired computer that reads it. Nothing for this one.
    device: Option<String>,
    /// Its schedule on this computer.
    job: Option<u64>,
}

/// What a press on a tool leads to.
#[derive(Debug, PartialEq, Eq)]
enum Opens<'a> {
    /// The agent of this check here.
    Agent(u64),
    /// The agents of a paired computer, which only it can change.
    There(&'a str),
    /// The choice of an agent for a tool that nobody reads.
    Choice,
}

struct Account {
    name: String,
    /// One per tool, and one more for every further agent of a tool.
    rows: Vec<Row>,
    /// A profile of this computer has its name, so it can get an agent here.
    local: bool,
}

struct Row {
    service: Service,
    /// Nothing while no agent reads the tool.
    reader: Option<Reader>,
}

impl Row {
    /// "Codex · My computer". A paired computer does not name the program.
    fn who(&self) -> Option<String> {
        let reader = self.reader.as_ref()?;
        Some(match reader.agent.map(Provider::label) {
            Some(agent) => format!("{agent} · {}", reader.host),
            None => reader.host.clone(),
        })
    }

    fn mark(&self) -> AgentMark {
        match self.reader.as_ref().and_then(|reader| reader.agent) {
            Some(provider) => provider.into(),
            None => AgentMark::of("", self.reader.as_ref().map_or("", |one| &one.host)),
        }
    }

    /// What the agent may do there, or what is in the way.
    fn state(&self) -> Option<(String, bool)> {
        let reader = self.reader.as_ref()?;
        Some(match &reader.standing {
            Standing::Ready | Standing::Late | Standing::Paused => {
                (access(reader.held).to_owned(), !reader.held)
            }
            Standing::Checking => ("Checking…".into(), false),
            Standing::Away => (format!("{} is offline", reader.host), true),
            Standing::Trouble(words) => (words.clone(), true),
        })
    }

    fn note(&self) -> (String, bool) {
        match (self.who(), self.state()) {
            (Some(who), Some((state, trouble))) => (format!("{who} · {state}"), trouble),
            _ => (CHOOSE.to_owned(), false),
        }
    }

    /// The job of the check here that reads the tool.
    fn job(&self) -> Option<u64> {
        self.reader.as_ref()?.job
    }

    /// The key of the profile that reads it here.
    fn profile(&self) -> Option<&str> {
        self.reader.as_ref()?.profile.as_deref()
    }
}

/// The accounts of the agents, and of the profiles that could read one.
fn accounts(readers: Vec<Reader>, workers: &[&AgentProfile]) -> Vec<Account> {
    let mut names: Vec<String> = Vec::new();
    let found = readers.iter().map(|reader| &reader.account);
    for name in found.chain(workers.iter().map(|worker| &worker.name)) {
        if !names.contains(name) {
            names.push(name.clone());
        }
    }
    let mut left = readers;
    let accounts = names.into_iter().map(|name| {
        let local = workers.iter().any(|worker| worker.name == name);
        let mut rows = Vec::new();
        for service in TOOLS.into_iter().chain([Service::Github]) {
            let mine = |reader: &Reader| reader.account == name && reader.service == service;
            let (found, rest): (Vec<_>, Vec<_>) = left.drain(..).partition(mine);
            left = rest;
            if found.is_empty() && local && service != Service::Github {
                rows.push(Row {
                    service,
                    reader: None,
                });
            }
            rows.extend(found.into_iter().map(|reader| Row {
                service,
                reader: Some(reader),
            }));
        }
        Account { name, rows, local }
    });
    accounts.collect()
}

impl Account {
    fn named(&self, row: &Row) -> Named {
        let reader = row.reader.as_ref();
        Named {
            account: self.name.clone(),
            service: row.service,
            device: reader.and_then(|reader| reader.device.clone()),
            job: row.job(),
        }
    }

    fn opens(&self, tool: &Named) -> Option<Opens<'_>> {
        let row = self.rows.iter().find(|row| self.named(row) == *tool)?;
        Some(match (row.job(), &row.reader) {
            (Some(job), _) => Opens::Agent(job),
            (None, Some(reader)) => Opens::There(&reader.host),
            (None, None) => Opens::Choice,
        })
    }

    /// The agent of a tool that a plan changes: the one here comes first.
    fn row(&self, service: Service) -> Option<&Row> {
        let mut rows = self.rows.iter().filter(|row| row.service == service);
        let first = rows.clone().next();
        rows.find(|row| row.job().is_some()).or(first)
    }

    /// Each agent once, with the tools that it reads.
    fn agents(&self) -> Vec<(AgentMark, String, Vec<Named>)> {
        let mut agents: Vec<(AgentMark, String, Vec<Named>)> = Vec::new();
        for row in &self.rows {
            let Some(who) = row.who() else { continue };
            let tool = self.named(row);
            let mut known = agents.iter_mut();
            match known.find(|(_, name, tools)| *name == who && tools[0].device == tool.device) {
                Some((.., tools)) => tools.push(tool),
                None => agents.push((row.mark(), who, vec![tool])),
            }
        }
        agents
    }

    /// What a press on the agent of these tools means. This computer can't
    /// choose the agents of another one.
    fn press(&self, tools: &[Named]) -> Press {
        match tools {
            [first, _, ..] if self.local && first.device.is_none() => {
                Press::Account(self.name.clone())
            }
            tools => Press::Tool(tools[0].clone()),
        }
    }

    fn block(&self) -> Block<'static, Press> {
        let taken = self.rows.iter().any(|row| row.reader.is_some());
        let button = self.local.then(|| {
            let words = if taken {
                "Change agent"
            } else {
                "Choose agent"
            };
            Button::new(Look::Soft, words, Press::Account(self.name.clone()))
                .label(format!("Choose one agent for {}", self.name))
        });
        let mut block = Block::default().line(Line::Account {
            name: self.name.clone(),
            address: String::new(),
            button,
        });
        for (mark, title, tools) in self.agents() {
            let note: Vec<_> = tools.iter().map(|tool| tool.service.label()).collect();
            block = block.line(Line::Agent {
                mark,
                title,
                note: note.join(" · "),
                press: self.press(&tools),
            });
        }
        let mut broken = false;
        let tools = self.rows.iter().map(|row| {
            let (note, trouble) = row.note();
            broken |= trouble;
            Line::Tool(kit::Tool {
                symbol: symbol(row.service),
                title: row.service.label().to_owned(),
                note,
                trouble,
                label: format!("{} {} agent", self.name, row.service.label()),
                press: Press::Tool(self.named(row)),
            })
        });
        let tools: Vec<_> = tools.collect();
        let title = if broken {
            "Check connections"
        } else {
            "Individual tools"
        };
        block.line(More::new(title, tools).tools(&self.name).open(broken))
    }
}

fn page(accounts: &[Account], notice: Option<&str>) -> Page<'static, Press> {
    let mut page: Page<'static, Press> = vec![Part::About(LEAD.into())];
    page.extend(notice.map(|words| Part::Note(Symbol::Info, words.into())));
    page.extend(accounts.iter().map(|account| account.block().into()));
    if accounts.is_empty() {
        page.push(Part::About(NONE.into()));
        let open = Button::new(Look::Soft, "Agent profiles", Press::Profiles);
        page.push(open.into());
    }
    let find = Button::new(Look::Soft, "Find an agent with Geni", Press::Find);
    page.push(find.symbol(Symbol::GeniSpark).into());
    page.push(Part::Note(Symbol::Lock, NOTE.into()));
    page
}

impl Launcher {
    /// Whether an agent of a paired computer can take over a source.
    pub(in crate::launcher) fn computers_can_read(&self) -> bool {
        self.geni.reaches_computers(&self.client) && self.paired.worker_hosts().next().is_some()
    }

    pub(super) fn show_tools(&mut self, ctx: &Context) -> bool {
        self.inbox.refresh_letters(ctx, &mut self.client);
        self.meetings.refresh_letters(ctx, &mut self.client);
        let mut readers = self.inbox.own_readers().unwrap_or_default();
        for reader in self
            .inbox
            .paired_readers()
            .into_iter()
            .chain(self.meetings.paired_readers())
        {
            let same = |one: &Reader| {
                one.device == reader.device
                    && one.service == reader.service
                    && one.account == reader.account
            };
            if !readers.iter().any(same) {
                readers.push(reader);
            }
        }
        let workers = self.setup.known_profiles();
        let accounts = accounts(readers, &workers);
        // The dialog of an account or of an agent takes the place of the
        // settings until it is closed.
        let (pressed, close) = match self.settings.tools.open {
            Some(_) => (Vec::new(), false),
            None => {
                let notice = self.settings.tools.notice.as_deref();
                show(ctx, &mut self.settings.place, page(&accounts, notice))
            }
        };
        for press in pressed {
            self.settings.tools.notice = None;
            match press {
                Press::Profiles => self.settings.place.open(Section::Profiles),
                Press::Find => self.geni.ask(FIND.into()),
                Press::Account(name) => {
                    let account = accounts.iter().find(|account| account.name == name);
                    let plan = account.and_then(|account| Plan::of(account, &workers, None));
                    self.settings.tools.open = plan.map(Open::Plan);
                }
                Press::Tool(tool) => {
                    let account = accounts.iter().find(|one| one.name == tool.account);
                    let Some(account) = account else { continue };
                    let service = tool.service;
                    match account.opens(&tool) {
                        Some(Opens::Agent(job)) => {
                            self.inbox.open_agent(job);
                            self.settings.tools.open = Some(Open::Agent);
                        }
                        Some(Opens::There(host)) if self.geni.reaches_computers(&self.client) => {
                            self.geni.review_agents(service, Some(host));
                        }
                        Some(Opens::There(host)) => {
                            let (label, name) = (service.label(), &tool.account);
                            self.settings.tools.notice = Some(format!(
                                "{label} for {name} runs on {host}. Change it there."
                            ));
                        }
                        Some(Opens::Choice) => {
                            let plan = Plan::of(account, &workers, Some(service));
                            self.settings.tools.open = plan.map(Open::Plan);
                        }
                        None => {}
                    }
                }
            }
            ctx.request_repaint();
        }
        match self.settings.tools.open {
            None => {}
            Some(Open::Plan(_)) => {
                lend::open(
                    self,
                    |window| &mut window.settings.tools.open,
                    |window, open| match open {
                        Open::Plan(plan) => window.show_plan(ctx, plan, &accounts),
                        Open::Agent => true,
                    },
                );
            }
            Some(Open::Agent) => {
                let workers = self.setup.known_profiles();
                let computers = self.computers_can_read();
                let client = &mut self.client;
                let left = self.inbox.agent_dialog(ctx, client, &workers, computers);
                if !matches!(left, AgentDialog::Open) {
                    self.settings.tools.open = None;
                }
                match left {
                    AgentDialog::Open | AgentDialog::Closed => {}
                    AgentDialog::Talk(area) => {
                        self.leave_settings();
                        self.page = match area {
                            Area::Inbox => Tab::Inbox,
                            Area::Calendar => Tab::Meetings,
                        };
                        self.pick_account(ctx, area);
                    }
                    AgentDialog::Go(next) => {
                        self.leave_settings();
                        self.follow_service(ctx, Some(next));
                    }
                }
            }
        }
        close
    }

    /// Returns whether the dialog stays.
    fn show_plan(&mut self, ctx: &Context, plan: &mut Plan, accounts: &[Account]) -> bool {
        let Some(account) = accounts.iter().find(|account| account.name == plan.account) else {
            return false;
        };
        let workers = self.setup.known_profiles();
        let candidates: Vec<_> = workers
            .iter()
            .filter(|worker| worker.name == plan.account)
            .copied()
            .collect();
        let here = self.computers().first().map(|one| one.name.clone());
        let here = here.unwrap_or_else(|| "This computer".to_owned());
        let at = candidates
            .iter()
            .position(|worker| worker.schedule_key() == plan.agent)
            .unwrap_or_default();
        let Some(worker) = candidates.get(at).copied() else {
            return false;
        };
        let names: Vec<_> = candidates
            .iter()
            .map(|worker| format!("{} · {here}", worker.provider.label()))
            .collect();
        // What goes to the host stays as it is.
        let waits = self.inbox.assigning(plan.sent);
        let sheet = AccountAgent {
            account: plan.account.clone(),
            address: String::new(),
            plan: AgentPlan {
                mark: AgentMark::from(worker.provider),
                agent: names[at].clone(),
                tools: plan.lines(account),
                warning: None,
                settings: false,
                limits: self.inbox.limited().map(|limited| {
                    let chosen = plan.tools.iter().filter(|(_, on)| *on);
                    Limits::of(worker.provider, chosen.map(|(tool, _)| *tool), limited)
                }),
                listed: plan.listed,
            },
            agent: worker.provider.label().to_owned(),
            says: waits.then_some("Giving the tools to this agent…"),
            problem: plan.error.clone(),
            ready: !waits && plan.tools.iter().any(|(_, on)| *on),
        };
        let p = palette(&ctx.style().visuals);
        let (app, narrow) = (ctx.content_rect().width(), view::narrow(ctx));
        let dialog = account_agent(p, sheet, app);
        let seen = view::dialog(ctx, Id::new("settings-tools"), narrow, dialog);
        if let Some(taken) = view::pick(seen.answer("agent"), &names, Some(at))
            && !waits
            && let Some(worker) = candidates.get(taken)
        {
            plan.agent = worker.schedule_key();
            plan.error = None;
            ctx.request_repaint();
        }
        let mut open = true;
        let mut apply = false;
        for action in seen.actions {
            match action {
                AccountAction::Plan(SetupAction::Tool(_)) | AccountAction::Use if waits => {}
                AccountAction::Plan(SetupAction::Tool(at)) => {
                    if let Some((_, on)) = plan.tools.get_mut(at) {
                        *on = !*on;
                    }
                }
                AccountAction::Plan(SetupAction::Limits) => plan.listed = !plan.listed,
                AccountAction::Plan(_) => {}
                AccountAction::Use => apply = true,
                AccountAction::Back | AccountAction::Close => open = false,
            }
            ctx.request_repaint();
        }
        if apply {
            (plan.sent, plan.error) = match self.apply_plan(plan, account) {
                Ok(sent) => (Some(sent), None),
                Err(words) => (None, Some(words)),
            };
        }
        match self.inbox.assigned(plan.sent) {
            None => {}
            Some(Ok(())) => {
                open = false;
                self.settings.tools.notice = Some(format!("{} tools updated.", plan.account));
            }
            Some(Err(words)) => plan.error = Some(words),
        }
        open
    }

    /// Gives the chosen tools to the agent. A tool that another agent reads
    /// goes over to it, and one that nobody reads gets a first check. Returns
    /// the number of the change.
    fn apply_plan(&mut self, plan: &Plan, account: &Account) -> Result<u64, String> {
        let workers = self.setup.known_profiles();
        let worker = workers
            .iter()
            .find(|worker| worker.schedule_key() == plan.agent)
            .copied()
            .ok_or("The agents changed. Check the list and try again.")?;
        let mut tools = Vec::new();
        for (service, _) in plan.tools.iter().filter(|(_, on)| *on) {
            let row = account.row(*service);
            match row.and_then(|row| Some((row.job()?, row.profile()))) {
                Some((_, Some(profile))) if profile == plan.agent => {}
                Some((job, _)) => tools.push(Assign::From(job)),
                None => tools.push(Assign::New(*service)),
            }
        }
        let to = (worker, self.folder.as_str());
        self.inbox.assign(&mut self.client, &tools, to)
    }
}

impl Plan {
    /// For all tools of the account, or for one of them. None while no profile
    /// here has its name.
    fn of(account: &Account, workers: &[&AgentProfile], only: Option<Service>) -> Option<Self> {
        let named = |worker: &&&AgentProfile| worker.name == account.name;
        let now = account.rows.iter().find_map(Row::profile);
        let current = workers
            .iter()
            .filter(named)
            .find(|worker| Some(worker.schedule_key().as_str()) == now);
        let first = current.or_else(|| workers.iter().find(named))?;
        let mut tools: Vec<(Service, bool)> = Vec::new();
        for row in &account.rows {
            if only.is_none_or(|one| one == row.service)
                && tools.iter().all(|(service, _)| *service != row.service)
            {
                tools.push((row.service, true));
            }
        }
        Some(Self {
            account: account.name.clone(),
            agent: first.schedule_key(),
            tools,
            listed: false,
            error: None,
            sent: None,
        })
    }

    /// The tools with what this plan does to each.
    fn lines(&self, account: &Account) -> Vec<PlanTool> {
        let lines = self.tools.iter().map(|(service, on)| {
            let row = account.row(*service);
            let detail = match (on, row) {
                (true, Some(row)) if row.profile() == Some(&self.agent) => {
                    "Already set up".to_owned()
                }
                (true, _) => "One check now".to_owned(),
                (false, row) => match row.and_then(Row::who) {
                    Some(who) => format!("Keep {who}"),
                    None => "Skip".to_owned(),
                },
            };
            PlanTool {
                symbol: symbol(*service),
                name: service.label().to_owned(),
                on: *on,
                fixed: false,
                detail,
                problem: false,
                fix: None,
            }
        });
        lines.collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn worker(name: &str, provider: Provider) -> AgentProfile {
        AgentProfile {
            provider,
            id: format!("{}-{name}", provider.label()),
            name: name.into(),
        }
    }

    fn reader(account: &str, service: Service, host: &str, job: Option<u64>) -> Reader {
        Reader {
            account: account.into(),
            service,
            agent: Some(Provider::Codex),
            profile: job.map(|_| worker("Work", Provider::Codex).schedule_key()),
            device: job.is_none().then(|| host.to_owned()),
            host: host.into(),
            job,
            standing: Standing::Ready,
            held: true,
        }
    }

    #[test]
    fn a_local_account_lists_every_tool_and_a_paired_one_only_what_it_reads() {
        let codex = worker("Work", Provider::Codex);
        let readers = vec![
            reader("Work", Service::Email, "My computer", Some(3)),
            reader("Shared", Service::Slack, "Work laptop", None),
        ];
        let accounts = accounts(readers, &[&codex]);
        let [work, shared] = &accounts[..] else {
            panic!("two accounts")
        };
        assert_eq!((work.name.as_str(), work.local), ("Work", true));
        let services: Vec<_> = work.rows.iter().map(|row| row.service).collect();
        assert_eq!(services, TOOLS);
        assert_eq!(work.rows[0].note().0, "Codex · My computer · Read only");
        assert_eq!(work.rows[1].note().0, CHOOSE);
        assert_eq!((shared.name.as_str(), shared.local), ("Shared", false));
        assert_eq!(shared.rows.len(), 1);
    }

    /// Two computers, and two agents of this one, read the same tool. A press
    /// on one of them never opens another.
    #[test]
    fn a_press_opens_the_agent_of_its_own_row() {
        let codex = worker("Work", Provider::Codex);
        let readers = vec![
            reader("Work", Service::Email, "My computer", Some(3)),
            reader("Work", Service::Email, "My computer", Some(4)),
            reader("Work", Service::Email, "Work laptop", None),
            reader("Work", Service::Slack, "Work laptop", None),
        ];
        let accounts = accounts(readers, &[&codex]);
        let work = &accounts[0];
        let opened: Vec<_> = (work.rows.iter())
            .map(|row| work.opens(&work.named(row)))
            .collect();
        let laptop = || Some(Opens::There("Work laptop"));
        assert_eq!(
            opened,
            [
                Some(Opens::Agent(3)),
                Some(Opens::Agent(4)),
                laptop(),
                laptop(),
                Some(Opens::Choice),
                Some(Opens::Choice),
            ]
        );
        // The line of the laptop stands for its own tools too.
        let agents = work.agents();
        let [(.., here), (.., there)] = &agents[..] else {
            panic!("two agents")
        };
        assert_eq!(work.press(here), Press::Account("Work".into()));
        let Press::Tool(tool) = &work.press(there) else {
            panic!("the plan of this computer")
        };
        assert_eq!(work.opens(tool), laptop());
    }

    #[test]
    fn a_plan_keeps_the_tools_that_it_leaves_out() {
        let codex = worker("Work", Provider::Codex);
        let claude = worker("Work", Provider::Claude);
        let readers = vec![reader("Work", Service::Email, "My computer", Some(3))];
        let accounts = accounts(readers, &[&claude, &codex]);
        // The agent that reads it now is the one that the dialog starts with.
        let mut plan = Plan::of(&accounts[0], &[&claude, &codex], None).unwrap();
        assert_eq!(plan.agent, codex.schedule_key());
        assert!(plan.tools.iter().all(|(_, on)| *on));
        assert_eq!(plan.lines(&accounts[0])[0].detail, "Already set up");
        plan.agent = claude.schedule_key();
        assert_eq!(plan.lines(&accounts[0])[0].detail, "One check now");
        plan.tools[0].1 = false;
        assert_eq!(
            plan.lines(&accounts[0])[0].detail,
            "Keep Codex · My computer"
        );
        let one = Plan::of(&accounts[0], &[&claude, &codex], Some(Service::Jira)).unwrap();
        assert_eq!(one.tools, [(Service::Jira, true)]);
    }

    #[test]
    fn another_account_never_gets_a_plan_without_its_own_profile() {
        let codex = worker("Personal", Provider::Codex);
        let readers = vec![reader("Work", Service::Email, "Work laptop", None)];
        let accounts = accounts(readers, &[&codex]);
        assert!(Plan::of(&accounts[0], &[&codex], None).is_none());
    }
}
