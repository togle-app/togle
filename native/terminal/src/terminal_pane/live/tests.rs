//! Orders to a program while its host takes its time.
use super::*;
use crate::made_up_host::Held;
use crate::terminal_pane::{Pane, PaneView};
use std::sync::atomic::{AtomicUsize, Ordering};

fn shell() -> Session {
    session(serde_json::json!({"id": 9, "pid": 122, "parent": 5, "folder": "project"}))
}

fn agent() -> Session {
    session(serde_json::json!({
        "id": 5, "pid": 120, "folder": "project",
        "cli": {"provider": "codex", "id": "work", "name": "Work"},
    }))
}

fn session(row: serde_json::Value) -> Session {
    serde_json::from_value(row).unwrap()
}

fn picture() -> Reply {
    Reply::Screen(Screen {
        revision: 17,
        frame: Some(Frame {
            rows: vec![vec![togle_session::Cell {
                text: ">".into(),
                style: Default::default(),
                foreground: Default::default(),
                background: Default::default(),
                selected: false,
            }]],
            background: Default::default(),
            cursor: Some((0, 0)),
        }),
        exit_code: None,
        history_rows: 0,
        kept: Some(0),
        view: Some(ScreenView::default()),
    })
}

fn pane(host: &Held) -> Option<Pane> {
    let library = std::env::var_os("TOGLE_GHOSTTY_VT")?;
    host.hold(false);
    Some(Pane::attach(Path::new(&library), host.endpoint(), &agent()).unwrap())
}

fn next_picture(pane: &mut Pane, ctx: &egui::Context) {
    let until = Instant::now() + Duration::from_secs(4);
    while pane.newest().is_none() && Instant::now() < until {
        pane.refresh(ctx);
        std::thread::sleep(Duration::from_millis(3));
    }
    assert_eq!(
        pane.newest().map(|(revision, _)| revision),
        Some(17),
        "{:?}",
        pane.message
    );
}

#[test]
fn a_slow_renderer_keeps_the_same_terminal_connected() {
    let count = AtomicUsize::new(0);
    let host = Held::start(move |action| match action {
        Action::Screen { .. } if count.fetch_add(1, Ordering::Relaxed) < 2 => {
            Some(Reply::Error("Ghostty renderer did not answer".into()))
        }
        Action::Screen { .. } => Some(picture()),
        _ => panic!("an overdue frame needs only another read"),
    });
    let Some(mut pane) = pane(&host) else { return };
    next_picture(&mut pane, &egui::Context::default());
    assert!(pane.message.is_none());
}

/// As in any terminal, the program hears the size before it draws. A picture
/// for another size would be cut off, and a smaller size would shrink the
/// screen of everybody who looks.
#[test]
fn a_new_pane_tells_its_whole_size_before_it_asks_for_a_picture() {
    let said = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let log = said.clone();
    let host = Held::start(move |action| match action {
        Action::Acquire { .. } => Some(Reply::Acquired { next_input: 0 }),
        Action::Release { .. } => Some(Reply::Ok),
        Action::Resize { cols, rows, .. } => {
            log.lock().unwrap().push(("size", Some((cols, rows))));
            Some(Reply::Ok)
        }
        Action::Screen { grid, .. } => {
            log.lock().unwrap().push(("picture", grid));
            Some(picture())
        }
        Action::List => Some(Reply::Sessions(vec![agent()])),
        action => panic!("{action:?}"),
    });
    let Some(mut pane) = pane(&host) else { return };
    let ctx = egui::Context::default();
    togle_native_terminal::theme::apply_desktop_style(&ctx);
    let window = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1900., 1000.));
    Held::until(|| {
        let input = egui::RawInput {
            screen_rect: Some(window),
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                pane.refresh(ctx);
                let view = PaneView {
                    question_height: 0.,
                    master_title: None,
                    mark: None,
                    alone: true,
                    index: 0,
                    active: true,
                    focus: false,
                    zoom: None,
                    controls: None,
                    vacancy: None,
                };
                let room = ui.available_rect_before_wrap();
                pane.show(ui, room, Some(view));
            });
        });
        pane.newest().map(|_| ())
    });
    let said = said.lock().unwrap().clone();
    let (first, size) = said[0];
    assert_eq!(first, "size", "{said:?}");
    assert!(size.is_some_and(|(cols, rows)| cols > 150 && rows > 32));
    assert!(said.iter().all(|(_, other)| *other == size), "{said:?}");
}

/// The program draws once more for whoever goes up. All further rows come from
/// that drawing, whatever the program does.
#[test]
fn a_pane_that_goes_up_stays_in_one_drawing() {
    const END: u64 = 1_000_000;
    let said = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let log = said.clone();
    let host = Held::start(move |action| {
        let Action::Screen {
            history_rows,
            drawing,
            ..
        } = action
        else {
            panic!("the reader should never claim the keyboard")
        };
        log.lock().unwrap().push((history_rows, drawing));
        let Reply::Screen(mut screen) = picture() else {
            unreachable!()
        };
        // Nothing is certain at the end while the program works.
        let own = if history_rows > 0 { 9 } else { 0 };
        screen.revision = 17 + own;
        screen.history_rows = history_rows;
        screen.kept = Some(500);
        screen.view = Some(ScreenView {
            scrolled: END,
            drawing: Some(own),
            ..Default::default()
        });
        Some(Reply::Screen(screen))
    });
    let Some(mut pane) = pane(&host) else { return };
    let ctx = egui::Context::default();
    next_picture(&mut pane, &ctx);
    for (rows, drawing) in [(3, 0), (40, 9), (7, 9)] {
        pane.live.as_mut().unwrap().history(rows);
        Held::until(|| {
            pane.refresh(&ctx);
            (pane.live.as_ref().unwrap().shown() == rows).then_some(())
        });
        let asked = said.lock().unwrap().clone();
        let first = asked.iter().rfind(|(back, _)| *back == rows).unwrap();
        assert_eq!(first.1, Some(drawing), "{asked:?}");
    }
    // Back at the end it asks for the live screen, and not for a drawing.
    pane.live.as_mut().unwrap().history(0);
    Held::until(|| {
        pane.refresh(&ctx);
        (pane.live.as_ref().unwrap().shown() == 0).then_some(())
    });
    assert_eq!(said.lock().unwrap().last(), Some(&(0, None)));
}

#[test]
fn a_dropped_screen_recovers_without_a_click_and_checks_the_process() {
    let count = AtomicUsize::new(0);
    let host = Held::start(move |action| match action {
        Action::Screen { .. } if count.fetch_add(1, Ordering::Relaxed) == 0 => None,
        Action::List => Some(Reply::Sessions(vec![agent()])),
        Action::Screen { .. } => Some(picture()),
        _ => panic!("reconnecting must only read"),
    });
    let Some(mut pane) = pane(&host) else { return };
    next_picture(&mut pane, &egui::Context::default());
    assert!(
        host.asked()
            .starts_with(&["Screen".into(), "List".into(), "Screen".into()])
    );
    assert!(pane.message.is_none());
}

#[test]
fn a_host_check_during_both_the_read_and_reconnect_recovers_without_a_click() {
    let count = AtomicUsize::new(0);
    let host = Held::start(move |action| match action {
        Action::Screen { .. } if count.load(Ordering::Relaxed) == 0 => Some(Reply::Error(
            "Togle is checking an update. Try again in a moment.".into(),
        )),
        Action::List if count.fetch_add(1, Ordering::Relaxed) == 0 => {
            Some(Reply::Error("Host is stopping".into()))
        }
        Action::List => Some(Reply::Sessions(vec![agent()])),
        Action::Screen { .. } => Some(picture()),
        _ => panic!("restoring the same terminal must only read"),
    });
    let Some(mut pane) = pane(&host) else { return };
    next_picture(&mut pane, &egui::Context::default());
    assert!(
        host.asked()
            .iter()
            .take(4)
            .eq(["Screen", "List", "List", "Screen"])
    );
    assert!(pane.message.is_none());
}

#[test]
fn a_running_pane_recovers_if_both_screen_connections_drop() {
    let count = AtomicUsize::new(0);
    let host = Held::start(move |action| match action {
        Action::Screen { revision, .. } => {
            let step = count.fetch_add(1, Ordering::Relaxed);
            match step {
                0 => Some(picture()),
                // Lose the shared reader, then the pane's fallback.
                1 | 2 => {
                    assert_eq!(revision, Some(17));
                    None
                }
                _ => {
                    if step == 3 {
                        assert_eq!(revision, None);
                    }
                    let Reply::Screen(mut next) = picture() else {
                        unreachable!()
                    };
                    next.revision = 18;
                    Some(Reply::Screen(next))
                }
            }
        }
        Action::List => Some(Reply::Sessions(vec![agent()])),
        _ => panic!("the reader should never claim the keyboard"),
    });
    let Some(mut pane) = pane(&host) else { return };
    let ctx = egui::Context::default();
    next_picture(&mut pane, &ctx);
    let mut reconnecting = false;
    Held::until(|| {
        pane.refresh(&ctx);
        if pane.follow_failed {
            reconnecting = true;
            assert!(pane.screen.frame.is_some());
            assert!(!pane.runs());
        }
        (pane.newest()?.0 == 18).then_some(())
    });
    assert!(reconnecting && pane.message.is_none());
    assert_eq!(host.asked().iter().filter(|row| *row == "List").count(), 1);
}

/// An account agent is on no list of sessions. Its own list finds it again.
#[test]
fn an_account_agent_reconnects_without_a_list_of_sessions() {
    let account = || {
        let mut row = agent();
        row.account_agent = true;
        row
    };
    let count = AtomicUsize::new(0);
    let host = Held::start(move |action| match action {
        Action::Screen { .. } if count.fetch_add(1, Ordering::Relaxed) == 0 => None,
        Action::AccountAgents => {
            let row = togle_session::account_agents::Row {
                job: 21,
                session: account(),
                check_waits: false,
            };
            Some(Reply::AccountAgents(vec![row]))
        }
        Action::Screen { .. } => Some(picture()),
        _ => panic!("reconnecting must only read"),
    });
    let Some(library) = std::env::var_os("TOGLE_GHOSTTY_VT") else {
        return;
    };
    host.hold(false);
    let mut pane = Pane::attach(Path::new(&library), host.endpoint(), &account()).unwrap();
    next_picture(&mut pane, &egui::Context::default());
    let asked = ["Screen", "AccountAgents", "Screen"].map(str::to_owned);
    assert!(host.asked().starts_with(&asked), "{:?}", host.asked());
    assert!(pane.message.is_none());
}

#[test]
fn a_reused_session_number_never_attaches_to_another_process() {
    let host = Held::start(move |action| match action {
        Action::Screen { .. } => None,
        Action::List => {
            let mut replacement = agent();
            replacement.pid += 1;
            Some(Reply::Sessions(vec![replacement]))
        }
        _ => panic!("reconnecting cannot send input"),
    });
    let Some(mut pane) = pane(&host) else { return };
    let ctx = egui::Context::default();
    Held::until(|| {
        pane.refresh(&ctx);
        pane.message.clone()
    });
    assert!(
        pane.message
            .as_deref()
            .unwrap()
            .contains("terminal changed")
    );
    assert!(!pane.runs() && !pane.live.as_ref().unwrap().recovering());
    assert_eq!(host.asked(), ["Screen", "List"]);
    pane.reconnect();
    Held::until(|| {
        pane.refresh(&ctx);
        pane.message.clone()
    });
    assert_eq!(host.asked(), ["Screen", "List", "List"]);
}

#[test]
fn a_hidden_pane_tries_again_only_when_shown_and_survives_a_second_drop() {
    let count = AtomicUsize::new(0);
    let host = Held::start(move |action| match action {
        Action::Release { .. } => None,
        Action::List if count.fetch_add(1, Ordering::Relaxed) == 0 => None,
        Action::List => Some(Reply::Sessions(vec![agent()])),
        Action::Screen { .. } => Some(picture()),
        _ => panic!("unexpected action"),
    });
    let Some(mut pane) = pane(&host) else { return };
    let ctx = egui::Context::default();
    pane.live.as_mut().unwrap().input = Some(9);
    pane.hide(Some(&ctx));
    assert!(!pane.runs());
    pane.hide(Some(&ctx));
    assert_eq!(host.asked(), ["Release"]);
    next_picture(&mut pane, &ctx);
    assert!(pane.message.is_none());
    assert!(
        host.asked()
            .iter()
            .take(4)
            .eq(["Release", "List", "List", "Screen"])
    );
}

#[test]
fn an_explicit_screen_error_does_not_start_a_retry_loop() {
    let host = Held::start(|_| Some(Reply::Error("Unknown session".into())));
    let Some(mut pane) = pane(&host) else { return };
    let ctx = egui::Context::default();
    Held::until(|| {
        pane.refresh(&ctx);
        pane.message.clone()
    });
    assert_eq!(pane.message.as_deref(), Some("Unknown session"));
    assert!(!pane.live.as_ref().unwrap().recovering());
    assert_eq!(host.asked(), ["Screen"]);
}

#[test]
fn a_lost_input_receipt_restores_the_screen_without_replaying_any_keys() {
    let writes = AtomicUsize::new(0);
    let host = Held::start(move |action| match action {
        Action::Screen { .. } => Some(picture()),
        Action::List => Some(Reply::Sessions(vec![agent()])),
        Action::Acquire { .. } => Some(Reply::Acquired { next_input: 9 }),
        Action::Input { bytes, .. } if writes.fetch_add(1, Ordering::Relaxed) == 0 => {
            assert_eq!(bytes, b"first");
            None
        }
        Action::Input { bytes, .. } => {
            assert_eq!(bytes, b"new");
            Some(Reply::Queued)
        }
        Action::Release { .. } => Some(Reply::Ok),
        _ => panic!("unexpected action"),
    });
    let Some(mut pane) = pane(&host) else { return };
    let ctx = egui::Context::default();
    let live = pane.live.as_mut().unwrap();
    live.send(&ctx, "first").unwrap();
    live.send(&ctx, "second").unwrap();
    next_picture(&mut pane, &ctx);
    let live = pane.live.as_ref().unwrap();
    assert!(!live.pending_input() && live.input.is_none());
    assert_eq!(host.asked().iter().filter(|s| *s == "Input").count(), 1);
    assert!(pane.message.as_deref().is_some_and(|s| s.contains("last")));
    pane.send(&ctx, "new");
    Held::until(|| {
        pane.refresh(&ctx);
        (pane.live.as_ref()?.input == Some(10)).then_some(())
    });
    assert!(pane.message.is_none());
    assert_eq!(host.asked().iter().filter(|s| *s == "Input").count(), 2);
}

/// Runs frames until the pane knows what came of the order.
fn told(live: &mut Live) -> std::result::Result<Option<PathBuf>, String> {
    let ctx = egui::Context::default();
    let (_, result) = Held::until(|| {
        let _ = live.collect(&ctx);
        live.told()
    });
    result.map_err(|error| error.to_string())
}

#[test]
fn closing_a_terminal_holds_no_frame_and_goes_out_once() {
    let host = Held::start(|action| {
        Some(match action {
            Action::Acquire { session: 9 } => Reply::Acquired { next_input: 7 },
            Action::Stop { session: 9 } => Reply::Ok,
            _ => panic!("nobody asked for this"),
        })
    });
    let ctx = egui::Context::default();
    let mut live = Live::connect(host.endpoint(), &shell()).unwrap();
    for _ in 0..3 {
        live.order(&ctx, Order::Stop).unwrap();
        assert_eq!(live.ordered(), Some(Order::Stop));
        assert!(live.told().is_none(), "the host still works");
    }
    host.hold(false);
    assert_eq!(told(&mut live), Ok(None));
    assert!(live.ordered().is_none() && live.told().is_none());
    assert_eq!(host.asked(), ["Acquire", "Stop"]);
}

/// What the host refuses changes nothing, and the input goes back.
#[test]
fn a_refused_order_gives_the_input_back_and_can_go_out_again() {
    let host = Held::start(|action| {
        Some(match action {
            Action::Acquire { .. } => Reply::Acquired { next_input: 7 },
            Action::Stop { .. } => Reply::Error("Not now".into()),
            Action::Release { .. } => Reply::Ok,
            _ => panic!("nobody asked for this"),
        })
    });
    host.hold(false);
    let ctx = egui::Context::default();
    let mut live = Live::connect(host.endpoint(), &shell()).unwrap();
    for turn in 1..=2 {
        live.order(&ctx, Order::Stop).unwrap();
        assert_eq!(told(&mut live), Err("Not now".to_owned()));
        assert!(live.input.is_none() && !live.sending());
        assert_eq!(host.asked().len(), 3 * turn);
    }
}

#[test]
fn an_order_without_an_answer_is_unconfirmed_and_never_repeated() {
    let host = Held::start(|action| match action {
        Action::Acquire { .. } => Some(Reply::Acquired { next_input: 7 }),
        _ => None,
    });
    host.hold(false);
    let ctx = egui::Context::default();
    let mut live = Live::connect(host.endpoint(), &shell()).unwrap();
    live.order(&ctx, Order::Stop).unwrap();
    assert_eq!(told(&mut live), Err(Order::Stop.unconfirmed().to_owned()));
    let _ = live.collect(&ctx);
    assert_eq!(host.asked(), ["Acquire", "Stop"]);
}

/// The agent finishes with the input of this pane, for the process on it. An
/// order that comes while a read has the connection follows it.
#[test]
fn an_order_follows_the_read_that_has_the_connection() {
    let host = Held::start(|action| {
        Some(match action {
            Action::Read { .. } => Reply::Error("Gone".into()),
            Action::Acquire { session: 5 } => Reply::Acquired { next_input: 7 },
            Action::List => Reply::Sessions(vec![agent()]),
            Action::FinishAgent {
                session: 5,
                pid: 120,
                sequence: 7,
            } => Reply::Queued,
            Action::Release { session: 5 } => Reply::Ok,
            _ => panic!("nobody asked for this"),
        })
    });
    let ctx = egui::Context::default();
    let mut live = Live::connect(host.endpoint(), &agent()).unwrap();
    let read = Action::Read {
        session: 5,
        after: 0,
    };
    assert!(live.read(&ctx, read).unwrap().is_none());
    live.order(&ctx, Order::Finish(120)).unwrap();
    assert_eq!(live.ordered(), Some(Order::Finish(120)));
    host.hold(false);
    assert_eq!(told(&mut live), Ok(None));
    let order = ["Read", "Acquire", "List", "FinishAgent", "Release"];
    assert_eq!(host.asked(), order);
    assert!(live.input.is_none());
}

/// The answer is lost with the connection, so nobody waits for it.
#[test]
fn a_new_connection_says_that_the_last_order_is_unconfirmed() {
    let host = Held::start(|_| Some(Reply::Ok));
    let ctx = egui::Context::default();
    let mut live = Live::connect(host.endpoint(), &agent()).unwrap();
    live.order(&ctx, Order::HandBack(120)).unwrap();
    live.reconnect();
    assert!(live.ordered().is_none() && !live.handed_back);
    let (order, result) = live.told().unwrap();
    assert_eq!(order, Order::HandBack(120));
    let why = result.unwrap_err().to_string();
    assert_eq!(why, Order::HandBack(120).unconfirmed());
    host.hold(false);
}
