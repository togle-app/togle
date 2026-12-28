//! Drives the real tree with the keyboard and through its accessible names,
//! without a host and without anything that a terminal could get.
use super::{super::FOUND, *};
use crate::{
    devices::Reach,
    launcher::agents::plan::tests::{Fixture, host, session, shared},
};
use eframe::egui::{
    self, CentralPanel, Context, Event, Key, Modifiers, PlatformOutput, Pos2, RawInput, Rect,
    accesskit::{Action, ActionRequest, NodeId},
    vec2,
};
use std::cell::RefCell;
use togle_native_terminal::{
    pages::tree::{Filter, Kept},
    theme,
};
use togle_session::SharedAgentGroup;

fn control(output: &PlatformOutput, name: &str) -> Option<NodeId> {
    let update = output.accesskit_update.as_ref().unwrap();
    // A menu that opens another one ends with an arrow.
    let is = |own: Option<&str>| own.map(|own| own.trim_end_matches([' ', '⏵'])) == Some(name);
    let mut nodes = update.nodes.iter();
    let found = nodes.find(|(_, node)| is(node.label()) || is(node.value()));
    found.map(|(id, _)| *id)
}

/// Where a pointer would press this.
fn middle(output: &PlatformOutput, name: &str) -> Pos2 {
    let id = control(output, name).unwrap();
    let update = output.accesskit_update.as_ref().unwrap();
    let (_, node) = update.nodes.iter().find(|(own, _)| *own == id).unwrap();
    let place = node.bounds().unwrap();
    egui::pos2(
        ((place.x0 + place.x1) / 2.) as f32,
        ((place.y0 + place.y1) / 2.) as f32,
    )
}

struct Screen {
    ctx: Context,
    list: AgentList,
    fixture: Fixture,
    /// Menus and keys work in the page that stays, as in the window.
    kept: RefCell<Kept>,
}

#[derive(Default)]
struct Frame {
    output: PlatformOutput,
    act: Option<Act>,
    pressed: Vec<TreeAction>,
    /// The session that someone starts to drag.
    taken: Option<u64>,
}

impl Screen {
    fn new(fixture: Fixture) -> Self {
        let ctx = Context::default();
        theme::apply_desktop(&ctx);
        ctx.enable_accesskit();
        let list = AgentList {
            known: true,
            groups: fixture.groups.clone(),
            ..AgentList::default()
        };
        Self {
            ctx,
            list,
            fixture,
            kept: RefCell::default(),
        }
    }

    fn draw(&self, events: Vec<Event>) -> Frame {
        let input = RawInput {
            events,
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(420., 700.))),
            ..Default::default()
        };
        let plan = self.fixture.plan(Default::default(), "", Filter::All);
        let mut paired = PairedSessions::default();
        let mut frame = Frame::default();
        let output = self.ctx.run(input, |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                let p = theme::palette(ui.visuals());
                let place = Rect::from_min_size(Pos2::ZERO, vec2(240., 700.));
                let seen = self.kept.borrow_mut().show(ui, place, p, &plan.tree);
                let about = About {
                    leads: &[],
                    session_tools: true,
                    rows: &self.fixture.rows,
                    tasks: &TaskPanel::default(),
                    paired: &mut paired,
                };
                frame.act = self.list.chosen(&seen, &plan, &about, true);
                let taken = self.list.taken(&seen, &plan, about.rows);
                frame.taken = taken.map(|row| row.id);
                frame.pressed = seen.actions;
            });
        });
        frame.output = output.platform_output;
        frame
    }

    fn ask(&self, name: &str, action: Action) -> Frame {
        let output = self.draw(vec![]).output;
        let target = control(&output, name).unwrap_or_else(|| panic!("nothing is called {name}"));
        self.draw(vec![Event::AccessKitActionRequest(ActionRequest {
            target,
            action,
            data: None,
        })])
    }

    /// Opens the menu of a row with the keyboard.
    fn menu(&self, row: &str) -> PlatformOutput {
        self.ask(row, Action::Focus);
        let frame = self.draw(vec![Event::Key {
            key: Key::F10,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::SHIFT,
        }]);
        assert!(frame.pressed.is_empty(), "the key opened the row itself");
        self.draw(vec![]).output
    }

    fn choose(&self, words: &str) -> Act {
        let frame = self.ask(words, Action::Click);
        assert!(frame.pressed.is_empty());
        frame
            .act
            .unwrap_or_else(|| panic!("nothing followed {words}"))
    }
}

fn paired_groups() -> Fixture {
    let group = |member, kind| {
        Some(SharedAgentGroup {
            member,
            kind,
            name: "Release".into(),
        })
    };
    let mut rows = vec![shared(1), shared(2)];
    rows[0].group = group(1, SharedGroupKind::Project);
    rows[1].group = group(2, SharedGroupKind::Custom);
    let mut fixture = Fixture {
        hosts: vec![(host("peer", "Server"), Reach::Online, rows)],
        ..Fixture::default()
    };
    fixture.access.projects = vec![1];
    fixture.access.editable = vec![2];
    fixture
}

#[test]
fn same_named_paired_groups_keep_authority_and_targets_separate() {
    let mut screen = Screen::new(paired_groups());
    let first = screen.menu("Release · #1 on Server");
    assert!(control(&first, "Rename group").is_none());
    let next = screen.choose("New task");
    assert!(
        matches!(next, Act::Go(Destination::PairedTask(t)) if t.device == "peer" && t.group.member == 1 && t.start && !t.edit)
    );
    let second = screen.menu("Release · #2 on Server");
    assert!(control(&second, "New task").is_none());
    assert!(control(&second, "New agent").is_none());
    assert!(control(&second, "Rename group").is_some());
    let remove = screen.choose("Remove group");
    assert!(
        matches!(remove, Act::Edit(Subject::Shared { target, remove: true }, _) if target.group.member == 2 && !target.start && target.edit)
    );
    // Its computer went away, and with it the right to change anything.
    screen.fixture.access.projects.clear();
    screen.fixture.access.editable.clear();
    let gone = screen.menu("Release · #1 on Server");
    for words in ["New task", "Rename group", "Remove group"] {
        assert!(control(&gone, words).is_none(), "{words}");
    }
}

#[test]
fn moving_a_paired_session_targets_one_group_and_opens_nothing() {
    let screen = Screen::new(paired_groups());
    let menu = screen.menu("Task 1, Agent, Claude Code, Idle");
    assert!(control(&menu, "Move to Release · #1").is_none());
    let moved = screen.choose("Move to Release · #2");
    assert!(
        matches!(moved, Act::Move(t, 1) if t.device == "peer" && t.group.member == 2 && t.revision == "f".repeat(64))
    );
}

#[test]
fn a_session_can_be_named_moved_and_put_away() {
    let mut fixture = Fixture {
        rows: vec![session(1, "/work/app"), session(2, "/work/web")],
        ..Fixture::default()
    };
    fixture.groups.version = 4;
    let mut screen = Screen::new(fixture);
    let row = "Work 1, Agent, Claude Code, Work, Idle";
    screen.menu(row);
    let partner = screen.choose("Agent messages");
    assert!(matches!(partner, Act::Go(Destination::Partners(1))));
    screen.menu(row);
    let named = screen.choose("Rename session");
    assert!(matches!(named, Act::Edit(Subject::Session(1), name) if name == "Work 1"));
    screen.menu(row);
    let away = screen.choose("Archive session");
    let archives = |act: &Act, wanted| matches!(act, Act::Change(GroupChange::Archive { session: 1, archived }) if *archived == wanted);
    assert!(archives(&away, true));
    screen.menu(row);
    let link = screen.choose("Link task");
    assert!(matches!(link, Act::Go(Destination::Link(Place::Local(1)))));

    // The list of groups opens beside the menu.
    screen.menu(row);
    let list = screen.ask("Move to group", Action::Click).output;
    let list = control(&list, "web").map_or_else(|| screen.draw(vec![]).output, |_| list);
    assert!(control(&list, "web").is_some(), "the groups show");
    assert!(control(&list, "Original group").is_none());
    let moved = screen.choose("web");
    let web = AgentGroups::home(&screen.fixture.rows[1]);
    assert!(
        matches!(moved, Act::Change(GroupChange::Place { session: 1, group: Some(group) }) if group == web)
    );

    // An archived one can only come back.
    screen.fixture.groups.archived.insert(1);
    screen.fixture.folds.archived = true;
    screen.list.groups = screen.fixture.groups.clone();
    let menu = screen.menu(row);
    assert!(control(&menu, "Move to group").is_none());
    assert!(archives(&screen.choose("Restore session"), false));
}

#[test]
fn only_an_open_menu_or_a_drag_looks_for_its_session() {
    let rows = (1..=40).map(|id| session(id, "/work/app")).collect();
    let screen = Screen::new(Fixture {
        rows,
        ..Fixture::default()
    });
    let looked = |add: &dyn Fn() -> Frame| {
        FOUND.set(0);
        let frame = add();
        (FOUND.get(), frame)
    };
    screen.draw(vec![]);
    let (quiet, frame) = looked(&|| screen.draw(vec![]));
    assert_eq!(quiet, 0, "no menu is open");

    // A pointer that is taken along drags the row where it began.
    let row = "Work 5, Agent, Claude Code, Work, Idle";
    let from = middle(&frame.output, row);
    let press = |pressed| Event::PointerButton {
        pos: from,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    screen.draw(vec![Event::PointerMoved(from), press(true)]);
    let along = Event::PointerMoved(from + vec2(12., 20.));
    let (dragged, frame) = looked(&|| screen.draw(vec![along.clone()]));
    assert_eq!((dragged, frame.taken), (1, Some(5)));
    screen.draw(vec![press(false)]);

    let menu = screen.menu(row);
    assert!(control(&menu, "Rename session").is_some());
    let (open, _) = looked(&|| screen.draw(vec![]));
    assert_eq!(open, 1, "one menu is open");
}

#[test]
fn a_menu_goes_with_its_session() {
    let mut screen = Screen::new(Fixture {
        rows: vec![session(1, "/work/app"), session(2, "/work/app")],
        ..Fixture::default()
    });
    let menu = screen.menu("Work 2, Agent, Claude Code, Work, Idle");
    assert!(control(&menu, "Rename session").is_some());
    screen.fixture.rows.pop();
    screen.draw(vec![]);
    let gone = screen.draw(vec![]).output;
    assert!(control(&gone, "Rename session").is_none());
    assert!(
        !egui::Popup::is_any_open(&screen.ctx),
        "an empty menu stays"
    );
}

#[test]
fn a_folder_starts_work_and_can_be_pinned() {
    let screen = Screen::new(Fixture {
        rows: vec![session(1, "/work/app")],
        ..Fixture::default()
    });
    let row = "app on This computer";
    screen.menu(row);
    let agent = screen.choose("New agent");
    assert!(
        matches!(agent, Act::Go(Destination::New(spot, Kind::Agent)) if spot.path.as_deref() == Some("/work/app") && spot.device.is_none())
    );
    screen.menu(row);
    let pin = screen.choose("Pin folder");
    assert!(matches!(pin, Act::Pin(pin) if pin.path == "/work/app"));
    screen.menu(row);
    let task = screen.choose("New task");
    assert!(matches!(task, Act::Go(Destination::Task(_))));
    // A folder keeps its sessions, so it can't be removed.
    let menu = screen.menu(row);
    assert!(control(&menu, "Remove group").is_none());
}

#[test]
fn a_right_click_opens_the_menu_and_leaves_the_session_alone() {
    let screen = Screen::new(Fixture {
        rows: vec![session(1, "/work/app")],
        ..Fixture::default()
    });
    let output = screen.draw(vec![]).output;
    let row = "Work 1, Agent, Claude Code, Work, Idle";
    let at = middle(&output, row);
    let press = |pressed| Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Secondary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    screen.draw(vec![Event::PointerMoved(at)]);
    let mut opened = screen.draw(vec![press(true)]).pressed;
    opened.extend(screen.draw(vec![press(false)]).pressed);
    assert!(opened.is_empty());
    let menu = screen.draw(vec![]).output;
    assert!(control(&menu, "Rename session").is_some());
}
