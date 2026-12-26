use crate::{Studio, above, studio::Shot};
use eframe::egui::{Context, Event, Id, Plugin, Pos2, RawInput, Rect, Vec2, pos2};
use togle_native_terminal::{
    pages::{
        jobs::{Checks, PlanState, RunState},
        tasks::*,
    },
    ui::{AgentMark, Symbol},
    view::{self, State},
};

/// What someone did before the picture.
#[derive(Clone, Default)]
struct Scene {
    task: &'static str,
    tab: Tab,
    /// The words of the search while it is open.
    search: Option<&'static str>,
    /// The words in the reply box.
    typed: &'static str,
    /// The control that has the keyboard.
    focus: bool,
    steps: bool,
    sent: bool,
    folded: bool,
    offline: bool,
    paused: bool,
    device: Option<&'static str>,
    /// The checks of a source, and whether their removal is reviewed.
    source: Option<bool>,
    /// The build review of the design, in this state.
    build: Option<&'static str>,
    none: bool,
    entry: usize,
    /// What the pointer is over.
    over: Option<[f32; 2]>,
    /// The list or the detail, where there is room for one of them.
    list: bool,
}

/// The desktop of the design sees one computer, its phone two.
const DESK: [&str; 7] = [
    "export",
    "review",
    "checkout",
    "plan",
    "api",
    "proofread",
    "archive",
];
const BOTH: [&str; 7] = [
    "export", "notes", "review", "checkout", "plan", "api", "archive",
];

pub fn draw(studio: &Studio) {
    let open = |task| Scene {
        task,
        ..Default::default()
    };
    let export = || open("export");
    let sheets: Vec<(&'static str, [f32; 2], Scene)> = vec![
        ("desk-tasks", [1440., 900.], export()),
        ("tasks-working", [1440., 900.], open("notes")),
        ("tasks-input", [1440., 900.], open("review")),
        ("tasks-todo", [1440., 900.], open("checkout")),
        ("tasks-personal", [1440., 900.], open("plan")),
        ("tasks-checks", [1440., 900.], open("api")),
        ("tasks-done", [1440., 900.], open("archive")),
        (
            "tasks-steps",
            [1440., 900.],
            Scene {
                steps: true,
                ..export()
            },
        ),
        (
            "tasks-typed",
            [1440., 900.],
            Scene {
                typed: "Please also check Sydney.",
                focus: true,
                ..export()
            },
        ),
        (
            "tasks-lines",
            [1440., 900.],
            Scene {
                typed: LONG,
                focus: true,
                ..export()
            },
        ),
        (
            "tasks-focus",
            [1440., 900.],
            Scene {
                focus: true,
                ..export()
            },
        ),
        (
            "tasks-sent",
            [1440., 900.],
            Scene {
                sent: true,
                ..export()
            },
        ),
        (
            "tasks-search",
            [1440., 900.],
            Scene {
                search: Some("check"),
                focus: true,
                ..open("checkout")
            },
        ),
        (
            "tasks-search-open",
            [1440., 900.],
            Scene {
                search: Some(""),
                focus: true,
                ..export()
            },
        ),
        (
            "tasks-none",
            [1440., 900.],
            Scene {
                search: Some("zebra"),
                focus: true,
                none: true,
                ..export()
            },
        ),
        (
            "tasks-host",
            [1440., 900.],
            Scene {
                device: Some("VEGA"),
                ..open("notes")
            },
        ),
        (
            "tasks-folded",
            [1440., 900.],
            Scene {
                folded: true,
                ..export()
            },
        ),
        (
            "tasks-offline",
            [1440., 900.],
            Scene {
                offline: true,
                ..open("notes")
            },
        ),
        (
            "tasks-offline-input",
            [1440., 900.],
            Scene {
                offline: true,
                ..open("api")
            },
        ),
        (
            "tasks-hover",
            [1440., 900.],
            Scene {
                over: Some([410., 390.]),
                ..export()
            },
        ),
        (
            "tasks-hover-done",
            [1440., 900.],
            Scene {
                over: Some([704., 508.]),
                ..export()
            },
        ),
        (
            "tasks-hover-cap",
            [1440., 900.],
            Scene {
                over: Some([300., 725.]),
                ..export()
            },
        ),
        ("tasks-suggested", [1440., 900.], suggested(0)),
        ("tasks-suggested-2", [1440., 900.], suggested(1)),
        (
            "tasks-suggested-none",
            [1440., 900.],
            Scene {
                none: true,
                ..suggested(0)
            },
        ),
        ("desk-scheduled", [1440., 900.], scheduled()),
        ("desk-source", [1440., 900.], checks(false)),
        ("desk-source-review", [1440., 900.], checks(true)),
        (
            "tasks-paused",
            [1440., 900.],
            Scene {
                paused: true,
                ..scheduled()
            },
        ),
        (
            "tasks-scheduled-offline",
            [1440., 900.],
            Scene {
                offline: true,
                ..scheduled()
            },
        ),
        ("desk-sch-active", [1440., 900.], build("active")),
        ("desk-sch-details", [1440., 900.], build("details")),
        ("desk-sch-edit", [1440., 900.], build("edit")),
        ("desk-sch-remove", [1440., 900.], build("remove")),
        ("desk-sch-run", [1440., 900.], build("run")),
        ("desk-sch-ran", [1440., 900.], build("ran")),
        ("desk-sch-paused", [1440., 900.], build("paused")),
        ("desk-sch-offline", [1440., 900.], build("offline")),
        ("desk-sch-skip", [1440., 900.], build("skip")),
        ("desk-sch-once", [1440., 900.], build("once")),
        ("desk-sch-done", [1440., 900.], build("done")),
        ("desk-sch-error", [1440., 900.], build("error")),
        ("desk-sch-900", [900., 700.], build("active")),
        ("desk-sch-900-edit", [900., 700.], build("edit")),
        ("desk-sch-1180", [1180., 760.], build("remove")),
        ("tasks-1100", [1100., 760.], export()),
        ("tasks-1000", [1000., 760.], export()),
        ("tasks-760", [760., 700.], export()),
        (
            "tasks-700",
            [700., 700.],
            Scene {
                list: true,
                ..export()
            },
        ),
        ("tasks-1800", [1800., 1000.], export()),
        ("tasks-1180", [1180., 760.], export()),
        ("tasks-1180-input", [1180., 760.], open("review")),
        ("tasks-1180-suggested", [1180., 760.], suggested(0)),
        ("tasks-1180-scheduled", [1180., 760.], scheduled()),
        (
            "tasks-1180-search",
            [1180., 760.],
            Scene {
                search: Some(""),
                focus: true,
                ..export()
            },
        ),
        ("tasks-900", [900., 700.], export()),
        ("tasks-900-input", [900., 700.], open("review")),
        ("tasks-900-suggested", [900., 700.], suggested(0)),
        ("tasks-900-scheduled", [900., 700.], scheduled()),
        (
            "tasks-900-search",
            [900., 700.],
            Scene {
                search: Some(""),
                focus: true,
                ..export()
            },
        ),
        (
            "phone-tasks",
            PHONE,
            Scene {
                list: true,
                ..export()
            },
        ),
        ("phone-task-ready", PHONE, export()),
        ("phone-task-working", PHONE, open("notes")),
        ("phone-task-input", PHONE, open("review")),
        ("phone-task-todo", PHONE, open("checkout")),
        ("phone-task-personal", PHONE, open("plan")),
        ("phone-task-checks", PHONE, open("api")),
        ("phone-task-done", PHONE, open("archive")),
        (
            "phone-task-steps",
            PHONE,
            Scene {
                steps: true,
                ..export()
            },
        ),
        (
            "phone-tasks-search",
            PHONE,
            Scene {
                list: true,
                search: Some(""),
                focus: true,
                ..export()
            },
        ),
        (
            "phone-tasks-none",
            PHONE,
            Scene {
                list: true,
                search: Some("zebra"),
                focus: true,
                ..export()
            },
        ),
        (
            "phone-tasks-suggested",
            PHONE,
            Scene {
                list: true,
                ..suggested(0)
            },
        ),
        (
            "phone-tasks-scheduled",
            PHONE,
            Scene {
                list: true,
                ..scheduled()
            },
        ),
        ("phone-suggestion", PHONE, suggested(0)),
        ("phone-schedule", PHONE, scheduled()),
    ];
    for (name, size, scene) in sheets {
        let shot = Shot {
            name,
            size,
            scale: 1.,
            phone: size == PHONE,
        };
        studio.shot(shot, |ctx| picture(ctx, size, &scene));
    }
}

const PHONE: [f32; 2] = [390., 844.];
const LONG: &str = "Please also check Sydney.\nThen compare the report with last week and tell me what changed since the last release of Storefront. Add a short list of the changes for Maya, so she can read it before the meeting on Thursday.\nThank you.";

fn suggested(entry: usize) -> Scene {
    Scene {
        tab: Tab::Suggested,
        entry,
        ..Default::default()
    }
}

fn scheduled() -> Scene {
    Scene {
        tab: Tab::Scheduled,
        ..Default::default()
    }
}

fn build(state: &'static str) -> Scene {
    Scene {
        build: Some(state),
        paused: state == "paused",
        offline: state == "offline",
        ..scheduled()
    }
}

fn checks(review: bool) -> Scene {
    Scene {
        source: Some(review),
        ..scheduled()
    }
}

/// The room of the page in a window of this size: beside the sidebar, which
/// shrinks to its icons and goes away in smaller windows.
fn place([width, height]: [f32; 2]) -> Rect {
    if [width, height] == PHONE {
        return above();
    }
    if width < 740. {
        return Rect::from_min_max(pos2(0., 46.), pos2(width, height - 63.));
    }
    let left = if width < 1150. { 62. } else { 246. };
    Rect::from_min_max(pos2(left, 46.), pos2(width, height))
}

/// Keeps the pointer in one place.
struct Pointer(Pos2);

impl Plugin for Pointer {
    fn debug_name(&self) -> &'static str {
        "pointer"
    }

    fn input_hook(&mut self, input: &mut RawInput) {
        input.events.push(Event::PointerMoved(self.0));
    }
}

fn picture(ctx: &Context, size: [f32; 2], scene: &Scene) {
    // The pictures of the design were made without movement.
    ctx.all_styles_mut(|style| style.animation_time = 0.);
    if let Some([x, y]) = scene.over {
        ctx.add_plugin(Pointer(pos2(x, y)));
    }
    view::page(ctx, |ui| {
        let p = view::colors(ui);
        let rect = place(size);
        let narrow = size[0] < 740.;
        let phone = size == PHONE;
        let room = Room {
            window: Vec2::from(size),
            width: rect.width(),
            narrow,
            phone,
            geni: false,
            chosen: None,
        };
        let (search_id, reply_id) = (Id::new("search"), Id::new("reply text"));
        if scene.focus {
            let id = if scene.search.is_some() {
                search_id
            } else {
                reply_id
            };
            ui.memory_mut(|memory| memory.request_focus(id));
        }
        let mut words = scene.search.unwrap_or_default().to_owned();
        let mut typed = scene.typed.to_owned();
        let query = words.to_lowercase();
        let search = scene.search.is_some().then_some(Search {
            id: search_id,
            words: &mut words,
            focused: scene.focus,
        });
        let fails = scene.build == Some("error");
        let mut asked = if fails { "Review staging" } else { "" }.to_owned();
        let mut again = format!("{BUILDS} every weekday at 09:00");
        let request = (scene.tab == Tab::Scheduled).then_some(Request {
            id: Id::new("what and when"),
            words: &mut asked,
            focused: false,
            problem: fails.then(|| {
                "When should I do that? Add a time like “tomorrow at 3 PM” or “every Monday at 9”."
                    .to_owned()
            }),
            waits: None,
        });
        // Without a connection the design shows both computers.
        let both = phone || scene.offline;
        let list = list(scene, &query, search, request, both);
        let detail = match scene.tab {
            _ if scene.none => Detail::Empty,
            Tab::All => {
                let writes = scene.focus && scene.search.is_none();
                let task = task(scene, &mut typed, reply_id, writes, both);
                Detail::Task(Box::new(task))
            }
            Tab::Suggested => Detail::Suggestion(Box::new(suggestion(scene))),
            Tab::Scheduled if scene.source.is_some() => Detail::Source(Box::new(source(scene))),
            Tab::Scheduled => {
                let mut page = schedule(scene);
                if let Some(state) = scene.build {
                    match state {
                        "once" | "done" => staging(state, &mut page),
                        "error" => {
                            page.device = host("Remote PC");
                            page.timing = "Weekly · Fri, Sep 18 at 16:30 UTC".into();
                            page.runs[0].when = "2026-09-11 16:30 · UTC".into();
                        }
                        _ => build_review(state, &mut page),
                    }
                    page.edit = (state == "edit").then_some(Request {
                        id: Id::new("new what and when"),
                        words: &mut again,
                        focused: false,
                        problem: None,
                        waits: None,
                    });
                }
                Detail::Plan(Box::new(page))
            }
        };
        let page = Page {
            list,
            detail,
            open: !scene.list,
        };
        view::show(ui, rect, tasks(p, page, room));
        let note = match scene.tab {
            Tab::Scheduled if scene.paused => Some(("Schedule paused", None)),
            Tab::Scheduled if matches!(scene.build, Some("once" | "done")) => {
                Some(("Scheduled with Geni", None))
            }
            Tab::Suggested if scene.none => {
                Some(("Suggestion dismissed", Some(("Undo", TasksAction::Back))))
            }
            _ => None,
        };
        if let Some((words, offer)) = note {
            view::toast(ui.ctx(), narrow, words, offer, TasksAction::Back);
        }
    });
}

/// The state, the words, the device, the title and the age of a sample task.
struct Sample {
    key: &'static str,
    /// What the desktop says beside the state.
    context: &'static str,
    title: &'static str,
    text: &'static str,
    state: State,
    host: &'static str,
    account: &'static str,
    agent: Option<AgentMark>,
    age: &'static str,
    answer: &'static str,
    points: &'static [&'static str],
    choices: &'static [&'static str],
    progress: &'static str,
    source: bool,
}

fn sample(key: &'static str) -> Sample {
    let codex = Some(AgentMark::of("codex", "Codex"));
    let claude = Some(AgentMark::of("claude", "Claude Code"));
    let base = Sample {
        key,
        context: "Work",
        title: "",
        text: "",
        state: State::Todo,
        host: "My computer",
        account: "Work",
        agent: None,
        age: "",
        answer: "",
        points: &[],
        choices: &[],
        progress: "",
        source: false,
    };
    match key {
        "export" => Sample {
            context: "Geni",
            title: "Fix dates in CSV exports",
            text: "Use the customer’s local date in exported reports. Check Tokyo, Berlin and New York.",
            state: State::Ready,
            agent: codex,
            age: "2m",
            answer: "The fix is ready for review. I changed the export to use the report’s time zone and added a test for each city.",
            points: &[
                "Tokyo, Berlin and New York now match the report.",
                "18 tests passed. No files were published.",
            ],
            source: true,
            ..base
        },
        "notes" => Sample {
            title: "Write the release notes",
            text: "Turn the Storefront changes into a short customer update.",
            state: State::Working,
            host: "Remote PC",
            agent: claude,
            age: "6m",
            progress: "Checking the changes in the latest release…",
            ..base
        },
        "review" => Sample {
            context: "Claude Code",
            title: "Review the welcome screen",
            text: "Review Sofia’s onboarding changes and suggest a clearer headline.",
            state: State::Waiting,
            agent: claude,
            age: "14m",
            answer: "Should I focus on first-time visitors or people coming back to the app?",
            choices: &["First-time visitors", "Returning users"],
            ..base
        },
        "checkout" => Sample {
            title: "Check the checkout form",
            text: "Review the checkout form on a small screen and report any clipped labels.",
            age: "32m",
            ..base
        },
        "plan" => Sample {
            title: "Plan the weekend trip",
            text: "Compare train times, then check with Avery.",
            context: "Personal",
            account: "Personal",
            age: "1h",
            ..base
        },
        "proofread" => Sample {
            title: "Proofread the checkout summary",
            text: "Read the checkout summary once more before it goes out.",
            age: "now",
            ..base
        },
        "api" => Sample {
            context: "Geni",
            title: "Verify the Friday release",
            text: "Run the Storefront release suite and check the CSV export on staging.",
            state: State::Working,
            host: "Remote PC",
            agent: codex,
            age: "1h",
            progress: "47 of 48 checks passed. Testing the final export…",
            source: true,
            ..base
        },
        _ => Sample {
            context: "Work",
            title: "Update launch checklist",
            text: "Update the checklist based on the team review.",
            state: State::Done,
            age: "1d",
            answer: "The checklist includes the release review and customer email.",
            ..base
        },
    }
}

fn group(name: &str, open: Option<bool>, rows: Vec<Row>) -> Group {
    Group {
        key: name.to_owned(),
        name: name.to_owned(),
        count: rows.len(),
        open,
        rows,
    }
}

fn line(key: &str, symbol: Symbol, title: &str, detail: &str) -> Row {
    Row {
        key: key.to_owned(),
        mark: Mark::Icon(symbol),
        title: title.to_owned(),
        state: None,
        detail: detail.to_owned(),
        time: String::new(),
        away: 0.,
    }
}

fn list<'a>(
    scene: &Scene,
    query: &str,
    search: Option<Search<'a>>,
    request: Option<Request<'a>>,
    phone: bool,
) -> List<'a> {
    let devices = match scene.device {
        Some(device) => Some(device.to_owned()),
        None => {
            let several = phone
                || scene.source.is_some()
                || scene
                    .build
                    .is_some_and(|state| !matches!(state, "once" | "done"));
            several.then(|| "All devices".to_owned())
        }
    };
    let base = List {
        tab: scene.tab,
        managing: false,
        devices,
        search,
        limits: false,
        request,
        reveal: false,
        note: None,
        groups: Vec::new(),
        selected: None,
        none: None,
        links: Vec::new(),
    };
    match scene.tab {
        Tab::All => {
            let all = if phone { BOTH } else { DESK };
            let rows = |done: bool| -> Vec<Row> {
                all.into_iter()
                    .map(sample)
                    .filter(|task| (task.state == State::Done) == done)
                    .filter(|task| scene.device.is_none_or(|host| task.host == host))
                    .filter(|task| task.title.to_lowercase().contains(query))
                    .map(|task| row(scene, &task, phone))
                    .collect()
            };
            let groups = [("Open", rows(false)), ("Done", rows(true))];
            let groups = groups.into_iter().filter(|(_, rows)| !rows.is_empty());
            List {
                groups: groups
                    .map(|(name, rows)| {
                        let open = !(scene.folded && name == "Open");
                        group(name, Some(open), rows)
                    })
                    .collect(),
                selected: Some(scene.task.to_owned()),
                none: Some(Nothing {
                    words: "No matching tasks".into(),
                    clear: true,
                }),
                ..base
            }
        }
        Tab::Suggested => {
            let parts = ["Inbox", "Calendar"].into_iter().zip(&IDEAS).enumerate();
            let parts = parts.filter(|_| !scene.none);
            let parts = parts.map(|(index, (part, idea))| {
                let row = line(&index.to_string(), idea.symbol, idea.title, idea.origin);
                group(part, Some(true), vec![row])
            });
            List {
                groups: parts.collect(),
                selected: Some(scene.entry.to_string()),
                none: Some(Nothing {
                    words: "No suggestions to review".into(),
                    clear: false,
                }),
                ..base
            }
        }
        Tab::Scheduled => {
            let part = if scene.paused { "Paused" } else { "Active" };
            let mut rows = vec![line(
                "0",
                Symbol::Clock,
                "Summarize release changes",
                "Every Friday · 16:30 Europe/Berlin · My computer",
            )];
            if scene.source.is_some() {
                rows = vec![
                    line(
                        "0",
                        Symbol::Clock,
                        "Work Email checks",
                        "Weekdays at 9:00 AM · Europe/Berlin · My computer",
                    ),
                    line(
                        "1",
                        Symbol::Clock,
                        "Summarize release changes",
                        "Every Friday · 16:30 UTC · Remote PC",
                    ),
                ];
            }
            let mut groups = vec![group(part, Some(true), rows)];
            if let Some(state) = scene.build {
                groups = builds(state);
            }
            List {
                groups,
                selected: Some("0".into()),
                ..base
            }
        }
    }
}

/// A one-time check of the design, before and after its run.
fn staging(state: &str, page: &mut PlanPage<'_>) {
    let done = state == "done";
    page.place = Some((if done { 2 } else { 1 }, 2));
    page.title = "Check staging".into();
    page.instructions = Some("Check staging".into());
    page.timing = "Tue, Sep 15 at 09:16 Europe/Berlin".into();
    page.runs.clear();
    if done {
        page.state = PlanState::Completed;
        page.timing.clear();
        page.turn = None;
        page.run_now = None;
        page.runs = vec![PlanRun {
            key: "once".into(),
            state: RunState::Ready,
            title: "Ready · Scheduled".into(),
            when: "2026-09-15 09:16 · Europe/Berlin".into(),
            summary: "Sample report ready for review. Nothing was sent.".into(),
            task: None,
            follow_up: Some(true),
            session: false,
        }];
    }
}

fn row(scene: &Scene, task: &Sample, phone: bool) -> Row {
    let sent = scene.sent && task.key == scene.task;
    let gone = scene.offline && task.host == "Remote PC";
    let state = match task.state {
        _ if sent => State::Working,
        State::Working if gone => State::Offline,
        state => state,
    };
    let context = if phone { task.host } else { task.context };
    Row {
        key: task.key.to_owned(),
        mark: Mark::State(state, 0.),
        title: task.title.to_owned(),
        state: Some((state, state.name().to_owned())),
        detail: context.to_owned(),
        time: if sent { "now" } else { task.age }.to_owned(),
        away: 0.,
    }
}

fn host(name: &str) -> (Symbol, String) {
    let symbol = if name == "Remote PC" {
        Symbol::Server
    } else {
        Symbol::Monitor
    };
    (symbol, name.to_owned())
}

fn task<'a>(scene: &Scene, typed: &'a mut String, id: Id, focused: bool, phone: bool) -> Task<'a> {
    let task = sample(scene.task);
    let state = if scene.sent {
        State::Working
    } else {
        task.state
    };
    let gone = scene.offline && task.host == "Remote PC";
    let done = state == State::Done;
    let query = scene.search.unwrap_or_default();
    let all = if phone { BOTH } else { DESK };
    let shown: Vec<&str> = all
        .into_iter()
        .filter(|&key| scene.device.is_none_or(|host| sample(key).host == host))
        .filter(|&key| sample(key).title.to_lowercase().contains(query))
        .collect();
    let at = shown.iter().position(|&key| key == scene.task);
    let agent = task.agent.is_some();
    let mut turns = Vec::new();
    if agent {
        let lines: &[&str] = match scene.task {
            "export" => &[
                "Opened the storefront project on My computer.",
                "Checked three time zones and ran the export tests.",
            ],
            _ => &["Checked the task description and project context."],
        };
        turns.push(Turn::Steps {
            key: "steps".into(),
            open: scene.steps,
            lines: lines.iter().map(|&line| line.to_owned()).collect(),
        });
    }
    let said = |key: &str, me, text| {
        Turn::Said(Said {
            key: key.to_owned(),
            me,
            from: None,
            text,
            whole: None,
            remark: None,
            time: String::new(),
            way: None,
            copy: !me,
            quote: false,
        })
    };
    if !task.answer.is_empty() {
        let mut text = vec![Bit::Words(task.answer.to_owned())];
        if !task.points.is_empty() {
            let points = task.points.iter().map(|&point| point.to_owned());
            text.push(Bit::List(points.collect()));
        }
        turns.push(said("answer", false, text));
    }
    let mut progress = (state == State::Working).then(|| task.progress.to_owned());
    if scene.sent {
        let words = "Please also check Sydney.".to_owned();
        turns.push(said("me", true, vec![Bit::Words(words)]));
        progress = Some("Checking the details…".into());
    }
    let working = state == State::Working;
    let ready = !typed.trim().is_empty() && !gone;
    Task {
        key: scene.task.to_owned(),
        bar: Bar {
            device: host(if phone { task.host } else { "My computer" }),
            agent: (task.agent, task.account.to_owned()),
            dot: false,
            place: at.map(|at| (at + 1, shown.len())),
            open: match (agent, done) {
                (true, _) if task.context == "Geni" => Some("Open Geni".into()),
                (true, _) => Some("Open agent".into()),
                (false, false) => Some("Add agent".into()),
                (false, true) => None,
            },
            more: false,
        },
        title: task.title.to_owned(),
        text: task.text.to_owned(),
        state: if gone { State::Offline } else { state },
        words: if gone { State::Offline } else { state }.name().to_owned(),
        phase: 0.,
        age: if scene.sent {
            "Updated now".into()
        } else {
            format!("Updated {} ago", task.age)
        },
        links: {
            let mut links = Vec::new();
            if scene.task == "api" {
                links.push((Symbol::Branch, "Friday release plan".into()));
            }
            if task.source {
                links.push((Symbol::Terminal, "Open terminal".into()));
                links.push((Symbol::Link, "Source".into()));
            }
            links
        },
        turns,
        choices: (
            task.choices.iter().map(|&words| words.to_owned()).collect(),
            !gone,
        ),
        progress: progress.filter(|_| !gone),
        warning: gone.then(|| {
            format!(
                "{} is offline. Your draft stays here until it reconnects.",
                task.host
            )
        }),
        decision: (!working).then_some(if done {
            (Decision::Reopen, true)
        } else {
            (Decision::Done, true)
        }),
        foot: (!done || agent).then(|| Foot {
            above: None,
            reply: Some(Reply {
                id,
                text: typed,
                hint: if agent {
                    "Reply to task…".into()
                } else {
                    "Give instructions to an agent…".into()
                },
                names: Names {
                    field: "Reply to task".to_owned(),
                    send: "Send task reply",
                    stop: "Stop working",
                },
                focused,
                tools: Vec::new(),
                quote: None,
                length: None,
                button: if working {
                    Button::Stop { ready: !gone }
                } else {
                    Button::Send { ready, later: None }
                },
            }),
            problem: None,
        }),
        screen: None,
        stick: false,
        away: false,
        jump: None,
    }
}

struct Idea {
    symbol: Symbol,
    title: &'static str,
    origin: &'static str,
    reason: &'static str,
}

const IDEAS: [Idea; 2] = [
    Idea {
        symbol: Symbol::Mail,
        title: "Follow up with Sofia on the new copy",
        origin: "Updated onboarding copy",
        reason: "Sofia would like feedback on the new welcome screen headline.",
    },
    Idea {
        symbol: Symbol::Calendar2,
        title: "Review mobile checkout numbers",
        origin: "Metrics check-in",
        reason: "Mina will share the mobile checkout numbers at the next check-in.",
    },
];

fn suggestion(scene: &Scene) -> Suggestion {
    let idea = &IDEAS[scene.entry];
    Suggestion {
        key: idea.title.into(),
        device: host("My computer"),
        place: Some((scene.entry + 1, IDEAS.len())),
        title: idea.title.into(),
        reason: idea.reason.into(),
        meeting: Some(Origin {
            symbol: idea.symbol,
            title: idea.origin.into(),
            account: "Work".into(),
        }),
        allowed: true,
        note: "This adds a to-do to All. You decide when to start it.".into(),
    }
}

/// The design's one schedule, with the report of its last run.
fn source(scene: &Scene) -> SourcePage {
    let computer = "My computer".to_owned();
    SourcePage {
        key: "email".into(),
        device: host("My computer"),
        place: Some((1, 2)),
        title: "Work Email checks".into(),
        checks: Checks {
            service: togle_session::Service::Email,
            account: "Work".into(),
            computer,
            when: "Weekdays at 9:00 AM · Europe/Berlin".into(),
            updated: "9:15 AM".into(),
            next: "Tomorrow at 9:00 AM".into(),
            worker: "My computer · storefront · work-codex".into(),
            fixed: None,
        },
        warning: None,
        review: scene.source == Some(true),
        waits: false,
    }
}

const BUILDS: &str = "Review the most recent release build and flag test regressions.";

/// Scheduled with the build review in this state and the Friday routine.
fn builds(state: &str) -> Vec<Group> {
    let review = line(
        "0",
        Symbol::Clock,
        "Review builds",
        "Weekdays · 09:00 UTC · Remote PC",
    );
    let friday = line(
        "1",
        Symbol::Clock,
        "Summarize release changes",
        "Every Friday · 16:30 UTC · Remote PC",
    );
    let mine = line(
        "1",
        Symbol::Clock,
        "Summarize release changes",
        "Every Friday · 16:30 Europe/Berlin · My computer",
    );
    let staging = |when: &str| {
        line(
            "0",
            Symbol::Clock,
            "Check staging",
            &format!("{when} · My computer"),
        )
    };
    match state {
        "error" => vec![group(
            "Active",
            Some(true),
            vec![Row {
                key: "0".into(),
                ..friday
            }],
        )],
        "once" => {
            let once = staging("Tue, Sep 15 at 09:16 Europe/Berlin");
            vec![group("Active", Some(true), vec![once, mine])]
        }
        "done" => vec![
            group("Active", Some(true), vec![mine]),
            group("Completed", Some(true), vec![staging("Completed")]),
        ],
        "paused" => vec![
            group("Active", Some(true), vec![friday]),
            group("Paused", Some(true), vec![review]),
        ],
        "offline" => vec![group("Needs attention", Some(true), vec![review, friday])],
        "skip" => vec![group("Active", Some(true), vec![friday, review])],
        _ => vec![group("Active", Some(true), vec![review, friday])],
    }
}

fn build_review(state: &str, page: &mut PlanPage<'_>) {
    page.device = host("Remote PC");
    page.place = Some((
        if matches!(state, "paused" | "skip") {
            2
        } else {
            1
        },
        2,
    ));
    page.title = "Review builds".into();
    page.timing = match state {
        "paused" => "Weekdays · 09:00 UTC",
        "skip" => "Weekdays · Mon, Sep 21 at 09:00 UTC",
        _ => "Weekdays · Fri, Sep 18 at 09:00 UTC",
    }
    .into();
    page.warning =
        (state == "offline").then(|| "Remote PC is offline. Missed runs are skipped.".to_owned());
    page.owner = "Remote PC · Work · Codex".into();
    page.folder = "~/projects/api-server".into();
    page.instructions = (state != "offline").then(|| BUILDS.to_owned());
    page.editable = state != "offline";
    page.run_now = Some(!matches!(state, "offline" | "edit" | "remove" | "run"));
    page.open = matches!(state, "details" | "run" | "ran");
    page.review = match state {
        "remove" => Some(Review {
            question: "Remove this schedule and its history?".into(),
            words: "Future runs end on all devices.".into(),
            stale: None,
            confirm: "Remove schedule",
        }),
        "run" => Some(Review {
            question: "Run once now on Remote PC?".into(),
            words: "The next scheduled run stays the same.".into(),
            stale: None,
            confirm: "Confirm run",
        }),
        _ => None,
    };
    page.runs = match state {
        "ran" => vec![PlanRun {
            key: "now".into(),
            state: RunState::Ready,
            title: "Ready · Manual".into(),
            when: "2026-09-15 07:15 · UTC".into(),
            summary: "Sample report ready for review. Nothing was sent.".into(),
            task: None,
            follow_up: Some(true),
            session: false,
        }],
        "skip" => vec![PlanRun {
            key: "skipped".into(),
            state: RunState::Skipped,
            title: "Skipped · Scheduled".into(),
            when: "2026-09-18 09:00 · UTC".into(),
            summary: "Automatic runs need a recent Codex subscription reading. \
                      Use a regular task for a manual start."
                .into(),
            task: None,
            follow_up: None,
            session: false,
        }],
        _ => Vec::new(),
    };
}

fn schedule<'a>(scene: &Scene) -> PlanPage<'a> {
    let (state, warning) = if scene.paused {
        (PlanState::Paused, None)
    } else if scene.offline {
        let gone = "My computer is offline. Missed runs are skipped.";
        (PlanState::NeedsAttention, Some(gone.to_owned()))
    } else {
        (PlanState::Active, None)
    };
    PlanPage {
        key: "release".into(),
        device: host("My computer"),
        place: Some((1, 1)),
        title: "Summarize release changes".into(),
        state,
        timing: if scene.paused {
            "Every Friday · 16:30 Europe/Berlin".into()
        } else {
            "Weekly · Fri, Sep 18 at 16:30 Europe/Berlin".into()
        },
        warning,
        turn: Some((!scene.paused, !scene.offline)),
        editable: true,
        unreached: scene.offline,
        account: "Work".into(),
        edit: None,
        review: None,
        open: false,
        owner: "My computer · Work · Codex".into(),
        earlier: false,
        reading: false,
        folder: "/workspace/storefront".into(),
        instructions: Some("Summarize release changes.".into()),
        run_now: Some(!scene.offline),
        runs: vec![PlanRun {
            key: "last".into(),
            state: RunState::Ready,
            title: "Ready · Scheduled".into(),
            when: "2026-09-11 16:30 · Europe/Berlin".into(),
            summary: "The checkout changes passed staging. Review the updated release notes \
                      before sharing."
                .into(),
            task: None,
            follow_up: Some(!scene.offline),
            session: false,
        }],
    }
}
