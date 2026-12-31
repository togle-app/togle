use super::*;
use egui::{Context, Event, Modifiers, Pos2, RawInput, Rect, accesskit};
use togle_session::{Provider, teams::Member};

fn setup() -> Setup {
    let mut s = Setup::default();
    for i in 1..=5 {
        s.candidates.push(Candidate {
            session: i,
            address: None,
            title: format!("Agent {i}"),
            account: Some("Work".into()),
            provider: Provider::Claude,
            running: true,
            enabled: true,
            tools: true,
            attached: true,
        });
    }
    for (name, count) in [("Release", 5), ("Design", 3)] {
        s.teams.push(Team {
            id: name.into(),
            name: name.into(),
            revision: 1,
            members: (1..=count)
                .map(|session| Member {
                    session,
                    level: u8::from(session != 1),
                    role: format!("Role {session}"),
                    prompt: format!("Review work for {name}"),
                    ..Member::default()
                })
                .collect(),
        });
    }
    s
}

#[test]
fn a_pending_draft_is_never_silently_forwarded_to_a_changed_team() {
    let mut s = setup();
    let team = &mut s.teams[0];
    let mut draft = Draft {
        roster: Some(team.revision),
        text: "Continue this privately".into(),
        ..Draft::default()
    };
    let first = draft.message(team).unwrap();
    team.revision += 1;
    team.members.swap(0, 1);
    team.members[0].level = 0;
    assert!(draft.message(team).is_none());
    assert_eq!(draft.text, "Continue this privately");
    draft.roster = Some(team.revision);
    let next = draft.message(team).unwrap();
    assert_ne!(first, next);
    assert_eq!(draft.message(team), Some(next));
}

#[test]
fn each_draft_survives_switching_rooms_and_an_uncertain_send() {
    let mut rooms = TeamRooms::default();
    let mut data = setup();
    rooms.refreshed(&data, false, false);
    let first = rooms.drafts.entry("Release".into()).or_default();
    first.text = "Look at this".into();
    let req = first.message(&data.teams[0]).unwrap();
    assert_eq!(Some(req.clone()), first.message(&data.teams[0]));
    let Request::TeamMessage {
        id,
        team,
        revision,
        text,
    } = req
    else {
        panic!()
    };
    let post = Goal {
        sent_at: None,
        channel: Channel::Room,
        id,
        team,
        revision,
        text,
        stage: Stage::Pending,
        activity: vec![],
        summary: None,
    };
    rooms.select("Design");
    rooms.drafts.entry("Design".into()).or_default().text = "A second thought".into();
    assert!(!rooms.refreshed(&data, false, true));
    rooms.select("Release");
    assert_eq!(rooms.drafts["Release"].text, "Look at this");
    rooms
        .drafts
        .get_mut("Release")
        .unwrap()
        .text
        .push_str(" too");
    data.goals.push(post.clone());
    assert!(rooms.refreshed(&data, false, true));
    assert_eq!(rooms.drafts["Release"].text, "Look at this too");
    assert_eq!(rooms.drafts["Design"].text, "A second thought");
    let draft = rooms.drafts.get_mut("Release").unwrap();
    draft.text = "Look at this".into();
    let Request::TeamMessage { id: next, .. } = draft.message(&data.teams[0]).unwrap() else {
        panic!()
    };
    assert_ne!(post.id, next);
    rooms.pending_post = Some("Release".into());
    rooms.acknowledged();
    assert_eq!(rooms.drafts["Release"].text, "");
    assert!(!rooms.refreshed(&data, false, true));
    let d = rooms.drafts.get_mut("Release").unwrap();
    d.text = "x".repeat(TEXT + 1);
    assert!(d.message(&data.teams[0]).is_none());
    assert_eq!(d.text.len(), TEXT + 1);
}

fn frame(
    ctx: &Context,
    page: &mut TeamRooms,
    s: &Setup,
    size: egui::Vec2,
    events: Vec<Event>,
    busy: bool,
) -> (Option<RoomAction>, Vec<accesskit::Node>) {
    let mut request = None;
    let out = ctx.run(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            events,
            focused: true,
            ..Default::default()
        },
        |ctx| {
            egui::CentralPanel::default()
                .frame(Frame::NONE)
                .show(ctx, |ui| {
                    let action = page.show(ui, s, busy, None);
                    if action.is_some() {
                        assert!(request.is_none());
                        request = action;
                    }
                });
        },
    );
    let nodes = out
        .platform_output
        .accesskit_update
        .unwrap()
        .nodes
        .into_iter()
        .map(|(_, n)| n)
        .collect();
    (request, nodes)
}

#[test]
fn one_frame_of_fast_input_survives_a_roster_refresh_and_review() {
    let ctx = Context::default();
    ctx.enable_accesskit();
    let mut s = setup();
    s.teams.clear();
    s.candidates.truncate(3);
    for (candidate, title) in s.candidates.iter_mut().zip([
        "Market and Design",
        "Design Reviewer",
        "Product Engineering",
    ]) {
        candidate.title = title.to_owned();
    }
    let mut page = TeamRooms::default();
    page.new_team(&s, None);
    let size = vec2(900., 680.);
    frame(&ctx, &mut page, &s, size, vec![], false);
    let pos = egui::pos2(240., 127.);
    for pressed in [true, false] {
        let click = Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame(
            &ctx,
            &mut page,
            &s,
            size,
            vec![Event::PointerMoved(pos), click],
            false,
        );
    }
    let brief = "Market and Design leads. Design Reviewer reviews. Product Engineering implements.";
    for words in brief.split_inclusive(' ') {
        let events = words
            .chars()
            .map(|ch| Event::Text(ch.to_string()))
            .collect();
        page.refreshed(&s, false, false);
        assert!(frame(&ctx, &mut page, &s, size, events, false).0.is_none());
    }
    // A paste in the same editor cannot be lost or cause work to start.
    let paste = Event::Paste(" ".into());
    assert!(
        frame(&ctx, &mut page, &s, size, vec![paste], false)
            .0
            .is_none()
    );
    let edit = page.editor.as_mut().unwrap();
    assert_eq!(edit.brief.trim(), brief);
    edit.plan(&s.candidates);
    assert!(edit.unresolved.is_empty());
    assert_eq!(edit.team.members.len(), 3);
    assert_eq!(edit.team.leader().unwrap().session, 1);
    assert!(edit.saving.is_none());
}

#[test]
fn message_box_sends_once_without_a_goal_and_never_resends_on_refresh() {
    let ctx = Context::default();
    ctx.enable_accesskit();
    let mut page = TeamRooms::default();
    let size = vec2(865., 620.);
    let s = setup();
    page.refreshed(&s, false, false);
    page.focus = true;
    frame(&ctx, &mut page, &s, size, vec![], false);
    let (out, _) = frame(
        &ctx,
        &mut page,
        &s,
        size,
        vec![Event::Text("Check the layout".into())],
        false,
    );
    assert!(out.is_none());
    let enter = Event::Key {
        key: Key::Enter,
        physical_key: Some(Key::Enter),
        modifiers: Modifiers::NONE,
        pressed: true,
        repeat: false,
    };
    let (out, _) = frame(&ctx, &mut page, &s, size, vec![enter.clone()], false);
    assert!(
        matches!(out,Some(RoomAction::Change(Request::TeamMessage{ref text,ref team,revision:1,..})) if text=="Check the layout" && team=="Release")
    );
    assert!(
        frame(&ctx, &mut page, &s, size, vec![enter], true)
            .0
            .is_none()
    );
    page.acknowledged();
    assert!(page.drafts["Release"].text.is_empty());
    assert!(frame(&ctx, &mut page, &s, size, vec![], false).0.is_none());
}

#[test]
fn show_one_reason_for_an_unread_post_without_resubmitting_it() {
    let mut data = setup();
    let lead = &data.candidates[0];
    let mut post = Goal {
        id: "one".into(),
        team: "Release".into(),
        revision: 1,
        text: "What are you up to now?".into(),
        channel: Channel::Room,
        sent_at: Some(1),
        stage: Stage::Pending,
        activity: vec![],
        summary: None,
    };
    let mut info = RoomInfo::default();
    let note = |post: &Goal, lead: &Candidate, info: &RoomInfo| {
        delivery_note(post, Some(lead), info, "Release")
    };
    assert!(note(&post, lead, &info).is_none());
    info.attention.push(post.id.clone());
    for stage in [Stage::Pending, Stage::Signalled, Stage::Offered] {
        post.stage = stage;
        assert!(matches!(
            note(&post, lead, &info),
            Some(DeliveryNote::CheckLead("Still waiting for the lead"))
        ));
    }
    for stage in [Stage::Confirmed, Stage::Cancelled, Stage::Finished] {
        post.stage = stage;
        assert!(note(&post, lead, &info).is_none());
    }
    post.stage = Stage::Pending;
    info.waiting.push((post.id.clone(), post.team.clone()));
    assert!(matches!(
        note(&post, lead, &info),
        Some(DeliveryNote::Queued(_))
    ));

    let ctx = Context::default();
    ctx.enable_accesskit();
    data.candidates[0].attached = false;
    data.goals.push(post);
    let mut page = TeamRooms::default();
    page.refreshed(&data, false, false);
    for width in [900., 320.] {
        let size = vec2(width, 510.);
        frame(&ctx, &mut page, &data, size, vec![], false);
        let (action, nodes) = frame(&ctx, &mut page, &data, size, vec![], false);
        assert!(action.is_none());
        let open = nodes.iter().find(|n| n.label() == Some("Open")).unwrap();
        let r = open.bounds().unwrap();
        assert!(r.x0 >= 0. && r.x1 <= width as f64 && r.y1 <= 510.);
        let pos = egui::pos2((r.x0 + r.x1) as f32 / 2., (r.y0 + r.y1) as f32 / 2.);
        let mut got = None;
        for pressed in [true, false] {
            let click = Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            let events = vec![Event::PointerMoved(pos), click];
            if let Some(action) = frame(&ctx, &mut page, &data, size, events, false).0 {
                assert!(got.is_none());
                got = Some(action);
            }
        }
        assert!(matches!(got, Some(RoomAction::OpenLead(1))));
    }
}

#[test]
fn actions_fit_compact_windows_and_five_member_teams() {
    for (w, h) in [
        (1120., 720.),
        (740., 540.),
        (570., 458.),
        (390., 500.),
        (320., 420.),
    ] {
        let ctx = Context::default();
        ctx.enable_accesskit();
        let mut page = TeamRooms::default();
        let s = setup();
        page.refreshed(&s, false, false);
        let check = |page: &mut TeamRooms, wanted: &[&str]| {
            let mut last = Vec::new();
            for _ in 0..4 {
                let (action, nodes) = frame(&ctx, page, &s, vec2(w, h), vec![], false);
                assert!(action.is_none());
                last = nodes;
            }
            for label in wanted {
                let bounds = last
                    .iter()
                    .find(|n| n.label() == Some(*label))
                    .and_then(|n| n.bounds())
                    .unwrap_or_else(|| panic!("missing {label} at {w}x{h}"));
                assert!(
                    bounds.y0 >= 0.
                        && bounds.y1 <= h as f64
                        && bounds.x0 >= 0.
                        && bounds.x1 <= w as f64,
                    "{label} at {w}x{h} outside window {bounds:?}"
                );
            }
            assert!(
                last.iter()
                    .all(|n| !matches!(n.label(), Some("Start team" | "Send goal")))
            );
        };
        check(&mut page, &["Send", "Edit team", "Open lead", "+ New team"]);
        page.new_team(&s, Some(1));
        check(&mut page, &["Review team", "Choose manually", "Cancel"]);
        let e = page.editor.as_mut().unwrap();
        e.team = s.teams[0].clone();
        e.reviewing = true;
        check(&mut page, &["Save changes", "Cancel"]);
    }
}
