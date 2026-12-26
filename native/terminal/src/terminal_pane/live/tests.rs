//! Orders to a program while its host takes its time.
use super::*;
use crate::made_up_host::Held;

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
    live.reconnect().unwrap();
    assert!(live.ordered().is_none() && !live.handed_back);
    let (order, result) = live.told().unwrap();
    assert_eq!(order, Order::HandBack(120));
    let why = result.unwrap_err().to_string();
    assert_eq!(why, Order::HandBack(120).unconfirmed());
    host.hold(false);
}
