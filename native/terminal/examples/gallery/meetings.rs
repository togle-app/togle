//! The Meetings page of the desktop with invented meetings and calls.
use super::super::{Shot, Studio, blocks, theme};
use blocks::{
    GeniMark,
    meetings::{
        AccessAccount, AccessForm, AccessList, AgendaGroup, AgendaList, AgendaRow, AgendaState,
        AnswerState, CallAgentsRow, CallAnswer, CallButton, CallList, CallMember, CallState,
        CallTab, CallView, DirectCard, DirectForm, EditorWorld, FollowUpRow, GiveAgent, GiveTask,
        GiveWorld, MeetingAnswer, MeetingChoice, MeetingEditor, MeetingFoot, MeetingPage,
        MeetingStage, MeetingState, MeetingTurn, OpenTask, Original, RecapEditor, RecordingsState,
        RecordingsView, SourcePicker, SourceWorld, TaskLink, Tint, agenda_width, show_calendar,
    },
};
use chrono::{Datelike, NaiveDate};
use eframe::egui::{CentralPanel, Context, Frame, Id, Rect, Stroke, Ui, UiBuilder, pos2, vec2};
use std::{cell::RefCell, path::PathBuf};
use togle_session::{
    MeetingSourceId, Provider,
    calls::{
        Call, CallHit, CallHitLine, CallLine, CallMeeting, CallNotes, CallRow, CallStatus, NamedBy,
        NotesState, NotesTemplate, Speaker, Voice,
    },
    planner::{
        Busy, Draft, Keeper, Recording,
        agenda::Clock,
        direct::{DirectCalendar, DirectState},
        sources::{SourceChoice, SourceKind, SourceList},
    },
};

/// Wednesday, 16 December 2026, 10:12 in Chicago.
const NOW: i64 = 1_797_437_520;
const PAGE: [f32; 2] = [1060., 720.];

fn clock() -> Clock {
    Clock {
        now: NOW,
        zone: chrono_tz::America::Chicago,
    }
}

fn today() -> NaiveDate {
    clock().today()
}

/// Draws one state in both themes. Each theme starts over.
struct Scene<'a> {
    name: &'static str,
    size: [f32; 2],
    presses: &'a [&'a str],
}

impl Scene<'_> {
    fn draw<S>(self, studio: &Studio, make: impl Fn() -> S, show: impl Fn(&mut S, &mut Ui)) {
        let shot = Shot {
            name: self.name,
            size: self.size,
            scale: 1.5,
            phone: false,
        };
        let state = RefCell::new((None, make()));
        studio.press(shot, self.presses, |ctx| {
            let dark = ctx.style().visuals.dark_mode;
            let mut state = state.borrow_mut();
            if state.0 != Some(dark) {
                *state = (Some(dark), make());
            }
            let fill = theme::palette(&ctx.style().visuals).surface;
            CentralPanel::default()
                .frame(Frame::NONE.fill(fill))
                .show(ctx, |ui| show(&mut state.1, ui));
        });
    }
}

pub fn draw(studio: &Studio) {
    agenda(studio);
    page(studio);
    editor(studio);
    sources(studio);
    calls(studio);
    dialogs(studio);
    calendars(studio);
}

fn row(key: u64, title: &str, detail: &str, time: &str, tint: Tint) -> AgendaRow<u64> {
    AgendaRow {
        key,
        title: title.into(),
        detail: detail.into(),
        time: time.into(),
        tint,
    }
}

fn groups() -> Vec<AgendaGroup<u64>> {
    vec![
        AgendaGroup {
            title: "Now".into(),
            rows: vec![row(
                1,
                "Menu review with the kitchen",
                "Google Calendar · owner@example.com · Live",
                "10:00 AM",
                Tint::Google,
            )],
        },
        AgendaGroup {
            title: "Next".into(),
            rows: vec![
                row(
                    2,
                    "Release check",
                    "Togle · This device · Brief ready",
                    "11:30 AM",
                    Tint::Togle,
                ),
                row(
                    3,
                    "Weekly plan and open questions for the new store",
                    "Outlook Calendar · 45 min",
                    "2:00 PM",
                    Tint::Outlook,
                ),
            ],
        },
        AgendaGroup {
            title: "Earlier".into(),
            rows: vec![row(
                4,
                "Standup",
                "Agent calendar · Notes",
                "9:00 AM",
                Tint::Agent,
            )],
        },
    ]
}

fn call_rows() -> Vec<CallRow> {
    let mut first = call().row();
    first.meeting = None;
    let mut second = Call::live(8, (NOW - 86_400) * 1000, None);
    second.status = CallStatus::Ended;
    second.ended_at = Some(second.started_at + 420_000);
    let mut second = second.row();
    second.names_to_confirm = 2;
    vec![first, second]
}

/// The list at the left and one page beside it, as the window draws them.
fn split(ui: &mut Ui, state: &mut AgendaState, selected: Option<u64>, right: impl FnOnce(&mut Ui)) {
    let page = ui.max_rect();
    let width = agenda_width(page.width()).unwrap_or(page.width());
    let list = Rect::from_min_size(page.min, vec2(width, page.height()));
    let mut left = ui.new_child(UiBuilder::new().max_rect(list));
    let rows = call_rows();
    let groups = groups();
    AgendaList {
        day: today(),
        today: today(),
        busy: &|day| day.day() % 3 != 0,
        groups: &groups,
        selected: selected.as_ref(),
        notice: None,
        calendars: &[Tint::Togle, Tint::Google, Tint::Outlook],
        connected: true,
        ready: true,
        live: false,
        records: true,
        calls: Some(CallList {
            clock: clock(),
            calls: Some(&rows),
            query: "",
            hits: None,
        }),
    }
    .show(&mut left, state);
    let colors = theme::palette(ui.visuals());
    let edge = list.right() - 0.5;
    ui.painter()
        .vline(edge, page.y_range(), Stroke::new(1_f32, colors.line));
    let rest = Rect::from_min_max(pos2(list.right(), page.top()), page.max);
    let mut rest = ui.new_child(UiBuilder::new().max_rect(rest));
    right(&mut rest);
}

fn agenda(studio: &Studio) {
    let scene = |name, presses| Scene {
        name,
        size: PAGE,
        presses,
    };
    let empty = |ui: &mut Ui| {
        let _ = ui;
    };
    scene("meetings-agenda", &[]).draw(studio, AgendaState::default, |state, ui| {
        split(ui, state, Some(2), empty);
    });
    let month: &[&str] = &["Go to date"];
    scene("meetings-month", month).draw(studio, AgendaState::default, |state, ui| {
        split(ui, state, None, empty);
    });
    let hits = [CallHit {
        call: 7,
        title: "Prices for the winter menu".into(),
        started_at: (NOW - 3_600) * 1000,
        lines: vec![CallHitLine {
            at: (NOW - 3_500) * 1000,
            who: "Sam".into(),
            text: "We raise the price of the noodles in January.".into(),
        }],
    }];
    let found = || {
        let mut state = AgendaState::default();
        state.search = Some("noodles".into());
        state
    };
    scene("meetings-search", &[]).draw(studio, found, |state, ui| {
        let rows = call_rows();
        let page = ui.max_rect();
        let list = Rect::from_min_size(page.min, vec2(318., page.height()));
        let mut left = ui.new_child(UiBuilder::new().max_rect(list));
        AgendaList::<u64> {
            day: today(),
            today: today(),
            busy: &|_| false,
            groups: &[],
            selected: None,
            notice: Some("Couldn’t check Work calendar. Showing the last check."),
            calendars: &[Tint::Togle],
            connected: false,
            ready: true,
            live: true,
            records: true,
            calls: Some(CallList {
                clock: clock(),
                calls: Some(&rows),
                query: "noodles",
                hits: Some(&hits),
            }),
        }
        .show(&mut left, state);
    });
}

const BRIEF: &str = "**Context**\nThe kitchen wants to change four dishes before January. The new prices are in the menu project.\n\n**Decisions needed**\n- Which dishes leave the menu\n- Who updates the printed menus\n\n**Questions to ask**\n1. When do the new noodles arrive?\n2. Do all five stores change on the same day?";

fn links(tasks: &[OpenTask]) -> TaskLink<'_> {
    TaskLink {
        linked: None,
        create: None,
        tasks,
        enabled: true,
    }
}

fn open_tasks() -> Vec<OpenTask> {
    ["Print the new menus", "Check the release notes"]
        .into_iter()
        .enumerate()
        .map(|(index, title)| OpenTask {
            id: index as u64,
            title: title.into(),
        })
        .collect()
}

fn page(studio: &Studio) {
    type State = (AgendaState, MeetingState);
    let make = || State::default();
    let guests = [
        "alex@example.com".to_owned(),
        "sam@example.com".to_owned(),
        "kim@example.com".to_owned(),
    ];
    let tasks = open_tasks();
    let turns = [MeetingTurn {
        question: "What should I ask first?".into(),
        answers: vec![MeetingAnswer {
            text: "Ask when the noodles arrive. The other decisions depend on it.".into(),
            ..MeetingAnswer::default()
        }],
    }];
    let choices = [
        MeetingChoice {
            choice: 0,
            label: "Share brief with paired devices",
            checked: Some(true),
            danger: false,
        },
        MeetingChoice {
            choice: 1,
            label: "Delete meeting",
            checked: None,
            danger: true,
        },
    ];
    let planned = |outdated| MeetingStage::Planned {
        brief: Some(BRIEF),
        cancelled: false,
        sources: 2,
        review: false,
        outdated,
    };
    let page = |stage, call, foot| MeetingPage {
        title: "Menu review with the kitchen",
        detail: "Google Calendar · Today · 11:30 AM – 12:15 PM",
        tint: Tint::Google,
        alone: false,
        can_edit: true,
        call,
        guests: Some(&guests),
        elsewhere: None,
        mark: GeniMark::Online { turning: false },
        ready: true,
        stage,
        task: Some(links(&tasks)),
        follow_up: TaskLink {
            create: Some("Add to Tasks"),
            ..links(&tasks)
        },
        turns: &[],
        pending: None,
        problem: None,
        foot,
        choices: &choices,
    };
    let composer = |ended, responding| MeetingFoot::Composer { ended, responding };
    let scene = |name, presses| Scene {
        name,
        size: PAGE,
        presses,
    };
    scene("meetings-brief", &[]).draw(studio, make, |state, ui| {
        split(ui, &mut state.0, Some(2), |ui| {
            let page = page(planned(false), CallButton::Start, composer(false, false));
            page.show(ui, Id::new("page"), &mut state.1, |_| ());
        });
    });
    scene("meetings-chat", &[]).draw(studio, make, |state, ui| {
        split(ui, &mut state.0, Some(2), |ui| {
            let page = MeetingPage {
                turns: &turns,
                pending: Some("And who decides about the prices?"),
                ..page(planned(true), CallButton::Start, composer(false, true))
            };
            page.show(ui, Id::new("page"), &mut state.1, |_| ());
        });
    });
    scene("meetings-options", &["Meeting options"]).draw(studio, make, |state, ui| {
        split(ui, &mut state.0, Some(2), |ui| {
            let stage = MeetingStage::Planned {
                brief: None,
                cancelled: false,
                sources: 0,
                review: false,
                outdated: false,
            };
            let foot = MeetingFoot::Guidance {
                text: "Connect AI for meeting chat and live answers.",
                button: "Set up Geni",
            };
            let page = page(stage, CallButton::Start, foot);
            page.show(ui, Id::new("page"), &mut state.1, |_| ());
        });
    });
    let follow_ups = [
        FollowUpRow {
            id: 1,
            text: "Send the new prices to every store",
        },
        FollowUpRow {
            id: 2,
            text: "Ask the printer for a date",
        },
    ];
    scene("meetings-over", &[]).draw(studio, make, |state, ui| {
        split(ui, &mut state.0, Some(4), |ui| {
            let stage = MeetingStage::Over {
                text: Some("We keep three of the four dishes. **Sam** sends the prices on Friday."),
                call: true,
                sources: Some(2),
                recap: Some("Review and share recap"),
                follow_ups: &follow_ups,
                brief: Some(BRIEF),
                earlier: &turns,
            };
            let page = page(stage, CallButton::Nothing, composer(true, false));
            page.show(ui, Id::new("page"), &mut state.1, |_| ());
        });
    });
    Scene {
        name: "meetings-narrow",
        size: [520., 720.],
        presses: &[],
    }
    .draw(studio, make, |state, ui| {
        let page = MeetingPage {
            alone: true,
            elsewhere: Some("Read only · Edit in your calendar"),
            ..page(planned(false), CallButton::Start, composer(false, false))
        };
        page.show(ui, Id::new("page"), &mut state.1, |_| ());
    });
}

fn editor(studio: &Studio) {
    let keepers = [
        (Keeper::Togle, "Togle · This device".to_owned()),
        (Keeper::Google, "Google Calendar".to_owned()),
    ];
    let start = NOW + 5 * 3_600;
    let busy = [Busy {
        key: 9_u64,
        title: "Weekly plan".into(),
        start: start + 600,
        minutes: 45,
        calendar: "Outlook Calendar".into(),
    }];
    let draft = |keeper, guests: &[&str]| Draft {
        title: "Menu review".into(),
        keeper,
        start: Some(start),
        minutes: 30,
        guests: guests.iter().map(|guest| (*guest).to_owned()).collect(),
    };
    let show = |editor: &mut MeetingEditor, ctx: &Context| {
        editor.show(
            ctx,
            &EditorWorld {
                clock: clock(),
                busy: &busy,
                own: None,
                keepers: &keepers,
                working: false,
                stale: false,
                problem: None,
            },
        );
    };
    let scene = |name, presses| Scene {
        name,
        size: [760., 620.],
        presses,
    };
    let new = || MeetingEditor::new(draft(Keeper::Togle, &[]), &clock());
    scene("meetings-new", &[]).draw(studio, new, |editor, ui| show(editor, ui.ctx()));
    let original = |guests: &[&str]| Original {
        id: 3,
        version: 2,
        draft: draft(Keeper::Google, guests),
    };
    let edit = || MeetingEditor::edit(original(&["alex@example.com"]), &clock());
    scene("meetings-edit", &[]).draw(studio, edit, |editor, ui| show(editor, ui.ctx()));
    let guests: &[&str] = &["alex@example.com"];
    let cancel = || MeetingEditor::cancel(original(guests), &clock());
    scene("meetings-cancel", &[]).draw(studio, cancel, |editor, ui| show(editor, ui.ctx()));
}

fn choices() -> Vec<SourceChoice> {
    let choice = |id, kind, provider, title: &str, detail: &str, summary: &str| SourceChoice {
        id,
        kind,
        provider,
        title: title.into(),
        detail: detail.into(),
        summary: summary.into(),
        at: NOW - 3_600,
        version: "1".into(),
    };
    vec![
        choice(
            MeetingSourceId::Agent(1),
            SourceKind::Coding,
            Some(Provider::Claude),
            "Menu prices",
            "Claude · menu",
            "The new prices are ready for review. Two dishes have no price yet.",
        ),
        choice(
            MeetingSourceId::Agent(2),
            SourceKind::Coding,
            Some(Provider::Codex),
            "Release notes",
            "Codex · Work · app",
            "The notes list nine changes.",
        ),
        choice(
            MeetingSourceId::Inbox(3),
            SourceKind::Email,
            None,
            "Noodle delivery",
            "Email · owner@example.com",
            "The supplier delivers on January 4.",
        ),
        choice(
            MeetingSourceId::Inbox(4),
            SourceKind::Slack,
            None,
            "Kitchen questions",
            "Slack · Work",
            "The kitchen asks who prints the menus.",
        ),
    ]
}

fn sources(studio: &Studio) {
    let list = SourceList {
        meeting: 2,
        version: 1,
        choices: choices(),
        selected: vec![MeetingSourceId::Agent(1)],
    };
    let scene = |name, presses| Scene {
        name,
        size: [900., 700.],
        presses,
    };
    let make = || SourcePicker::new(2);
    let show = |picker: &mut SourcePicker, ctx: &Context, guarded| {
        picker.show(
            ctx,
            &SourceWorld {
                list: Some(&list),
                title: "Menu review with the kitchen",
                calendar: "Google Calendar",
                tint: Tint::Google,
                brief: true,
                guarded,
                working: false,
                problem: None,
            },
        );
    };
    scene("meetings-sources", &[]).draw(studio, make, |picker, ui| {
        show(picker, ui.ctx(), false);
    });
    let chosen: &[&str] = &["Release notes"];
    scene("meetings-sources-chosen", chosen).draw(studio, make, |picker, ui| {
        show(picker, ui.ctx(), true);
    });
}

const NOTES: &str = "The kitchen keeps three of the four dishes and changes the prices in January.\n\n## Decisions\n- The spicy noodles stay on the menu [2:10]\n- All five stores change on the same day [6:42]\n\n## To do\n- [ ] You: Send the new prices to every store [7:15]\n- [ ] Sam: Ask the printer for a date [8:03]\n\n## Open questions\n- Who trains the new cooks?\n\n## Winter menu\nThe soup sells well on cold days. Two stores ran out twice.";

fn call() -> Call {
    let start = (NOW - 3_600) * 1000;
    let voice = |id: &str, name: &str| Voice {
        id: id.into(),
        name: Some(name.into()),
        named_by: Some(NamedBy::User),
        person: None,
    };
    let said = [
        (Speaker::Me, "Alex", 130, "Do we keep the spicy noodles?"),
        (
            Speaker::Them,
            "Sam",
            136,
            "Yes. They sell better than the rest.",
        ),
        (
            Speaker::Them,
            "Sam",
            142,
            "The soup can wait until February.",
        ),
        (
            Speaker::Me,
            "Alex",
            402,
            "Then all five stores change on the same day.",
        ),
        (
            Speaker::Them,
            "Kim",
            435,
            "Please send the prices to every store.",
        ),
        (
            Speaker::Them,
            "Sam",
            483,
            "I will ask the printer for a date.",
        ),
    ];
    let mut call = Call::live(
        7,
        start,
        Some(CallMeeting {
            id: 4,
            title: "Standup".into(),
        }),
    );
    call.title = "Prices for the winter menu".into();
    call.status = CallStatus::Ended;
    call.ended_at = Some(start + 1_380_000);
    call.lines = said
        .into_iter()
        .enumerate()
        .map(|(index, (speaker, name, at, text))| CallLine {
            id: index as u64,
            speaker,
            text: text.into(),
            at: start + at * 1000,
            end: start + (at + 5) * 1000,
            voice: Some(voice(name, name)),
        })
        .collect();
    call.marks = vec![start + 403_000];
    call.notes = Some(CallNotes {
        text: NOTES.into(),
        state: NotesState::Ready,
        template: NotesTemplate::Concise,
        at: Some(start + 1_500_000),
        by: Some("anthropic".into()),
        ..CallNotes::default()
    });
    call
}

fn give_tasks() -> Vec<GiveTask> {
    let task = |id, title: &str, provider, place: &str, reason| GiveTask {
        id,
        title: title.into(),
        provider: Some(provider),
        profile: None,
        place: place.into(),
        reason,
    };
    vec![
        task(1, "Menu prices", Provider::Claude, "menu · idle", None),
        task(2, "Release notes", Provider::Codex, "app · working", None),
        task(
            3,
            "Old printer script",
            Provider::Codex,
            "tools · idle",
            Some("It is signed out"),
        ),
    ]
}

fn calls(studio: &Studio) {
    let call = call();
    let tasks = give_tasks();
    let agents = [
        GiveAgent {
            provider: Provider::Claude,
            profile: "default".into(),
            label: "Claude".into(),
        },
        GiveAgent {
            provider: Provider::Codex,
            profile: "work".into(),
            label: "Codex · Work".into(),
        },
    ];
    let folders = [PathBuf::from("/work/menu"), PathBuf::from("/work/app")];
    let members = [
        CallMember {
            session: 1,
            label: "Menu prices (Claude)".into(),
            hint: "Got the call today at 9:41 AM".into(),
            ticked: true,
        },
        CallMember {
            session: 2,
            label: "Release notes (Codex)".into(),
            hint: "Got the call today at 9:41 AM".into(),
            ticked: false,
        },
    ];
    let answers = [
        CallAnswer {
            ask: 1,
            session: 1,
            agent: "Menu prices (Claude)".into(),
            question: "Which prices are missing?".into(),
            state: AnswerState::Answered,
            text: Some("Two dishes have no price yet:\n- Dumplings\n- Cold noodles".into()),
        },
        CallAnswer {
            ask: 1,
            session: 2,
            agent: "Release notes (Codex)".into(),
            question: "Which prices are missing?".into(),
            state: AnswerState::Working,
            text: None,
        },
    ];
    let todos = ["Send the new prices to every store".to_owned()];
    let view = |agents_on: bool| CallView {
        call: &call,
        lines: call.lines.len(),
        clock: clock(),
        writer: Some("plan"),
        todos: &todos,
        busy: false,
        message: agents_on.then_some((true, "Sent to Menu prices (Claude).")),
        give: GiveWorld {
            tasks: Some(&tasks),
            agents: &agents,
            folders: &folders,
            busy: false,
        },
        agents: agents_on.then_some(CallAgentsRow {
            members: &members,
            answers: &answers,
            busy: false,
            message: None,
        }),
        names: 0,
    };
    let scene = |name, size, presses| Scene {
        name,
        size,
        presses,
    };
    let make = CallState::default;
    scene("meetings-call", PAGE, &[]).draw(studio, make, |state, ui| {
        view(false).show(ui, Id::new("call"), state);
    });
    let transcript = || {
        let mut state = CallState::default();
        state.tab = CallTab::Transcript;
        state
    };
    scene("meetings-transcript", PAGE, &[]).draw(studio, transcript, |state, ui| {
        view(false).show(ui, Id::new("call"), state);
    });
    scene("meetings-call-agents", PAGE, &[]).draw(studio, make, |state, ui| {
        view(true).show(ui, Id::new("call"), state);
    });
    let give: &[&str] = &["Give to an agent", "Menu prices", "New task"];
    scene("meetings-give", PAGE, give).draw(studio, make, |state, ui| {
        view(false).show(ui, Id::new("call"), state);
    });
    let rename = || CallState::renaming("Prices for the winter menu");
    scene("meetings-call-narrow", [520., 620.], &[]).draw(studio, rename, |state, ui| {
        view(false).show(ui, Id::new("call"), state);
    });
}

fn dialogs(studio: &Studio) {
    let todos = ["Send the new prices to every store".to_owned()];
    let recap = || {
        RecapEditor::new(
            4,
            2,
            None,
            Some("We keep three of the four dishes."),
            &todos,
        )
    };
    Scene {
        name: "meetings-recap",
        size: [760., 620.],
        presses: &[],
    }
    .draw(studio, recap, |editor, ui| {
        editor.show(ui.ctx(), Some(2), false, None);
    });
    let rows = [
        Recording {
            meeting: 4,
            clip: 1,
            title: "Standup".into(),
            at: NOW - 4_000,
            seconds: 754,
        },
        Recording {
            meeting: 2,
            clip: 1,
            title: "Release check with a rather long name that has to be cut".into(),
            at: NOW - 90_000,
            seconds: 61,
        },
    ];
    let removing: &[&str] = &["Remove recording Release"];
    Scene {
        name: "meetings-recordings",
        size: [760., 420.],
        presses: removing,
    }
    .draw(studio, RecordingsState::default, |state, ui| {
        RecordingsView {
            clock: clock(),
            rows: Some(&rows),
            playing: Some((4, 1)),
            busy: false,
            problem: None,
        }
        .show(ui.ctx(), state);
    });
}

fn calendars(studio: &Studio) {
    type State = (DirectForm, DirectForm, AccessForm, bool);
    let google = DirectCalendar {
        keeper: Keeper::Google,
        state: DirectState::Connected,
        configured: false,
        account: Some("owner@example.com".into()),
        synced_at: Some(NOW - 240),
        problem: None,
    };
    let outlook = DirectCalendar {
        keeper: Keeper::Outlook,
        state: DirectState::Off,
        configured: false,
        account: None,
        synced_at: None,
        problem: None,
    };
    let accounts = [
        AccessAccount {
            key: "work".into(),
            label: "Codex · Work · Studio PC".into(),
        },
        AccessAccount {
            key: "claude:default".into(),
            label: "Claude · Studio PC".into(),
        },
    ];
    let allowed = ["work".to_owned()];
    let presses: &[&str] = &["Set up connection", "Agent profiles", "Claude"];
    Scene {
        name: "meetings-calendars",
        size: [460., 560.],
        presses,
    }
    .draw(studio, State::default, |state, ui| {
        let place = ui.max_rect().shrink(22.);
        ui.scope_builder(UiBuilder::new().max_rect(place), |ui| {
            show_calendar(
                ui,
                Tint::Google,
                "Google Calendar · owner@example.com",
                &mut state.3,
            );
            ui.add_space(12.);
            let card = |calendar| DirectCard {
                calendar,
                clock: clock(),
                busy: false,
            };
            card(&google).show(ui, Id::new("google"), &mut state.0);
            ui.add_space(12.);
            AccessList {
                account: "owner@example.com",
                accounts: &accounts,
                allowed: &allowed,
                revision: "1",
                busy: false,
            }
            .show(ui, Id::new("access"), &mut state.2);
            ui.add_space(20.);
            card(&outlook).show(ui, Id::new("outlook"), &mut state.1);
        });
    });
}
