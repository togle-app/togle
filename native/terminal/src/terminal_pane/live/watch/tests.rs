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

fn watch_for(
    ctx: &Context,
    session: u64,
    revision: u64,
    history_rows: u32,
    active: bool,
) -> (Watch, Request) {
    Watch::new(
        ctx,
        session,
        View {
            revision: Some(revision),
            history_rows,
            scrolled: None,
            previous: None,
            typing: false,
        },
        active,
        mpsc::sync_channel(1).0,
    )
}

#[test]
fn input_wakes_only_the_matching_quiet_read_and_keeps_an_already_posted_frame() {
    let ctx = idle();
    let (sender, messages) = mpsc::sync_channel(2);
    let view = || View {
        revision: Some(4),
        history_rows: 0,
        scrolled: Some(0),
        previous: None,
        typing: false,
    };
    let (mut watch, request) = Watch::new(&ctx, 7, view(), false, sender.clone());
    // A canceled watch can leave an input hint for the same session behind.
    let (mut old, _old_request) = Watch::new(&ctx, 7, view(), false, sender);
    let mut current = vec![request];
    let now = Instant::now();
    let quiet = now + QUIET;
    current[0].next = quiet;
    old.input(now);
    drop(old);
    receive(&mut current, messages.try_recv().unwrap(), now);
    assert_eq!(current[0].next, quiet);

    watch.input(now);
    receive(&mut current, messages.try_recv().unwrap(), now);
    assert!(current[0].poll(now, |_| Some(screen(4, None))));
    assert_eq!(current[0].next, now + ACTIVE);
    assert!(!ctx.has_requested_repaint());
    assert!(current[0].poll(now + ACTIVE, |_| Some(screen(5, None))));
    // Typing again before the UI has painted the answer must not discard it.
    watch.input(now + ACTIVE);
    assert!(matches!(messages.try_recv(), Err(TryRecvError::Empty)));
    assert_eq!(watch.update().unwrap().0.revision, 5);
}

/// A screen as the host sends it.
fn shows(revision: u64, words: &str) -> Reply {
    let cell = |letter: char| togle_session::Cell {
        text: letter.into(),
        style: Default::default(),
        foreground: Rgb(220, 220, 220),
        background: Rgb::default(),
        selected: false,
    };
    Reply::Screen(
        Screen {
            revision,
            frame: Some(Frame {
                rows: vec![words.chars().map(cell).collect()],
                cursor: Some((0, 0)),
                background: Rgb::default(),
            }),
            exit_code: None,
            history_rows: 0,
            kept: Some(0),
            view: Some(ScreenView::default()),
        }
        .sent(true),
    )
}

fn words(update: Update) -> String {
    let rows = update.0.frame.unwrap().rows;
    rows[0].iter().map(|cell| cell.text.as_str()).collect()
}

fn after_a_key(ctx: &Context) -> (Watch, Request) {
    let view = View {
        revision: Some(4),
        history_rows: 0,
        scrolled: None,
        previous: None,
        typing: true,
    };
    Watch::new(ctx, 7, view, true, mpsc::sync_channel(1).0)
}

#[test]
fn a_frame_after_a_key_takes_the_newest_screen_and_not_the_first_one() {
    let ctx = idle();
    let (watch, mut request) = after_a_key(&ctx);
    let mut now = request.next;
    assert!(request.poll(now, |_| Some(shows(5, "line"))));
    assert!(ctx.has_requested_repaint());
    let seen = |action: Action, last: u64| matches!(action, Action::Screen { revision, .. } if revision == Some(last));
    // The same pixels again change nothing.
    for (last, revision, words) in [(5, 6, "line"), (6, 7, "letter")] {
        assert_eq!(request.next, now + ACTIVE);
        now = request.next;
        assert!(request.poll(now, |action| {
            assert!(seen(action, last));
            Some(shows(revision, words))
        }));
    }
    let update = watch.update().unwrap();
    assert_eq!(update.0.revision, 7);
    // The next request compares with what the window has now.
    assert!(
        matches!(shows(8, "letter"), Reply::Screen(same) if update.1.as_ref().unwrap().matches(&same))
    );
    assert_eq!(words(update), "letter");
    assert!(matches!(watch.update(), Err(TryRecvError::Empty)));
    // The window has it. Its next watch asks for more, not this one.
    assert!(!request.poll(request.next, |_| panic!("nobody waits for it")));
}

#[test]
fn a_screen_stays_as_it_is_when_nobody_types_or_someone_reads_older_lines() {
    let ctx = idle();
    let (watch, mut quiet) = watch_for(&ctx, 7, 4, 0, true);
    assert!(!quiet.poll(quiet.next, |_| Some(shows(5, "line"))));
    assert_eq!(words(watch.update().unwrap()), "line");

    let (watch, mut older) = after_a_key(&ctx);
    older.view.history_rows = 3;
    assert!(!older.poll(older.next, |_| {
        let Reply::Screen(mut screen) = shows(5, "older") else {
            unreachable!()
        };
        screen.history_rows = 3;
        Some(Reply::Screen(screen))
    }));
    assert_eq!(words(watch.update().unwrap()), "older");

    // A window that draws nothing for a while costs no more reads.
    let (watch, mut request) = after_a_key(&ctx);
    let began = request.next;
    assert!(request.poll(began, |_| Some(shows(5, "line"))));
    assert!(!request.poll(began + BURST + ACTIVE, |_| panic!(
        "read for a hidden window"
    )));
    assert_eq!(words(watch.update().unwrap()), "line");
}

#[test]
fn the_posted_screen_survives_a_lost_host_and_the_end_of_its_program() {
    let ctx = idle();
    let (watch, mut request) = after_a_key(&ctx);
    assert!(request.poll(request.next, |_| Some(shows(5, "line"))));
    assert!(!request.poll(request.next, |_| None));
    assert_eq!(words(watch.update().unwrap()), "line");

    let (watch, mut request) = after_a_key(&ctx);
    assert!(request.poll(request.next, |_| Some(shows(5, "line"))));
    // The host sends no picture twice.
    assert!(!request.poll(request.next, |_| Some(screen(5, Some(0)))));
    let update = watch.update().unwrap();
    assert_eq!(update.0.exit_code, Some(0));
    assert_eq!(words(update), "line");
}

#[test]
fn a_key_counts_while_the_program_writes() {
    let ctx = idle();
    let (sender, messages) = mpsc::sync_channel(2);
    let view = View {
        revision: Some(4),
        history_rows: 0,
        scrolled: None,
        previous: None,
        typing: false,
    };
    let (mut watch, request) = Watch::new(&ctx, 7, view, true, sender);
    let mut current = vec![request];
    let now = current[0].next;
    watch.input(now);
    receive(&mut current, messages.try_recv().unwrap(), now);
    // The next keys of the same burst say nothing new.
    watch.input(now + ACTIVE);
    assert!(matches!(messages.try_recv(), Err(TryRecvError::Empty)));
    assert!(current[0].poll(now, |_| Some(shows(5, "line"))));
    assert!(current[0].poll(now + ACTIVE, |_| Some(shows(6, "letter"))));
    assert_eq!(words(watch.update().unwrap()), "letter");
}

#[test]
fn consecutive_scroll_events_start_the_latest_read_without_waiting_for_another_frame() {
    let ctx = idle();
    let (sender, messages) = mpsc::sync_channel(2);
    let viewport = |history_rows| View {
        revision: None,
        history_rows,
        scrolled: Some(20),
        previous: None,
        typing: false,
    };
    let (watch, mut old) = Watch::new(&ctx, 7, viewport(0), false, sender);
    let watch = watch.replace(7, viewport(2)).unwrap();
    let watch = watch.replace(7, viewport(4)).unwrap();
    assert!(!old.poll(old.next, |_| panic!("resumed an old viewport")));
    let mut current = Vec::new();
    let now = Instant::now();
    for command in messages.try_iter() {
        receive(&mut current, command, now);
    }
    assert_eq!(current.len(), 2);
    assert!(!current[0].poll(now, |_| panic!("fetched an obsolete history offset")));
    assert!(!current[1].poll(now, |action| {
        assert!(matches!(
            action,
            Action::Screen {
                session: 7,
                revision: None,
                history_rows: 4,
                ..
            }
        ));
        Some(screen(7, None))
    }));
    assert_eq!(watch.update().unwrap().0.revision, 7);
}

#[test]
fn an_inflight_history_page_survives_a_faster_wheel_and_advances_to_the_latest_target() {
    let ctx = idle();
    let (watch, mut page) = watch_for(&ctx, 7, 4, 3, true);
    page.view.revision = None;
    let mut target = 3;
    assert!(!page.poll(page.next, |_| {
        // New gestures arrive after the host has already started reading.
        for next in 4..=48 {
            assert!(watch.progresses(0, next));
            target = next;
        }
        let Reply::Screen(mut reply) = screen(4, None) else {
            unreachable!()
        };
        reply.history_rows = 3;
        reply.kept = Some(100);
        Some(Reply::Screen(reply))
    }));
    let (mut reply, _) = watch.update().unwrap();
    assert_eq!(reply.history_rows, 3);
    assert_eq!(watch.remaining(target, &reply), Some(48));
    // New output advanced the anchor by two rows.
    reply.history_rows = 5;
    assert_eq!(watch.remaining(target, &reply), Some(50));
    // Reaching the beginning needs no more reads.
    reply.history_rows = 2;
    assert_eq!(watch.remaining(target, &reply), None);
    assert!(!watch.progresses(0, 1));
    assert!(!watch.progresses(0, 0));
    assert!(!watch.progresses(3, 4));
    assert!(watch.progresses(9, 1));
    assert!(!watch.progresses(9, 5));
}

#[test]
fn fresh_view_at_the_same_revision_follows_history_once_without_waking_for_the_wrong_rows() {
    let ctx = idle();
    let (watch, mut request) = Watch::new(
        &ctx,
        7,
        View {
            revision: None,
            history_rows: 6,
            scrolled: Some(30),
            previous: None,
            typing: false,
        },
        true,
        mpsc::sync_channel(1).0,
    );
    let history = |rows, scrolled| {
        Some(Reply::Screen(Screen {
            revision: 8,
            frame: None,
            exit_code: Some(0),
            history_rows: rows,
            kept: Some(scrolled),
            view: Some(ScreenView {
                scrolled,
                ..Default::default()
            }),
        }))
    };
    let now = request.next;
    assert!(request.poll(now, |action| {
        assert!(matches!(
            action,
            Action::Screen {
                revision: None,
                history_rows: 6,
                ..
            }
        ));
        history(6, 33)
    }));
    assert!(!ctx.has_requested_repaint());
    assert!(matches!(watch.update(), Err(TryRecvError::Empty)));
    assert!(!request.poll(now, |action| {
        assert!(matches!(
            action,
            Action::Screen {
                revision: None,
                history_rows: 9,
                ..
            }
        ));
        history(9, 34)
    }));
    assert_eq!(watch.update().unwrap().0.history_rows, 9);
    assert!(ctx.has_requested_repaint());
}

#[test]
fn resize_and_return_to_live_always_request_a_full_picture_even_without_new_output() {
    let ctx = idle();
    let (watch, mut request) = Watch::new(
        &ctx,
        7,
        View {
            revision: None,
            history_rows: 0,
            scrolled: Some(30),
            previous: None,
            typing: false,
        },
        true,
        mpsc::sync_channel(1).0,
    );
    assert!(!request.poll(request.next, |action| {
        assert!(matches!(
            action,
            Action::Screen {
                revision: None,
                history_rows: 0,
                ..
            }
        ));
        Some(screen(4, None))
    }));
    assert_eq!(watch.update().unwrap().0.revision, 4);
}

#[test]
fn unchanged_and_busy_reads_never_wake_a_quiet_window() {
    let ctx = idle();
    let (watch, mut request) = watch_for(&ctx, 7, 4, 0, true);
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
    assert_eq!(watch.update().unwrap().0.exit_code, Some(0));
}

#[test]
fn one_changed_picture_is_unpacked_and_delivered_to_the_right_pane() {
    let ctx = idle();
    let (watch, mut request) = watch_for(&ctx, 7, 4, 3, false);
    let (other, _pending) = watch_for(&ctx, 8, 4, 3, false);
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
    let (changed, _) = watch.update().unwrap();
    assert_eq!(changed.revision, 5);
    assert_eq!(changed.frame.unwrap().rows[0][0].text, "A");
    assert!(changed.view.unwrap().packed.is_none());
    assert!(matches!(watch.update(), Err(TryRecvError::Empty)));
}

#[test]
fn suspending_or_changing_the_view_discards_in_flight_reads_even_at_the_same_revision() {
    let ctx = idle();
    let (old, mut pending) = watch_for(&ctx, 7, 4, 3, false);
    let (new, _next) = watch_for(&ctx, 7, 4, 0, true);
    assert!(!pending.poll(pending.next, |_| {
        drop(old);
        Some(screen(5, None))
    }));
    assert!(!ctx.has_requested_repaint());
    assert!(matches!(new.update(), Err(TryRecvError::Empty)));
    assert!(!pending.poll(pending.next, |_| panic!("polled a hidden terminal")));
}

#[test]
fn repeated_codex_redraws_skip_cell_expansion_but_not_a_mode_change_or_exit() {
    fn packed(revision: u64, pastes: bool, exit_code: Option<u32>) -> Screen {
        Screen {
            revision,
            frame: Some(Frame {
                rows: vec![vec![togle_session::Cell {
                    text: "›".into(),
                    style: Default::default(),
                    foreground: Rgb(220, 220, 220),
                    background: Rgb::default(),
                    selected: false,
                }]],
                cursor: Some((0, 0)),
                background: Rgb::default(),
            }),
            history_rows: 0,
            kept: Some(0),
            exit_code,
            view: Some(ScreenView {
                pastes,
                ..Default::default()
            }),
        }
        .sent(true)
    }
    let ctx = idle();
    let (watch, mut request) = watch_for(&ctx, 7, 1, 0, true);
    request.view.previous = Picture::from_screen(&packed(1, true, None));
    for revision in 2..=81 {
        let now = request.next;
        assert!(request.poll(now, |action| {
            assert!(
                matches!(action, Action::Screen {revision: Some(last), ..} if last == revision-1)
            );
            Some(Reply::Screen(packed(revision, true, None)))
        }));
        assert_eq!(
            request.next - now,
            if now < request.active_until {
                ACTIVE
            } else {
                QUIET
            }
        );
    }
    assert!(!ctx.has_requested_repaint());
    assert!(matches!(watch.update(), Err(TryRecvError::Empty)));
    assert!(!request.poll(request.next, |_| Some(Reply::Screen(packed(
        82, false, None
    )))));
    let (changed, previous) = watch.update().unwrap();
    assert!(!changed.view.unwrap().pastes);
    assert_eq!(changed.frame.unwrap().rows[0][0].text, "›");
    let (watch, mut request) = watch_for(&ctx, 7, 82, 0, true);
    request.view.previous = previous;
    assert!(!request.poll(request.next, |_| Some(Reply::Screen(packed(
        82,
        false,
        Some(0)
    )))));
    assert_eq!(watch.update().unwrap().0.exit_code, Some(0));
}

#[test]
fn losing_the_reader_wakes_the_pane_for_a_single_fallback_read() {
    let ctx = idle();
    let (watch, mut request) = watch_for(&ctx, 7, 4, 0, false);
    assert!(!request.poll(request.next, |_| None));
    assert!(ctx.has_requested_repaint());
    assert!(matches!(watch.update(), Err(TryRecvError::Disconnected)));
    assert!(matches!(watch.update(), Err(TryRecvError::Empty)));
}

#[test]
fn a_wait_between_two_reads_ends_no_earlier_and_loses_no_command() {
    let ctx = Arc::new(idle());
    let key = || Command::Input(Arc::downgrade(&ctx));
    let (sender, requests) = mpsc::sync_channel(4);
    for time in [Duration::ZERO, ACTIVE, ACTIVE + Duration::from_millis(4)] {
        let until = Instant::now() + time;
        assert!(matches!(
            wait(&requests, until),
            Err(RecvTimeoutError::Timeout)
        ));
        assert!(Instant::now() >= until);
        // It is there already, also when no time is left.
        sender.send(key()).unwrap();
        let far = Instant::now() + time;
        assert!(matches!(wait(&requests, far), Ok(Command::Input(_))));
    }
    // It comes during the wait, and the wait ends with it.
    for time in [ACTIVE, Duration::from_secs(60)] {
        let sender = sender.clone();
        let key = key();
        let writes = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(3));
            sender.send(key).unwrap();
        });
        let began = Instant::now();
        let mut came = wait(&requests, began + time);
        writes.join().unwrap();
        if came.is_err() {
            // The other thread was late. Nothing is lost.
            came = wait(&requests, Instant::now());
        }
        assert!(matches!(came, Ok(Command::Input(_))));
        assert!(began.elapsed() < Duration::from_secs(30));
    }
    drop(sender);
    for time in [Duration::ZERO, ACTIVE, Duration::from_secs(60)] {
        assert!(matches!(
            wait(&requests, Instant::now() + time),
            Err(RecvTimeoutError::Disconnected)
        ));
    }
}
