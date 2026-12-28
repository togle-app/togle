//! The people, tasks, letters and agents of the design, as a host reports
//! them. The times follow the clock of this computer.
use serde_json::{Value, json};
use togle_session::VERSION;

const HOUR: i64 = 3600;

pub struct Work {
    pub now: i64,
    /// What someone answered, so that the agent goes on.
    pub answered: bool,
    /// No session exists yet.
    pub bare: bool,
    /// What the made-up host keeps of meetings.
    pub calendar: super::calendar::State,
    pub changes: super::tasks::Changes,
    /// Files that it started without.
    pub damaged: Vec<togle_session::DamagedFile>,
    pub earlier: super::earlier::State,
    /// Nobody reaches it, as while an update starts another host.
    pub gone: bool,
    pub geni: super::geni::State,
    /// The plans that someone started.
    pub plans: Vec<togle_session::plans::Plan>,
    /// Finished ones that its list has no more, the newest first.
    pub past_plans: Vec<togle_session::plans::Plan>,
    /// The plan of the Togle account.
    pub plan: super::plans::State,
    pub ports: super::ports::State,
    pub far_shells: super::far_shells::State,
    pub settings: super::settings::State,
    pub starts: super::starts::State,
    pub team: super::team::State,
    pub tree: super::tree::State,
    pub inbox: super::inbox::State,
    pub notices: super::notices::State,
    pub profiles: super::profiles::State,
    pub watch: super::watch::State,
    /// How long it looks through its journals for the lists that need them.
    /// Like the real host, it only answers what is `BESIDE` in the meantime.
    pub scan: std::time::Duration,
    /// An agent opened the window. The host refuses what the real one would.
    pub looks_only: bool,
    /// The host that runs is the one from before an update.
    pub older_host: bool,
    /// What someone typed into the terminal of another computer.
    pub typed: String,
    /// It did not send its screen since then.
    pub echoes: bool,
    pub yolo_available: bool,
    /// The size of Codex's editor in the question tour.
    pub question_terminal: Option<(usize, usize)>,
}

pub fn reply(name: &str, data: Value) -> Option<Value> {
    Some(json!({"result": name, "data": data}))
}

fn profile(provider: &str, name: &str) -> Value {
    json!({"provider": provider, "id": format!("{provider}-{}", name.to_lowercase()), "name": name})
}

impl Work {
    pub fn new() -> Self {
        let now = chrono::Utc::now().timestamp();
        Self {
            now,
            answered: false,
            bare: false,
            calendar: Default::default(),
            changes: Default::default(),
            damaged: Vec::new(),
            earlier: Default::default(),
            gone: false,
            geni: super::geni::State::default(),
            plans: Vec::new(),
            past_plans: Vec::new(),
            plan: Default::default(),
            ports: Default::default(),
            far_shells: Default::default(),
            settings: super::settings::State::default(),
            starts: Default::default(),
            team: super::team::State::default(),
            tree: Default::default(),
            inbox: super::inbox::State::default(),
            notices: Default::default(),
            profiles: Default::default(),
            watch: Default::default(),
            scan: Default::default(),
            looks_only: false,
            older_host: false,
            typed: String::new(),
            echoes: false,
            yolo_available: false,
            question_terminal: None,
        }
    }

    pub fn answer(&mut self, name: &str, action: &Value) -> Option<Value> {
        if self.looks_only {
            let action = serde_json::from_value(action.clone()).unwrap();
            if !togle_native_host::an_agent_may(&action) {
                return reply("error", super::looks::REFUSED.into());
            }
        }
        if let Some((cols, rows)) = self.question_terminal {
            match name {
                "attach_agent" => return reply("acquired", json!({"next_input": 0})),
                "resize" => {
                    self.question_terminal = Some((
                        action["cols"].as_u64()? as usize,
                        action["rows"].as_u64()? as usize,
                    ));
                    return Some(json!({"result":"ok"}));
                }
                "screen" => {
                    let revision = cols * 1000 + rows;
                    let frame = (action["revision"] != revision).then(|| {
                        let mut lines = vec![""; rows];
                        let work = rows.saturating_sub(6);
                        lines[work] = "  Reviewing changes";
                        lines[rows - 1] = "  > ";
                        drawn(&lines, cols, &[work, rows - 1])
                    });
                    return reply(
                        "screen",
                        json!({
                            "revision":revision, "frame":frame, "exit_code":null, "history_rows":0,
                            "kept":0, "view":{"pastes":true,"wheel":"mouse"},
                        }),
                    );
                }
                _ => {}
            }
        }
        let areas = [
            // Its tour gives the agent shells.
            super::ports::answer,
            super::far_shells::answer,
            super::earlier::answer,
            super::starts::answer,
            // It answers only with the devices and checks that its tour set.
            super::settings::answer,
            super::plans::answer,
            super::watch::answer,
            // It takes over a chat of its own steps before others answer it.
            super::team::answer,
            super::notices::answer,
            super::profiles::answer,
            super::frame::answer,
            super::goals::answer,
            super::tree::answer,
            super::automation::answer,
            super::tasks::answer,
            super::inbox::answer,
            super::calendar::answer,
            super::geni::answer,
            super::accounts::answer,
            super::busy::answer,
        ];
        let own = areas.iter().find_map(|area| area(self, name, action));
        if own.is_some() {
            return own;
        }
        let now = self.now;
        match name {
            "screen" => {
                // Send one stable picture, then empty revisions like a quiet terminal.
                let frame = action["revision"]
                    .as_u64()
                    .is_none_or(|revision| revision != 1)
                    .then(|| {
                        let rows = [
                            "",
                            "  Storefront",
                            "",
                            "  Check the CSV export.",
                            "",
                            "  Welcome screen has no failing checks.",
                            "",
                            "  > ",
                        ];
                        drawn(&rows, 64, &[1, 7])
                    });
                reply(
                    "screen",
                    json!({"revision":1,"frame":frame, "exit_code":null, "history_rows":0}),
                )
            }
            "host_info" => {
                let mut info = json!({
                    "revision": "tour", "protocol": VERSION, "store": 1, "staged": false,
                    "geni_setup": 2, "voice": false, "looks_only": self.looks_only,
                    "damaged": self.damaged,
                });
                for feature in [
                    "task_removal",
                    "automatic_tasks",
                    "task_accounts",
                    "inbox_handling",
                    "inbox_discussion",
                    "inbox_notes",
                    "meeting_followups",
                    "letter_suggestions",
                    "paired_project_tasks",
                    "paired_services",
                    "paired_schedules",
                    "service_agents",
                    "agent_usage",
                    "agent_states",
                    "agent_groups",
                    "linked_agent_tasks",
                    "hand_back",
                    "codex_async_questions",
                    "geni_cancel",
                    "geni_skills",
                    "geni_goals",
                    "geni_checks",
                    "geni_workspace",
                    "geni_work",
                    "geni_threads",
                    "chat_quotes",
                    "agent_directory",
                    "agent_start",
                    "saved_calls",
                    "meeting_planner",
                    "meeting_results",
                    "meeting_requests",
                    "meeting_reviews",
                    "take_over",
                    "plans",
                    "session_safe_updates",
                    "profile_choices",
                    "geni_control",
                    "sign_out",
                    "device_names",
                    "account_plan",
                    "geni_sessions",
                    "shell_output",
                ] {
                    info[feature] = json!(true);
                }
                info["account_agents"] = json!(!self.older_host);
                reply("host_info", info)
            }
            "seen_damage" => {
                self.damaged.clear();
                Some(json!({"result": "ok"}))
            }
            "local_setup" => reply(
                "local_setup",
                json!({
                    "agents": [
                        {"provider": "codex", "executable": "/fixture/codex"},
                        {"provider": "claude", "executable": "/fixture/claude"},
                    ],
                    "profiles": [
                        profile("codex", "Work"), profile("claude", "Work"),
                        profile("claude", "Personal"), profile("codex", "Personal"),
                    ],
                }),
            ),
            "agent_directory" => reply("agent_directory", json!({})),
            "list" => reply("sessions", self.sessions()),
            "tasks" => reply("tasks", self.tasks()),
            "task_suggestions" => reply("task_suggestions", json!([])),
            "letter_suggestions" => reply("letter_suggestions", json!([])),
            "agent_groups" => reply("agent_groups", json!({"version": 1})),
            "device_setup" => reply(
                "device_setup",
                json!({
                    "available": true, "name": "Studio PC", "busy": false,
                    "email": "alex@northstar.example", "paired": true, "membership_saved": true,
                    "notice": null,
                    "phones": [{
                        "device": "pixel", "name": "Pixel 9", "chat": true, "terminal": true,
                        "project_tasks": true, "task_changes": true,
                    }],
                    "hosts": [{
                        "device": "vega", "name": "VEGA", "server": true, "can_start_here": true,
                        "chat_access": true, "terminal_access": true, "project_tasks": true,
                        "task_changes": true, "project_task_scope": "work", "agent_usage": true,
                    }],
                    "manager": {"online": true, "invite": null},
                }),
            ),
            // The ticket tells what was asked.
            "start_device_read" => reply(
                "device_read_ticket",
                if action["task"].is_null() {
                    json!(1)
                } else {
                    json!(2)
                },
            ),
            "start_paired_project_tasks" => reply("device_read_ticket", json!(3)),
            "start_paired_agent_usage" => reply("device_read_ticket", json!(4)),
            "device_read" => match action["ticket"].as_u64() {
                Some(1) => reply(
                    "paired_sessions",
                    json!({
                        "sessions": [
                            shared("41", "claude", "Release notes", "working", now - 360),
                            shared("42", "codex", "Release checks", "working", now - HOUR),
                        ],
                        "can_setup": true, "can_usage": true, "geni_sessions": true,
                        "services": {"calendar": false},
                    }),
                ),
                Some(3) => reply(
                    "paired_project_tasks",
                    json!({
                        "device": "vega", "scope": "work",
                        "tasks": [
                            {"id": 71, "title": "Write the release notes", "done": false, "agents": ["41"]},
                            {"id": 72, "title": "Verify the Friday release", "done": false, "agents": ["42"]},
                        ],
                    }),
                ),
                Some(4) => reply(
                    "paired_agent_usage",
                    json!({"device": "vega", "report": null}),
                ),
                _ => None,
            },
            "agent_usage" => reply(
                "agent_usage",
                json!({
                    "pending": false, "unavailable": false, "partial": false, "checked_at": now,
                    "profiles": [],
                }),
            ),
            "scheduled_jobs" => reply("scheduled_jobs", self.jobs()),
            "service_reports" => reply("service_reports", self.reports(action["job"].as_u64()?)),
            "inbox_unread" => reply("inbox_unread", json!(3)),
            "meetings" => reply("meetings", json!([])),
            "meeting_sources" => reply("meeting_sources", json!([])),
            "planner" => match &action["command"] {
                Value::String(name) if name == "calendars" => reply(
                    "planner",
                    json!({"calendars": {"calendars": [], "events": []}}),
                ),
                _ => reply("planner", json!("done")),
            },
            "attention" => reply("attention", json!([])),
            "geni_connection" => reply(
                "geni_connection",
                json!({"available": false, "model": null}),
            ),
            "take_window_request" => reply("window_request", Value::Null),
            "codex_chat" => reply("chat", self.chat(action["session"].as_u64()?)),
            "codex_answer" => {
                self.answered = true;
                Some(json!({"result": "ok"}))
            }
            "release_microphone" => Some(json!({"result": "ok"})),
            _ => None,
        }
    }

    pub fn sessions(&self) -> Value {
        let now = self.now;
        let row = |id: u64, provider: &str, title: &str, ago: i64| {
            json!({
                "id": id, "pid": id + 1000, "folder": "/fixture/storefront", "label": title,
                "cli": profile(provider, "Work"), "updated_at": (now - ago) * 1000,
                "waiting": 0, "working": false,
            })
        };
        let mut web = row(12, "claude", "Welcome screen", 840);
        web["waiting"] = json!(u16::from(!self.answered));
        web["working"] = json!(self.answered);
        let shell = json!({
            "id": 13, "pid": 1013, "folder": "/fixture/experiments", "label": "Local shell",
            "updated_at": (now - 4000) * 1000,
        });
        if self.bare {
            return json!([]);
        }
        json!([row(11, "codex", "Storefront", 120), web, shell])
    }

    pub fn tasks(&self) -> Value {
        let now = self.now;
        let row = |id: u64, title: &str, notes: &str, sessions: &[u64], ago: i64| {
            json!({
                "id": id, "version": 1, "title": title, "notes": notes, "done": false,
                "updated_at": now - ago, "sessions": sessions,
            })
        };
        let mut done = row(5, "Update launch checklist", "", &[], 60);
        done["done"] = json!(true);
        json!([
            row(
                1,
                "Fix dates in CSV exports",
                "Use the customer’s local date in exported reports. Check Tokyo, Berlin and New York.",
                &[11],
                120
            ),
            row(
                2,
                "Review the welcome screen",
                "Review Sofia’s onboarding changes and suggest a clearer headline.",
                &[12],
                840
            ),
            row(
                3,
                "Check the checkout form",
                "Review the checkout form on a small screen and report any clipped labels.",
                &[],
                1920
            ),
            row(
                4,
                "Plan the weekend trip",
                "Compare train times, then check with Avery.",
                &[],
                HOUR
            ),
            done,
        ])
    }

    pub fn jobs(&self) -> Value {
        let now = self.now;
        let agent = |id: u64, service: &str, title: &str| {
            json!({
                "id": id, "version": 1, "enabled": true, "next_at": now + 900,
                "schedule": {
                    "title": title, "instructions": "", "profile": "codex-work",
                    "folder": "/fixture", "first_day": "2026-09-01", "time": "08:00",
                    "timezone": "Europe/Berlin", "repeat": "every30_minutes", "service": service,
                },
                "latest": {"id": id * 10, "at": now - 900, "state": "finished", "session": null, "notice": null},
            })
        };
        let mut check = agent(27, "email", "Summarize release changes");
        check["schedule"]["service"] = Value::Null;
        check["schedule"]["repeat"] = json!("weekdays");
        check["schedule"]["time"] = json!("16:30");
        let agents = [
            agent(21, "email", "Email · Work"),
            agent(22, "slack", "Slack · Work"),
            agent(23, "jira", "Jira · Work"),
            agent(24, "calendar", "Calendar · Work"),
            agent(25, "email", "Email · Personal"),
            agent(26, "calendar", "Calendar · Personal"),
            check,
        ];
        // A new computer has none of them.
        let count = if self.geni.fresh { 0 } else { agents.len() };
        json!({
            "jobs": agents[..count],
            "calendar_disconnect": true, "schedule_removal": true, "agent_removal": true,
            "ended": [], "today": "2026-09-15", "timezone": "Europe/Berlin", "limits": true,
        })
    }

    pub fn reports(&self, job: u64) -> Value {
        let now = self.now;
        let item = |title: &str, sender: &str, due: Option<&str>, next: &str, draft: &str| {
            json!({
                "title": title, "sender": sender, "due": due, "urgent": due.is_some(),
                "next": next, "draft": draft, "thread": format!("{job}-{title}"),
                "handled": false, "state_version": 1,
            })
        };
        let event = |title: &str, from: i64, minutes: i64| {
            json!({
                "remote": title, "title": title, "start": now + from * 60,
                "end": now + (from + minutes) * 60,
            })
        };
        let mut rows = match job {
            21 => json!({"kind": "inbox", "items": [
                item("Can we ship on Friday?", "Maya Chen", Some("3 PM"),
                    "Maya needs a release update before her 3 PM customer call.",
                    "Hi Maya, I’m checking the release results now. I’ll follow up before your call."),
                item("CSV export is off by one day", "Leo Santos", None,
                    "Leo found the wrong date on the Tokyo report. The linked task has a fix ready for review.",
                    "Thanks for catching this, Leo."),
            ]}),
            22 => json!({"kind": "inbox", "items": [
                item("Which screen goes in the demo?", "Sofia Reed", Some("noon"),
                    "Sofia needs a decision about the welcome screen before noon.",
                    "Please use the current screen for now."),
            ]}),
            23 => json!({"kind": "inbox", "items": [
                item("Check the mobile export layout", "Leo Santos", None,
                    "Leo wants the Android download button checked before closing WEB-218.",
                    "I’ll check the download button on a narrow Android screen."),
            ]}),
            25 => json!({"kind": "inbox", "items": [
                item("Dinner on Friday?", "Avery Lin", None,
                    "Avery is asking whether to reserve a table at Juniper at 7 PM on Friday.",
                    "Hi Avery, Friday at seven sounds great."),
            ]}),
            24 => json!({"kind": "calendar", "complete": true, "events": [
                event("Team standup", 15, 15), event("Storefront design review", 105, 45),
                event("Engineering sync", 345, 30),
            ]}),
            _ => json!({"kind": "calendar", "complete": true, "events": [
                event("Lunch with Avery", 195, 60),
            ]}),
        };
        if job == 21 && self.calendar.asks {
            rows["items"][0]["meeting"] = json!({
                "id": "ship-friday", "minutes": 30, "guests": ["maya.chen@northstar.example"],
                "agenda": "Agree on the release date.",
            });
        }
        json!([{"job": job, "updated_at": now - 900, "published_run": job * 10, "rows": rows}])
    }

    pub fn chat(&self, session: u64) -> Value {
        let mut chat = json!({
            "yolo": {"available": self.yolo_available, "enabled": false, "version": 7},
            "ready": true, "working": false, "disconnected": false, "pending": [],
            "notice": null, "draft": {"text": "", "version": 0}, "queued": [],
            "messages": [{
                "id": "a", "user": false,
                "text": "The fix is ready for review. I changed the export to use the report’s time zone and added a test for each city.",
            }],
        });
        if session == 11 && self.question_terminal.is_some() && !self.answered {
            chat["pending"] = json!([{
                "id": 7,
                "prompt": {
                    "kind": "questions",
                    "questions": [{
                        "id": json!(["request_user_input_async", "call_fixture", 0]).to_string(),
                        "text": "In the lower middle of the terminal, what do you want to click?",
                        "options": ["Click to focus, then type", "Drag to select terminal text",
                                    "Click a choice, question or button", "Click a file or link",
                                    "Move the cursor within my prompt"],
                        "free": true, "secret": false,
                    }],
                },
            }]);
        }
        if session == 12 && !self.answered {
            chat["pending"] = json!([{
                "id": 5,
                "prompt": {
                    "kind": "questions",
                    "questions": [{
                        "id": "who",
                        "text": "Should I focus on first-time visitors or people coming back to the app?",
                        "options": ["First-time visitors", "Returning users"],
                        "free": true, "secret": false,
                    }],
                },
            }]);
        }
        chat
    }
}

/// These rows on a screen, with the cursor behind the last one. Some rows
/// have the color of a prompt.
pub fn drawn(rows: &[&str], width: usize, bright: &[usize]) -> togle_session::Frame {
    use togle_session::{Cell, CellStyle, Frame, Rgb};
    let background = Rgb(15, 18, 23);
    let last = rows.last().map_or(0, |row| row.chars().count());
    let cursor = Some((last as u16, rows.len().saturating_sub(1) as u16));
    let rows = rows.iter().enumerate().map(|(row, text)| {
        let foreground = if bright.contains(&row) {
            Rgb(162, 178, 255)
        } else {
            Rgb(220, 225, 237)
        };
        let letters = text.chars().chain(std::iter::repeat(' ')).take(width);
        let cells = letters.map(|letter| Cell {
            style: CellStyle::default(),
            text: letter.to_string(),
            foreground,
            background,
            selected: false,
        });
        cells.collect()
    });
    Frame {
        rows: rows.collect(),
        background,
        cursor,
    }
}

fn shared(key: &str, agent: &str, title: &str, state: &str, at: i64) -> Value {
    json!({
        "key": key, "agent": agent, "profile_label": "Work", "updated_at": at * 1000,
        "waiting": false, "title": title, "folder": "/fixture/storefront", "state": state,
        "can_read": true, "can_send": true, "terminal": true, "mine": true,
    })
}
