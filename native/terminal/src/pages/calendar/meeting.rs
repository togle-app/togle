//! One meeting with its people, the notes for it and what comes after it.
use super::{Account, CalendarAction, CalendarField, MeetingText, More, Part, Room, WritingAction};
use crate::{pages::route, theme::Palette, ui::Symbol, view::*};
use egui::{Align, Color32};
use taffy::prelude::{AlignItems, JustifyContent};

/// What someone did with a meeting.
#[derive(Clone, Debug, PartialEq)]
pub enum MeetingAction {
    Edit,
    /// Starts live support, or asks for the account that it needs.
    Start,
    /// Starts notes. They need no account.
    Notes,
    /// Shows what private answers belong to.
    Offer,
    Source,
    /// Shows the meeting that runs now.
    Live,
    Sources,
    Prepare,
    /// Opens one of the sources of the brief.
    Link(usize),
    /// Turns a follow-up into a task, or opens that task.
    FollowUp(usize),
    /// Adds a follow-up to a task that is there already.
    LinkTask(usize),
    /// Shows what this computer keeps of a meeting that is over.
    Record,
    /// Writes or changes the recap.
    Recap,
    /// Opens what was said below the recap, or closes it.
    Transcript,
    /// Opens the conversation about it beside the page.
    Talk,
    /// Shows the private questions about it, or puts them away.
    Questions,
    /// Takes something into the next question, or leaves it out.
    Include(usize),
    Ask,
    /// Shows more of the earlier questions.
    Earlier,
    /// Shows how one of the agents can prepare it.
    Worker,
    /// Has the chosen agent prepare it.
    Work,
    OpenRun,
    /// Lets paired computers ask for its preparation, or stops that.
    Devices,
    /// Shows the text that paired devices would get, to change and to agree.
    Review,
    /// Puts that text away. Nobody else gets it.
    KeepPrivate,
    /// Gives paired devices the reviewed text.
    Share,
    StopSharing,
    /// Asks the computer of its calendar to prepare it.
    Request,
    Play(usize),
    StopPlaying,
    /// Five minutes on in what plays, or back.
    Skip(usize, bool),
    /// Another page of what was said in one recording, or in all of them.
    Page(Option<usize>, u32),
    Transcribe(usize),
    TranscribeLocally(usize),
    /// Asks whether a recording can go.
    Remove(usize),
    /// Removes the one that the page asks about.
    RemoveIt,
    KeepIt,
    /// For all recordings of the meeting that have no words yet.
    Writing(WritingAction),
}

pub struct Meeting {
    pub account: Account,
    /// Month and day, such as "Sep" and "15".
    pub stamp: [String; 2],
    pub title: String,
    /// Such as "Tuesday, September 15".
    pub date: String,
    pub facts: Vec<Fact>,
    /// Such as "Invite sent".
    pub sent: Option<String>,
    pub note: Option<String>,
    /// Whether someone can change it here, or why not.
    pub edit: Option<Result<(), String>>,
    /// What someone can start for it. None once it runs or is over.
    pub start: Option<Starts>,
    /// The button that leads to where it came from, such as "Source email".
    pub source: Option<String>,
    pub running: Running,
    pub cards: Vec<Card>,
    /// What paired devices read of its brief, when no card says so.
    pub shared: Option<SharedText>,
    /// Notes of this computer about it.
    pub notes: Option<String>,
    /// What else this computer has about it.
    pub more: Vec<More>,
    /// What else there is to do with it.
    pub offers: Vec<(MeetingAction, Symbol, String)>,
}

/// How a meeting can start. Notes are always among it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Starts {
    /// It can start now. False while another one runs.
    pub ready: bool,
    pub live: StartLive,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StartLive {
    /// Live support can start. Without an account it asks for one first.
    #[default]
    Able,
    /// Its account does not work now.
    Down,
    /// The Togle account doesn't include private answers, or nobody could
    /// check it.
    Offer,
}

pub enum Fact {
    When(String),
    Calendar(String),
    /// The way to the conversation about it, and whether there is one yet.
    /// None on a device that can't open it.
    Talk(Option<bool>),
    /// The faces of the first ones and all names.
    People(Vec<(String, Color32)>, String),
}

/// What runs now.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Running {
    #[default]
    Nothing,
    /// This one, with live support.
    This,
    /// This one, with notes only.
    Notes,
    Other,
    /// This one runs on another computer.
    Elsewhere(String),
}

pub enum Card {
    Prep(Prep),
    Recap(Recap),
    /// What a device gets that doesn't own the calendar.
    Shared(SharedBrief),
}

/// The notes for a meeting as another device sees them.
pub struct SharedBrief {
    /// Such as "Brief ready on Studio PC".
    pub title: String,
    pub text: String,
    /// The button that asks for a brief, such as "Request brief".
    pub request: Option<String>,
    /// The button works now.
    pub ready: bool,
    pub note: Option<String>,
}

pub struct SharedText {
    pub text: String,
    /// Someone can take it back here.
    pub stop: bool,
}

/// The notes for a meeting.
#[derive(Default)]
pub struct Prep {
    /// Someone can choose what Geni reads for it.
    pub sources: bool,
    pub brief: Option<Brief>,
    /// What Geni would use.
    pub offer: String,
    pub step: Step,
}

/// How far the notes for a meeting are.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Step {
    /// Nobody can prepare it here.
    #[default]
    Nothing,
    /// The words on the button that starts it, such as "Prepare brief".
    Offer(String),
    /// What happens now, such as "Geni is preparing it…".
    Busy(String),
}

pub struct Brief {
    /// Titles with the text below them.
    pub parts: Vec<(String, String)>,
    /// Such as "Invitation and 1 source".
    pub origin: String,
    pub links: Vec<(Symbol, String)>,
    /// Who else can read it. None where nobody can share it.
    pub sharing: Option<Sharing>,
    /// It can be prepared once more. None where that is not possible.
    pub again: Option<bool>,
}

/// Who else can read the notes for a meeting.
pub struct Sharing {
    /// Such as "Private on Studio PC."
    pub standing: String,
    /// Who gets the text, such as "phone" or "paired devices".
    pub to: String,
    pub step: SharingStep,
}

pub enum SharingStep {
    /// Nobody else reads it. The bool says whether that can change.
    Private(bool),
    Shared,
    /// Someone reviews the text, which is in [`super::CalendarText`].
    Review {
        problem: Option<String>,
        ready: bool,
    },
}

pub struct Recap {
    pub summary: String,
    pub follow_ups: Vec<FollowUp>,
    /// Someone can change it.
    pub edit: bool,
    /// This computer keeps more about the meeting.
    pub record: bool,
    pub said: Option<Said>,
}

/// What was said in a meeting that is over, as this computer keeps it.
pub struct Said {
    pub open: bool,
    /// One for each phrase.
    pub lines: Vec<String>,
    pub pages: Option<Pages>,
}

/// Which page of a long transcript shows. Counted from 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pages {
    pub at: u32,
    pub of: u32,
    /// Another one is on its way.
    pub turns: bool,
}

pub struct FollowUp {
    pub text: String,
    pub step: FollowStep,
}

/// What becomes of a follow-up.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum FollowStep {
    /// Someone left it out.
    #[default]
    Nothing,
    /// The words on the button that opens its task, such as "Open task".
    Task(String),
    /// Why its task can't be opened here.
    Gone(String),
    /// It can become a task, or go to one that is there, such as
    /// "Friday release".
    Offer(Option<String>),
}

/// The room for one meeting, with the rules of `@container detail`.
#[derive(Clone, Copy)]
pub(super) struct Pane {
    room: Room,
    width: f32,
    /// It stands beside the week.
    beside: bool,
}

impl Pane {
    pub fn new(room: Room, width: f32, beside: bool) -> Self {
        Self {
            room,
            width,
            beside,
        }
    }

    /// `.top`. `back` leads to the list on a phone.
    pub fn top<'a>(
        &self,
        p: &'static Palette,
        back: bool,
        kids: impl IntoIterator<Item = Part<'a>>,
    ) -> Part<'a> {
        let width = self.width;
        let side = match width {
            ..=395. => 8.,
            ..=660. => 14.,
            _ => 22.,
        };
        let low = self.room.window[1] <= 500.;
        row()
            .fixed()
            .gap(match width {
                _ if self.beside => 6.,
                ..=660. => 3.,
                _ => 4.,
            })
            .min_h(match width {
                _ if low => 40.,
                ..=545. => 55.,
                _ => 61.,
            })
            .pad((if low { 3. } else { 10. }, side))
            .border_b(1., p.line)
            .kid_if(back, || {
                self.sign(p, Symbol::Back, "Back to list")
                    .on(CalendarAction::Back)
            })
            .kids(kids)
    }

    /// `.top .btn` with words.
    fn wide<'a>(&self, el: Part<'a>) -> Part<'a> {
        if self.width <= 660. {
            el.pad((7., 8.))
        } else {
            el
        }
    }

    /// `.top .btn.icon-only`.
    fn sign<'a>(&self, p: &'static Palette, symbol: Symbol, label: &str) -> Part<'a> {
        let size = if self.width <= 545. { 18. } else { 16. };
        let el = btn_icon(p, Look::Plain, symbol, size, label).weight(505);
        if self.room.narrow {
            let width = if self.room.window[0] <= 380. {
                33.
            } else {
                38.
            };
            return el.w(width).h(38.).min_h(40.);
        }
        match self.width {
            ..=350. => el.w(32.).min_h(34.),
            ..=545. => el.w(34.).min_h(34.),
            ..=660. => el.w(29.),
            _ => el,
        }
    }

    /// `.content`.
    fn content<'a>(&self) -> Part<'a> {
        let cq = self.width / 100.;
        let sides = match self.width {
            ..=395. => (18., 16., 18.),
            ..=545. => (22., 20., 19.),
            ..=660. => (27., 28., 24.),
            _ => (clamp(26., 4.7 * cq, 56.), clamp(26., 7. * cq, 77.), 28.),
        };
        let most = if self.room.window[0] >= 1780. {
            938.
        } else {
            862.
        };
        block().wide().max_w(most).centered().pad(sides).px(15.)
    }

    /// `.suggestion-header`.
    fn head<'a>(&self, p: &'static Palette, title: &str) -> Part<'a> {
        row()
            .wrap()
            .gaps(0., 9.)
            .mb(if self.low() { 7. } else { 13. })
            .font(15., 650)
            .spacing(-0.15)
            .ink(p.accent)
            .kids([orb(23.), text(title)])
    }

    /// `.suggestion`.
    fn card<'a>(&self, p: &'static Palette) -> Part<'a> {
        block()
            .mt(26.)
            .pad(match self.width {
                ..=395. => (14., 14., 14.),
                ..=660. => (17., 18., 17.),
                _ => (19., 22., 20.),
            })
            .radius(15.)
            .border(1., p.accent_line)
            .fill(mix(p.paper, p.tint, 0.65))
            .wash(Wash::Radial {
                center: [0., 0.],
                radius: [0.95 * 0.8, 1.6 * 0.8],
                from: p.glow,
                to: Color32::TRANSPARENT,
            })
            .px(14.)
    }

    /// The window is so low that texts stand closer together.
    fn low(&self) -> bool {
        self.room.window[1] <= 840.
    }

    fn title<'a>(&self, p: &'static Palette, words: impl Into<String>) -> Part<'a> {
        text(words)
            .font(if self.width <= 395. { 15. } else { 17. }, 620)
            .line(1.4)
            .spacing(-0.34)
            .ink(p.ink)
            .mb(4.)
    }

    fn para<'a>(&self, p: &'static Palette, words: impl Into<String>) -> Part<'a> {
        text(words)
            .px(14.)
            .line(1.55)
            .ink(p.muted)
            .mb(if self.low() { 10. } else { 16. })
    }

    pub fn meeting<'a>(
        &self,
        p: &'static Palette,
        one: &'a Meeting,
        typed: &'a mut MeetingText,
        focused: Option<CalendarField>,
    ) -> Part<'a> {
        let act = |action| CalendarAction::Meeting(action);
        let MeetingText { question, excerpt } = typed;
        let mut excerpt = Some(excerpt);
        let quiet = |el: Part<'a>| el.ink(p.muted).weight(505);
        let edit = one.edit.as_ref().map(|edit| {
            let el = btn_with(p, Look::Plain, Symbol::Pencil, "Edit").label("Edit meeting");
            let el = quiet(self.wide(el)).on(act(MeetingAction::Edit));
            match edit {
                Ok(()) => el,
                Err(why) => el.disabled(true).tip(why),
            }
        });
        let top = self
            .top(
                p,
                self.room.narrow,
                [
                    badge(p, one.account.color, &one.account.name).px(13.),
                    space(),
                ],
            )
            .maybe(edit)
            .kid_if(self.beside, || {
                self.sign(p, Symbol::SmallX, "Close meeting")
                    .on(CalendarAction::Back)
            });
        let buttons = row()
            .wrap()
            .kids(one.start.map(|start| starts(p, start)).unwrap_or_default())
            .maybe(one.source.as_ref().map(|words| {
                btn_with(p, Look::Outline, Symbol::Mail, words).on(act(MeetingAction::Source))
            }));
        // The text of the meeting keeps the buttons apart from the facts.
        let bare = one.note.is_none() && (one.start.is_some() || one.source.is_some());
        let content = self
            .content()
            .kid(self.heading(p, one))
            .kid(self.facts(p, one))
            .maybe(one.sent.as_ref().map(|words| {
                inline()
                    .mt(13.)
                    .pad((0., 0., 2.5))
                    .line(1.55)
                    .ink(p.ok)
                    .kids([icon(Symbol::CheckCircle, 16.), text(words)])
            }))
            .maybe(
                one.note
                    .as_ref()
                    .map(|note| text(note).line(1.65).m((22., 0.))),
            )
            .kid(buttons.mt(if bare { 22. } else { 0. }))
            .maybe(self.running(p, one))
            .kids(one.cards.iter().map(|card| match card {
                Card::Prep(prep) => {
                    let excerpt = match prep.brief.as_ref().and_then(|brief| brief.review()) {
                        Some(_) => excerpt.take(),
                        None => None,
                    };
                    self.prep(p, prep, excerpt, focused == Some(CalendarField::Excerpt))
                }
                Card::Recap(recap) => self.recap(p, recap),
                Card::Shared(brief) => self.shared_brief(p, brief),
            }))
            .maybe(one.shared.as_ref().map(|shared| {
                boxed(p)
                    .kids([
                        strong(p, "Shared brief").px(13.5).line_px(22.2),
                        para(&shared.text).m((15., 0., 13.)),
                    ])
                    .kid_if(shared.stop, || {
                        btn_with(p, Look::Outline, Symbol::Lock, "Stop sharing")
                            .on(act(MeetingAction::StopSharing))
                    })
            }))
            .maybe(one.notes.as_ref().map(|notes| {
                boxed(p).kids([
                    strong(p, "Private notes · This device")
                        .px(13.5)
                        .line_px(22.2),
                    para(notes).m((15., 0., 8.)),
                ])
            }))
            .kids(super::more(
                p,
                &one.more,
                question,
                focused == Some(CalendarField::Question),
            ))
            .maybe(offers(p, &one.offers));
        col()
            .align(AlignItems::STRETCH)
            .clip()
            .fill(p.paper)
            .kid(top)
            .kid(block().id("meeting").grow().scroll().kid(content))
    }

    fn heading<'a>(&self, p: &'static Palette, one: &'a Meeting) -> Part<'a> {
        let [month, day] = &one.stamp;
        let stamp = col()
            .align(AlignItems::STRETCH)
            .text_align(Align::Center)
            .w(58.)
            .fixed()
            .radius(11.)
            .border(1., p.border)
            .kids([
                text(month)
                    .font(12., 620)
                    .line(1.45)
                    .spacing(0.5)
                    .upper()
                    .pad(2.)
                    .ink(p.accent)
                    .fill(p.tint)
                    .radii([10., 10., 0., 0.]),
                strong(p, day).px(23.).pad((2., 0.)),
            ]);
        let size = if self.width <= 545. { 25. } else { 27. };
        row().gap(17.).mb(26.).kids([
            stamp,
            block().grow().kids([
                h1(p, &one.title).px(size).mb(6.),
                small(p, &one.date).px(14.),
            ]),
        ])
    }

    fn facts<'a>(&self, p: &'static Palette, one: &'a Meeting) -> Part<'a> {
        let lines = one.facts.iter().map(|fact| {
            let line = row().wrap().gap(11.);
            match fact {
                Fact::When(words) => line.kids([icon(Symbol::Clock, 17.), text(words)]),
                Fact::Calendar(words) => line.kids([icon(Symbol::Calendar2, 17.), text(words)]),
                Fact::Talk(there) => line.maybe(there.map(|there| thread_link(p, there))),
                Fact::People(faces, names) => line.kids([
                    icon(Symbol::Agents, 17.),
                    people(p, faces.iter().cloned(), 25.),
                    text(names),
                ]),
            }
        });
        col()
            .align(AlignItems::STRETCH)
            .gap(12.)
            .px(if self.width <= 395. { 13. } else { 14. })
            .ink(p.muted)
            .kids(lines)
    }

    /// What runs now, below the buttons.
    fn running<'a>(&self, p: &'static Palette, one: &'a Meeting) -> Option<Part<'a>> {
        let live = CalendarAction::Meeting(MeetingAction::Live);
        Some(match &one.running {
            Running::Nothing => return None,
            Running::This | Running::Notes => boxed_row(p).kids([
                dot(p.ok),
                text(if one.running == Running::Notes {
                    "Meeting notes in progress"
                } else {
                    "Live support in progress"
                })
                .grow(),
                btn(p, Look::Soft, "Open live meeting").on(live),
            ]),
            Running::Other => row().wrap().kids([
                small(p, "Finish the current meeting before starting another.").px(14.),
                btn_with(p, Look::Text, Symbol::ArrowRight, "Return to meeting").on(live),
            ]),
            Running::Elsewhere(words) => boxed(p).kid(para(words)),
        })
    }

    fn prep<'a>(
        &self,
        p: &'static Palette,
        prep: &'a Prep,
        excerpt: Option<&'a mut String>,
        writing: bool,
    ) -> Part<'a> {
        let act = |action| CalendarAction::Meeting(action);
        let sources = prep.sources.then(|| {
            btn_with(p, Look::Text, Symbol::Sliders, "Sources")
                .spacing(0.)
                .on(act(MeetingAction::Sources))
        });
        let head = self.head(p, "Meeting prep");
        let card = self.card(p).kid(match sources {
            Some(sources) => head.kids([space(), sources]),
            None => head,
        });
        let busy = |words: &'a String| {
            row()
                .gap(8.)
                .min_h(31.)
                .ink(p.accent)
                .kids([state_mark(p, State::Working, 17., 0.), text(words)])
        };
        let Some(brief) = &prep.brief else {
            return card.kid(self.para(p, &prep.offer)).maybe(match &prep.step {
                Step::Nothing => None,
                Step::Busy(words) => Some(busy(words)),
                Step::Offer(words) => {
                    Some(btn(p, Look::Soft, words).on(act(MeetingAction::Prepare)))
                }
            });
        };
        let links = brief.links.iter().enumerate().map(|(at, (symbol, words))| {
            btn_of(
                p,
                Look::Text,
                [
                    icon(*symbol, 16.),
                    text(words).min_w(0.),
                    icon(Symbol::ArrowNe, 13.),
                ],
            )
            .words(Wrap::Normal)
            .max_w_part(1.)
            .on(act(MeetingAction::Link(at)))
        });
        card.kids(brief.parts.iter().flat_map(|(title, words)| {
            let title = (!title.is_empty()).then(|| self.title(p, title));
            title.into_iter().chain([self.para(p, words)])
        }))
        .kid(
            row()
                .wrap()
                .font(12., 450)
                .line(1.45)
                .ink(p.muted)
                .kids([icon(Symbol::Link, 14.), text(&brief.origin)]),
        )
        .kid(row().wrap().gap(2.).m((5., -5., 0.)).kids(links))
        .kids(self.sharing(p, brief, excerpt, writing))
        .maybe(match &prep.step {
            Step::Busy(words) => Some(busy(words).mt(8.)),
            _ => None,
        })
    }

    /// `p.note` in a card.
    fn remark<'a>(&self, p: &'static Palette, words: impl Into<String>) -> Part<'a> {
        self.para(p, words).px(12.5)
    }

    /// `BriefSharing`: who reads the notes, and the text that others get.
    fn sharing<'a>(
        &self,
        p: &'static Palette,
        brief: &'a Brief,
        excerpt: Option<&'a mut String>,
        writing: bool,
    ) -> Vec<Part<'a>> {
        let act = |action| CalendarAction::Meeting(action);
        let again = brief.again.map(|ready| {
            btn_with(p, Look::Text, Symbol::Retry, "Prepare again")
                .disabled(!ready)
                .on(act(MeetingAction::Prepare))
        });
        let buttons = |kids: Vec<Part<'a>>| row().wrap().kids(kids);
        let Some(sharing) = &brief.sharing else {
            return again
                .map(|again| buttons(vec![again]))
                .into_iter()
                .collect();
        };
        let named = |one: &str, many: &str| {
            if sharing.to == "phone" {
                one.to_owned()
            } else {
                many.replace("{}", &sharing.to)
            }
        };
        if let (SharingStep::Review { problem, ready }, Some(excerpt)) = (&sharing.step, excerpt) {
            let label = named("Excerpt for the phone", "Excerpt for {}");
            let text = field(p, writing).align(AlignItems::START).h(130.).kid(
                textarea_in(p, p.ink, CalendarField::Excerpt.id(), excerpt, "", 14.)
                    .label(&label)
                    .h(108.),
            );
            let note = "Only this text will be shared. Private sources, questions and notes stay on the computer.";
            return vec![
                col()
                    .align(AlignItems::STRETCH)
                    .gap(if self.room.narrow { 13. } else { 17. })
                    .kids([titled(p, label, text, None), self.remark(p, note).mb(0.)])
                    .maybe(problem.as_ref().map(|why| route::warning(p, why).m(0.)))
                    .kid(buttons(vec![
                        btn(p, Look::Primary, named("Share with phone", "Share with {}"))
                            .disabled(!ready)
                            .on(act(MeetingAction::Share)),
                        btn(p, Look::Text, "Cancel").on(act(MeetingAction::KeepPrivate)),
                    ])),
            ];
        }
        let change = match sharing.step {
            SharingStep::Private(ready) => btn_with(p, Look::Soft, Symbol::Phone, "Share brief")
                .disabled(!ready)
                .on(act(MeetingAction::Review)),
            _ => btn_with(p, Look::Outline, Symbol::Lock, "Stop sharing")
                .on(act(MeetingAction::StopSharing)),
        };
        vec![
            self.remark(p, &sharing.standing),
            buttons([Some(change), again].into_iter().flatten().collect()),
        ]
    }

    /// `PhoneBrief`.
    fn shared_brief<'a>(&self, p: &'static Palette, brief: &'a SharedBrief) -> Part<'a> {
        let request = brief.request.as_ref().map(|words| {
            btn_with(p, Look::Soft, Symbol::GeniSpark, words)
                .disabled(!brief.ready)
                .on(CalendarAction::Meeting(MeetingAction::Request))
        });
        self.card(p)
            .kids([self.title(p, &brief.title), self.para(p, &brief.text)])
            .maybe(request)
            .maybe(brief.note.as_ref().map(|note| self.remark(p, note)))
    }

    fn recap<'a>(&self, p: &'static Palette, recap: &'a Recap) -> Part<'a> {
        let act = |action| CalendarAction::Meeting(action);
        let tasks = recap.follow_ups.iter().enumerate().flat_map(|(at, one)| {
            let line = self.para(p, &one.text).ink(p.ink).weight(610);
            let line = if at > 0 { line.mt(17.) } else { line };
            let add = act(MeetingAction::FollowUp(at));
            let step = follow_step(p, &one.step, add, act(MeetingAction::LinkTask(at)));
            [Some(line), step].into_iter().flatten()
        });
        let words = |symbol, words: &str, action| {
            btn_with(p, Look::Text, symbol, words)
                .spacing(0.)
                .on(act(action))
        };
        let record = recap
            .record
            .then(|| words(Symbol::Lock, "Private session", MeetingAction::Record));
        let edit = recap
            .edit
            .then(|| words(Symbol::Pencil, "Edit recap", MeetingAction::Recap));
        self.card(p)
            .kid(self.head(p, "Meeting recap").maybe(record).maybe(edit))
            .kid(self.para(p, &recap.summary))
            .kids(tasks)
            .maybe(recap.said.as_ref().map(|one| {
                let turn = |to| act(MeetingAction::Page(None, to));
                said(p, one, act(MeetingAction::Transcript), turn)
            }))
    }
}

/// `MeetingActions` on the page of a meeting.
fn starts<'a>(p: &'static Palette, start: Starts) -> Vec<Part<'a>> {
    let button = |look, symbol, words: &str, action| {
        btn_with(p, look, symbol, words)
            .disabled(!start.ready)
            .on(CalendarAction::Meeting(action))
    };
    let able = start.live == StartLive::Able;
    let look = if able { Look::Outline } else { Look::Primary };
    let live = able.then(|| {
        let words = "Start live support";
        button(Look::Primary, Symbol::Video, words, MeetingAction::Start)
    });
    let notes = button(look, Symbol::Mic, "Start notes", MeetingAction::Notes);
    let more = match start.live {
        StartLive::Able => None,
        StartLive::Down => Some(small(p, DOWN)),
        StartLive::Offer => {
            let words = "Ask privately";
            Some(button(
                Look::Text,
                Symbol::Lock,
                words,
                MeetingAction::Offer,
            ))
        }
    };
    live.into_iter().chain([notes]).chain(more).collect()
}

/// What stands beside the notes while the account for the rest doesn't work.
pub(crate) const DOWN: &str = "Live answers are temporarily unavailable. Notes still work.";

/// `LocalTranscript`: opens and closes what was said.
pub(crate) fn said<'a, A: Clone + 'a>(
    p: &'static Palette,
    one: &'a Said,
    press_it: A,
    turn: impl Fn(u32) -> A,
) -> El<'a, A> {
    let words = "Transcript on this computer";
    let button = press(p)
        .gap(0.)
        .font(13., 540)
        .line(1.55)
        .ink(p.accent)
        .kids([marker(one.open, 13., 1.55), text(words)])
        .selected(one.open)
        .label(words)
        .on(press_it);
    let lines = one.lines.iter().enumerate().map(|(at, line)| {
        let last = at + 1 == one.lines.len();
        flex()
            .align(AlignItems::START)
            .gap(10.)
            .mt(17.)
            .px(13.)
            .line(1.55)
            .kid(icon(Symbol::Mic, 15.).mt(2.))
            .kid(
                text(line)
                    .grow()
                    .weight(440)
                    .line(1.6)
                    .ink(if last { p.ink } else { p.body })
                    .selectable(),
            )
    });
    let pages = one.pages.filter(|_| one.open);
    let list = one.open.then(|| {
        block()
            // Another page starts at its top.
            .id(("said", one.pages.map(|pages| pages.at)))
            .max_h(270.)
            .scroll()
            .kids(lines)
            .kid(block().h(4.))
    });
    col()
        .align(AlignItems::STRETCH)
        .pad((11., 0., 0.))
        .border_t(1., p.line)
        .kid(row().kid(button))
        .maybe(list)
        .maybe(pages.map(|pages| pager(p, pages, turn).mt(8.)))
}

/// Turns the pages of a long transcript.
pub(super) fn pager<'a, A: Clone + 'a>(
    p: &'static Palette,
    pages: Pages,
    turn: impl Fn(u32) -> A,
) -> El<'a, A> {
    let Pages { at, of, turns } = pages;
    let words = if turns {
        "Reading another part…".to_owned()
    } else {
        format!("Part {} of {of}", at + 1)
    };
    row().wrap().gap(8.).kids([
        small(p, words),
        space(),
        btn(p, Look::Quiet, "Earlier part")
            .disabled(turns || at == 0)
            .on(turn(at.saturating_sub(1))),
        btn(p, Look::Quiet, "Later part")
            .disabled(turns || at + 1 >= of)
            .on(turn(at + 1)),
    ])
}

impl Brief {
    /// Someone reviews what others will read.
    fn review(&self) -> Option<&SharingStep> {
        let step = self.sharing.as_ref().map(|sharing| &sharing.step);
        step.filter(|step| matches!(step, SharingStep::Review { .. }))
    }
}

/// `RecapActions`: `add` turns a follow-up into a task or opens that task, and
/// `link` gives it to one that is there already.
pub(crate) fn follow_step<'a, A>(
    p: &'static Palette,
    step: &'a FollowStep,
    add: A,
    link: A,
) -> Option<El<'a, A>> {
    Some(match step {
        FollowStep::Nothing => return None,
        FollowStep::Task(words) => btn_with(p, Look::Soft, Symbol::Tasks, words).on(add),
        FollowStep::Gone(why) => small(p, why),
        FollowStep::Offer(there) => row()
            .wrap()
            .maybe(there.as_ref().map(|task| {
                btn_with(p, Look::Soft, Symbol::Link, format!("Link to {task}")).on(link)
            }))
            .kid(btn_with(p, Look::Text, Symbol::AddTask, "Add to Tasks").on(add)),
    })
}

/// `ThreadLink`: opens the conversation about one thing.
fn thread_link<'a>(p: &'static Palette, there: bool) -> Part<'a> {
    let (words, label) = if there {
        ("Geni conversation", "Open Geni conversation")
    } else {
        ("Ask about event", "Ask Geni here")
    };
    press(p)
        .px(12.)
        .gap(5.)
        .pad((4., 7.))
        .radius(8.)
        .ml(-7.)
        .ink(p.accent)
        .hover(|skin| {
            skin.fill(p.tint).ink(p.accent);
        })
        .kids([orb(20.), text(words), icon(Symbol::ArrowNe, 13.)])
        .label(label)
        .on(CalendarAction::Meeting(MeetingAction::Talk))
}

/// What else there is to do with a meeting, in quiet words.
fn offers<'a>(
    p: &'static Palette,
    offers: &'a [(MeetingAction, Symbol, String)],
) -> Option<Part<'a>> {
    let buttons = offers.iter().map(|(action, symbol, words)| {
        btn_with(p, Look::Quiet, *symbol, words).on(CalendarAction::Meeting(action.clone()))
    });
    (!offers.is_empty()).then(|| row().wrap().gap(2.).m((14., -5., 0.)).kids(buttons))
}

/// `.meeting .block`.
pub(super) fn boxed<'a>(p: &'static Palette) -> Part<'a> {
    block()
        .mt(26.)
        .pad(16.)
        .radius(13.)
        .border(1., p.line)
        .fill(p.paper)
}

fn boxed_row<'a>(p: &'static Palette) -> Part<'a> {
    row()
        .mt(26.)
        .pad(16.)
        .radius(13.)
        .border(1., p.line)
        .fill(p.paper)
        .justify(JustifyContent::FLEX_START)
}
