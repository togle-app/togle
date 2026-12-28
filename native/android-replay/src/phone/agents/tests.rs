use super::{
    super::device_channel,
    device::EXPIRE,
    list::{Look, tree},
    *,
};
use togle_native_reach::DeviceChat;
use togle_native_terminal::{
    Cell, Frame, Rgb,
    canvas::TerminalKey,
    pages::tree::{Branch, Filter, Tree},
    ui::{AgentMark, Symbol, roster::UpdateHelp},
    view::State,
};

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
    agents.configure(&devices, &computers, true);
    agents
}

fn choose(agents: &mut Agents, device: &str, open: Open) {
    agents.queued = Some(Selection {
        device: device.into(),
        open,
    });
}

#[test]
fn an_older_list_cannot_undo_a_newer_terminal_status_or_extend_old_grants() {
    use togle_session::AgentStatus;
    let mut agents = hosts();
    agents.receive("pc", &sessions("Build", true));
    assert!(agents.ask("pc", Duration::ZERO, Instant::now()).is_some());
    agents.terminal_status("pc", "7", AgentStatus::Working);
    agents.terminal_status("pc", "7", AgentStatus::Ready);
    agents.receive("server", &sessions("Other", true));
    agents.receive("pc", &sessions("Renamed", false));
    let task = agents.session("pc", "7").unwrap();
    assert_eq!(
        (&task.title[..], task.standing().state, task.can_read),
        ("Renamed", "ready", false)
    );
    assert_eq!(
        agents.session("server", "7").unwrap().standing().state,
        "idle"
    );
    agents.receive("pc", &sessions("Build", true));
    assert_eq!(agents.session("pc", "7").unwrap().standing().state, "idle");
    assert!(agents.ask("pc", Duration::ZERO, Instant::now()).is_some());
    agents.terminal_status("pc", "7", AgentStatus::Waiting);
    agents.gave_way();
    assert!(
        agents
            .ask("server", Duration::ZERO, Instant::now())
            .is_some()
    );
    agents.receive("server", &sessions("Other", true));
    assert_eq!(
        agents.session("server", "7").unwrap().standing().state,
        "idle"
    );
}

#[test]
fn a_terminal_only_updates_its_own_group_and_does_not_renew_access() {
    use togle_session::AgentStatus;
    let mut agents = hosts();
    for host in ["pc", "server"] {
        agents.receive(host, &sessions("Build", true));
    }
    let checked = agents.hosts["pc"].checked;
    agents.terminal_status("pc", "7", AgentStatus::Waiting);
    assert_eq!(
        agents.session("pc", "7").unwrap().standing().state,
        "waiting"
    );
    assert_eq!(
        agents.session("server", "7").unwrap().standing().state,
        "idle"
    );
    agents.terminal_status("pc", "7", AgentStatus::Ready);
    assert_eq!(agents.session("pc", "7").unwrap().standing().state, "ready");
    assert_eq!(agents.hosts["pc"].checked, checked);
    let mut withdrawn = sessions("Build", true);
    withdrawn.tasks[0].remote_terminal = false;
    agents.receive("pc", &withdrawn);
    agents.terminal_status("pc", "7", AgentStatus::Working);
    assert_eq!(agents.session("pc", "7").unwrap().standing().state, "idle");
}

#[test]
fn earlier_sessions_are_specific_to_the_host_and_rechecked_before_opening() {
    let mut agents = hosts();
    let mut report = sessions("Saved work", true);
    report.history = Some(togle_session::SessionPage {
        page: 0,
        more: true,
    });
    agents.receive("pc", &report);
    agents.receive("server", &report);
    let now = Instant::now();
    let host = agents.hosts.get_mut("pc").unwrap();
    assert!(!host.show_page(now, 2));
    assert!(!host.show_page(now + EXPIRE, 1));
    assert!(host.show_page(now, 1));
    assert!(host.fresh(now).is_none());
    choose(&mut agents, "pc", Open::Chat("7".into()));
    assert_eq!(
        agents.window("pc", None),
        togle_session::SessionWindow {
            page: 1,
            focus: Some(7)
        }
    );
    assert_eq!(agents.window("server", None), Default::default());
    agents.receive("pc", &report);
    assert!(agents.resolve(Instant::now(), false).is_none());
    report.history = Some(togle_session::SessionPage {
        page: 1,
        more: false,
    });
    agents.receive("pc", &report);
    assert!(
        matches!(agents.resolve(Instant::now(), false), Some((id, _, Open::Chat(key))) if id == "pc" && key == "7")
    );
    agents.unavailable("pc");
    assert!(agents.hosts["pc"].history(Instant::now()).is_none());
    agents.configure(&[("pc".into(), "Replacement".into())], &[], false);
    assert_eq!(agents.window("pc", None), Default::default());
    assert!(agents.last_report("pc").is_none());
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
    // Its device went away. What this phone kept of the session still opens.
    agents.open_master("server".into(), 7, true).unwrap();
    assert_eq!(agents.fail_read().as_deref(), Some("server"));
    assert!(matches!(
        agents.resolve(Instant::now(), false),
        Some((device, _, Open::Chat(key))) if device == "server" && key == "7"
    ));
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
    choose(&mut agents, "server", Open::Chat("7".into()));
    agents.receive("pc", &sessions("Desktop session", true));
    let (device, report, _) = agents.resolve(Instant::now(), false).unwrap();
    assert_eq!(device, "server");
    assert_eq!(report.tasks[0].title, "VPS session");
    choose(&mut agents, "server", Open::Chat("7".into()));
    agents.receive("server", &sessions("VPS session", false));
    assert!(agents.resolve(Instant::now(), false).is_none());
    assert_eq!(agents.error.as_deref(), Some(CHANGED));

    // An old list opens nothing, but the choice waits for the next one.
    let later = Instant::now() + EXPIRE;
    choose(&mut agents, "pc", Open::Terminal("7".into()));
    assert!(agents.resolve(later, false).is_none());
    assert_eq!(agents.next(Some("server"), later).as_deref(), Some("pc"));
    agents.receive("pc", &sessions("Desktop session", true));
    assert!(agents.resolve(Instant::now(), false).is_some());

    choose(&mut agents, "server", Open::Terminal("7".into()));
    agents.ask_again();
    assert!(agents.queued.is_none());
    let now = Instant::now();
    assert!(agents.hosts.values().all(|host| host.fresh(now).is_none()));
}

#[test]
fn a_missing_list_after_connecting_keeps_actions_disabled_and_retries_only_that_computer() {
    let mut agents = hosts();
    agents.receive("server", &sessions("Other work", true));
    let mut desktop = sessions("Desktop work", true);
    desktop.agent_setup = true;
    desktop.tasks[0].can_stop = true;
    agents.receive("pc", &desktop);
    agents.unavailable("pc");
    agents.mark_list_timeout("pc");
    let now = Instant::now();
    assert!(agents.list_timed_out("pc"));
    assert!(agents.report("pc", now).is_none());
    let cached = agents.last_report("pc").unwrap();
    assert!(!cached.agent_setup && !cached.tasks[0].can_stop);
    assert!(matches!(agents.way_into("pc", "7"), Some(Open::Chat(_))));
    let (list, _) = tree(&agents.hosts, &Look::default(), now, None);
    let pc = list.computers.iter().find(|c| c.key == "pc").unwrap();
    assert!(!pc.live);
    assert_eq!(pc.tip, "No reply");
    assert!(pc.branches.iter().any(|branch| matches!(
        branch, Branch::Line(line) if line.words == "No session list received" && !line.press
    )));
    agents.retry_device("pc");
    assert!(!agents.list_timed_out("pc"));
    assert!(agents.report("pc", now).is_none());
    assert!(agents.report("server", now).is_some());
    assert_eq!(agents.next(Some("server"), now).as_deref(), Some("pc"));
    agents.receive("pc", &sessions("Back", true));
    assert!(agents.report("pc", Instant::now()).is_some());
    agents.unavailable("pc");
    assert!(!agents.list_timed_out("pc"));
}

#[test]
fn retrying_one_device_keeps_another_read_in_flight() {
    let mut agents = hosts();
    agents.unavailable("pc");
    let now = Instant::now();
    assert_eq!(agents.poll_host("server", now).as_deref(), Some("server"));
    agents.retry_device("pc");
    assert!(agents.next(None, now).is_none());
    agents.receive("server", &sessions("Still here", true));
    assert_eq!(agents.next(None, now + BETWEEN * 2).as_deref(), Some("pc"));
}

#[test]
fn a_computer_with_no_shared_projects_is_online_after_an_empty_reply() {
    let mut agents = hosts();
    agents.receive("pc", &sessions("Old project", true));
    agents.unavailable("pc");
    assert_eq!(agents.link("pc", Instant::now()), DeviceLink::Offline);
    let empty: DeviceTasks = serde_json::from_value(serde_json::json!({
        "kind": "tasks", "at": 1000, "canAct": false,
        "phoneReports": true, "desktopReports": true, "tasks": [],
        "agentUsage": false, "nativeUsageShared": false
    }))
    .unwrap();
    agents.receive("pc", &empty);
    let now = Instant::now();
    assert_eq!(agents.link("pc", now), DeviceLink::Online);
    assert!(agents.report("pc", now).unwrap().tasks.is_empty());
    assert!(agents.session("pc", "7").is_none());
    assert!(!agents.takes_replies("pc", "7"));
    agents.unavailable("pc");
    assert_eq!(agents.link("pc", Instant::now()), DeviceLink::Offline);
}

#[test]
fn a_silent_device_keeps_its_last_sessions_without_their_rights() {
    let mut agents = hosts();
    let now = Instant::now();
    assert_eq!(agents.link("server", now), DeviceLink::Connecting);
    let mut report = sessions("Nightly build", true);
    report.agent_setup = true;
    report.tasks[0].state = "waiting".into();
    report.tasks[0].mine = true;
    report.tasks[0].can_send = true;
    agents.receive("server", &report);
    assert_eq!(agents.link("server", now), DeviceLink::Online);
    assert!(agents.takes_replies("server", "7"));

    agents.unavailable("server");
    assert_eq!(agents.link("server", now), DeviceLink::Offline);
    assert!(agents.report("server", now).is_none());
    let kept = agents.last_report("server").unwrap();
    assert!(!kept.agent_setup);
    let row = &kept.tasks[0];
    assert_eq!(
        (row.title.as_str(), row.updated_at),
        ("Nightly build", 9000)
    );
    assert_eq!(row.standing().state, "offline");
    // A reply can wait here until it is back.
    assert!(agents.takes_replies("server", "7"));
    agents.needs_update("server");
    assert_eq!(agents.link("server", now), DeviceLink::Update);
    assert!(!agents.takes_replies("server", "7"));

    agents.answered("server");
    assert_eq!(agents.link("server", now), DeviceLink::Online);
    assert!(
        agents.report("server", now).is_none(),
        "the list comes next"
    );
    agents.receive("server", &sessions("Nightly build", true));
    assert!(agents.report("server", Instant::now()).is_some());
}

#[test]
fn a_tap_on_a_silent_device_opens_what_this_phone_kept() {
    let mut agents = hosts();
    agents.receive("server", &sessions("Nightly build", true));
    agents.unavailable("server");
    let now = Instant::now();
    for open in [Open::Chat("7".into()), Open::Terminal("7".into())] {
        choose(&mut agents, "server", open);
        let opened = agents.resolve(now, true);
        assert!(matches!(opened, Some((_, _, Open::Chat(key))) if key == "7"));
        assert!(agents.error.is_none());
    }
    agents.receive("server", &sessions("Nightly build", false));
    agents.unavailable("server");
    choose(&mut agents, "server", Open::Terminal("7".into()));
    assert!(agents.resolve(now, false).is_none() && agents.queued.is_none());
    let text = "Reconnect to VPS to see this terminal.";
    assert_eq!(agents.error.as_deref(), Some(text));
    assert_eq!(agents.closed("server", now).unwrap(), "VPS is offline.");
    agents.needs_update("server");
    let help = UpdateHelp::of(device_channel()).server;
    assert_eq!(agents.closed("server", now).unwrap(), help);
}

#[test]
fn another_account_or_group_starts_with_nothing() {
    let mut agents = hosts();
    let computers = vec![("pc".into(), "Desktop".into())];
    agents.receive("pc", &sessions("Desktop session", true));
    agents.receive("server", &sessions("VPS session", true));
    let read = |task: &str| DeviceChat::unread(task);
    for host in ["pc", "server"] {
        agents.kept.keep(host.into(), read("7"), Default::default());
    }
    // The server left the group.
    agents.configure(&computers, &computers, true);
    assert!(agents.last_report("pc").is_some() && agents.last_report("server").is_none());
    assert!(agents.report("pc", Instant::now()).is_none());
    assert!(agents.kept.take("server", "7").is_none());
    let kept = agents.kept.take("pc", "7").unwrap();
    agents.kept.keep("pc".into(), kept.0, kept.1);
    agents.configure(&computers, &computers, false);
    assert!(agents.last_report("pc").is_none());
    assert!(agents.kept.take("pc", "7").is_none());
}

#[test]
fn a_session_that_a_device_stops_sharing_leaves_no_copy() {
    let mut agents = hosts();
    let read = |task: &str| DeviceChat::unread(task);
    agents.receive("pc", &sessions("Desktop session", true));
    agents.kept.keep("pc".into(), read("7"), Default::default());
    agents.unavailable("pc");
    agents.receive("pc", &sessions("Desktop session", true));
    let kept = agents
        .kept
        .take("pc", "7")
        .expect("it still shares this one");
    agents.kept.keep("pc".into(), kept.0, kept.1);
    agents.receive("pc", &sessions("Desktop session", false));
    assert!(agents.kept.take("pc", "7").is_none());
}

fn terminal(host: &str, pane: Option<&str>) -> TerminalKey {
    TerminalKey {
        host: host.into(),
        task: "7".into(),
        pane: pane.map(str::to_owned),
    }
}

fn shown(agents: &Agents, host: &str, pane: Option<&str>) {
    let color = Rgb(0, 0, 0);
    let cell = Cell {
        style: Default::default(),
        text: "$".into(),
        foreground: Rgb(255, 255, 255),
        background: color,
        selected: false,
    };
    let frame = Frame {
        cursor: None,
        background: color,
        rows: vec![vec![cell]],
    };
    let mut screen = agents.screens.open(terminal(host, pane));
    screen.receive_marked(frame, None, Default::default(), None);
}

fn keeps(agents: &Agents, host: &str, pane: Option<&str>) -> bool {
    !agents.screens.open(terminal(host, pane)).is_empty()
}

fn panes(ids: &[&str]) -> Option<Vec<togle_native_reach::DevicePane>> {
    let pane = |id: &&str| togle_native_reach::DevicePane {
        id: (*id).into(),
        label: None,
    };
    Some(ids.iter().map(pane).collect())
}

#[test]
fn a_terminal_that_a_device_takes_back_leaves_no_screen() {
    let mut agents = hosts();
    let mut report = sessions("Build", true);
    report.tasks[0].native_panes = panes(&["pane/a", "pane/b"]);
    agents.receive("pc", &report);
    agents.receive("server", &report);
    for host in ["pc", "server"] {
        for pane in [None, Some("pane/a"), Some("pane/b")] {
            shown(&agents, host, pane);
        }
    }
    // One shell closed. The other terminals can still be shown.
    report.tasks[0].native_panes = panes(&["pane/b"]);
    agents.receive("pc", &report);
    assert!(!keeps(&agents, "pc", Some("pane/a")));
    assert!(keeps(&agents, "pc", Some("pane/b")) && keeps(&agents, "pc", None));
    // A device that is away takes nothing back.
    agents.unavailable("pc");
    assert!(keeps(&agents, "pc", Some("pane/b")) && keeps(&agents, "pc", None));
    // Its conversation is still shared, and its terminals are not.
    report.tasks[0].remote_terminal = false;
    agents.receive("pc", &report);
    assert!(!keeps(&agents, "pc", Some("pane/b")) && !keeps(&agents, "pc", None));
    assert!(keeps(&agents, "server", Some("pane/a")));
    report.tasks.clear();
    agents.receive("server", &report);
    assert!(!keeps(&agents, "server", None));

    let computers = vec![("pc".into(), "Desktop".into())];
    let mut devices = computers.clone();
    devices.push(("server".into(), "VPS".into()));
    shown(&agents, "pc", None);
    shown(&agents, "server", None);
    agents.configure(&computers, &computers, true);
    assert!(keeps(&agents, "pc", None) && !keeps(&agents, "server", None));
    // Another account. An open terminal does not bring its screen along.
    let open = agents.screens.clone();
    let open = open.open(terminal("pc", None));
    agents.configure(&devices, &computers, false);
    drop(open);
    assert!(!keeps(&agents, "pc", None));
}

#[test]
fn a_tap_shows_the_terminal_before_its_device_answers() {
    let mut agents = hosts();
    let mut report = sessions("Build", true);
    report.tasks[0].native_panes = panes(&["pane/a"]);
    agents.receive("pc", &report);
    agents.remember_pane("pc", &report.tasks[0], Some("pane/a".into()));
    let page = |agents: &Agents| {
        let (device, task, pane) = agents.chosen_terminal()?;
        Some((device, task.key, pane))
    };
    assert!(page(&agents).is_none() && !agents.chose());
    choose(&mut agents, "pc", Open::Terminal("7".into()));
    let expected = ("pc".into(), "7".into(), Some("pane/a".into()));
    assert_eq!(page(&agents), Some(expected));
    let later = Instant::now() + EXPIRE;
    assert!(agents.resolve(later, false).is_none() && agents.chose());
    // A question of the agent is on its own screen.
    let id = togle_session::AttentionId {
        session: 7,
        request: 1,
    };
    agents.review("pc".into(), id);
    assert_eq!(page(&agents), Some(("pc".into(), "7".into(), None)));
    // A conversation has a page of its own, and so has a new session.
    choose(&mut agents, "pc", Open::Chat("7".into()));
    assert!(page(&agents).is_none());
    choose(&mut agents, "server", Open::Terminal("7".into()));
    assert!(page(&agents).is_none(), "nobody knows this session yet");
    // The device takes it back, and says so.
    choose(&mut agents, "pc", Open::Terminal("7".into()));
    report.tasks[0].remote_terminal = false;
    agents.receive("pc", &report);
    assert!(page(&agents).is_none() && agents.chose());
    assert!(agents.resolve(Instant::now(), false).is_none());
    assert!(!agents.chose());
    assert_eq!(agents.take_problem().as_deref(), Some(CHANGED));
    assert!(agents.take_problem().is_none());
    report.tasks[0].remote_terminal = true;
    agents.receive("pc", &report);
    agents.unavailable("pc");
    choose(&mut agents, "pc", Open::Terminal("7".into()));
    assert!(page(&agents).is_none(), "its conversation opens instead");
}

#[test]
fn the_first_missed_list_spends_more_time_reconnecting_without_restoring_grants() {
    let mut agents = hosts();
    agents.receive("pc", &sessions("On this PC", true));
    agents.receive("server", &sessions("On the server", true));
    assert_eq!(agents.list_retry_seconds("server"), None);
    agents.unavailable("server");
    // Several views can observe the same failure.
    agents.unavailable("server");
    let missed = agents.hosts["server"].checked.unwrap();
    assert!(
        agents
            .next(None, missed + RETRY - Duration::from_millis(1))
            .is_none()
    );
    assert_eq!(agents.next(None, missed + RETRY).as_deref(), Some("server"));
    let seconds = agents.list_retry_seconds("server").unwrap();
    assert_eq!(RETRY + Duration::from_secs(seconds), POLL + RECONNECT);
    assert!(agents.report("server", missed + RETRY).is_none());
    let retained = &agents.last_report("server").unwrap().tasks[0];
    assert_eq!(retained.standing().state, "offline");
    assert!(!retained.can_stop);
    assert!(agents.report("pc", missed + RETRY).is_some());

    agents.fail_read();
    let second = agents.hosts["server"].checked.unwrap();
    assert!(agents.next(None, second + RETRY).is_none());
    assert_eq!(
        agents.list_retry_seconds("server"),
        Some(RECONNECT.as_secs())
    );
    agents.receive("server", &sessions("On the server", true));
    assert_eq!(agents.list_retry_seconds("server"), None);
    agents.unavailable("server");
    assert!(agents.hosts["server"].retry_early);
    agents.needs_update("server");
    assert!(!agents.hosts["server"].retry_early);
    assert_eq!(agents.link("server", Instant::now()), DeviceLink::Update);
}

#[test]
fn a_slow_device_gives_way_to_what_someone_chose() {
    let mut agents = hosts();
    let later = Instant::now() + EXPIRE * 2;
    let read = |agents: &mut Agents| agents.next(None, later).unwrap();
    agents.receive("pc", &sessions("Shared work", true));
    agents.receive("server", &sessions("Other work", true));
    assert_eq!(read(&mut agents), "pc");
    choose(&mut agents, "server", Open::Terminal("7".into()));
    assert_eq!(agents.chosen_device(), Some("server"));
    // One device is asked at a time.
    assert!(agents.next(None, later).is_none());
    agents.gave_way();
    assert!(!agents.is_silent("pc"), "it only was slow");
    assert!(agents.last_report("pc").unwrap().tasks[0].remote_terminal);
    assert_eq!(read(&mut agents), "server");
    agents.receive("server", &sessions("Other work", true));
    assert!(agents.resolve(Instant::now(), false).is_some());
    assert!(agents.chosen_device().is_none());
    assert_eq!(read(&mut agents), "pc", "it has its turn again");
    agents.fail_read();
    assert!(agents.is_silent("pc") && !agents.is_silent("server"));
}

#[test]
fn a_conversation_opens_while_another_request_runs() {
    let mut agents = hosts();
    agents.receive("pc", &sessions("Desktop session", true));
    choose(&mut agents, "pc", Open::Chat("7".into()));
    let opened = agents.resolve(Instant::now(), true);
    assert!(opened.is_some_and(|(device, ..)| device == "pc"));
    // A terminal needs the connection, and a computer without a report may
    // send one with the request that runs.
    choose(&mut agents, "pc", Open::Terminal("7".into()));
    assert!(agents.resolve(Instant::now(), true).is_none());
    assert!(agents.resolve(Instant::now(), false).is_some());
    choose(&mut agents, "server", Open::Chat("7".into()));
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
    agents.ask_again();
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
    assert!(agents.task_agent("server", "7").unwrap().notice.is_none());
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
    // Without its terminal there is still what it said last.
    report.tasks[0].remote_terminal = true;
    agents.receive("server", &report);
    agents.unavailable("server");
    assert!(agents.open_task_agent("server".into(), "7".into()));
    assert!(matches!(
        agents.resolve(Instant::now(), false),
        Some((_, _, Open::Chat(_)))
    ));
    report.tasks[0].can_read = false;
    agents.receive("server", &report);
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
    agents.unavailable("pc");
    assert_eq!(agents.host("pc").title(&report.tasks[0]), "#7 · Build");
    report.tasks[0].title = " ".into();
    assert_eq!(agents.host("gone").title(&report.tasks[0]), "Codex");
}

#[test]
fn an_answer_lists_what_fits_and_opens_it() {
    let mut agents = hosts();
    agents.receive("pc", &sessions("Build", true));
    agents.receive("server", &sessions("Release notes", true));
    let keys = |agents: &Agents, asked: &str| {
        let found = agents.matching(asked).into_iter();
        found.map(|one| one.device).collect::<Vec<_>>()
    };
    assert_eq!(keys(&agents, "codex"), ["pc", "server"]);
    assert_eq!(keys(&agents, "Get updates from Codex on VPS"), ["server"]);
    assert_eq!(keys(&agents, "shared build"), ["pc"]);
    assert!(keys(&agents, "claude").is_empty());
    // What works stands above the others.
    agents.terminal_status("server", "7", togle_session::AgentStatus::Working);
    let found = agents.matching("");
    assert_eq!(found[0].device, "server");
    assert_eq!(found[0].detail, "VPS · Codex");

    assert!(agents.open_session("pc".into(), "7"));
    let open = &agents.queued.as_ref().unwrap().open;
    assert!(matches!(open, Open::Terminal(key) if key == "7"));
    // An agent opens in its own tab, also when a shell was open last.
    let mut own = sessions("Build", true);
    own.tasks[0].mine = true;
    agents.receive("pc", &own);
    assert!(agents.open_session("pc".into(), "7"));
    let open = &agents.queued.as_ref().unwrap().open;
    assert!(matches!(open, Open::Master { key, terminal: true } if key == "7"));
    // Its conversation stays there while the computer is away.
    agents.unavailable("pc");
    assert_eq!(agents.matching("offline")[0].device, "pc");
    assert!(agents.open_session("pc".into(), "7"));
    let open = &agents.queued.as_ref().unwrap().open;
    assert!(matches!(open, Open::Chat(key) if key == "7"));
    assert!(!agents.open_session("pc".into(), "8"));
}

fn board(state: &str) -> DeviceTasks {
    serde_json::from_value(serde_json::json!({
        "tasks":[{"key":"7","title":"Release checks","folder":"/home/alex/api-server",
            "state":state,"canRead":true,"remoteTerminal":true,"agent":"codex","updatedAt":9000}]
    }))
    .unwrap()
}

fn rows(tree: &Tree) -> Vec<(&str, &str, Option<State>)> {
    let mut rows = Vec::new();
    for computer in &tree.computers {
        for branch in &computer.branches {
            let Branch::Folder(folder) = branch else {
                continue;
            };
            for branch in &folder.branches {
                if let Branch::Session(session) = branch {
                    rows.push((computer.name.as_str(), folder.name.as_str(), session.state));
                }
            }
        }
    }
    rows
}

#[test]
fn a_session_shows_the_mark_of_its_agent() {
    let kinds = [
        ("claude", Some("claude"), Symbol::Bot),
        ("codex", Some("codex"), Symbol::Bot),
        ("hermes", Some("hermes"), Symbol::Bot),
        ("Antigravity CLI", Some("antigravity-acp"), Symbol::Bot),
        ("AGY", Some("antigravity-acp"), Symbol::Bot),
        ("Grok", Some("grok-build"), Symbol::Bot),
        ("Gemini CLI", Some("gemini"), Symbol::Bot),
        // It has the first letter of its name.
        ("My helper", Some("M"), Symbol::Bot),
        ("archive", None, Symbol::Bot),
        ("terminal", None, Symbol::Terminal),
    ];
    let tasks = kinds.iter().enumerate().flat_map(|(index, (agent, ..))| {
        [false, true].map(|linked| {
            serde_json::json!({
                "key": format!("{index}-{linked}"), "title": "Work", "folder": "/app",
                "state": "idle", "canRead": *agent != "terminal", "remoteTerminal": true,
                "agent": agent, "nativeLinkedTask": linked,
            })
        })
    });
    let tasks = serde_json::json!({"tasks": tasks.collect::<Vec<_>>()});
    let mut agents = hosts();
    agents.receive("pc", &serde_json::from_value(tasks).unwrap());
    let look = Look::default();
    let (all, _) = tree(&agents.hosts, &look, Instant::now(), None);
    let Branch::Folder(folder) = &all.computers[0].branches[0] else {
        panic!("a folder")
    };
    assert_eq!(folder.branches.len(), 2 * kinds.len());
    for (branch, index) in folder.branches.iter().zip(0..) {
        let Branch::Session(row) = branch else {
            panic!("only sessions")
        };
        let (agent, mark, symbol) = kinds[index / 2];
        let mark = mark.map(|mark| AgentMark::of(mark, mark));
        assert!(row.mark == mark, "the mark of {agent}");
        // A linked task has its symbol beside the mark.
        let symbol = if index % 2 == 0 {
            symbol
        } else {
            Symbol::Tasks
        };
        assert!(row.symbol == symbol, "the symbol of {agent}");
    }
}

#[test]
fn offline_sessions_stay_out_of_the_working_and_waiting_lists() {
    let mut agents = hosts();
    agents.receive("pc", &board("waiting"));
    agents.receive("server", &board("working"));
    agents.hosts.get_mut("server").unwrap().failed = true;
    let now = Instant::now();
    let shown = |show, search: &str| {
        let look = Look {
            show,
            search: search.into(),
            ..Look::default()
        };
        tree(&agents.hosts, &look, now, None)
    };
    let (all, none) = shown(Filter::All, "");
    assert!(!none);
    assert_eq!(
        rows(&all),
        [
            ("Desktop", "api-server", Some(State::Waiting)),
            ("VPS", "api-server", Some(State::Offline)),
        ]
    );
    let (waiting, _) = shown(Filter::Waiting, "");
    assert_eq!(
        rows(&waiting),
        [("Desktop", "api-server", Some(State::Waiting))]
    );
    let (working, none) = shown(Filter::Working, "");
    assert!(none && working.computers.is_empty());
    let (found, _) = shown(Filter::All, "release");
    assert_eq!(rows(&found).len(), 2);
    assert!(shown(Filter::All, "nothing like it").1);
}
