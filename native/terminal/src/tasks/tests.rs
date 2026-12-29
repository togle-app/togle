use super::*;

#[test]
fn a_refresh_keeps_the_last_list_on_error_and_recovers() {
    let mut panel = TaskPanel {
        tasks: vec![task(1, "First", false)],
        ..TaskPanel::default()
    };
    panel.heard(Ok(Ok(true)));
    panel.heard(Ok(Err("Try again".into())));
    assert_eq!(panel.tasks[0].id, 1);
    assert_eq!(panel.unread.as_deref(), Some("Try again"));
    panel.heard(Err(std::io::ErrorKind::BrokenPipe.into()));
    assert!(panel.unread.is_some() && panel.listed);
    panel.heard(Ok(Ok(false)));
    assert!(panel.unread.is_none() && panel.listed);
}

fn task(id: u64, title: &str, done: bool) -> Task {
    Task {
        id,
        version: 1,
        title: title.into(),
        notes: String::new(),
        done,
        updated_at: None,
        sessions: Vec::new(),
        links_version: None,
        account: Default::default(),
    }
}

#[test]
fn renamed_tasks_show_the_provider_and_its_profile_not_the_task_title() {
    let mut row: Session = serde_json::from_value(serde_json::json!({
        "id":3,"pid":55,"folder":"repo","label":"Compare the notes",
        "cli":{"id":"one","name":"Work","provider":"claude"}
    }))
    .unwrap();
    let other = AgentProfile {
        id: "one".into(),
        name: "Personal".into(),
        provider: togle_session::Provider::Codex,
    };
    let linked = AgentProfile {
        id: "one".into(),
        name: "Design".into(),
        provider: togle_session::Provider::Claude,
    };
    let has = |row: &Session, profiles: &[&AgentProfile], provider: Provider, name: &str| {
        let (mark, account) = agent_of(row, profiles);
        assert!(mark == Some(provider.into()), "the mark of its program");
        assert_eq!(account, name);
    };
    has(&row, &[&other], Provider::Claude, "Work");
    has(&row, &[&other, &linked], Provider::Claude, "Design");
    row.cli = None;
    row.codex_profile = Some("one".into());
    has(&row, &[&linked, &other], Provider::Codex, "Personal");
    has(&row, &[&linked], Provider::Codex, "Codex");
    row.codex_profile = None;
    assert_eq!(agent_of(&row, &[&other]).1, "Saved conversation");
}

#[test]
fn a_task_ignores_stale_links_to_shells_and_scheduled_runs() {
    let master: Session = serde_json::from_value(serde_json::json!({
        "id":3,"pid":55,"folder":"repo","ended":true,
        "cli":{"id":"profile-1","name":"Work","provider":"claude"}
    }))
    .unwrap();
    let shell = Session {
        id: 1,
        parent: Some(3),
        cli: None,
        ended: false,
        ..master.clone()
    };
    let job = Session {
        id: 2,
        background_job: Some(1),
        ended: false,
        working: true,
        ..master.clone()
    };
    let rows = [shell, job, master];
    let panel = TaskPanel {
        selected_session: Some(1),
        ..Default::default()
    };
    let task = Task {
        sessions: vec![1, 2, 3],
        ..task(10, "Project", false)
    };
    assert_eq!(panel.linked_session(&task, &rows), Some(3));
    assert_eq!(task_session(&task, &rows).unwrap().id, 3);
    assert_eq!(panel.linked_session(&task, &rows[..2]), None);
    let archived = Default::default();
    assert_eq!(task_status(&task, &rows, &archived), TaskStatus::Open);
}

/// The place of a task in the list, with its neighbors.
fn pager(panel: &TaskPanel, task: &TaskTarget, sessions: &[Session]) -> review::Pager {
    let order = panel.order(sessions);
    review::Pager::locate(&order, task).expect("the task is in the list")
}

#[test]
fn review_pager_uses_the_visible_order_and_keeps_edits_between_tasks() {
    let mut panel = TaskPanel {
        tasks: vec![
            task(1, "Release archive", true),
            task(2, "Write instructions", false),
            task(3, "Release notes", false),
        ],
        ..TaskPanel::default()
    };
    let local = TaskTarget::Local;
    let first = review::Pager {
        position: 1,
        count: 3,
        previous: None,
        next: Some(local(2)),
    };
    assert_eq!(pager(&panel, &local(3), &[]), first);
    let last = review::Pager {
        position: 3,
        count: 3,
        previous: Some(local(2)),
        next: None,
    };
    assert_eq!(pager(&panel, &local(1), &[]), last);
    // A closed group hides its rows and keeps their places.
    panel.folds.turn("done", None);
    assert_eq!(pager(&panel, &local(1), &[]), last);
    panel.front.find = Find::of("release");
    let first = review::Pager {
        position: 1,
        count: 2,
        previous: None,
        next: Some(local(1)),
    };
    assert_eq!(pager(&panel, &local(3), &[]), first);
    let last = review::Pager {
        position: 2,
        count: 2,
        previous: Some(local(3)),
        next: None,
    };
    assert_eq!(pager(&panel, &local(1), &[]), last);

    panel.select(Some(local(3)));
    let mut draft = panel.tasks[2].clone();
    draft.notes = "Keep these unsaved notes".into();
    panel.draft = Some(draft);
    panel.select(Some(local(1)));
    assert!(panel.draft.is_none());
    panel.open_scheduled();
    let edit = panel
        .pending_edit()
        .expect("A hidden task still owns its edit");
    assert_eq!(edit, PendingEdit::Task(3));
    panel.reveal_edit(edit);
    assert_eq!(panel.selected, Some(local(3)));
    assert_eq!(panel.tab, TaskTab::All);
    assert!(panel.review_on_narrow);
    assert_eq!(
        panel.draft.as_ref().unwrap().notes,
        "Keep these unsaved notes"
    );
    assert!(panel.tasks[2].notes.is_empty());
    panel.adding.name = "Another task".into();
    let first = panel.pending_edit().unwrap();
    assert_eq!(first, PendingEdit::New);
    panel.reveal_edit(first);
    assert!(!panel.review_on_narrow && panel.adding.shows);
    assert_eq!(panel.adding.name, "Another task");
    panel.adding.name.clear();
    assert_eq!(panel.pending_edit(), Some(PendingEdit::Task(3)));
    // A request to Geni can name the account. Words already there keep theirs.
    panel.add_named("Call Kim".into(), Some("Personal"));
    assert_eq!(panel.adding.account, TaskAccount::Personal);
    panel.add_named("Another one".into(), None);
    assert_eq!(panel.adding.name, "Call Kim");
    assert_eq!(panel.adding.account, TaskAccount::Personal);
    panel.adding.name.clear();
    panel.add_named("Read notes".into(), None);
    assert_eq!(panel.adding.account, TaskAccount::Work);
}

#[test]
fn shared_tasks_with_matching_numbers_keep_their_device_identity() {
    let panel = TaskPanel {
        tasks: vec![task(1, "Local task", false)],
        shared: ["Laptop", "Server"]
            .into_iter()
            .map(|name| SharedTask {
                host: name.to_lowercase(),
                name: name.into(),
                server: name == "Server",
                title: "Shared task".into(),
                id: 1,
                activity: components::TaskActivity::agent(
                    TaskStatus::Ready,
                    0,
                    "/private/shared-project",
                    "Review",
                    Some("Test account"),
                ),
                reported: TaskStatus::Ready,
                agent: None,
            })
            .collect(),
        ..TaskPanel::default()
    };
    let laptop = TaskTarget::Shared("laptop".into(), 1);
    let server = TaskTarget::Shared("server".into(), 1);
    let page = pager(&panel, &laptop, &[]);
    assert_eq!(page.previous, Some(TaskTarget::Local(1)));
    assert_eq!(page.next, Some(server));

    let device = TaskDevice::Shared("server".into());
    let scope = TaskScope {
        device: Some(&device),
        ..TaskScope::default()
    };
    let (locals, _) = task_groups(&panel.tasks, &[], scope);
    let scope = TaskScope {
        device: Some(&device),
        ..TaskScope::default()
    };
    let (shared, _) = shared_groups(&panel.shared, scope);
    assert!(locals.is_empty());
    assert_eq!(shared.len(), 1);
    assert_eq!(shared[0].host, "server");
}

#[test]
fn a_new_request_moves_a_saved_task_and_a_poll_keeps_its_position() {
    let mut panel = TaskPanel {
        tasks: vec![
            Task {
                sessions: vec![8],
                ..task(1, "Check the build", false)
            },
            task(2, "Publish notes", false),
        ],
        ..TaskPanel::default()
    };
    let mut session: Session = serde_json::from_value(serde_json::json!({
        "id":8, "pid":42, "folder":"workspace", "working":true,
        "cli":{"id":"build","name":"Build","provider":"claude"}
    }))
    .unwrap();
    panel.observe_status(std::slice::from_ref(&session), &[]);
    let place = |panel: &TaskPanel, session: &Session| {
        let sessions = std::slice::from_ref(session);
        pager(panel, &TaskTarget::Local(1), sessions).position
    };
    assert_eq!(place(&panel, &session), 2);

    session.waiting = 1;
    let notice = |request| Attention {
        id: AttentionId {
            session: 8,
            request,
        },
        label: "Fixture agent".into(),
        provider: None,
        question: true,
        unread: true,
    };
    panel.observe_status(std::slice::from_ref(&session), &[notice(4)]);
    assert_eq!(place(&panel, &session), 1);
    let marked = panel.latest_change;
    panel.observe_status(std::slice::from_ref(&session), &[]);
    assert_eq!(panel.latest_change, marked);
    panel.observe_status(std::slice::from_ref(&session), &[notice(5)]);
    assert_eq!(panel.latest_change, marked + 1);
}

#[test]
fn a_closed_group_stays_closed_until_a_search_or_a_filter_finds_something_in_it() {
    let mut panel = TaskPanel::default();
    let task = Task {
        id: 1,
        version: 1,
        title: "Prepare release".into(),
        notes: "Check the migration".into(),
        done: false,
        updated_at: None,
        sessions: vec![10],
        links_version: None,
        account: Default::default(),
    };
    panel.tasks = vec![
        task.clone(),
        Task {
            id: 2,
            title: "Verify release artifacts".into(),
            notes: "Migration evidence attached".into(),
            done: true,
            sessions: Vec::new(),
            ..task
        },
    ];
    let session = Session {
        id: 10,
        pid: 11,
        folder: "workspace/Release".into(),
        parent: None,
        ended: false,
        codex_profile: Some("personal".into()),
        label: None,
        sign_in: false,
        waiting: 1,
        commands_running: false,
        new_turn: None,
        agent_status: None,
        working: true,
        background_job: None,
        account_agent: false,
        queued_start: false,
        can_resume: false,
        legacy_chat: false,
        cli: None,
        updated_at: 0,
        imported: None,
        outside: None,
        program: None,
    };
    let sessions = &[session];
    let (important, resolved) = task_groups(&panel.tasks, sessions, TaskScope::default());
    // Both groups are open until someone closes one.
    assert!(panel.folds.is_open("open", None) && panel.folds.is_open("done", None));
    panel.folds.turn("done", None);
    assert!(!panel.folds.is_open("done", None));
    assert_eq!(
        (important[0].0.id, important[0].1),
        (1, TaskStatus::NeedsInput)
    );
    assert_eq!((resolved[0].0.id, resolved[0].1), (2, TaskStatus::Resolved));

    let (important, resolved) = task_groups(
        &panel.tasks,
        sessions,
        TaskScope {
            status: Some(TaskStatus::Resolved),
            query: " MIGRATION ",
            ..TaskScope::default()
        },
    );
    assert!(important.is_empty());
    assert_eq!(resolved.len(), 1);
    // A search opens it, and the list without one keeps it closed.
    panel.front.find = Find::of(" MIGRATION ");
    let search = panel.scope().filter_id();
    assert!(search.is_some() && panel.folds.is_open("done", search));
    panel.folds.turn("done", search);
    assert!(!panel.folds.is_open("done", search));
    panel.front.find = Find::of("release");
    assert!(panel.folds.is_open("done", panel.scope().filter_id()));
    panel.front.find.close();
    assert_eq!(panel.scope().filter_id(), None);
    assert!(!panel.folds.is_open("done", None) && panel.folds.is_open("open", None));
    let (important, resolved) = task_groups(
        &panel.tasks,
        sessions,
        TaskScope {
            status: Some(TaskStatus::Open),
            query: "release",
            ..TaskScope::default()
        },
    );
    assert!(important.is_empty() && resolved.is_empty());

    let (important, resolved) = task_groups(
        &panel.tasks,
        sessions,
        TaskScope {
            device: Some(&TaskDevice::Local),
            project: Some("release"),
            ..TaskScope::default()
        },
    );
    assert_eq!(important.len(), 1);
    assert!(resolved.is_empty());
}

#[test]
fn a_task_shows_its_conversation_until_someone_wants_the_terminal() {
    let mut panel = TaskPanel::default();
    let (open, done) = (TaskTarget::Local(4), TaskTarget::Local(5));
    panel.select(Some(open.clone()));
    assert!(panel.chosen && !panel.shows_terminal(&open, false));
    // Nothing starts for a task that is done.
    assert!(panel.opens_agent(&open, false));
    assert!(!panel.opens_agent(&done, true));
    panel.chosen = false;
    panel.turn_face(open.clone(), true);
    assert!(panel.chosen && panel.shows_terminal(&open, false));
    // The next task has a terminal as well, except one that rests.
    assert!(panel.shows_terminal(&TaskTarget::Local(6), false));
    assert!(!panel.shows_terminal(&done, true));
    panel.turn_face(done.clone(), true);
    assert!(panel.shows_terminal(&done, true) && panel.opens_agent(&done, true));
    // What someone decided is still there when they come back.
    panel.turn_face(done.clone(), false);
    panel.select(Some(done.clone()));
    panel.select(Some(open.clone()));
    assert!(panel.shows_terminal(&open, false) && !panel.shows_terminal(&done, true));
    assert!(!panel.shows_terminal(&TaskTarget::Local(6), false));
}

#[test]
fn task_row_opens_review_when_its_title_is_clicked() {
    let mut panel = TaskPanel {
        tasks: vec![Task {
            id: 42,
            version: 1,
            title: "Prepare release".into(),
            notes: String::new(),
            done: false,
            updated_at: None,
            sessions: Vec::new(),
            links_version: None,
            account: Default::default(),
        }],
        ..TaskPanel::default()
    };
    let ctx = egui::Context::default();
    togle_native_terminal::theme::apply_desktop(&ctx);
    let mut draw = |events| {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(310.0, 480.0),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| panel.show_list(ui, &[]));
            },
        )
    };
    let position = draw(Vec::new())
        .shapes
        .iter()
        .find_map(|shape| {
            let egui::Shape::Text(text) = &shape.shape else {
                return None;
            };
            (text.galley.text() == "Prepare release").then(|| text.visual_bounding_rect().center())
        })
        .expect("visible task title");
    let mouse = |pressed| egui::Event::PointerButton {
        pos: position,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    draw(vec![egui::Event::PointerMoved(position), mouse(true)]);
    draw(vec![mouse(false)]);
    assert_eq!(panel.selected, Some(TaskTarget::Local(42)));
    assert!(panel.review_on_narrow);
}

/// "task navigation follows the visible Geni sessions coordinating each
/// agent" of the design.
#[test]
fn open_geni_goes_to_the_only_session_or_asks_which_of_them() {
    let place = Place::Local;
    // Session 1 leads 3 and 4. Session 2 leads 4.
    let led = [(1, 1), (3, 1), (4, 1), (2, 2), (4, 2)].map(|(a, b)| (place(a), place(b)));
    let opens = |id| to_geni(leads_of(&led, &place(id)));
    assert!(opens(5).is_none());
    // The task of a Geni session opens that session.
    assert!(matches!(opens(1), Some(Leads::Lead(Place::Local(1)))));
    assert!(matches!(opens(3), Some(Leads::Lead(Place::Local(1)))));
    let Some(Leads::Choose(both)) = opens(4) else {
        panic!("two sessions lead it");
    };
    assert_eq!(both, [place(1), place(2)]);
}
