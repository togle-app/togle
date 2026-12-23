//! Geni's pages with invented data, on the desktop and on the phone.
use super::super::{Shot, Studio, blocks, theme};
use blocks::assistant::{
    AssistantSettings, Checks, Connections, Conversation, Goals, Models, PromptDraft, SettingsHost,
    SettingsLink, Skills,
    setup::{Host, Panel},
};
use blocks::{
    Answers, Density, Dialog, MenuItem, TaskStatus, YoloControl, YoloMode, dialog, menu,
    menu_divider, menu_heading,
    page::{ButtonStyle, Field, Select, Words, button},
};
use eframe::egui::{CentralPanel, Frame, Id, Margin, Ui};
use togle_session::{
    Provider, Service,
    assistant::Identity,
    checks::{CheckView, Frequency, Item, ItemRef, Worker},
    geni_workspace::Target,
    goals::{
        GoalCommand, GoalResult, GoalSession, GoalState, GoalTarget, GoalView, Handoff,
        SessionUpdate,
    },
    memory::{Area, Habit, Preference, View},
    models::{ModelOption, ModelView},
    service_agents::{Candidate, Report, Response, State},
    skills::{SkillResult, SkillRevision, SkillSummary},
};

const HOST: &str = "Studio PC";

struct Scene<'a> {
    /// The desktop picture, then the phone's.
    names: [&'static str; 2],
    heights: [f32; 2],
    presses: &'a [&'a str],
}

impl Scene<'_> {
    fn draw<S>(
        self,
        studio: &Studio,
        make: impl Fn() -> S,
        show: impl Fn(&mut S, &mut Ui, Density),
    ) {
        for (index, density) in [Density::Desktop, Density::Touch].into_iter().enumerate() {
            let phone = density == Density::Touch;
            let shot = Shot {
                name: self.names[index],
                size: [if phone { 411. } else { 700. }, self.heights[index]],
                scale: if phone { 2. } else { 1.5 },
                phone,
            };
            // Each theme starts from the same state.
            let state = std::cell::RefCell::new((None, make()));
            studio.press(shot, self.presses, |ctx| {
                let dark = ctx.style().visuals.dark_mode;
                let mut state = state.borrow_mut();
                if state.0 != Some(dark) {
                    *state = (Some(dark), make());
                }
                let margin = if phone {
                    Margin::ZERO
                } else {
                    Margin {
                        left: 16,
                        right: 8,
                        top: 14,
                        bottom: 0,
                    }
                };
                let fill = theme::palette(&ctx.style().visuals).surface;
                CentralPanel::default()
                    .frame(Frame::NONE.fill(fill).inner_margin(margin))
                    .show(ctx, |ui| show(&mut state.1, ui, density));
            });
        }
    }
}

pub fn draw(studio: &Studio) {
    settings(studio);
    skills(studio);
    models(studio);
    accounts(studio);
    checks(studio);
    goals(studio);
    setup(studio);
    questions(studio);
}

/// The AI accounts in Settings: the page, a new key, and a model for one kind of work.
fn accounts(studio: &Studio) {
    use togle_session::geni_connections::{Job, Models, Route, Row, Service, Source, State, View};
    let row = |source: Source, name: &str, service, model: Option<&str>, state| Row {
        source,
        name: name.into(),
        service,
        local: false,
        address: None,
        model: model.map(str::to_owned),
        state,
        default: name == "Work",
        spaces: Vec::new(),
    };
    let key = |id: &str| Source::Connection(id.into());
    let mut client = row(
        key("kimi"),
        "Client",
        Some(Service::Kimi),
        Some("kimi-k2"),
        State::KeyRefused,
    );
    client.spaces = vec!["Client project".into()];
    let mut own = row(
        key("local"),
        "Ollama",
        Some(Service::Other),
        Some("qwen3:14b"),
        State::Connected,
    );
    own.local = true;
    let profile = |id: &str| Source::Profile(id.into());
    let claude = Some(Service::Claude);
    let rows = vec![
        row(profile("work"), "Work", None, None, State::Connected),
        row(profile("home"), "Personal", None, None, State::SignedOut),
        row(
            key("claude"),
            "Claude",
            claude,
            Some("claude-haiku-5-5"),
            State::Connected,
        ),
        client,
        own,
    ];
    let routes = Job::ALL.map(|job| {
        let follows = matches!(job, Job::Replies | Job::Screenshots);
        let cheap = job == Job::Suggestions;
        Route {
            job,
            source: if cheap { key("local") } else { profile("work") },
            name: if cheap { "Ollama" } else { "Work" }.into(),
            model: cheap.then(|| "qwen3:14b".into()),
            chosen: None,
            usable: true,
            follows,
        }
    });
    let models = ["Claude Haiku 5.5", "Claude Sonnet 5.6", "Claude Opus 5.6"].map(|label| {
        let id = label.to_lowercase().replace([' ', '.'], "-");
        let label = label.into();
        ModelOption { id, label }
    });
    let view = View {
        at: "one".into(),
        rows,
        routes: routes.to_vec(),
        check: None,
        models: Some(Models {
            source: key("claude"),
            rows: models.to_vec(),
            loading: false,
            problem: None,
        }),
        space: None,
    };
    let make = || {
        let mut accounts = Connections::default();
        accounts.receive(view.clone());
        accounts.list();
        accounts
    };
    let scenes: [(&str, f32, &[&str]); 4] = [
        ("page-accounts", 620., &["Models by task"]),
        ("page-accounts-remove", 560., &["Manage Client", "Remove"]),
        ("page-accounts-key", 560., &["Add API key"]),
        (
            "page-accounts-model",
            560.,
            &["Models by task", "Replies & recaps", "Claude"],
        ),
    ];
    for (name, height, presses) in scenes {
        let shot = Shot {
            name,
            size: [460., height],
            scale: 1.5,
            phone: false,
        };
        let state = std::cell::RefCell::new((None, make()));
        studio.press(shot, presses, |ctx| {
            let dark = ctx.style().visuals.dark_mode;
            let mut state = state.borrow_mut();
            if state.0 != Some(dark) {
                *state = (Some(dark), make());
            }
            let fill = theme::palette(&ctx.style().visuals).surface;
            CentralPanel::default()
                .frame(Frame::NONE.fill(fill).inner_margin(16))
                .show(ctx, |ui| {
                    ui.heading("Accounts");
                    state.1.show(ui);
                });
        });
    }
}

fn identity() -> Identity {
    Identity {
        name: "Geni".into(),
        at: "one".into(),
    }
}

type Assistant = (AssistantSettings, Conversation, Skills);

fn assistant() -> Assistant {
    let mut settings = AssistantSettings::default();
    settings.refresh(Some(identity()));
    settings.memory.configure(true);
    let mut talk = Conversation::default();
    talk.answered("What is blocked?".into(), "Nothing.".into(), None);
    (settings, talk, Skills::default())
}

fn memory() -> View {
    let note = |id: &str, area, text: &str| Preference {
        id: id.into(),
        area,
        text: text.into(),
    };
    View {
        at: "m".into(),
        enabled: true,
        notes: vec![
            note(
                "1",
                Area::All,
                "Keep answers short and start with what needs me.",
            ),
            note(
                "2",
                Area::Agents,
                "Prefer the VPS for work that can run overnight.",
            ),
        ],
        habits: vec![
            Habit {
                id: "h1".into(),
                title: "Checks releases every morning".into(),
                detail: "Asked about the release 6 times before 10 AM".into(),
                count: 6,
                at: 0,
                muted: false,
            },
            Habit {
                id: "h2".into(),
                title: "Reviews pull requests after lunch".into(),
                detail: "Opened 4 reviews between 1 PM and 2 PM".into(),
                count: 4,
                at: 0,
                muted: true,
            },
        ],
        reviewable: vec!["h1".into()],
        suggestion: None,
    }
}

fn show_assistant(state: &mut Assistant, ui: &mut Ui, density: Density) {
    let (settings, talk, skills) = state;
    if settings.memory.take_request().is_some() {
        settings.receive_memory(memory(), skills);
    }
    let desktop = [
        SettingsLink::Connection,
        SettingsLink::Accounts,
        SettingsLink::Skills,
        SettingsLink::Calendars,
        SettingsLink::Devices,
    ];
    let phone = [SettingsLink::Skills, SettingsLink::Calendars];
    let host = SettingsHost {
        name: HOST,
        model: Some("GPT-5.6 Sol · Work"),
        state: "Connected",
        links: if density == Density::Touch {
            &phone
        } else {
            &desktop
        },
        notice: None,
    };
    settings.show(ui, density, true, host, talk);
}

fn settings(studio: &Studio) {
    let open = || {
        let mut state = assistant();
        state.0.open();
        state
    };
    Scene {
        names: ["page-settings", "page-settings-phone"],
        heights: [640., 760.],
        presses: &[],
    }
    .draw(studio, open, show_assistant);
    Scene {
        names: ["page-clear", "page-clear-phone"],
        heights: [720., 820.],
        presses: &["Clear this"],
    }
    .draw(studio, open, show_assistant);
    let remembered = || {
        let mut state = assistant();
        let opened = state.0.open_requested(&Target::Preferences, "/memory");
        assert!(opened.is_ok());
        state
    };
    Scene {
        names: ["page-memory", "page-memory-phone"],
        heights: [700., 900.],
        presses: &[],
    }
    .draw(studio, remembered, show_assistant);
    Scene {
        names: ["page-teach", "page-teach-phone"],
        heights: [460., 560.],
        presses: &["Teach Geni"],
    }
    .draw(studio, remembered, show_assistant);
}

fn catalog(filled: bool) -> Skills {
    let row = |id: &str, name: &str, summary: &str| SkillSummary {
        at: SkillRevision {
            id: id.into(),
            version: 1,
        },
        key: name.to_lowercase().replace(' ', "-"),
        name: name.into(),
        needs_input: false,
        favorite_rank: None,
        summary: summary.into(),
    };
    let mut skills = Skills::default();
    skills.configure(true);
    skills.open();
    skills.take_request();
    skills.receive(SkillResult::Catalog {
        skills: if filled {
            vec![
                row(
                    "1",
                    "Release status",
                    "Show me what is blocking the release and who needs an answer.",
                ),
                row(
                    "2",
                    "Morning review",
                    "Summarize what changed overnight in every session.",
                ),
            ]
        } else {
            Vec::new()
        },
    });
    skills
}

fn skills(studio: &Studio) {
    let show = |skills: &mut Skills, ui: &mut Ui, density| skills.show(ui, density, HOST);
    Scene {
        names: ["page-skills", "page-skills-phone"],
        heights: [320., 420.],
        presses: &[],
    }
    .draw(studio, || catalog(true), show);
    Scene {
        names: ["page-skills-empty", "page-skills-empty-phone"],
        heights: [240., 380.],
        presses: &[],
    }
    .draw(studio, || catalog(false), show);
    Scene {
        names: ["page-skill", "page-skill-phone"],
        heights: [460., 620.],
        presses: &["New skill"],
    }
    .draw(studio, || catalog(true), show);
}

fn models(studio: &Studio) {
    let open = || {
        let row = |id: &str, label: &str| ModelOption {
            id: id.into(),
            label: label.into(),
        };
        let mut models = Models::default();
        models.configure(true);
        models.open();
        models.take_request();
        models.receive(ModelView {
            at: "a".into(),
            selected: Some("gpt-5.6-sol".into()),
            automatic: "GPT-5.6 Sol".into(),
            rows: vec![
                row("gpt-5.6-sol", "GPT-5.6 Sol"),
                row("gpt-5.6-terra", "GPT-5.6 Terra"),
                row("gpt-5-mini", "GPT-5 mini"),
            ],
            loading: false,
            problem: None,
        });
        models
    };
    let show = |models: &mut Models, ui: &mut Ui, density| models.show(ui, density, HOST);
    Scene {
        names: ["page-models", "page-models-phone"],
        heights: [360., 480.],
        presses: &[],
    }
    .draw(studio, open, show);
}

fn check_view() -> CheckView {
    let item = |task: u64, text: &str| Item {
        at: ItemRef {
            task,
            stamp: task.to_string(),
        },
        text: text.into(),
    };
    let worker = |key: &str, name: &str, remaining| Worker {
        key: key.into(),
        name: name.into(),
        remaining,
        automatic: false,
    };
    CheckView {
        at: "c".into(),
        sender: Some("Roman".into()),
        frequency: Frequency::Daily,
        next: Some(1_798_020_000),
        note: "2 to-dos are ready for an agent.".into(),
        open: 4,
        queued: Vec::new(),
        starting: false,
        items: vec![
            item(1, "Fix the date export"),
            item(2, "Update the pricing page on small screens"),
            item(3, "Answer the invoice questions from accounting"),
        ],
        more: None,
        folder: Some("C:/work/storefront".into()),
        workers: vec![
            worker("a", "Codex · Work", Some(64)),
            worker("b", "Claude Code", None),
        ],
        reading_usage: false,
        meeting: false,
    }
}

fn checks(studio: &Studio) {
    let open = || {
        let mut checks = Checks::default();
        checks.open(None);
        checks
    };
    let show = |checks: &mut Checks, ui: &mut Ui, density| {
        if checks.take_request().is_some() {
            checks.receive(check_view());
        }
        checks.show(ui, density, HOST, None);
    };
    Scene {
        names: ["page-checks", "page-checks-phone"],
        heights: [640., 860.],
        presses: &[],
    }
    .draw(studio, open, show);
    Scene {
        names: ["page-checks-two", "page-checks-two-phone"],
        heights: [640., 1040.],
        presses: &["Fix the date export", "Update the pricing"],
    }
    .draw(studio, open, show);
}

fn session(
    id: u64,
    title: &str,
    agent: Provider,
    state: GoalState,
    host: Option<&str>,
) -> GoalSession {
    GoalSession {
        target: GoalTarget {
            host: host.map(str::to_owned),
            session: id,
            version: "1".into(),
        },
        title: title.into(),
        project: "storefront".into(),
        agent,
        state,
        review: None,
        can_send: state == GoalState::Idle,
    }
}

fn goal(active: bool) -> GoalView {
    let sessions = vec![
        session(
            1,
            "Invoice import",
            Provider::Claude,
            GoalState::Waiting,
            None,
        ),
        session(
            2,
            "Pricing page on small screens",
            Provider::Codex,
            GoalState::Working,
            None,
        ),
        session(3, "Release notes", Provider::Codex, GoalState::Idle, None),
        session(4, "Nightly checks", Provider::Claude, GoalState::Idle, None),
    ];
    GoalView {
        at: "g".into(),
        sender: Some("Roman".into()),
        title: active.then(|| "Ship release 1.8 on Thursday".into()),
        linked: if active {
            sessions[..3].iter().map(|row| row.target.clone()).collect()
        } else {
            Vec::new()
        },
        sessions,
        missing: 0,
        can_plan: true,
        computers: false,
        partial: false,
    }
}

/// Answers like a computer would.
fn answer(request: &GoalCommand, active: bool) -> GoalResult {
    let row = |index: usize, detail: Option<&str>| SessionUpdate {
        updated_at: 1_798_000_000,
        session: goal(true).sessions[index].clone(),
        detail: detail.map(str::to_owned),
        marks: None,
    };
    match request {
        GoalCommand::Updates => GoalResult::Updates {
            rows: vec![
                row(0, Some("Run the migration on staging?")),
                row(1, Some("Checking the date export on a narrow screen.")),
                row(2, Some("The draft is ready for review.")),
                row(3, None),
            ],
            partial: false,
        },
        GoalCommand::Plan { .. } => GoalResult::Started { ticket: "p".into() },
        GoalCommand::Poll { .. } => GoalResult::Planned {
            summary: "The migration question holds the release. The notes can be finished now."
                .into(),
            drafts: vec![Handoff {
                target: goal(true).sessions[2].target.clone(),
                text: "Finish the release notes with the export fix and the new pricing page."
                    .into(),
            }],
        },
        _ => GoalResult::View { view: goal(active) },
    }
}

fn goals(studio: &Studio) {
    let make = || {
        let mut goals = Goals::default();
        goals.configure(true);
        goals
    };
    let show = |active: bool| {
        move |goals: &mut Goals, ui: &mut Ui, density: Density| {
            if let Some(request) = goals.take_request(true) {
                goals.receive(answer(&request, active));
            }
            if goals.shown() {
                goals.show(ui, density, ("Geni", HOST));
            } else {
                ui.set_max_width(if density == Density::Touch {
                    383.
                } else {
                    352.
                });
                goals.home(ui, density, true);
            }
        }
    };
    Scene {
        names: ["page-goal-card", "page-goal-card-phone"],
        heights: [230., 330.],
        presses: &[],
    }
    .draw(studio, make, show(true));
    Scene {
        names: ["page-goal-edit", "page-goal-edit-phone"],
        heights: [560., 900.],
        presses: &["Edit goal"],
    }
    .draw(studio, make, show(true));
    let fresh = || {
        let mut goals = make();
        goals.open("Ship release 1.8 on Thursday");
        goals
    };
    Scene {
        names: ["page-goal-new", "page-goal-new-phone"],
        heights: [560., 900.],
        presses: &[],
    }
    .draw(studio, fresh, show(false));
    Scene {
        names: ["page-goal-sessions", "page-goal-sessions-phone"],
        heights: [360., 480.],
        presses: &["3 sessions"],
    }
    .draw(studio, make, show(true));
    Scene {
        names: ["page-goal-plan", "page-goal-plan-phone"],
        heights: [520., 760.],
        presses: &["Plan next steps"],
    }
    .draw(studio, make, show(true));
    let updates = || {
        let mut goals = make();
        goals.updates("");
        goals
    };
    Scene {
        names: ["page-updates", "page-updates-phone"],
        heights: [560., 760.],
        presses: &[],
    }
    .draw(studio, updates, show(true));
}

fn hosts() -> Vec<Host> {
    let host = |id: &str, name: &str, server| Host {
        id: id.into(),
        name: name.into(),
        server,
        scope: "C:/work/storefront".into(),
    };
    vec![host("vps", "TSOL", true), host("pc", HOST, false)]
}

fn report(service: Service) -> Response {
    let worker = |n: u8, name: &str, remaining, ready, state| Candidate {
        key: format!("{n:064x}"),
        offer: format!("{:064x}", u64::from(n) + 100),
        name: name.into(),
        remaining,
        ready,
        state,
    };
    Response::Options(Report {
        service,
        issued: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(1, |now| now.as_secs() as i64),
        folder: "/srv/storefront".into(),
        timezone: "Europe/Lisbon".into(),
        reading: false,
        choices: vec![
            worker(1, "Codex · Work", Some(64), true, State::Available),
            worker(2, "Claude Code", Some(31), true, State::Available),
        ],
    })
}

fn setup(studio: &Studio) {
    let show = |panel: &mut Panel, ui: &mut Ui, density| {
        panel.roster(hosts());
        if let Some(query) = panel.show(ui, density, "pc", true, true) {
            let answer = report(query.request.service);
            panel.receive(&query, Some(answer));
        }
    };
    let email = || {
        let mut panel = Panel::default();
        panel.open(Service::Email, "Set up an email agent");
        panel
    };
    Scene {
        names: ["page-setup", "page-setup-phone"],
        heights: [520., 760.],
        presses: &[],
    }
    .draw(studio, email, show);
    Scene {
        names: ["page-setup-choose", "page-setup-choose-phone"],
        heights: [620., 860.],
        presses: &["Claude Code"],
    }
    .draw(studio, email, show);
    let guide = || {
        let mut panel = Panel::default();
        panel.guide();
        panel
    };
    Scene {
        names: ["page-vps", "page-vps-phone"],
        heights: [660., 560.],
        presses: &[],
    }
    .draw(studio, guide, show);
}

fn questions(studio: &Studio) {
    let show = |yolo: &mut YoloControl<u64>, ui: &mut Ui, density| {
        let mode = YoloMode {
            enabled: false,
            control: Ok(1),
        };
        yolo.show(ui, density, mode, "Pricing page on small screens");
    };
    Scene {
        names: ["page-yolo", "page-yolo-phone"],
        heights: [320., 480.],
        presses: &["YOLO off"],
    }
    .draw(studio, YoloControl::default, show);
    let draft = || {
        let mut draft = PromptDraft::default();
        draft.text = "Ask Codex to check the export".into();
        draft.connection_changed();
        draft
    };
    Scene {
        names: ["page-draft", "page-draft-phone"],
        heights: [240., 320.],
        presses: &["Review draft"],
    }
    .draw(studio, draft, |draft, ui, density| {
        draft.review(ui, density, true);
    });
    dialogs(studio);
}

/// The frames that questions, forms and menus of the product share.
fn dialogs(studio: &Studio) {
    Scene {
        names: ["dialog-question", "dialog-question-phone"],
        heights: [420., 620.],
        presses: &[],
    }
    .draw(
        studio,
        || (),
        |(), ui, density| {
            Words::Body.show(ui, density, "The page below the question.");
            dialog(ui.ctx(), Id::new("question"), density, |ui| {
                let title = if density == Density::Touch {
                    Words::Heading
                } else {
                    Words::Title
                };
                title.show(ui, density, "Remove this schedule?");
                Words::Body.show(ui, density, "Check supplier prices");
                Words::Note.show(ui, density, "Every weekday at 9:00 AM");
                Words::Note.show(
                    ui,
                    density,
                    "Future runs will stop. Previous results will stay in Recent runs.",
                );
                Answers::new("Remove schedule", ButtonStyle::Danger).show(ui, density);
            });
        },
    );
    Scene {
        names: ["dialog-form", "dialog-form-phone"],
        heights: [560., 760.],
        presses: &[],
    }
    .draw(
        studio,
        || "Check the export of the pricing page.".to_owned(),
        |text, ui, density| {
            let id = Id::new("form");
            Dialog::new(id, density).form().show(ui.ctx(), |ui| {
                Words::Heading.show(ui, density, "Start with an agent");
                Words::Note.show(ui, density, "Check the export of the pricing page");
                let choices = [(0, "Claude Code · Studio"), (1, "Codex · Personal")];
                let agent = Select {
                    label: "Agent",
                    choices: &choices,
                };
                agent.show(ui, density, &mut 0);
                Field::text("Message", "What should the agent do?", 4000, 5)
                    .show(ui, density, text);
                Answers::new("Start and send", ButtonStyle::Primary)
                    .cancel("Close")
                    .show(ui, density);
            });
        },
    );
    Scene {
        names: ["dialog-menu", "dialog-menu-phone"],
        heights: [420., 420.],
        presses: &["Filter"],
    }
    .draw(
        studio,
        || (),
        |(), ui, density| {
            let filter = button(ui, density, "Filter", ButtonStyle::Secondary, true);
            menu(&filter, |ui| {
                MenuItem::new("All statuses").checked(true).show(ui, true);
                for status in TaskStatus::ALL {
                    MenuItem::new(status.label()).checked(false).show(ui, true);
                }
                menu_divider(ui);
                menu_heading(ui, "Device");
                MenuItem::new("All devices").checked(true).show(ui, true);
                MenuItem::new("Studio PC").checked(false).show(ui, false);
                MenuItem::new("Remove group").danger().show(ui, true);
            });
        },
    );
    Scene {
        names: ["dialog-task", "dialog-task-phone"],
        heights: [420., 620.],
        presses: &[],
    }
    .draw(
        studio,
        || (),
        |(), ui, density| {
            dialog(ui.ctx(), Id::new("task"), density, |ui| {
                Words::Heading.show(ui, density, "Book the van for Friday");
                for (label, style) in [
                    ("Mark as done", ButtonStyle::Primary),
                    ("Start with an agent", ButtonStyle::Secondary),
                    ("Edit task", ButtonStyle::Secondary),
                    ("Remove task", ButtonStyle::Danger),
                    ("Cancel", ButtonStyle::Link),
                ] {
                    button(ui, density, label, style, true);
                }
            });
        },
    );
}
