use super::*;
use togle_native_reach::{ProjectInbox, ProjectInboxAgent, ProjectInboxItem};
use togle_native_terminal::ui::group::Origin;
use togle_session::{DeviceInboxResult, InboxAccess, InboxCommand, InboxDiscussion};
use togle_session::{InboxRole, InboxTarget, InboxTurn, InboxUpdateRef};

fn report() -> ProjectInbox {
    let source = InboxTarget {
        job: 7,
        version: 3,
        update: None,
    };
    let target = InboxTarget {
        update: Some(InboxUpdateRef {
            job: 7,
            checked_at: 10,
            published_run: Some(9),
            index: 0,
            version: 1,
        }),
        ..source
    };
    let access = |target| InboxAccess {
        target,
        grant: "approved".into(),
    };
    ProjectInbox {
        checks: vec![],
        items: vec![ProjectInboxItem {
            checked_at: Some(10),
            title: "Review dates".into(),
            next: "Check the deadline".into(),
            urgent: true,
            handled: false,
            source: "Work".into(),
            access: Some(access(target)),
        }],
        agents: vec![ProjectInboxAgent {
            source: "Work".into(),
            access: access(source),
        }],
    }
}
fn answer() -> DeviceInboxResult {
    DeviceInboxResult::Discussion(InboxDiscussion {
        channel: "thread".into(),
        revision: "latest".into(),
        turns: vec![InboxTurn {
            role: InboxRole::Draft,
            text: "Private reply".into(),
            at: 10,
            run: Some(9),
        }],
        waiting: false,
        can_ask: true,
        task: None,
        notice: None,
    })
}

fn frame(
    ctx: &egui::Context,
    inbox: &mut Inbox,
    report: &ProjectInbox,
    events: Vec<egui::Event>,
) -> (egui::FullOutput, Option<Effect>) {
    render(ctx, inbox, report, events, true)
}

fn render(
    ctx: &egui::Context,
    inbox: &mut Inbox,
    report: &ProjectInbox,
    events: Vec<egui::Event>,
    ready: bool,
) -> (egui::FullOutput, Option<Effect>) {
    let mut effect = None;
    let output = ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(350.0, 710.0),
            )),
            events,
            ..Default::default()
        },
        |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                if let Some(next) = show(
                    inbox,
                    ui,
                    &InboxList::collect([(
                        Origin {
                            id: "desktop",
                            name: "Work",
                            preparation: false,
                        },
                        report,
                    )]),
                    ready,
                    true,
                ) {
                    effect = Some(next);
                }
            });
        },
    );
    (output, effect)
}

fn position(view: &egui::FullOutput, expected: &str) -> Option<egui::Pos2> {
    view.shapes.iter().find_map(|shape| {
        let egui::Shape::Text(text) = &shape.shape else {
            return None;
        };
        (text.galley.text() == expected).then(|| text.visual_bounding_rect().center())
    })
}

fn tap(ctx: &egui::Context, inbox: &mut Inbox, data: &ProjectInbox, label: &str) -> Option<Effect> {
    let pos = position(&frame(ctx, inbox, data, vec![]).0, label).expect("visible touch action");
    assert!(pos.x < 350.0 && pos.y < 710.0);
    let pointer = |pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    frame(
        ctx,
        inbox,
        data,
        vec![egui::Event::PointerMoved(pos), pointer(true)],
    );
    frame(ctx, inbox, data, vec![pointer(false)]).1
}

#[test]
fn an_empty_inbox_offers_setup_after_the_heading_without_an_unsolicited_write() {
    let ctx = egui::Context::default();
    theme::apply(&ctx);
    let mut inbox = Inbox::default();
    let mut data = report();
    data.items.clear();
    let label = "Set up email with Geni";
    assert!(position(&frame(&ctx, &mut inbox, &data, vec![]).0, label).is_none());
    data.agents.clear();
    let (output, effect) = frame(&ctx, &mut inbox, &data, vec![]);
    assert!(effect.is_none());
    assert!(position(&output, label).unwrap().y > position(&output, "Inbox").unwrap().y);
    assert!(matches!(
        tap(&ctx, &mut inbox, &data, label),
        Some(Effect::Setup(_))
    ));
}

#[test]
fn empty_mail_still_shows_a_failed_check_and_offers_an_editable_question() {
    use togle_session::{JobState, Service, group_reports::CheckStatus};
    let ctx = egui::Context::default();
    theme::apply(&ctx);
    let mut inbox = Inbox::default();
    let mut data = report();
    data.agents.clear();
    data.items.clear();
    data.checks.push(CheckStatus {
        source: "Email".into(),
        service: Service::Email,
        state: Some(JobState::Failed),
        enabled: false,
        checked_at: Some(100),
        next_at: None,
        partial: false,
    });
    assert!(data.valid());
    let label = "Check status · 1 issue";
    let (output, _) = frame(&ctx, &mut inbox, &data, vec![]);
    assert!(position(&output, "Set up email with Geni").is_none());
    assert!(tap(&ctx, &mut inbox, &data, label).is_none());
    for _ in 0..2 {
        frame(&ctx, &mut inbox, &data, vec![]);
    }
    let sheet = frame(&ctx, &mut inbox, &data, vec![]).0;
    assert!(position(&sheet, "Last check failed").is_some());
    let Some(Effect::Setup(suggestion)) = tap(&ctx, &mut inbox, &data, "Manage Email with Geni")
    else {
        panic!("Expected an editable prompt")
    };
    let mut draft = togle_native_terminal::ui::assistant::PromptDraft::default();
    assert!(setup::prefill(&mut draft, suggestion));
    assert_eq!(draft.text, "Manage my Email checks on Work");
    data.checks.clear();
    let (output, _) = frame(&ctx, &mut inbox, &data, vec![]);
    assert!(position(&output, label).is_none());
}

#[test]
fn a_phone_reviews_the_right_update_and_requests_an_explicit_private_draft() {
    let ctx = egui::Context::default();
    theme::apply(&ctx);
    let mut inbox = Inbox::default();
    let mut data = report();
    let initial = frame(&ctx, &mut inbox, &data, vec![]).0;
    for label in [
        "BACKGROUND AGENTS",
        "Work · Work",
        "1",
        "URGENT",
        "Review dates",
        "Check the deadline",
    ] {
        assert!(position(&initial, label).is_some(), "Missing {label}");
    }
    tap(&ctx, &mut inbox, &data, "Review dates");
    let Some(Effect::Message(host, request)) = frame(&ctx, &mut inbox, &data, vec![]).1 else {
        panic!("read request")
    };
    assert_eq!(host, "desktop");
    assert_eq!(request.access, data.items[0].access.clone().unwrap());
    assert!(matches!(request.command, InboxCommand::Read));
    assert!(!inbox.receive("another", request.clone(), answer()).unwrap());
    assert!(!inbox.has_response());
    inbox.receive("desktop", request.clone(), answer()).unwrap();
    let output = frame(&ctx, &mut inbox, &data, vec![]).0;
    assert!(position(&output, "Private reply").is_some());
    assert!(position(&output, "Create task").is_none());
    let Some(Effect::Message(_, draft)) = tap(&ctx, &mut inbox, &data, "Draft reply") else {
        panic!("request draft")
    };
    assert!(
        matches!(draft.command,InboxCommand::Ask{draft:true,ref revision,..} if revision=="latest")
    );
    assert_eq!(draft.access, request.access);
    data.items[0].access = None;
    data.agents.clear();
    let (output, effect) = frame(&ctx, &mut inbox, &data, vec![]);
    assert!(effect.is_none() && !inbox.has_response());
    assert!(position(&output, "Private reply").is_none());
    let output = frame(&ctx, &mut inbox, &data, vec![]).0;
    assert!(position(&output, "Check the deadline").is_some());
    assert!(position(&output, "Private reply").is_none());
    assert!(position(&output, "BACKGROUND AGENTS").is_none());
    assert!(tap(&ctx, &mut inbox, &data, "Review dates").is_none());
    assert!(inbox.selected().is_none());
    assert!(!inbox.receive("desktop", request, answer()).unwrap());
    assert!(!inbox.has_response());
}

#[test]
fn refreshing_while_pressing_an_update_cannot_open_a_different_thread() {
    for change in ["grant", "job", "revision", "revoked"] {
        let ctx = egui::Context::default();
        theme::apply(&ctx);
        let mut inbox = Inbox::default();
        let mut data = report();
        let pos = position(&frame(&ctx, &mut inbox, &data, vec![]).0, "Review dates").unwrap();
        let pointer = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(
            &ctx,
            &mut inbox,
            &data,
            vec![egui::Event::PointerMoved(pos), pointer(true)],
        );
        let access = data.items[0].access.as_mut().unwrap();
        match change {
            "grant" => access.grant = "replacement".into(),
            "job" => access.target.version += 1,
            "revision" => access.target.update.as_mut().unwrap().version += 1,
            _ => data.items[0].access = None,
        }
        assert!(
            frame(&ctx, &mut inbox, &data, vec![pointer(false)])
                .1
                .is_none()
        );
        assert!(inbox.selected().is_none(), "{change}");
        assert!(frame(&ctx, &mut inbox, &data, vec![]).1.is_none());
    }
}

#[test]
fn an_agent_tap_opens_only_the_exact_shared_source() {
    let ctx = egui::Context::default();
    theme::apply(&ctx);
    let mut inbox = Inbox::default();
    let mut data = report();
    data.agents[0].source = "Email · Project".into();
    tap(&ctx, &mut inbox, &data, "Email · Project · Work");
    let Some(Effect::Message(host, request)) = frame(&ctx, &mut inbox, &data, vec![]).1 else {
        panic!("read agent")
    };
    assert_eq!(host, "desktop");
    assert_eq!(request.access, data.agents[0].access);
    assert!(matches!(request.command, InboxCommand::Read));
}

#[test]
fn an_agent_lists_its_open_updates_and_opens_that_exact_thread() {
    let ctx = egui::Context::default();
    theme::apply(&ctx);
    let mut inbox = Inbox::default();
    let data = report();
    let agent = data.agents[0].access.clone();
    inbox.select("desktop", &agent);
    let read = DeviceInboxRequest {
        access: agent,
        command: InboxCommand::Read,
    };
    let DeviceInboxResult::Discussion(mut view) = answer() else {
        unreachable!()
    };
    view.turns = vec![InboxTurn {
        role: InboxRole::Update,
        text: "Review dates\nCheck the deadline".into(),
        at: 10,
        run: Some(9),
    }];
    let result = DeviceInboxResult::Discussion(view);
    inbox.receive("desktop", read, result).unwrap();
    for _ in 0..3 {
        frame(&ctx, &mut inbox, &data, vec![]);
    }
    let output = frame(&ctx, &mut inbox, &data, vec![]).0;
    for label in ["Work · Work", "Runs on Work", "1 update to review."] {
        assert!(position(&output, label).is_some(), "Missing {label}");
    }
    // The overview names the update once. Its actions belong to its thread.
    assert!(position(&output, "Check the deadline").is_none());
    assert!(position(&output, "Mark handled").is_none());
    assert!(tap(&ctx, &mut inbox, &data, "Review dates").is_none());
    let (host, access) = inbox.selected().expect("the update's own thread");
    assert_eq!(host, "desktop");
    assert_eq!(Some(access), data.items[0].access.as_ref());
    assert!(!inbox.has_response());
}

#[test]
fn a_tap_during_refresh_runs_once_on_the_same_revision_or_is_cancelled() {
    for case in ["steady", "changed", "failed", "reopened", "revoked"] {
        let ctx = egui::Context::default();
        theme::apply(&ctx);
        let mut inbox = Inbox::default();
        let mut data = report();
        let access = data.items[0].access.clone().unwrap();
        let read = DeviceInboxRequest {
            access: access.clone(),
            command: InboxCommand::Read,
        };
        inbox.select("desktop", &access);
        inbox.receive("desktop", read.clone(), answer()).unwrap();
        let pos = position(&frame(&ctx, &mut inbox, &data, vec![]).0, "Mark handled").unwrap();
        let pointer = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(
            &ctx,
            &mut inbox,
            &data,
            vec![egui::Event::PointerMoved(pos), pointer(true)],
        );
        assert!(
            render(&ctx, &mut inbox, &data, vec![pointer(false)], false)
                .1
                .is_none()
        );
        assert!(inbox.has_input());
        let mut update = answer();
        match case {
            "failed" => inbox.cancel_pending(),
            "changed" => {
                if let DeviceInboxResult::Discussion(view) = &mut update {
                    view.revision = "other".into()
                }
            }
            "reopened" => inbox.select("desktop", &access),
            "revoked" => data.items[0].access = None,
            _ => {}
        }
        inbox.receive("desktop", read, update).unwrap();
        let next = frame(&ctx, &mut inbox, &data, vec![]).1;
        if case == "steady" {
            let Some(Effect::Message(host, write)) = next else {
                panic!("missing tap")
            };
            assert_eq!(host, "desktop");
            assert_eq!(write.access, access);
            assert!(
                matches!(write.command,InboxCommand::SetHandled{handled:true, ref revision} if revision=="latest")
            );
        } else {
            assert!(next.is_none(), "{case}");
        }
        assert!(!inbox.has_input());
        assert!(frame(&ctx, &mut inbox, &data, vec![]).1.is_none());
    }
}

#[test]
fn another_grant_cannot_reuse_a_pending_response() {
    let data = report();
    let mut inbox = Inbox::default();
    let access = data.items[0].access.clone().unwrap();
    inbox.select(
        "desktop",
        &InboxAccess {
            grant: "new".into(),
            ..access.clone()
        },
    );
    let request = DeviceInboxRequest {
        access,
        command: InboxCommand::Read,
    };
    assert!(!inbox.receive("desktop", request, answer()).unwrap());
    assert!(!inbox.has_response());
}

#[test]
fn removing_a_source_cannot_replace_it_with_an_identical_update_from_a_sibling() {
    let ctx = egui::Context::default();
    theme::apply(&ctx);
    let mut inbox = Inbox::default();
    let data = report();
    let access = data.items[0].access.clone().unwrap();
    inbox.select("desktop", &access);
    let request = DeviceInboxRequest {
        access,
        command: InboxCommand::Read,
    };
    inbox.receive("desktop", request.clone(), answer()).unwrap();
    let other = Origin {
        id: "vps",
        name: "Same name",
        preparation: false,
    };
    let output = ctx.run(egui::RawInput::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            assert!(
                show(
                    &mut inbox,
                    ui,
                    &InboxList::collect([(other, &data)]),
                    true,
                    true
                )
                .is_none()
            );
        });
    });
    assert!(position(&output, "Private reply").is_none());
    assert!(!inbox.has_response() && inbox.selected().is_none());
    assert!(!inbox.receive("vps", request, answer()).unwrap());
}
