//! What Geni says about a message, in a card below its text.
use super::*;

/// `.other-suggestion`: what a message asks for in one sentence.
pub struct Said {
    pub words: String,
    pub task: Option<TaskLink>,
}

/// `.release-reply`: a result that a reply can rest on.
pub struct Release {
    /// Such as "47 of 48 checks passed".
    pub result: String,
    /// The agent, its computer and what a press does.
    pub proof: String,
    /// How much of it is done, from 0 to 1.
    pub part: f32,
    pub state: ReleaseState,
    /// The draft that someone wrote no longer fits the result.
    pub stale: bool,
}

pub enum ReleaseState {
    /// Someone can take the draft now or wait for the last checks.
    Ready {
        timing: Timing,
        words: String,
        take: &'static str,
    },
    /// Togle looks again by itself. When it looked last, such as "9:14 AM" or
    /// "Yesterday 9:14 AM".
    Watching { looked: Option<String> },
    /// Why nobody can rest on it now.
    Blocked(String),
    /// The reply went out.
    Answered,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Timing {
    Now,
    Later,
}

/// What Geni waits for, and which computer has to stay awake for that. `host`
/// is another computer, or nothing for this one.
pub fn waits_for_checks(host: Option<&str>) -> String {
    let host = host.unwrap_or("this computer");
    format!("Keep {host} awake to watch the last check. I’ll prepare a reply for your approval.")
}

/// When Togle looked last at checks that it waits for.
pub fn last_look(at: Option<&str>) -> String {
    let look = match at {
        None => "Togle hasn’t looked yet".to_owned(),
        Some(at) if at.starts_with(|c: char| c.is_ascii_digit()) => {
            format!("Togle last looked at {at}")
        }
        Some(at) => match at.strip_prefix("Yesterday") {
            Some(at) => format!("Togle last looked yesterday{at}"),
            None => format!("Togle last looked on {at}"),
        },
    };
    format!("{look}. Checks need an awake computer.")
}

/// The press that puts the draft of a result into the box. Someone's own words
/// make room only after a second one, and that belongs to these words and this
/// result.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TakeDraft {
    asked: Option<(String, u64)>,
}

impl TakeDraft {
    fn sure(&self, draft: &str, version: u64) -> bool {
        let asked = self.asked.as_ref();
        asked.is_some_and(|(words, of)| words == draft && *of == version)
    }

    /// The words of the button, for the draft in the box now.
    pub fn label(&self, draft: &str, version: u64) -> &'static str {
        match draft.trim().is_empty() {
            true => "Use draft",
            false if self.sure(draft, version) => "Replace my draft",
            false => "Use this instead",
        }
    }

    /// Whether the new words may go into the box now.
    pub fn press(&mut self, draft: &str, version: u64) -> bool {
        let takes = draft.trim().is_empty() || self.sure(draft, version);
        self.asked = (!takes).then(|| (draft.to_owned(), version));
        takes
    }
}

/// `<TimeSuggestions>`: times that fit everyone.
#[derive(Clone)]
pub struct Times {
    pub hint: String,
    pub state: TimesState,
}

#[derive(Clone)]
pub enum TimesState {
    Offered {
        title: String,
        /// The day, how long it takes and the time zone.
        when: Vec<String>,
        problems: Vec<String>,
        slots: Vec<String>,
        chosen: Option<usize>,
        people: Vec<(String, Color32)>,
    },
    /// The calendar can't be reached.
    Blocked {
        title: String,
        words: String,
        /// The words of its button. Empty when nothing here can change it.
        fix: String,
    },
    Sent {
        title: String,
        words: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimesAction {
    Slot(usize),
    Review,
    More,
    Fix,
    Open,
}

/// How large a card is.
#[derive(Clone, Copy)]
struct Size {
    pad: (f32, f32, f32),
    header: f32,
    below: f32,
    slim: bool,
    tiny: bool,
    /// Below 660.
    small: bool,
    low: bool,
    narrow: bool,
    mini: bool,
}

impl Size {
    fn of(room: Room) -> Self {
        let d = room.detail;
        let low = room.low;
        Self {
            pad: match d {
                _ if low => (14., 18., 14.),
                _ if d <= 395. => (14., 14., 14.),
                _ if d <= 660. => (17., 18., 17.),
                _ => (19., 22., 20.),
            },
            header: match room {
                _ if room.narrow => 6.,
                _ if low => 7.,
                _ => 13.,
            },
            below: if low { 10. } else { 16. },
            slim: d <= 545.,
            tiny: d <= 395.,
            small: d <= 660.,
            low,
            narrow: room.narrow,
            mini: false,
        }
    }
}

/// `.suggestion`.
fn card<'a, A>(p: &'static Palette, size: Size) -> El<'a, A> {
    block()
        .pad(size.pad)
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

/// `.suggestion-header`. `rest` follows the name after a line.
fn header<'a, A>(p: &'static Palette, mark: f32, rest: Option<El<'a, A>>, size: Size) -> El<'a, A> {
    let line = block().w(1.).h(13.).m((0., 2.)).fill(p.accent_line);
    row()
        .wrap()
        .gaps(0., 9.)
        .mb(size.header)
        .font(15., 650)
        .spacing(-0.15)
        .ink(p.accent)
        .kids([orb(mark), text("Geni")])
        .kids(rest.map(|rest| [line, rest]).into_iter().flatten())
}

/// Where the card has its words from, in the header.
fn hint<'a, A>(p: &'static Palette, words: &'a str, size: Size) -> El<'a, A> {
    small(p, words)
        .font(if size.tiny { 11. } else { 12. }, 465)
        .spacing(-0.08)
}

fn title<'a, A>(p: &'static Palette, words: impl Into<String>, size: f32) -> El<'a, A> {
    h3(p, words)
        .font(size, 620)
        .line(1.4)
        .spacing(-0.34)
        .words(Wrap::Pretty)
        .mb(4.)
}

fn words<'a, A>(p: &'static Palette, words: impl Into<String>, below: f32) -> El<'a, A> {
    text(words).px(13.).line(1.55).ink(p.muted).mb(below)
}

pub(super) fn said<'a>(p: &'static Palette, said: &'a Said, room: Room) -> Part<'a> {
    let size = Size::of(room);
    let task = said.task.as_ref().map(|task| {
        let (symbol, words) = match task {
            TaskLink::Open(title) => (Symbol::Tasks, title.as_str()),
            _ => (Symbol::AddTask, "Make task"),
        };
        let button = btn_with(p, Look::Soft, symbol, words)
            .disabled(*task == TaskLink::Making)
            .on(InboxAction::Task);
        row().kid(button)
    });
    card(p, size)
        .kid(header(p, 23., None, size))
        .kid(words(p, &said.words, size.below).selectable())
        .maybe(task)
}

pub(super) fn release<'a>(p: &'static Palette, release: &'a Release, room: Room) -> Part<'a> {
    let size = Size::of(room);
    let tiny = size.tiny;
    let done = release.part >= 1.;
    let color = if done { p.ok } else { p.accent };
    let part = release.part;
    let rest = p.strong;
    let ring = draw(32., 32., move |painter, rect, _| {
        let at = |turn: f32| {
            let angle = turn * std::f32::consts::TAU;
            rect.center() + 14.5 * vec2(angle.sin(), -angle.cos())
        };
        let line = |from: f32, to: f32, color: Color32| {
            let steps = 96.;
            let count = ((to - from) * steps).ceil().max(1.) as usize;
            let points =
                (0..=count).map(|step| at(from + (to - from) * step as f32 / count as f32));
            let stroke = egui::Stroke::new(3_f32, color);
            painter.add(egui::Shape::line(points.collect(), stroke));
        };
        if part >= 1. {
            // The stroke of a circle lies outside its radius.
            painter.circle_stroke(rect.center(), 13., egui::Stroke::new(3_f32, color));
        } else {
            line(part, 1., rest);
            line(0., part, color);
        }
    });
    let symbol = if done { Symbol::Check } else { Symbol::Bolt };
    let meter = flex()
        .center()
        .square(32.)
        .fixed()
        .ink(color)
        .kids([ring.at(Some(0.), None, None, Some(0.)), icon(symbol, 16.)]);
    let (pad, gap) = if tiny { (8., 7.) } else { (12., 11.) };
    let proof = press(p)
        .css(|css| css.justify_self = Some(AlignSelf::STRETCH))
        .justify(JustifyContent::FLEX_START)
        .gap(gap)
        .pad((if tiny { 8. } else { 10. }, pad))
        .m((7., 0., 12.))
        .radius(9.)
        .border(1., p.line)
        .fill(p.field)
        .hover(|skin| {
            skin.edge(p.accent);
        })
        .kids([
            meter,
            block().grow().kids([
                // The line keeps the height of the larger letters.
                strong(p, &release.result)
                    .px(if tiny { 12. } else { 13. })
                    .line_px(if tiny { 15.9 } else { 16.9 })
                    .pad((if tiny { 1. } else { 0. }, 0., 0.)),
                small(p, &release.proof).px(if tiny { 11. } else { 12. }),
            ]),
            icon(Symbol::ArrowNe, 15.),
        ])
        .on(InboxAction::Card(CardAction::Proof));
    let plan = btn_of(
        p,
        Look::Text,
        [text("View plan"), icon(Symbol::ArrowNe, 14.)],
    )
    .spacing(0.)
    .on(InboxAction::Card(CardAction::Plan));
    let card = card(p, size).kids([header(p, 23., Some(plan), size), proof]);
    let card = match &release.state {
        ReleaseState::Answered => card,
        ReleaseState::Blocked(why) => card.kid(words(p, why, size.below)),
        ReleaseState::Watching { looked } => card.kids([
            title(p, "Waiting for the last check", 15.),
            words(
                p,
                "I’ll bring this back for review when the export passes. Nothing will be sent.",
                size.below,
            ),
            small(p, last_look(looked.as_deref())).m((0., 0., 8.)),
            btn(p, Look::Text, "Stop watching").on(InboxAction::Card(CardAction::Watch(false))),
        ]),
        ReleaseState::Ready {
            timing,
            words: copy,
            take,
        } => {
            let names = [
                (Timing::Now, "Reply now"),
                (Timing::Later, "When checks pass"),
            ];
            let tight = room.tight;
            let look = (34., if tiny || tight { 12. } else { 12.5 });
            let choices = tabs(p, timing, names, look, |timing| {
                InboxAction::Card(CardAction::Timing(timing))
            });
            let choices = choices.map(|tab| {
                tab.when(size.narrow, |tab| {
                    tab.pad((0., 6.))
                        .css(|css| css.min_size.width = taffy::prelude::percent(0.17))
                })
            });
            let waits = !done && *timing == Timing::Later;
            let next = if waits {
                btn(p, Look::Primary, "Watch checks").on(InboxAction::Card(CardAction::Watch(true)))
            } else {
                btn_of(
                    p,
                    Look::Primary,
                    [text(*take), icon(Symbol::ArrowRight, 14.)],
                )
                .on(InboxAction::Card(CardAction::UseDraft))
            };
            card.kid_if(!done, || {
                row()
                    .gap(match size {
                        _ if tight => 7.,
                        _ if tiny => 12.,
                        _ => 18.,
                    })
                    .when(tight, |el| el.justify(JustifyContent::SPACE_BETWEEN))
                    .mt(-4.)
                    .border_b(1., p.line)
                    .kids(choices)
            })
            .kid_if(done, || title(p, "Ready to reply", 15.))
            .kid(words(p, copy, 14.).mt(12.))
            .kid(row().wrap().kid(next))
        }
    };
    let stale = release.stale && !matches!(release.state, ReleaseState::Answered);
    card.kid_if(stale, || {
        let copy = "Your draft uses an earlier result. Review the updated wording before sending.";
        words(p, copy, size.below)
            .pad(12.)
            .radius(9.)
            .fill(p.warn_bg)
    })
}

pub(super) fn times_in<'a>(p: &'static Palette, one: &'a Times, room: Room) -> Part<'a> {
    suggest(p, one, Size::of(room), |action| {
        InboxAction::Card(CardAction::Times(action))
    })
}

/// The times alone, as Geni shows them beside the page.
pub fn times<'a, A>(
    p: &'static Palette,
    one: &'a Times,
    act: impl Fn(TimesAction) -> A,
) -> El<'a, A> {
    let size = Size {
        pad: (14., 14., 14.),
        header: 13.,
        below: 16.,
        slim: false,
        tiny: false,
        small: false,
        low: false,
        narrow: false,
        mini: true,
    };
    suggest(p, one, size, act)
}

fn suggest<'a, A>(
    p: &'static Palette,
    one: &'a Times,
    size: Size,
    act: impl Fn(TimesAction) -> A,
) -> El<'a, A> {
    if let TimesState::Sent { title, words } = &one.state {
        return row()
            .gap(13.)
            .wrap()
            .pad(18.)
            .radius(14.)
            .border(1., p.line)
            .fill(p.raised)
            .kids([
                flex()
                    .pad(9.)
                    .radius(11.)
                    .fill(p.ok_bg)
                    .ink(p.ok)
                    .kid(icon(Symbol::CheckCircle, 20.)),
                block().grow().kids([
                    strong(p, title).px(14.).line_px(22.2),
                    para(words).px(13.).ink(p.muted),
                ]),
                btn(p, Look::Soft, "Open meeting").on(act(TimesAction::Open)),
            ]);
    }
    let mut card = card(p, size);
    if !size.mini {
        card = card.kid(header(p, 24., Some(hint(p, &one.hint, size)), size));
    }
    let head = |words: &'a str| {
        let px = match size {
            _ if size.mini => 14.,
            _ if size.tiny => 15.,
            _ => 17.,
        };
        title(p, words, px)
    };
    match &one.state {
        TimesState::Sent { .. } => card,
        TimesState::Blocked {
            title,
            words: why,
            fix,
        } => {
            let fix = (!fix.is_empty()).then(|| btn(p, Look::Primary, fix));
            card.kids([head(title), words(p, why, size.below)])
                .kids(fix.map(|one| one.on(act(TimesAction::Fix))))
        }
        TimesState::Offered {
            title,
            when,
            problems,
            slots,
            chosen,
            people: faces,
        } => {
            // A dot between two parts has 3 more on each side than its space.
            let mut parts = Vec::new();
            for (index, part) in when.iter().enumerate() {
                if index > 0 {
                    parts.push(text("·").fixed());
                }
                parts.push(text(part).min_w(0.));
            }
            let when = flex()
                .wrap()
                .gaps(0., 6.57)
                .px(13.)
                .line(1.55)
                .ink(p.muted)
                .mb(size.below)
                .kids(parts);
            let missing = problems
                .iter()
                .map(|problem| words(p, problem, size.below).ink(p.warn));
            let choices = slots.iter().enumerate().map(|(index, words)| {
                slot(p, words, *chosen == Some(index), size).on(act(TimesAction::Slot(index)))
            });
            let (above, below) = match size {
                _ if size.mini => (10., 10.),
                _ if size.narrow => (11., 13.),
                _ if size.tiny => (12., 15.),
                _ if size.low => (9., 12.),
                _ => (16., 19.),
            };
            let gap = match size {
                _ if size.mini => 7.,
                _ if size.tiny => 6.,
                _ if size.small => 8.,
                _ => 11.,
            };
            let mut choose = if size.mini {
                col().align(AlignItems::STRETCH)
            } else {
                flex().when(size.slim, |el| el.wrap())
            };
            choose = choose.gap(gap).m((above, 0., below)).kids(choices);
            let small = |el: El<'a, A>| el.when(size.mini, |el| el.px(12.).pad((9., 7.)));
            let review = btn_of(
                p,
                Look::Primary,
                [text("Review invite"), icon(Symbol::ArrowRight, 15.)],
            );
            let actions = row()
                .wrap()
                .gap(if size.mini { 3. } else { 10. })
                .kids([
                    small(review.pad((9., 15.))).on(act(TimesAction::Review)),
                    small(btn(p, Look::Text, "More times").weight(535).pad((5., 9.)))
                        .on(act(TimesAction::More)),
                ])
                .kid_if(!size.mini && !size.slim, || {
                    let faces = faces.iter().cloned();
                    space()
                        .justify(JustifyContent::FLEX_END)
                        .kid(people(p, faces, 25.).pad((0., 2., 0., 6.)))
                });
            card.kids([head(title), when])
                .kids(missing)
                .kids([choose, actions])
        }
    }
}

/// One of the `.pick-times`.
fn slot<'a, A>(p: &'static Palette, words: &'a str, picked: bool, size: Size) -> El<'a, A> {
    let (y, x) = match size {
        _ if size.mini => (7., 7.),
        _ if size.tiny => (8., 6.),
        _ if size.slim => (8., 10.),
        _ if size.small => (8., 12.),
        _ if size.low => (7., 15.),
        _ => (9., 15.),
    };
    let gap = match size {
        _ if size.tiny => 5.,
        _ if size.small => 8.,
        _ => 10.,
    };
    let px = match size {
        _ if size.tiny => 12.,
        _ if size.small || size.mini => 13.,
        _ => 13.5,
    };
    let ring = if size.tiny { 12. } else { 14. };
    let height = match size {
        _ if size.mini => 35.,
        _ if size.low => 38.,
        _ => 42.,
    };
    let edge = if picked {
        mix(p.accent, p.tint, 0.8)
    } else {
        p.border
    };
    let mark = flex()
        .center()
        .square(ring)
        .fixed()
        .radius(ring / 2.)
        .border(1.5, if picked { p.accent } else { p.faint })
        .kid_if(picked, || dot(p.accent));
    press(p)
        .gap(gap)
        .font(px, 550)
        .nowrap()
        .min_h(height)
        .pad((y, x))
        .radius(9.)
        .border(1., edge)
        .fill(if picked { p.tint2 } else { p.paper })
        .ink(if picked { p.accent } else { p.body })
        .hover(|skin| {
            skin.edge(p.accent);
        })
        .when(size.slim && !size.mini, |el| el.stretch())
        .when(size.tiny, |el| el.min_w(122.))
        .kids([mark, text(words)])
        .selected(picked)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_waiting_card_says_when_togle_looked_last() {
        let awake = "Checks need an awake computer.";
        for (at, words) in [
            (None, "Togle hasn’t looked yet."),
            (Some("9:14 AM"), "Togle last looked at 9:14 AM."),
            (
                Some("Yesterday 9:14 AM"),
                "Togle last looked yesterday 9:14 AM.",
            ),
            (
                Some("Dec 22 9:14 AM"),
                "Togle last looked on Dec 22 9:14 AM.",
            ),
        ] {
            assert_eq!(last_look(at), format!("{words} {awake}"));
        }
    }

    const MINE: &str = "Hi Maya,\n\n47 of 48 checks passed.\n\nSee you at 3!";

    #[test]
    fn a_draft_makes_room_only_after_a_second_press() {
        let mut take = TakeDraft::default();
        assert_eq!(take.label(" ", 4), "Use draft");
        assert!(take.press("", 4), "an empty box needs no question");

        assert_eq!(take.label(MINE, 4), "Use this instead");
        assert!(!take.press(MINE, 4));
        assert_eq!(take.label(MINE, 4), "Replace my draft");
        assert!(take.press(MINE, 4));
        assert_eq!(take, TakeDraft::default());
    }

    /// The first press said yes to the words and the result of that time.
    #[test]
    fn the_second_press_belongs_to_the_same_words_and_the_same_result() {
        let mut take = TakeDraft::default();
        assert!(!take.press(MINE, 4));
        assert_eq!(take.label(MINE, 5), "Use this instead");
        assert!(!take.press(MINE, 5), "a newer result asks again");
        assert!(!take.press("Another draft", 5), "so do other words");
        assert!(take.press("Another draft", 5));
    }

    #[test]
    fn the_local_watch_names_the_computer_that_stays_awake() {
        let here = waits_for_checks(None);
        assert!(here.starts_with("Keep this computer awake to watch the last check."));
        assert!(waits_for_checks(Some("Remote PC")).starts_with("Keep Remote PC awake"));
    }
}
