//! Which agents an area may ask, and what their answers may cover.
//!
//! A context is the account, the service, the computer, the profile and the
//! version of each connection. A change of any of them ends it, so nothing that
//! was asked or answered in one context can come back in another.
use super::Area;
use crate::pages::route::Issue;
use togle_session::{Provider, Service};

/// Who reads a source: a sign-in on a computer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reader {
    /// The computer that runs it. Empty for this one.
    pub host: String,
    pub host_name: String,
    /// The program that it runs in, when its computer says so.
    pub provider: Option<Provider>,
    /// The CLI profile with the sign-in. Empty when its computer does not say.
    pub profile: String,
    /// What its person calls that profile.
    pub label: String,
    pub folder: String,
}

impl Reader {
    /// "Codex", or the computer when its program is unknown.
    pub fn program(&self) -> &str {
        match self.provider {
            Some(provider) => provider.label(),
            None => &self.host_name,
        }
    }

    /// "Codex · Studio PC".
    pub fn name(&self) -> String {
        match self.provider {
            Some(provider) => format!("{} · {}", provider.label(), self.host_name),
            None => self.host_name.clone(),
        }
    }

    /// "Client work · Studio PC", for the controls.
    pub fn place(&self) -> String {
        match self.label.as_str() {
            "" => self.name(),
            label => format!("{label} · {}", self.host_name),
        }
    }

    fn identity(&self) -> [&str; 4] {
        let provider = self.provider.map_or("", Provider::label);
        [&self.host, provider, &self.profile, &self.folder]
    }
}

/// What someone may do with a source from this device.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Access {
    /// Read it and talk about it.
    #[default]
    Full,
    /// Read the shared summaries of the Inbox. No direct chat.
    Summary,
    Denied,
}

/// One way in which an agent reads one service of an account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    /// "Work"
    pub account: String,
    pub service: Service,
    pub reader: Reader,
    /// It changes when what the connection reads, or who reads it, changes.
    pub version: String,
    pub access: Access,
    pub online: bool,
    /// What keeps the agent from the account.
    pub issue: Option<Issue>,
    /// The last check failed, so what is shown is older.
    pub stale: bool,
}

impl Source {
    fn trouble(&self) -> Option<Issue> {
        if self.online {
            self.issue.clone()
        } else {
            Some(Issue::Offline)
        }
    }
}

/// What a person can reach of their accounts now.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sources {
    pub sources: Vec<Source>,
    /// What this device may do. It changes when someone changes that.
    pub grant: String,
    /// No history is kept for this device, so a chat goes after a while.
    pub temporary: bool,
}

impl Sources {
    /// The accounts of the area, in the order in which they are connected.
    pub fn accounts(&self, area: Area) -> Vec<&str> {
        let mut names: Vec<&str> = Vec::new();
        let seen = self
            .sources
            .iter()
            .filter(|source| Area::of(source.service) == area && source.access != Access::Denied);
        for source in seen {
            if !names.contains(&source.account.as_str()) {
                names.push(&source.account);
            }
        }
        names
    }

    /// The sources of the area that someone may see, in the order of the
    /// services.
    fn of(&self, area: Area) -> impl Iterator<Item = &Source> {
        let mut found: Vec<&Source> = self
            .sources
            .iter()
            .filter(|source| Area::of(source.service) == area && source.access != Access::Denied)
            .collect();
        found.sort_by_key(|source| order(source.service));
        found.into_iter()
    }
}

/// Email, Slack, Jira, GitHub, Calendar.
fn order(service: Service) -> u8 {
    match service {
        Service::Email => 0,
        Service::Slack => 1,
        Service::Jira => 2,
        Service::Github => 3,
        Service::Calendar => 4,
    }
}

fn key(parts: &impl serde::Serialize) -> String {
    serde_json::to_string(parts).unwrap_or_default()
}

/// One service of a participant or a direct chat.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Input {
    pub service: Service,
    pub reader: Reader,
    pub version: String,
    /// Only shared summaries may be read, not the messages.
    pub summary_only: bool,
    pub issue: Option<Issue>,
    pub stale: bool,
}

impl Input {
    fn of(source: &Source) -> Self {
        Self {
            service: source.service,
            reader: source.reader.clone(),
            version: source.version.clone(),
            summary_only: source.access == Access::Summary,
            issue: source.trouble(),
            stale: source.stale,
        }
    }
}

/// An account in the context of a coordinator. It takes part once, also when
/// several agents read it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Participant {
    pub account: String,
    pub inputs: Vec<Input>,
}

/// What the coordinator of an area may answer from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Context {
    pub area: Area,
    /// None for all accounts.
    pub account: Option<String>,
    /// None for all sources.
    pub source: Option<Service>,
    pub agents: Vec<Participant>,
    /// Names the conversation that belongs to this context.
    pub key: String,
}

/// The context of the area with these filters, or none when the filters name
/// something that is not there.
pub fn context(
    sources: &Sources,
    area: Area,
    account: Option<&str>,
    service: Option<Service>,
) -> Option<Context> {
    let known = |name: &str| sources.sources.iter().any(|source| source.account == name);
    if account.is_some_and(|name| !known(name)) {
        return None;
    }
    if service.is_some_and(|service| Area::of(service) != area) {
        return None;
    }
    let mut agents: Vec<Participant> = Vec::new();
    for source in sources.of(area) {
        if account.is_some_and(|name| source.account != name)
            || service.is_some_and(|service| source.service != service)
        {
            continue;
        }
        let input = Input::of(source);
        match agents.iter_mut().find(|one| one.account == source.account) {
            Some(one) => one.inputs.push(input),
            None => agents.push(Participant {
                account: source.account.clone(),
                inputs: vec![input],
            }),
        }
    }
    // The order of the accounts is the one of their first sources.
    let names = sources.accounts(area);
    agents.sort_by_key(|one| names.iter().position(|name| *name == one.account));
    let inputs: Vec<_> = agents
        .iter()
        .map(|one| {
            let inputs: Vec<_> = one
                .inputs
                .iter()
                .map(|input| {
                    let reader = input.reader.identity();
                    (input.service, reader, &input.version, input.summary_only)
                })
                .collect();
            (&one.account, inputs)
        })
        .collect();
    let key = key(&(
        area.name(),
        account,
        service,
        &inputs,
        &sources.grant,
        sources.temporary,
    ));
    Some(Context {
        area,
        account: account.map(str::to_owned),
        source: service,
        agents,
        key,
    })
}

/// The context is still the one that the sources give.
pub fn current(sources: &Sources, held: &Context) -> bool {
    let live = context(sources, held.area, held.account.as_deref(), held.source);
    live.is_some_and(|live| live.key == held.key)
}

impl Context {
    /// The part of the context that a question narrows to.
    pub fn participants(
        &self,
        account: Option<&str>,
        service: Option<Service>,
    ) -> Vec<Participant> {
        let agents = self.agents.iter();
        let agents = agents.filter(|one| account.is_none_or(|name| one.account == name));
        let agents = agents.filter_map(|one| {
            let inputs: Vec<Input> = one
                .inputs
                .iter()
                .filter(|input| service.is_none_or(|service| input.service == service))
                .cloned()
                .collect();
            (!inputs.is_empty()).then(|| Participant {
                account: one.account.clone(),
                inputs,
            })
        });
        agents.collect()
    }
}

/// A source that an answer could not use, or used with older results.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub account: String,
    pub service: Service,
    /// The results are from before the last check, which failed.
    pub stale: bool,
    pub issue: Option<Issue>,
}

/// What an answer of a coordinator covers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Coverage {
    pub agents: Vec<Participant>,
    /// Gaps. A gap says nothing about what is there.
    pub notices: Vec<Notice>,
}

impl Coverage {
    /// Results of this account and service may be shown.
    pub fn allows(&self, account: &str, service: Service) -> bool {
        self.agents.iter().any(|one| {
            one.account == account
                && one
                    .inputs
                    .iter()
                    .any(|input| input.service == service && input.issue.is_none())
        })
    }
}

/// What an answer in this context covers now.
pub fn coverage(context: &Context, account: Option<&str>, service: Option<Service>) -> Coverage {
    let agents = context.participants(account, service);
    let mut notices = Vec::new();
    for one in &agents {
        for input in &one.inputs {
            if input.issue.is_none() && !input.stale {
                continue;
            }
            notices.push(Notice {
                account: one.account.clone(),
                service: input.service,
                stale: input.issue.is_none(),
                issue: input.issue.clone(),
            });
        }
    }
    Coverage { agents, notices }
}

/// The agent of one account: the direct chat with it is separate from every
/// other conversation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recipient {
    pub area: Area,
    pub account: String,
    pub reader: Reader,
    pub inputs: Vec<Input>,
    pub online: bool,
    /// The assignment: who reads which sources.
    pub key: String,
    /// The assignment and what this device may do with it now. A question
    /// carries it, so one that was written for an earlier state is refused.
    pub ticket: String,
    /// The chat goes after a while, and only on this device.
    pub temporary: bool,
    /// Another agent reads another part of the same account.
    pub split: bool,
}

impl Recipient {
    /// It can answer: its computer is there, the accounts are the expected ones
    /// and at least one source is usable.
    pub fn ready(&self) -> bool {
        self.online
            && !self
                .inputs
                .iter()
                .any(|input| input.issue == Some(Issue::Identity))
            && self.inputs.iter().any(|input| input.issue.is_none())
    }

    /// Where its chat is kept.
    pub fn chat_key(&self) -> &str {
        if self.temporary {
            &self.ticket
        } else {
            &self.key
        }
    }

    pub fn services(&self) -> Vec<Service> {
        self.inputs.iter().map(|input| input.service).collect()
    }

    /// "Email · Slack · Jira".
    pub fn sources_words(&self) -> String {
        let words: Vec<&str> = self
            .inputs
            .iter()
            .map(|input| input.service.label())
            .collect();
        words.join(" · ")
    }

    /// "Work Inbox agent".
    pub fn title(&self) -> String {
        format!("{} {} agent", self.account, self.area.name())
    }

    /// How it stands, for the list and the controls.
    pub fn standing(&self) -> Standing {
        if !self.online {
            Standing::Offline
        } else if !self.ready() {
            Standing::Unavailable
        } else if self.inputs.iter().any(|input| input.issue.is_some()) {
            Standing::Partial
        } else {
            Standing::Connected
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    Connected,
    Partial,
    Unavailable,
    Offline,
}

impl Standing {
    pub fn words(self) -> &'static str {
        match self {
            Self::Connected => "Connected",
            Self::Partial => "Partial access",
            Self::Unavailable => "Unavailable",
            Self::Offline => "Offline",
        }
    }
}

/// The agents that someone may talk to directly: one for each account and
/// sign-in that reads it.
pub fn recipients(sources: &Sources, area: Area) -> Vec<Recipient> {
    let mut found: Vec<Recipient> = Vec::new();
    for source in sources.of(area) {
        // The shared summaries of an Inbox don't open a chat.
        if area == Area::Inbox && source.access != Access::Full {
            continue;
        }
        let input = Input::of(source);
        let same = |one: &&mut Recipient| {
            one.account == source.account && one.reader.identity() == source.reader.identity()
        };
        match found.iter_mut().find(same) {
            Some(one) => {
                one.online &= source.online;
                one.inputs.push(input);
            }
            None => found.push(Recipient {
                area,
                account: source.account.clone(),
                reader: source.reader.clone(),
                inputs: vec![input],
                online: source.online,
                key: String::new(),
                ticket: String::new(),
                temporary: sources.temporary,
                split: false,
            }),
        }
    }
    let names = sources.accounts(area);
    found.sort_by_key(|one| names.iter().position(|name| *name == one.account));
    let accounts: Vec<String> = found.iter().map(|one| one.account.clone()).collect();
    for one in &mut found {
        let inputs: Vec<_> = one
            .inputs
            .iter()
            .map(|input| (input.service, &input.version))
            .collect();
        one.key = key(&(area.name(), &one.account, one.reader.identity(), inputs));
        one.ticket = key(&(&one.key, &sources.grant, one.temporary));
        let same = accounts.iter().filter(|name| **name == one.account);
        one.split = same.count() > 1;
    }
    found
}

/// The recipient that this ticket names, while it still is what it was.
pub fn recipient(sources: &Sources, area: Area, ticket: &str) -> Option<Recipient> {
    recipients(sources, area)
        .into_iter()
        .find(|one| one.ticket == ticket)
}
