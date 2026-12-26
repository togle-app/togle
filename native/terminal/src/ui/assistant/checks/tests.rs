use super::*;
use togle_session::checks::{Item, TASK_CHANGED};

fn view() -> CheckView {
    CheckView {
        at: "original".into(),
        sender: None,
        frequency: Frequency::Hourly,
        next: None,
        note: String::new(),
        open: 2,
        queued: vec![],
        more: None,
        starting: false,
        items: (1..=2)
            .map(|task| Item {
                at: ItemRef {
                    task,
                    stamp: format!("task-{task}"),
                },
                text: format!("Task {task}"),
            })
            .collect(),
        folder: Some("Project".into()),
        workers: vec![Worker {
            key: "checked".into(),
            name: "Worker".into(),
            remaining: Some(82),
            automatic: true,
        }],
        reading_usage: false,
        meeting: false,
        automatic: None,
    }
}

#[test]
fn a_phrase_only_prefills_an_interval_and_never_schedules_a_write() {
    assert_eq!(checks_command("Work through my to-dos."), Some(None));
    assert_eq!(
        checks_command("Check my todos daily"),
        Some(Some(Frequency::Daily))
    );
    assert_eq!(checks_command("/checks off and start work"), None);
    let mut checks = Checks::default();
    checks.open(Some(Frequency::Off));
    assert!(matches!(checks.take_request(), Some(Request::Open)));
    checks.receive(view());
    assert!(checks.dirty() && checks.take_request().is_none());
    assert!(matches!(
        checks.draft.save(&view()),
        Ok(Request::Save {
            frequency: Frequency::Off,
            batch: None,
            ..
        })
    ));
    assert!(!checks.writing());
}

#[test]
fn selection_order_an_expired_worker_and_a_changed_task() {
    let mut form = Selection::default();
    let mut data = view();
    form.reconcile(&data);
    for i in [1, 0, 1, 1] {
        form.toggle(&data.items[i].at);
    }
    let Request::Save {
        batch: Some(batch), ..
    } = form.save(&data).unwrap()
    else {
        panic!()
    };
    assert_eq!(
        batch.items.iter().map(|item| item.task).collect::<Vec<_>>(),
        [1, 2]
    );
    data.workers[0].key = "other".into();
    form.reconcile(&data);
    assert!(form.worker(&data).is_none() && form.save(&data).is_err());
    data.items[1].at.stamp = "changed".into();
    assert_eq!(form.save(&data).unwrap_err(), TASK_CHANGED);
    assert!(form.reconcile(&data));
    assert_eq!(form.items.len(), 1);
}

#[test]
fn leaving_the_panel_cancels_an_unsent_start_and_never_replays_a_sent_one() {
    for in_flight in [false, true] {
        let mut checks = Checks::default();
        checks.open(None);
        checks.take_request();
        checks.receive(view());
        checks.draft.toggle(&view().items[1].at);
        checks.queued = Some(checks.draft.save(&view()).unwrap());
        assert!(checks.writing());
        if in_flight {
            assert!(matches!(checks.take_request(), Some(Request::Save { .. })));
        }
        checks.suspend();
        checks.receive(view());
        assert!(checks.view.is_none());
        assert!(matches!(checks.take_request(), Some(Request::Open)));
        checks.receive(view());
        assert!(checks.take_request().is_none() && !checks.writing());
    }
}

#[test]
fn a_change_waits_for_no_list_and_a_list_for_no_folder() {
    let mut checks = Checks::default();
    checks.open(None);
    checks.take_request();
    checks.receive(view());
    let save = checks.draft.save(&view()).unwrap();
    checks.queued = Some(Request::Open);
    checks.take_request();
    checks.hurry();
    assert!(checks.waits(), "nothing else has to go out");
    checks.queued = Some(save);
    checks.hurry();
    assert!(!checks.waits());
    assert!(matches!(checks.take_request(), Some(Request::Save { .. })));
    checks.hurry();
    assert!(checks.waits(), "a change that is out stays");

    let mut checks = Checks::default();
    checks.open(None);
    checks.take_request();
    checks.moved();
    // The list of the folder from before comes too late.
    assert!(!checks.waits());
    checks.receive(view());
    assert!(checks.view.is_none());
    assert!(matches!(checks.take_request(), Some(Request::Open)));
}

#[test]
fn all_pages_are_reviewed_together_or_discarded_on_interruption() {
    use togle_session::checks::Page;
    let mut checks = Checks::default();
    checks.open(None);
    checks.take_request();
    let mut first = view();
    first.more = Some(Page {
        index: 1,
        stamp: "list".into(),
    });
    let mut last = view();
    last.items[0].at.task = 3;
    last.items[1].at.task = 4;
    last.workers[0].key = "last".into();
    checks.receive(first.clone());
    assert!(checks.view.is_none() && checks.partial.is_some());
    assert!(matches!(checks.take_request(), Some(Request::More { .. })));
    checks.suspend();
    checks.receive(last.clone());
    assert!(checks.view.is_none() && checks.partial.is_none());
    assert!(matches!(checks.take_request(), Some(Request::Open)));
    checks.receive(first.clone());
    checks.take_request();
    checks.receive(last.clone());
    let complete = checks.view.as_ref().unwrap();
    assert_eq!(complete.items.len(), 4);
    assert_eq!(complete.workers.len(), 2);
    checks.draft.toggle(&complete.items[3].at);
    checks.draft.toggle(&complete.items[0].at);
    let Request::Save {
        batch: Some(batch), ..
    } = checks.draft.save(complete).unwrap()
    else {
        panic!()
    };
    assert_eq!(
        batch.items.iter().map(|row| row.task).collect::<Vec<_>>(),
        [4, 1]
    );
    checks.queued = Some(Request::Open);
    checks.take_request();
    checks.receive(first);
    checks.take_request();
    last.at = "changed".into();
    checks.receive(last);
    assert!(checks.view.is_none() && checks.partial.is_none() && checks.problem.is_some());
    assert!(checks.dirty());
}

#[test]
#[cfg(feature = "window")]
fn every_worker_fits_the_page_and_can_be_chosen_by_name() {
    use egui::{
        Pos2, RawInput, Rect,
        accesskit::{Action, ActionRequest},
        vec2,
    };
    for (density, width) in [(Density::Desktop, 300.), (Density::Touch, 280.)] {
        let ctx = egui::Context::default();
        crate::theme::register_fonts(&ctx);
        ctx.enable_accesskit();
        let mut initial = view();
        initial.workers = [
            "Project task fixture · Codex".into(),
            "Geni activity fixture · Claude Code".into(),
            "Review · Claude Code".into(),
            format!("{} · Codex", "Long profile ".repeat(6)),
        ]
        .into_iter()
        .enumerate()
        .map(|(n, name)| Worker {
            name,
            key: n.to_string(),
            automatic: false,
            remaining: None,
        })
        .collect();
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(width, 900.));
        let mut panel = Checks::default();
        panel.open(None);
        panel.take_request();
        panel.receive(initial.clone());
        panel.draft.toggle(&initial.items[0].at);
        let list = |nodes: &[(egui::accesskit::NodeId, egui::accesskit::Node)]| {
            let list = nodes.iter().find(|(_, node)| {
                let label = node.label().unwrap_or_default();
                label.starts_with("Run on: ") && node.supports_action(Action::Click)
            });
            list.expect("the list of workers").0
        };
        let mut draw = |target| {
            let mut input = RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            if let Some(target) = target {
                input
                    .events
                    .push(egui::Event::AccessKitActionRequest(ActionRequest {
                        target,
                        action: Action::Click,
                        data: None,
                    }));
            }
            let frame = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    panel.show(ui, density, "Computer", None);
                });
            });
            frame.platform_output.accesskit_update.unwrap().nodes
        };
        draw(None);
        let nodes = draw(None);
        draw(Some(list(&nodes)));
        draw(None);
        let nodes = draw(None);
        let mut target = None;
        for row in &initial.workers {
            let (id, node) = nodes
                .iter()
                .find(|(_, node)| node.label() == Some(&row.name))
                .expect("worker button");
            let bounds = node.bounds().unwrap();
            assert!(
                bounds.x0 >= 0. && bounds.x1 <= f64::from(width) && bounds.width() > 90.,
                "{density:?} {bounds:?}"
            );
            // A long name continues on the next line.
            assert!(bounds.height() >= 33.9, "{bounds:?}");
            if row.key == "2" {
                target = Some(*id);
            }
        }
        draw(Some(target.unwrap()));
        assert_eq!(panel.draft.worker.as_deref(), Some("2"));
    }
}

/// What goes to the computer is what the page showed at the press.
#[test]
fn a_press_changes_the_choice_and_only_the_last_one_sends_it() {
    let mut checks = Checks::default();
    checks.open(None);
    checks.take_request();
    checks.receive(view());
    let item = view().items[1].at.clone();
    assert_eq!(checks.press(Press::Every(Frequency::Daily)), None);
    checks.press(Press::Toggle(item.clone()));
    checks.press(Press::Agent("checked".into()));
    assert!(checks.dirty() && checks.take_request().is_none());
    assert_eq!(checks.press(Press::Folder), Some(Leads::Folder));

    // Another folder has other agents.
    checks.moved();
    assert!(matches!(checks.take_request(), Some(Request::Open)));
    checks.receive(view());
    let save = checks.draft.save(&view()).unwrap();
    checks.press(Press::Send(save));
    let Some(Request::Save {
        frequency: Frequency::Daily,
        batch: Some(batch),
        ..
    }) = checks.take_request()
    else {
        panic!("nothing went out")
    };
    assert_eq!(batch.items, [item]);

    assert_eq!(checks.press(Press::Tasks), Some(Leads::Tasks));
    assert!(!checks.shown());
}
