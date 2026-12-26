//! A meeting while it runs, in the panel of Geni: what was said, questions
//! that only the person here sees, and private notes. Before it, what will
//! start, and after it the recap.
use super::{
    calendar::{DOWN, FollowUp, SILENT, Said, Writing, WritingAction, follow_step, said, writing},
    geni::Room,
    route,
};
use crate::{theme::Palette, ui::Symbol, view::*};
use egui::{Color32, Context, Id};
use taffy::prelude::{AlignItems, AlignSelf, JustifyContent};

/// What someone did with the meeting that runs. Numbers are places in the
/// lists that the caller gave.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LiveAction {
    /// Starts live support.
    Start,
    /// Starts notes. They need no account.
    Notes,
    /// Leads to where someone connects the account that listens.
    Connect,
    /// Shows the account that listens.
    Manage,
    /// Shows what private answers belong to.
    Offer,
    /// Shows the meetings that are over.
    History,
    Pause,
    Finish,
    /// Does what the button in a warning says.
    Help,
    Tab(LiveTab),
    /// Asks what one of the short buttons says.
    Quick(usize),
    Send,
    /// Turns a follow-up into a task, or opens that task.
    FollowUp(usize),
    /// Adds a follow-up to a task that is there already.
    LinkTask(usize),
    /// Opens what was said, or closes it.
    Said,
    /// Shows another page of it.
    Page(u32),
    /// Sends a recording to OpenAI.
    Transcribe,
    /// Uses the installed speech model without uploading the recording.
    /// This computer or an account writes down the last meeting.
    Writing(WritingAction),
    /// Has Geni write the recap once more.
    Draft,
    /// Writes the recap, or changes it before it is saved.
    Write,
    /// Saves the recap as it stands there.
    Save,
    /// Shows what this computer keeps of the meeting.
    Private,
    /// Goes on to the next meeting.
    New,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LiveTab {
    #[default]
    Transcript,
    Ask,
    Notes,
}

pub enum Live {
    Ready(LiveReady),
    Call(LiveCall),
    Finished(LiveRecap),
}

/// What will start.
pub struct LiveReady {
    /// The meeting that someone chose.
    pub meeting: String,
    /// It is gone.
    pub missing: bool,
    /// Such as "Today · 9:30 – 9:45 AM".
    pub when: Option<String>,
    /// The faces and the name of its calendar.
    pub people: Option<(Vec<(String, Color32)>, String)>,
    pub text: String,
    /// What someone gets from it.
    pub intro: String,
    pub support: LiveSupport,
    /// There are meetings that are over.
    pub history: bool,
    pub note: String,
}

/// Who listens to the meeting. Notes can start with all of them but the last.
pub enum LiveSupport {
    /// An account, such as "OpenAI · Work".
    Account(String),
    /// Nobody yet. The words are on the button that connects an account.
    Connect(String),
    /// This account does not work now.
    Down(String),
    /// The Togle account doesn't include private answers, or nobody could
    /// check it.
    Offer,
    /// This computer has no microphone for it, and why.
    Never(String),
}

pub struct LiveCall {
    pub title: String,
    /// Such as "Live" or "Paused".
    pub state: String,
    pub paused: bool,
    /// Such as "00:25".
    pub clock: String,
    /// Whether it can pause or go on now. None where only another window can.
    pub pausing: Option<bool>,
    pub faces: Vec<(String, Color32)>,
    /// Who listens to what, such as "OpenAI · Studio microphone".
    pub source: String,
    /// It has private answers, and not only notes.
    pub answers: bool,
    pub notice: Option<LiveNotice>,
    pub tab: LiveTab,
    pub speech: Vec<Speech>,
    /// What stands in an empty transcript: its title and a text.
    pub silence: (String, String),
    pub questions: Vec<Question>,
    /// What someone could ask now, without quotes.
    pub hint: Option<String>,
    /// The short buttons.
    pub quick: Vec<String>,
    /// Someone can ask now.
    pub asks: bool,
    /// Why nobody can, when the warning above doesn't say it.
    pub deaf: Option<String>,
}

/// Something about the meeting that someone has to know.
pub struct LiveNotice {
    pub text: String,
    /// It keeps the meeting from going on.
    pub warning: bool,
    /// The button that helps, such as "Review Studio".
    pub help: Option<String>,
}

pub struct Speech {
    /// The face and the name, when it is known who said it.
    pub who: Option<(String, Color32)>,
    pub name: String,
    /// Such as "00:05".
    pub time: String,
    pub text: String,
}

pub struct Question {
    pub text: String,
    /// None while the answer is on its way.
    pub reply: Option<String>,
}

pub struct LiveRecap {
    /// Such as "Meeting finished · 00:24".
    pub state: String,
    pub title: String,
    pub recap: LiveSummary,
    /// What did not work with it.
    pub problem: Option<String>,
    pub follow_ups: Vec<FollowUp>,
    pub notes: Option<String>,
    pub said: Option<Said>,
    pub recording: LiveRecording,
    /// This computer keeps questions, notes or a recording of it.
    pub private: bool,
}

/// A recording that nobody wrote down yet.
pub enum LiveRecording {
    /// There is none.
    Nothing,
    /// Something about it, and the words on the button that has it written
    /// down.
    Ready(String, String),
    /// How far this computer is with it, and what someone can do.
    Here(Writing),
    /// Nobody spoke.
    Silent,
    /// Why that can't happen now, and the words on the button that leads to
    /// the accounts.
    Unable(String, String),
    /// It is written down now.
    Working,
}

/// How far the recap is.
pub enum LiveSummary {
    /// It is saved.
    Saved(String),
    /// Someone has to review it first.
    Draft(String),
    /// Geni writes it.
    Working(String),
    /// There is none, and why. The bool says that Geni can write one.
    Nothing(String, bool),
}

/// What someone types beside a meeting.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LiveText {
    pub question: String,
    pub notes: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LiveField {
    Question,
    Notes,
}

impl LiveField {
    pub fn id(self) -> Id {
        Id::new(("live meeting", self))
    }
}

type Part<'a> = El<'a, LiveAction>;

/// The part of Geni's panel below its header. The list of the meetings opens
/// at the key "live-meeting". `room` is the one of the whole panel.
pub fn live<'a>(
    p: &'static Palette,
    page: &'a Live,
    typed: &'a mut LiveText,
    focused: Option<LiveField>,
    room: Room,
) -> Part<'a> {
    let body = |gap: f32, kids: Vec<Part<'a>>| {
        col()
            .id("live")
            .align(AlignItems::STRETCH)
            .grow()
            .scroll()
            .gap(gap)
            .pad(if room.height <= 670. { 12. } else { 18. })
            .px(13.5)
            .kids(kids)
    };
    match page {
        Live::Ready(one) => body(12., ready(p, one, room.window <= 790.)),
        Live::Finished(one) => body(15., finished(p, one)),
        Live::Call(one) => call(p, one, typed, focused, [room.width, room.height]),
    }
}

/// `.live-card`.
fn card<'a>(p: &'static Palette) -> Part<'a> {
    col()
        .align(AlignItems::STRETCH)
        .fixed()
        .gap(14.)
        .pad(17.)
        .radius(13.)
        .fill(p.paper)
        .border(1., p.line)
}

fn body_text<'a>(p: &'static Palette, words: impl Into<String>) -> Part<'a> {
    text(words).weight(440).line(1.55).ink(p.body)
}

/// A button that is as wide as what holds it.
fn wide(el: Part<'_>) -> Part<'_> {
    el.css(|css| css.justify_self = None)
}

/// `.note` below a card.
fn note<'a>(p: &'static Palette, words: &str, weight: u16) -> Part<'a> {
    row()
        .fixed()
        .align(AlignItems::START)
        .gap(7.)
        .font(12.5, weight)
        .line(1.5)
        .ink(p.muted)
        .kids([icon(Symbol::Lock, 17.).mt(2.), text(words)])
}

/// `h3` in a card.
fn title<'a>(p: &'static Palette, words: &str) -> Part<'a> {
    h3(p, words).px(14.).line(1.36).mb(-8.)
}

fn ready<'a>(p: &'static Palette, one: &'a LiveReady, low: bool) -> Vec<Part<'a>> {
    let intro = col()
        .fixed()
        .align(AlignItems::CENTER)
        .text_align(egui::Align::Center)
        .pad((7., 6., 0.))
        .kid_if(!low, || {
            flex()
                .center()
                .square(50.)
                .fixed()
                .radius(16.)
                .mb(11.)
                .fill(p.tint)
                .ink(p.accent)
                .kid(icon(Symbol::Mic, 24.))
        })
        .kids([
            h2(p, "Meeting support").px(19.),
            text(&one.intro).line(1.6).weight(440).ink(p.muted).mt(7.),
        ]);
    let choice = col().align(AlignItems::STRETCH).kids([
        text("Meeting").font(13., 580).line(1.48).mb(7.),
        super::calendar::drop_list(p, "live-meeting", "Meeting", &one.meeting, false),
    ]);
    let line = || row().font(12., 450).line(1.45).ink(p.muted);
    let people = one.people.as_ref().map(|(faces, calendar)| {
        line().kids([people(p, faces.iter().cloned(), 25.), text(calendar)])
    });
    let mut card = card(p);
    if low {
        card = card.gap(10.).pad(13.);
    } else {
        card = card.gap(12.);
    }
    let card = card
        .kid(choice)
        .maybe(
            one.when
                .as_ref()
                .map(|when| line().kids([icon(Symbol::Clock, 17.), text(when)])),
        )
        .maybe(people)
        .kid_if(!one.text.is_empty(), || {
            if one.missing {
                route::warning(p, &one.text).ink(p.body)
            } else {
                body_text(p, &one.text)
            }
        })
        .kids(support(p, one));
    let history = one.history.then(|| {
        btn_with(p, Look::Text, Symbol::History, "Live session history")
            .fixed()
            .align_self(AlignSelf::CENTER)
            .on(LiveAction::History)
    });
    let mut parts = vec![intro, card];
    parts.extend(history);
    parts.push(note(p, &one.note, 450));
    parts
}

/// `MeetingActions` in the panel: who listens, and what can start.
fn support<'a>(p: &'static Palette, one: &'a LiveReady) -> Vec<Part<'a>> {
    let button = |look, symbol, words: &str, action| {
        wide(btn_with(p, look, symbol, words))
            .disabled(one.missing)
            .on(action)
    };
    let provider = |name: &'a String| {
        row().pad((8., 0., 0.)).border_t(1., p.line).px(13.).kids([
            icon(Symbol::Mic, 16.),
            strong(p, name).grow(),
            btn(p, Look::Text, "Manage").on(LiveAction::Manage),
        ])
    };
    let notes = |look| button(look, Symbol::Mic, "Start notes", LiveAction::Notes);
    match &one.support {
        LiveSupport::Account(name) => vec![
            provider(name),
            button(
                Look::Primary,
                Symbol::Video,
                "Start live support",
                LiveAction::Start,
            ),
            notes(Look::Outline),
        ],
        LiveSupport::Connect(words) => vec![
            title(p, "Connect live AI"),
            body_text(
                p,
                "For private answers, connect a meeting AI account. You can start notes without one.",
            ),
            wide(btn_with(p, Look::Primary, Symbol::Plug, words)).on(LiveAction::Connect),
            notes(Look::Outline),
        ],
        LiveSupport::Down(name) => vec![provider(name), notes(Look::Primary), small(p, DOWN)],
        LiveSupport::Offer => vec![
            notes(Look::Primary),
            wide(btn_with(p, Look::Text, Symbol::Lock, "Ask privately")).on(LiveAction::Offer),
        ],
        LiveSupport::Never(why) => vec![
            route::warning(p, why).m(0.),
            notes(Look::Primary).disabled(true),
        ],
    }
}

/// A meeting that is over, in the list of all of them.
pub struct LiveSession {
    pub title: String,
    /// When it was.
    pub about: String,
}

/// What someone did in that list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionsAction {
    Open(usize),
    Close,
}

/// "Live session history".
pub fn live_sessions<'a>(
    p: &'static Palette,
    rows: &'a [LiveSession],
) -> Dialog<'a, SessionsAction> {
    let all = rows.iter().enumerate().map(|(at, one)| {
        press(p)
            .css(|css| css.justify_self = None)
            .justify(JustifyContent::FLEX_START)
            .gap(11.)
            .pad(11.)
            .radius(9.)
            .border(1., p.line)
            .fill(p.paper)
            .kids([
                icon(Symbol::Mic, 17.).ink(p.accent),
                block()
                    .grow()
                    .kids([strong(p, &one.title), small(p, &one.about)]),
                icon(Symbol::Right, 15.).ink(p.muted),
            ])
            .label(&one.title)
            .on(SessionsAction::Open(at))
    });
    let about = "Private questions and notes stay on this desktop.";
    Dialog {
        title: "Live sessions".to_owned(),
        width: 478.,
        body: col()
            .align(AlignItems::STRETCH)
            .gap(9.)
            .kid(para(about).ink(p.muted).mb(4.))
            .kids(all),
        footer: vec![btn(p, Look::Plain, "Close").on(SessionsAction::Close)],
        close: SessionsAction::Close,
    }
}

/// `.live-tag`.
fn tag<'a>(ink: Color32) -> Part<'a> {
    row().gap(8.).font(12., 630).ink(ink)
}

fn finished<'a>(p: &'static Palette, one: &'a LiveRecap) -> Vec<Part<'a>> {
    let mut recap = card(p).kid(title(p, "Recap"));
    let button = |look, symbol, words: &str, action| btn_with(p, look, symbol, words).on(action);
    let write = |words: &str| button(Look::Text, Symbol::Pencil, words, LiveAction::Write);
    let mut below = Vec::new();
    match &one.recap {
        LiveSummary::Saved(words) => recap = recap.kid(body_text(p, words)),
        LiveSummary::Draft(words) => {
            recap = recap.kid(body_text(p, words));
            below = vec![
                button(Look::Primary, Symbol::Check, "Save recap", LiveAction::Save),
                write("Edit"),
            ];
        }
        LiveSummary::Working(words) => {
            recap = recap.kid(row().gap(8.).ink(p.accent).kids([
                state_mark(p, State::Working, 17., 0.),
                text(words).weight(440).line(1.55),
            ]));
        }
        LiveSummary::Nothing(words, geni) => {
            recap = recap.kid(body_text(p, words));
            if *geni {
                let words = "Draft with Geni";
                below.push(button(
                    Look::Soft,
                    Symbol::GeniSpark,
                    words,
                    LiveAction::Draft,
                ));
            }
            below.push(write("Write recap"));
        }
    }
    if let Some(problem) = &one.problem {
        recap = recap.kid(route::warning(p, problem));
    }
    if !one.follow_ups.is_empty() {
        recap = recap.kid(title(
            p,
            if one.follow_ups.len() == 1 {
                "Suggested follow-up"
            } else {
                "Suggested follow-ups"
            },
        ));
    }
    for (at, one) in one.follow_ups.iter().enumerate() {
        let (add, link) = (LiveAction::FollowUp(at), LiveAction::LinkTask(at));
        recap = recap
            .kid(body_text(p, &one.text))
            .maybe(follow_step(p, &one.step, add, link));
    }
    if !below.is_empty() {
        recap = recap.kid(row().wrap().kids(below));
    }
    let apart = || {
        col()
            .align(AlignItems::START)
            .gap(8.)
            .pad((12., 0., 0.))
            .border_t(1., p.line)
    };
    recap = recap.maybe(
        one.said
            .as_ref()
            .map(|one| said(p, one, LiveAction::Said, LiveAction::Page)),
    );
    recap = match &one.recording {
        LiveRecording::Nothing => recap,
        LiveRecording::Ready(note, words) => recap.kid(apart().kids([
            small(p, note),
            button(Look::Outline, Symbol::File, words, LiveAction::Transcribe),
        ])),
        LiveRecording::Here(one) => recap.kid(apart().kid(writing(p, one, LiveAction::Writing))),
        LiveRecording::Silent => recap.kid(apart().kid(small(p, SILENT))),
        LiveRecording::Unable(why, words) => recap.kid(apart().kids([
            small(p, why),
            btn_with(p, Look::Text, Symbol::Plug, words).on(LiveAction::Connect),
        ])),
        LiveRecording::Working => {
            recap.kid(apart().kid(row().gap(8.).px(13.).ink(p.accent).kids([
                state_mark(p, State::Working, 17., 0.),
                text("Transcribing…"),
            ])))
        }
    };
    let mut parts = vec![
        tag(p.ok)
            .fixed()
            .kids([icon(Symbol::CheckCircle, 16.), text(&one.state)]),
        h2(p, &one.title).px(19.).fixed(),
        recap,
    ];
    if let Some(notes) = &one.notes {
        let notes = [title(p, "Private notes · This device"), body_text(p, notes)];
        parts.push(card(p).kids(notes));
    }
    let new = button(Look::Outline, Symbol::Plus, "New meeting", LiveAction::New);
    let private = || {
        button(
            Look::Text,
            Symbol::Lock,
            "Private session",
            LiveAction::Private,
        )
    };
    parts.push(row().wrap().fixed().kid(new).kid_if(one.private, private));
    parts
}

fn call<'a>(
    p: &'static Palette,
    one: &'a LiveCall,
    typed: &'a mut LiveText,
    focused: Option<LiveField>,
    [width, height]: [f32; 2],
) -> Part<'a> {
    let (low, lower) = (height <= 670., height <= 530.);
    let LiveText { question, notes } = typed;
    let page = col()
        .align(AlignItems::STRETCH)
        .grow()
        .kids([head(p, one, low, lower), tabs(p, one, width <= 335.)]);
    let help = |question| help(p, one, question, focused, low, lower);
    match one.tab {
        LiveTab::Notes => page.kid(private(p, notes, focused)),
        LiveTab::Transcript if !one.answers => page.kid(transcript(p, one)),
        LiveTab::Transcript => page.kids([transcript(p, one), help(question)]),
        LiveTab::Ask => page.kids([answers(p, one, low), help(question)]),
    }
}

/// `.call-head`.
fn head<'a>(p: &'static Palette, one: &'a LiveCall, low: bool, lower: bool) -> Part<'a> {
    let (ink, ring) = if one.paused {
        (p.warn, None)
    } else {
        (p.ok, Some(p.ok_bg))
    };
    let mark = block()
        .square(7.)
        .fixed()
        .radius(3.5)
        .fill(ink)
        .when(ring.is_some(), |el| {
            el.shadow(0., 0., 0., 3., ring.unwrap_or_default())
        });
    let small_btn = |look, words: &str| btn(p, look, words).px(12.).min_h(29.).pad((4., 9.));
    let line = row().kid(tag(ink).grow().kids([
        mark,
        text(&one.state),
        time(p, &one.clock).font(12., 480).line(1.45).ink(p.muted),
    ]));
    let line = line
        .maybe(one.pausing.map(|ready| {
            let words = if one.paused { "Resume" } else { "Pause" };
            small_btn(Look::Quiet, words)
                .disabled(!ready)
                .on(LiveAction::Pause)
        }))
        .kid(
            small_btn(Look::Outline, "Finish")
                .ink(p.bad)
                .border(1., p.line)
                .on(LiveAction::Finish),
        );
    let meta = row().font(12., 450).line(1.45).ink(p.muted).kids([
        people(p, one.faces.iter().cloned(), 25.),
        text(&one.source).ellipsis(),
    ]);
    block()
        .fixed()
        .pad(if low { (6., 18., 6.) } else { (11., 18., 15.) })
        .kid(line)
        .kid_if(!lower, || h2(p, &one.title).px(19.).ellipsis().m((6., 0.)))
        .maybe(one.notice.as_ref().map(|notice| self::notice(p, notice)))
        .kid_if(!low, || meta)
}

/// What stands between the title and the people.
fn notice<'a>(p: &'static Palette, one: &'a LiveNotice) -> Part<'a> {
    let help = one
        .help
        .as_ref()
        .map(|words| btn(p, Look::Text, words).on(LiveAction::Help));
    let help = help.map(|el| el.px(12.).min_h(29.).pad((4., 9.)));
    if !one.warning {
        return row().wrap().kid(small(p, &one.text).grow()).maybe(help);
    }
    let Some(help) = help else {
        return route::warning(p, &one.text);
    };
    block()
        .px(13.)
        .line(1.55)
        .pad(12.)
        .m((12., 0.))
        .radius(9.)
        .fill(p.warn_bg)
        .ink(p.warn)
        .kids([text(&one.text), help])
}

/// `.live-tabs`.
fn tabs<'a>(p: &'static Palette, one: &LiveCall, slim: bool) -> Part<'a> {
    let all = [LiveTab::Transcript, LiveTab::Ask, LiveTab::Notes];
    let all = all.into_iter();
    let all = all.filter(|tab| one.answers || *tab != LiveTab::Ask);
    let tabs = all.map(|tab| {
        let on = tab == one.tab;
        let words = match tab {
            LiveTab::Transcript => "Transcript",
            LiveTab::Ask => "Ask privately",
            LiveTab::Notes => "Notes",
        };
        press(p)
            .font(if slim { 12. } else { 12.5 }, 540)
            .ink(if on { p.accent } else { p.muted })
            .pad((5., 0., 10.))
            .nowrap()
            .border_b(2., if on { p.violet } else { Color32::TRANSPARENT })
            .hover(|skin| {
                skin.fill(p.strong);
            })
            .kid(text(words))
            .label(words)
            .selected(on)
            .on(LiveAction::Tab(tab))
    });
    flex()
        .fixed()
        .gap(if slim { 13. } else { 16. })
        .pad((0., if slim { 12. } else { 17. }))
        .border_b(1., p.line)
        .kids(tabs)
}

/// `<Transcript>`. It stays at the end while more comes in.
fn transcript<'a>(p: &'static Palette, one: &'a LiveCall) -> Part<'a> {
    let count = one.speech.len();
    let speech = one.speech.iter().enumerate().map(|(at, line)| {
        let named = !line.name.is_empty() || !line.time.is_empty();
        let name = row().mt(1.).gap(8.).align(AlignItems::BASELINE).kids([
            strong(p, &line.name).px(12.5).line(1.55),
            small(p, &line.time).px(11.),
        ]);
        flex()
            .align(AlignItems::START)
            .gap(10.)
            .mt(17.)
            .px(13.)
            .line(1.55)
            .kid(match &line.who {
                Some((letters, tone)) => avatar(letters, *tone, 25.),
                None => icon(Symbol::Mic, 15.).mt(if named { 0. } else { 2. }),
            })
            .kid(
                block().grow().kid_if(named, || name).kid(
                    text(&line.text)
                        .weight(440)
                        .line(1.6)
                        .mt(if named { 4. } else { 0. })
                        .ink(if at + 1 == count { p.ink } else { p.body })
                        .selectable(),
                ),
            )
    });
    let empty = one.speech.is_empty();
    block()
        .id("transcript")
        .grow()
        .scrolls(Scroll {
            stick: true,
            ..Scroll::default()
        })
        .pad((0., 17.))
        .kids(speech)
        // What scrolls ends below the last words.
        .kid_if(!empty, || block().h(17.))
        .kid_if(empty, || {
            let (title, words) = &one.silence;
            nothing_yet(p, icon(Symbol::Mic, 24.).ink(p.muted), title, words).px(13.5)
        })
}

/// `.live-empty`.
fn nothing_yet<'a>(p: &'static Palette, mark: Part<'a>, title: &str, words: &str) -> Part<'a> {
    block()
        .text_align(egui::Align::Center)
        .pad((18., 6., 5.))
        .kid(row().justify(JustifyContent::CENTER).kid(mark))
        .kids([
            h3(p, title),
            text(words).weight(440).line(1.6).ink(p.muted).mt(7.),
        ])
}

fn answers<'a>(p: &'static Palette, one: &'a LiveCall, low: bool) -> Part<'a> {
    let questions = one.questions.iter().flat_map(|one| {
        let answer = match &one.reply {
            Some(reply) => text(reply).selectable(),
            None => text("Reading what was said…").ink(p.muted),
        };
        // The mark stands in the first line of the answer.
        let answer = block().mb(18.).kids([
            answer.weight(440).line(1.6).indent(24.),
            orb(20.).at(Some(1.31), None, None, Some(0.)),
        ]);
        [
            text(&one.text)
                .w_part(0.87)
                .weight(440)
                .line(1.62)
                .pad((11., 15.))
                .radius(14.)
                .mb(9.)
                .ink(p.ink)
                .fill(p.tint2),
            answer,
        ]
    });
    let empty = one.questions.is_empty();
    block()
        .id("answers")
        .grow()
        .scrolls(Scroll {
            stick: true,
            ..Scroll::default()
        })
        .pad(if low { 12. } else { 18. })
        .px(13.5)
        .kids(questions)
        .kid_if(empty, || {
            nothing_yet(
                p,
                orb(34.),
                "Ask about the discussion",
                "Only you see these answers.",
            )
            .mb(18.)
        })
}

/// `.live-help`: a hint, the short questions and the field for any other.
fn help<'a>(
    p: &'static Palette,
    one: &'a LiveCall,
    question: &'a mut String,
    focused: Option<LiveField>,
    low: bool,
    lower: bool,
) -> Part<'a> {
    let hint = one.hint.as_ref().filter(|_| !lower);
    let hint = hint.filter(|_| one.tab == LiveTab::Transcript);
    let tip = hint.map(|words| {
        let size = if low { 12. } else { 13. };
        block()
            .pad(if low { (7., 10.) } else { (11., 13.) })
            .radius(11.)
            .fill(p.tint)
            .px(size)
            .kids([
                row()
                    .gap(6.)
                    .font(12., 610)
                    .line(1.5)
                    .ink(p.accent)
                    .kids([orb(18.), text("What to ask next")]),
                text(format!("“{words}”"))
                    .weight(440)
                    .line(1.6)
                    .ink(p.body)
                    .mt(5.),
            ])
    });
    let ready = !question.trim().is_empty() && one.asks;
    let quick = one.quick.iter().enumerate().map(|(at, words)| {
        press(p)
            .px(12.)
            .min_h(31.)
            .pad((0., 12.))
            .radius(24.)
            .border(1., p.border)
            .hover(|skin| {
                skin.fill(p.tint).ink(p.accent);
            })
            .kid(text(words))
            .label(words)
            .disabled(!one.asks)
            .on(LiveAction::Quick(at))
    });
    let focus = focused == Some(LiveField::Question);
    let compose = row()
        .pad(5.)
        .radius(13.)
        .fill(p.field)
        .border(1., if focus { p.accent } else { p.border })
        .kids([
            block().grow().pad((6., 9.)).kid(
                input(p, LiveField::Question.id(), question, "Ask privately…", 13.)
                    .label("Ask about this meeting"),
            ),
            btn_send(p, "Ask about meeting", ready).on(LiveAction::Send),
        ]);
    let pad = match (low, lower) {
        (_, true) => (6., 15., 6.),
        (true, _) => (8., 15., 8.),
        _ => (12., 15., 14.),
    };
    col()
        .align(AlignItems::STRETCH)
        .fixed()
        .gap(if low { 7. } else { 10. })
        .pad(pad)
        .border_t(1., p.line)
        .maybe(tip)
        .maybe(one.deaf.as_ref().map(|why| small(p, why)))
        .kids([row().wrap().kids(quick), compose])
}

fn private<'a>(p: &'static Palette, notes: &'a mut String, focused: Option<LiveField>) -> Part<'a> {
    let focus = focused == Some(LiveField::Notes);
    let title = "Private notes on this device";
    let words = Entry {
        id: LiveField::Notes.id(),
        name: title.to_owned(),
        hint: "Type a decision or action item…".to_owned(),
        text: notes,
        size: 14.,
        ink: p.ink,
        lines: true,
        secret: false,
        limit: usize::MAX,
    };
    block()
        .id("live-notes")
        .grow()
        .scroll()
        .pad(18.)
        .px(13.5)
        .kids([
            text(title).font(13., 580).line(1.48).mb(7.),
            field(p, focus)
                .align(AlignItems::START)
                .pad(13.)
                .h(190.)
                .kid(entry_spaced(p, words, 1.55).h(162.)),
            small(p, "Private notes stay out of the shared recap.").mt(10.),
        ])
}

/// A finished meeting with what nobody else can see.
pub struct Record {
    pub title: String,
    /// Such as "OpenAI · Finished · 1m 34s".
    pub about: String,
    /// What can be shared, one paragraph each.
    pub recap: Vec<String>,
    /// Private questions with their answers.
    pub questions: Vec<(String, String)>,
    pub notes: Option<String>,
    /// It is in the Calendar.
    pub event: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum RecordAction {
    /// Back to the meetings that Geni followed.
    All,
    Calendar,
    Close,
}

/// `<MeetingRecord>`
pub fn record(p: &'static Palette, page: &Record) -> Dialog<'static, RecordAction> {
    let said = |words: &String| para(words).ink(p.body);
    let title = |words: &str| h3(p, words);
    let recap = block()
        .fill(p.paper)
        .border(1., p.line)
        .radius(13.)
        .pad(16.)
        .kid(title("Shared recap").m((8., 0., 0.)))
        .kids(page.recap.iter().map(|words| said(words).mt(8.)));
    let private = row().gap(6.).ink(p.ink).kids([
        icon(Symbol::Lock, 16.),
        title("Private on this desktop").line_px(21.),
    ]);
    let questions = page.questions.iter().map(|(question, answer)| {
        block()
            .kid(strong(p, question).line(1.56))
            .kid(said(answer))
    });
    let notes = page.notes.as_ref();
    let body = col()
        .align(AlignItems::STRETCH)
        .gap(17.)
        .kid(
            row()
                .gap(6.)
                .ink(p.muted)
                .kids([icon(Symbol::Mic, 16.), small(p, &page.about).line(1.4)]),
        )
        .kid_if(!page.recap.is_empty(), || recap)
        .kid(private)
        .kids(questions)
        .maybe(notes.map(|words| {
            block()
                .kid(strong(p, "Notes").line(1.56))
                .kids(words.lines().map(|line| said(&line.to_owned())))
        }))
        .kid_if(notes.is_none() && page.questions.is_empty(), || {
            para("No private questions or notes for this call.").ink(p.body)
        });
    let mut footer =
        vec![btn_with(p, Look::Text, Symbol::Left, "All live sessions").on(RecordAction::All)];
    if page.event {
        footer.push(btn(p, Look::Primary, "Open Calendar").on(RecordAction::Calendar));
    }
    Dialog {
        title: page.title.clone(),
        width: 478.,
        body,
        footer,
        close: RecordAction::Close,
    }
}

pub fn show_record(ctx: &Context, page: &Record) -> Seen<RecordAction> {
    let p = crate::theme::palette(&ctx.style_of(ctx.theme()).visuals);
    let id = Id::new("meeting-record");
    crate::view::dialog(ctx, id, narrow(ctx), record(p, page))
}
