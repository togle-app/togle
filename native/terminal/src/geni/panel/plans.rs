//! The forms of the first steps, filled with the profiles and the agents of
//! this computer.
use super::{Act, Destination, Drawing, Geni, Surroundings, local::groups, talk::Parts};
use crate::{
    geni::{
        facts::symbol,
        start::{self, Form, Plan, Use},
    },
    services::{Reader, Standing},
};
use assistant::{Known, Tools};
use eframe::egui::{Id, Response};
use togle_native_terminal::{
    pages::{
        geni::{self as page, Button, GeniAction, Part, Piece, plain},
        limits::Limits,
        route,
        setup::{
            AgentPlan, Assign, Connecting, LaunchPlan, Opening, PlanTool, Routine, SetupAction,
            Starter, TimeField, assign, launch_plan, routine, starters,
        },
    },
    ui::{AgentMark, assistant},
    view::Look,
};
use togle_session::{AgentProfile, Service};

/// The field for the time of a briefing.
pub(super) fn clock() -> Id {
    Id::new("geni-start-time")
}

fn pressed(action: SetupAction) -> GeniAction<Act> {
    GeniAction::Do(Act::Setup(action))
}

fn readers<'a>(around: &Surroundings<'a>) -> &'a [Reader] {
    around.around.readers.as_deref().unwrap_or_default()
}

fn agent_name(profile: &AgentProfile, host: &str) -> String {
    format!("{} · {host}", profile.provider.label())
}

impl Geni {
    /// What the last question of the window is about.
    fn current(&self) -> Option<&Known> {
        self.messages.past().next_back()?.known
    }

    /// The tools that the form in front can set up.
    pub(super) fn wanted(&self) -> &'static [Service] {
        match self.current() {
            _ if self.start.launch => &start::TOOLS,
            Some(Known::Letters | Known::Connect(Tools::Inbox)) => &Service::INBOX,
            Some(Known::Agenda | Known::Connect(Tools::Calendar)) => &[Service::Calendar],
            _ => &start::TOOLS,
        }
    }

    /// Instead of the conversation, before anyone chose an agent.
    pub(super) fn launch<'a>(
        &self,
        draw: &Drawing<'_>,
        draft: &'a mut String,
        time: &'a mut String,
    ) -> Piece<'a, Act> {
        let form = &self.start.form;
        if !form.connecting {
            let page = LaunchPlan::Start(Opening {
                id: self.draft.editor(),
                draft,
                focused: draw.writing,
                hint: format!("Ask {}…", self.assistant.name()),
                low: draw.room.window <= 800.,
            });
            return launch_plan(draw.p, page).map(pressed);
        }
        let setup = draw.around.setup;
        let plan = form.plan(setup, readers(draw.around), &start::TOOLS);
        let account = match &plan {
            Some(plan) => plan.account.name.to_owned(),
            None => form.account.clone().unwrap_or_default(),
        };
        let brief = plan.as_ref().is_some_and(Plan::can_brief);
        let label = match draw.around.jobs {
            Some(jobs) => format!("{} time", start::city(&jobs.timezone)),
            None => "Time".to_owned(),
        };
        let busy = self.start.waits();
        let page = LaunchPlan::Connect(Connecting {
            account,
            busy,
            ready: !busy && plan.as_ref().is_some_and(Plan::ready),
            plan: plan.map(|plan| agent_plan(&plan, draw, form)),
            brief,
            time: (brief && form.brief).then(|| TimeField {
                id: clock(),
                label,
                text: time,
                focused: draw.timing,
            }),
            problem: form.problem.clone(),
        });
        launch_plan(draw.p, page).map(pressed)
    }

    /// Chooses the agent for the tools that nobody reads yet.
    pub(super) fn connection<'a>(&self, draw: &Drawing<'_>, tools: Tools) -> Parts<'a> {
        let form = &self.start.form;
        let setup = draw.around.setup;
        let accounts = start::accounts(setup);
        let later = Button::new(Look::Text, "Maybe later", Act::Setup(SetupAction::Later));
        if form.later {
            let words =
                "Your tasks and terminal sessions are still available. Your request is still here.";
            return vec![
                Part::Title("Setup paused".to_owned()),
                plain(words),
                Part::Button(Button::new(Look::Soft, "Resume setup", Act::Resume)),
                Part::Button(Button::new(
                    Look::Text,
                    "Open Tasks",
                    Act::go(Destination::Tasks),
                )),
            ];
        }
        if accounts.is_empty() {
            let words = "Geni reads your accounts with the tools of a CLI profile. Set up a profile on this computer first.";
            return vec![
                Part::Title("Set up an agent profile".to_owned()),
                plain(words),
                Part::Button(Button::new(
                    Look::Soft,
                    "Agent profiles",
                    Act::go(Destination::Profiles),
                )),
                Part::Button(later),
            ];
        }
        let several = accounts.len() > 1;
        if several && form.account.is_none() {
            let words =
                "Choose an account to see the email, chat and calendar tools available to you.";
            let names = accounts.iter().map(|account| Starter {
                name: account.name.to_owned(),
                address: String::new(),
                agents: account
                    .profiles
                    .iter()
                    .map(|one| agent_name(one, draw.host()))
                    .collect(),
            });
            return vec![
                Part::Title("Which account should I use?".to_owned()),
                plain(words),
                Part::Own(starters(draw.p, names.collect(), draw.room.narrow).map(pressed)),
                Part::Button(later),
            ];
        }
        let only = self.wanted();
        let plan = form.plan(setup, readers(draw.around), only);
        let busy = self.start.waits();
        let button = match tools {
            _ if busy => "Connecting…",
            Tools::Calendar => "Connect Calendar",
            _ => "Connect selected tools",
        };
        let page = Assign {
            name: plan
                .as_ref()
                .map_or_else(String::new, |plan| plan.account.name.to_owned()),
            address: String::new(),
            others: several,
            briefing: self.start.briefing_waits() || self.wants() == Some(Known::Briefing),
            ready: !busy && plan.as_ref().is_some_and(Plan::ready),
            plan: plan.map(|plan| agent_plan(&plan, draw, form)),
            problem: form.problem.clone(),
            button: button.to_owned(),
        };
        vec![Part::Form(assign(draw.p, page).map(pressed))]
    }

    /// The account that a briefing is about, when nobody chose another one.
    pub(super) fn brief_account(&self, around: &Surroundings<'_>) -> Option<String> {
        if let Some(account) = &self.start.form.account {
            return Some(account.clone());
        }
        let names = brief_accounts(around);
        let readers = readers(around);
        let both = names
            .iter()
            .find(|name| start::missing(readers, name).is_none());
        let some = || {
            names
                .iter()
                .find(|name| readers.iter().any(|one| one.account == **name))
        };
        both.or_else(some).or_else(|| names.first()).cloned()
    }

    /// `<RoutinePlan>`.
    pub(super) fn briefing<'a>(
        &self,
        draw: &Drawing<'_>,
        time: Option<&'a mut String>,
    ) -> Parts<'a> {
        let around = draw.around;
        let form = &self.start.form;
        let Some(account) = self.brief_account(around) else {
            return self.connection(draw, Tools::Both);
        };
        let job = around.jobs.and_then(|jobs| start::brief(jobs, &account));
        if let Some(at) = &form.done {
            let words = format!("Your {account} brief will appear in Scheduled.");
            let view = match job {
                Some(job) => Destination::Thing(crate::geni::Thing::Job(job.id)),
                None => Destination::Scheduled,
            };
            return vec![
                Part::Title(format!("Weekdays at {at}")),
                plain(words),
                Part::Button(Button::new(Look::Soft, "View schedule", Act::go(view))),
            ];
        }
        let (Some(time), Some(jobs)) = (time, around.jobs) else {
            return vec![Part::Small("Reading your schedules…".to_owned())];
        };
        let busy = self.start.waits();
        let ready = !busy && start::time(time).is_some();
        let rows = groups(readers(around), |one| one.account == account);
        let agents = (!rows.is_empty()).then(|| page::agent_groups(draw.p, rows));
        let page = Routine {
            missing: start::missing(readers(around), &account),
            account,
            agents,
            open: form.settings,
            time: TimeField {
                id: clock(),
                label: format!("Weekdays · {} time", start::city(&jobs.timezone)),
                text: time,
                focused: draw.timing,
            },
            problem: form.problem.clone(),
            button: match job {
                _ if busy => "Scheduling…",
                Some(_) => "Update briefing",
                None => "Schedule briefing",
            }
            .to_owned(),
            ready,
        };
        vec![Part::Own(routine(draw.p, page, pressed))]
    }

    /// The lists of the form in front. `account` and `agent` opened them.
    pub(super) fn choose(
        &mut self,
        around: &Surroundings<'_>,
        host: &str,
        account: Option<&Response>,
        agent: Option<&Response>,
    ) {
        let briefing = matches!(self.current(), Some(Known::Briefing)) && !self.start.launch;
        if let Some(opener) = account {
            let names = if briefing {
                brief_accounts(around)
            } else {
                let accounts = start::accounts(around.setup).into_iter();
                accounts.map(|one| one.name.to_owned()).collect()
            };
            let now = if briefing {
                self.brief_account(around)
            } else {
                self.start
                    .form
                    .account
                    .clone()
                    .or_else(|| names.first().cloned())
            };
            let options = names.into_iter().map(|name| (name.clone(), name));
            if let Some(name) = route::options(opener, now.as_ref(), options) {
                self.start.form.use_account(name);
            }
        }
        let Some(opener) = agent else { return };
        let form = &self.start.form;
        let Some(plan) = form.plan(around.setup, readers(around), self.wanted()) else {
            return;
        };
        let now = plan.agent.schedule_key();
        let options = plan.account.profiles.iter();
        let options = options.map(|one| (one.schedule_key(), agent_name(one, host)));
        if let Some(key) = route::options(opener, Some(&now), options) {
            self.start.form.use_agent(key);
        }
    }
}

/// The accounts that have an agent or could get one.
fn brief_accounts(around: &Surroundings<'_>) -> Vec<String> {
    let profiles = start::accounts(around.setup).into_iter();
    let mut names: Vec<_> = profiles.map(|one| one.name.to_owned()).collect();
    for one in readers(around).iter().filter(|one| one.device.is_none()) {
        if !names.contains(&one.account) {
            names.push(one.account.clone());
        }
    }
    names
}

/// What an agent may do with a tool, as the plan names it.
fn access(service: Service) -> &'static str {
    match service {
        Service::Email => "Read and send",
        Service::Slack => "Read and reply",
        Service::Jira | Service::Github => "Read and comment",
        Service::Calendar => "Read, create and edit",
    }
}

/// The plan the way the page draws it.
fn agent_plan(plan: &Plan<'_>, draw: &Drawing<'_>, form: &Form) -> AgentPlan {
    let chosen = plan.chosen();
    let tools = plan.tools.iter().map(|(service, how)| {
        let (on, fixed, problem, detail) = match how {
            Use::New(true) => (true, false, false, access(*service).to_owned()),
            Use::New(false) => (false, false, false, "Skip".to_owned()),
            Use::Set(Standing::Checking) => (true, true, false, "First check runs".to_owned()),
            Use::Set(Standing::Trouble(_)) => (true, true, true, "Needs a look".to_owned()),
            Use::Set(_) => (true, true, false, access(*service).to_owned()),
            Use::Kept(name) => (false, true, false, format!("Keep {name}")),
        };
        PlanTool {
            symbol: symbol(*service),
            name: service.label().to_owned(),
            on,
            fixed,
            detail,
            problem,
            fix: None,
        }
    });
    AgentPlan {
        mark: AgentMark::from(plan.agent.provider),
        agent: agent_name(plan.agent, draw.host()),
        tools: tools.collect(),
        warning: None,
        settings: form.settings,
        limits: draw
            .around
            .jobs
            .filter(|_| !chosen.is_empty())
            .map(|jobs| Limits::of(plan.agent.provider, chosen, jobs.limits)),
        listed: form.listed,
    }
}
