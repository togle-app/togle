use super::still;
use crate::{Studio, desk, phone};
use eframe::egui::{
    Context, Id,
    text::{CCursor, CCursorRange},
    text_edit::TextEditState,
};
use togle_native_terminal::{
    pages::tree::{Starters, ask, folders, form::*, link, start, task},
    ui::{AgentMark, Symbol},
    view,
};

fn mark(tool: &str) -> Option<AgentMark> {
    Some(AgentMark::of(tool, tool))
}

/// Puts the cursor into a field and selects all of it, as a browser does.
fn selected(ctx: &Context, field: Id, words: &str) {
    ctx.memory_mut(|memory| memory.request_focus(field));
    let mut state = TextEditState::load(ctx, field).unwrap_or_default();
    let all = CCursorRange::two(CCursor::new(0), CCursor::new(words.chars().count()));
    state.cursor.set_char_range(Some(all));
    state.store(ctx, field);
}

pub fn draw(studio: &Studio) {
    starts(studio);
    pins(studio);
    tasks(studio);
    links(studio);
}

/// The dialog alone. The page behind it is not part of the comparison.
fn start(mut page: start::Start, focus: bool) -> impl FnMut(&Context) {
    move |ctx| {
        still(ctx);
        let form = Fields::new(ctx);
        if focus {
            selected(
                ctx,
                start::title(),
                page.name.as_deref().unwrap_or_default(),
            );
        }
        view::dialog(
            ctx,
            start::id(),
            form.narrow,
            start::dialog(form, &mut page),
        );
    }
}

fn starts(studio: &Studio) {
    let new = || start::Start {
        place: None,
        kind: start::Kind::Agent,
        kinds: start::Kind::ALL.to_vec(),
        folders: Choices::new(["Studio PC · storefront · Work"], Some(0)),
        name: Some("storefront 2".into()),
        agents: Choices::new(["Codex · work-codex"], Some(0)),
        mark: mark("codex"),
        program: String::new(),
        arguments: String::new(),
        note: None,
        warning: None,
        ready: true,
        waits: false,
    };
    let terminal = || start::Start {
        kind: start::Kind::Terminal,
        ..new()
    };
    let place = Place {
        symbol: Symbol::Monitor,
        computer: "Studio PC".into(),
        account: "Work".into(),
        folder: "storefront".into(),
        path: "D:\\Projects\\storefront".into(),
    };
    let there = |page: start::Start| start::Start {
        place: Some(place.clone()),
        ..page
    };
    let offline = start::Start {
        folders: Choices::new(["VEGA · api-server · Work"], Some(0)),
        name: Some("api-server".into()),
        agents: Choices::new(["Claude Code · work-claude"], Some(0)),
        mark: mark("claude"),
        warning: Some("This computer is offline or terminal input is off.".into()),
        ready: false,
        ..new()
    };
    studio.shot(desk("tree-new-session"), start(new(), false));
    studio.shot(desk("tree-new-session-focus"), start(new(), true));
    studio.shot(desk("tree-new-session-terminal"), start(terminal(), false));
    studio.shot(desk("tree-new-session-offline"), start(offline, false));
    studio.shot(desk("tree-new-agent"), start(there(new()), false));
    studio.shot(desk("tree-new-terminal"), start(there(terminal()), false));
    studio.shot(phone("tree-phone-new-session"), start(new(), false));
    let shell = there(terminal());
    studio.shot(phone("tree-phone-new-terminal"), start(shell, false));
}

fn pins(studio: &Studio) {
    let accounts = || Choices::new(["Work", "Personal"], Some(0));
    let pinned =
        |folder: &str, path: &str, computer: &str, can: Result<(), String>| folders::Pinned {
            name: folder.into(),
            path: path.into(),
            accounts: accounts(),
            chosen: false,
            starters: Starters {
                folder: folder.into(),
                computer: computer.into(),
                terminal: can.clone(),
                agent: can,
            },
        };
    let new = || folders::Folders {
        computer: "Studio PC".into(),
        pinned: vec![pinned(
            "storefront",
            "D:\\Projects\\storefront",
            "Studio PC",
            Ok(()),
        )],
        recent: vec![
            "D:\\Projects\\web".into(),
            "D:\\Projects\\experiments".into(),
        ],
        path: String::new(),
        hint: "D:\\Projects\\my-project".into(),
        accounts: accounts(),
        help: "Demo paths only. Folder shortcuts are saved in this browser.".into(),
        warning: None,
        browse: false,
        open: true,
        ready: false,
    };
    let known = || folders::Folders {
        path: "storefront".into(),
        help: "Already pinned on this computer.".into(),
        ..new()
    };
    let offline = || folders::Folders {
        computer: "VEGA".into(),
        pinned: vec![pinned(
            "api-server",
            "~/projects/api-server",
            "VEGA",
            Err("Offline or terminal input is off".into()),
        )],
        recent: vec!["~/projects/storefront".into()],
        hint: "~/projects/my-project".into(),
        warning: Some(
            "Reconnect this device or allow terminal control to launch a session.".into(),
        ),
        open: false,
        ..new()
    };
    let show = |mut page: folders::Folders| {
        move |ctx: &Context| {
            still(ctx);
            let form = Fields::new(ctx);
            view::dialog(
                ctx,
                folders::id(),
                form.narrow,
                folders::dialog(form, &mut page),
            );
        }
    };
    studio.shot(desk("tree-folders"), show(new()));
    studio.shot(desk("tree-folders-known"), show(known()));
    studio.shot(desk("tree-folders-offline"), show(offline()));
    studio.shot(phone("tree-phone-folders"), show(new()));
}

/// What stands in the fields of a new task.
struct Draft {
    title: &'static str,
    name: &'static str,
    details: &'static str,
    /// The name has the cursor.
    focus: bool,
    /// The task exists already.
    review: bool,
    /// It comes from an email.
    mail: bool,
    device: &'static str,
    account: &'static str,
    home: &'static str,
    kept: Option<&'static str>,
    agent: bool,
    groups: bool,
    offline: bool,
    verb: &'static str,
    /// The details are open, and the session of the agent.
    open: bool,
    session: bool,
}

fn tasks(studio: &Studio) {
    let show = |draft: Draft| {
        move |ctx: &Context| {
            still(ctx);
            let form = Fields::new(ctx);
            let (mut name, mut details) = (draft.name.to_owned(), draft.details.to_owned());
            if draft.focus {
                selected(ctx, task::name(), &name);
            }
            let mut folder = "storefront".to_owned();
            let groups = ["New group", "Local shell · experiments · Terminal"];
            let mut page = task::NewTask {
                title: draft.title,
                review: draft.review.then(|| task::Review {
                    place: "Studio PC · Work".into(),
                    title: "Check the checkout form".into(),
                    words: "Check the button on small screens".into(),
                }),
                name: &mut name,
                details: &mut details,
                asks: false,
                attach: false,
                files: vec![],
                sources: draft
                    .mail
                    .then(|| task::Source {
                        symbol: Symbol::Mail,
                        words: "Storefront launch review".into(),
                        account: Some("Work".into()),
                        remove: None,
                    })
                    .into_iter()
                    .collect(),
                devices: Choices::new([draft.device], Some(0)),
                accounts: Choices::new([draft.account], Some(0)),
                any_account: !draft.mail && draft.device != "This phone only",
                home: draft.home.into(),
                runs: None,
                kept: draft.kept.map(str::to_owned),
                agent: draft.agent,
                later: false,
                fixed: None,
                groups: if draft.groups {
                    Choices::new(groups, Some(0))
                } else {
                    Choices::default()
                },
                group: None,
                master: None,
                folder: &mut folder,
                settled: false,
                path: "D:\\Projects\\storefront".into(),
                folders: Choices::default(),
                shelves: Choices::default(),
                agents: Choices::new(["Codex · work-codex"], Some(0)),
                mark: mark("codex"),
                notes: vec![],
                trouble: draft.offline.then(|| task::Trouble {
                    words: "This device is offline or access is off.".into(),
                    offer: Some("Check devices".into()),
                }),
                clear: false,
                ready: draft.review || !draft.name.is_empty(),
                waits: false,
                verb: draft.verb.into(),
            };
            let folded = task::Folded {
                details: draft.open,
                session: draft.session,
                schedules: true,
            };
            let shown = task::dialog(form, &mut page, folded);
            view::dialog(ctx, task::id(), form.narrow, shown);
        }
    };
    let new = || Draft {
        title: "New task",
        name: "",
        details: "",
        focus: false,
        review: false,
        mail: false,
        device: "Studio PC",
        account: "Work",
        home: "Studio PC",
        kept: None,
        agent: false,
        groups: false,
        offline: false,
        verb: "Create task",
        open: false,
        session: false,
    };
    let agent = || Draft {
        agent: true,
        groups: true,
        verb: "Create and start",
        ..new()
    };
    // The names are those of the pictures of the design.
    let mine = || Draft {
        device: "My computer",
        home: "My computer",
        ..new()
    };
    let named = || Draft {
        name: "Check the labels",
        ..mine()
    };
    studio.shot(desk("dlg-newtask"), show(mine()));
    studio.shot(desk("desk-sch-new"), show(mine()));
    let open = Draft {
        open: true,
        ..named()
    };
    studio.shot(desk("dlg-newtask-details"), show(open));
    let timed = Draft {
        name: "Review builds every weekday at 9 AM",
        verb: "Create task",
        ..mine()
    };
    studio.shot(desk("dlg-newtask-timed"), show(timed));
    let started = || Draft {
        open: true,
        agent: true,
        verb: "Create and start",
        ..named()
    };
    studio.shot(desk("dlg-newtask-agent"), show(started()));
    let shown = Draft {
        session: true,
        groups: true,
        ..started()
    };
    studio.shot(desk("dlg-newtask-agent-open"), show(shown));
    studio.shot(phone("dlg-newtask-phone"), show(mine()));
    let start = Draft {
        title: "Start task",
        review: true,
        verb: "Start task",
        ..agent()
    };
    studio.shot(desk("tree-start-task"), show(start));
    let private = Draft {
        device: "This phone only",
        account: "Personal",
        kept: Some(
            "Private checklist on this phone. To use an agent, review a copy for a computer later.",
        ),
        ..new()
    };
    studio.shot(phone("tree-phone-new-task-private"), show(private));
    let offline = Draft {
        device: "VEGA · Offline",
        home: "VEGA",
        offline: true,
        ..new()
    };
    studio.shot(desk("tree-new-task-offline"), show(offline));
}

fn links(studio: &Studio) {
    let place = |account: &str, folder: &str| Place {
        symbol: Symbol::Monitor,
        computer: "Studio PC".into(),
        account: account.into(),
        folder: folder.into(),
        path: format!("D:\\Projects\\{folder}"),
    };
    let show = |place: Place, written: &'static str, chosen: Option<&'static str>, runs: bool| {
        // The Geni session of the sample has its purpose in the instructions.
        let lead = written == "Friday release";
        move |ctx: &Context| {
            still(ctx);
            let form = Fields::new(ctx);
            let purpose = "Check the CSV export and staging results before Maya’s 3 PM call.";
            let purpose = if lead { purpose } else { "" };
            let (mut name, mut details) = (written.to_owned(), purpose.to_owned());
            let task = if chosen.is_some() {
                "Plan the weekend trip"
            } else {
                "Create a new task"
            };
            let mut page = link::LinkTask {
                place: place.clone(),
                tasks: Choices::new([task], Some(0)),
                instructions: chosen.map(str::to_owned),
                name: &mut name,
                details: &mut details,
                agents: Choices::new(["Claude Code · personal-claude"], Some(0)),
                mark: mark("claude"),
                master: runs.then(|| match lead {
                    true => task::Master {
                        mark: mark("claude").unwrap(),
                        name: "Claude Code · studio-claude".into(),
                        words: "This task belongs to the Geni session. Review assignments there."
                            .into(),
                    },
                    false => task::Master {
                        mark: mark("codex").unwrap(),
                        name: "Codex · work-codex".into(),
                        words: "This running agent will work on the task.".into(),
                    },
                }),
                note: (!runs).then(|| {
                    "The master agent opens in the first tab. Your existing terminals stay open."
                        .into()
                }),
                trouble: None,
                ready: true,
                waits: false,
            };
            view::dialog(ctx, link::id(), form.narrow, link::dialog(form, &mut page));
        }
    };
    let shell = || show(place("Personal", "experiments"), "Local shell", None, false);
    studio.shot(desk("tree-link-task"), shell());
    let words = "Compare train times, then check with Avery.";
    let existing = show(place("Personal", "experiments"), "", Some(words), false);
    studio.shot(desk("tree-link-existing"), existing);
    let master = show(place("Work", "storefront"), "storefront 2", None, true);
    studio.shot(desk("tree-link-master"), master);
    studio.shot(phone("tree-phone-link"), shell());
    let lead = show(place("Work", "storefront"), "Friday release", None, true);
    studio.shot(desk("tree-link-geni"), lead);

    let link = |title: &str, place: &str, tie: link::Tie| {
        let page = link::TaskLink {
            task: task::Review {
                place: place.into(),
                title: title.into(),
                words: String::new(),
            },
            tie,
            trouble: None,
            waits: false,
        };
        move |ctx: &Context| {
            still(ctx);
            let form = Fields::new(ctx);
            let id = Id::new("task-link");
            view::dialog(ctx, id, form.narrow, link::unlink(form, &page));
        }
    };
    let storefront = "Storefront · work-codex";
    let done = || link("Fix dates in CSV exports", storefront, link::Tie::Agent);
    studio.shot(desk("tree-unlink-task"), done());
    let release = "Release checks · work-codex-remote";
    let busy = link("Verify the Friday release", release, link::Tie::Working);
    studio.shot(desk("tree-unlink-busy"), busy);
    studio.shot(phone("tree-phone-unlink"), done());
    let lead = "Friday release · studio-claude";
    let lead = link("Check the checkout form", lead, link::Tie::Geni);
    studio.shot(desk("tree-unlink-geni"), lead);
    studio.shot(desk("tree-unlink-pending"), |ctx| {
        still(ctx);
        let form = Fields::new(ctx);
        let words = "Review the pending command in this terminal before unlinking the task.";
        let page = ask::notice(form, "Task link", words, None, ask::Answer::Close);
        view::dialog(ctx, Id::new("task-link"), form.narrow, page);
    });
}
