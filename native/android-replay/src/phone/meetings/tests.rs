use super::*;
use togle_native_reach::ProjectCalendar;
use togle_native_terminal::ui::group::Origin;
/// What a frame painted.
fn painted(view: &egui::FullOutput, words: &str) -> Option<egui::Pos2> {
    view.shapes.iter().find_map(|shape| {
        let egui::Shape::Text(text) = &shape.shape else {
            return None;
        };
        (text.galley.text() == words).then(|| text.visual_bounding_rect().center())
    })
}

#[test]
fn offer_calendar_setup_only_in_an_empty_unfiltered_agenda() {
    let ctx = egui::Context::default();
    togle_native_terminal::theme::apply(&ctx);
    for (search, offer, empty) in [
        (false, true, true),
        (true, true, true),
        (false, false, true),
        (false, true, false),
    ] {
        let mut agenda = Agenda {
            search,
            ..Default::default()
        };
        let mut report = ProjectCalendar::default();
        if !empty {
            report.items.push(event(1, "Review"));
        }
        let view = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(350., 710.),
                )),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    assert!(
                        agenda
                            .show(ui, &on_phone(&report, false), true, Sharing::Some, offer)
                            .is_none()
                    );
                });
            },
        );
        let setup = painted(&view, "Set up calendar with Geni");
        assert_eq!(setup.is_some(), empty && offer && !search);
        if let Some(pos) = setup {
            let title = painted(&view, "Calendar").unwrap();
            assert!(pos.y > title.y && pos.y < 710.);
        }
    }
}

fn on_phone(report: &ProjectCalendar, can_prepare: bool) -> Calendar<'_> {
    Calendar::collect([(
        Origin {
            id: "one",
            name: "Work",
            preparation: can_prepare,
        },
        report,
    )])
}

fn event(id: u64, title: &str) -> ProjectEvent {
    ProjectEvent {
        key: Some("event".into()),
        title: title.into(),
        calendar: Some(id),
        when: "Mon, Dec 21 · 16:00 CET".into(),
        time: "4:00 PM".into(),
        day: "2026-12-21".into(),
        start: Some(1797865200),
        minutes: Some(30),
        source: format!("Calendar · Work {id}"),
        preparation: None,
        prepare: None,
        change: None,
        live: false,
    }
}

#[test]
fn search_and_calendar_visibility_honor_current_grants() {
    let list = ProjectCalendar {
        checks: vec![],
        items: vec![event(1, "Design review"), event(2, "Sprint planning")],
        today: "2026-12-21".into(),
        timezone: "Europe/Berlin".into(),
        planner: None,
    };
    let mut report = on_phone(&list, true);
    let mut agenda = Agenda::default();
    // Calendar rows use the phone's date, including near midnight.
    let today = day(&report.items[1].data).unwrap();
    assert_eq!(agenda.rows(&report, today).len(), 2);
    agenda.hidden.insert(report.items[0].calendar().unwrap());
    assert_eq!(agenda.rows(&report, today)[0].data.title, "Sprint planning");
    agenda.typed.query = "review".into();
    assert!(agenda.rows(&report, today).is_empty());
    agenda.typed.query = "NEXT steps".into();
    report.items[1].data.preparation = Some("Next steps for the release".into());
    assert_eq!(agenda.rows(&report, today).len(), 1);
    report.items[1].data.preparation = None;
    assert!(agenda.rows(&report, today).is_empty());
    agenda.typed.query.clear();
    agenda.day = today.succ_opt();
    assert!(agenda.rows(&report, today).is_empty());
    agenda.week = true;
    assert_eq!(agenda.rows(&report, today).len(), 1);
    agenda.hidden.clear();
    agenda.scope = report.items[0].calendar();
    assert_eq!(agenda.rows(&report, today)[0].data.title, "Design review");
}

/// LIV-03: the phone says which computer runs the meeting.
#[test]
fn a_running_meeting_names_its_computer() {
    let mut row = event(1, "Planning");
    assert_eq!(running(&row, "Studio PC"), Running::Nothing);
    row.live = true;
    let words = "Meeting in progress on Studio PC.".to_owned();
    assert_eq!(running(&row, "Studio PC"), Running::Elsewhere(words));
}

/// A phone reads the brief that a computer shared, and asks for one only
/// where that computer allows it.
#[test]
fn a_brief_says_who_keeps_it_and_who_can_ask() {
    let mut row = event(1, "Planning");
    let kept = brief(&row, "Studio PC", false, false, None);
    assert_eq!(kept.title, "Meeting prep");
    assert!(kept.request.is_none() && !kept.ready);
    assert_eq!(
        kept.note.as_deref(),
        Some("Enable brief requests on Studio PC to prepare this meeting from your phone.")
    );
    row.prepare = Some(ProjectPrepare {
        meeting: 7,
        version: 2,
        grant: Some("c".repeat(32)),
        working: false,
        ready_for_review: true,
        failed: false,
    });
    let waits = brief(&row, "Studio PC", true, false, None);
    assert_eq!(waits.title, "Brief ready on Studio PC");
    assert_eq!(waits.request.as_deref(), Some("Request new brief"));
    row.preparation = Some("Agree on the date".into());
    let shared = brief(&row, "Studio PC", true, false, None);
    assert_eq!(shared.title, "Shared brief");
    assert_eq!(shared.request.as_deref(), Some("Request new brief"));
    assert!(shared.ready);
    let asking = brief(&row, "Studio PC", true, true, None);
    assert_eq!(asking.request.as_deref(), Some("Preparing…"));
    assert!(!asking.ready);
}

#[test]
fn the_same_title_on_a_different_calendar_or_date_cannot_replace_the_selected_meeting() {
    let mut current = event(1, "Standup");
    let selected = EventKey::for_event("desk", &current);
    assert!(!selected.matches("vps", &current));
    assert!(!selected.matches("desk", &event(2, "Standup")));
    current.key = Some("another".into());
    assert!(!selected.matches("desk", &current));
    current.key = Some("event".into());
    current.preparation = Some("Approved".into());
    assert!(selected.matches("desk", &current));
    current.start = Some(1797865200 + 86400);
    assert!(!selected.matches("desk", &current));
}

#[test]
fn a_tap_during_refresh_only_runs_once_after_the_same_meeting_is_confirmed() {
    let ctx = egui::Context::default();
    togle_native_terminal::theme::apply(&ctx);
    let mut row = event(1, "Planning");
    row.prepare = Some(togle_native_reach::ProjectPrepare {
        meeting: 7,
        version: 2,
        grant: Some("c".repeat(32)),
        working: false,
        ready_for_review: false,
        failed: false,
    });
    let mut agenda = Agenda {
        selected: Some(EventKey::for_event("one", &row)),
        ..Default::default()
    };
    let report = ProjectCalendar {
        items: vec![row],
        ..Default::default()
    };
    let frame = |agenda: &mut Agenda, events: Vec<egui::Event>, can_prepare, ready| {
        let mut effect = None;
        let view = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(350., 710.),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    if let Some(id) = agenda.show(
                        ui,
                        &on_phone(&report, can_prepare),
                        ready,
                        Sharing::Some,
                        true,
                    ) {
                        effect = Some(id);
                    }
                });
            },
        );
        (view, effect)
    };
    let tap = |agenda: &mut Agenda| {
        let (view, _) = frame(agenda, vec![], true, true);
        let pos = painted(&view, "Request brief").unwrap();
        let press = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(
            agenda,
            vec![egui::Event::PointerMoved(pos), press(true)],
            true,
            true,
        );
        assert_eq!(frame(agenda, vec![press(false)], true, false).1, None);
        assert!(agenda.has_input());
    };
    tap(&mut agenda);
    assert_eq!(
        frame(&mut agenda, vec![], true, true).1,
        Some(Effect::Prepare(
            "one".into(),
            Preparation {
                meeting: 7,
                version: 2,
                grant: "c".repeat(32)
            }
        ))
    );
    assert_eq!(frame(&mut agenda, vec![], true, true).1, None);
    tap(&mut agenda);
    assert_eq!(frame(&mut agenda, vec![], false, true).1, None);
    assert!(!agenda.has_input());
    assert_eq!(frame(&mut agenda, vec![], true, true).1, None);
}
