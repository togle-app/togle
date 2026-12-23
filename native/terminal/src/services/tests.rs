use super::{review::show_inbox_item, *};
use std::path::PathBuf;
use togle_session::{Repeat, Schedule};

fn source(id: u64, service: Service) -> ScheduledJob {
    ScheduledJob {
        id,
        version: 1,
        schedule: Schedule {
            title: service.label().into(),
            instructions: String::new(),
            profile: "fixture".into(),
            folder: PathBuf::from("fixture"),
            first_day: "2026-12-21".into(),
            time: "09:00".into(),
            timezone: "UTC".into(),
            repeat: Repeat::Weekdays,
            service: Some(service),
            meeting: None,
        },
        enabled: true,
        enable_on_success: false,
        next_at: None,
        latest: None,
    }
}

fn report(job: u64, run: u64, at: i64, title: &str) -> CachedReport {
    CachedReport {
        run: Some((run, JobState::Finished)),
        published_run: Some(run),
        fetched: Instant::now(),
        report: Some(ServiceReport {
            job,
            updated_at: at,
            published_run: Some(run),
            rows: ServiceRows::Inbox {
                items: vec![InboxItem {
                    title: title.into(),
                    sender: None,
                    due: None,
                    urgent: false,
                    next: "Review the result.".into(),
                    draft: None,
                    thread: None,
                    handled: false,
                    state_version: 0,
                }],
            },
        }),
    }
}

#[test]
fn inbox_copy_keeps_the_update_and_its_private_draft_separate() {
    let mut report = report(3, 7, 120, "Email update").report.unwrap();
    let ServiceRows::Inbox { items } = &mut report.rows else {
        panic!("expected Inbox fixture");
    };
    let item = &mut items[0];
    item.draft = Some("Private draft text.".into());
    let update = InboxUpdate {
        job: 3,
        checked_at: 120,
        published_run: Some(7),
        index: 0,
    };
    let ctx = egui::Context::default();
    theme::apply_desktop(&ctx);
    ctx.style_mut(|style| style.animation_time = 0.0);
    let draw = |events| {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(480.0, 480.0),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| show_inbox_item(ui, update, item));
            },
        )
    };
    let find = |output: &egui::FullOutput, label| {
        output.shapes.iter().find_map(|shape| {
            let egui::Shape::Text(text) = &shape.shape else {
                return None;
            };
            (text.galley.text() == label).then(|| text.visual_bounding_rect().center())
        })
    };
    let click = |label| {
        let pos = find(&draw(Vec::new()), label).expect("visible copy control");
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        draw(vec![egui::Event::PointerMoved(pos), button(true)]);
        draw(vec![button(false)])
    };
    let copied = |output: egui::FullOutput| {
        output
            .platform_output
            .commands
            .into_iter()
            .filter_map(|command| match command {
                egui::OutputCommand::CopyText(text) => Some(text),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert!(find(&draw(Vec::new()), "Copy draft").is_none());
    assert_eq!(copied(click("Copy update")), ["Review the result."]);
    assert!(copied(click("Private draft")).is_empty());
    assert_eq!(copied(click("Copy draft")), ["Private draft text."]);
}

#[test]
fn inbox_opens_a_report_update_without_retargeting_it_after_refresh() {
    let mut inbox = InboxView::default();
    let email = source(3, Service::Email);
    let slack = source(4, Service::Slack);
    let sources = [&email, &slack];
    assert!(!inbox_source(&source(5, Service::Calendar)));
    assert!(inbox_source(&source(6, Service::Github)));
    inbox
        .reports
        .insert(email.id, report(email.id, 6, 120, "Email update"));
    inbox
        .reports
        .insert(slack.id, report(slack.id, 7, 180, "Slack update"));
    let first = inbox.updates(&sources)[0].1;
    assert_eq!(first.job, slack.id);
    let ctx = egui::Context::default();
    theme::apply_desktop(&ctx);
    let draw = |events| {
        let mut navigation = None;
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(310.0, 480.0),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    navigation = inbox.feed(
                        ui,
                        &sources,
                        None,
                        chrono_tz::UTC,
                        false,
                        &Default::default(),
                    );
                });
            },
        );
        (output, navigation)
    };
    let position = draw(Vec::new())
        .0
        .shapes
        .iter()
        .find_map(|shape| {
            let egui::Shape::Text(text) = &shape.shape else {
                return None;
            };
            (text.galley.text() == "Slack update").then(|| text.visual_bounding_rect().center())
        })
        .expect("visible Slack update");
    let pointer = |pressed| egui::Event::PointerButton {
        pos: position,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    draw(vec![egui::Event::PointerMoved(position), pointer(true)]);
    assert!(
        matches!(draw(vec![pointer(false)]).1, Some(InboxNavigation::Update(update)) if update == first)
    );

    inbox
        .reports
        .insert(slack.id, report(slack.id, 8, 180, "Replacement"));
    assert!(inbox.item(first).is_none());
    assert_eq!(inbox.updates(&sources)[0].2.title, "Replacement");
}

fn known(jobs: Vec<ScheduledJob>) -> ScheduledJobs {
    serde_json::from_value(serde_json::json!({
        "jobs": jobs, "today": "2026-12-21", "timezone": "UTC",
        "calendar_disconnect": true, "schedule_removal": true, "agent_removal": true
    }))
    .unwrap()
}

#[test]
fn a_removed_agent_leaves_no_page_no_updates_and_no_badge() {
    let mut panel = ServicePanel {
        jobs: Some(known(vec![
            source(3, Service::Email),
            source(4, Service::Slack),
            source(5, Service::Calendar),
        ])),
        selected: Some(3),
        unread: Some((Instant::now(), 2)),
        ..Default::default()
    };
    for (job, run, title) in [(3, 6, "Email update"), (4, 7, "Slack update")] {
        let report = report(job, run, 120, title);
        panel.inbox.reports.insert(job, report);
    }
    let open = |panel: &ServicePanel, job: u64| {
        let job = source(job, Service::Email);
        panel.inbox.updates(&[&job]).first().map(|row| row.1)
    };
    panel.inbox.selected_update = open(&panel, 3);
    panel.inbox.review_on_narrow = true;
    // Another agent goes, and the open one stays.
    panel.removed(5);
    assert_eq!(panel.selected, Some(3));
    assert!(panel.inbox.selected_update.is_some() && panel.inbox.review_on_narrow);
    panel.removed(3);
    assert_eq!(panel.selected, None);
    assert!(panel.inbox.selected_update.is_none() && !panel.inbox.review_on_narrow);
    assert!(open(&panel, 3).is_none() && open(&panel, 4).is_some());
    assert!(panel.unread.is_none(), "the badge still counts its updates");
    // The other page removed the last one.
    panel.selected = Some(4);
    panel.jobs = Some(known(Vec::new()));
    panel.forget_removed();
    assert_eq!(panel.selected, None);
    assert!(panel.inbox.reports.is_empty());
}
