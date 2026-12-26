use crate::{Studio, desk, phone, sized};
use eframe::egui::Context;
use togle_native_terminal::{
    pages::{
        team::{command, editor, editor::Agent, review},
        tree::{
            form::{Choices, Fields},
            start,
        },
    },
    ui::AgentMark,
    view,
};
use togle_session::team::{CHILD_REQUIRED, only_child};

const PURPOSE: &str = "Check the CSV export and staging results before Maya’s 3 PM call.";
const FIX: &str = "Verify the CSV date fix and report the local test results.";
const CHECK: &str = "Check staging and report any failing export cases.";
const RESULT: &str = "Storefront on My computer reported “Tokyo, Berlin and New York now match the report. 18 tests passed. No files were published.”";

fn agent(tool: &str, title: &str, detail: &str) -> Agent {
    let name = if tool == "codex" {
        "Codex"
    } else {
        "Claude Code"
    };
    Agent {
        mark: AgentMark::of(tool, name),
        title: title.into(),
        detail: format!("{name} · {detail}"),
    }
}

pub fn draw(studio: &Studio) {
    starts(studio);
    editors(studio);
    reviews(studio);
    commands(studio);
}

/// What the dialog is about in a picture.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    New,
    Convert,
    Edit,
}

/// What someone did in the form before the picture.
#[derive(Clone, Copy, Default)]
struct Form {
    name: &'static str,
    chosen: &'static [&'static str],
    drafts: usize,
    /// Where the session starts shows.
    open: bool,
    /// Friday release has no other child.
    last: bool,
    /// This device doesn't see Release checks.
    hidden: bool,
    /// Two sessions are on the other computer.
    far: bool,
    /// No agent can be linked.
    nobody: bool,
}

const PLACE: &str = "My computer · storefront · Work · Codex";

fn setup(words: &str, open: bool) -> editor::Setup {
    editor::Setup {
        words: words.into(),
        open,
        projects: Choices::new(["My computer · storefront · Work"], Some(0)),
        profiles: Choices::new(["Codex"], Some(0)),
    }
}

/// New session with a terminal or an agent.
fn starts(studio: &Studio) {
    let start = |kind: start::Kind| {
        move |ctx: &Context| {
            let mut page = start::Start {
                place: None,
                kind,
                kinds: start::Kind::ALL.to_vec(),
                folders: Choices::new(["My computer · storefront · Work"], Some(0)),
                name: Some("storefront 2".into()),
                agents: Choices::new(["Codex"], Some(0)),
                mark: Some(AgentMark::of("codex", "Codex")),
                program: String::new(),
                arguments: String::new(),
                note: None,
                warning: None,
                ready: true,
                waits: false,
            };
            let form = Fields::new(ctx);
            let dialog = start::dialog(form, &mut page);
            view::dialog(ctx, start::id(), form.narrow, dialog);
        }
    };
    let agent = start::Kind::Agent;
    studio.shot(desk("desk-team-new-terminal"), start(start::Kind::Terminal));
    studio.shot(desk("desk-team-new-agent"), start(agent));
    studio.shot(sized("desk-team-700-new-agent", [700., 800.]), start(agent));
    studio.shot(phone("phone-team-new-agent"), start(agent));
}

fn editors(studio: &Studio) {
    let edit = |kind: Kind, form: Form| {
        let (mut name, mut purpose) = (form.name.to_owned(), String::new());
        if kind == Kind::Edit {
            purpose = PURPOSE.into();
        }
        let mut titles: Vec<String> = ["storefront 2", "storefront 3"]
            .into_iter()
            .take(form.drafts)
            .map(str::to_owned)
            .collect();
        // The newest child scrolls into view once.
        let mut first = true;
        move |ctx: &Context| {
            let scrolls = std::mem::take(&mut first);
            let far = form.far || kind == Kind::Convert;
            let api = match far {
                true => "Remote PC · api-server",
                false => "My computer · api-server",
            };
            let agents = [
                ("export", "codex", "Storefront", "My computer · storefront"),
                ("mobile", "claude", "Welcome screen", "My computer · web"),
                ("notes", "claude", "Release notes", "Remote PC · storefront"),
                ("api", "codex", "Release checks", api),
            ];
            let agents = agents
                .into_iter()
                .filter(|_| !form.nobody)
                .filter(|(key, ..)| match *key {
                    "export" => kind != Kind::Convert,
                    "notes" => far,
                    "api" => !form.hidden,
                    _ => true,
                })
                .map(|(key, tool, title, detail)| editor::Candidate {
                    key: key.into(),
                    agent: agent(tool, title, detail),
                    computer: "My computer".into(),
                    chosen: form.chosen.contains(&key),
                    access: editor::Access::Message,
                })
                .collect();
            let drafts = titles
                .iter_mut()
                .enumerate()
                .map(|(index, title)| editor::Draft {
                    key: index.to_string(),
                    title,
                    setup: setup(PLACE, false),
                    access: editor::Access::Message,
                    fresh: scrolls && index + 1 == form.drafts,
                })
                .collect::<Vec<_>>();
            let subject = match kind {
                Kind::New => editor::Subject::New(setup(PLACE, form.open)),
                Kind::Convert => editor::Subject::Agent(
                    agent("codex", "Storefront", "My computer · storefront"),
                    vec!["Friday release".into()],
                ),
                Kind::Edit => editor::Subject::Session(
                    agent("claude", "Friday release", "My computer · storefront"),
                    true,
                ),
            };
            let none = form.chosen.is_empty() && form.drafts == 0;
            let mut page = editor::Editor {
                subject,
                kinds: start::Kind::ALL.to_vec(),
                ready: !name.is_empty() && !none && !form.last,
                name: &mut name,
                purpose: &mut purpose,
                account: "Work".into(),
                drafts,
                adds: true,
                agents,
                problem: match kind {
                    _ if form.last => Some(only_child("Friday release")),
                    Kind::Edit if none && !form.hidden => Some(CHILD_REQUIRED.into()),
                    _ => None,
                },
                waits: false,
            };
            let fields = Fields::new(ctx);
            let tiny = fields.narrow && ctx.content_rect().width() <= 380.;
            let dialog = editor::dialog(fields, tiny, &mut page);
            view::dialog(ctx, editor::id(), fields.narrow, dialog);
        }
    };
    let new = Form {
        name: "Storefront team",
        ..Form::default()
    };
    let named = Form {
        name: "Storefront launch",
        chosen: &["export", "api"],
        ..Form::default()
    };
    let existing = Form {
        name: "Friday release",
        chosen: &["export", "api"],
        ..Form::default()
    };
    studio.shot(desk("desk-team-new"), edit(Kind::New, new));
    studio.shot(desk("desk-team-new-named"), edit(Kind::New, named));
    studio.shot(
        desk("desk-team-empty"),
        edit(
            Kind::New,
            Form {
                nobody: true,
                ..new
            },
        ),
    );
    studio.shot(
        desk("desk-team-new-child"),
        edit(Kind::New, Form { drafts: 2, ..new }),
    );
    studio.shot(
        desk("desk-team-new-setup"),
        edit(Kind::New, Form { open: true, ..new }),
    );
    let convert = Form {
        name: "Storefront",
        ..Form::default()
    };
    let alone = Form {
        last: true,
        ..convert
    };
    let nobody = Form {
        chosen: &[],
        ..existing
    };
    let hidden = Form {
        chosen: &["export"],
        hidden: true,
        ..existing
    };
    let small = |name| sized(name, [700., 800.]);
    studio.shot(desk("desk-team-convert"), edit(Kind::Convert, convert));
    studio.shot(desk("desk-team-last"), edit(Kind::Convert, alone));
    studio.shot(desk("desk-team-edit"), edit(Kind::Edit, existing));
    studio.shot(desk("desk-team-edit-none"), edit(Kind::Edit, nobody));
    studio.shot(small("desk-team-700-new"), edit(Kind::New, new));
    studio.shot(small("desk-team-700-convert"), edit(Kind::Convert, convert));
    studio.shot(small("desk-team-700-edit"), edit(Kind::Edit, existing));
    studio.shot(
        sized("desk-team-900-new", [900., 700.]),
        edit(Kind::New, new),
    );
    studio.shot(phone("phone-team-edit-hidden"), edit(Kind::Edit, hidden));
    let new = Form { far: true, ..new };
    let existing = Form {
        far: true,
        ..existing
    };
    studio.shot(phone("phone-team-new"), edit(Kind::New, new));
    studio.shot(
        phone("phone-team-new-child"),
        edit(Kind::New, Form { drafts: 1, ..new }),
    );
    studio.shot(phone("phone-team-edit"), edit(Kind::Edit, existing));
    for shot in [
        desk("desk-team-return"),
        small("desk-team-700-return"),
        phone("phone-team-return"),
    ] {
        studio.shot(shot, |ctx| {
            editor::ask_return(ctx, true, false);
        });
    }
}

fn reviews(studio: &Studio) {
    let review = |from: bool, all: &'static [(usize, &'static str)], problem: Option<&str>| {
        let problem = problem.map(|words| (words.to_owned(), words.contains("expired")));
        let mut texts: Vec<String> = all.iter().map(|(_, text)| (*text).into()).collect();
        if from {
            texts[0] = format!("{RESULT}\n\n{CHECK}");
        }
        move |ctx: &Context| {
            let agents = [
                ("export", "Storefront", "My computer · storefront"),
                ("api", "Release checks", "My computer · api-server"),
            ];
            let agents = all
                .iter()
                .zip(&mut texts)
                .map(|((index, _), text)| {
                    let (key, title, detail) = agents[*index];
                    review::Recipient {
                        key: key.into(),
                        agent: agent("codex", title, detail),
                        chosen: true,
                        closed: None,
                        text,
                    }
                })
                .collect();
            let mut page = review::Review {
                from: from.then(|| agent("codex", "Storefront", "My computer")),
                agents,
                ready: problem.is_none(),
                problem: problem.clone(),
                waits: false,
            };
            let form = Fields::new(ctx);
            let window = ctx.content_rect().size();
            let dialog = review::dialog(form, window, &mut page);
            view::dialog(ctx, review::id(), form.narrow, dialog);
        }
    };
    const BOTH: &[(usize, &str)] = &[(0, FIX), (1, CHECK)];
    const EMPTY: &[(usize, &str)] = &[(0, " "), (1, CHECK)];
    const ONE: &[(usize, &str)] = &[(0, FIX)];
    const AGAIN: &[(usize, &str)] = &[(0, "Please recheck the local CSV examples.")];
    const OTHER: &[(usize, &str)] = &[(1, CHECK)];
    let blank = "Write a message for each selected agent.";
    let expired = "The review expired. Check the latest messages before sending.";
    studio.shot(desk("desk-team-review"), review(false, BOTH, None));
    studio.shot(
        desk("desk-team-review-empty"),
        review(false, EMPTY, Some(blank)),
    );
    studio.shot(desk("desk-team-review-one"), review(false, ONE, None));
    studio.shot(desk("desk-team-handoff"), review(true, OTHER, None));
    studio.shot(
        desk("desk-team-expired"),
        review(false, AGAIN, Some(expired)),
    );
    let small = |name| sized(name, [700., 800.]);
    studio.shot(small("desk-team-700-review"), review(false, BOTH, None));
    studio.shot(small("desk-team-700-handoff"), review(true, OTHER, None));
    studio.shot(phone("phone-team-review"), review(false, BOTH, None));
    studio.shot(phone("phone-team-handoff"), review(true, OTHER, None));
}

fn commands(studio: &Studio) {
    let command = |ctx: &Context| {
        command::show(
            ctx,
            &command::Command {
                request: (0, 0),
                agent: agent("claude", "Release notes", "Remote PC · Work"),
                computer: "Remote PC".into(),
                folder: "~/projects/storefront".into(),
                command: "git diff -- docs/release-notes.md".into(),
                edits: false,
                title: "Inspect draft release notes".into(),
                about: "This reads the local changes in docs/release-notes.md. It leaves the file unchanged and publishes nothing.".into(),
                note: None,
                warning: Some("The output may include unpublished release details. Check who can view this terminal.".into()),
                hides: false,
                approve: true,
                deny: true,
                waits: false,
            },
        );
    };
    studio.shot(desk("desk-team-command"), command);
    studio.shot(sized("desk-team-700-command", [700., 800.]), command);
    studio.shot(phone("phone-team-command"), command);
    let yolo = |pending: bool| {
        move |ctx: &Context| {
            let (place, title, agent, folder) = if pending {
                (
                    "Remote PC · Work",
                    "Release notes",
                    "Claude Code · work-claude",
                    "~/projects/storefront",
                )
            } else {
                (
                    "My computer · Work",
                    "Welcome screen",
                    "Claude Code · local-claude",
                    "D:\\Projects\\web",
                )
            };
            command::ask_yolo(
                ctx,
                &command::Yolo {
                    session: 0,
                    place: place.into(),
                    title: title.into(),
                    mark: Some(AgentMark::of("claude", "Claude Code")),
                    agent: agent.into(),
                    folder: folder.into(),
                    claude: true,
                    pending: pending
                        .then(|| command::Included {
                            request: 0,
                            edits: false,
                            command: "git diff -- docs/release-notes.md".into(),
                            about: vec![
                                "Shows changes to the release notes. The preview records an approval only."
                                    .into(),
                            ],
                        })
                        .into_iter()
                        .collect(),
                    decides: None,
                    ends: pending,
                },
            );
        }
    };
    studio.shot(desk("desk-team-yolo"), yolo(true));
    studio.shot(desk("desk-team-yolo-question"), yolo(false));
    studio.shot(phone("phone-team-yolo"), |ctx| {
        command::no_yolo(ctx, "On the managing computer, open Settings and connections → Devices & access → My computer. Allow phone terminal input and Allow YOLO on phone are separate permissions.");
    });
}
