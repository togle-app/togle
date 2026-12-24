use super::*;
use crate::chat::{
    ChatPanel,
    tests::{session, working},
};
use togle_session::{ChatRequest, Prompt};

struct Fixture {
    ctx: Context,
    reader: Reader,
    start: Receiver<()>,
    done: SyncSender<(Instant, Snapshot)>,
}

impl Fixture {
    fn new() -> Self {
        let mut reader = Reader::default();
        reader.select(Path::new("fixture"), 0, &session());
        let (start, requests) = sync_channel(1);
        let (results, done) = sync_channel(1);
        reader.worker = Some(Worker { start, done });
        Self {
            ctx: Context::default(),
            reader,
            start: requests,
            done: results,
        }
    }

    fn poll(&mut self, draft: u64) -> Option<Snapshot> {
        self.reader.poll(&self.ctx, draft)
    }
}

#[test]
fn terminal_reads_suppress_identical_results_but_keep_approvals_and_usage_current() {
    let view = working(vec![]);
    let mut approval = view.clone();
    approval.pending.push(ChatRequest {
        id: 1,
        prompt: Prompt::Command {
            command: "echo fixture".into(),
            folder: "fixture".into(),
            approve: true,
            deny: true,
            details: Default::default(),
        },
    });
    assert_ne!(terminal_state(&view), terminal_state(&approval));
    let mut usage = view.clone();
    usage.usage.session_tokens = Some(100);
    assert_ne!(terminal_state(&view), terminal_state(&usage));
    let mut stopped = view.clone();
    stopped.working = false;
    assert_ne!(terminal_state(&view), terminal_state(&stopped));
    let mut views = [view.clone(), view, approval].into_iter();
    let (ask, requests) = sync_channel(1);
    ask.send(()).unwrap();
    let mut pending = Vec::new();
    read(
        true,
        requests,
        || Ok(views.next().unwrap()),
        |snapshot| {
            pending.push(snapshot.unwrap().pending.len());
            if pending.len() == 1 {
                ask.send(()).unwrap();
                true
            } else {
                false
            }
        },
    );
    assert_eq!(pending, [0, 1]);
}

#[test]
fn a_terminal_watch_has_no_repaint_timer_and_switching_to_chat_cancels_it() {
    let mut fixture = Fixture::new();
    for _ in 0..3 {
        let _ = fixture.ctx.run(Default::default(), |_| {});
    }
    fixture.reader.terminal = true;
    assert!(fixture.poll(1).is_none());
    fixture.start.try_recv().unwrap();
    assert!(!fixture.ctx.has_requested_repaint());
    fixture.reader.terminal(false);
    assert!(
        fixture
            .done
            .send((Instant::now(), Ok(working(vec![]))))
            .is_err()
    );
    assert!(fixture.reader.waiting.is_none());
    assert!(fixture.reader.updated.is_none());
}

#[test]
fn a_slow_read_never_queues_more_work_and_an_action_discards_the_result() {
    let mut fixture = Fixture::new();
    assert!(fixture.poll(4).is_none());
    fixture.start.try_recv().unwrap();
    fixture.reader.invalidate();
    for _ in 0..100 {
        assert!(fixture.poll(4).is_none());
    }
    assert!(fixture.start.try_recv().is_err());
    fixture
        .done
        .send((Instant::now(), Ok(working(vec![]))))
        .unwrap();
    assert!(fixture.poll(4).is_none());
    fixture.start.try_recv().unwrap();
    fixture
        .done
        .send((Instant::now(), Ok(working(vec![]))))
        .unwrap();
    assert!(fixture.poll(4).unwrap().unwrap().working);
    assert!(fixture.start.try_recv().is_err());
}

#[test]
fn older_responses_cannot_replace_a_draft_saved_during_a_read() {
    for version in [5, 6] {
        let mut fixture = Fixture::new();
        assert!(fixture.poll(5).is_none());
        let mut view = working(vec![]);
        view.draft.version = version;
        fixture.done.send((Instant::now(), Ok(view))).unwrap();
        assert_eq!(fixture.poll(6).is_some(), version == 6);
    }
}

#[test]
fn a_tab_reopened_after_the_reply_expired_requests_fresh_controls() {
    let mut fixture = Fixture::new();
    fixture.poll(1);
    fixture.start.try_recv().unwrap();
    let previous = Instant::now() - Duration::from_secs(3);
    fixture.done.send((previous, Ok(working(vec![])))).unwrap();
    assert!(fixture.poll(1).is_none());
    fixture.start.try_recv().unwrap();
}

#[test]
fn a_late_response_cannot_cross_a_process_connection_profile_or_chat_switch() {
    for index in 0..6 {
        let mut fixture = Fixture::new();
        fixture.poll(1);
        let mut next = session();
        let mut endpoint = Path::new("fixture");
        let mut generation = 0;
        let change = match index {
            0 => {
                next.id += 1;
                Change::Different
            }
            1 => {
                endpoint = Path::new("other");
                Change::Different
            }
            2 => {
                generation += 1;
                Change::Reconnected
            }
            3 => {
                next.pid += 1;
                Change::Reconnected
            }
            4 => {
                next.cli.as_mut().unwrap().id = "other".into();
                Change::Different
            }
            _ => {
                next.ended = true;
                Change::Reconnected
            }
        };
        assert_eq!(fixture.reader.select(endpoint, generation, &next), change);
        assert!(
            fixture
                .done
                .send((Instant::now(), Ok(working(vec![]))))
                .is_err()
        );
        assert!(fixture.reader.waiting.is_none());
    }
}

#[test]
fn status_or_label_changes_do_not_reset_a_read() {
    let mut fixture = Fixture::new();
    fixture.poll(1);
    let mut next = session();
    next.working = true;
    next.label = Some("Updated title".into());
    next.cli.as_mut().unwrap().name = "Renamed profile".into();
    assert_eq!(
        fixture.reader.select(Path::new("fixture"), 0, &next),
        Change::Same
    );
    fixture
        .done
        .send((Instant::now(), Ok(working(vec![]))))
        .unwrap();
    assert!(fixture.poll(1).unwrap().is_ok());
}

#[test]
fn a_retry_keeps_conflicted_input_and_answers_only_while_their_request_exists() {
    let mut panel = ChatPanel::default();
    panel.draft.text = "unsaved".into();
    panel.draft.conflict = true;
    panel.requests.write(17, "answer", "yes");
    let pending = ChatRequest {
        id: 17,
        prompt: Prompt::Command {
            command: "echo fixture".into(),
            folder: "project".into(),
            approve: true,
            deny: true,
            details: Default::default(),
        },
    };
    let mut view = working(vec![pending]);
    view.draft.text = "previous".into();
    panel.snapshot(Ok(view.clone()));
    panel.snapshot(Err(()));
    assert!(panel.view.as_ref().unwrap().pending.is_empty());
    assert!(panel.view.as_ref().unwrap().disconnected);
    panel.snapshot(Ok(view));
    assert!(panel.error.is_none());
    assert_eq!(panel.draft.text, "unsaved");
    assert_eq!(panel.requests.written(17, "answer"), Some("yes"));
    panel.snapshot(Ok(working(vec![])));
    assert!(panel.requests.written(17, "answer").is_none());
}

#[test]
fn opening_a_geni_review_waits_for_new_requests_before_declaring_it_expired() {
    use crate::chat::Reveal;
    let mut panel = ChatPanel::default();
    panel.snapshot(Ok(working(vec![])));
    panel.review(14);
    assert_eq!(panel.requests.reveal(&[]), Reveal::Nothing);
    panel.snapshot(Err(()));
    assert_eq!(panel.requests.reveal(&[]), Reveal::Nothing);
    let pending = ChatRequest {
        id: 14,
        prompt: Prompt::Command {
            command: "echo fixture".into(),
            folder: "project".into(),
            approve: true,
            deny: true,
            details: Default::default(),
        },
    };
    panel.snapshot(Ok(working(vec![pending])));
    assert_eq!(
        panel.requests.reveal(&panel.view.as_ref().unwrap().pending),
        Reveal::Scroll(14)
    );
}
