//! The people, tasks, letters and agents of the design, as two paired computers
//! report them. The times follow the clock of this computer.
use crate::phone::{
    Operation, Update, attachment, chat_draft::Drafts, task_list::PersonalTasks, vault::Vault,
};
use anyhow::{Result, anyhow};
use serde_json::{Value, json};
use std::path::PathBuf;
use togle_native_reach::{DeviceAction, DeviceTasks};
use togle_native_terminal::ui::agenda::chrono::{DateTime, Local, Timelike};
use togle_session::group_reports::Page;

pub const HERE: &str = "studio-pc";
pub const SERVER: &str = "vega";
const HOUR: i64 = 3600;

/// How far someone came with this phone.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Stage {
    SignedOut,
    Unpaired,
    /// The pass of this phone ran out, or its owner removed it.
    Ended,
    #[default]
    Ready,
}

pub struct Work {
    pub stage: Stage,
    /// Where the phone keeps its records.
    pub store: PathBuf,
    /// How often it was paired. Every time it gets a new key.
    pub pairings: usize,
    pub now: i64,
    /// What someone answered, so that the agent goes on.
    pub answered: bool,
    /// Its reply has bold words and code.
    pub formats: bool,
    /// The turn of the first agent is over, and a command of it still runs.
    pub left: bool,
    /// The tasks that the phone added, with the computer of each.
    pub added: Vec<(String, Value)>,
    /// The first computer lets this phone schedule there, as the server does.
    pub schedules: bool,
    /// What the first computer allows this phone, and whether it is there.
    pub access: super::settings::Access,
    /// The Inbox of the first computer.
    pub letters: super::inbox::Letters,
    /// The checks of its work email, which this phone set up.
    pub checks: super::checks::Kept,
    /// The goals that the made-up computer keeps.
    pub goals: Vec<Value>,
    /// The first computer has a Geni session.
    pub team: bool,
    /// The agents and folders of both computers, and what started there.
    pub starts: super::sessions::Starts,
    pub geni: super::geni::State,
    /// What Geni keeps on both computers, for the walks that ask it there.
    pub computers: Option<super::geni_computers::State>,
    /// Its lists are longer than one part.
    pub long: bool,
    /// It has a second one, which leads one agent of the first.
    pub second_team: bool,
    /// The computer with the meetings lets this phone send invitations, and
    /// one letter asks for a meeting.
    pub invites: bool,
    /// The meeting that the phone made, as it sent it.
    pub invited: Option<Value>,
    /// The phone may read the sessions, but not their terminals.
    pub no_terminals: bool,
    /// The agent of "Storefront" has two shells beside it.
    pub shells: bool,
    /// What that agent waits for.
    pub asks: Option<Value>,
    /// Every request, its kind first.
    pub asked: Vec<String>,
    pub unknown: Vec<String>,
}

impl Work {
    pub fn new(stage: Stage, store: PathBuf) -> Self {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        Self {
            stage,
            store,
            pairings: 1,
            now: now.unwrap().as_secs().try_into().unwrap(),
            answered: false,
            formats: false,
            left: false,
            added: Vec::new(),
            schedules: false,
            access: Default::default(),
            letters: Default::default(),
            checks: Default::default(),
            goals: Vec::new(),
            team: false,
            starts: Default::default(),
            geni: Default::default(),
            computers: None,
            long: false,
            second_team: false,
            invites: false,
            invited: None,
            no_terminals: false,
            shells: false,
            asks: None,
            asked: Vec::new(),
            unknown: Vec::new(),
        }
    }

    pub fn answer(&mut self, operation: Operation) -> Result<Update> {
        let line = describe(&operation);
        self.asked.push(line.clone());
        // Each area comes before the answers that all of them share.
        let mut operation = operation;
        for area in [
            super::earlier::answer,
            super::first_use::answer,
            super::today::answer,
            super::tasks::answer,
            super::checks::answer,
            super::sessions::answer,
            super::inbox::answer,
            super::calendar::answer,
            super::team::answer,
            super::geni::answer,
            super::settings::answer,
        ] {
            operation = match area(self, operation) {
                Ok(update) => return update,
                Err(operation) => *operation,
            };
        }
        match operation {
            Operation::Status => Ok(self.status()),
            Operation::Sessions(host) => {
                let report = self.sessions(&host)?;
                Ok(Update::Sessions(host, report))
            }
            Operation::Project(host, page) => {
                let sessions = self.sessions(&host)?;
                let report = match page {
                    Page::Inbox if self.letters.withheld => None,
                    Page::Inbox => Some(json!({"page": "inbox", "data": self.inbox(&host)})),
                    Page::Meetings => {
                        Some(json!({"page": "meetings", "data": self.calendar(&host)}))
                    }
                };
                let report = report.map(read).transpose()?;
                Ok(Update::Project(host, page, sessions, report))
            }
            Operation::TaskFeed(host, ..) => {
                let sessions = self.sessions(&host)?;
                let tasks = read(self.tasks(&host))?;
                Ok(Update::TaskFeed(
                    host,
                    sessions,
                    Some(tasks),
                    Some(Vec::new()),
                ))
            }
            Operation::Act(
                _,
                _,
                _,
                DeviceAction::Choice { .. } | DeviceAction::Answer(_) | DeviceAction::Send { .. },
            ) => {
                self.answered = true;
                Ok(Update::Acted(None))
            }
            Operation::Act(..) => Ok(Update::Acted(None)),
            Operation::Chat(host, key) => {
                let chat = read(self.chat(&host, &key))?;
                Ok(Update::Chat(host, Box::new(chat)))
            }
            Operation::GeniDiscover(host) => {
                let reply = togle_session::DeviceGeniResult::Unavailable;
                Ok(Update::GeniDiscovery(host, reply))
            }
            _ => {
                if !self.unknown.contains(&line) {
                    self.unknown.push(line);
                }
                Err(anyhow!("Not part of this tour."))
            }
        }
    }

    pub fn status(&self) -> Update {
        let device = |id: &str, name: &str| (id.to_owned(), name.to_owned());
        let mut own = PersonalTasks::new("tour".into(), "alex".into());
        own.load(None);
        let account = "alex@northstar.example".to_owned();
        let (mut devices, mut computers) = (Vec::new(), Vec::new());
        if self.stage == Stage::Ready {
            devices = vec![device(HERE, "Studio PC"), device(SERVER, "VEGA")];
            computers = vec![device(HERE, "Studio PC")];
        }
        // The phone reads its own records as always.
        let ready = self.stage == Stage::Ready;
        let phone = format!("phone-{}", self.pairings);
        let scope = ready.then(|| ["alex".to_owned(), HERE.into(), phone]);
        let pictures = scope.as_ref();
        let pictures = pictures.map(|scope| attachment::Drafts::restore(&self.store, scope));
        let vault = Vault::new(self.store.clone());
        Update::Status {
            account: (self.stage != Stage::SignedOut).then_some(account),
            personal_tasks: Some(own),
            devices,
            computers,
            drafts: scope.map(|scope| Drafts::open(&vault, scope)),
            picture_drafts: pictures.map(Result::unwrap),
            membership_saved: matches!(self.stage, Stage::Ready | Stage::Ended),
            elsewhere: None,
            recovery_failed: false,
        }
    }

    pub fn sessions(&self, host: &str) -> Result<DeviceTasks> {
        let now = self.now;
        let row = |key: &str, agent: &str, title: &str, folder: &str, state: &str, ago: i64| {
            json!({
                "key": key, "agent": agent, "title": title, "folder": folder, "state": state,
                "nativeProfileLabel": "Work", "updatedAt": (now - ago) * 1000, "mine": true,
                "canRead": true, "canSend": true, "remoteTerminal": !self.no_terminals,
                "nativePanes": [],
                "nativeLinkedTask": true, "nativeOpenTask": true, "pending": [],
            })
        };
        let mut rows = if host == SERVER {
            json!([
                row(
                    "41",
                    "claude",
                    "Release notes",
                    "/home/alex/projects/storefront",
                    "working",
                    360
                ),
                row(
                    "42",
                    "codex",
                    "Release checks",
                    "/home/alex/projects/api-server",
                    "working",
                    HOUR
                ),
            ])
        } else {
            let state = if self.answered { "working" } else { "waiting" };
            let mut web = row(
                "12",
                "claude",
                "Welcome screen",
                "D:/Projects/web",
                state,
                840,
            );
            if !self.answered {
                web["pending"] = json!([{
                    "id": "5", "kind": "question",
                    "question": "Should I focus on first-time visitors or people coming back to the app?",
                    "choices": ["First-time visitors", "Returning users"],
                }]);
            }
            let mut shell = row(
                "13",
                "terminal",
                "Local shell",
                "D:/Projects/experiments",
                "idle",
                4000,
            );
            shell["nativeLinkedTask"] = json!(false);
            shell["nativeOpenTask"] = json!(false);
            shell["nativeProfileLabel"] = Value::Null;
            shell["canRead"] = json!(false);
            let mut store = row(
                "11",
                "codex",
                "Storefront",
                "D:/Projects/storefront",
                "idle",
                120,
            );
            if self.left {
                store["state"] = json!("watching");
            }
            if self.shells {
                let pane = |letter: &str| json!({"id": format!("pane/{}", letter.repeat(22))});
                store["nativePanes"] = json!([pane("a"), pane("b")]);
            }
            let mut rows = json!([store, web, shell]);
            if self.team
                && let Some(rows) = rows.as_array_mut()
            {
                let mut lead = row(
                    &super::team::LEAD.to_string(),
                    "codex",
                    "Friday release",
                    "D:/Projects/northstar",
                    "waiting",
                    60,
                );
                lead["pending"] = json!([super::team::command()]);
                lead["yolo"] = json!({"enabled": false, "token": "a".repeat(43)});
                rows.push(lead);
            }
            rows
        };
        // The server runs an older Togle, which does not tell the rights.
        let rights = (host == HERE).then(|| {
            json!({
                "device": "pixel", "name": "Pixel 9", "chat": true,
                "terminal": !self.access.withdrawn,
                "yolo": false, "project_tasks": true, "task_changes": true, "inbox": true,
                "inbox_chat": true, "calendar": !self.access.withdrawn, "brief_requests": false,
                "calendar_changes": self.invites, "agent_usage": true, "geni": true,
                "assistant_history": true, "task_checks": false, "schedule_control": true,
                "schedule_creation": self.schedules, "can_start_here": true,
            })
        });
        if let Some(rows) = rows.as_array_mut() {
            rows.extend(self.starts.rows(host, now));
        }
        read(json!({
            "nativeAccess": rights, "tasks": rows, "nativeProjectTasks": true,
            "nativeProjectInbox": host == HERE && !self.letters.withheld,
            "nativeOpenInbox": if host == HERE { json!(6) } else { Value::Null },
            "nativeProjectCalendar": host == HERE, "nativeAgentSetup": true,
        }))
    }

    pub fn tasks(&self, host: &str) -> Value {
        let row = |id: u64, title: &str, agents: &[&str], done: bool| {
            json!({
                "id": id, "title": title, "done": done, "agents": agents,
                "revision": {
                    "version": 1, "links": 1, "grant": "a".repeat(32), "can_rename": true,
                },
            })
        };
        if host == SERVER {
            return json!({"scheduled": [], "tasks": [
                row(71, "Write the release notes", &["41"], false),
                row(72, "Verify the Friday release", &["42"], false),
            ]});
        }
        let checks = json!({
            "title": "Summarize release changes", "enabled": true, "next": self.now + 26100,
            "state": "finished",
            "details": {
                "target": {"id": 27, "version": 1, "grant": "b".repeat(32)}, "time": "16:30",
                "repeat": "weekdays", "timezone": "Europe/Berlin", "history": [],
            },
        });
        json!({"scheduled": [checks], "tasks": [
            row(1, "Fix dates in CSV exports", &["11"], false),
            row(2, "Review the welcome screen", &["12"], false),
            row(3, "Check the checkout form", &[], false),
            row(4, "Plan the weekend trip", &[], false),
            row(5, "Update launch checklist", &[], true),
        ]})
    }

    pub fn inbox(&self, _host: &str) -> Value {
        let now = self.now;
        let item = |job: u64, index: usize, source: &str, title: &str, next: &str, urgent: bool| {
            let sender = match (job, index) {
                (21, 0) => "Maya Chen",
                (22, _) => "Sofia Reed",
                (25, _) => "Avery Lin",
                _ => "Leo Santos",
            };
            json!({
                "checked_at": now - 900, "handled": false, "title": title, "source": source,
                "next": next, "urgent": urgent, "sender": sender,
                "access": {"grant": self.letters.grant(), "target": {
                    "job": job, "version": 1, "update": {
                        "job": job, "checked_at": now - 900, "published_run": job, "index": index,
                        "version": 1,
                    },
                }},
            })
        };
        let check = |source: &str, service: &str| {
            json!({
                "source": source, "service": service, "state": "finished",
                "checked_at": now - 900, "enabled": true, "next_at": now + 900, "partial": false,
                "held": true,
            })
        };
        let mut jira = check("Jira · Work", "jira");
        jira["job"] = json!(super::checks::OTHER);
        let mut report = json!({
            "checks": [
                self.checks.row(now), check("Slack · Work", "slack"), jira,
                check("Email · Personal", "email"),
            ],
            "items": [
                item(21, 0, "Email · Work", "Can we ship on Friday?", "Maya needs a release update before her 3 PM customer call.", true),
                item(22, 0, "Slack · Work", "Which screen goes in the demo?", "Sofia needs a decision about the welcome screen before noon.", true),
                item(21, 1, "Email · Work", "CSV export is off by one day", "Leo found the wrong date on the Tokyo report. The linked task has a fix ready for review.", false),
                item(23, 0, "Jira · Work", "Check the mobile export layout", "Leo wants the Android download button checked before closing WEB-218.", false),
                item(25, 0, "Email · Personal", "Dinner on Friday?", "Avery is asking whether to reserve a table at Juniper at 7 PM on Friday.", false),
            ],
            "agents": self.checks.agents(&self.letters.grant()),
        });
        if let Some(source) = self.checks.github(now) {
            let checks = report["checks"].as_array_mut().expect("a list");
            checks.push(source);
        }
        if self.long {
            report["agents"] = json!([{
                "source": "Email · Work", "access": {
                    "grant": self.letters.grant(),
                    "target": {"job": 21, "version": 1, "update": null},
                },
            }]);
        }
        if self.invites {
            report["items"][0]["meeting"] = json!({
                "id": "ship", "minutes": 30, "agenda": "Agree on the release date.",
                "guests": ["maya.chen@northstar.example"],
            });
        }
        report
    }

    pub fn calendar(&self, _host: &str) -> Value {
        let now = self.now;
        // The calendar opens on today. Every meeting starts later on this day,
        // also shortly before midnight, when they move closer together.
        let time = DateTime::from_timestamp(now, 0).unwrap_or_default();
        let passed = time.with_timezone(&Local).num_seconds_from_midnight();
        let room = (86_400 - i64::from(passed)).min(400 * 60);
        let event = |title: &str, source: &str, from: i64, minutes: i64| {
            // Each account has a calendar of its own.
            let calendar = if source.ends_with("Personal") { 2 } else { 1 };
            json!({
                "key": title, "title": title, "source": source, "when": "Today",
                "start": now + from * room / 400, "minutes": minutes, "calendar": calendar,
            })
        };
        json!({
            "checks": [], "timezone": "Europe/Berlin", "today": "",
            "items": [
                event("Team standup", "Calendar · Work", 15, 15),
                event("Storefront design review", "Calendar · Work", 105, 45),
                event("Lunch with Avery", "Calendar · Personal", 195, 60),
                event("Engineering sync", "Calendar · Work", 345, 30),
            ],
        })
    }

    pub fn chat(&self, host: &str, key: &str) -> Value {
        let waits = host == HERE && key == "12" && !self.answered;
        let mut chat = json!({
            "task": key, "canSend": true, "state": if waits { "waiting" } else { "idle" },
            "native_terminal": true, "history_allowed": true, "pending": [],
            "activity": [
                {"kind": "you", "text": "Use the customer’s local date in exported reports."},
                {"kind": "agent", "text": "The fix is ready for review. I changed the export to use the report’s time zone and added a test for each city."},
            ],
        });
        if self.formats {
            chat["activity"][1]["text"] = json!(FORMATS);
        }
        if self.left && host == HERE && key == "11" {
            chat["state"] = json!("watching");
        }
        if self.team && host == HERE && key == super::team::LEAD.to_string() {
            chat["state"] = json!("waiting");
            chat["pending"] = json!([super::team::command()]);
        }
        if host == HERE
            && key == "11"
            && let Some(asks) = &self.asks
        {
            chat["state"] = json!("waiting");
            chat["pending"] = json!([asks]);
        }
        if waits {
            chat["pending"] = json!([{
                "id": "5", "kind": "question",
                "question": "Should I focus on first-time visitors or people coming back to the app?",
                "choices": ["First-time visitors", "Returning users"],
            }]);
        }
        chat
    }
}

/// A reply that needs more than plain words.
pub const FORMATS: &str = "The export now uses the **time zone of the report**, and `dates.rs` has a \
    test for each city. Open the two older reports again before you send the file.";

/// Says at once when a made-up report has a wrong form.
pub fn read<T: serde::de::DeserializeOwned>(value: Value) -> Result<T> {
    serde_json::from_value(value)
        .inspect_err(|error| println!("a wrong report: {error}"))
        .map_err(Into::into)
}

/// What a request is about, for the log of a tour.
fn describe(operation: &Operation) -> String {
    use Operation::*;
    match operation {
        Status => "status".into(),
        Code(_) => "code".into(),
        SignIn(..) => "sign in".into(),
        SignOut => "sign out".into(),
        Pair(_) => "pair".into(),
        Sessions(host) => format!("sessions {host}"),
        Project(host, Page::Inbox) => format!("project {host} inbox"),
        Project(host, Page::Meetings) => format!("project {host} meetings"),
        Inbox(host, request) => format!("inbox {host} {:?}", request.command),
        TaskFeed(host, suggested, _) => format!("task feed {host} {suggested}"),
        TaskChange(host, edit) => format!("task change {host} {}", changed(edit)),
        Agent(host, request) => format!(
            "agent {host} {}",
            serde_json::to_string(request).unwrap_or_default()
        ),
        Plans(host, command) => format!(
            "plans {host} {}",
            serde_json::to_string(command).unwrap_or_default()
        ),
        PlanSetup(host) => format!("plan setup {host}"),
        PrepareMeeting(host, meeting) => format!("prepare {host} {}", meeting.meeting),
        ChangeMeeting(host, change) => format!(
            "change meeting {host} {}",
            serde_json::to_string(change).unwrap_or_default()
        ),
        GeniDiscover(host) => format!("geni discover {host}"),
        Geni(host, request) => format!("geni {host} {}", serde_json::to_string(request).unwrap()),
        GeniPage(host, _) => format!("geni page {host}"),
        ServiceSetup(query) => format!(
            "service setup {} {}",
            query.host.id,
            serde_json::to_string(&query.request).unwrap_or_default()
        ),
        Chat(host, key) => format!("chat {host} {key}"),
        EarlierChat(host, key, _) => format!("earlier chat {host} {key}"),
        EarlierRuns(host, query) => format!("earlier runs {host} {}", query.target.id),
        Picture(request) => format!("picture {} {}", request.host, request.task),
        SendPicture(request) => format!("send picture {}", request.attempt.host),
        Act(host, key, _, action) => format!("act {host} {key} {}", acted(action)),
        Resume(host, _) => format!("resume {host}"),
        Invite(host, _) => format!("invite {host}"),
    }
}

fn changed(edit: &crate::phone::task_feeds::Edit) -> String {
    use crate::phone::task_feeds::Edit;
    match edit {
        Edit::Add(add) => format!("add {}", serde_json::to_string(add).unwrap_or_default()),
        Edit::Task(change) => format!("task {} {:?}", change.id, change.edit),
        Edit::Schedule(change) => {
            format!(
                "schedule {}",
                serde_json::to_string(change).unwrap_or_default()
            )
        }
        Edit::Create(create) => {
            format!(
                "create {}",
                serde_json::to_string(create).unwrap_or_default()
            )
        }
        Edit::Manage(_) => "manage".into(),
        Edit::Start { target, text } => format!("start {} {text}", target.profile),
    }
}

fn acted(action: &DeviceAction) -> String {
    match action {
        DeviceAction::Continue(_) => "continue".into(),
        DeviceAction::Send { text, .. } => format!("send {text}"),
        DeviceAction::Stop { .. } => "stop".into(),
        DeviceAction::SendQueued { .. } => "send queued".into(),
        DeviceAction::RemoveQueued { index, .. } => format!("remove queued {index}"),
        DeviceAction::Choice { request, index } => format!("choice {request} {index}"),
        DeviceAction::Answer(answer) => format!("answer {} {}", answer.request, answer.text),
        DeviceAction::Decide { request, allow, .. } => format!("decide {request} {allow}"),
        DeviceAction::Yolo { enabled, .. } => format!("yolo {enabled}"),
    }
}
