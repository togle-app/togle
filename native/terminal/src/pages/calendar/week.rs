//! Seven days beside each other, and the free times in them.
use super::{
    Account, Calendar, CalendarAction, CalendarField, MeetingText, Pane, Part, Room, full,
    warning_link,
};
use crate::{pages::recover, theme::Palette, ui::Symbol, view::*};
use egui::{Color32, Painter, Rect, pos2, vec2};
use taffy::prelude::{
    AlignItems, AlignSelf, FlexDirection, JustifyContent, LengthPercentageAuto, percent,
};

/// The part of the day that the week shows, in hours.
#[derive(Clone, Debug, PartialEq)]
pub struct Hours {
    pub first: u32,
    /// Such as "8 AM", one for each hour.
    pub names: Vec<String>,
    /// How far the time is, in minutes since midnight, when the week has today.
    pub now: Option<f32>,
}

/// A meeting among the hours.
pub struct Tile {
    /// What [`CalendarAction::Open`] gets.
    pub at: usize,
    /// Its place among the days that show.
    pub day: usize,
    pub title: String,
    /// Such as "11:00 AM".
    pub time: String,
    /// Such as "11:00 – 11:45 AM".
    pub range: String,
    /// In minutes since midnight.
    pub start: f32,
    pub minutes: f32,
    pub account: Account,
    /// Which of how many columns it has beside meetings at the same time.
    pub lane: (usize, usize),
    /// It takes the whole day and stands above the hours.
    pub whole: bool,
}

/// Looks for a time that everyone has.
pub struct Finder {
    /// Such as "Maya and Leo".
    pub who: String,
    /// Such as "30 min".
    pub length: String,
    /// What was looked at.
    pub checked: String,
    pub slots: Vec<Slot>,
    pub chosen: Option<usize>,
    /// What stands there when there is no free time.
    pub none: String,
    /// The calendar that gets the event, such as "Calendar · Work".
    pub from: String,
    /// The button below, "Review invite" or "Review event".
    pub review: String,
}

pub struct Slot {
    pub day: usize,
    /// Such as "Wed, Sep 16".
    pub date: String,
    /// Such as "2:00 – 2:30 PM".
    pub range: String,
    /// Such as "2:00 PM".
    pub time: String,
    pub start: f32,
    pub minutes: f32,
}

/// A week with an earlier meeting still opens here. The night is above it.
const MORNING: u32 = 8;
/// The least height of an hour.
const HOUR: f32 = 508. / 10.;
/// So many hours fill the page. A week with more of them scrolls.
const SEEN: f32 = 10.;

impl Hours {
    /// How far down the week opens. The line of the morning is right below
    /// the names of the days then.
    fn opens(&self, tall: f32) -> f32 {
        (MORNING.saturating_sub(self.first) as f32 * tall).floor()
    }

    /// The height of an hour, so that a day of work fills a window.
    fn tall(&self, room: Room, whole: f32) -> f32 {
        if self.count() <= SEEN {
            return HOUR;
        }
        // The bar of the window, the header and the line with the dates.
        let above = if room.stacks() { 201. } else { 164. };
        let seen = room.window[1] - above - HEAD - whole - FOOT;
        (seen / SEEN).max(HOUR)
    }

    fn count(&self) -> f32 {
        self.names.len().max(1) as f32
    }

    /// How far down a time is, from 0 to 1.
    fn part(&self, minute: f32) -> f32 {
        (minute - self.first as f32 * 60.) / 60. / self.count()
    }

    fn span(&self, minutes: f32) -> f32 {
        minutes / 60. / self.count()
    }
}

/// The height of one line for meetings that take a whole day.
const WHOLE: f32 = 23.;
/// The height of the names of the days.
const HEAD: f32 = 42.;
/// What stays free below the last hour.
const FOOT: f32 = 15.;
/// So far the name of an hour stands above its line.
const NAME: f32 = 8.;

pub(super) fn week<'a>(
    p: &'static Palette,
    page: &'a Calendar,
    typed: &'a mut MeetingText,
    focused: Option<CalendarField>,
) -> Part<'a> {
    let width = page.room.width;
    let small_room = width <= 875.;
    let finder = page.finder.as_ref().filter(|_| !page.open);
    let tall = page.hours.tall(page.room, whole_days(page));
    let troubles = page.troubles.iter().enumerate().flat_map(|(at, trouble)| {
        let link = warning_link(p)
            .fixed()
            .align_self(AlignSelf::STRETCH)
            .kids([text(&trouble.missing), icon(Symbol::Right, 17.)])
            .on(CalendarAction::Trouble(at));
        let buttons = trouble.recover.as_ref().map(|one| {
            recover::buttons(p, one, CalendarAction::Recover)
                .fixed()
                .m((8., 12., 0.))
        });
        std::iter::once(link).chain(buttons)
    });
    let beside = page.meeting.as_ref().filter(|_| page.open).map(|one| {
        let own = clamp(370., 0.37 * width, 485.);
        // The line on its left takes one point of its room.
        Pane::new(page.room, own - 1., true)
            .meeting(p, one, typed, focused)
            .w(own)
            .fixed()
            .border_l(1., p.line)
    });
    col()
        .align(AlignItems::STRETCH)
        .grow()
        .clip()
        .kid(strip(p, page, small_room))
        .kids(troubles)
        .kid(
            flex()
                .grow()
                .kid(
                    col()
                        .id(("week", page.hours.first))
                        .align(AlignItems::STRETCH)
                        .grow()
                        .scrolls(Scroll {
                            sideways: true,
                            starts: page.hours.opens(tall),
                            ..Scroll::default()
                        })
                        .kid(days(p, page, finder, small_room, tall)),
                )
                .maybe(beside)
                .maybe(finder.map(|finder| find(p, finder, width))),
        )
}

/// `.week-strip`.
fn strip<'a>(p: &'static Palette, page: &'a Calendar, small_room: bool) -> Part<'a> {
    let step = |symbol, label: &str, there: bool, weeks| {
        btn_icon(p, Look::Plain, symbol, 16., label)
            .w(27.)
            .min_h(26.)
            .disabled(!there)
            .on(CalendarAction::Week(weeks))
    };
    let calendars = page.calendars.iter().map(|one| {
        inline()
            .font(12., 450)
            .ink(p.muted)
            .kids([dot(one.color), text(&one.name)])
    });
    row()
        .fixed()
        .wrap()
        .gap(if small_room { 6. } else { 8. })
        .pad((11., if small_room { 13. } else { 21. }))
        .border_b(1., p.line)
        .kids([
            h3(p, &page.dates).mr(5.),
            step(Symbol::Left, "Previous week", page.back, -1),
            step(Symbol::Right, "Next week", page.forth, 1),
            btn(p, Look::Quiet, "Today")
                .label("Show today")
                .on(CalendarAction::Today),
            space(),
        ])
        .kids(calendars)
        .kid(small(p, &page.zone).ml(8.))
}

/// The height of the lines for meetings that take a whole day.
fn whole_days(page: &Calendar) -> f32 {
    let lines = (0..page.days.len()).map(|day| {
        let tiles = page.tiles.iter();
        tiles.filter(|tile| tile.whole && tile.day == day).count()
    });
    lines.max().unwrap_or(0) as f32 * WHOLE
}

/// `.week-grid`.
fn days<'a>(
    p: &'static Palette,
    page: &'a Calendar,
    finder: Option<&'a Finder>,
    small_room: bool,
    tall: f32,
) -> Part<'a> {
    let hours = &page.hours;
    let whole = whole_days(page);
    let (size, left) = if small_room { (10., 5.) } else { (11., 10.) };
    let names = hours.names.iter().enumerate().map(|(at, name)| {
        time(p, name)
            .px(size)
            .at(None, None, None, Some(left))
            .css(|css| {
                css.inset.top = LengthPercentageAuto::percent(at as f32 / hours.count());
                css.margin.top = LengthPercentageAuto::length(-NAME);
            })
    });
    // The days stay in sight above the hours.
    let corner = block()
        .h(HEAD + whole - NAME)
        .mb(NAME)
        .fixed()
        .fill(p.paper)
        .sticky(0.)
        .z(1);
    let side = col()
        .align(AlignItems::STRETCH)
        .w(if small_room { 52. } else { 64. })
        .fixed()
        .kids([corner, block().grow().kids(names)]);
    let columns = page.days.iter().enumerate().map(|(at, day)| {
        let tiles = page.tiles.iter().filter(move |tile| tile.day == at);
        let (above, among): (Vec<_>, Vec<_>) = tiles.partition(|tile| tile.whole);
        let slots = finder.into_iter().flat_map(move |finder| {
            let slots = finder.slots.iter().enumerate();
            slots
                .filter(move |(_, slot)| slot.day == at)
                .map(move |(index, slot)| {
                    let picked = finder.chosen == Some(index);
                    slot_tile(p, hours, slot, picked, small_room).on(CalendarAction::Slot(index))
                })
        });
        let now = hours
            .now
            .filter(|_| day.today)
            .map(|now| now_line(p, hours, now));
        let (fill, ink) = if day.today {
            (p.btn, Color32::WHITE)
        } else {
            (Color32::TRANSPARENT, p.ink)
        };
        let label = press(p)
            .wide()
            .h(HEAD)
            .fixed()
            .gap(6.)
            .px(12.)
            .ink(p.muted)
            .kids([
                text(&day.name),
                flex()
                    .center()
                    .square(24.)
                    .fixed()
                    .radius(12.)
                    .fill(fill)
                    .ink(ink)
                    .font(13., 610)
                    .line_px(24.)
                    .kid(text(&day.number)),
            ])
            .label(format!("{} {}", day.name, day.number))
            .on(CalendarAction::OpenDay(day.day));
        let above = above.into_iter().enumerate().map(|(line, tile)| {
            tile_box(p, tile, small_room)
                .at(Some(line as f32 * WHOLE), Some(3.), None, Some(3.))
                .h(WHOLE - 3.)
        });
        let count = hours.names.len();
        col()
            .align(AlignItems::STRETCH)
            .grow()
            .kid(
                col()
                    .align(AlignItems::STRETCH)
                    .fixed()
                    .fill(p.paper)
                    .sticky(0.)
                    .z(1)
                    .kid(label)
                    .kid_if(whole > 0., || block().h(whole).fixed().kids(above)),
            )
            .kid(
                block()
                    .grow()
                    .border_l(1., p.line)
                    .border_b(1., p.line)
                    .when(day.today, |el| el.fill(p.accent.gamma_multiply(0.035)))
                    .kid(
                        draw(0., 0., move |painter, rect, _| {
                            lines(painter, rect, count, p.line);
                        })
                        .at(Some(0.), Some(0.), Some(0.), Some(0.))
                        .css(|css| css.size = taffy::geometry::Size::auto()),
                    )
                    .maybe(now)
                    .kids(among.into_iter().map(|tile| {
                        let (lane, lanes) = tile.lane;
                        let part = 1. / lanes.max(1) as f32;
                        placed(
                            tile_box(p, tile, small_room),
                            hours,
                            tile.start,
                            tile.minutes,
                        )
                        .css(|css| {
                            let from = lane as f32 * part;
                            if lanes > 1 {
                                css.inset.left = LengthPercentageAuto::percent(from);
                                css.inset.right = LengthPercentageAuto::percent(1. - from - part);
                                css.margin.left =
                                    LengthPercentageAuto::length(if lane == 0 { 3. } else { 1. });
                                css.margin.right =
                                    LengthPercentageAuto::length(if lane + 1 == lanes {
                                        3.
                                    } else {
                                        1.
                                    });
                            }
                        })
                    }))
                    .kids(slots),
            )
    });
    let least = HEAD + FOOT + whole + tall * hours.count();
    flex()
        .flexes(1., 0., 0.)
        .css(|css| css.flex_basis = taffy::prelude::Dimension::auto())
        .min_w(630.)
        .min_h(least)
        .pad((0., if small_room { 5. } else { 12. }, FOOT, 0.))
        .kid(side)
        .kids(columns)
}

/// The lines of the hours. A line between two rows of pixels is a part of
/// both, as in a repeated background.
fn lines(painter: &Painter, rect: Rect, hours: usize, color: Color32) {
    let ppp = painter.pixels_per_point();
    for hour in 0..hours {
        let top = (rect.top() + rect.height() * hour as f32 / hours as f32) * ppp;
        let part = top - top.floor();
        for (row, part) in [(top.floor(), 1. - part), (top.floor() + 1., part)] {
            if part > 0.02 {
                let from = pos2(rect.left(), row / ppp);
                let line = Rect::from_min_size(from, vec2(rect.width(), 1. / ppp));
                painter.rect_filled(line, 0, color.gamma_multiply(part));
            }
        }
    }
}

fn now_line<'a>(p: &'static Palette, hours: &Hours, now: f32) -> Part<'a> {
    let at = hours.part(now);
    if !(0. ..=1.).contains(&at) {
        return nothing();
    }
    block()
        .at(None, Some(0.), None, Some(0.))
        .css(|css| css.inset.top = LengthPercentageAuto::percent(at))
        .h(1.)
        .fill(p.bad)
        .z(1)
        .kid(
            block()
                .at(Some(-3.), None, None, Some(-3.))
                .square(7.)
                .radius(3.5)
                .fill(p.bad),
        )
}

/// Puts something among the hours.
fn placed<'a>(el: Part<'a>, hours: &Hours, start: f32, minutes: f32) -> Part<'a> {
    el.at(None, Some(3.), None, Some(3.)).css(|css| {
        css.inset.top = LengthPercentageAuto::percent(hours.part(start));
        css.size.height = percent(hours.span(minutes));
    })
}

/// What `.event-tile` and `.slot-tile` share.
fn tile<'a>(p: &'static Palette, small_room: bool) -> Part<'a> {
    let (size, side) = if small_room { (11., 4.) } else { (12., 7.) };
    press(p)
        .css(|css| {
            css.flex_direction = FlexDirection::Column;
            css.justify_self = None;
        })
        .align(AlignItems::STRETCH)
        .justify(JustifyContent::CENTER)
        .clip()
        .px(size)
        .min_h(20.)
        .pad((0., side))
        .gap(1.)
        .radius(6.)
}

fn tile_box<'a>(p: &'static Palette, one: &'a Tile, small_room: bool) -> Part<'a> {
    let color = one.account.color;
    let (part, edge) = if color == p.peach {
        (0.12, 0.28)
    } else {
        (0.15, 0.22)
    };
    let edge = color.gamma_multiply(edge);
    tile(p, small_room)
        .fill(mix(color, p.paper, part))
        .border(1., edge)
        .border_l(3., color)
        .hover(move |skin| {
            skin.edge(p.accent);
            if color != p.peach {
                skin.fill(p.strong);
            }
        })
        .kid(strong(p, &one.title).ellipsis())
        .kid_if(one.minutes >= 45. && !one.whole, || {
            small(p, &one.time).px(10.5)
        })
        .label(format!("{} · {}", one.title, one.range))
        .tip(format!("{} · {}", one.title, one.range))
        .on(CalendarAction::Open(one.at))
}

fn slot_tile<'a>(
    p: &'static Palette,
    hours: &Hours,
    slot: &'a Slot,
    picked: bool,
    small_room: bool,
) -> Part<'a> {
    let el = tile(p, small_room).kid(text(&slot.time)).hover(|_| {});
    let el = if picked {
        el.border(1., p.accent).fill(p.btn).ink(Color32::WHITE)
    } else {
        el.dashed(1., p.accent).fill(p.tint).ink(p.accent)
    };
    placed(el, hours, slot.start, slot.minutes)
        .label(format!("Take {} · {}", slot.date, slot.time))
        .selected(picked)
}

/// `.finder`.
fn find<'a>(p: &'static Palette, finder: &'a Finder, width: f32) -> Part<'a> {
    let head = row().gap(6.).mb(12.).kids([
        orb(21.),
        h3(p, "Find a time").grow(),
        btn_icon(p, Look::Plain, Symbol::SmallX, 16., "Close time finder")
            .on(CalendarAction::CloseFinder),
    ]);
    let choices = row().wrap().gap(6.).mb(12.).kids([
        choice(p, "Meet with", &finder.who, None, false)
            .ml(0.)
            .id("finder-who"),
        choice(p, "Meeting length", &finder.length, None, false)
            .ml(0.)
            .id("finder-length"),
    ]);
    let quiet = |words: &'a str| para(words).px(13.).ink(p.muted).mb(14.);
    let slots = finder.slots.iter().enumerate().map(|(at, slot)| {
        let picked = finder.chosen == Some(at);
        let (fill, edge) = if picked {
            (p.tint, p.accent)
        } else {
            (p.raised, p.line)
        };
        full(press(p))
            .css(|css| {
                css.flex_direction = FlexDirection::Column;
                css.align_items = AlignItems::START;
            })
            .gap(0.)
            .pad(12.)
            .mb(8.)
            .px(13.)
            .border(1., edge)
            .fill(fill)
            .kids([strong(p, &slot.date), small(p, &slot.range).mt(5.)])
            .hover(move |skin| {
                if !picked {
                    skin.fill(p.strong);
                }
            })
            .selected(picked)
            .on(CalendarAction::Slot(at))
    });
    let foot = block()
        .pad((12., 0., 0.))
        .mt(16.)
        .border_t(1., p.line)
        .kid(small(p, &finder.from).mb(10.))
        .kid(
            btn_of(
                p,
                Look::Primary,
                [text(&finder.review), icon(Symbol::ArrowRight, 14.)],
            )
            .wide()
            .disabled(finder.chosen.is_none())
            .on(CalendarAction::ReviewInvite),
        );
    block()
        .id("finder")
        .w(clamp(248., 0.28 * width, 322.))
        .fixed()
        .scroll()
        .border_l(1., p.line)
        .pad(17.)
        .fill(p.list)
        .kids([head, choices, quiet(&finder.checked)])
        .kids(slots)
        .kid_if(finder.slots.is_empty(), || quiet(&finder.none))
        .kid(foot)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_week_with_an_early_meeting_opens_in_the_morning() {
        let from = |first: u32| Hours {
            first,
            names: (first..18).map(|hour| hour.to_string()).collect(),
            now: None,
        };
        let room = Room {
            width: 1195.,
            window: [1440., 900.],
            narrow: false,
            geni: false,
        };
        let tall = |hours: &Hours| hours.tall(room, 0.);
        // A day of work grows with its page.
        assert_eq!(tall(&from(8)), HOUR);
        assert_eq!(from(8).opens(tall(&from(8))), 0.);
        // The night is above it, and ten hours still fill the window.
        let night = tall(&from(0));
        assert!((night - 67.9).abs() < 0.01, "{night}");
        assert_eq!(from(0).opens(night), 543.);
        // A low window keeps an hour as tall as it needs to be.
        let low = Room {
            window: [1440., 500.],
            ..room
        };
        assert_eq!(from(0).tall(low, 0.), HOUR);
    }
}
