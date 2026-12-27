use super::*;
use crate::tasks::{self, TaskPanel, review::Pager, task_groups, wall_millis};
use eframe::egui;
use togle_session::{Outside, Session, Task};

fn task(id: u64) -> Task {
    Task {
        id,
        version: 1,
        title: format!("Task {id}"),
        notes: String::new(),
        done: false,
        updated_at: None,
        sessions: vec![id],
        links_version: None,
        account: Default::default(),
    }
}

fn agent(id: u64, at: u64) -> Session {
    let mut row: Session = serde_json::from_value(serde_json::json!({
        "id": id, "pid": 42, "folder": "fixture", "working": true,
        "cli": {"id": "work", "name": "Work", "provider": "codex"}
    }))
    .unwrap();
    row.updated_at = at;
    row
}

/// How a task stands while nobody has archived a session.
fn task_status(task: &Task, sessions: &[Session]) -> TaskStatus {
    tasks::task_status(task, sessions, &Default::default())
}

/// The place of a task in the list of the page.
fn place(panel: &TaskPanel, task: &TaskTarget, sessions: &[Session]) -> usize {
    let order = panel.order(sessions);
    Pager::locate(&order, task).expect("it is there").position
}

#[test]
fn managed_and_external_agents_use_live_status_but_saved_and_resolved_tasks_do_not() {
    for outside in [
        None,
        Some(Outside::Terminal),
        Some(Outside::Window),
        Some(Outside::Background),
    ] {
        let mut task = task(7);
        let mut row = agent(7, 1_000);
        row.ended = outside.is_some();
        row.outside = outside;
        let status = |task: &Task, row: &Session| task_status(task, std::slice::from_ref(row));
        assert_eq!(status(&task, &row), TaskStatus::Working);
        row.working = false;
        assert_eq!(status(&task, &row), TaskStatus::Ready);
        row.waiting = 1;
        assert_eq!(status(&task, &row), TaskStatus::NeedsInput);
        task.done = true;
        assert_eq!(status(&task, &row), TaskStatus::Resolved);
        task.done = false;
        row.ended = true;
        row.outside = outside.map(|_| Outside::Saved);
        assert_eq!(status(&task, &row), TaskStatus::Open);
    }
}

#[test]
fn a_failed_exit_stays_visible_until_the_next_attempt() {
    let mut task = task(7);
    let mut failed = agent(7, 1_000);
    failed.ended = true;
    failed.set_agent_status(togle_session::AgentStatus::Failed);
    assert_eq!(
        task_status(&task, std::slice::from_ref(&failed)),
        TaskStatus::Failed
    );
    let mut next = agent(8, 2_000);
    task.sessions.push(8);
    assert_eq!(
        task_status(&task, &[failed.clone(), next.clone()]),
        TaskStatus::Working
    );
    next.ended = true;
    assert_eq!(
        task_status(&task, &[next, failed.clone()]),
        TaskStatus::Open
    );
    task.done = true;
    assert_eq!(task_status(&task, &[failed]), TaskStatus::Resolved);
}

#[test]
fn an_archived_session_asks_for_nothing_and_still_works() {
    use togle_session::AgentStatus::{Failed, Idle, Ready, Waiting, Watching, Working};
    let task = task(7);
    let mut row = agent(7, 1_000);
    let archived = [7].into();
    for (says, shows) in [
        (Waiting, TaskStatus::Open),
        (Failed, TaskStatus::Open),
        (Ready, TaskStatus::Open),
        (Idle, TaskStatus::Open),
        (Working, TaskStatus::Working),
        (Watching, TaskStatus::Watching),
    ] {
        row.set_agent_status(says);
        let rows = std::slice::from_ref(&row);
        assert_eq!(
            tasks::task_status(&task, rows, &archived),
            shows,
            "{says:?}"
        );
    }
    // It ended with an error before someone archived it.
    row.ended = true;
    row.set_agent_status(Failed);
    let rows = std::slice::from_ref(&row);
    assert_eq!(task_status(&task, rows), TaskStatus::Failed);
    assert_eq!(tasks::task_status(&task, rows, &archived), TaskStatus::Open);
}

#[test]
fn an_unread_previous_turn_cannot_make_a_cancelled_turn_ready() {
    let mut row = agent(7, 1_000);
    row.new_turn = Some(1);
    for (status, expected) in [
        (togle_session::AgentStatus::Working, TaskStatus::Working),
        (togle_session::AgentStatus::Waiting, TaskStatus::NeedsInput),
        (togle_session::AgentStatus::Idle, TaskStatus::Open),
        (togle_session::AgentStatus::Failed, TaskStatus::Failed),
        (togle_session::AgentStatus::Ready, TaskStatus::Ready),
    ] {
        row.set_agent_status(status);
        assert_eq!(TaskStatus::local(&row), expected);
        assert_eq!(TaskStatus::linked(status.as_str(), false), expected);
    }
}

#[test]
fn session_times_order_the_first_frame_and_polling_preserves_selection_and_age() {
    let mut panel = TaskPanel {
        tasks: vec![
            task(1),
            Task {
                updated_at: Some(9),
                ..task(2)
            },
        ],
        selected: Some(TaskTarget::Local(2)),
        ..TaskPanel::default()
    };
    let mut rows = [agent(1, 9_555), agent(2, 8_500)];
    rows[0].outside = Some(Outside::Terminal);
    rows[0].ended = true;
    let observe = |panel: &mut TaskPanel, rows: &[Session]| {
        panel.observe_status(rows, &[]);
        let (local, _) = task_groups(&panel.tasks, rows, panel.scope());
        combined(local, vec![], &panel.status_stamps, rows)
            .into_iter()
            .map(|row| (row.key, row.updated))
            .collect::<Vec<_>>()
    };
    let first = vec![(TaskTarget::Local(1), 9_555), (TaskTarget::Local(2), 9_000)];
    assert_eq!(observe(&mut panel, &rows), first);
    rows[1].updated_at = 10_333;
    assert_eq!(observe(&mut panel, &rows), first);
    rows[1].waiting = 1;
    let reordered = observe(&mut panel, &rows);
    assert!(reordered[0].0 == TaskTarget::Local(2));
    assert!(reordered[0].1 > 10_333);
    assert_eq!(panel.selected, Some(TaskTarget::Local(2)));
    assert_eq!(place(&panel, &TaskTarget::Local(2), &rows), 1);
}

#[test]
fn imported_link_tokens_do_not_appear_on_the_page_of_a_task() {
    let mut row = task(1);
    row.notes = "Original agent session · codex-work:thread".into();
    assert_eq!(crate::tasks::visible_notes(&row), "");
    let rows = combined(
        vec![(&row, TaskStatus::Working)],
        vec![],
        &BTreeMap::new(),
        &[],
    );
    let shown = rows[0].row(1_000);
    assert_eq!(
        (shown.title.as_str(), shown.detail.as_str()),
        ("Task 1", HERE)
    );
    row.notes.push_str("\nCustom notes stay visible");
    assert_eq!(crate::tasks::visible_notes(&row), row.notes);
}

#[test]
fn simultaneous_imports_keep_the_most_recent_agent_first() {
    let mut panel = TaskPanel {
        tasks: vec![
            Task {
                updated_at: Some(100),
                ..task(2)
            },
            Task {
                updated_at: Some(100),
                ..task(1)
            },
        ],
        ..TaskPanel::default()
    };
    let rows = [agent(1, 99_123), agent(2, 2_000)];
    panel.observe_status(&rows, &[]);
    let (local, _) = task_groups(&panel.tasks, &rows, panel.scope());
    let feed = combined(local, vec![], &panel.status_stamps, &rows);
    assert!(feed[0].key == TaskTarget::Local(1));
    assert_eq!(place(&panel, &feed[0].key, &rows), 1);
}

#[test]
fn a_row_says_where_its_task_is_and_when_its_agent_is_gone() {
    let task = task(1);
    let stamps = BTreeMap::new();
    let shared = SharedTask {
        host: "b".into(),
        name: "Laptop".into(),
        server: false,
        id: 1,
        title: "Shared".into(),
        activity: togle_native_terminal::ui::TaskActivity::agent(
            TaskStatus::Working,
            2_000,
            "project",
            "Agent",
            None,
        ),
        reported: TaskStatus::Working,
        agent: None,
    };
    let sessions = [agent(1, 1_000)];
    let rows = combined(
        vec![(&task, TaskStatus::Working)],
        vec![&shared],
        &stamps,
        &sessions,
    );
    assert!(rows[0].key == TaskTarget::Shared("b".into(), 1));
    let says = |row: &FeedRow<'_>| row.row(62_000);
    assert_eq!(says(&rows[0]).detail, "Laptop");
    assert_eq!(says(&rows[1]).detail, HERE);
    assert_ne!(says(&rows[0]).key, says(&rows[1]).key);
    assert_eq!(says(&rows[0]).time, "1m");
    let stale = combined(vec![(&task, TaskStatus::Open)], vec![], &stamps, &[]);
    assert_eq!(says(&stale[0]).detail, "Session unavailable");
}

#[test]
fn narrow_desktop_list_paints_status_and_age_and_moves_only_for_reorders() {
    let ctx = egui::Context::default();
    togle_native_terminal::theme::apply_desktop_style(&ctx);
    let mut panel = TaskPanel {
        tasks: vec![task(1), task(2)],
        selected: Some(TaskTarget::Local(1)),
        ..TaskPanel::default()
    };
    let now = wall_millis();
    let mut rows = [agent(1, now - 65_000), agent(2, now - 185_000)];
    let mut draw = |time, rows: &[Session]| {
        panel.observe_status(rows, &[]);
        let out = ctx.run(
            egui::RawInput {
                time: Some(time),
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(256., 520.),
                )),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE.inner_margin(egui::Margin::symmetric(9, 16)))
                    .show(ctx, |ui| panel.show_list(ui, rows));
            },
        );
        out.shapes
            .into_iter()
            .filter_map(|shape| {
                let egui::Shape::Text(text) = shape.shape else {
                    return None;
                };
                Some((text.galley.text().to_owned(), text.visual_bounding_rect()))
            })
            .collect::<BTreeMap<_, _>>()
    };
    let before = draw(1., &rows);
    assert!(before["Task 1"].top() < before["Task 2"].top());
    assert!(before["1m"].left() > before["Task 1"].right());
    assert!(before["1m"].right() <= 247.);
    assert!(before["Scheduled"].right() <= 247., "{before:?}");
    assert!(before.contains_key("Working"));
    rows[1].waiting = 1;
    let start = draw(1.1, &rows);
    let middle = draw(1.16, &rows);
    let end = draw(1.5, &rows);
    assert!(start["Task 2"].top() > middle["Task 2"].top());
    assert!(middle["Task 2"].top() > end["Task 2"].top());
    assert!(end["Task 2"].top() < end["Task 1"].top());
    // The end of a turn moves nothing.
    rows[0].working = false;
    let ready = draw(1.6, &rows);
    assert_eq!(ready["Task 1"], end["Task 1"]);
    assert_eq!(ready["Task 2"], end["Task 2"]);
    ctx.style_mut(|style| style.animation_time = 0.);
    rows[0].waiting = 1;
    let reduced = draw(1.7, &rows);
    assert!(reduced["Task 1"].top() < reduced["Task 2"].top());
    assert_eq!(panel.selected, Some(TaskTarget::Local(1)));
}

/// The ring of an agent that works keeps its own rhythm by these ids.
#[test]
fn a_row_keeps_its_ids_in_another_place() {
    let ctx = egui::Context::default();
    togle_native_terminal::theme::apply_desktop_style(&ctx);
    ctx.style_mut(|style| style.animation_time = 0.);
    ctx.enable_accesskit();
    let mut panel = TaskPanel {
        tasks: vec![task(1), task(2), task(3)],
        ..TaskPanel::default()
    };
    let mut rows = [agent(1, 3_000), agent(2, 2_000), agent(3, 1_000)];
    let mut draw = |rows: &[Session]| {
        panel.observe_status(rows, &[]);
        let place = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(256., 520.));
        let input = egui::RawInput {
            screen_rect: Some(place),
            ..Default::default()
        };
        let out = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| panel.show_list(ui, rows));
        });
        let update = out.platform_output.accesskit_update.unwrap();
        let named = update.nodes.into_iter().filter_map(|(id, node)| {
            // The name of a row begins with its title.
            let name = node.label()?.strip_prefix("Task ")?;
            let name = name.split_whitespace().next()?.to_owned();
            let row = node.role() == egui::accesskit::Role::Button;
            row.then_some((name, (id, node.bounds()?.y0)))
        });
        named.collect::<BTreeMap<_, _>>()
    };
    let before = draw(&rows);
    assert_eq!(before.len(), 3, "{before:?}");
    rows[2].waiting = 1;
    let after = draw(&rows);
    assert!(before["3"].1 > before["2"].1 && after["3"].1 < after["1"].1);
    for (name, (id, _)) in &before {
        assert_eq!(after[name].0, *id, "{name}");
    }
}

#[test]
fn an_agent_that_starts_or_finishes_its_work_keeps_its_place() {
    let mut panel = TaskPanel {
        tasks: vec![task(1), task(2), task(3)],
        ..TaskPanel::default()
    };
    let mut rows = [agent(1, 3_000), agent(2, 2_000), agent(3, 1_000)];
    let order = |panel: &mut TaskPanel, rows: &[Session]| {
        panel.observe_status(rows, &[]);
        let (local, _) = task_groups(&panel.tasks, rows, panel.scope());
        let feed = combined(local, vec![], &panel.status_stamps, &[]);
        feed.into_iter()
            .map(|row| (row.key, row.updated > 1_000_000))
            .collect::<Vec<_>>()
    };
    let local = TaskTarget::Local;
    let first = vec![(local(1), false), (local(2), false), (local(3), false)];
    assert_eq!(order(&mut panel, &rows), first);
    // The time is new, the place is not.
    let kept = vec![(local(1), false), (local(2), false), (local(3), true)];
    for working in [false, true, false, true] {
        rows[2].working = working;
        assert_eq!(order(&mut panel, &rows), kept);
    }
    // Only a question brings it up, and the answer leaves it there.
    let asked = vec![(local(3), true), (local(1), false), (local(2), false)];
    for (waiting, working) in [(1, true), (0, true), (0, false)] {
        (rows[2].waiting, rows[2].working) = (waiting, working);
        assert_eq!(order(&mut panel, &rows), asked);
    }
}
