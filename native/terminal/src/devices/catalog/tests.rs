use super::*;
use crate::devices::Reach;

fn host(id: &str, scope: &str) -> PairedHost {
    serde_json::from_value(serde_json::json!({
        "device":id, "name":format!("Server {id}"), "project_task_scope":scope,
        "server":true
    }))
    .unwrap()
}
fn row(key: &str) -> SharedSession {
    SharedSession {
        key: key.into(),
        group: None,
        title: format!("Ticket {key}"),
        agent: "claude".into(),
        profile_label: None,
        folder: "/project".into(),
        state: "running".into(),
        waiting: false,
        updated_at: 101,
        can_read: true,
        can_send: true,
        terminal: true,
        elsewhere: false,
        archived: false,
        mine: true,
    }
}
fn report(entry: &mut Entry, at: Instant, rows: Vec<SharedSession>) {
    entry.requested = Some(at);
    entry.receive(
        Some(Reply::PairedSessions {
            sessions: rows,
            history: None,
            can_setup: true,
            geni_sessions: false,
            can_usage: Some(true),
            services: None,
            group_access: None,
        }),
        at,
    );
}

#[test]
fn shared_review_needs_one_current_readable_agent_on_the_same_pairing() {
    use crate::devices::PairedTasks;
    use togle_native_terminal::ui::TaskStatus;
    use togle_session::PairedProjectTask;

    let now = Instant::now();
    let mut directory = PairedSessions::default();
    directory.replace_hosts(vec![host("one", "scope"), host("two", "elsewhere")]);
    let mut task = PairedProjectTask {
        id: 8,
        title: "Review".into(),
        done: false,
        agents: vec!["7".into()],
        revision: None,
    };
    let tasks = PairedTasks::from_report(host("one", "scope"), now, task.clone());
    report(
        directory.catalog.entries.get_mut("two").unwrap(),
        now,
        vec![row("7")],
    );
    // The page shows the conversation of a task only with an agent of its own.
    let agent = |tasks: &PairedTasks, task: &PairedProjectTask, directory: &PairedSessions| {
        tasks.agent("one", task, directory)
    };
    assert_eq!(agent(&tasks, &task, &directory), None);
    let update = |directory: &mut PairedSessions, at, rows| {
        report(directory.catalog.entries.get_mut("one").unwrap(), at, rows)
    };
    let mut a = row("7");
    update(&mut directory, now - EXPIRY, vec![a.clone()]);
    assert_eq!(agent(&tasks, &task, &directory), None);
    a.profile_label = Some("Research".into());
    update(&mut directory, now, vec![a.clone()]);
    assert_eq!(
        tasks.activity("one", &task, &directory).status,
        TaskStatus::Working
    );
    let current = Some((7, "Claude Code · Research".to_owned()));
    assert_eq!(agent(&tasks, &task, &directory), current);
    // Its computer shares this task without a way to change it.
    let can = tasks.can("one", 8, &directory).unwrap();
    assert!(can.reads && !can.mark && !can.rename && !can.saves);
    assert_eq!(can.agents, [("7".to_owned(), "Ticket 7".to_owned())]);
    assert!(directory.can_open("one", "7"));
    directory.chat.sending = true;
    assert!(!directory.can_open("one", "7"));
    directory.chat.sending = false;
    let expired = PairedTasks::from_report(host("one", "scope"), now - EXPIRY, task.clone());
    assert_eq!(expired.can("one", 8, &directory), None);
    let replacement = PairedTasks::from_report(host("one", "new"), now, task.clone());
    assert_eq!(agent(&replacement, &task, &directory), None);
    let can = replacement.can("one", 8, &directory).unwrap();
    assert!(can.agents.is_empty());
    let mut ambiguous = task.clone();
    ambiguous.agents.push("12".into());
    let multi = PairedTasks::from_report(host("one", "scope"), now, ambiguous.clone());
    assert_eq!(agent(&multi, &ambiguous, &directory), None);
    // Older replies cannot supersede the current grant.
    update(&mut directory, now - EXPIRY, vec![]);
    assert_eq!(agent(&tasks, &task, &directory), current);
    a.waiting = true;
    update(&mut directory, now, vec![a.clone()]);
    assert_eq!(
        tasks.activity("one", &task, &directory).status,
        TaskStatus::NeedsInput
    );
    task.done = true;
    assert_eq!(
        tasks.activity("one", &task, &directory).status,
        TaskStatus::Resolved
    );
    task.done = false;
    a.can_read = false;
    update(&mut directory, now, vec![a.clone()]);
    assert_eq!(agent(&tasks, &task, &directory), None);
    assert_eq!(
        tasks.activity("one", &task, &directory).status,
        TaskStatus::Open
    );
    a.can_read = true;
    a.agent = "terminal".into();
    update(&mut directory, now, vec![a]);
    assert_eq!(agent(&tasks, &task, &directory), None);
}

#[test]
fn a_session_page_belongs_to_one_pairing_and_supersedes_a_slow_poll() {
    let mut paired = PairedSessions::default();
    paired.replace_hosts(vec![host("one", "first"), host("two", "second")]);
    let at = Instant::now();
    let source = paired.catalog.entries.get_mut("one").unwrap();
    report(source, at, vec![row("2")]);
    assert!(matches!(
        source.request(Some(2)),
        Action::StartDeviceRead { .. }
    ));
    source.show_page(at, 1);
    assert_eq!(source.page, 0, "older hosts have no history controls");
    source.snapshot.as_mut().unwrap().history = Some(togle_session::SessionPage {
        page: 0,
        more: true,
    });
    source.show_page(at, 2);
    assert_eq!(source.page, 0);
    source.show_page(at + EXPIRY, 1);
    assert_eq!(source.page, 0);
    source.ticket = Some((3, at));
    source.show_page(at, 1);
    source.receive(Some(Reply::DeviceSessions(vec![row("stale")])), at);
    assert_eq!(source.current(at).unwrap().rows[0].key, "2");
    let Action::StartDeviceHistory { device, window } = source.request(Some(2)) else {
        panic!("expected a history request")
    };
    assert_eq!(device, "one");
    assert_eq!(
        window,
        togle_session::SessionWindow {
            page: 1,
            focus: Some(2)
        }
    );
    assert_eq!(paired.catalog.entries["two"].page, 0);
    paired.replace_hosts(vec![host("one", "replacement")]);
    assert_eq!(paired.catalog.entries["one"].page, 0);
    assert!(paired.catalog.entries["one"].current(at).is_none());
}

#[test]
fn paired_usage_follows_only_the_current_incoming_session_report() {
    let mut paired = PairedSessions::default();
    let mut device = host("one", "scope");
    device.agent_usage = Some(false);
    paired.replace_hosts(vec![device]);
    let access = |paired: &PairedSessions, now: Instant| paired.usage_hosts(now).next().unwrap().1;
    assert_eq!(access(&paired, Instant::now()), UsageAccess::Offline);
    paired.device = Some("one".into());
    paired.received_list(Vec::new(), None, false, Some(true), None, None);
    assert_eq!(access(&paired, Instant::now()), UsageAccess::Shared);
    paired.received_list(Vec::new(), None, true, Some(false), None, None);
    assert_eq!(access(&paired, Instant::now()), UsageAccess::Private);
    paired.received_list(Vec::new(), None, true, None, None, None);
    assert_eq!(access(&paired, Instant::now()), UsageAccess::Unknown);
    assert_eq!(
        access(&paired, Instant::now() + EXPIRY),
        UsageAccess::Offline
    );
}

#[test]
fn reload_only_reveals_an_unsaved_draft_on_its_currently_shared_device() {
    let mut paired = PairedSessions::default();
    let now = Instant::now();
    paired.replace_hosts(vec![host("one", "first"), host("two", "second")]);
    let key = ("one".to_owned(), "same".to_owned());
    paired.drafts.entry(key.clone()).or_default().draft = "Hidden edit".into();
    report(
        paired.catalog.entries.get_mut("two").unwrap(),
        now,
        vec![row("same")],
    );
    assert!(paired.pending_draft(now).is_none());
    report(
        paired.catalog.entries.get_mut("one").unwrap(),
        now,
        vec![row("same")],
    );
    assert_eq!(paired.pending_draft(now), Some(key.clone()));
    assert!(paired.pending_draft(now + EXPIRY).is_none());
    let mut hidden = row("same");
    hidden.can_read = false;
    report(
        paired.catalog.entries.get_mut("one").unwrap(),
        now + POLL,
        vec![hidden],
    );
    assert!(paired.pending_draft(now + POLL).is_none());
    assert_eq!(paired.drafts[&key].draft, "Hidden edit");
    paired.replace_hosts(vec![host("one", "replacement"), host("two", "second")]);
    assert!(!paired.drafts.contains_key(&key));
}

#[test]
fn a_hidden_question_blocks_dev_reload_only_for_its_live_pairing_and_session() {
    let now = Instant::now();
    for change in 0..4 {
        let mut paired = PairedSessions::default();
        paired.replace_hosts(vec![host("one", "first"), host("two", "second")]);
        for entry in paired.catalog.entries.values_mut() {
            report(entry, now, vec![row("7"), row("8")]);
        }
        paired.device = Some("one".into());
        paired.select(("7".into(), "Question".into()));
        assert!(!paired.has_unfinished_input());
        paired.chat = crate::devices::chat::editing_answer();
        assert!(paired.has_unfinished_input());
        paired.select(("8".into(), "Another task".into()));
        assert!(!paired.chat.local.unsaved());
        paired.show_local();
        paired.device = Some("two".into());
        paired.select(("7".into(), "Same key on a different device".into()));
        assert!(!paired.chat.local.unsaved() && paired.has_unfinished_input());
        let key = ("one".to_owned(), "7".to_owned());
        assert_eq!(paired.pending_draft(now), Some(key.clone()));
        paired.show_local();
        paired.sync_selection(now);
        assert!(paired.has_unfinished_input());
        match change {
            0 => paired.replace_hosts(vec![host("one", "new-account")]),
            1 => paired.sync_selection(now + EXPIRY),
            2 => {
                let mut revoked = row("7");
                revoked.can_send = false;
                report(
                    paired.catalog.entries.get_mut("one").unwrap(),
                    now + POLL,
                    vec![revoked],
                );
                paired.sync_selection(now + POLL);
            }
            _ => {
                paired.device = Some(key.0);
                paired.select((key.1, "Question".into()));
                assert!(paired.chat.local.answering());
                paired.clear_chat();
            }
        }
        assert!(!paired.has_unfinished_input(), "{change}");
        assert!(paired.pending_draft(now + POLL).is_none());
    }
}

#[test]
fn an_empty_report_restores_the_connection_and_clears_old_sessions() {
    let mut computer = host("mac", "pairing");
    computer.server = false;
    let mut entry = Entry::new(computer);
    let at = Instant::now();
    report(&mut entry, at, vec![row("old")]);
    entry.requested = Some(at + POLL);
    entry.receive(None, at + POLL);
    assert_eq!(entry.reach(at + POLL), Reach::Offline);
    assert_eq!(entry.rows().len(), 1);
    let back = at + 2 * POLL;
    entry.requested = Some(back);
    entry.receive(
        Some(Reply::PairedSessions {
            sessions: Vec::new(),
            history: None,
            can_setup: false,
            geni_sessions: false,
            can_usage: Some(false),
            services: None,
            group_access: None,
        }),
        back,
    );
    assert_eq!(entry.reach(back), Reach::Online);
    assert!(entry.rows().is_empty());
    let current = entry.current(back).unwrap();
    assert!(!current.can_setup && current.can_usage == Some(false));
    assert_ne!(entry.reach(back + EXPIRY), Reach::Online);
}

#[test]
fn late_or_failed_reports_cannot_authorize_a_session() {
    let mut entry = Entry::new(host("one", "original"));
    let start = Instant::now();
    entry.requested = Some(start);
    entry.ticket = Some((34, start));
    entry.retry();
    entry.receive(Some(Reply::DeviceReadPending), start + POLL);
    assert_eq!(entry.ticket, Some((34, start)));
    assert_eq!(entry.requested, Some(start));
    entry.receive(
        Some(Reply::DeviceSessions(vec![row("one")])),
        start + EXPIRY,
    );
    assert!(entry.failed && entry.current(start + EXPIRY).is_none());
    report(&mut entry, start + EXPIRY, vec![row("two")]);
    assert_eq!(entry.current(start + EXPIRY).unwrap().rows[0].key, "two");
    assert!(entry.current(start + EXPIRY * 2).is_none());
    entry.receive(
        Some(Reply::Error(togle_session::UPDATE_REQUIRED.into())),
        start + EXPIRY + POLL,
    );
    assert!(entry.snapshot.is_none() && entry.failed && entry.update);
}

#[test]
fn fresh_foreground_read_wins_over_a_slower_background_request() {
    let mut paired = PairedSessions::default();
    paired.replace_hosts(vec![host("one", "first")]);
    paired.device = Some("one".into());
    let before = Instant::now() - POLL;
    let entry = paired.catalog.entries.get_mut("one").unwrap();
    entry.requested = Some(before);
    entry.ticket = Some((17, before));
    paired.received_list(vec![row("new")], None, true, Some(true), None, None);
    let entry = paired.catalog.entries.get_mut("one").unwrap();
    entry.receive(
        Some(Reply::DeviceSessions(vec![row("old")])),
        Instant::now(),
    );
    assert_eq!(entry.snapshot.as_ref().unwrap().rows[0].key, "new");
    assert!(entry.ticket.is_none());
}

fn live_with_pending_list() -> (PairedSessions, Instant) {
    let mut paired = PairedSessions::default();
    paired.replace_hosts(vec![host("one", "first")]);
    let at = Instant::now();
    report(
        paired.catalog.entries.get_mut("one").unwrap(),
        at - REFRESH,
        vec![row("7")],
    );
    paired.device = Some("one".into());
    paired.selected = Some(("7".into(), "Ticket 7".into()));
    paired.sync_selection(at);
    let entry = paired.catalog.entries.get_mut("one").unwrap();
    entry.requested = Some(at);
    entry.ticket = Some((42, at));
    (paired, at)
}

#[test]
fn latest_live_status_survives_only_the_list_already_in_flight() {
    let (mut paired, at) = live_with_pending_list();
    assert!(paired.report_status(AgentStatus::Waiting));
    assert!(paired.sessions[0].waiting);
    let entry = paired.catalog.entries.get_mut("one").unwrap();
    assert_eq!(entry.current(at).unwrap().at, at - REFRESH);
    entry.receive(Some(Reply::DeviceReadPending), at + POLL);
    assert!(paired.report_status(AgentStatus::Ready));
    assert!(!paired.report_status(AgentStatus::Ready));

    let mut older = row("7");
    older.title = "Renamed".into();
    older.can_send = false;
    older.can_read = false;
    older.waiting = true;
    let entry = paired.catalog.entries.get_mut("one").unwrap();
    entry.receive(Some(Reply::DeviceSessions(vec![older])), at + 2 * POLL);
    let snapshot = entry.current(at + 2 * POLL).unwrap();
    assert_eq!(snapshot.at, at);
    assert_eq!(snapshot.rows[0].state, "ready");
    assert!(!snapshot.rows[0].waiting);
    paired.sync_selection(at + 2 * POLL);
    let header = &paired.sessions[0];
    assert_eq!(header.state, "ready");
    assert_eq!(header.title, "Renamed");
    assert!(!header.waiting && !header.can_read && !header.can_send && paired.show_terminal);

    report(
        paired.catalog.entries.get_mut("one").unwrap(),
        at + REFRESH,
        vec![row("7")],
    );
    paired.sync_selection(at + REFRESH);
    assert_eq!(paired.sessions[0].state, "running");
}

#[test]
fn a_live_status_cannot_restore_terminal_access_or_follow_a_selection() {
    let (mut paired, at) = live_with_pending_list();
    paired.report_status(AgentStatus::Waiting);
    let mut denied = row("7");
    denied.terminal = false;
    let entry = paired.catalog.entries.get_mut("one").unwrap();
    entry.receive(Some(Reply::DeviceSessions(vec![denied])), at + POLL);
    paired.sync_selection(at + POLL);
    assert!(paired.reset_terminal && !paired.show_terminal);
    assert!(!paired.report_status(AgentStatus::Ready));
    assert!(!paired.sessions[0].waiting && !paired.sessions[0].terminal);
    assert_eq!(paired.sessions[0].state, "running");

    let (mut paired, at) = live_with_pending_list();
    paired.report_status(AgentStatus::Waiting);
    paired.show_local();
    let entry = paired.catalog.entries.get_mut("one").unwrap();
    entry.receive(Some(Reply::DeviceSessions(vec![row("7")])), at + POLL);
    assert!(!entry.current(at + POLL).unwrap().rows[0].waiting);

    let (mut paired, at) = live_with_pending_list();
    paired.report_status(AgentStatus::Ready);
    let entry = paired.catalog.entries.get_mut("one").unwrap();
    entry.receive(Some(Reply::DeviceSessions(vec![row("7")])), at + EXPIRY);
    assert!(entry.snapshot.is_none() && entry.live_status.is_none());
    paired.sync_selection(at + EXPIRY);
    assert!(paired.selected.is_none() && paired.sessions.is_empty());
}

#[test]
fn new_sessions_and_dev_reload_require_current_reports_on_the_same_host() {
    let mut paired = PairedSessions::default();
    paired.replace_hosts(vec![host("two", "second"), host("one", "primary")]);
    assert!(paired.session_hosts().is_empty());
    let at = Instant::now();
    for entry in paired.catalog.entries.values_mut() {
        report(entry, at, vec![row("same-key")]);
    }
    paired.device = Some("one".into());
    paired.selected = Some(("same-key".into(), "First".into()));
    paired.show_terminal = true;
    let view = paired.dev_view().expect("current session");
    assert_eq!(paired.session_hosts()[0].0, "one");
    let saved = serde_json::to_value(view).unwrap();
    assert_eq!(saved["scope"], "primary");
    assert_eq!(saved["device"], "one");
    assert_eq!(saved["terminal"], true);
    let entry = paired.catalog.entries.get_mut("one").unwrap();
    entry.requested = Some(at);
    entry.receive(
        Some(Reply::PairedSessions {
            sessions: vec![],
            history: None,
            can_setup: false,
            geni_sessions: false,
            can_usage: Some(false),
            services: None,
            group_access: None,
        }),
        at,
    );
    assert!(paired.dev_view().is_none());
    let hosts = paired.session_hosts();
    assert_eq!(hosts.len(), 1);
    assert_eq!(hosts[0].0, "two");
    paired.replace_hosts(vec![host("two", "replacement")]);
    assert!(paired.session_hosts().is_empty() && paired.dev_view().is_none());
}

#[test]
fn replacing_a_pairing_discards_only_that_device_and_its_tickets() {
    let mut paired = PairedSessions::default();
    paired.replace_hosts(vec![host("one", "first"), host("two", "other")]);
    let at = Instant::now();
    for (id, entry) in &mut paired.catalog.entries {
        report(entry, at, vec![row(id)]);
        entry.ticket = Some((22, at));
        paired
            .drafts
            .insert((id.clone(), "42".into()), Default::default());
    }
    paired.device = Some("one".into());
    paired.selected = Some(("one".into(), "Current session".into()));
    paired.ticket = Some(77);
    paired.replace_hosts(vec![host("one", "replacement"), host("two", "other")]);
    assert!(!paired.in_use());
    assert!(paired.ticket.is_none() && paired.selected.is_none() && paired.reset_terminal);
    let one = &paired.catalog.entries["one"];
    assert!(one.snapshot.is_none() && one.ticket.is_none());
    let two = &paired.catalog.entries["two"];
    assert!(two.snapshot.is_some() && two.ticket.is_some());
    assert_eq!(paired.drafts.len(), 1);
    assert!(paired.drafts.contains_key(&("two".into(), "42".into())));
    paired.replace_hosts(Vec::new());
    assert!(paired.drafts.is_empty() && paired.catalog.entries.is_empty());
}

#[test]
fn session_permissions_and_counts_follow_the_latest_report() {
    let mut paired = PairedSessions::default();
    paired.replace_hosts(vec![host("one", "first"), host("two", "second")]);
    let at = Instant::now();
    let mut first = row("first");
    first.waiting = true;
    first.can_read = false;
    let mut other = row("other");
    other.agent = "codex".into();
    other.updated_at = 0;
    report(
        paired.catalog.entries.get_mut("one").unwrap(),
        at,
        vec![first.clone()],
    );
    report(
        paired.catalog.entries.get_mut("two").unwrap(),
        at,
        vec![other],
    );
    let list = paired.listed(false);
    let listed: Vec<_> = list
        .iter()
        .map(|one| (one.host.name.as_str(), one.reach, one.rows.len()))
        .collect();
    let online = Reach::Online;
    assert_eq!(
        listed,
        [("Server one", online, 1), ("Server two", online, 1)]
    );
    paired.device = Some("one".into());
    paired.selected = Some(("first".into(), "Old title".into()));
    paired.chat.view.can_send = true;
    paired.ticket = Some(18);
    paired.sync_selection(at);
    assert!(paired.show_terminal && paired.ticket.is_none() && !paired.chat.view.can_send);
    assert_eq!(paired.selected.as_ref().unwrap().1, first.title);
    first.can_read = true;
    first.terminal = false;
    report(
        paired.catalog.entries.get_mut("one").unwrap(),
        at + POLL,
        vec![first],
    );
    paired.sync_selection(at + POLL);
    assert!(paired.reset_terminal && !paired.show_terminal && paired.selected.is_some());
    report(
        paired.catalog.entries.get_mut("one").unwrap(),
        at + 2 * POLL,
        Vec::new(),
    );
    paired.sync_selection(at + 2 * POLL);
    assert!(paired.selected.is_none());
    assert!(paired.notice.is_some());
}

#[test]
fn paired_layouts_clear_on_permission_and_pairing_changes() {
    let mut paired = PairedSessions::default();
    paired.replace_hosts(vec![host("one", "first"), host("two", "second")]);
    let now = Instant::now();
    for (id, scope) in [("one", "first"), ("two", "second")] {
        report(
            paired.catalog.entries.get_mut(id).unwrap(),
            now,
            vec![row("same")],
        );
        let view = serde_json::from_value(serde_json::json!({
            "tree":{"Pane":"Primary"},"current":"Primary","zoom":null,"numbers":{"extra":1}
        }))
        .unwrap();
        paired.device = Some(id.into());
        paired.selected = Some(("same".into(), "Same title".into()));
        paired.terminals.restore_layout(Some(view));
        paired.leave_terminal_view();
        let key = (id.to_owned(), scope.to_owned(), "same".to_owned());
        assert!(paired.kept.keys().contains(&&key));
    }
    paired.prune_terminals(now);
    assert_eq!(paired.kept.keys().len(), 2);
    let mut denied = row("same");
    denied.terminal = false;
    report(
        paired.catalog.entries.get_mut("two").unwrap(),
        now,
        vec![denied],
    );
    paired.prune_terminals(now);
    assert_eq!(paired.kept.keys().len(), 1);
    paired.replace_hosts(vec![host("one", "replacement"), host("two", "second")]);
    assert!(paired.kept.keys().is_empty());
}

#[test]
fn a_computer_that_went_away_keeps_its_last_sessions_until_it_answers() {
    let mut paired = PairedSessions::default();
    paired.replace_hosts(vec![host("one", "first"), host("two", "second")]);
    let listed = |paired: &mut PairedSessions| {
        let list = paired.listed(false);
        let list = list.into_iter().map(|one| {
            let rows = one.rows.iter().map(|row| row.key.clone()).collect();
            (one.reach, rows, one.starts)
        });
        list.collect::<Vec<(Reach, Vec<String>, bool)>>()
    };
    let none = (Reach::Connecting, vec![], false);
    assert_eq!(listed(&mut paired), [none.clone(), none.clone()]);
    let now = Instant::now();
    let one = paired.catalog.entries.get_mut("one").unwrap();
    report(one, now - EXPIRY, vec![row("7"), row("8")]);
    // The last answer is too old. Its sessions stay, and nothing starts there.
    let sessions = vec!["7".to_owned(), "8".to_owned()];
    let one = &listed(&mut paired)[0];
    assert_ne!(one.0, Reach::Online);
    assert!(one.1 == sessions && !one.2);
    let one = paired.catalog.entries.get_mut("one").unwrap();
    report(one, now, vec![row("8")]);
    let back = (Reach::Online, vec!["8".to_owned()], true);
    assert_eq!(listed(&mut paired), [back, none]);
    // Another pairing of the same computer starts from nothing.
    paired.replace_hosts(vec![host("one", "replacement")]);
    assert_eq!(listed(&mut paired).len(), 1);
    assert!(listed(&mut paired)[0].1.is_empty());
}

#[test]
fn a_session_of_a_computer_that_is_away_opens_as_soon_as_it_is_back() {
    let mut paired = PairedSessions::default();
    paired.replace_hosts(vec![host("one", "first"), host("two", "second")]);
    let now = Instant::now();
    let one = paired.catalog.entries.get_mut("one").unwrap();
    report(one, now - EXPIRY, vec![row("7")]);
    paired.wait_for("one", "gone");
    assert!(!paired.in_use(), "nobody listed this session");
    paired.wait_for("one", "7");
    let front = Some(("one".to_owned(), "7".to_owned()));
    assert_eq!(paired.front(), front);
    assert!(paired.selected.is_none() && paired.in_use());
    // Its computer answers without it.
    let one = paired.catalog.entries.get_mut("one").unwrap();
    report(one, now, vec![row("8")]);
    assert!(paired.catalog.entries["one"].current(now).is_some());
    // Opening this computer's own sessions ends the wait.
    paired.show_local();
    assert_eq!(paired.front(), None);
}

#[path = "tests/departure.rs"]
mod departure;

#[test]
fn group_edits_drain_an_older_catalog_read_without_dropping_the_active_master() {
    let mut paired = PairedSessions::default();
    paired.replace_hosts(vec![host("one", "scope"), host("two", "other")]);
    let at = Instant::now();
    for item in paired.catalog.entries.values_mut() {
        report(item, at, vec![row("1")]);
    }
    paired.device = Some("one".into());
    paired.selected = Some(("1".into(), "Task".into()));
    paired.sync_selection(at);
    let source = paired.catalog.entries.get_mut("one").unwrap();
    source.requested = Some(at + POLL);
    source.ticket = Some((5, at + POLL));
    paired.refresh_groups("one");
    let source = paired.catalog.entries.get_mut("one").unwrap();
    source.receive(Some(Reply::DeviceSessions(vec![])), at + POLL * 2);
    assert!(source.ticket.is_none() && source.requested.is_none());
    assert_eq!(source.current(at + POLL * 2).unwrap().rows[0].key, "1");
    assert_eq!(paired.catalog.entries["two"].requested, Some(at));
    paired.sync_selection(at + POLL * 2);
    assert_eq!(paired.selected.unwrap().0, "1");
}

/// Paired computers for the tests of the list of sessions.
impl PairedSessions {
    pub(crate) fn pair(&mut self, hosts: Vec<PairedHost>) {
        self.replace_hosts(hosts);
    }

    /// The computer answers with these sessions now.
    pub(crate) fn say(&mut self, device: &str, rows: Vec<SharedSession>) {
        let entry = self.catalog.entries.get_mut(device);
        report(entry.expect("it is paired"), Instant::now(), rows);
    }

    /// The computer does not answer any more.
    pub(crate) fn lose(&mut self, device: &str) {
        let entry = self.catalog.entries.get_mut(device);
        let entry = entry.expect("it is paired");
        entry.drop_report();
        entry.failed = true;
    }
}
