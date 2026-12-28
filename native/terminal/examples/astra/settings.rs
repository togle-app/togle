//! The settings with what the sample workspace of the design holds.
use crate::{Shot, Studio, desk, phone, sample, sized};
use eframe::egui::{Align, Color32, Context};
use togle_native_terminal::{
    pages::{
        accounts, route,
        settings::{
            self,
            rights::{Peer, Switch},
            voice::{VoiceForm, VoiceView},
            *,
        },
    },
    theme::{self, Palette},
    ui::{AgentMark, Symbol},
    view::{self, Look, block},
};

use togle_session::{
    PairedPhone, Service,
    voice::{Microphone, Press::Hold, SpeechState, Vocabulary, VoiceSettings, VoiceState},
};

type Part<'a> = settings::Part<'a, ()>;
type Line<'a> = settings::Line<'a, ()>;
type Block<'a> = settings::Block<'a, ()>;
type Row<'a> = settings::Row<'a, ()>;
type Pick = settings::Pick<()>;
type Button = settings::Button<()>;
type Page<'a> = settings::Page<'a, ()>;

const MONITOR: Symbol = Symbol::Monitor;

/// Which picture of a page it is.
#[derive(Clone, Copy)]
struct Scene {
    section: Section,
    /// What someone did on the page, such as "add".
    state: &'static str,
    phone: bool,
    dark: bool,
}

fn mark(agent: &str) -> AgentMark {
    match agent {
        "Codex" => AgentMark::of("codex", "Codex"),
        "Antigravity" => AgentMark::of("antigravity", "Antigravity"),
        _ => AgentMark::of("claude", "Claude Code"),
    }
}

fn names(options: &[&str]) -> Vec<(String, ())> {
    options.iter().map(|name| ((*name).into(), ())).collect()
}

fn words(look: Look, words: &str) -> Button {
    Button::new(look, words, ())
}

fn on() -> Option<()> {
    Some(())
}

fn general<'a>(scene: Scene) -> Page<'a> {
    let chosen = if scene.dark {
        Appearance::Dark
    } else {
        Appearance::Light
    };
    let looks = Appearance::ALL.map(|kind| AppLook {
        kind,
        chosen: kind == chosen,
        press: (),
    });
    let place = if scene.phone {
        "On Pixel 9"
    } else {
        "On Studio PC"
    };
    let privacy = Block::new("Privacy & notifications")
        .line(
            Row::new("Hide Togle in screen captures")
                .note("Also hides task details in new alerts. Preview only.")
                .switch(false, on()),
        )
        .line(
            Row::new("Task notifications")
                .note(place)
                .switch(true, on()),
        )
        .line(
            Row::new("Show task details")
                .note("Include a short preview in alerts.")
                .switch(false, on()),
        );
    vec![
        Block::new("Appearance")
            .line(Line::Looks(looks.into()))
            .into(),
        privacy.into(),
    ]
}

fn account<'a>(scene: Scene) -> Page<'a> {
    let used = matches!(scene.state, "used" | "end");
    let alex = Row::new("Alex Morgan").mark(Mark::Face("AM".into(), sample::tone("AM")));
    let known = "alex@northstar.example · Togle account";
    let person = match scene.state {
        "ask" => alex.note(known).end(End::Group(vec![
            End::Button(words(Look::Plain, "Cancel")),
            End::Button(words(Look::Soft, "Sign out here")),
        ])),
        "out" => alex
            .note("Signed out in preview")
            .button(words(Look::Soft, "Sign in")),
        _ => alex.note(known).button(words(Look::Text, "Sign out")),
    };
    let sources = if used {
        names(&["ChatGPT", "OpenAI"])
    } else {
        names(&["ChatGPT"])
    };
    let adding = matches!(scene.state, "add" | "used" | "end");
    let add = if adding { "Cancel" } else { "Add connection" };
    let mut ai = Block::new("AI for Togle")
        .line(Row::new("Plan or connection").pick(Some(sources.len() - 1), sources))
        .line(Row::new("Model").pick(Some(0), names(&["Automatic", "Fast", "Reasoning"])))
        .line(
            Row::new("AI connections")
                .note("Use a plan or a provider key.")
                .button(words(Look::Text, add)),
        );
    if used {
        let key = Row::new("OpenAI").note("Sample key · •••• 2418");
        ai = ai.line(key.button(words(Look::Text, "Remove")));
    }
    if adding {
        let providers = names(&["OpenAI", "Anthropic", "OpenRouter", "Other"]);
        let take = if used {
            words(Look::Soft, "Already connected").when(false)
        } else {
            words(Look::Soft, "Use sample key")
        };
        ai = ai.line(Line::Review(vec![
            Row::new("Provider").pick(Some(0), providers).into(),
            Line::Small("Try adding a sample key. No credentials are collected.".into()),
            Line::Button(take),
        ]));
    }
    let studio = Block::new("Togle Studio")
        .line(Row::new("Connect Togle Studio").switch(false, on()))
        .line(
            Row::new("Mention Togle Studio")
                .note("Suggest Studio when it could improve microphone sound.")
                .switch(true, on()),
        );
    vec![
        Block::default().line(person).into(),
        ai.into(),
        studio.into(),
    ]
}

fn tools<'a>(scene: Scene) -> Page<'a> {
    let trouble = match scene.state {
        "missing" => "Tool setup required",
        "expired" => "Connection expired",
        "offline" => "VEGA is offline",
        _ => "",
    };
    let tool = |account: &str, name: &str, agent: &str, access: &str, trouble: bool| {
        let symbol = match name {
            "Email" => Symbol::Mail,
            "Slack" => Symbol::Slack,
            "Jira" => Symbol::Jira,
            _ => Symbol::Calendar,
        };
        Line::Tool(settings::Tool {
            symbol,
            title: name.into(),
            note: format!("{agent} · {access}"),
            trouble,
            label: format!("{account} {name} agent"),
            press: (),
        })
    };
    let agent = |name: &str, host: &str, services: &str| Line::Agent {
        mark: mark(name),
        title: format!("{name} · {host}"),
        note: services.into(),
        press: (),
    };
    let identity = |name: &str, address: &str| Line::Account {
        name: name.into(),
        address: address.into(),
        button: Some(
            words(Look::Soft, "Change agent").label(format!("Choose one agent for {name}")),
        ),
    };
    let codex = "Codex · Studio PC";
    let broken = !trouble.is_empty();
    let mut work = Block::default().line(identity("Work", "alex@northstar.example"));
    if broken {
        work = work
            .line(agent("Codex", "Studio PC", "Email · Slack · Jira"))
            .line(agent("Claude Code", "VEGA", "Calendar"));
    } else {
        work = work.line(agent(
            "Codex",
            "Studio PC",
            "Email · Slack · Jira · Calendar",
        ));
    }
    let planner = if broken {
        tool("Work", "Calendar", "Claude Code · VEGA", trouble, true)
    } else {
        tool("Work", "Calendar", codex, "Read, create and edit", false)
    };
    let title = if broken {
        "Check connections"
    } else {
        "Individual tools"
    };
    work = work.line(
        More::new(
            title,
            vec![
                tool("Work", "Email", codex, "Read and send", false),
                tool("Work", "Slack", codex, "Read and reply", false),
                tool("Work", "Jira", codex, "Read and comment", false),
                planner,
            ],
        )
        .tools("Work")
        .open(broken),
    );
    let claude = "Claude Code · Studio PC";
    let personal = Block::default()
        .line(identity("Personal", "alex.m@example.net"))
        .line(agent("Claude Code", "Studio PC", "Email · Calendar"))
        .line(
            More::new(
                "Individual tools",
                vec![
                    tool("Personal", "Email", claude, "Read and send", false),
                    tool(
                        "Personal",
                        "Calendar",
                        claude,
                        "Read, create and edit",
                        false,
                    ),
                ],
            )
            .tools("Personal"),
        );
    vec![
        Part::About("One agent can handle every tool in an account. Open individual tools to make an exception.".into()),
        work.into(),
        personal.into(),
        words(Look::Soft, "Find an agent with Geni").symbol(Symbol::GeniSpark).into(),
        Part::Note(
            Symbol::Lock,
            "The agent keeps your credentials on its computer. Your phone can request actions.".into(),
        ),
    ]
}

/// The tools that the computers share with the phone, which connects none.
fn shared_tools<'a>(p: &'static Palette) -> Page<'a> {
    let tools = [
        (Service::Email, "Work · Email", "Read and send"),
        (Service::Slack, "Work · Slack", "Read and reply"),
        (Service::Jira, "Work · Jira", "Read and comment"),
        (
            Service::Calendar,
            "Work · Calendar",
            "Read, create and edit",
        ),
        (Service::Email, "Personal · Email", "Read and send"),
        (
            Service::Calendar,
            "Personal · Calendar",
            "Read, create and edit",
        ),
    ];
    let tools = tools.map(|(service, title, access)| {
        let words = block().grow().kids([
            view::strong(p, title),
            view::small(p, format!("My computer · {access}")),
        ]);
        view::row()
            .gap(9.)
            .kids([view::icon(accounts::symbol(service), 16.), words])
    });
    let words =
        "On your desktop, open Settings to connect tools and choose what to share with this phone.";
    let list = route::rows(390.)
        .kid(view::h3(p, "Shared connections"))
        .kids(tools)
        .kid(route::note(p, Symbol::Lock, words));
    vec![Part::Own(list)]
}

/// What the phone of the design may do on a computer.
fn granted(tasks: bool) -> PairedPhone {
    PairedPhone {
        device: "phone".into(),
        name: "My phone".into(),
        online: Some(true),
        chat: tasks,
        project_tasks: tasks,
        terminal: tasks,
        schedule_control: Some(tasks),
        inbox: true,
        inbox_chat: Some(true),
        inbox_agents: Some(false),
        calendar: true,
        brief_requests: Some(true),
        agent_usage: Some(true),
        geni: Some(true),
        assistant_history: Some(true),
        task_checks: Some(false),
        ..PairedPhone::default()
    }
}

fn devices<'a>(scene: Scene) -> Page<'a> {
    let (state, phone) = (scene.state, scene.phone);
    let chosen = match state {
        "vps" | "remove" => 1,
        "phone" => 2,
        _ => 0,
    };
    let places = [
        (MONITOR, "My computer", "Managing computer", "storefront"),
        (MONITOR, "Remote PC", "Linked computer", "api-server"),
        (Symbol::Phone, "My phone", "Phone", ""),
    ];
    let tiles = places
        .iter()
        .enumerate()
        .map(|(at, (symbol, name, _, _))| Tile {
            symbol: *symbol,
            name: (*name).into(),
            state: "Online".into(),
            online: true,
            chosen: at == chosen,
            press: (),
        });
    let (_, name, system, folders) = places[chosen];
    let mut about =
        Block::default().line(Row::new(name).note(system).end(End::Group(vec![End::Button(
            words(Look::Outline, "Simulate offline"),
        )])));
    if chosen < 2 {
        let pinned = Row::new("Pinned folders").note(folders);
        about = about
            .line(if phone {
                pinned
            } else {
                pinned.button(words(Look::Text, "Manage"))
            })
            .line(
                Row::new("Terminal groups")
                    .note("Open sessions stay on this computer.")
                    .button(words(Look::Text, "View sessions")),
            );
    }
    let mut page = vec![Part::Tiles(tiles.collect()), about.into()];
    let locked = if phone {
        "Change phone access on the managing computer."
    } else {
        ""
    };
    if chosen == 2 {
        page.push(Part::Title("Shared computers".into(), locked.into()));
        let access = ["My computer", "Remote PC"].map(|name| {
            Row::new(name)
                .note("Chat, tasks and terminal input")
                .button(words(Look::Text, "Manage"))
                .into()
        });
        page.push(Block::default().lines(access).into());
    } else {
        page.push(Part::Title("Access for My phone".into(), locked.into()));
        let rights = granted(state != "off");
        let [usual, _] = Peer::Phone(&rights).switches(name);
        let line = |switch: Switch| {
            let press = (!phone && switch.usable).then_some(());
            let row = Row::new(switch.title).note(switch.note);
            Line::from(row.switch_as(switch.label, switch.on, press))
        };
        let lines: Vec<_> = usual.into_iter().map(line).collect();
        page.push(Block::default().lines(lines).into());
    }
    if phone {
        return page;
    }
    let mut pair = Block::default()
        .line(
            Row::new("Pair a device")
                .note("Review access on this computer before approving.")
                .button(words(Look::Soft, "Add device")),
        )
        .line(Row::new("Device recovery").button(words(Look::Text, "Recovery options")));
    if chosen > 0 {
        pair = pair.line(Row::new(format!("Remove {name}")).button(words(Look::Text, "Review")));
    }
    let step = match state {
        "pair" => Some((
            "Pairing invitation".to_owned(),
            "Sign in on the other device, open Devices and enter the invitation. Match the codes and approve here. Access starts off.",
        )),
        "recover" => Some((
            "Recover your devices".to_owned(),
            "Save the recovery key on your managing computer. Use it to replace that computer, then approve the devices you trust again.",
        )),
        "remove" => Some((
            format!("Disconnect {name}?"),
            "Removing this device ends its shared access. Its local sessions and files stay on it.",
        )),
        _ => None,
    };
    if let Some((title, text)) = step {
        pair = pair.line(Line::Review(vec![
            Line::Strong(title),
            Line::Text(text.into()),
            Line::Small(
                "Preview only. No pairing codes or keys are issued and no device is removed."
                    .into(),
            ),
            Line::Button(words(Look::Soft, "Done")),
        ]));
    }
    page.push(pair.into());
    page
}

fn geni<'a>(scene: Scene, typed: &'a mut Typed) -> Page<'a> {
    if scene.phone {
        let block = Block::default()
            .line(
                Row::new("Studio PC")
                    .mark(Mark::Symbol(MONITOR))
                    .note("Connected to Geni"),
            )
            .line(Row::new("Assistant").note("Geni"))
            .line(Row::new("Normal Geni CLI").note("Codex"))
            .line(Row::new("AI suggestions").note("On"))
            .line(Row::new("Skills").note("/morning"));
        return vec![
            block.into(),
            Part::About("Geni runs on Studio PC. Manage its settings there. Choose another computer from the top of Ask Geni.".into()),
            words(Look::Soft, "Device access").symbol(Symbol::Both).into(),
        ];
    }
    let ready = !typed.second.is_empty();
    let assistant = Block::default()
        .line(
            Row::new("Assistant name")
                .mark(Mark::Geni)
                .note("Used in your conversation.")
                .end(End::Field(Field::new("Assistant name", &mut typed.name))),
        )
        .line(
            Row::new("Normal Geni CLI")
                .note("Each profile keeps its own chat history on this computer.")
                .pick(Some(0), names(&["Codex · Work", "Claude Code · Personal"])),
        )
        .line(
            Row::new("Geni on this desktop")
                .note("Also controls availability on linked phones.")
                .switch(true, on()),
        )
        .line(
            Row::new("AI suggestions")
                .note("Show suggestions in normal conversations.")
                .switch(true, on()),
        )
        .line(Row::new("Remember preferences").switch(true, on()))
        .line(
            Row::new("Prefer a 30-minute meeting when the length is open.")
                .note("Everywhere")
                .button(words(Look::Text, "Forget")),
        );
    let live = Block::new("Live meeting")
        .line(
            Row::new("Live meeting AI")
                .note("No connection")
                .button(words(Look::Text, "Manage")),
        )
        .line(
            Row::new("Show live suggestions")
                .note("Offer a question based on the current discussion.")
                .switch(true, on()),
        )
        .line(Row::new("Show speaker names").switch(true, on()))
        .line(
            Row::new("Microphone, transcription & calls")
                .button(words(Look::Text, "Voice & meetings")),
        );
    let skills = Block::new("Skills")
        .line(
            Row::new("/morning")
                .note("What needs my attention?")
                .button(Button::icon(Symbol::SmallX, "Remove /morning", ())),
        )
        .line(
            More::new(
                "New skill",
                vec![
                    Field::new("Shortcut", &mut typed.first)
                        .hint("brief")
                        .into(),
                    Field::new("Request", &mut typed.second).lines().into(),
                    Line::Button(words(Look::Soft, "Save skill").when(ready)),
                ],
            )
            .open(scene.state.starts_with("skill")),
        );
    let access = Block::new("Workspaces & access")
        .line(
            Row::new("Work and Personal")
                .note("Each account uses its own agent and tools.")
                .button(words(Look::Text, "Connected tools")),
        )
        .line(
            Row::new("Worker access")
                .note("Controls Geni assignments. Agents can still message each other.")
                .pick(Some(0), names(&["Ask first", "Read only"])),
        )
        .line(Row::new("Phone access").button(words(Look::Text, "Devices")));
    vec![assistant.into(), live.into(), skills.into(), access.into()]
}

fn profiles<'a>(scene: Scene, typed: &'a mut Typed) -> Page<'a> {
    let (state, phone) = (scene.state, scene.phone);
    let vps = state == "vps";
    let computers = [("Studio PC", MONITOR), ("VEGA", Symbol::Server)];
    let mut page = vec![Part::Seg(Seg {
        label: "Profile computer".into(),
        chosen: usize::from(vps),
        options: computers
            .map(|(name, symbol)| (name.to_owned(), Some(symbol), ()))
            .into(),
    })];
    if phone {
        page.push(Part::About("Manage profiles from the desktop.".into()));
    }
    if matches!(state, "add" | "custom" | "edit" | "taken") {
        let edit = matches!(state, "edit" | "taken");
        let mut form = Block::form().line(Line::Title(
            if edit {
                "Edit profile"
            } else {
                "Add agent profile"
            }
            .into(),
        ));
        if !edit {
            let agents = names(&["Codex", "Claude Code", "Antigravity", "Custom CLI"]);
            let agent = if state == "custom" { 3 } else { 0 };
            form = form
                .line(Row::new("Agent").pick(Some(agent), agents))
                .line(Row::new("Account").pick(Some(0), names(&["Work", "Personal"])));
        }
        form = form.line(Field::new("Profile name", &mut typed.first).hint("e.g. Work 2"));
        if state == "custom" {
            form = form.line(Field::new("Launch command", &mut typed.second).hint("my-agent"));
        }
        form = form.line(if state == "taken" {
            Line::Warning("That name is already in use.".into())
        } else {
            Line::Small(
                "Sample profile only. Real sign-in and commands stay on the computer.".into(),
            )
        });
        let save = if edit { "Save profile" } else { "Add profile" };
        form = form.line(Line::Buttons(vec![
            words(Look::Plain, "Cancel"),
            words(Look::Primary, save).when(state == "edit"),
        ]));
        page.push(form.into());
        return page;
    }
    let accounts: [(&str, &[(&str, &str)]); 2] = if vps {
        [
            (
                "Work",
                &[
                    ("work-claude", "Claude Code"),
                    ("work-codex-remote", "Codex"),
                    ("vega-antigravity", "Antigravity"),
                ],
            ),
            ("Personal", &[("personal-codex-remote", "Codex")]),
        ]
    } else {
        [
            (
                "Work",
                &[
                    ("work-codex", "Codex"),
                    ("studio-claude", "Claude Code"),
                    ("studio-antigravity", "Antigravity"),
                ],
            ),
            (
                "Personal",
                &[
                    ("personal-claude", "Claude Code"),
                    ("personal-codex", "Codex"),
                ],
            ),
        ]
    };
    for (account, profiles) in accounts {
        let gone = |id: &str| state == "gone" && id == "studio-claude";
        let shown: Vec<_> = profiles.iter().filter(|(id, _)| !gone(id)).collect();
        let options: Vec<_> = shown.iter().map(|(id, _)| *id).collect();
        let pick = (options.len() > 1).then(|| {
            let title = format!("Default {account} profile");
            Pick::new(title, Some(0), names(&options)).enabled(!phone)
        });
        let rows = profiles.iter().map(|(id, tool)| {
            let note = if gone(id) {
                format!("{tool} · Removed from launcher")
            } else if options.first() == Some(id) {
                format!("{tool} · Default")
            } else {
                (*tool).to_owned()
            };
            let mut row = Row::new(*id).mark(Mark::Agent(mark(tool))).note(note);
            if !gone(id) {
                let edit = Button::icon(Symbol::Pencil, format!("Edit {id}"), ());
                row = row.button(edit.when(!phone));
            }
            let take = if gone(id) { "Restore" } else { "Remove" };
            let take = words(Look::Text, take).label(format!("{take} {id}"));
            row.button(take.when(!phone)).into()
        });
        page.push(Block::new(account).pick(pick).lines(rows).into());
    }
    page.push(
        words(Look::Soft, "Add agent profile")
            .symbol(Symbol::Plus)
            .when(!phone)
            .into(),
    );
    page.push(Part::Small(vec![
        Word::Plain("Changes apply to future launches. Open terminals and ".into()),
        Word::Link("connected tools".into(), ()),
        Word::Plain(" keep their profiles.".into()),
    ]));
    page
}

fn terminal<'a>(scene: Scene) -> Page<'a> {
    let size = match (scene.state, scene.phone) {
        ("least", _) => 11,
        (_, true) => 13,
        _ => 14,
    };
    let sizes = End::Group(vec![
        End::Button(
            words(Look::Outline, "−")
                .label("Smaller text")
                .when(size > 11),
        ),
        End::Strong(format!("{size} px")),
        End::Button(words(Look::Outline, "+").label("Bigger text")),
    ]);
    let hex = |[r, g, b]: [u8; 3]| Color32::from_rgb(r, g, b);
    vec![
        Block::new("Tasks")
            .line(
                Row::new("Sort tasks by subject")
                    .note("Group related items in your open tasks.")
                    .switch(false, on()),
            )
            .into(),
        Block::new("Terminal")
            .line(Row::new("Text size").end(sizes))
            .line(Line::Screen(Screen {
                size: size as f32,
                fill: hex([0x10, 0x14, 0x1d]),
                ink: hex([0xdc, 0xe0, 0xed]),
                mark: hex([0xa7, 0xda, 0xff]),
                prompt: "PS storefront>".into(),
                command: "git status".into(),
                answer: "On branch build".into(),
            }))
            .line(
                Row::new("Terminal groups")
                    .note("Start a shell or agent from a pinned folder.")
                    .button(words(Look::Text, "Sessions")),
            )
            .into(),
    ]
}

fn usage<'a>(p: &'static Palette, scene: Scene) -> Page<'a> {
    let pc = scene.state == "pc";
    let nice = |tokens: u32| format!("{},{:03}", tokens / 1000, tokens % 1000);
    let rows = [
        ("Codex", false, 42, 81_000, 45_000, "3 days"),
        ("Claude Code", false, 61, 63_300, 33_500, "2 days"),
        ("Codex", true, 14, 14_600, 0, "5 days"),
    ];
    let all: u32 = rows
        .iter()
        .map(|row| row.3 + if pc { 0 } else { row.4 })
        .sum();
    let computers = ["All devices", "Studio PC", "VEGA"];
    let mut page = vec![
        Part::Seg(Seg {
            label: "Usage devices".into(),
            chosen: usize::from(pc),
            options: computers.map(|name| (name.to_owned(), None, ())).into(),
        }),
        Part::Total(
            "Last 7 days · Sample usage".into(),
            format!("{} tokens", nice(all)),
            "Usage adds up by device. Each verified account’s limit appears once, even when several computers use it.".into(),
        ),
    ];
    for (name, personal, percent, here, there, days) in rows {
        let there = if pc { 0 } else { there };
        let account = if personal { "Personal" } else { "Work" };
        let mut parts = vec![(MONITOR, format!("Studio PC · {}", nice(here)))];
        if there > 0 {
            parts.push((Symbol::Server, format!("VEGA · {}", nice(there))));
        }
        page.push(Part::Usage(settings::Usage {
            mark: mark(name),
            name: name.into(),
            account: Some((account.into(), sample::account(p, personal))),
            total: nice(here + there),
            limits: vec![Limit {
                used: percent as f32 / 100.,
                words: format!("{percent}% of account limit"),
                resets: format!("Resets in {days}"),
            }],
            parts,
            note: String::new(),
        }));
    }
    let shares = names(&["0%", "10%", "20%", "30%", "40%", "50%"]);
    page.push(
        Block::default()
            .line(
                Row::new("Keep in reserve")
                    .note("Automatic tasks keep at least 10% available.")
                    .pick(Some(2), shares),
            )
            .into(),
    );
    page
}

/// The page as the app draws it, with made-up microphones and nothing saved.
fn voice() -> (VoiceState, Vec<Microphone>) {
    let state = VoiceState {
        settings: VoiceSettings {
            press: Hold,
            ..VoiceSettings::default()
        },
        vocabulary: Vocabulary::default(),
        speech: SpeechState::Asleep,
        online: None,
        editor: None,
        setup: None,
    };
    let microphones = ["Built-in microphone", "Headset"].map(|name| Microphone {
        id: name.into(),
        name: name.into(),
    });
    (state, microphones.into())
}

fn plain<'a>(words: &str) -> Part<'a> {
    Part::Small(vec![Word::Plain(words.into())])
}

fn keys<'a>(scene: Scene) -> Page<'a> {
    let own = [
        ("Show Togle", "Alt+Space"),
        ("Quick task", "Alt+T"),
        ("Dictate", "Ctrl+Space"),
    ]
    .map(|(name, keys)| {
        let press = matches!(scene.state, "press" | "used") && name == "Quick task";
        let keys = if press { "Press keys…" } else { keys };
        Row::new(name)
            .button(words(Look::Outline, keys).label(format!("Change {name}")))
            .into()
    });
    let inside = [
        ("Search and commands", "Ctrl K"),
        ("Ask Geni", "Alt G"),
        (
            "Today, Tasks, Sessions, Inbox, Calendar, Devices",
            "Alt 1–6",
        ),
        ("Close panel or leave focus mode", "Esc"),
        ("Commands in terminal", "Ctrl Shift P"),
        ("Split right", "Ctrl Shift D"),
        ("Split down", "Ctrl Shift E"),
        ("Focus terminal", "Ctrl Shift M"),
        ("Find in terminal", "Ctrl Shift F"),
        ("Command history", "↑ / ↓"),
    ]
    .map(|(name, keys)| Row::new(name).end(End::Keys(keys.into())).into());
    let mut own = Block::new("Desktop shortcuts").lines(own);
    if scene.state == "used" {
        own = own.line(Line::Small("Already assigned to another action.".into()));
    }
    vec![
        own.into(),
        Block::new("Inside Togle").lines(inside).into(),
        plain("Desktop key assignments are simulated. Browser shortcuts may take precedence."),
    ]
}

fn updates<'a>(scene: Scene) -> Page<'a> {
    let checked = scene.state == "checked";
    let (name, install) = if scene.phone {
        ("Togle for Android", names(&["Ask me", "Automatically"]))
    } else {
        (
            "Togle Native Dev",
            names(&["On quit", "When idle", "Ask me"]),
        )
    };
    let (note, check) = if checked {
        ("Up to date in this preview.", "Check again")
    } else {
        ("No checks yet.", "Check now")
    };
    vec![
        Block::new("Software updates")
            .line(
                Row::new(name)
                    .note("Astra · Preview build")
                    .end(End::Symbol(Symbol::CheckCircle)),
            )
            .line(Row::new("Install updates").pick(Some(0), install))
            .line(
                Row::new("Update check")
                    .note(note)
                    .button(words(Look::Soft, check)),
            )
            .into(),
        plain("Checking here simulates a result. Your installed app stays open."),
    ]
}

/// What someone typed on a page.
#[derive(Default)]
struct Typed {
    name: String,
    first: String,
    second: String,
}

impl Typed {
    fn of(state: &str) -> Self {
        let (first, second) = match state {
            "custom" => ("My agent", ""),
            "edit" => ("work-codex", ""),
            "taken" => ("studio-claude", ""),
            "skill-typed" => ("brief", "Summarize my open tasks in three lines."),
            _ => ("", ""),
        };
        Self {
            name: "Geni".into(),
            first: first.into(),
            second: second.into(),
        }
    }
}

fn page<'a>(p: &'static Palette, scene: Scene, typed: &'a mut Typed) -> Page<'a> {
    match scene.section {
        Section::General => general(scene),
        Section::Account => account(scene),
        Section::Tools if scene.phone => shared_tools(p),
        Section::Tools => tools(scene),
        Section::Devices => devices(scene),
        Section::Geni => geni(scene, typed),
        Section::Profiles => profiles(scene, typed),
        Section::Terminal => terminal(scene),
        Section::Usage => usage(p, scene),
        Section::Voice => unreachable!("it has presses of its own"),
        Section::Keys => keys(scene),
        Section::Updates => updates(scene),
    }
}

/// One picture: where someone is, and what they did there.
struct Picture {
    shot: Shot,
    section: Section,
    state: &'static str,
    end: bool,
    place: fn(&mut Place),
}

fn show(studio: &Studio, picture: Picture) {
    let Picture {
        shot,
        section,
        state,
        end,
        place: change,
    } = picture;
    let (phone, narrow) = (shot.phone, shot.phone || shot.size[0] < 740.);
    let mut place = Place::new(section, false);
    change(&mut place);
    let mut typed = Typed::of(state);
    let (voice_state, microphones) = voice();
    let mut form = VoiceForm::default();
    let mut frames = 0;
    studio.shot(shot, |ctx| {
        frames += 1;
        let p = theme::palette(&ctx.style().visuals);
        let scene = Scene {
            section,
            state,
            phone,
            dark: p.dark,
        };
        let frame = settings::Frame {
            narrow,
            phone,
            foot: Some(("Offline preview · Sample data", "Preview")),
        };
        if section == Section::Voice {
            let view = VoiceView {
                state: &voice_state,
                microphones: &microphones,
                history: &[],
                answers: 0,
                problem: None,
            };
            put(ctx, &mut place, frame, form.page(&view), end);
        } else {
            put(ctx, &mut place, frame, page(p, scene, &mut typed), end);
        }
    });
}

/// Draws the page, at its end if a picture asks for that.
fn put<K: Clone>(
    ctx: &Context,
    place: &mut Place,
    frame: settings::Frame,
    mut parts: settings::Page<'_, K>,
    end: bool,
) {
    if end {
        // The end of the room below the last part.
        let below = if frame.narrow { -19. } else { -28. };
        let last = block()
            .at(None, None, Some(below), Some(0.))
            .w(1.)
            .h(1.)
            .reveal(Some(Align::BOTTOM));
        parts.push(settings::Part::Own(last));
    }
    settings::show(ctx, place, frame, parts);
}

pub fn draw(studio: &Studio) {
    use Section::*;
    let small = |name| sized(name, [700., 900.]);
    let pages = [
        (desk("set-general"), General, "", false),
        (desk("set-account"), Account, "", false),
        (desk("set-account-ask"), Account, "ask", false),
        (desk("set-account-out"), Account, "out", false),
        (desk("set-account-add"), Account, "add", false),
        (desk("set-account-used"), Account, "used", false),
        (desk("set-account-end"), Account, "end", true),
        (desk("set-tools"), Tools, "", false),
        (desk("set-missing"), Tools, "missing", false),
        (desk("set-expired"), Tools, "expired", false),
        (desk("set-offline"), Tools, "offline", false),
        (desk("set-devices"), Devices, "", false),
        (desk("set-devices-end"), Devices, "", true),
        (desk("set-devices-vps"), Devices, "vps", false),
        (desk("set-devices-phone"), Devices, "phone", false),
        (desk("set-devices-off"), Devices, "off", false),
        (desk("set-devices-pair"), Devices, "pair", true),
        (desk("set-devices-recover"), Devices, "recover", true),
        (desk("set-devices-remove"), Devices, "remove", true),
        (desk("set-geni"), Geni, "", false),
        (desk("set-geni-end"), Geni, "", true),
        (desk("set-geni-skill"), Geni, "skill", true),
        (desk("set-geni-skill-typed"), Geni, "skill-typed", true),
        (desk("set-profiles"), Profiles, "", false),
        (desk("set-profiles-end"), Profiles, "", true),
        (desk("set-profiles-vps"), Profiles, "vps", false),
        (desk("set-profiles-add"), Profiles, "add", false),
        (desk("set-profiles-custom"), Profiles, "custom", false),
        (desk("set-profiles-edit"), Profiles, "edit", false),
        (desk("set-profiles-taken"), Profiles, "taken", false),
        (desk("set-profiles-gone"), Profiles, "gone", false),
        (desk("set-terminal"), Terminal, "", false),
        (desk("set-terminal-least"), Terminal, "least", false),
        (desk("set-usage"), Usage, "", false),
        (desk("set-usage-pc"), Usage, "pc", false),
        (desk("set-usage-end"), Usage, "", true),
        (desk("set-voice"), Voice, "", false),
        (desk("set-voice-end"), Voice, "", true),
        (desk("set-keys"), Keys, "", false),
        (desk("set-keys-end"), Keys, "", true),
        (desk("set-keys-press"), Keys, "press", false),
        (desk("set-keys-used"), Keys, "used", false),
        (desk("set-updates"), Updates, "", false),
        (desk("set-updates-checked"), Updates, "checked", false),
        (small("mid-general"), General, "", false),
        (small("mid-account"), Account, "", false),
        (small("mid-account-ask"), Account, "ask", false),
        (small("mid-account-add"), Account, "add", false),
        (small("mid-tools"), Tools, "", false),
        (small("mid-devices"), Devices, "", false),
        (small("mid-devices-end"), Devices, "", true),
        (small("mid-devices-phone"), Devices, "phone", false),
        (small("mid-geni"), Geni, "", false),
        (small("mid-geni-end"), Geni, "", true),
        (small("mid-geni-skill"), Geni, "skill", true),
        (small("mid-profiles"), Profiles, "", false),
        (small("mid-profiles-add"), Profiles, "add", false),
        (small("mid-profiles-end"), Profiles, "", true),
        (small("mid-terminal"), Terminal, "", false),
        (small("mid-usage"), Usage, "", false),
        (small("mid-usage-end"), Usage, "", true),
        (small("mid-voice"), Voice, "", false),
        (small("mid-voice-end"), Voice, "", true),
        (small("mid-keys"), Keys, "", false),
        (small("mid-keys-end"), Keys, "", true),
        (small("mid-updates"), Updates, "", false),
        (phone("small-general"), General, "", false),
        (phone("small-account"), Account, "", false),
        (phone("small-account-ask"), Account, "ask", false),
        (phone("small-account-add"), Account, "add", false),
        (phone("small-tools"), Tools, "", false),
        (phone("small-devices"), Devices, "", false),
        (phone("small-devices-end"), Devices, "", true),
        (phone("small-devices-phone"), Devices, "phone", false),
        (phone("small-devices-phone"), Devices, "phone", false),
        (phone("small-geni"), Geni, "", false),
        (phone("small-profiles"), Profiles, "", false),
        (phone("small-profiles-end"), Profiles, "", true),
        (phone("small-terminal"), Terminal, "", false),
        (phone("small-usage"), Usage, "", false),
        (phone("small-usage-end"), Usage, "", true),
        (phone("small-voice"), Voice, "", false),
        (phone("small-voice-end"), Voice, "", true),
        (phone("small-keys"), Keys, "", false),
        (phone("small-keys-end"), Keys, "", true),
        (phone("small-updates"), Updates, "", false),
    ];
    for (shot, section, state, end) in pages {
        let place = |_: &mut Place| {};
        show(
            studio,
            Picture {
                shot,
                section,
                state,
                end,
                place,
            },
        );
    }
    let list: fn(&mut Place) = Place::list;
    let terms: fn(&mut Place) = |place| place.turn("names and terms");
    let models: fn(&mut Place) = |place| place.turn("Local speech models");
    let open: fn(&mut Place) = |place| place.turn("tools of Work");
    let places = [
        (
            desk("desk-settings"),
            General,
            false,
            (|_| {}) as fn(&mut Place),
        ),
        (desk("set-voice-terms"), Voice, false, terms),
        (desk("set-voice-models"), Voice, false, models),
        (phone("phone-settings"), General, false, list),
        (small("mid-list"), General, false, list),
        (desk("set-search"), General, false, |place| {
            place.search("account");
        }),
        (desk("set-search-none"), General, false, |place| {
            place.search("printer");
        }),
        (phone("small-search"), General, false, |place| {
            place.list();
            place.search("theme");
        }),
        (desk("set-tools-open"), Tools, false, open),
        (desk("set-tools-end"), Tools, true, open),
        (small("mid-tools-open"), Tools, false, open),
        (small("mid-tools-end"), Tools, true, open),
    ];
    for (shot, section, end, place) in places {
        show(
            studio,
            Picture {
                shot,
                section,
                state: "",
                end,
                place,
            },
        );
    }
}
