use super::*;
use togle_native_reach::{ProjectCalendar, ProjectEvent};
use togle_native_terminal::ui::group::Origin;
use togle_session::planner::{
    direct::DirectLink,
    phone::{PhoneCalendar, PhoneCalendars, PhoneMeeting, calendar_number},
};

/// Monday, 2026-12-21, 9:00 in Berlin.
fn clock() -> Clock {
    Clock {
        now: 1_797_840_000,
        zone: "Europe/Berlin".parse().unwrap(),
    }
}

/// A time of that week.
fn at(days: u64, hour: u32) -> i64 {
    let clock = clock();
    let day = clock.today() + Days::new(days);
    times::moment(&clock, day, hour * 60).unwrap()
}

fn event(id: &str, start: i64, revision: &str) -> ProjectEvent {
    ProjectEvent {
        key: Some(id.into()),
        title: "Design review".into(),
        source: "Calendar · alex@example.com".into(),
        when: String::new(),
        calendar: Some(calendar_number(Keeper::Google)),
        start: Some(start),
        day: String::new(),
        time: String::new(),
        minutes: Some(30),
        preparation: None,
        prepare: None,
        change: Some(PhoneMeeting {
            target: PhoneTarget::Event {
                link: DirectLink {
                    keeper: Keeper::Google,
                    event: id.into(),
                },
                revision: revision.into(),
            },
            keeper: Keeper::Google,
            guests: vec!["maya@example.com".into()],
            agenda: None,
            request: None,
        }),
        live: false,
    }
}

fn shared(items: Vec<ProjectEvent>, grant: &str) -> ProjectCalendar {
    let calendar = |keeper, account: &str| PhoneCalendar {
        keeper,
        account: account.into(),
    };
    ProjectCalendar {
        items,
        planner: Some(PhoneCalendars {
            grant: grant.into(),
            calendars: vec![
                calendar(Keeper::Google, "alex@example.com"),
                calendar(Keeper::Togle, "Togle"),
            ],
        }),
        ..ProjectCalendar::default()
    }
}

fn on_phone(list: &ProjectCalendar) -> Calendar<'_> {
    Calendar::collect([(
        Origin {
            id: "studio",
            name: "Studio PC",
            preparation: false,
        },
        list,
    )])
}

fn request() -> MeetingRequest {
    MeetingRequest {
        id: "release".into(),
        guests: vec!["maya@example.com".into()],
        agenda: "Agree on the date.".into(),
        ..MeetingRequest::default()
    }
}

fn press(writing: &mut Writing, report: &Calendar<'_>) -> Option<Seen> {
    writing.next(report, &clock())
}

#[test]
fn a_letter_without_a_request_gets_a_new_meeting_about_its_subject() {
    let clock = clock();
    let list = shared(Vec::new(), "g");
    let writing = Writing::about(&on_phone(&list), "Launch dates", &clock).unwrap();
    assert_eq!(writing.text.title, "Launch dates");
    assert_eq!(writing.day, clock.today());
    assert!(writing.guests.is_empty() && writing.request.is_none());

    // Nobody lets this phone plan a meeting.
    let list = ProjectCalendar::default();
    assert!(Writing::about(&on_phone(&list), "Launch dates", &clock).is_none());
}

#[test]
fn nothing_goes_out_before_the_press_on_the_review() {
    let list = shared(Vec::new(), "g");
    let report = on_phone(&list);
    let clock = clock();
    let mut writing = Writing::new(&report, clock.today(), &clock).unwrap();
    writing.text.title = "Plan the release".into();
    writing.guests = vec!["maya@example.com".into()];
    assert!(writing.due(&report, true, &clock).is_none());
    let page = writing.step(
        togle_native_terminal::theme::palette(&Default::default()),
        &report,
        &clock,
    );
    assert_eq!(page.next, "Review recipients");
    assert!(press(&mut writing, &report).is_none());
    assert!(writing.review);
    assert!(writing.due(&report, true, &clock).is_none());
    press(&mut writing, &report);
    // A phone that is busy or behind waits.
    assert!(writing.due(&report, false, &clock).is_none());
    let (host, change) = writing.due(&report, true, &clock).unwrap();
    assert_eq!(host, "studio");
    let DeviceMeetingChange::Make {
        grant,
        target,
        draft,
        notify,
    } = change
    else {
        panic!("another request")
    };
    assert_eq!((grant.as_str(), target, notify), ("g", None, true));
    assert_eq!(draft.keeper, Keeper::Google);
    assert_eq!(draft.title, "Plan the release");
    // It goes out once, and the dialog stays until the computer answers.
    assert!(writing.due(&report, true, &clock).is_none());
    assert!(writing.back());

    let working = DeviceMeetingChanged::Working(4);
    assert_eq!(writing.answered("studio", working), None);
    assert!(
        writing.due(&report, true, &clock).is_none(),
        "asks after a while"
    );
    writing.sending = Sending::Waiting {
        ticket: 4,
        looked: Instant::now() - POLL,
        asked: false,
    };
    let (_, asked) = writing.due(&report, true, &clock).unwrap();
    assert_eq!(
        asked,
        DeviceMeetingChange::Outcome {
            grant: "g".into(),
            ticket: 4
        }
    );
    let saved = DeviceMeetingChanged::Saved("saved-9".into());
    assert_eq!(writing.answered("studio", saved), Some("saved-9".into()));
}

#[test]
fn a_meeting_that_changed_elsewhere_takes_no_older_change() {
    let clock = clock();
    let list = shared(vec![event("review", at(1, 14), "1")], "g");
    let report = on_phone(&list);
    let mut writing = Writing::edit(&report, &report.items[0], &clock).unwrap();
    writing.text.title = "Design review, moved".into();
    assert!(writing.ready(&report, &clock));
    assert!(press(&mut writing, &report).is_none());

    // The desktop changed it while the phone showed the review.
    let newer = shared(vec![event("review", at(1, 14), "2")], "g");
    let newer = on_phone(&newer);
    assert_eq!(writing.stopped(&newer), Some(CHANGED));
    press(&mut writing, &newer);
    assert!(writing.due(&newer, true, &clock).is_none());

    // Confirmed against the old report, and sent after the new one came.
    press(&mut writing, &report);
    assert!(writing.due(&newer, true, &clock).is_none());
    assert_eq!(writing.problem.as_deref(), Some(CHANGED));

    let taken = shared(vec![event("review", at(1, 14), "1")], "another");
    assert_eq!(writing.stopped(&on_phone(&taken)), Some(ACCESS));
}

#[test]
fn a_refusal_and_a_lost_connection_are_said() {
    let clock = clock();
    let list = shared(Vec::new(), "g");
    let report = on_phone(&list);
    let mut writing = Writing::new(&report, clock.today(), &clock).unwrap();
    writing.text.title = "Focus".into();
    for _ in 0..2 {
        press(&mut writing, &report);
    }
    writing.due(&report, true, &clock).unwrap();
    let refused = DeviceMeetingChanged::Refused("Choose a future time.".into());
    assert_eq!(writing.answered("studio", refused), None);
    assert_eq!(writing.problem.as_deref(), Some("Choose a future time."));
    assert!(!writing.waits());
    press(&mut writing, &report);
    writing.due(&report, true, &clock).unwrap();
    writing.lost();
    assert_eq!(writing.problem.as_deref(), Some(lost("Studio PC").as_str()));
}

#[test]
fn a_late_answer_keeps_the_guests_from_a_second_invitation() {
    let clock = clock();
    let list = shared(Vec::new(), "g");
    let report = on_phone(&list);
    let saved = || DeviceMeetingChanged::Saved("saved-9".into());
    let mut writing = Writing::new(&report, clock.today(), &clock).unwrap();
    writing.text.title = "Focus".into();
    // An answer to an invitation from before this one.
    assert_eq!(writing.answered("studio", saved()), None);
    for _ in 0..2 {
        press(&mut writing, &report);
    }
    writing.due(&report, true, &clock).unwrap();
    writing.lost();
    // Someone sends it again, and then the first one turns out to be there.
    press(&mut writing, &report);
    assert_eq!(
        writing.answered("studio", saved()).as_deref(),
        Some("saved-9")
    );
    assert!(writing.due(&report, true, &clock).is_none());
}

#[test]
fn an_invitation_waits_for_someone_who_looks_something_up_elsewhere() {
    let list = shared(Vec::new(), "g");
    let mut agenda = super::super::Agenda {
        week: true,
        ..Default::default()
    };
    agenda.write_about(&on_phone(&list), "Launch dates");
    agenda.leave();
    let kept = agenda.writing.as_ref();
    assert_eq!(kept.unwrap().text.title, "Launch dates");
    assert!(!agenda.week);
}

#[test]
fn typed_words_need_a_yes_before_they_are_lost() {
    let clock = clock();
    let list = shared(Vec::new(), "g");
    let report = on_phone(&list);
    let mut writing = Writing::about(&report, "Launch dates", &clock).unwrap();
    assert!(!writing.back(), "the subject of the letter is not typed");
    writing.text.agenda = "Agree on the day.".into();
    assert!(writing.back() && writing.leaves);
    // The back key on the question goes back to the form.
    assert!(writing.back() && !writing.leaves);
    let mut close = || writing.act(InviteAction::Close, &[], &report, &clock);
    assert!(close().is_none());
    assert!(writing.leaves);
}

#[test]
fn a_letter_gets_free_times_and_one_meeting() {
    let clock = clock();
    let request = request();
    // Tomorrow from two to three is taken.
    let mut busy = event("standup", at(1, 14), "1");
    busy.minutes = Some(60);
    let list = shared(vec![busy.clone()], "g");
    let report = on_phone(&list);
    let offered = card(&report, "studio", &request, None, &clock).unwrap();
    assert_eq!(offered.starts, [at(1, 15), at(1, 16)]);
    assert!(matches!(offered.times.state, TimesState::Offered { .. }));
    assert!(card(&report, "another", &request, None, &clock).is_none());

    let chosen = Some(at(1, 16));
    let writing = Writing::asked(
        &report, "studio", "Release", &request, chosen, false, &clock,
    );
    let writing = writing.unwrap();
    assert_eq!(
        (writing.day, writing.at),
        (clock.today() + Days::new(1), 16 * 60)
    );
    assert_eq!(writing.guests, ["maya@example.com"]);
    assert_eq!(writing.text.agenda, "Agree on the date.");
    assert!(writing.existing(&report).is_none());

    // Another device answered the request.
    let mut answered = event("release", at(2, 10), "1");
    answered.change.as_mut().unwrap().request = Some(request.id.clone());
    let list = shared(vec![busy, answered], "g");
    let report = on_phone(&list);
    let offered = card(&report, "studio", &request, None, &clock).unwrap();
    assert_eq!(offered.meeting.as_deref(), Some("release"));
    assert!(matches!(offered.times.state, TimesState::Sent { .. }));
    assert_eq!(writing.existing(&report).as_deref(), Some("release"));
    let p = togle_native_terminal::theme::palette(&Default::default());
    assert_eq!(
        writing.page(p, &report, &clock).next,
        "Open existing meeting"
    );
}
