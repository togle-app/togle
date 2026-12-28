//! A list that keeps its rows must show the same as one that arranges them
//! in every frame. `arrange_at` itself compares the two in each of these
//! frames. The tests count how often the rows were arranged.
use super::super::{
    pins::Pin,
    plan::tests::{host, session, shared},
    *,
};
use crate::made_up_host::Held;
use eframe::egui::{CentralPanel, Event, Pos2, RawInput, Rect, pos2, vec2};
use togle_native_terminal::{pages::tree::Branch, theme};
use togle_session::{AgentGroup, AgentStatus, Outside};

const NOW: u64 = 1_800_000_000_000;
const DAY: u64 = 86_400_000;

struct Window {
    ctx: Context,
    list: AgentList,
    rows: Vec<Session>,
    tasks: TaskPanel,
    paired: PairedSessions,
    leads: HashMap<Place, String>,
    computer: String,
    front: Option<Place>,
    /// Only the wide list has one.
    search: Option<String>,
    filter: Filter,
    now: u64,
    time: f64,
}

impl Window {
    /// Made-up sessions in folders of ten, and a paired computer.
    fn new(sessions: u64) -> Self {
        let ctx = Context::default();
        theme::apply_desktop(&ctx);
        let rows = (0..sessions).map(|at| Session {
            updated_at: NOW - at,
            ..session(at + 1, &format!("/work/project-{}", at / 10))
        });
        let mut paired = PairedSessions::default();
        paired.pair(vec![host("vps", "Server")]);
        paired.say("vps", vec![shared(7), shared(8)]);
        let mut window = Self {
            ctx,
            list: AgentList::default(),
            rows: rows.collect(),
            tasks: TaskPanel::default(),
            paired,
            leads: HashMap::new(),
            computer: "This computer".into(),
            front: None,
            search: None,
            filter: Filter::All,
            now: NOW,
            time: 0.,
        };
        window.name();
        window.frame();
        window.list.built = 0;
        window
    }

    /// The names after the sessions or their titles changed.
    fn name(&mut self) {
        self.list.names = SessionNames::local(&self.rows, &self.list.groups);
    }

    fn frame(&mut self) -> Rc<Plan> {
        self.after(0.1, vec![])
    }

    fn after(&mut self, seconds: f64, events: Vec<Event>) -> Rc<Plan> {
        self.time += seconds;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(260., 700.))),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let mut plan = None;
        let ctx = self.ctx.clone();
        let _ = ctx.run(input, |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                let view = View {
                    computer: &self.computer,
                    rows: &self.rows,
                    tasks: &self.tasks,
                    paired: &mut self.paired,
                    leads: &self.leads,
                    front: self.front.clone(),
                };
                let search = self.search.as_deref();
                let wide = search.map(|search| (search, self.filter));
                plan = Some(self.list.arrange_at(ui, view, wide, self.now));
            });
        });
        plan.expect("the rows were arranged")
    }
}

/// Whether the list jumps to this session in this frame.
fn jumps(plan: &Plan, key: &str) -> bool {
    fn within(branches: &[Branch], key: &str) -> bool {
        branches.iter().any(|branch| match branch {
            Branch::Folder(one) => within(&one.branches, key),
            Branch::Session(one) => one.key == key && one.seek,
            Branch::Line(_) => false,
        })
    }
    let computers = &plan.tree.computers;
    computers.iter().any(|one| within(&one.branches, key))
}

/// The keys of all rows from the top.
fn keys(plan: &Plan) -> Vec<&str> {
    fn add<'a>(keys: &mut Vec<&'a str>, branches: &'a [Branch]) {
        for branch in branches {
            match branch {
                Branch::Folder(one) => {
                    keys.push(&one.key);
                    add(keys, &one.branches);
                }
                Branch::Session(one) => keys.push(&one.key),
                Branch::Line(one) => keys.push(&one.key),
            }
        }
    }
    let mut keys = Vec::new();
    for one in &plan.tree.computers {
        keys.push(one.key.as_str());
        add(&mut keys, &one.branches);
    }
    keys
}

#[test]
fn the_rows_are_arranged_once_while_nothing_changes() {
    for sessions in [40, 200] {
        let mut window = Window::new(sessions);
        let first = window.frame();
        for _ in 0..20 {
            // The computers report the same again.
            window.rows = window.rows.clone();
            window.name();
            window.paired.say("vps", vec![shared(7), shared(8)]);
            window.now += 500;
            assert!(Rc::ptr_eq(&window.frame(), &first));
        }
        assert_eq!(window.list.built, 0, "{sessions} sessions");
    }
}

#[test]
fn the_sidebar_and_the_wide_list_keep_their_own_rows() {
    let mut window = Window::new(40);
    for _ in 0..5 {
        window.search = None;
        window.frame();
        window.search = Some("Work 3".into());
        window.frame();
    }
    assert_eq!(window.list.built, 1, "only the first rows of the wide list");
}

#[test]
fn everything_that_changes_the_list_shows_in_the_same_frame() {
    type Change = fn(&mut Window);
    let changes: [(&str, Change); 31] = [
        ("works", |window| window.rows[4].working = true),
        ("asks", |window| window.rows[4].waiting = 1),
        ("a command goes on", |window| {
            window.rows[4].agent_status = Some(AgentStatus::Watching);
        }),
        ("answers", |window| window.rows[4].new_turn = Some(NOW)),
        ("ends", |window| drop(window.rows.remove(4))),
        ("starts", |window| {
            window.rows.push(session(99, "/work/project-9"));
            window.name();
        }),
        ("a terminal beside it", |window| {
            let mut shell = session(98, "/work/project-0");
            shell.cli = None;
            window.rows.push(shell);
        }),
        ("another folder", |window| {
            window.rows[4].folder = "/other".into();
        }),
        ("another program", |window| {
            window.rows[4].outside = Some(Outside::Terminal);
        }),
        ("a title", |window| {
            window.list.groups.titles.insert(5, "Release".into());
            window.name();
        }),
        ("archived", |window| {
            window.list.groups.archived.insert(5);
        }),
        ("another group", |window| {
            let (key, groups) = ("later".to_owned(), &mut window.list.groups);
            let name = "Later".into();
            groups.placed.insert(5, key.clone());
            groups.made.push(AgentGroup { key, name });
        }),
        ("this computer has a name", |window| {
            window.computer = "Desk".into();
        }),
        ("a task here", |window| {
            window.tasks = TaskPanel::linking(5, "mac", 7);
        }),
        ("a task there", |window| {
            window.tasks = TaskPanel::linking(500, "vps", 7);
        }),
        ("leads others", |window| {
            window.leads.insert(Place::Local(5), "Lead".into());
        }),
        ("a pinned folder", |window| {
            window.list.pins.pin(Pin {
                path: "/work/project-1".into(),
                ..Pin::default()
            });
        }),
        ("in front", |window| window.front = Some(Place::Local(5))),
        ("this computer closes", |window| {
            window.list.folds.local = true;
        }),
        ("a folder closes", |window| {
            let key = AgentGroups::home(&window.rows[0]);
            window.list.folds.groups.insert((key, false));
        }),
        ("a paired computer closes", |window| {
            let folds = &mut window.list.folds.devices;
            folds.insert("vps".into(), (true, BTreeSet::new()));
        }),
        ("a search", |window| window.search = Some("Work 3".into())),
        ("a filter", |window| {
            window.rows[2].working = true;
            window.search = Some(String::new());
            window.frame();
            window.filter = Filter::Working;
        }),
        ("one computer", |window| {
            window.search = Some(String::new());
            window.frame();
            window.list.which = Which::Here;
        }),
        ("a row of a search closes", |window| {
            window.search = Some("Work 3".into());
            window.frame();
            window.list.sifted.closed.insert("here".into());
        }),
        ("dragged", |window| {
            let (row, groups) = (&window.rows[4], &window.list.groups);
            window.list.drag.take(&window.ctx, row, groups);
        }),
        ("works there", |window| {
            let mut row = shared(8);
            row.state = "working".into();
            window.paired.say("vps", vec![shared(7), row]);
        }),
        ("ends there", |window| {
            window.paired.say("vps", vec![shared(7)]);
        }),
        ("goes offline", |window| window.paired.lose("vps")),
        ("another name there", |window| {
            window.paired.pair(vec![host("vps", "Tower")]);
        }),
        ("another computer", |window| {
            let laptop = host("mac", "Laptop");
            window.paired.pair(vec![host("vps", "Server"), laptop]);
        }),
    ];
    for (what, change) in changes {
        let mut window = Window::new(20);
        let before = window.frame();
        change(&mut window);
        let built = window.list.built;
        let after = window.frame();
        assert_eq!(window.list.built, built + 1, "{what}: the old rows stay");
        assert!(*before != *after, "{what}: nobody sees it");
        // A jump to the session in front takes a second frame.
        window.frame();
        let built = window.list.built;
        window.frame();
        window.frame();
        assert_eq!(window.list.built, built, "{what}: it does not end");
    }
}

/// Nobody touches such a session, so only the time says that it is old.
#[test]
fn a_session_gets_old_at_its_moment_although_nothing_is_reported() {
    let mut window = Window::new(10);
    let early = window.frame();
    assert!(!early.targets.contains_key("here/earlier"));
    // The last session did something 9 milliseconds before the first one.
    window.now = NOW - 9 + DAY - 1;
    assert!(Rc::ptr_eq(&window.frame(), &early), "not yet");
    window.now += 1;
    let late = window.frame();
    assert!(late.targets.contains_key("here/earlier"));
    window.frame();
    assert_eq!(window.list.built, 1);
    window.now += 1;
    window.frame();
    assert_eq!(window.list.built, 2, "the next one is old too");
    // Someone sets the clock back.
    window.now = NOW;
    assert_eq!(keys(&window.frame()), keys(&early));
}

/// Nothing moves away from under the pointer. The list catches up when the
/// pointer rests, although no computer reports anything new then.
#[test]
fn a_row_that_was_held_in_its_place_moves_when_the_pointer_rests() {
    let mut window = Window::new(10);
    let at = |plan: &Plan| {
        let mut keys = keys(plan).into_iter();
        keys.position(|key| key == "here/session/7")
            .expect("the session has a row")
    };
    let before = at(&window.frame());
    window.rows[6].working = true;
    let held = window.after(0.1, vec![Event::PointerMoved(pos2(100., 300.))]);
    assert_eq!(at(&held), before, "it moved under the pointer");
    let rests = window.after(3., vec![]);
    assert!(at(&rests) < before, "it still stands there");
    let built = window.list.built;
    window.frame();
    assert_eq!(window.list.built, built);
}

#[test]
fn a_remote_archive_survives_cached_frames_and_tracks_restore_on_reconnect() {
    for wide in [false, true] {
        let mut window = Window::new(10);
        window.search = wide.then(String::new);
        let path = "there/vps/session/7";
        let archive = "there/vps/archived";
        let before = window.frame();
        assert!(keys(&before).contains(&path));
        let mut old = shared(7);
        old.archived = true;
        window.paired.say("vps", vec![old.clone(), shared(8)]);
        let now = window.frame();
        assert!(!Rc::ptr_eq(&now, &before));
        assert!(keys(&now).contains(&archive) && !keys(&now).contains(&path));
        assert!(keys(&now).contains(&"here/session/7"));
        assert!(Rc::ptr_eq(&now, &window.frame()));
        window.paired.lose("vps");
        let cached = window.frame();
        assert!(keys(&cached).contains(&archive) && !keys(&cached).contains(&path));
        assert!(keys(&cached).contains(&"there/vps/again"));
        window.paired.say("vps", vec![old, shared(8)]);
        let returned = window.frame();
        assert!(keys(&returned).contains(&archive) && !keys(&returned).contains(&path));
        window.paired.say("vps", vec![shared(7), shared(8)]);
        let restored = window.frame();
        assert!(keys(&restored).contains(&path) && !keys(&restored).contains(&archive));
    }
}

#[test]
fn selecting_a_paired_archive_reveals_just_that_branch_once() {
    let mut window = Window::new(10);
    let mut old = shared(7);
    old.archived = true;
    window.paired.say("vps", vec![old.clone(), shared(8)]);
    window
        .list
        .folds
        .devices
        .insert("vps".into(), (true, ["folder:same".into()].into()));
    window.front = Some(Place::Paired {
        device: "vps".into(),
        key: "7".into(),
    });
    let opened = window.frame();
    assert!(jumps(&opened, "there/vps/session/7"));
    assert!(!opened.open.contains("there/vps/folder:same"));
    let key = "there/vps/archived";
    window.list.folds.turn(&opened.targets[key]);
    window.paired.say("vps", vec![old, shared(8)]);
    assert!(!window.frame().open.contains(key));
    assert!(!window.list.folds.archived);
}

#[test]
fn a_session_in_front_is_found_when_its_computer_lists_it() {
    let mut window = Window::new(10);
    window.front = Some(Place::Paired {
        device: "vps".into(),
        key: "12".into(),
    });
    let folds = &mut window.list.folds.devices;
    folds.insert("vps".into(), (true, BTreeSet::new()));
    window.frame();
    let built = window.list.built;
    for _ in 0..5 {
        window.frame();
    }
    assert_eq!(window.list.built, built, "it was looked for in vain");
    window.paired.say("vps", vec![shared(7), shared(12)]);
    let plan = window.frame();
    assert!(plan.open.contains("there/vps"), "its computer stays closed");
    assert!(keys(&plan).contains(&"there/vps/session/12"));
}

/// The sidebar and the wide list share the session in front. The wide list
/// has its rows from before when it comes back, and has to jump all the same.
#[test]
fn a_list_jumps_when_it_comes_back_and_not_at_the_next_report() {
    let mut window = Window::new(10);
    let row = "here/session/5";
    window.search = Some(String::new());
    window.front = Some(Place::Local(5));
    assert!(jumps(&window.frame(), row));
    assert!(!jumps(&window.frame(), row));
    assert!(!jumps(&window.frame(), row));
    // A page without a terminal shows for a while, with the sidebar.
    (window.search, window.front) = (None, None);
    window.frame();
    (window.search, window.front) = (Some(String::new()), Some(Place::Local(5)));
    let plan = window.frame();
    assert!(jumps(&plan, row), "the row is out of sight");

    // Nothing opens the folder again that someone closes now.
    let home = AgentGroups::home(&window.rows[4]);
    let folder = |(_, target): &(&String, &Target)| matches!(target, Target::Group(group) if group.key == home);
    let (folder, target) = plan.targets.iter().find(folder).expect("it has a folder");
    assert!(plan.open.contains(folder));
    window.list.folds.turn(target);
    for working in [false, true, false] {
        window.rows[0].working = working;
        assert!(!window.frame().open.contains(folder));
        assert!(!window.frame().open.contains(folder));
    }
}

/// The sidebar shows all sessions, also while the wide list searches.
#[test]
fn what_someone_closed_in_a_search_stays_closed_beside_the_sidebar() {
    let host = Held::start(|_| None);
    let (mut client, _window) = host.client();
    let mut window = Window::new(10);
    let here = "here";
    let search = |window: &mut Window, words: Option<&str>| {
        window.search = words.map(str::to_owned);
        window.frame()
    };
    let found = search(&mut window, Some("Work"));
    assert!(found.open.contains(here));
    window.list.fold(&mut client, &found, here);
    assert!(!search(&mut window, Some("Work")).open.contains(here));
    let all = search(&mut window, None);
    assert!(all.open.contains(here), "the sidebar has no search");
    assert!(!search(&mut window, Some("Work")).open.contains(here));

    // A press in the sidebar is about the sidebar.
    window.list.fold(&mut client, &all, here);
    assert!(!search(&mut window, None).open.contains(here));
    window.list.fold(&mut client, &found, here);
    assert!(search(&mut window, Some("Work")).open.contains(here));
    assert!(!search(&mut window, None).open.contains(here));

    // Another search opens everything again.
    window.list.fold(&mut client, &found, here);
    assert!(!search(&mut window, Some("Work")).open.contains(here));
    assert!(search(&mut window, Some("Work 3")).open.contains(here));
}
