use super::*;

fn sessions(title: &str, read: bool) -> DeviceTasks {
    serde_json::from_value(serde_json::json!({
        "tasks":[{"key":"7","title":title,"folder":"Shared folder","state":"idle",
            "canRead":read,"remoteTerminal":true,"agent":"codex","updatedAt":9000}]
    }))
    .unwrap()
}

fn hosts() -> Agents {
    let mut agents = Agents::default();
    let computers = vec![("pc".into(), "Desktop".into())];
    let mut devices = computers.clone();
    devices.push(("server".into(), "VPS".into()));
    agents.configure(&devices, &computers);
    agents
}

#[test]
fn geni_links_match_the_device_and_current_master_permissions() {
    let mut agents = hosts();
    let mut report = sessions("Shared label", true);
    report.tasks[0].mine = true;
    agents.receive("pc", &report);
    agents.receive("server", &report);
    agents.hosts.get_mut("server").unwrap().checked = Instant::now().checked_sub(EXPIRE);
    assert_eq!(
        agents.open_master("server".into(), 7, true).as_deref(),
        Some("server")
    );
    agents.receive("pc", &report);
    assert!(agents.resolve(Instant::now(), false).is_none());
    agents.receive("server", &report);
    assert!(
        matches!(agents.resolve(Instant::now(), false), Some((device, _, Open::Master { key, terminal: true })) if device == "server" && key == "7")
    );
    agents.open_master("pc".into(), 7, true).unwrap();
    report.tasks[0].remote_terminal = false;
    report.tasks[0].mine = false;
    agents.receive("pc", &report);
    assert!(agents.resolve(Instant::now(), false).is_none());
    agents.open_master("pc".into(), 7, false).unwrap();
    agents.receive("pc", &report);
    assert!(
        matches!(agents.resolve(Instant::now(), false), Some((device, _, Open::Master { key, terminal: false })) if device == "pc" && key == "7")
    );
    agents.open_master("pc".into(), 7, false).unwrap();
    report.tasks[0].can_read = false;
    agents.receive("pc", &report);
    assert!(agents.resolve(Instant::now(), false).is_none());
    agents.open_master("server".into(), 8, true).unwrap();
    report.tasks[0].can_read = true;
    report.tasks[0].remote_terminal = true;
    report.tasks[0].mine = true;
    agents.receive("server", &report);
    assert!(agents.resolve(Instant::now(), false).is_none());
    agents.open_master("server".into(), 7, true).unwrap();
    agents.leave();
    agents.receive("server", &report);
    assert!(agents.resolve(Instant::now(), false).is_none());
    agents.open_master("server".into(), 7, true).unwrap();
    assert_eq!(agents.fail_read().as_deref(), Some("server"));
    assert!(agents.resolve(Instant::now(), false).is_none());
}

#[test]
fn new_session_opens_only_the_terminal_on_the_launching_device() {
    let mut agents = hosts();
    agents.receive("pc", &sessions("Desktop", true));
    agents.started("server", "7".into());
    agents.receive("server", &sessions("VPS", true));
    let (host, _, open) = agents.resolve(Instant::now(), false).unwrap();
    assert_eq!(host, "server");
    assert!(matches!(open, Open::Terminal(key) if key == "7"));

    agents.started("server", "7".into());
    let mut denied = sessions("Disconnected", true);
    denied.tasks[0].remote_terminal = false;
    agents.receive("server", &denied);
    assert!(agents.resolve(Instant::now(), false).is_none());
    assert!(agents.error.is_some());
}

#[test]
fn queued_taps_follow_the_selected_host_and_current_permissions() {
    let mut agents = hosts();
    assert_eq!(
        agents.next(Some("server"), Instant::now()).as_deref(),
        Some("server")
    );
    agents.receive("server", &sessions("VPS session", true));
    assert!(agents.hosts["server"].server);
    assert!(!agents.hosts["pc"].server);
    agents.queued = Some(Selection {
        device: "server".into(),
        open: Open::Chat("7".into()),
    });
    agents.receive("pc", &sessions("Desktop session", true));
    let (device, report, _) = agents.resolve(Instant::now(), false).unwrap();
    assert_eq!(device, "server");
    assert_eq!(report.tasks[0].title, "VPS session");
    agents.queued = Some(Selection {
        device: "server".into(),
        open: Open::Chat("7".into()),
    });
    agents.receive("server", &sessions("VPS session", false));
    assert!(agents.resolve(Instant::now(), false).is_none());
    agents.queued = Some(Selection {
        device: "pc".into(),
        open: Open::Terminal("7".into()),
    });
    assert!(agents.resolve(Instant::now() + EXPIRE, false).is_none());
    agents.queued = Some(Selection {
        device: "server".into(),
        open: Open::Terminal("7".into()),
    });
    agents.clear_reports();
    assert!(agents.queued.is_none());
    assert!(agents.hosts.values().all(|host| host.report.is_none()));
}

#[test]
fn a_conversation_opens_while_another_request_runs() {
    let mut agents = hosts();
    agents.receive("pc", &sessions("Desktop session", true));
    let queue = |agents: &mut Agents, device: &str, open| {
        agents.queued = Some(Selection {
            device: device.into(),
            open,
        });
    };
    queue(&mut agents, "pc", Open::Chat("7".into()));
    let opened = agents.resolve(Instant::now(), true);
    assert!(opened.is_some_and(|(device, ..)| device == "pc"));
    // A terminal needs the connection, and a computer without a report may
    // send one with the request that runs.
    queue(&mut agents, "pc", Open::Terminal("7".into()));
    assert!(agents.resolve(Instant::now(), true).is_none());
    assert!(agents.resolve(Instant::now(), false).is_some());
    queue(&mut agents, "server", Open::Chat("7".into()));
    assert!(agents.resolve(Instant::now(), true).is_none());
    agents.receive("server", &sessions("VPS session", true));
    assert!(agents.resolve(Instant::now(), true).is_some());
}

#[test]
fn a_failed_device_never_clears_a_different_hosts_sessions() {
    let mut agents = hosts();
    agents.receive("pc", &sessions("Desktop session", true));
    assert_eq!(
        agents.next(Some("pc"), Instant::now() + BETWEEN).as_deref(),
        Some("server")
    );
    assert_eq!(agents.fail_read().as_deref(), Some("server"));
    assert!(agents.hosts["server"].failed);
    assert!(agents.hosts["pc"].fresh(Instant::now()).is_some());
}

#[test]
fn only_the_same_host_and_agent_can_reopen_a_live_tab() {
    let mut agents = hosts();
    let mut report = sessions("Work", true);
    let mut second = report.tasks[0].clone();
    second.key = "8".into();
    report.tasks.push(second);
    agents.receive("pc", &report);
    agents.receive("server", &report);
    let chosen = "pane/saved".to_owned();
    let tasks = &mut report.tasks;
    for row in tasks.iter_mut() {
        row.native_panes =
            Some(serde_json::from_value(serde_json::json!([{"id":chosen}])).unwrap());
    }
    agents.remember_pane("pc", &tasks[0], Some(chosen.clone()));
    assert_eq!(agents.selected_pane("pc", &tasks[0]), Some(chosen.clone()));
    assert_eq!(agents.selected_pane("server", &tasks[0]), None);
    assert_eq!(agents.selected_pane("pc", &tasks[1]), None);
    agents.receive("pc", &report);
    agents.clear_reports();
    agents.receive("pc", &report);
    assert_eq!(
        agents.selected_pane("pc", &report.tasks[0]),
        Some(chosen.clone())
    );
    report.tasks[0].remote_terminal = false;
    agents.receive("pc", &report);
    report.tasks[0].remote_terminal = true;
    agents.receive("pc", &report);
    assert_eq!(agents.selected_pane("pc", &report.tasks[0]), None);
    agents.remember_pane("pc", &report.tasks[0], Some(chosen));
    report.tasks[0].native_panes = Some(vec![]);
    agents.receive("pc", &report);
    assert_eq!(agents.selected_pane("pc", &report.tasks[0]), None);
}

#[test]
fn a_notice_rechecks_the_host_request_and_master_even_with_a_remembered_shell() {
    let mut agents = hosts();
    let mut report = sessions("Same title", true);
    let id = togle_session::AttentionId {
        session: 7,
        request: 1,
    };
    let notice = togle_session::DeviceNotice {
        id,
        question: false,
        unread: true,
    };
    report.tasks[0].state = "waiting".into();
    report.tasks[0].mine = true;
    report.tasks[0].notice = Some(notice);
    report.tasks[0].native_panes = Some(vec![togle_native_reach::DevicePane {
        id: "shell-a".into(),
        label: None,
    }]);
    for host in ["pc", "server"] {
        agents.receive(host, &report);
        agents.remember_pane(host, &report.tasks[0], Some("shell-a".into()));
    }
    agents.acknowledge("pc", &[id], &[id]);
    let unread = |host| agents.task_agent(host, "7").unwrap().notice.unwrap().unread;
    assert!(!unread("pc"));
    assert!(unread("server"));
    agents.review("pc".into(), id);
    assert!(
        matches!(agents.resolve(Instant::now(), false), Some((host, _, Open::Review(target))) if host == "pc" && target == id)
    );
    agents.review("pc".into(), id);
    report.tasks[0].notice.as_mut().unwrap().id.request = 2;
    agents.receive("pc", &report);
    agents.acknowledge("pc", &[id], &[id]);
    assert!(agents.task_agent("pc", "7").unwrap().notice.unwrap().unread);
    assert!(agents.resolve(Instant::now(), false).is_none());
    agents.review("server".into(), id);
    agents.unavailable("server");
    assert!(agents.resolve(Instant::now(), false).is_none());
    assert!(agents.poll_host("pc", Instant::now()).is_none());
    assert_eq!(
        agents.poll_host("pc", Instant::now() + POLL).as_deref(),
        Some("pc")
    );
}

#[test]
fn task_navigation_checks_the_same_host_and_rechecks_terminal_access() {
    let mut agents = hosts();
    let mut report = sessions("Same agent", true);
    agents.receive("pc", &report);
    agents.receive("server", &report);
    assert!(agents.open_task_agent("server".into(), "7".into()));
    let (host, _, open) = agents.resolve(Instant::now(), false).unwrap();
    assert_eq!(host, "server");
    assert!(matches!(open, Open::Terminal(id) if id=="7"));
    assert!(agents.open_task_agent("server".into(), "7".into()));
    report.tasks[0].remote_terminal = false;
    agents.receive("server", &report);
    assert!(agents.resolve(Instant::now(), false).is_none());
    assert!(agents.open_task_agent("server".into(), "7".into()));
    assert!(matches!(
        agents.resolve(Instant::now(), false),
        Some((_, _, Open::Chat(_)))
    ));
    agents.unavailable("server");
    assert!(!agents.open_task_agent("server".into(), "7".into()));
    assert!(agents.open_task_agent("pc".into(), "7".into()));
}

#[test]
fn duplicate_titles_share_one_display_label_per_host_without_renaming_the_task() {
    let mut agents = hosts();
    let mut report = sessions("Build", true);
    agents.receive("server", &report);
    let mut second = report.tasks[0].clone();
    second.key = "8".into();
    report.tasks.push(second);
    agents.receive("pc", &report);
    assert_eq!(agents.host("pc").title(&report.tasks[0]), "#7 · Build");
    assert_eq!(agents.host("pc").title(&report.tasks[1]), "#8 · Build");
    assert_eq!(agents.host("server").title(&report.tasks[0]), "Build");
    assert_eq!(agents.task_agent("pc", "7").unwrap().title, "Build");
    agents.clear_reports();
    assert_eq!(agents.host("pc").title(&report.tasks[0]), "Build");
}
