use super::*;
use togle_session::teams::Goal;

const BRIEF: &str = "Create a team to improve rendering. Designer leads. Reviewer reviews. App implements Teams. Delivery handles backend tests. Mobile handles rendering.";

fn example() -> (Editor, Setup) {
    let mut editor = Editor::default();
    editor.new_team(1);
    let setup = Setup {
        candidates: ["Designer", "Reviewer", "App", "Delivery", "Mobile"]
            .iter()
            .enumerate()
            .map(|(i, title)| Candidate {
                address: None,
                session: i as u64 + 1,
                title: title.to_string(),
                account: Some("Work".into()),
                provider: togle_session::Provider::Codex,
                running: true,
                tools: true,
                attached: true,
                enabled: true,
            })
            .collect(),
        ..Default::default()
    };
    editor.brief = BRIEF.into();
    editor.plan(&setup.candidates);
    editor.reviewing = true;
    (editor, setup)
}

fn acknowledge(e: &mut Editor, setup: &mut Setup, start: bool) {
    let Some(Request::SaveTeam {
        mut team,
        automatic: false,
    }) = e.save(setup, 1, start)
    else {
        panic!("expected one save")
    };
    assert!(e.save(setup, 1, start).is_none());
    assert!(e.send(setup, 1).is_none());
    assert_eq!(team.members.len(), 5);
    assert_eq!(team.members[4].role, "Performance");
    assert_eq!(team.members[1].level, 0);
    team.revision += 1;
    setup.teams.push(team);
}

#[test]
fn start_requires_one_explicit_action_and_a_matching_save() {
    let (mut editor, mut setup) = example();
    acknowledge(&mut editor, &mut setup, true);
    let Some(Request::StartGoal {
        team,
        revision,
        id,
        text,
    }) = editor.refreshed(&setup, 1, false)
    else {
        panic!("start after save")
    };
    assert_eq!(revision, 1);
    assert_eq!(id, editor.operation);
    assert_eq!(text, "improve rendering.");
    assert_eq!(editor.goal, text);
    assert!(editor.refreshed(&setup, 1, false).is_none());
    // If the response was lost a deliberate retry still has the same id.
    let Some(Request::StartGoal { id: retry, .. }) = editor.send(&setup, 1) else {
        panic!("retry")
    };
    assert_eq!(id, retry);
    setup.goals.push(Goal {
        sent_at: None,
        channel: Default::default(),
        summary: None,
        activity: vec![],
        id: id.clone(),
        team,
        revision,
        text,
        stage: Stage::Pending,
    });
    assert!(editor.refreshed(&setup, 1, false).is_none());
    assert!(editor.goal.is_empty());
    assert_ne!(editor.operation, id);
    editor.goal = "Another request".into();
    assert!(editor.send(&setup, 1).is_none());
    assert!(editor.save(&setup, 1, false).is_none());
    assert!(editor.refreshed(&setup, 1, false).is_none());
    assert_eq!(editor.goal, "Another request");
}

#[test]
fn save_only_and_uncertain_or_changed_reviews_never_start_later() {
    for case in [
        "only",
        "missing",
        "error",
        "identity",
        "profile",
        "roster",
        "stopped",
        "different",
        "edited",
        "other session",
        "address",
    ] {
        let (mut e, mut setup) = example();
        acknowledge(&mut e, &mut setup, case != "only");
        let original = setup.clone();
        match case {
            "missing" => setup.teams.clear(),
            "identity" => setup.candidates[4].session = 99,
            "profile" => setup.candidates[4].account = Some("Another".into()),
            "roster" => setup.teams[0].members[4].level = 0,
            "stopped" => setup.candidates[0].running = false,
            "different" => setup.teams[0].revision = 2,
            "edited" => e.goal.push_str(" Updated."),
            "address" => setup.candidates[2].address = Some("elsewhere".into()),
            _ => {}
        }
        let draft = e.goal.clone();
        assert!(
            e.refreshed(
                &setup,
                if case == "other session" { 10 } else { 1 },
                case == "error"
            )
            .is_none(),
            "{case}"
        );
        assert!(e.refreshed(&original, 1, false).is_none(), "{case}");
        assert_eq!(e.goal, draft, "{case}");
        assert!(e.saving.is_none(), "{case}");
    }
}

#[test]
fn changed_brief_replaces_old_suggestions_and_keeps_explicit_edits() {
    let (mut e, setup) = example();
    e.brief = "Create a team to fix checkout. Designer leads. App implements the fix.".into();
    e.plan(&setup.candidates);
    assert_eq!(e.goal, "fix checkout.");
    assert_eq!(e.team.name, "fix checkout");
    assert_eq!(e.team.members.len(), 2);
    e.team.members[1].role = "Engineer".into();
    e.plan(&setup.candidates);
    assert_eq!(e.team.members[1].role, "Engineer");
    e.goal = "Keep this draft".into();
    e.team.name = "My team".into();
    e.brief = "Create a team to check tests. Unknown leads.".into();
    e.plan(&setup.candidates);
    assert_eq!(e.goal, "Keep this draft");
    assert_eq!(e.team.name, "My team");
    assert!(e.team.members.is_empty());
    assert!(e.save(&setup, 1, true).is_none());
}

#[test]
fn ambiguity_and_same_roster_do_not_create_a_second_team() {
    let (mut e, mut setup) = example();
    setup.teams.push(Team {
        id: "other".into(),
        ..e.team.clone()
    });
    assert!(e.save(&setup, 1, true).is_none());
    assert!(e.save(&setup, 1, false).is_none());
    setup.teams.clear();
    setup.candidates.push(Candidate {
        session: 200,
        ..setup.candidates[3].clone()
    });
    e.plan(&setup.candidates);
    assert_eq!(e.unresolved, ["Delivery (ambiguous)"]);
    assert!(e.save(&setup, 1, true).is_none());
    assert!(e.save(&setup, 1, false).is_none());
    e.resolve(&setup.candidates[5], 0);
    assert!(e.team.member(200).is_some());
    assert!(e.team.member(4).is_none());
    assert!(e.save(&setup, 1, true).is_some());
}

#[test]
fn a_paused_lead_can_save_the_roster_without_enabling_pickup() {
    let (mut e, mut setup) = example();
    setup.candidates[0].enabled = false;
    assert!(e.save(&setup, 1, true).is_none());
    acknowledge(&mut e, &mut setup, false);
    assert!(e.refreshed(&setup, 1, false).is_none());
    assert!(e.send(&setup, 1).is_none());
    setup.candidates[0].enabled = true;
    assert!(e.refreshed(&setup, 1, false).is_none());
    assert!(e.send(&setup, 1).is_some());
}

#[test]
fn primary_action_stays_visible_after_a_spinner_frame_and_long_roster() {
    use super::super::Selection;
    use egui::{Pos2, RawInput, Rect, vec2};
    use togle_session::collab::View;
    for (w, h) in [
        (1232., 770.),
        (1920., 1032.),
        (680., 480.),
        (390., 520.),
        (320., 420.),
    ] {
        let (editor, setup) = example();
        let ctx = Context::default();
        ctx.enable_accesskit();
        let mut selection = Selection {
            editor,
            ..Default::default()
        };
        let mut view = View {
            setup,
            session: 1,
            tools: true,
            no_tools: false,
            automatic: Some(true),
            attached: true,
            mailbox: Default::default(),
            leads: false,
            read_only: false,
            partners: vec![],
            others: vec![],
            more: false,
            waiting: Default::default(),
            letters: vec![],
        };
        let mut tick = 0;
        let mut draw = |s: &mut Selection, current: Option<&View>, label: &str| {
            let mut found = None;
            for _ in 0..4 {
                tick += 1;
                let out = ctx.run(
                    RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(w, h))),
                        time: Some(tick as f64 * 0.25),
                        focused: true,
                        ..Default::default()
                    },
                    |ctx| {
                        assert!(
                            show(
                                ctx,
                                1,
                                Panel {
                                    title: "Designer",
                                    view: current,
                                    selection: s,
                                    busy: false,
                                    problem: None
                                }
                            )
                            .is_empty()
                        );
                    },
                );
                found = out.platform_output.accesskit_update.and_then(|update| {
                    update.nodes.into_iter().find_map(|(_, node)| {
                        if node.label() == Some(label) {
                            node.bounds()
                        } else {
                            None
                        }
                    })
                });
            }
            if current.is_none() {
                return 0.;
            }
            let rect = found.unwrap_or_else(|| panic!("missing {label} at {w} x {h}"));
            assert!(
                rect.y0 >= 0. && rect.y1 <= h as f64 && rect.x0 >= 0. && rect.x1 <= w as f64,
                "{w} x {h}: {rect:?}"
            );
            assert!(
                rect.y1 - rect.y0 >= 28. && rect.x1 - rect.x0 >= 80.,
                "{label} was clipped at {w} x {h}: {rect:?}"
            );
            rect.y0
        };
        let before = draw(&mut selection, Some(&view), "Start team");
        acknowledge(&mut selection.editor, &mut view.setup, false);
        draw(&mut selection, None, "");
        let after = draw(&mut selection, Some(&view), "Send goal");
        assert!(
            (before - after).abs() <= 3.,
            "footer moved after saving {w} x {h}: {before} to {after}"
        );
        selection.editor.goal = "A long paragraph that wraps at narrow widths. ".repeat(30);
        let wrapped = draw(&mut selection, Some(&view), "Send goal");
        assert!((after - wrapped).abs() <= 3.);
    }
}
