//! What this computer has about a meeting besides its notes: recordings,
//! questions to Geni and the agent that prepares it.
use super::{
    CalendarAction, CalendarField, MeetingAction, Pages, Part, Writing, boxed, pager, writing,
};
use crate::{
    theme::Palette,
    ui::Symbol,
    view::{self, *},
};
use egui::WidgetType;
use taffy::prelude::AlignItems;

/// One of the cards below the notes for a meeting.
pub enum More {
    Recordings(Recordings),
    Questions(Questions),
    Worker(Worker),
}

#[derive(Default)]
pub struct Recordings {
    /// What the computer says about its microphone.
    pub notice: Option<String>,
    /// What this computer can write down, or how far it is.
    pub writing: Option<Writing>,
    pub clips: Vec<Clip>,
}

pub struct Clip {
    /// Such as "Recording 1 · 2 h 14 min · 774 MB".
    pub title: String,
    pub play: Play,
    /// Where a long one is while it plays, such as "12:40 of 2:14:00".
    pub place: Option<String>,
    pub transcribe: Transcribe,
    /// What was said, with a line above it that says where it came from.
    pub text: Option<(Option<String>, String)>,
    /// The page of these words, when they have several.
    pub pages: Option<Pages>,
    pub remove: Remove,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Remove {
    Ready,
    /// The computer still works with it.
    Not,
    /// The page asks whether it can go. It scrolls there once.
    Asks {
        appears: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Play {
    Ready,
    /// Something else plays or records, or there is nothing in it.
    Not,
    Playing,
    /// It plays for another window.
    Elsewhere,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transcribe {
    Ready,
    /// This computer can write down this one alone, and maybe an account.
    Local {
        online: bool,
    },
    Not,
    Working,
    Done,
}

/// Questions about a meeting. The answers stay on this computer.
#[derive(Default)]
pub struct Questions {
    /// What someone asked, and what Geni said.
    pub turns: Vec<(String, Option<String>)>,
    /// There are earlier ones.
    pub earlier: bool,
    /// What can go along with the next question, and whether it does.
    pub along: Vec<(String, bool)>,
    /// Geni works on an answer.
    pub waiting: bool,
}

/// An agent that prepares a meeting with a run of its own.
#[derive(Default)]
pub struct Worker {
    /// The chosen agent, or "Choose an agent". The caller shows the list at
    /// the key "worker".
    pub agent: String,
    pub ready: bool,
    pub running: bool,
    /// What its last run said.
    pub notice: Option<String>,
    /// Its run can be opened.
    pub run: bool,
    pub devices: Option<Devices>,
}

/// Whether paired computers can ask for the preparation.
pub struct Devices {
    pub on: bool,
    pub enabled: bool,
    pub notes: Vec<String>,
}

fn act(action: MeetingAction) -> CalendarAction {
    CalendarAction::Meeting(action)
}

pub(super) fn more<'a>(
    p: &'static Palette,
    more: &'a [More],
    question: &'a mut String,
    asking: bool,
) -> Vec<Part<'a>> {
    let mut question = Some(question);
    let mut cards = Vec::new();
    for one in more {
        match one {
            More::Recordings(one) => cards.push(recordings(p, one)),
            More::Questions(one) => {
                if let Some(question) = question.take() {
                    cards.push(questions(p, one, question, asking));
                }
            }
            More::Worker(one) => cards.push(worker(p, one)),
        }
    }
    cards
}

fn title<'a>(p: &'static Palette, words: &str) -> Part<'a> {
    strong(p, words).px(13.5).line_px(22.2)
}

/// A quiet line between two things of a card.
fn rule<'a>(p: &'static Palette) -> Part<'a> {
    block().h(1.).fill(p.hair).m((12., 0.))
}

fn recordings<'a>(p: &'static Palette, one: &'a Recordings) -> Part<'a> {
    let clips = one.clips.iter().enumerate().map(|(at, clip)| {
        let play = match clip.play {
            Play::Playing | Play::Elsewhere => {
                btn_with(p, Look::Quiet, Symbol::Pause, "Stop playback")
                    .disabled(clip.play == Play::Elsewhere)
                    .on(act(MeetingAction::StopPlaying))
            }
            play => btn_with(p, Look::Quiet, Symbol::Play, "Play")
                .disabled(play == Play::Not)
                .on(act(MeetingAction::Play(at))),
        };
        let write = match clip.transcribe {
            Transcribe::Done | Transcribe::Not => None,
            Transcribe::Local { online } => Some(
                row()
                    .wrap()
                    .gap(8.)
                    .kid(
                        btn(p, Look::Soft, "Transcribe locally")
                            .on(act(MeetingAction::TranscribeLocally(at))),
                    )
                    .kid_if(online, || {
                        btn(p, Look::Quiet, "Transcribe with OpenAI")
                            .on(act(MeetingAction::Transcribe(at)))
                    }),
            ),
            Transcribe::Working => Some(row().gap(7.).px(12.5).ink(p.muted).kids([
                state_mark(p, State::Working, 15., 0.),
                text("Transcribing…"),
            ])),
            Transcribe::Ready => Some(
                btn(p, Look::Quiet, "Transcribe with OpenAI")
                    .on(act(MeetingAction::Transcribe(at))),
            ),
        };
        let said = clip.text.as_ref().map(|(from, words)| {
            block()
                .mt(6.)
                .maybe(from.as_ref().map(|from| small(p, from).mb(4.)))
                .kid(
                    text(words)
                        .px(13.5)
                        .line(1.55)
                        .ink(p.body)
                        .words(Wrap::Normal)
                        .selectable(),
                )
                .maybe(clip.pages.map(|pages| {
                    let turn = |to| act(MeetingAction::Page(Some(at), to));
                    pager(p, pages, turn).mt(8.)
                }))
        });
        let place = clip.place.as_ref().map(|place| {
            let skip = |words, on| btn(p, Look::Quiet, words).on(act(MeetingAction::Skip(at, on)));
            row().wrap().gap(8.).mt(6.).kids([
                small(p, place),
                space(),
                skip("Back 5 min", false),
                skip("Forward 5 min", true),
            ])
        });
        let name = format!("Remove recording {}", at + 1);
        let bin = btn_icon(p, Look::Quiet, Symbol::Trash, 16., name)
            .disabled(clip.remove != Remove::Ready)
            .on(act(MeetingAction::Remove(at)));
        let asks = match clip.remove {
            Remove::Asks { appears } => Some(appears),
            Remove::Ready | Remove::Not => None,
        };
        let asks = asks.map(|appears| {
            let words = "This removes the recording and its transcript from this computer.";
            let choice = row().wrap().gap(8.).mt(8.).kids([
                btn(p, Look::Quiet, "Keep recording").on(act(MeetingAction::KeepIt)),
                btn(p, Look::Danger, "Remove recording").on(act(MeetingAction::RemoveIt)),
            ]);
            block()
                .mt(6.)
                .when(appears, El::nearest)
                .kids([small(p, words), choice])
        });
        block()
            .kid_if(at > 0, || rule(p))
            .kid(row().gap(8.).kids([
                strong(p, &clip.title).px(13.).min_w(0.).grow(),
                play.no_shrink(),
                bin.no_shrink(),
            ]))
            .maybe(write.map(|step| row().wrap().gap(8.).mt(4.).kid(step)))
            .maybe(asks)
            .maybe(place)
            .maybe(said)
    });
    boxed(p)
        .id("recordings")
        .kid(title(p, "Recordings · This device"))
        .maybe(
            one.notice
                .as_ref()
                .map(|words| small(p, words).mt(6.).ink(p.warn)),
        )
        .maybe(one.writing.as_ref().map(|one| {
            let write = |action| act(MeetingAction::Writing(action));
            writing(p, one, write).mt(10.)
        }))
        .kid(block().mt(10.).kids(clips))
}

fn questions<'a>(
    p: &'static Palette,
    one: &'a Questions,
    question: &'a mut String,
    asking: bool,
) -> Part<'a> {
    let ready = !one.waiting && !question.trim().is_empty();
    let turns = one.turns.iter().map(|(asked, answer)| {
        block()
            .kid(text(asked).font(14., 600).line(1.5).ink(p.ink))
            .maybe(answer.as_ref().map(|answer| {
                text(answer)
                    .px(14.)
                    .line(1.55)
                    .ink(p.body)
                    .mt(4.)
                    .words(Wrap::Normal)
                    .selectable()
            }))
            .kid_if(answer.is_none(), || {
                row().gap(8.).mt(6.).px(13.).ink(p.muted).kids([
                    state_mark(p, State::Working, 16., 0.),
                    text("Geni is looking…"),
                ])
            })
            .kid(rule(p))
    });
    let along = one.along.iter().enumerate().map(|(at, (words, on))| {
        row()
            .gap(9.)
            .px(13.)
            .ink(p.muted)
            .kids([checkbox(p, *on, 15., p.accent), text(words)])
            .role(WidgetType::Checkbox)
            .label(words)
            .selected(*on)
            .on(act(MeetingAction::Include(at)))
    });
    boxed(p)
        .id("questions")
        .kid(title(p, "Questions · This device"))
        .kid_if(one.earlier, || {
            view::earlier(p, "questions", false, false, act(MeetingAction::Earlier)).mt(10.)
        })
        .kid(block().mt(10.).kids(turns))
        .kid_if(!one.along.is_empty(), || {
            col().align(AlignItems::START).gap(8.).mb(12.).kids(along)
        })
        .kid(field(p, asking).pad((5., 6., 5., 12.)).kids([
            input(
                p,
                CalendarField::Question.id(),
                question,
                "Ask about this meeting",
                13.5,
            ),
            btn_send(p, "Send question", ready).on(act(MeetingAction::Ask)),
        ]))
}

fn worker<'a>(p: &'static Palette, one: &'a Worker) -> Part<'a> {
    let button = if one.running {
        "Preparing…"
    } else {
        "Prepare meeting"
    };
    let devices = one.devices.as_ref().map(|devices| {
        let words = "Allow paired devices to prepare this meeting";
        block().kid(rule(p)).kid(
            flex().align(AlignItems::START).gap(12.).kids([
                block()
                    .grow()
                    .kid(text(words).font(13.5, 560).line(1.5).ink(p.ink))
                    .kids(devices.notes.iter().map(|note| small(p, note).mt(4.))),
                toggle(p, devices.on, words)
                    .disabled(!devices.enabled)
                    .on(act(MeetingAction::Devices)),
            ]),
        )
    });
    boxed(p)
        .id("agent")
        .kid(title(p, "Prepare with one of your agents"))
        .kid(
            text("The agent gets the summaries of the sources that you chose.")
                .px(13.5)
                .line(1.55)
                .ink(p.muted)
                .m((6., 0., 12.)),
        )
        .kid(
            row()
                .wrap()
                .gap(9.)
                .kid(
                    block()
                        .w(250.)
                        .kid(select(p, "Agent", &one.agent, 13.).id("worker")),
                )
                .kid(
                    btn(p, Look::Soft, button)
                        .disabled(!one.ready || one.running)
                        .on(act(MeetingAction::Work)),
                )
                .kid_if(one.run, || {
                    btn_with(p, Look::Quiet, Symbol::ArrowNe, "Open run")
                        .on(act(MeetingAction::OpenRun))
                }),
        )
        .maybe(one.notice.as_ref().map(|words| small(p, words).mt(8.)))
        .maybe(devices)
}
