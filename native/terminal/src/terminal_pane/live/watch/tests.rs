use super::*;
use togle_session::{Frame, Rgb, ScreenView};

fn idle() -> Context {
    let ctx = Context::default();
    for _ in 0..3 {
        let _ = ctx.run(Default::default(), |_| {});
    }
    assert!(!ctx.has_requested_repaint());
    ctx
}

fn screen(revision: u64, exit: Option<u32>) -> Reply {
    Reply::Screen(Screen {
        revision,
        frame: None,
        exit_code: exit,
        history_rows: 0,
        kept: Some(0),
        view: None,
    })
}

#[test]
fn unchanged_and_busy_reads_never_wake_a_quiet_window() {
    let ctx = idle();
    let (watch, mut request) = Watch::new(&ctx, 7, 4, 0, true);
    let now = request.next;
    assert!(request.poll(now, |action| {
        assert!(matches!(
            action,
            Action::Screen {
                session: 7,
                revision: Some(4),
                history_rows: 0,
                packed: true
            }
        ));
        Some(screen(4, None))
    }));
    assert_eq!(request.next, now + ACTIVE);
    assert!(request.poll(now, |_| panic!("read before the deadline")));
    assert!(request.poll(now + BURST, |_| Some(Reply::Error(
        "Ghostty renderer is busy".into()
    ))));
    assert_eq!(request.next, now + BURST + QUIET);
    assert!(matches!(watch.update(), Err(TryRecvError::Empty)));
    assert!(!ctx.has_requested_repaint());

    // A program may exit without writing another byte.
    assert!(!request.poll(request.next, |_| Some(screen(4, Some(0)))));
    assert!(ctx.has_requested_repaint());
    assert_eq!(watch.update().unwrap().exit_code, Some(0));
}

#[test]
fn one_changed_picture_is_unpacked_and_delivered_to_the_right_pane() {
    let ctx = idle();
    let (watch, mut request) = Watch::new(&ctx, 7, 4, 3, false);
    let (other, _pending) = Watch::new(&ctx, 8, 4, 3, false);
    let frame = Frame {
        rows: vec![vec![togle_session::Cell {
            text: "A".into(),
            style: Default::default(),
            foreground: Rgb(200, 200, 200),
            background: Rgb(0, 0, 0),
            selected: false,
        }]],
        background: Rgb(0, 0, 0),
        cursor: None,
    };
    let changed = Screen {
        revision: 5,
        frame: Some(frame),
        exit_code: None,
        history_rows: 3,
        kept: Some(5),
        view: Some(ScreenView::default()),
    }
    .sent(true);
    assert!(!request.poll(request.next, |action| {
        assert!(matches!(
            action,
            Action::Screen {
                session: 7,
                history_rows: 3,
                ..
            }
        ));
        Some(Reply::Screen(changed))
    }));
    assert!(ctx.has_requested_repaint());
    assert!(matches!(other.update(), Err(TryRecvError::Empty)));
    let changed = watch.update().unwrap();
    assert_eq!(changed.revision, 5);
    assert_eq!(changed.frame.unwrap().rows[0][0].text, "A");
    assert!(changed.view.unwrap().packed.is_none());
    assert!(matches!(watch.update(), Err(TryRecvError::Empty)));
}

#[test]
fn suspending_or_changing_the_view_discards_in_flight_reads_even_at_the_same_revision() {
    let ctx = idle();
    let (old, mut pending) = Watch::new(&ctx, 7, 4, 3, false);
    let (new, _next) = Watch::new(&ctx, 7, 4, 0, true);
    assert!(!pending.poll(pending.next, |_| {
        drop(old);
        Some(screen(5, None))
    }));
    assert!(!ctx.has_requested_repaint());
    assert!(matches!(new.update(), Err(TryRecvError::Empty)));
    assert!(!pending.poll(pending.next, |_| panic!("polled a hidden terminal")));
}

#[test]
fn losing_the_reader_wakes_the_pane_for_a_single_fallback_read() {
    let ctx = idle();
    let (watch, mut request) = Watch::new(&ctx, 7, 4, 0, false);
    assert!(!request.poll(request.next, |_| None));
    assert!(ctx.has_requested_repaint());
    assert!(matches!(watch.update(), Err(TryRecvError::Disconnected)));
    assert!(matches!(watch.update(), Err(TryRecvError::Empty)));
}
