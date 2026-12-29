use super::*;
use crate::launcher::agents::standing;
use eframe::egui::{CentralPanel, Color32, Context, Pos2, RawInput, Rect, Shape, Theme, vec2};
use serde_json::{Value, json};
use togle_native_terminal::{pages::tree::sidebar, theme, ui::AgentMark, view};
use togle_session::{
    AgentGroup, AgentStatus, GroupAccess, PairedHost, Provider, SharedAgentGroup, SortedTask,
};

pub(in crate::launcher::agents) struct Fixture {
    pub rows: Vec<Session>,
    pub groups: AgentGroups,
    pub tasks: TaskPanel,
    pub hosts: Vec<(PairedHost, Reach, Vec<SharedSession>)>,
    pub access: GroupAccess,
    pub pins: Vec<Pin>,
    pub leads: HashMap<Place, String>,
    pub front: Option<Place>,
    pub revealed: Option<&'static str>,
    pub folds: Folds,
    pub closed: BTreeSet<String>,
    pub now: u64,
}

impl Default for Fixture {
    fn default() -> Self {
        Self {
            rows: Vec::new(),
            groups: AgentGroups::default(),
            tasks: TaskPanel::default(),
            hosts: Vec::new(),
            access: GroupAccess {
                revision: "f".repeat(64),
                projects: Vec::new(),
                editable: Vec::new(),
            },
            pins: Vec::new(),
            leads: HashMap::new(),
            front: None,
            revealed: None,
            folds: Folds::default(),
            closed: BTreeSet::new(),
            now: 300,
        }
    }
}

impl Fixture {
    pub fn plan(&self, which: Which, search: &str, filter: Filter) -> Plan {
        let names = SessionNames::local(&self.rows, &self.groups);
        let mut places = Places::default();
        places.follow(self.rows.iter().map(standing), false);
        let hosts = self.hosts.iter();
        let paired: Vec<_> = hosts
            .map(|(host, reach, rows)| Listed {
                host,
                reach: *reach,
                rows: rows.iter().collect(),
                names: SessionNames::paired(rows),
                targets: Shared::collect(&host.device, &host.name, rows, &self.access),
                history: None,
                starts: *reach == Reach::Online,
            })
            .collect();
        let facts = Facts {
            computer: "This computer",
            rows: &self.rows,
            groups: &self.groups,
            names: &names,
            places: &places,
            tasks: &self.tasks,
            paired: &paired,
            pins: &self.pins,
            leads: &self.leads,
            front: self.front.clone(),
            seek: false,
            revealed: self.revealed,
            held: None,
            aimed: None,
            entered: None,
            now: self.now,
        };
        let shown = Shown {
            which: &which,
            search,
            filter,
            folds: &self.folds,
            closed: &self.closed,
        };
        Plan::build(&facts, &shown)
    }

    pub fn full(&self) -> Plan {
        self.plan(Which::All, "", Filter::All)
    }
}

pub(in crate::launcher::agents) fn session(id: u64, folder: &str) -> Session {
    serde_json::from_value(json!({
        "id": id, "pid": 302, "folder": folder, "label": format!("Work {id}"),
        "cli": {"id": "profile-1", "name": "Work", "provider": "claude"},
    }))
    .unwrap()
}

pub(in crate::launcher::agents) fn shared(id: u64) -> SharedSession {
    serde_json::from_value(json!({
        "key": id.to_string(), "agent": "claude", "title": format!("Task {id}"),
        "folder": "same", "state": "idle", "can_read": true, "terminal": true,
    }))
    .unwrap()
}

pub(in crate::launcher::agents) fn host(device: &str, name: &str) -> PairedHost {
    serde_json::from_value(json!({"device": device, "name": name, "server": true})).unwrap()
}

/// Every row that shows, a little further in with each step. A folder that is
/// closed ends with "+".
fn outline(plan: &Plan) -> Vec<String> {
    fn add(lines: &mut Vec<String>, branches: &[Branch], depth: usize) {
        let space = "  ".repeat(depth);
        for branch in branches {
            match branch {
                Branch::Folder(one) => {
                    let closed = if one.open || one.bare { "" } else { " +" };
                    lines.push(format!("{space}{}{closed}", one.name));
                    if one.open {
                        add(lines, &one.branches, depth + 1);
                    }
                }
                Branch::Session(one) => lines.push(format!("{space}{}", one.title)),
                Branch::Line(one) => lines.push(format!("{space}({})", one.words)),
            }
        }
    }
    let mut lines = Vec::new();
    for one in &plan.tree.computers {
        let closed = if one.open { "" } else { " +" };
        lines.push(format!("{}{closed}", one.name));
        if one.open {
            add(&mut lines, &one.branches, 1);
        }
    }
    lines
}

fn row<'a>(plan: &'a Plan, key: &str) -> &'a togle_native_terminal::pages::tree::Session {
    fn find<'a>(
        branches: &'a [Branch],
        key: &str,
    ) -> Option<&'a togle_native_terminal::pages::tree::Session> {
        branches.iter().find_map(|branch| match branch {
            Branch::Session(one) => (one.key == key).then_some(one),
            Branch::Folder(one) => find(&one.branches, key),
            Branch::Line(_) => None,
        })
    }
    let mut computers = plan.tree.computers.iter();
    let found = computers.find_map(|one| find(&one.branches, key));
    found.unwrap_or_else(|| panic!("no row {key}"))
}

#[test]
fn projects_hold_their_agents_and_terminals_but_no_splits_and_no_jobs() {
    let mut rows = vec![
        session(1, "/work/project"),
        session(2, "/work/project/.claude/worktrees/demo/nested"),
        session(3, "/work/other"),
        session(4, "/work/background"),
        session(5, "/work/project"),
        session(6, "/work/project"),
        session(7, "/work/sign-in"),
        session(8, "/work/project"),
    ];
    rows[1].ended = true;
    rows[3].background_job = Some(9);
    // A split of the first one, a terminal without an agent, and one that
    // ended.
    rows[4].parent = Some(1);
    for plain in [4, 5, 7] {
        rows[plain].cli = None;
    }
    rows[6].cli = None;
    rows[6].sign_in = true;
    rows[7].ended = true;
    let fixture = Fixture {
        rows,
        now: 86_400_010,
        ..Fixture::default()
    };
    let plan = fixture.full();
    assert_eq!(
        outline(&plan),
        [
            "This computer",
            "  other",
            "    Work 3",
            "  project",
            "    Work 1",
            "    Work 6",
            "  sign-in",
            "    Work 7",
            "  Earlier · 1 +",
        ]
    );
    let first = row(&plan, "here/session/1");
    assert!(first.symbol == Symbol::Bot && first.tip.contains("1 more terminal"));
    assert!(first.mark == Some(Provider::Claude.into()));
    let plain = row(&plan, "here/session/6");
    assert!(plain.symbol == Symbol::Terminal && plain.tip.starts_with("Terminal"));
    assert!(plain.mark.is_none());
    assert!(row(&plan, "here/session/7").tip.contains("Sign in"));
    // A new task can go to every folder.
    let groups: Vec<_> = plan.groups.iter().map(|one| one.name.as_str()).collect();
    assert_eq!(groups, ["other", "project", "sign-in"]);
    assert_eq!(
        plan.groups[1].folder.as_deref(),
        Some(Path::new("/work/project"))
    );
}

/// What a session runs here, what its computer tells a paired one about it, and
/// the mark that both show. Without a mark the symbol stands there.
fn kinds() -> Vec<(Value, &'static str, Option<AgentMark>, Symbol)> {
    let cli = |provider: Provider| {
        let own = json!({"cli": {"provider": provider, "id": "a", "name": "Work"}});
        (own, provider.key(), Some(provider.into()), Symbol::Bot)
    };
    let program = |id: &str, name: &'static str, mark: &str| {
        let own = json!({"program": {"id": id, "name": name}});
        let mark = AgentMark::of(mark, "?");
        (own, name, Some(mark), Symbol::Bot)
    };
    let mut kinds: Vec<_> = Provider::ALL.into_iter().map(cli).collect();
    kinds.extend([
        program("term-antigravity-cli", "Antigravity CLI", "antigravity-acp"),
        program("term-agy", "AGY", "antigravity-acp"),
        program("term-grok", "Grok", "grok-build"),
        program("term-gemini-cli", "Gemini CLI", "gemini"),
        program("term-aider", "Aider", "aider"),
    ]);
    // Nobody drew a mark for this one, so it has the first letter of its name.
    let own = json!({"program": {"id": "term-my-helper", "name": "My helper"}});
    let letter = AgentMark::of("", "M");
    kinds.push((own, "My helper", Some(letter), Symbol::Bot));
    // An old terminal of Codex, a conversation from before its agent was kept,
    // and a shell.
    let codex = Some(Provider::Codex.into());
    let old = json!({"codex_profile": "a"});
    kinds.push((old, "codex", codex, Symbol::Bot));
    kinds.push((json!({"acp": true}), "archive", None, Symbol::Bot));
    kinds.push((json!({}), "terminal", None, Symbol::Terminal));
    kinds
}

fn made(id: u64, more: &Value) -> Session {
    let mut row = json!({"id": id, "pid": id, "folder": "/app", "label": "Work"});
    let more = more.as_object().unwrap().clone();
    row.as_object_mut().unwrap().extend(more);
    serde_json::from_value(row).unwrap()
}

#[test]
fn a_session_shows_the_mark_of_its_agent_on_every_computer() {
    let kinds = kinds();
    let here = (1..).zip(&kinds);
    let there = here.clone().map(|(id, (_, agent, ..))| SharedSession {
        agent: (*agent).into(),
        title: "Work".into(),
        can_read: *agent != "terminal",
        ..shared(id)
    });
    let mut fixture = Fixture {
        rows: here.map(|(id, (own, ..))| made(id, own)).collect(),
        hosts: vec![(host("vps", "Server"), Reach::Online, there.collect())],
        ..Fixture::default()
    };
    let check = |plan: &Plan| {
        for (id, (_, agent, mark, symbol)) in (1..).zip(&kinds) {
            for place in ["here", "there/vps"] {
                let key = format!("{place}/session/{id}");
                let row = row(plan, &key);
                assert!(row.mark == *mark, "the mark of {agent} at {key}");
                assert!(row.symbol == *symbol, "the symbol of {agent} at {key}");
            }
        }
    };
    check(&fixture.full());
    // The results of a search are the same rows.
    check(&fixture.plan(Which::All, "work", Filter::All));
    // A computer that went away keeps the marks of its sessions.
    fixture.hosts[0].1 = Reach::Offline;
    check(&fixture.full());
}

#[test]
fn a_copied_conversation_has_a_mark_and_a_sign_in_is_a_terminal() {
    let copied = json!({
        "ended": true, "imported": {"provider": "hermes", "profile": "a", "thread": "t"},
    });
    let codex = json!({"provider": "codex", "id": "a", "name": "Work"});
    let mut fixture = Fixture {
        rows: vec![
            made(1, &copied),
            made(2, &json!({"sign_in": true})),
            made(3, &json!({"sign_in": true, "cli": codex})),
        ],
        ..Fixture::default()
    };
    // The copy is over, so it is among the earlier ones.
    fixture.folds.earlier = true;
    let plan = fixture.full();
    let copied = row(&plan, "here/session/1");
    assert!(copied.mark == Some(Provider::Hermes.into()));
    for key in ["here/session/2", "here/session/3"] {
        let sign_in = row(&plan, key);
        assert!(sign_in.mark.is_none() && sign_in.symbol == Symbol::Terminal);
        assert!(sign_in.tip.contains("Sign in"));
    }
}

#[test]
fn a_linked_task_keeps_its_symbol_beside_the_mark() {
    let fixture = Fixture {
        rows: vec![session(1, "/app"), session(2, "/app")],
        hosts: vec![(
            host("vps", "Server"),
            Reach::Online,
            vec![shared(7), shared(8)],
        )],
        tasks: TaskPanel::linking(1, "vps", 7),
        ..Fixture::default()
    };
    let plan = fixture.full();
    let claude = Some(Provider::Claude.into());
    for (key, symbol) in [
        ("here/session/1", Symbol::Tasks),
        ("here/session/2", Symbol::Bot),
        ("there/vps/session/7", Symbol::Tasks),
        ("there/vps/session/8", Symbol::Bot),
    ] {
        let row = row(&plan, key);
        assert!(row.mark == claude && row.symbol == symbol, "{key}");
        let task = row.tip.starts_with("Linked task");
        assert_eq!(task, symbol == Symbol::Tasks, "{}", row.tip);
    }
}

/// The colors of the marks in the sidebar.
fn inks(plan: &Plan, look: Theme) -> (Vec<Color32>, &'static theme::Palette) {
    let ctx = Context::default();
    theme::apply_desktop(&ctx);
    ctx.set_theme(look);
    let mut shapes = Vec::new();
    // Sizes settle after the first frames.
    for _ in 0..3 {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(260., 500.))),
            ..Default::default()
        };
        let output = ctx.run(input, |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                let p = theme::palette(ui.visuals());
                view::show(ui, ui.max_rect(), sidebar(p, &plan.tree));
            });
        });
        shapes = output.shapes;
    }
    let marks = shapes.iter().filter_map(|one| match &one.shape {
        Shape::Mesh(mesh) if mesh.calc_bounds().size() == vec2(15., 15.) => {
            Some(mesh.vertices[0].color)
        }
        // The frame around a letter.
        Shape::Rect(one) => match one.stroke.color {
            color if one.stroke.width == 1. && one.rect.width() < 15. => Some(color),
            _ => None,
        },
        _ => None,
    });
    let p = theme::palette(&ctx.style().visuals);
    (marks.collect(), p)
}

#[test]
fn a_chosen_row_and_the_others_give_their_color_to_the_mark() {
    let codex = json!({"cli": {"provider": "codex", "id": "a", "name": "Work"}});
    let claude = json!({"cli": {"provider": "claude", "id": "a", "name": "Work"}});
    let helper = json!({"program": {"id": "term-my-helper", "name": "My helper"}});
    let mut fixture = Fixture {
        rows: vec![made(1, &codex), made(2, &claude), made(3, &helper)],
        ..Fixture::default()
    };
    for look in [Theme::Dark, Theme::Light] {
        let orange = Color32::from_rgb(0xff, 0x7e, 0x55);
        for (chosen, colors) in [(1, [true, false]), (2, [false, false]), (3, [false, true])] {
            fixture.front = Some(Place::Local(chosen));
            let (mut inks, p) = inks(&fixture.full(), look);
            let ink = |chosen| if chosen { p.accent } else { p.muted };
            // Claude keeps its own color.
            let mut expected = vec![ink(colors[0]), orange, ink(colors[1])];
            for all in [&mut inks, &mut expected] {
                all.sort_by_key(|color| color.to_array());
            }
            assert_eq!(inks, expected, "session {chosen} in {look:?}");
        }
    }
}

#[test]
fn active_work_is_stable_and_an_old_unread_result_stays_ahead_of_recent_idle_items() {
    let mut rows: Vec<_> = (1..7).map(|id| session(id, "/work/project")).collect();
    for row in &mut rows {
        row.updated_at = row.id;
    }
    rows[1].working = true;
    rows[2].working = true;
    rows[3].new_turn = Some(4);
    rows[3].agent_status = Some(AgentStatus::Idle);
    rows[4].waiting = 1;
    rows[5].updated_at = 150_000_000;
    // A command of a turn that ended long ago still runs.
    rows.push(session(7, "/work/project"));
    rows[6].agent_status = Some(AgentStatus::Watching);
    rows[6].updated_at = 1;
    let mut fixture = Fixture {
        rows,
        now: 151_000_000,
        ..Fixture::default()
    };
    fixture.groups.titles.insert(2, "Alpha".into());
    fixture.groups.titles.insert(3, "Beta".into());
    fixture.folds.earlier = true;
    let plan = fixture.full();
    assert_eq!(
        outline(&plan),
        [
            "This computer",
            "  project",
            "    Work 5",
            "    Alpha",
            "    Beta",
            "    Work 4",
            "    Work 6",
            "    Work 7",
            "  Earlier · 1",
            "    project",
            "      Work 1",
        ]
    );
    // Only the one with an answer that nobody has seen has the dot.
    assert!(row(&plan, "here/session/4").fresh && !row(&plan, "here/session/6").fresh);
    assert_eq!(row(&plan, "here/session/5").state, Some(State::Waiting));
    // A host that doesn't say what an agent does counts it as ready.
    fixture.rows[3].agent_status = None;
    let ready = fixture.full();
    let ready = row(&ready, "here/session/4");
    assert!(ready.state == Some(State::Ready) && !ready.fresh);
}

#[test]
fn pinned_folders_come_first_then_the_groups_that_someone_made() {
    let pin = |path: &str, account: Option<&str>| Pin {
        device: None,
        path: path.into(),
        account: account.map(str::to_owned),
    };
    let mut fixture = Fixture {
        rows: vec![session(1, "/work/zebra"), session(2, "/work/app")],
        pins: vec![pin("/work/zebra", Some("Work")), pin("/work/empty", None)],
        ..Fixture::default()
    };
    fixture.groups.made.push(AgentGroup {
        key: "made:5".into(),
        name: "Follow ups".into(),
    });
    let plan = fixture.full();
    assert_eq!(
        outline(&plan),
        [
            "This computer",
            "  zebra",
            "    Work 1",
            "  empty",
            "  Follow ups",
            "  app",
            "    Work 2",
        ]
    );
    let Branch::Folder(zebra) = &plan.tree.computers[0].branches[0] else {
        panic!("a folder")
    };
    assert!(zebra.pinned && zebra.tip == "/work/zebra · Work · Pinned");
    assert!(zebra.starters.as_ref().unwrap().agent.is_ok());
    let Branch::Folder(app) = &plan.tree.computers[0].branches[3] else {
        panic!("a folder")
    };
    assert!(!app.pinned && app.starters.is_none());
}

#[test]
fn a_search_finds_names_numbers_accounts_and_computers_and_opens_what_fits() {
    let mut rows = vec![session(1, "/app"), session(2, "/dev"), session(3, "/misc")];
    rows[1].waiting = 1;
    let mut fixture = Fixture {
        rows,
        hosts: vec![(host("vps", "Server Two"), Reach::Online, vec![shared(7)])],
        ..Fixture::default()
    };
    fixture.groups.made.push(AgentGroup {
        key: "made:5".into(),
        name: "Follow ups".into(),
    });
    fixture.groups.placed.insert(2, "made:5".into());
    fixture.groups.archived.insert(3);
    fixture.folds.local = true;
    fixture
        .folds
        .devices
        .insert("vps".into(), Default::default());
    fixture.folds.devices.get_mut("vps").unwrap().0 = true;
    assert_eq!(
        outline(&fixture.full()),
        ["This computer +", "Server Two +"]
    );
    let find = |search: &str, filter| outline(&fixture.plan(Which::All, search, filter));
    let two = ["This computer", "  Follow ups", "    Work 2"];
    assert_eq!(find("follow", Filter::All), two);
    assert_eq!(find("claude", Filter::Waiting), two);
    assert_eq!(find("work 2", Filter::All), two);
    assert_eq!(
        find("server two", Filter::All),
        ["Server Two", "  same", "    Task 7"]
    );
    // An archived session is nowhere in the search.
    assert!(find("misc", Filter::All).is_empty());
    assert!(find("claude", Filter::Working).is_empty());
    let here = outline(&fixture.plan(Which::Here, "", Filter::All));
    assert_eq!(here, ["This computer +"]);
    let there = fixture.plan(Which::Paired("vps".into()), "work", Filter::All);
    assert!(there.tree.computers.is_empty());

    // Someone closes a computer among the results.
    fixture.closed.insert("here".into());
    let closed = outline(&fixture.plan(Which::All, "work 2", Filter::All));
    assert_eq!(closed, ["This computer +"]);
}

#[test]
fn two_sessions_with_one_name_are_told_apart_and_found_by_their_number() {
    let mut rows = vec![session(8, "/app"), session(19, "/app")];
    for row in &mut rows {
        row.label = Some("Release".into());
    }
    let fixture = Fixture {
        rows,
        ..Fixture::default()
    };
    let found = outline(&fixture.plan(Which::All, "#19", Filter::All));
    assert_eq!(found.len(), 3);
    assert!(found[2].contains("#19"), "{found:?}");
    let title = fixture.groups.title(&fixture.rows[1]);
    assert!(!title.contains('#'));
}

#[test]
fn a_filter_leaves_out_computers_that_do_not_answer() {
    let mut busy = shared(7);
    busy.state = "working".into();
    let mut asks = shared(8);
    asks.waiting = true;
    // Its turn is over, and a command of it still runs.
    let mut left = shared(10);
    left.state = "watching".into();
    let mut fixture = Fixture {
        hosts: vec![(
            host("vps", "Server"),
            Reach::Online,
            vec![busy, asks, shared(9), left],
        )],
        ..Fixture::default()
    };
    let many = |fixture: &Fixture, filter| {
        let plan = fixture.plan(Which::All, "", filter);
        let sessions = plan.targets.values();
        sessions
            .filter(|target| matches!(target, Target::Session(_)))
            .count()
    };
    assert_eq!(many(&fixture, Filter::Working), 1);
    assert_eq!(many(&fixture, Filter::Waiting), 2);
    assert_eq!(many(&fixture, Filter::Review), 0);
    let plan = fixture.full();
    let waits = row(&plan, "there/vps/session/10");
    assert_eq!(waits.state, Some(State::Watching));
    assert!(waits.tip.ends_with("Waiting"), "{}", waits.tip);
    fixture.hosts[0].1 = Reach::Offline;
    assert_eq!(many(&fixture, Filter::Working), 0);
    assert_eq!(many(&fixture, Filter::Waiting), 0);
    // Without a filter its sessions stay in the list, and nobody says what
    // they do.
    assert_eq!(many(&fixture, Filter::All), 4);
    let plan = fixture.full();
    let row = row(&plan, "there/vps/session/7");
    assert_eq!(row.state, Some(State::Offline));
    assert!(row.tip.ends_with("Offline"));
    assert!(!plan.tree.computers[1].live);
    let lines = outline(&plan);
    assert_eq!(lines.last().unwrap(), "  (Try again)");
    let again = Target::Ask("vps".into());
    assert_eq!(plan.targets["there/vps/again"], again);
}

fn group(member: u64, name: &str, kind: SharedGroupKind) -> Option<SharedAgentGroup> {
    Some(SharedAgentGroup {
        member,
        name: name.into(),
        kind,
    })
}

#[test]
fn a_paired_mac_shows_four_current_sessions_and_eight_under_its_own_archive() {
    // The earlier protocol includes folder labels but no nativeGroup.
    for groups in [false, true] {
        let mut rows = Vec::new();
        for (id, agent, title) in [
            (1, "agy", "Default · Antigravity CLI"),
            (2, "grok", "Default · Grok"),
            (3, "claude", "Claude"),
            (4, "codex", "mac work"),
            (5, "codex", "Release review"),
            (6, "codex", "Personal"),
            (7, "codex", "Run tests"),
            (8, "codex", "Check folder"),
            (9, "codex", "Build"),
            (10, "claude", "Default"),
            (11, "codex", "Codex"),
            (12, "codex", "Release notes"),
        ] {
            let mut item = shared(id);
            item.agent = agent.into();
            item.title = title.into();
            item.folder = "repos".into();
            item.archived = id > 4;
            item.waiting = item.archived;
            item.updated_at = id;
            if groups {
                // A valid group can name an archived session as its member.
                item.group = group(5, "repos", SharedGroupKind::Project);
            }
            rows.push(item);
        }
        let mut fixture = Fixture {
            hosts: vec![(host("mac", "Build Mac"), Reach::Online, rows)],
            ..Fixture::default()
        };
        let mac = Which::Paired("mac".into());
        let plan = fixture.plan(mac.clone(), "", Filter::All);
        assert_eq!(
            outline(&plan),
            [
                "Build Mac",
                "  repos",
                "    Default",
                "    Default",
                "    Claude",
                "    mac work",
                "  Archived · 8 +",
            ]
        );
        let agy = row(&plan, "there/mac/session/1");
        let grok = row(&plan, "there/mac/session/2");
        assert!(agy.mark == Some(Provider::Antigravity.into()));
        assert!(grok.mark == Some(Provider::Grok.into()));
        assert!(agy.tip.contains("Antigravity CLI") && grok.tip.contains("Grok"));
        let key = "there/mac/archived";
        assert_eq!(plan.targets[key], Target::Archived(Some("mac".into())));
        assert!(!plan.targets.contains_key("there/mac/session/5"));
        fixture.folds.turn(&plan.targets[key]);
        let opened = fixture.plan(mac.clone(), "", Filter::All);
        assert!(opened.open.contains(key) && !fixture.folds.archived);
        let Branch::Folder(archive) = &opened.tree.computers[0].branches[1] else {
            panic!("Expected the remote archive");
        };
        assert_eq!(archive.label, "Archived · 8 on Build Mac");
        assert_eq!(archive.branches.len(), 8);
        assert_eq!(row(&opened, "there/mac/session/5").title, "Release review");
        assert!(opened.group_of("there/mac/session/5").is_none());
        assert!(opened.group_of("there/mac/session/4").is_some());
        assert!(outline(&fixture.plan(mac.clone(), "release", Filter::All)).is_empty());
        assert!(outline(&fixture.plan(mac.clone(), "", Filter::Waiting)).is_empty());
        assert_eq!(
            outline(&fixture.plan(mac, "mac work", Filter::All)),
            ["Build Mac", "  repos", "    mac work"]
        );
    }
}

#[test]
fn an_archive_only_report_never_claims_the_device_has_no_sessions() {
    let mut saved = shared(7);
    saved.archived = true;
    let mut inaccessible = shared(8);
    inaccessible.agent = "terminal".into();
    inaccessible.can_read = false;
    inaccessible.terminal = false;
    inaccessible.archived = true;
    let mut fixture = Fixture {
        hosts: vec![
            (
                host("a", "First"),
                Reach::Online,
                vec![saved.clone(), inaccessible],
            ),
            (host("b", "Second"), Reach::Online, vec![saved]),
        ],
        ..Fixture::default()
    };
    let plan = fixture.full();
    fixture.folds.turn(&plan.targets["there/a/archived"]);
    assert_eq!(
        outline(&fixture.plan(Which::Paired("a".into()), "", Filter::All)),
        ["First", "  Archived · 1", "    Task 7"]
    );
    assert_eq!(
        outline(&fixture.plan(Which::Paired("b".into()), "", Filter::All)),
        ["Second", "  Archived · 1 +"]
    );
}

#[test]
fn a_host_groups_only_declared_members_and_keeps_legacy_rows_separate() {
    let mut rows: Vec<_> = (1..6).map(shared).collect();
    rows[0].group = group(1, "same", SharedGroupKind::Project);
    rows[1].group = group(2, "same", SharedGroupKind::Project);
    rows[2].group = group(1, "same", SharedGroupKind::Project);
    let fixture = Fixture {
        hosts: vec![(host("peer", "Server"), Reach::Online, rows)],
        ..Fixture::default()
    };
    let plan = fixture.full();
    let folders: Vec<_> = plan.tree.computers[1]
        .branches
        .iter()
        .map(|branch| match branch {
            Branch::Folder(one) => {
                let keys = one.branches.iter().map(|branch| match branch {
                    Branch::Session(one) => one.title.clone(),
                    _ => panic!("only sessions"),
                });
                (one.key.clone(), keys.collect::<Vec<_>>())
            }
            _ => panic!("only folders"),
        })
        .collect();
    let members: Vec<_> = folders.iter().map(|(_, rows)| rows.concat()).collect();
    assert_eq!(folders.len(), 3);
    for expected in ["Task 1Task 3", "Task 2", "Task 4Task 5"] {
        assert!(members.iter().any(|own| own == expected), "{members:?}");
    }
    let keys: BTreeSet<_> = folders.iter().map(|(key, _)| key).collect();
    assert_eq!(keys.len(), 3);
}

#[test]
fn same_named_groups_of_a_computer_keep_their_own_rights() {
    let mut rows = vec![shared(1), shared(2)];
    rows[0].group = group(1, "Release", SharedGroupKind::Project);
    rows[1].group = group(2, "Release", SharedGroupKind::Custom);
    let mut fixture = Fixture {
        hosts: vec![(host("peer", "Server"), Reach::Online, rows)],
        ..Fixture::default()
    };
    fixture.access.projects = vec![1];
    fixture.access.editable = vec![2];
    let plan = fixture.full();
    let rights = |key: &str| {
        let group = plan.group_of(key).unwrap();
        let shared = group.shared.as_ref().unwrap();
        (group.name.clone(), shared.start, shared.edit)
    };
    let first = rights("there/peer/session/1");
    assert_eq!(first, ("Release · #1".into(), true, false));
    let second = rights("there/peer/session/2");
    assert_eq!(second, ("Release · #2".into(), false, true));
    assert_eq!(plan.moves["peer"].len(), 2);
}

#[test]
fn sessions_about_the_same_subject_share_a_heading_and_single_ones_do_not() {
    let rows: Vec<_> = (1..7).map(|id| session(id, "/app")).collect();
    let mut fixture = Fixture {
        rows,
        ..Fixture::default()
    };
    fixture.groups.subjects.enabled = true;
    let subjects = [
        (1, "API"),
        (3, "Views"),
        (4, "Colors"),
        (5, "api"),
        (6, "Colors"),
    ];
    for (id, name) in subjects {
        let sorted = SortedTask {
            subject: Some(name.into()),
            revision: 1,
            joined: 1,
        };
        fixture.groups.subjects.sorted.insert(id, sorted);
    }
    let lines = outline(&fixture.full());
    assert_eq!(lines[..2], ["This computer", "  app"]);
    let mut loose: Vec<_> = lines[2..4].iter().map(|line| line.trim()).collect();
    loose.sort_unstable();
    assert_eq!(loose, ["Work 2", "Work 3"]);
    assert_eq!(lines[5..7].join("").matches("Work").count(), 2);
    assert!(lines[4].trim().eq_ignore_ascii_case("api"));
    assert_eq!(lines[7], "    Colors");

    // Someone closed a heading. The session in front brings it back.
    let heading = "here/project:/app/#colors";
    let group = AgentGroups::home(&fixture.rows[0]);
    let heading_key = subject_key(&group, false, "Colors");
    if group == "project:/app" {
        assert_eq!(heading_key, heading);
    }
    let fold = togle_session::SubjectFold {
        group,
        subject: "Colors".into(),
        earlier: false,
    };
    fixture.groups.subjects.folded.push(fold);
    assert_eq!(outline(&fixture.full())[7], "    Colors +");
    fixture.front = Some(Place::Local(4));
    fixture.revealed = Some(Box::leak(heading_key.into_boxed_str()));
    let plan = fixture.full();
    assert_eq!(outline(&plan)[7], "    Colors");
    assert!(row(&plan, "here/session/4").chosen);

    fixture.groups.subjects.enabled = false;
    assert_eq!(outline(&fixture.full()).len(), 8);
}

#[test]
fn a_geni_session_is_a_normal_row_with_its_name_and_a_tag() {
    let paired = Place::Paired {
        device: "vps".into(),
        key: "7".into(),
    };
    let fixture = Fixture {
        rows: vec![session(1, "/app"), session(2, "/app")],
        hosts: vec![(
            host("vps", "Server"),
            Reach::Online,
            vec![shared(7), shared(8)],
        )],
        leads: HashMap::from([
            (Place::Local(1), "Friday release".to_owned()),
            (paired, "Server upkeep".to_owned()),
        ]),
        ..Fixture::default()
    };
    let plan = fixture.full();
    let row_of = |key: &str| row(&plan, key);
    let here = row_of("here/session/1");
    assert!(here.geni);
    assert_eq!(here.title, "Friday release");
    assert!(
        here.tip
            .starts_with("Geni · Can coordinate linked sessions")
    );
    assert_eq!(row_of("there/vps/session/7").title, "Server upkeep");
    assert!(!row_of("here/session/2").geni);
    // Each session stands once.
    let lines = outline(&plan);
    let friday = lines.iter().filter(|line| line.contains("Friday release"));
    assert_eq!(friday.count(), 1);
    // Search finds it by its name and by what it is.
    for words in ["friday", "geni"] {
        let found = fixture.plan(Which::All, words, Filter::All);
        assert!(outline(&found).iter().any(|line| line.contains("Friday")));
    }
}

#[test]
fn an_empty_computer_says_so_and_a_long_history_has_more_of_it() {
    let fixture = Fixture {
        hosts: vec![(host("vps", "Server"), Reach::Online, vec![])],
        ..Fixture::default()
    };
    assert_eq!(
        outline(&fixture.full()),
        [
            "This computer",
            "  (No sessions yet)",
            "Server",
            "  (No sessions shared)",
        ]
    );
    // Nothing that is empty shows among the results of a search.
    let found = fixture.plan(Which::All, "server", Filter::All);
    assert!(found.tree.computers.is_empty());
}

#[test]
fn queued_starts_stay_in_their_project_and_continuable_by_search() {
    let mut rows: Vec<_> = (1..=4).map(|id| session(id, "/work/project")).collect();
    for item in &mut rows {
        item.ended = true;
        item.can_resume = true;
        item.cli.as_mut().unwrap().provider = Provider::Codex;
        item.queued_start = item.id != 3;
        item.updated_at = 1;
    }
    let mut fixture = Fixture {
        rows,
        now: 200_000_000,
        ..Fixture::default()
    };
    fixture.groups.archived.insert(4);
    fixture.folds.archived = true;
    let expanded = fixture.full();
    let archived = row(&expanded, "here/session/4");
    assert!(!archived.queued_start && !archived.tip.contains("Continue"));
    assert!(!queued_start(&fixture.rows[3], &fixture.groups));
    fixture.folds.archived = false;
    for plan in [
        fixture.full(),
        fixture.plan(Which::All, "continue", Filter::All),
    ] {
        for id in [1, 2] {
            let item = row(&plan, &format!("here/session/{id}"));
            assert_eq!(item.title, format!("Work {id}"));
            assert!(item.queued_start && item.tip.contains("Continue"));
            assert!(item.tip.contains("Stopped"));
            assert_eq!(item.state, None);
            assert!(!item.fresh);
        }
        assert!(
            !outline(&plan)
                .iter()
                .any(|s| s.contains("Work 3") || s.contains("Work 4"))
        );
    }
    fixture.groups.archived.remove(&4);
    let restored = fixture.full();
    assert!(row(&restored, "here/session/4").queued_start);
    assert!(queued_start(&fixture.rows[3], &fixture.groups));
}
