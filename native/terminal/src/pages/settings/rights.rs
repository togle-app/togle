//! What a paired device may do on a computer, in the words of the switches.
//! Every right belongs to one device and one computer, and a right that builds
//! on another one ends with it.
use togle_session::{Action, DeviceSetup, PairedHost, PairedPhone, WorkspaceView};

/// Something that a device may do or not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Right {
    /// Tasks and Chat together.
    Work,
    Chat,
    Terminal,
    Yolo,
    Geni,
    History,
    Checks,
    /// The setup of every background check that this computer offers.
    Services,
    View(WorkspaceView),
}

const SERVICES: [WorkspaceView; 3] = [
    WorkspaceView::InboxAgents,
    WorkspaceView::GithubAgents,
    WorkspaceView::CalendarAgents,
];

/// A device whose rights this computer keeps.
#[derive(Clone, Copy)]
pub enum Peer<'a> {
    Phone(&'a PairedPhone),
    Host(&'a PairedHost),
}

/// A right as a page shows it.
pub struct Switch {
    pub right: Right,
    pub title: &'static str,
    /// The name of the switch itself.
    pub label: &'static str,
    pub note: String,
    pub on: bool,
    /// Whether the other rights allow a change now.
    pub usable: bool,
}

/// The devices that this computer can give rights to. A server gets none.
pub fn guests(status: &DeviceSetup) -> impl Iterator<Item = Peer<'_>> {
    let hosts = status.hosts.iter().map(Peer::Host);
    let phones = status.phones.iter().map(Peer::Phone);
    phones.chain(hosts).filter(|peer| peer.has_rights(status))
}

impl<'a> Peer<'a> {
    pub fn all(status: &'a DeviceSetup) -> impl Iterator<Item = Self> {
        let hosts = status.hosts.iter().map(Self::Host);
        status.phones.iter().map(Self::Phone).chain(hosts)
    }

    pub fn id(&self) -> &'a str {
        match self {
            Self::Phone(peer) => &peer.device,
            Self::Host(peer) => &peer.device,
        }
    }

    pub fn name(&self) -> &'a str {
        match self {
            Self::Phone(peer) => &peer.name,
            Self::Host(peer) => &peer.name,
        }
    }

    pub fn phone(&self) -> bool {
        matches!(self, Self::Phone(_))
    }

    /// "Phone", "Server" or "Computer".
    pub fn role(&self) -> &'static str {
        match self {
            Self::Phone(_) => "Phone",
            Self::Host(host) if host.server => "Server",
            Self::Host(_) => "Computer",
        }
    }

    fn has_rights(&self, status: &DeviceSetup) -> bool {
        match self {
            Self::Phone(_) => true,
            Self::Host(host) => status.shared_project && !host.server,
        }
    }

    /// The access in a few words. Every paired device can read the shared
    /// sessions.
    pub fn summary(&self) -> &'static str {
        match (self.on(Right::Terminal), self.on(Right::Chat)) {
            (true, _) => "Chat, tasks and terminal input",
            (_, true) => "Chat, tasks and terminal viewing",
            _ => "Can read the shared sessions",
        }
    }

    fn view(&self, view: WorkspaceView) -> Option<bool> {
        use WorkspaceView::*;
        match self {
            Self::Phone(phone) => match view {
                Tasks => Some(phone.project_tasks),
                TaskChanges => Some(phone.task_changes),
                TaskCreation => phone.task_creation,
                ScheduleControl => phone.schedule_control,
                ScheduleCreation => phone.schedule_creation,
                Inbox => Some(phone.inbox),
                InboxChat => phone.inbox_chat,
                InboxAgents => phone.inbox_agents,
                GithubAgents => phone.github_agents,
                Calendar => Some(phone.calendar),
                CalendarAgents => phone.calendar_agents,
                BriefRequests => phone.brief_requests,
                CalendarChanges => phone.calendar_changes,
                AgentSetup => Some(phone.can_start_here),
                GroupChanges => None,
                AgentUsage => phone.agent_usage,
            },
            Self::Host(host) => {
                let grants = host.services;
                match view {
                    Tasks => host.project_tasks,
                    TaskChanges => host.project_tasks.map(|_| host.task_changes),
                    TaskCreation => host.task_creation,
                    ScheduleControl => grants.and_then(|grants| grants.schedule_control),
                    ScheduleCreation => grants.and_then(|grants| grants.schedule_creation),
                    Inbox => grants.map(|grants| grants.inbox),
                    InboxChat => grants.map(|grants| grants.discussion),
                    InboxAgents => grants.and_then(|grants| grants.inbox_agents),
                    GithubAgents => grants.and_then(|grants| grants.github_agents),
                    Calendar => grants.map(|grants| grants.calendar),
                    CalendarAgents => grants.and_then(|grants| grants.calendar_agents),
                    BriefRequests | CalendarChanges => None,
                    AgentSetup => host.chat_access.map(|_| host.can_start_here),
                    GroupChanges => host.group_changes,
                    AgentUsage => host.agent_usage,
                }
            }
        }
    }

    /// Whether the device has a right. Nothing when this computer can't give
    /// it to the device.
    fn right(&self, right: Right) -> Option<bool> {
        match (right, self) {
            (Right::Work, _) => {
                let tasks = self.view(WorkspaceView::Tasks)?;
                Some(self.right(Right::Chat)? && tasks)
            }
            (Right::Chat, Self::Phone(phone)) => Some(phone.chat),
            (Right::Chat, Self::Host(host)) => host.chat_access,
            (Right::Terminal, Self::Phone(phone)) => Some(phone.terminal),
            (Right::Terminal, Self::Host(host)) => host.terminal_access,
            (Right::Yolo, Self::Phone(phone)) => Some(phone.yolo),
            (Right::Geni, Self::Phone(phone)) => phone.geni,
            // The host says nothing about the history while Geni is off.
            (Right::History, Self::Phone(phone)) => match phone.geni? {
                true => phone.assistant_history,
                false => Some(false),
            },
            (Right::Checks, Self::Phone(phone)) => phone.task_checks,
            (Right::Yolo | Right::Geni | Right::History | Right::Checks, Self::Host(_)) => None,
            (Right::Services, _) => {
                let offered: Vec<_> = SERVICES
                    .into_iter()
                    .filter(|view| self.view(*view).is_some())
                    .collect();
                let usable = offered
                    .iter()
                    .filter(|view| self.ready(Right::View(**view)));
                let mut usable = usable.peekable();
                (!offered.is_empty()).then(|| {
                    usable.peek().is_some() && usable.all(|view| self.view(*view) == Some(true))
                })
            }
            (Right::View(view), _) => self.view(view),
        }
    }

    fn on(&self, right: Right) -> bool {
        self.right(right) == Some(true)
    }

    /// Whether the device has everything that this right builds on.
    fn ready(&self, right: Right) -> bool {
        use WorkspaceView::*;
        let has = |view| self.view(view) == Some(true);
        // A phone works on tasks on its own only where it may type as well.
        let types = || !self.phone() || self.on(Right::Terminal);
        match right {
            Right::Terminal => self.on(Right::Chat),
            Right::Yolo => self.on(Right::Terminal),
            Right::History => self.on(Right::Geni),
            Right::Checks => self.on(Right::Geni) && self.on(Right::Work) && types(),
            Right::Services => has(Inbox) || has(Calendar),
            Right::Work | Right::Chat | Right::Geni => true,
            Right::View(view) => match view {
                TaskChanges => has(Tasks),
                ScheduleControl => has(Tasks) && types(),
                TaskCreation => {
                    let types = !self.phone() || self.on(Right::Chat) && self.on(Right::Terminal);
                    has(Tasks) && has(AgentSetup) && types
                }
                ScheduleCreation => has(ScheduleControl),
                InboxChat | InboxAgents | GithubAgents => has(Inbox),
                CalendarAgents | BriefRequests | CalendarChanges => has(Calendar),
                GroupChanges => has(AgentSetup),
                Tasks | Inbox | Calendar | AgentSetup | AgentUsage => true,
            },
        }
    }

    /// What the host has to do so that the device has a right, or no longer.
    pub fn change(&self, right: Right, on: bool) -> Vec<Action> {
        let device = self.id().to_owned();
        let enabled = on;
        let view = |view| Action::SetDeviceWorkspace {
            device: device.clone(),
            view,
            enabled,
        };
        match right {
            Right::Work => {
                let mut actions = Vec::new();
                if self.on(Right::Chat) != on {
                    actions.extend(self.change(Right::Chat, on));
                }
                if self.on(Right::View(WorkspaceView::Tasks)) != on {
                    actions.push(view(WorkspaceView::Tasks));
                }
                actions
            }
            Right::Chat => vec![Action::SetDeviceChat { device, enabled }],
            Right::Terminal => {
                // What needed the typing of a phone ends with it.
                let ends = self.phone() && !on;
                let mut actions = Vec::new();
                if ends && self.on(Right::Checks) {
                    actions.push(Action::SetDeviceChecks {
                        device: device.clone(),
                        enabled,
                    });
                }
                if ends && self.on(Right::View(WorkspaceView::ScheduleControl)) {
                    actions.push(view(WorkspaceView::ScheduleControl));
                }
                actions.push(Action::SetDeviceTerminal { device, enabled });
                actions
            }
            Right::Yolo => vec![Action::SetDeviceYolo { device, enabled }],
            Right::Geni => vec![Action::SetDeviceGeni { device, enabled }],
            Right::History => vec![Action::SetDeviceGeniHistory { device, enabled }],
            Right::Checks => {
                let mut actions = Vec::new();
                let setup = Right::View(WorkspaceView::AgentSetup);
                if on && !self.on(setup) {
                    actions.push(view(WorkspaceView::AgentSetup));
                }
                actions.push(Action::SetDeviceChecks { device, enabled });
                actions
            }
            Right::Services => SERVICES
                .into_iter()
                .filter(|own| self.view(*own).is_some_and(|now| now != on))
                .filter(|own| !on || self.ready(Right::View(*own)))
                .map(view)
                .collect(),
            Right::View(own) => vec![view(own)],
        }
    }

    /// What someone reads before the device gets this right.
    pub fn review(&self, right: Right) -> Option<(String, &'static str)> {
        let name = self.name();
        Some(match right {
            Right::Geni => (
                format!(
                    "{name} can use this computer’s selected Codex subscription or API model. Questions use its allowance. This phone can read and change assistant preferences and habits."
                ),
                "Allow access",
            ),
            Right::History => (
                format!(
                    "{name} can read, add to and clear the selected account’s saved Ask Geni conversation. This includes questions and answers from this computer and other approved phones."
                ),
                "Share Ask Geni history",
            ),
            Right::Checks => {
                let mut words = format!(
                    "{name} can read unassigned desktop task titles and notes, see agent availability, and start or queue selected tasks in this project. Runs can use your agent plan."
                );
                if !self.on(Right::View(WorkspaceView::AgentSetup)) {
                    words.push_str(" It can also set up agents and start sessions.");
                }
                (words, "Allow automatic tasks")
            }
            Right::View(WorkspaceView::CalendarChanges) => (
                format!(
                    "{name} can see the calendars connected on this computer, and send or change invitations after someone reviews them on the phone."
                ),
                "Allow reviewed changes",
            ),
            _ => return None,
        })
    }

    /// The switches of the device on this computer, and the finer ones that
    /// few people need.
    pub fn switches(&self, computer: &str) -> [Vec<Switch>; 2] {
        use WorkspaceView::*;
        let phone = self.phone();
        let named =
            |on_phone: &'static str, here: &'static str| if phone { on_phone } else { here };
        let geni = format!("Use Geni on {computer}.");
        let usual: [(Right, &'static str, &str); 14] = [
            (Right::Geni, "Allow Geni on phone", &geni),
            (
                Right::History,
                "Share Ask Geni history",
                "Read, add to and clear saved chat. When off, keep the last six exchanges for 20 minutes.",
            ),
            (
                Right::Work,
                "Share tasks and chat",
                "Includes viewing the terminal and its output.",
            ),
            (
                Right::Terminal,
                named("Allow phone terminal input", "Allow terminal input"),
                "Type from either device. Drafts stay on each device.",
            ),
            (
                Right::Checks,
                "Allow automatic tasks",
                "Let Geni work through tasks you request from this phone.",
            ),
            (
                Right::View(ScheduleControl),
                "Allow scheduled jobs",
                "Review jobs and control runs on this computer.",
            ),
            (
                Right::View(Inbox),
                named("Share Inbox with phone", "Share Inbox"),
                "Email, Slack and Jira summaries from this computer.",
            ),
            (
                Right::View(InboxChat),
                "Allow Inbox conversations",
                "Read threads, use drafts and review replies.",
            ),
            (
                Right::View(Calendar),
                named("Share Calendar with phone", "Share Calendar"),
                "Events and shared recaps from this computer.",
            ),
            (
                Right::View(BriefRequests),
                "Allow brief requests",
                "New briefs stay private until the owner shares them.",
            ),
            (
                Right::View(CalendarChanges),
                "Share connected calendars and allow reviewed changes",
                "Invitations send only after someone reviews them on the phone.",
            ),
            (
                Right::Services,
                "Allow background check setup",
                "Review one-time or recurring reads of shared services.",
            ),
            (
                Right::View(AgentUsage),
                "Share agent usage",
                "Show token counts and allowance from this computer.",
            ),
            (
                Right::Yolo,
                "Allow YOLO on phone",
                "Allow the phone to request skipping agent confirmations.",
            ),
        ];
        let finer: [(Right, &'static str, &str); 10] = [
            (
                Right::Chat,
                "Reply in Chat",
                "Send replies, stop a turn, decide approvals and watch terminals.",
            ),
            (
                Right::View(Tasks),
                "Share project tasks",
                "Read the tasks of the shared project.",
            ),
            (
                Right::View(TaskChanges),
                "Change shared tasks",
                "Rename, complete and reopen them.",
            ),
            (
                Right::View(AgentSetup),
                "Set up agents",
                "See the installed agents, add accounts and start sessions.",
            ),
            (
                Right::View(TaskCreation),
                "Add tasks with a new agent",
                "Also adds to-dos. A new agent’s first request becomes a shared task.",
            ),
            (
                Right::View(ScheduleCreation),
                "Schedule new tasks",
                "Choose from the agents here and see what their plans have left.",
            ),
            (
                Right::View(GroupChanges),
                "Change groups",
                "Move agents and start tasks in shared subfolders.",
            ),
            (
                Right::View(InboxAgents),
                "Set up Email, Slack and Jira checks",
                "Uses the Codex profiles here. Turning it off pauses these checks.",
            ),
            (
                Right::View(GithubAgents),
                "Set up GitHub checks",
                "Uses the Codex profiles here. Turning it off pauses these checks.",
            ),
            (
                Right::View(CalendarAgents),
                "Set up calendar checks",
                "Uses the Codex profiles here. Turning it off pauses these checks.",
            ),
        ];
        let listed = |rows: &[(Right, &'static str, &str)]| {
            let rows = rows.iter();
            rows.filter_map(|(right, title, note)| self.switch(*right, title, note))
                .collect()
        };
        [listed(&usual), listed(&finer)]
    }

    fn switch(&self, right: Right, title: &'static str, note: &str) -> Option<Switch> {
        let on = self.right(right)?;
        // Setting up agents always includes the briefs.
        let included = right == Right::View(WorkspaceView::BriefRequests)
            && !on
            && self.ready(right)
            && self.on(Right::View(WorkspaceView::AgentSetup));
        let note = if included {
            "Included in Set up agents."
        } else {
            note
        };
        Some(Switch {
            right,
            title,
            label: match right {
                Right::Work if self.phone() => "Share tasks with phone",
                _ => title,
            },
            note: note.to_owned(),
            on: on || included,
            usable: !included && (on || self.ready(right)),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn phone(change: impl FnOnce(&mut PairedPhone)) -> PairedPhone {
        let mut phone: PairedPhone = serde_json::from_value(serde_json::json!({
            "device": "pixel", "name": "Pixel 9", "chat": false, "geni": false,
            "inbox_chat": false, "inbox_agents": false, "github_agents": false,
            "calendar_agents": false, "agent_usage": false, "task_checks": false,
            "schedule_control": false, "schedule_creation": false, "brief_requests": false,
        }))
        .unwrap();
        change(&mut phone);
        phone
    }

    #[test]
    fn a_right_waits_for_the_ones_that_it_builds_on() {
        let bare = phone(|_| {});
        let bare = Peer::Phone(&bare);
        let waits = [
            Right::Terminal,
            Right::Yolo,
            Right::History,
            Right::Checks,
            Right::Services,
            Right::View(WorkspaceView::InboxChat),
            Right::View(WorkspaceView::BriefRequests),
            Right::View(WorkspaceView::ScheduleControl),
        ];
        assert!(waits.iter().all(|right| !bare.ready(*right)));
        assert_eq!(bare.right(Right::History), Some(false));
        let shares = phone(|phone| {
            (phone.chat, phone.project_tasks, phone.geni) = (true, true, Some(true));
            (phone.inbox, phone.calendar, phone.terminal) = (true, true, true);
        });
        let shares = Peer::Phone(&shares);
        assert!(waits.iter().all(|right| shares.ready(*right)));
        // An older host doesn't know a history of its own.
        assert_eq!(shares.right(Right::History), None);
    }

    #[test]
    fn one_switch_can_stand_for_several_rights() {
        let half = phone(|phone| (phone.chat, phone.inbox) = (true, true));
        let half = Peer::Phone(&half);
        assert!(!half.on(Right::Work));
        let on = half.change(Right::Work, true);
        assert!(matches!(
            on.as_slice(),
            [Action::SetDeviceWorkspace {
                view: WorkspaceView::Tasks,
                enabled: true,
                ..
            }]
        ));
        let off = half.change(Right::Work, false);
        assert!(matches!(
            off.as_slice(),
            [Action::SetDeviceChat { enabled: false, .. }]
        ));
        // The calendar isn't shared, so only the two checks of the Inbox start.
        let services = half.change(Right::Services, true);
        assert_eq!(services.len(), 2);
        assert!(!half.on(Right::Services));
        let set = phone(|phone| {
            phone.inbox = true;
            (phone.inbox_agents, phone.github_agents) = (Some(true), Some(true));
        });
        assert!(Peer::Phone(&set).on(Right::Services));
        assert_eq!(Peer::Phone(&set).change(Right::Services, false).len(), 2);
    }

    #[test]
    fn checks_of_the_todo_bring_the_setup_of_agents_along() {
        let ready = phone(|phone| {
            (phone.chat, phone.project_tasks, phone.geni) = (true, true, Some(true));
        });
        let ready = Peer::Phone(&ready);
        let words = ready.review(Right::Checks).unwrap().0;
        assert!(
            words.contains("start or queue selected tasks") && words.contains("start sessions")
        );
        let actions = ready.change(Right::Checks, true);
        assert!(matches!(
            actions.as_slice(),
            [
                Action::SetDeviceWorkspace {
                    view: WorkspaceView::AgentSetup,
                    enabled: true,
                    ..
                },
                Action::SetDeviceChecks { enabled: true, .. }
            ]
        ));
        assert_eq!(ready.change(Right::Checks, false).len(), 1);
    }

    #[test]
    fn what_a_phone_does_on_its_own_needs_its_typing() {
        use WorkspaceView::ScheduleControl;
        let types = phone(|phone| {
            (phone.chat, phone.terminal, phone.project_tasks) = (true, true, true);
            (phone.geni, phone.task_checks) = (Some(true), Some(true));
            phone.schedule_control = Some(true);
        });
        let off = Peer::Phone(&types).change(Right::Terminal, false);
        assert!(matches!(
            off.as_slice(),
            [
                Action::SetDeviceChecks { enabled: false, .. },
                Action::SetDeviceWorkspace {
                    view: ScheduleControl,
                    enabled: false,
                    ..
                },
                Action::SetDeviceTerminal { enabled: false, .. },
            ]
        ));
        assert_eq!(Peer::Phone(&types).change(Right::Terminal, true).len(), 1);
        let reads = phone(|phone| {
            (phone.chat, phone.project_tasks, phone.geni) = (true, true, Some(true));
        });
        let reads = Peer::Phone(&reads);
        assert!(!reads.ready(Right::Checks));
        assert!(!reads.ready(Right::View(ScheduleControl)));
    }

    #[test]
    fn a_page_shows_what_a_phone_has_and_what_it_could_get() {
        let phone = phone(|phone| {
            (phone.chat, phone.project_tasks, phone.calendar) = (true, true, true);
            phone.can_start_here = true;
        });
        let [usual, finer] = Peer::Phone(&phone).switches("Studio PC");
        let of = |right| usual.iter().find(|one| one.right == right);
        let work = of(Right::Work).unwrap();
        assert_eq!((work.on, work.label), (true, "Share tasks with phone"));
        assert_eq!(of(Right::Geni).unwrap().note, "Use Geni on Studio PC.");
        let terminal = of(Right::Terminal).unwrap();
        assert!(!terminal.on && terminal.usable);
        // It needs the typing first.
        let yolo = of(Right::Yolo).unwrap();
        assert!(!yolo.on && !yolo.usable);
        // Setting up agents brings the briefs along.
        let briefs = of(Right::View(WorkspaceView::BriefRequests)).unwrap();
        assert!(briefs.on && !briefs.usable);
        // A host that can't give a right doesn't show it.
        assert!(of(Right::View(WorkspaceView::CalendarChanges)).is_none());
        assert!(finer.iter().any(|one| one.title == "Set up agents"));
    }

    #[test]
    fn a_server_gets_no_rights_here() {
        let host = |device: &str, server: bool| -> PairedHost {
            serde_json::from_value(serde_json::json!({
                "device": device, "name": device, "server": server, "chat_access": false,
                "terminal_access": false,
            }))
            .unwrap()
        };
        let mut status = DeviceSetup {
            hosts: vec![host("office", false), host("vega", true)],
            ..Default::default()
        };
        assert_eq!(guests(&status).count(), 0);
        status.shared_project = true;
        let names: Vec<_> = guests(&status).map(|peer| peer.name()).collect();
        assert_eq!(names, ["office"]);
        assert_eq!(Peer::all(&status).count(), 2);
    }
}
