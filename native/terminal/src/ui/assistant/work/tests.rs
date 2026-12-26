use super::*;

fn review() -> Review {
    Review {
        ticket: "a".repeat(32),
        title: "Message to an agent".into(),
        button: "Review message".into(),
        runs_on: "Studio".into(),
        geni: "Desktop".into(),
        confirm: "Send message".into(),
        ..Default::default()
    }
}

#[test]
fn no_change_until_explicit_confirmation_and_no_replay() {
    let mut work = Work::default();
    work.configure(true);
    work.overview_at = Some(Instant::now());
    work.review(review());
    assert!(work.take_request(PAGE).is_none());
    work.press(Press::Apply(Decision::default()));
    work.press(Press::Apply(Decision::default()));
    assert!(work.writing());
    assert!(matches!(
        work.take_request(PAGE),
        Some(Request::Apply { .. })
    ));
    work.interrupt();
    assert!(!work.writing());
    assert_eq!(work.take_settled(), vec![review().ticket]);
    work.press(Press::Apply(Decision::default()));
    assert!(!work.writing());
    work.back();
    assert!(!work.shown());
}

fn host_work() -> Work {
    Work {
        available: true,
        overview_at: Some(Instant::now()),
        ..Default::default()
    }
}

fn target() -> GoalTarget {
    GoalTarget {
        host: Some("peer".into()),
        session: 7,
        version: "current".into(),
    }
}

fn session() -> togle_session::goals::GoalSession {
    togle_session::goals::GoalSession {
        target: target(),
        title: "Check the export".into(),
        project: "Studio · Files".into(),
        agent: togle_session::Provider::Codex,
        state: togle_session::goals::GoalState::Waiting,
        review: None,
        can_send: true,
    }
}

#[test]
fn closing_a_preparation_before_or_after_the_wire_discards_only_its_review() {
    let mut work = host_work();
    let wish = Wish::Message { target: target() };
    work.wish(wish.clone());
    work.back();
    assert_eq!(work.take_request(PAGE), None);
    work.wish(wish.clone());
    assert_eq!(work.take_request(PAGE), Some(Request::Prepare { wish }));
    work.back();
    work.session(target());
    work.receive(Response::Review {
        review: Box::new(review()),
    });
    assert_eq!(
        work.take_request(PAGE),
        Some(Request::Discard {
            ticket: review().ticket
        })
    );
    work.receive(Response::Done {
        text: String::new(),
        show: None,
        setting: None,
    });
    assert_eq!(
        work.take_request(PAGE),
        Some(Request::Session { target: target() })
    );
}

#[test]
fn changed_and_uncertain_reviews_cannot_send_again_but_correctable_input_can() {
    for kept in [false, true] {
        let mut work = host_work();
        work.review(review());
        work.press(Press::Apply(Decision::default()));
        assert!(matches!(
            work.take_request(PAGE),
            Some(Request::Apply { .. })
        ));
        work.receive(Response::Changed {
            text: "The session changed.".into(),
            kept,
        });
        assert!(!work.writing());
        assert_eq!(work.take_settled().is_empty(), kept);
        work.press(Press::Apply(Decision::default()));
        assert_eq!(work.writing(), kept);
        if kept {
            assert!(matches!(
                work.take_request(PAGE),
                Some(Request::Apply { .. })
            ));
            work.failed("The connection closed.".into());
            assert_eq!(work.take_settled(), [review().ticket]);
            work.press(Press::Apply(Decision::default()));
            assert!(!work.writing());
        }
    }
}

#[test]
fn checking_a_paired_write_does_not_submit_it_twice() {
    let mut work = host_work();
    work.review(review());
    work.press(Press::Apply(Decision::default()));
    let apply = work.take_request(PAGE).unwrap();
    assert!(work.expects(&apply));
    let ticket = "1".repeat(32);
    work.receive(Response::Checking {
        ticket: ticket.clone(),
    });
    assert!(!work.expects(&apply));
    work.back();
    assert!(work.shown() && work.writing());
    work.asked = None;
    let check = Request::Check { ticket };
    assert_eq!(work.take_request(PAGE), Some(check.clone()));
    assert!(work.expects(&check));
    assert!(!work.expects(&Request::Check {
        ticket: "2".repeat(32)
    }));
    work.receive(Response::Done {
        text: "Sent.".into(),
        show: None,
        setting: None,
    });
    assert!(!work.shown() && !work.writing());
    assert_eq!(work.take_told().as_deref(), Some("Sent."));
    assert_eq!(work.take_settled(), [review().ticket]);
    assert_eq!(work.take_request(PAGE), Some(Request::Overview));
}

#[test]
fn review_is_bound_to_its_own_text_choices_and_grant() {
    let mut work = host_work();
    let mut confirmation = review();
    confirmation.words = Some(togle_session::geni_work::Words {
        label: "Message".into(),
        value: "Hello".into(),
        hint: String::new(),
        limit: 40,
    });
    work.review(confirmation);
    work.press(Press::Apply(Decision {
        words: Some("Changed after tapping".into()),
        ..Default::default()
    }));
    assert!(!work.writing());
    work.press(Press::Apply(Decision {
        words: Some("Hello".into()),
        ..Default::default()
    }));
    assert!(work.writing());
    // A new grant starts without an old queued command or its response.
    work.configure(false);
    work.configure(true);
    work.receive(Response::Done {
        text: "Sent.".into(),
        show: None,
        setting: None,
    });
    assert!(work.take_told().is_none());
    assert!(!work.writing() && !work.shown());
    assert_eq!(work.take_request(PAGE), Some(Request::Overview));
}

#[test]
fn opening_the_original_agent_requires_a_fresh_matching_location() {
    use togle_session::goals::{GoalCommand, GoalResult};
    let mut work = host_work();
    let target = target();
    work.session(target.clone());
    assert!(work.location_request().is_none());
    work.locate(target.clone());
    let request = GoalCommand::Open {
        target: target.clone(),
        at: None,
    };
    assert_eq!(work.location_request(), Some(request.clone()));
    let reply = |target| {
        Ok(GoalResult::Located {
            target,
            terminal: true,
            process: None,
        })
    };
    work.located(
        &request,
        reply(GoalTarget {
            version: "different".into(),
            ..target.clone()
        }),
    );
    assert!(work.take_location().is_none());
    work.locate(target.clone());
    work.location_request();
    work.back();
    work.located(&request, reply(target.clone()));
    assert!(work.take_location().is_none());
    work.session(target.clone());
    work.locate(target.clone());
    work.location_request();
    work.located(&request, reply(target.clone()));
    let link = work.take_location().unwrap();
    assert_eq!((link.host, link.session), (target.host, target.session));
    assert!(link.terminal && link.process.is_none());
    assert!(work.take_location().is_none());
}

#[test]
fn links_open_named_controls_without_running_model_text() {
    use togle_session::geni_workspace::{Target, commands::service_setup};
    assert_eq!(destination(&Show::Unknown), None);
    assert_eq!(destination(&Show::Review { ticket: "x".into() }), None);
    for place in [
        Place::EmailSetup,
        Place::GithubSetup,
        Place::JiraSetup,
        Place::SlackSetup,
        Place::CalendarSetup,
    ] {
        let (Target::Service(service), text) = destination(&Show::open(place)).unwrap() else {
            panic!()
        };
        assert_eq!(service_setup(&text), Some(service));
    }
    let show = Show::Open {
        place: Place::NewJob,
        draft: Some("Export\nAnother operation".into()),
    };
    let (Target::Page(page), request) = destination(&show).unwrap() else {
        panic!()
    };
    assert!(page.matches_schedule(&request));
    assert!(!request.contains("Export"));
}

#[test]
fn narrow_touch_and_desktop_review_pages_stay_within_the_window() {
    use egui::{CentralPanel, Context, Pos2, RawInput, Rect, vec2};
    use togle_session::geni_work::{Fact, Marks};
    for (density, size) in [
        (Density::Touch, vec2(320., 240.)),
        (Density::Touch, vec2(390., 680.)),
        (Density::Desktop, vec2(350., 520.)),
    ] {
        let ctx = Context::default();
        crate::theme::register_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, size);
        let mut work = host_work();
        let show = |work: &mut Work| {
            for _ in 0..3 {
                let _ = ctx.run(
                    RawInput {
                        screen_rect: Some(screen),
                        ..Default::default()
                    },
                    |ctx| {
                        CentralPanel::default().show(ctx, |ui| {
                            work.show(ui, density, ("Geni", "Desktop"));
                            assert!(
                                ui.min_rect().right() <= screen.right() + 1.,
                                "{size:?} {:?}",
                                ui.min_rect()
                            );
                        });
                    },
                );
            }
        };
        let mut confirmation = review();
        confirmation.sessions.push(session());
        confirmation.facts.push(Fact::new(
            "The project name",
            "Very long folder path ".repeat(40),
        ));
        confirmation.quote = Some("cargo check ".repeat(28));
        work.review(confirmation);
        show(&mut work);
        work.session(target());
        assert!(matches!(
            work.take_request(PAGE),
            Some(Request::Session { .. })
        ));
        let detail = Detail {
            session: session(),
            host: "Studio".into(),
            updated_at: 0,
            marks: Marks {
                takes: true,
                can_stop: true,
                ..Default::default()
            },
            messages: Vec::new(),
            queue: Vec::new(),
            earlier: None,
            context: None,
        };
        work.receive(Response::Session {
            detail: Box::new(detail),
        });
        show(&mut work);
        assert!(!work.writing());
    }
}

#[test]
fn hidden_page_cancels_the_unsent_tap_but_keeps_a_submitted_write() {
    let mut work = host_work();
    work.overview_at = None;
    assert_eq!(work.take_request(PAGE), Some(Request::Overview));
    work.review(review());
    work.press(Press::Apply(Decision::default()));
    assert!(work.writing());
    work.leave_foreground();
    work.receive(Response::Overview {
        overview: Box::default(),
    });
    assert!(!work.writing());
    assert_eq!(work.take_request(PAGE), None);
    work.press(Press::Apply(Decision::default()));
    assert!(matches!(
        work.take_request(PAGE),
        Some(Request::Apply { .. })
    ));
    work.leave_foreground();
    assert!(work.writing());
    assert_eq!(work.take_request(PAGE), None);
}

#[test]
fn only_the_theme_in_the_review_can_be_applied_to_the_window() {
    for value in ["light", "system", "unknown"] {
        let mut work = host_work();
        let mut theme = review();
        theme
            .facts
            .push(togle_session::geni_work::Fact::new("Theme", "Light"));
        work.review(theme);
        work.press(Press::Apply(Decision::default()));
        assert!(matches!(
            work.take_request(PAGE),
            Some(Request::Apply { .. })
        ));
        work.receive(Response::Done {
            text: "Theme changed.".into(),
            setting: Some(Setting {
                field: "theme".into(),
                value: value.into(),
            }),
            show: None,
        });
        assert_eq!(work.take_setting().is_some(), value == "light");
        assert_eq!(work.take_told().is_some(), value == "light");
    }
}

#[cfg(feature = "window")]
#[test]
fn touch_and_desktop_buttons_require_one_explicit_tap_and_respect_cancel() {
    use egui::{
        CentralPanel, Context, Event, Modifiers, PointerButton, Pos2, RawInput, Rect, vec2,
    };
    for density in [Density::Touch, Density::Desktop] {
        let ctx = Context::default();
        crate::theme::register_fonts(&ctx);
        ctx.enable_accesskit();
        let mut work = host_work();
        let draw = |work: &mut Work, events| {
            ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(375., 620.))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().show(ctx, |ui| {
                        work.show(ui, density, ("Geni", "Desktop"));
                    });
                },
            )
            .platform_output
            .accesskit_update
            .unwrap()
            .nodes
        };
        let tap = |work: &mut Work, label: &str| {
            draw(work, Vec::new());
            let nodes = draw(work, Vec::new());
            let (_, node) = nodes
                .iter()
                .find(|(_, node)| node.label() == Some(label) && !node.is_disabled())
                .expect(label);
            let rect = node.bounds().unwrap();
            let pos = egui::pos2(
                (rect.x0 + rect.x1) as f32 * 0.5,
                (rect.y0 + rect.y1) as f32 * 0.5,
            );
            let press = |pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            draw(work, vec![Event::PointerMoved(pos), press(true)]);
            assert!(!work.writing());
            draw(work, vec![press(false)]);
        };
        work.review(review());
        tap(&mut work, "Cancel");
        assert!(!work.shown());
        assert_eq!(work.take_request(PAGE), None);
        work.review(review());
        tap(&mut work, "Send message");
        assert_eq!(
            work.take_request(PAGE),
            Some(Request::Apply {
                ticket: review().ticket,
                decision: Decision::default(),
            })
        );
        draw(&mut work, Vec::new());
        assert_eq!(work.take_request(PAGE), None);
    }
}

/// A command that does not fit has no "Allow once" anywhere.
#[cfg(feature = "window")]
#[test]
fn a_request_in_part_offers_its_session_and_a_refusal() {
    use egui::{
        CentralPanel, Context, Event, Modifiers, PointerButton, Pos2, RawInput, Rect, vec2,
    };
    use togle_session::{
        geni_work::{Marks, Open as Waits, Whole},
        whole::Unseen,
    };
    for density in [Density::Touch, Density::Desktop] {
        let ctx = Context::default();
        crate::theme::register_fonts(&ctx);
        ctx.enable_accesskit();
        let draw = |work: &mut Work, events| {
            let mut go = None;
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(375., 900.))),
                events,
                ..Default::default()
            };
            let output = ctx.run(input, |ctx| {
                CentralPanel::default().show(ctx, |ui| {
                    let gone = work.show(ui, density, ("Geni", "Desktop"));
                    go = go.take().or(gone);
                });
            });
            let nodes = output.platform_output.accesskit_update.unwrap().nodes;
            (nodes, go)
        };
        let labels = |work: &mut Work| {
            draw(work, Vec::new());
            let (nodes, _) = draw(work, Vec::new());
            let words = nodes.iter().map(|(_, node)| node.label().or(node.value()));
            words.flatten().map(str::to_owned).collect::<Vec<_>>()
        };
        let tap = |work: &mut Work, label: &str| {
            draw(work, Vec::new());
            let (nodes, _) = draw(work, Vec::new());
            let (_, node) = nodes
                .iter()
                .find(|(_, node)| node.label() == Some(label) && !node.is_disabled())
                .expect(label);
            let rect = node.bounds().unwrap();
            let pos = egui::pos2(
                (rect.x0 + rect.x1) as f32 * 0.5,
                (rect.y0 + rect.y1) as f32 * 0.5,
            );
            let press = |pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            draw(work, vec![Event::PointerMoved(pos), press(true)]);
            draw(work, vec![press(false)]).1
        };
        let mut part = review();
        part.sessions.push(session());
        part.quote = Some("npm run clean…".into());
        part.caution = Some(Unseen::Long.words().into());
        part.open = true;
        part.confirm = "Refuse".into();

        let mut work = host_work();
        work.review(part.clone());
        assert!(!labels(&mut work).iter().any(|label| label == "Cancel"));
        assert_eq!(
            tap(&mut work, "Open session"),
            Some(Go::Session(target())),
            "{density:?}"
        );
        assert!(!work.writing());
        tap(&mut work, "Refuse");
        assert!(work.writing());
        // YOLO has no refusal.
        let mut work = host_work();
        part.confirm = String::new();
        work.review(part);
        work.press(Press::Apply(Decision::default()));
        assert!(!work.writing());

        // The page of the session follows the same rule.
        let whole = Waits {
            id: "2".into(),
            text: "npm run clean".into(),
            refuse: true,
            whole: Some(Box::new(Whole {
                text: "npm run clean".into(),
                folder: Some("/work/shop".into()),
                ..Whole::default()
            })),
            seal: Some("a".repeat(64)),
            ..Waits::default()
        };
        let cut = Waits {
            whole: None,
            unseen: Some(Unseen::Long),
            // An earlier computer still sets this.
            approve: true,
            ..whole.clone()
        };
        for (open, allows) in [(whole, true), (cut, false)] {
            let mut work = host_work();
            work.session(target());
            work.take_request(PAGE);
            work.receive(Response::Session {
                detail: Box::new(Detail {
                    session: session(),
                    host: "Studio".into(),
                    updated_at: 0,
                    marks: Marks {
                        open: vec![open],
                        ..Default::default()
                    },
                    messages: Vec::new(),
                    queue: Vec::new(),
                    earlier: None,
                    context: None,
                }),
            });
            let labels = labels(&mut work);
            let has = |words: &str| labels.iter().any(|label| label == words);
            assert_eq!(has("Review approval"), allows, "{labels:?}");
            assert_eq!(has(Unseen::Long.words()), !allows, "{labels:?}");
            assert!(has("Review refusal"));
        }
    }
}

fn insight(id: &str, kind: InsightKind, priority: u8) -> Insight {
    Insight {
        id: id.into(),
        kind,
        priority,
        title: "Two agents have the same task".into(),
        detail: "Check the export".into(),
        action: "Compare sessions".into(),
        sources: vec![session(), session()],
        wish: None,
        show: None,
        later: None,
        unread: true,
    }
}

#[test]
fn an_alert_opens_with_all_that_someone_can_do_about_it() {
    let mut work = host_work();
    let wish = Wish::Stop {
        target: target(),
        keep: None,
    };
    work.overview = Some(Box::new(Overview {
        insights: vec![
            Insight {
                wish: Some(wish.clone()),
                ..insight("same", InsightKind::Duplicate, 3)
            },
            insight("low", InsightKind::Capacity, 7),
        ],
        ..Default::default()
    }));
    let waits: Vec<_> = work.notices(|_| false);
    assert_eq!(waits.len(), 1);
    let later: Vec<_> = work.suggestions().map(|row| row.id.as_str()).collect();
    assert_eq!(later, ["low"]);

    // Reading about it prepares nothing.
    work.finding("same");
    assert!(work.shown());
    assert!(work.take_request(PAGE).is_none());
    work.press(Press::Wish(wish.clone()));
    assert_eq!(work.take_request(PAGE), Some(Request::Prepare { wish }));
    work.receive(Response::Review {
        review: Box::new(review()),
    });
    work.back();
    assert!(matches!(
        work.take_request(PAGE),
        Some(Request::Discard { .. })
    ));
    work.receive(Response::Done {
        text: String::new(),
        show: None,
        setting: None,
    });

    // It goes from the list at once, and its page closes.
    work.press(Press::Dismiss("same".into()));
    assert!(!work.shown() && work.notices(|_| false).is_empty());
    let insight = "same".to_owned();
    assert_eq!(work.take_request(PAGE), Some(Request::Dismiss { insight }));
}

#[test]
fn earlier_activity_is_asked_for_once_at_a_time() {
    let mut work = host_work();
    work.overview = Some(Box::new(Overview {
        earlier: true,
        ..Default::default()
    }));
    work.earlier();
    work.earlier();
    let before = String::new();
    assert_eq!(work.take_request(PAGE), Some(Request::Activity { before }));
    assert!(work.reads_earlier());
    work.earlier();
    work.receive(Response::Activity {
        entries: Vec::new(),
        next: Some("4".into()),
    });
    assert!(!work.reads_earlier());
    assert!(work.take_request(PAGE).is_none());
    work.earlier();
    let before = "4".to_owned();
    assert_eq!(work.take_request(PAGE), Some(Request::Activity { before }));
}

/// What goes out is what the review shows at the moment of the press.
#[test]
fn nothing_in_a_review_changes_after_its_yes() {
    let mut work = host_work();
    let mut several = review();
    several.sessions = vec![session(), session()];
    several.choose = true;
    several.picks = vec![togle_session::geni_work::Pick {
        label: "Account".into(),
        options: vec!["Work".into(), "Home".into()],
        picked: 0,
        computers: Vec::new(),
    }];
    work.review(several);
    work.press(Press::Skip(1));
    work.press(Press::Choose { pick: 0, option: 1 });
    // There is no such option and no such session.
    work.press(Press::Choose { pick: 0, option: 2 });
    work.press(Press::Skip(2));
    let decision = Decision {
        words: None,
        picks: vec![1],
        skip: vec![1],
    };
    work.press(Press::Apply(Decision::default()));
    assert!(!work.writing(), "it is not what the review shows");
    work.press(Press::Apply(decision.clone()));
    work.press(Press::Skip(0));
    let ticket = review().ticket;
    assert_eq!(
        work.take_request(PAGE),
        Some(Request::Apply { ticket, decision })
    );
}
