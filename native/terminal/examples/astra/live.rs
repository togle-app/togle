use crate::{Studio, desk, sample, sized};
use eframe::egui::{Color32, Rect, Ui, pos2};
use togle_native_terminal::{
    pages::{
        calendar::{FollowStep, FollowUp, Said},
        geni::{Body, GeniAction, Head, Room, geni, grip},
        live::*,
    },
    view,
};

/// What the sample meeting says, with the second at which it starts.
const SPEECH: [(u32, &str, &str, &str); 7] = [
    (
        0,
        "Maya Chen",
        "MC",
        "Can we start with the Storefront release? We need a decision today.",
    ),
    (
        5,
        "Leo Santos",
        "LS",
        "The dates look right in Tokyo and Berlin. New York still needs a final check.",
    ),
    (
        12,
        "Maya Chen",
        "MC",
        "I can share an update this afternoon. What should I tell everyone?",
    ),
    (
        20,
        "Leo Santos",
        "LS",
        "Let’s wait for the last result before we promise Friday.",
    ),
    (
        33,
        "Maya Chen",
        "MC",
        "Could we get that by two? I’d like a little time to prepare.",
    ),
    (
        47,
        "Leo Santos",
        "LS",
        "I’ll check and post an update by two.",
    ),
    (
        60,
        "Maya Chen",
        "MC",
        "Thanks. I’ll send the follow-up once I see your update.",
    ),
];

const SUMMARY: &str =
    "The group is discussing the Storefront release. The open question is the last export check.";

fn clock(seconds: u32) -> String {
    format!("{:02}:{:02}", seconds / 60, seconds % 60)
}

fn faces() -> Vec<(String, Color32)> {
    ["AM", "MC", "LS", "JE"]
        .map(|letters| (letters.to_owned(), sample::tone(letters)))
        .into()
}

fn call(seconds: u32) -> LiveCall {
    let speech = SPEECH.iter().filter(|(at, ..)| *at <= seconds);
    LiveCall {
        title: "Team standup".into(),
        state: "Live".into(),
        paused: false,
        clock: clock(seconds),
        pausing: Some(true),
        faces: faces(),
        source: "OpenAI · Sample speech · Mic off".into(),
        answers: true,
        notice: None,
        tab: LiveTab::Transcript,
        speech: speech
            .map(|(at, name, letters, text)| Speech {
                who: Some(((*letters).into(), sample::tone(letters))),
                name: (*name).into(),
                time: clock(*at),
                text: (*text).into(),
            })
            .collect(),
        silence: (String::new(), String::new()),
        questions: Vec::new(),
        hint: Some(
            if seconds < 47 {
                "Who can confirm the last export check, and by what time?"
            } else {
                "Where will you post the update, and who needs to see it?"
            }
            .into(),
        ),
        quick: vec!["Catch me up".into(), "Next steps".into()],
        asks: true,
        deaf: None,
    }
}

/// The same meeting with notes only.
fn notes(seconds: u32) -> LiveCall {
    LiveCall {
        source: "Local notes · Sample speech · Mic off".into(),
        answers: false,
        hint: None,
        ..call(seconds)
    }
}

fn finished(open: bool) -> LiveRecap {
    LiveRecap {
        state: "Meeting finished · 00:25".into(),
        title: "Team standup".into(),
        recap: LiveSummary::Saved(SUMMARY.into()),
        problem: None,
        follow_ups: vec![FollowUp {
            text: "Confirm the final CSV export with Leo".into(),
            step: FollowStep::Offer(Some("Friday release".into())),
        }],
        notes: None,
        said: Some(Said {
            open,
            lines: SPEECH.iter().take(4).map(|line| line.3.into()).collect(),
            pages: None,
        }),
        recording: LiveRecording::Nothing,
        private: true,
    }
}

fn ready(support: LiveSupport) -> LiveReady {
    LiveReady {
        meeting: "Team standup".into(),
        missing: false,
        when: Some("Today · 9:30 – 9:45 AM".into()),
        people: Some((faces(), "Work".into())),
        text: "Share one win and call out launch blockers.".into(),
        intro: "Follow the transcript, take private notes and review next steps.".into(),
        support,
        history: true,
        note: "This preview uses sample speech. Your microphone stays off.".into(),
    }
}

/// Geni's panel with the meeting that runs, beside a page.
pub fn beside(ui: &mut Ui, page: Rect) {
    let window = ui.ctx().content_rect().bottom();
    let rect = Rect::from_min_max(page.right_top(), pos2(page.right() + 377., window));
    let mut typed = LiveText::default();
    panel(ui, rect, &Live::Call(call(24)), &mut typed);
}

/// Geni's panel in its live mode.
fn panel(ui: &mut Ui, rect: Rect, page: &Live, typed: &mut LiveText) {
    let p = view::colors(ui);
    let window = rect.bottom();
    let room = Room {
        width: rect.width() - 1.,
        height: rect.height(),
        window,
        narrow: false,
    };
    let head = Head::Modes {
        live: true,
        call: matches!(page, Live::Call(_)),
        without: None,
    };
    let own = Body::Own(view::block().id("room").grow());
    let line = rect.with_max_x(rect.left() + 1.);
    ui.painter().rect_filled(line, 0, p.line);
    let inner = rect.with_min_x(rect.left() + 1.);
    let panel = geni(p, crate::geni::page(head, own), room);
    let seen = view::show::<GeniAction<()>>(ui, inner, panel);
    let left = seen.place("room").unwrap_or(inner);
    view::show(ui, left, live(p, page, typed, None, room));
    grip(ui.painter(), rect, p.border);
}

pub fn draw(studio: &Studio) {
    let account = || LiveSupport::Account("OpenAI · Work".into());
    let connect = || LiveSupport::Connect("Connect sample account".into());
    let asked = vec![
        Question {
            text: "Catch me up".into(),
            reply: Some(SUMMARY.into()),
        },
        Question {
            text: "Next steps".into(),
            reply: Some("Confirm the last export check before making a commitment. Ask for an owner and a deadline.".into()),
        },
    ];
    let lost = "Computer offline. Reconnect to resume. You can still take notes or finish.";
    let design = || LiveReady {
        meeting: "Storefront design review".into(),
        when: Some("Today · 11:00 – 11:45 AM".into()),
        people: Some((
            ["AM", "SR", "MC"]
                .map(|letters| (letters.to_owned(), sample::tone(letters)))
                .into(),
            "Work".into(),
        )),
        text: "Review the new welcome screen and decide on a headline.".into(),
        ..ready(account())
    };
    let on = |tab: LiveTab, seconds: u32| {
        Live::Call(LiveCall {
            tab,
            ..call(seconds)
        })
    };
    let (wide, middle, small) = ([1440., 900.], [1180., 760.], [900., 700.]);
    let on_notes = |tab: LiveTab, seconds: u32| {
        Live::Call(LiveCall {
            tab,
            ..notes(seconds)
        })
    };
    let states = [
        ("live-ready", wide, Live::Ready(design())),
        ("live-setup", wide, Live::Ready(ready(connect()))),
        ("live-free", wide, Live::Ready(ready(LiveSupport::Offer))),
        (
            "live-down",
            wide,
            Live::Ready(ready(LiveSupport::Down("OpenAI · Work".into()))),
        ),
        (
            "live-result",
            wide,
            Live::Call(LiveCall {
                quick: ["Catch me up", "Next steps", "Release status"]
                    .map(str::to_owned)
                    .into(),
                ..call(25)
            }),
        ),
        (
            "live-stuck",
            wide,
            Live::Call(LiveCall {
                state: "Paused".into(),
                paused: true,
                pausing: Some(false),
                notice: Some(LiveNotice {
                    text: "Live answers are unavailable. Your notes are safe.".into(),
                    warning: true,
                    help: Some("Continue with notes".into()),
                }),
                asks: false,
                ..call(24)
            }),
        ),
        ("notes-call", wide, on_notes(LiveTab::Transcript, 25)),
        ("notes-900", small, on_notes(LiveTab::Transcript, 25)),
        ("notes-tab", wide, on_notes(LiveTab::Notes, 0)),
        ("notes-finished", wide, Live::Finished(finished(false))),
        ("live-said", wide, Live::Finished(finished(true))),
        (
            "notes-recorded",
            wide,
            Live::Finished(LiveRecap {
                recap: LiveSummary::Nothing("Write down what you agreed on.".into(), false),
                follow_ups: Vec::new(),
                said: None,
                recording: LiveRecording::Ready(
                    "This computer has a recording of the meeting.".into(),
                    "Transcribe with OpenAI".into(),
                ),
                ..finished(false)
            }),
        ),
        ("live-setup-900", small, Live::Ready(ready(connect()))),
        (
            "live-again",
            wide,
            Live::Ready(LiveReady {
                meeting: "Meeting unavailable".into(),
                missing: true,
                when: None,
                people: None,
                text: "That meeting is unavailable. Choose another meeting or select an unscheduled meeting.".into(),
                ..ready(account())
            }),
        ),
        ("live-start", wide, on(LiveTab::Transcript, 0)),
        ("live-long", wide, on(LiveTab::Transcript, 65)),
        ("live-ask", wide, on(LiveTab::Ask, 0)),
        (
            "live-answers",
            wide,
            Live::Call(LiveCall {
                tab: LiveTab::Ask,
                questions: asked,
                ..call(25)
            }),
        ),
        ("live-notes", wide, on(LiveTab::Notes, 0)),
        (
            "live-paused",
            wide,
            Live::Call(LiveCall {
                state: "Paused".into(),
                paused: true,
                ..call(25)
            }),
        ),
        (
            "live-lost",
            wide,
            Live::Call(LiveCall {
                state: "Paused".into(),
                paused: true,
                pausing: Some(false),
                notice: Some(LiveNotice {
                    text: lost.into(),
                    warning: true,
                    help: None,
                }),
                hint: None,
                asks: false,
                ..call(24)
            }),
        ),
        (
            "live-finished",
            wide,
            Live::Finished(finished(false)),
        ),
        ("live-1180", middle, on(LiveTab::Transcript, 25)),
        ("live-900", small, on(LiveTab::Transcript, 25)),
    ];
    for (name, size, page) in states {
        let shot = if size == wide {
            desk(name)
        } else {
            sized(name, size)
        };
        let width = match size[0] {
            1440. => 377.,
            1180. => 330.,
            _ => 410.,
        };
        let rect = Rect::from_min_max(pos2(size[0] - width, 46.), pos2(size[0], size[1]));
        studio.shot(shot, |ctx| {
            view::page(ctx, |ui| {
                let mut typed = LiveText::default();
                if name == "live-lost" {
                    typed.question = "Who owns the last check?".into();
                }
                panel(ui, rect, &page, &mut typed);
            });
        });
    }
}
