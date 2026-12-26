use super::{editor::Edit, view::Press, *};
use egui::vec2;
use togle_session::{
    Provider,
    goals::{GoalSession, GoalState},
};

fn view(at: &str, active: bool) -> GoalView {
    let sessions = (1..=4)
        .map(|session| GoalSession {
            target: GoalTarget {
                host: None,
                session,
                version: session.to_string(),
            },
            title: "Pricing page with a particularly long name".into(),
            project: "Project".into(),
            agent: Provider::Claude,
            state: GoalState::Idle,
            review: None,
            can_send: true,
        })
        .collect::<Vec<_>>();
    let linked = if active {
        vec![sessions[0].target.clone()]
    } else {
        vec![]
    };
    GoalView {
        at: at.into(),
        sender: None,
        sessions,
        linked,
        title: active.then(|| "Ship pricing page".into()),
        missing: 0,
        can_plan: true,
        computers: false,
        partial: false,
    }
}

#[test]
fn explicit_commands_only_and_no_deferred_save_after_leaving() {
    assert_eq!(goal_command("  /GoAl hello "), Some("hello"));
    assert_eq!(goal_command("My goal is Build this"), Some("Build this"));
    assert_eq!(goal_command("/goals"), None);
    assert_eq!(goal_command("Is my goal important?"), None);
    let mut panel = Goals::default();
    panel.configure(true);
    panel.open("Project");
    assert!(matches!(panel.take_request(false), Some(Request::View)));
    panel.receive(Reply::View {
        view: view("first", false),
    });
    assert!(panel.dirty());
    panel.queued = Some(Request::Save {
        at: "first".into(),
        title: "Title".into(),
        sources: vec![],
    });
    panel.plan_after_save = true;
    panel.interrupt();
    assert!(panel.dirty() && !panel.plan_after_save);
    assert!(panel.take_request(false).is_none());
    panel.close();
    assert!(!panel.dirty());
}

#[test]
fn planning_needs_a_successful_save_and_drafts_expire_when_the_goal_changes() {
    let mut panel = Goals::default();
    panel.configure(true);
    let save = Request::Save {
        at: "v0".into(),
        title: "Ship".into(),
        sources: view("new", true).linked,
    };
    panel.loading = Some(save.clone());
    panel.plan_after_save = true;
    panel.failed("Changed".into());
    assert!(panel.take_request(false).is_none());
    panel.loading = Some(save);
    panel.plan_after_save = true;
    panel.receive(Reply::View {
        view: view("v1", true),
    });
    assert_eq!(
        panel.take_request(false),
        Some(Request::Plan { at: "v1".into() })
    );
    panel.receive(Reply::Started { ticket: "a".into() });
    panel.checked = None;
    assert!(matches!(
        panel.take_request(true),
        Some(Request::Poll { .. })
    ));
    panel.receive(Reply::Planned {
        summary: "Summary".into(),
        drafts: vec![Handoff {
            target: view("v1", true).linked[0].clone(),
            text: "Review".into(),
        }],
    });
    assert_eq!(panel.plan.as_ref().unwrap().suggestions.len(), 1);
    panel.checked = None;
    assert_eq!(panel.take_request(true), Some(Request::View));
    panel.receive(Reply::View {
        view: view("v2", true),
    });
    assert!(panel.plan.is_none());
    panel.configure(false);
    assert!(panel.view.is_none() && !panel.dirty() && !panel.shown());
}

#[test]
fn sessions_are_opened_only_after_a_matching_reply_while_visible() {
    let mut panel = Goals::default();
    panel.configure(true);
    let source = view("1", true);
    let target = source.sessions[0].target.clone();
    let opening = |at: &str| Request::Open {
        target: target.clone(),
        at: Some(at.into()),
    };
    let result = || Reply::Located {
        target: target.clone(),
        terminal: true,
        process: Some(98),
    };
    let ask = |panel: &mut Goals| {
        panel.view = Some(source.clone());
        panel.list_sessions();
        panel.queued = Some(opening("1"));
        assert_eq!(panel.take_request(false), Some(opening("1")));
    };
    ask(&mut panel);
    assert!(panel.take_location().is_none());
    panel.receive(result());
    assert_eq!(
        panel.take_location(),
        Some(SessionLocation {
            host: None,
            session: target.session,
            terminal: true,
            process: Some(98)
        })
    );
    assert!(panel.take_location().is_none() && !panel.shown());

    ask(&mut panel);
    panel.close();
    panel.receive(result());
    assert!(panel.take_location().is_none());

    ask(&mut panel);
    panel.interrupt();
    panel.receive(result());
    assert!(panel.take_location().is_none());

    ask(&mut panel);
    let mut stale = target.clone();
    stale.version.push('2');
    panel.receive(Reply::Located {
        target: stale,
        terminal: true,
        process: Some(12),
    });
    assert!(panel.take_location().is_none());

    // The list on the screen is another one by now.
    panel.queued = Some(opening("1"));
    panel.view = Some(view("2", true));
    assert!(panel.take_request(true).is_none() && panel.problem.is_some());
    panel.queued = Some(opening("2"));
    assert!(matches!(
        panel.take_request(true),
        Some(Request::Open { .. })
    ));
    panel.receive(result());
    assert_eq!(panel.take_location().unwrap().session, target.session);
}

#[test]
fn a_remote_open_survives_a_poll_and_cannot_be_redirected_to_a_local_twin() {
    let mut source = view("same", true);
    let local = source.sessions[0].clone();
    let mut remote = local.clone();
    remote.target.host = Some("other".into());
    remote.state = GoalState::Waiting;
    remote.can_send = false;
    let target = remote.target.clone();
    source.linked.push(target.clone());
    source.sessions.insert(0, remote);
    assert_eq!(source.blocker().unwrap().target, target);
    let pending = || {
        let mut panel = Goals {
            available: true,
            view: Some(source.clone()),
            screen: Screen::Sessions,
            queued: Some(Request::Open {
                target: target.clone(),
                at: Some(source.at.clone()),
            }),
            ..Default::default()
        };
        assert!(matches!(
            panel.take_request(true),
            Some(Request::Open { .. })
        ));
        let ticket = "d0".repeat(16);
        panel.receive(Reply::Checking {
            ticket: ticket.clone(),
        });
        assert!(panel.take_request(true).is_none());
        panel.checked = None;
        assert_eq!(panel.take_request(false), Some(Request::Resolve { ticket }));
        assert!(panel.take_request(true).is_none());
        panel
    };
    let result = || Reply::Located {
        target: target.clone(),
        terminal: true,
        process: None,
    };
    let mut panel = pending();
    panel.receive(Reply::Located {
        target: local.target.clone(),
        terminal: true,
        process: Some(77),
    });
    assert!(panel.take_location().is_none() && panel.problem.is_some());
    let mut panel = pending();
    panel.close();
    panel.receive(result());
    assert!(panel.take_location().is_none());
    let mut panel = pending();
    panel.interrupt();
    panel.receive(result());
    assert!(panel.take_location().is_none());
    let mut panel = pending();
    panel.receive(result());
    let link = panel.take_location().unwrap();
    assert_eq!(link.host.as_deref(), Some("other"));
    assert_eq!(link.session, local.target.session);
    assert!(link.terminal && link.process.is_none());
}

fn changed_draft() -> (Goals, GoalView, Request) {
    let mut current = view("goal", true);
    current.linked.push(current.sessions[1].target.clone());
    let target = current.linked[0].clone();
    let text = "Investigate the failing test".to_string();
    let ticket = "review".to_string();
    let plan = Plan {
        ticket: ticket.clone(),
        summary: Some("Check the results".into()),
        suggestions: vec![
            Proposal {
                original: "Check the tests".into(),
                draft: Handoff {
                    target: target.clone(),
                    text: text.clone(),
                },
            },
            Proposal {
                original: "Another suggestion".into(),
                draft: Handoff {
                    target: current.linked[1].clone(),
                    text: "Another suggestion".into(),
                },
            },
        ],
        sent: vec![],
    };
    let send = Request::Send {
        ticket,
        at: current.at.clone(),
        target,
        text,
    };
    let panel = Goals {
        screen: Screen::Plan,
        available: true,
        view: Some(current.clone()),
        plan: Some(plan),
        ..Default::default()
    };
    (panel, current, send)
}

#[test]
fn reordered_blockers_leave_edited_proposals_bound_to_the_same_session() {
    let (mut panel, mut current, send) = changed_draft();
    assert_eq!(panel.take_request(true), Some(Request::View));
    panel.queued = Some(send.clone());
    current.linked.reverse();
    current.sessions[1].state = GoalState::Waiting;
    current.sessions.swap(0, 1);
    panel.receive(Reply::View { view: current });
    assert!(panel.recovered.is_empty());
    assert_eq!(panel.take_request(false), Some(send));
    panel.interrupt();
    assert!(panel.plan.is_none());
    assert_eq!(panel.recovered, ["Investigate the failing test"]);
    assert!(panel.take_request(false).is_none());
}

#[test]
fn a_different_master_or_goal_cancels_a_send_queued_during_refresh() {
    for change_goal in [false, true] {
        let (mut panel, mut current, send) = changed_draft();
        assert_eq!(panel.take_request(true), Some(Request::View));
        panel.queued = Some(send);
        if change_goal {
            current = view("another", false);
        } else {
            current.sessions[0].target.version = "new pid".into();
            current.linked[0] = current.sessions[0].target.clone();
        }
        panel.receive(Reply::View { view: current });
        assert!(panel.plan.is_none() && panel.take_request(false).is_none());
        assert_eq!(panel.recovered, ["Investigate the failing test"]);
        assert!(panel.reload_reason().unwrap().contains("unsent"));
        panel.close();
        assert!(panel.review_blocked());
        panel.start_plan();
        assert!(panel.take_request(false).is_none());
        panel.configure(false);
        assert!(panel.recovered.is_empty() && !panel.dirty());
    }
}

#[test]
fn new_turn_or_lost_write_access_requires_another_review() {
    let (mut panel, mut current, send) = changed_draft();
    assert_eq!(panel.take_request(true), Some(Request::View));
    panel.queued = Some(send);
    current.sessions[0].can_send = false;
    current.sessions[0].state = GoalState::Working;
    panel.receive(Reply::View { view: current });
    assert!(panel.take_request(false).is_none());
    assert!(panel.plan.as_ref().unwrap().dirty());
    assert!(panel.recovered.is_empty());
}

#[test]
#[cfg(feature = "window")]
fn failed_refresh_hides_edits_until_the_same_scope_can_read_again() {
    let ctx = egui::Context::default();
    crate::theme::register_fonts(&ctx);
    ctx.enable_accesskit();
    let inspect = |panel: &mut Goals| {
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    vec2(335., 680.),
                )),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    if panel.shown() {
                        panel.show(ui, ("Geni", "Computer"));
                    }
                });
            },
        );
        output
            .platform_output
            .accesskit_update
            .unwrap()
            .nodes
            .into_iter()
            .filter_map(|(_, node)| node.label().or_else(|| node.value()).map(str::to_owned))
            .collect::<Vec<_>>()
    };
    let (mut panel, current, _) = changed_draft();
    assert_eq!(panel.take_request(true), Some(Request::View));
    panel.failed("Unavailable".into());
    let hidden = inspect(&mut panel);
    assert!(hidden.iter().all(|label| !label.contains("failing test")
        && label != "Copy edit"
        && label != "Send to agent"));
    assert!(hidden.iter().any(|label| label == "Discard edits"));
    panel.close();
    assert!(inspect(&mut panel).is_empty() && panel.dirty());
    assert_eq!(panel.take_request(true), Some(Request::View));
    panel.receive(Reply::View { view: current });
    panel.screen = Screen::Plan;
    let visible = inspect(&mut panel);
    assert!(visible.iter().any(|label| label == "Copy edit"));
    assert!(visible.iter().any(|label| label.contains("failing test")));
    assert!(!visible.iter().any(|label| label == "Send to agent"));
}

/// Only a press on the message sends it, with the words on the screen.
#[test]
fn a_message_goes_out_as_it_stands_and_can_be_reset() {
    let ctx = egui::Context::default();
    let (mut panel, current, send) = changed_draft();
    let target = current.linked[0].clone();
    panel.press(&ctx, Press::Message(target.clone()));
    assert_eq!(panel.queued.take(), Some(send));

    panel.press(&ctx, Press::Reset(target.clone()));
    assert!(!panel.plan.as_ref().unwrap().dirty());
    let plan = panel.plan.as_mut().unwrap();
    plan.suggestions[0].draft.text = " ".into();
    panel.press(&ctx, Press::Message(target.clone()));
    assert!(panel.queued.is_none(), "it says nothing");

    panel.press(&ctx, Press::Reset(target.clone()));
    panel.view.as_mut().unwrap().sessions[0].can_send = false;
    panel.press(&ctx, Press::Message(target));
    assert!(panel.queued.is_none(), "the agent takes no message now");
}

/// The update keeps a goal that someone saved. It goes only after a second
/// yes.
#[test]
fn a_saved_goal_stays_until_someone_clears_it_twice() {
    let ctx = egui::Context::default();
    let mut panel = Goals::default();
    panel.configure(true);
    panel.receive_view(view("v1", true));
    let steps = panel.summary(true).unwrap();
    assert_eq!(steps.title, Some("Ship pricing page"));
    let mut steps = steps.steps.into_iter();
    let edit = steps.find(|(words, _)| words == "Edit goal");
    panel.step(edit.expect("the goal can be edited").1);
    assert!(panel.shown() && !panel.dirty());
    panel.receive_view(view("v1", true));

    // Its sessions are those that someone linked before.
    let current = view("v1", true);
    let second = current.sessions[1].target.clone();
    panel.press(&ctx, Press::Edit(Edit::Toggle(second.clone())));
    let chosen = panel.editor.as_ref().unwrap().chosen(&current);
    assert_eq!(chosen, [current.linked[0].clone(), second.clone()]);
    assert!(panel.dirty());
    panel.press(&ctx, Press::Edit(Edit::Toggle(second)));
    assert!(!panel.dirty());

    panel.press(&ctx, Press::Edit(Edit::Ask(true)));
    assert!(panel.queued.is_none() && !panel.writing());
    let at = "v1".to_owned();
    panel.press(&ctx, Press::Send(Request::Clear { at }, false));
    assert!(matches!(
        panel.take_request(false),
        Some(Request::Clear { .. })
    ));
}

#[test]
fn narrow_pages_keep_the_selection_and_review_inside_the_panel() {
    for size in [vec2(320., 208.), vec2(411., 655.), vec2(358., 580.)] {
        let ctx = egui::Context::default();
        crate::theme::register_fonts(&ctx);
        let (mut panel, current, _) = changed_draft();
        panel.close();
        panel.open("");
        panel.receive_view(GoalView {
            computers: true,
            partial: true,
            ..current
        });
        assert!(panel.editor.is_some() && panel.plan.is_some());
        let place = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
        for screen in [Screen::Edit, Screen::Sessions, Screen::Plan, Screen::Home] {
            panel.screen = screen;
            for _ in 0..3 {
                let input = egui::RawInput {
                    screen_rect: Some(place),
                    ..Default::default()
                };
                let _ = ctx.run(input, |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        if panel.shown() {
                            panel.show(ui, ("Geni", "Office computer"));
                        }
                        assert!(
                            ui.min_rect().right() <= place.right() + 1.,
                            "{size:?} {:?}",
                            ui.min_rect()
                        );
                    });
                });
            }
        }
    }
}

impl Goals {
    /// The computer answers a question about the goal.
    fn receive_view(&mut self, view: GoalView) {
        self.queued = None;
        self.loading = Some(Request::View);
        self.receive(Reply::View { view });
    }
}
