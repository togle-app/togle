//! The navigation: the sidebar with its edge that someone can drag, and the
//! strip at the bottom of a phone.
use super::{
    FrameAction, Tab,
    bar::news,
    room::{ICONS, NAMES, Sides, by_key, sidebar_width},
};
use crate::{theme::Palette, ui::Symbol, view::*};
use egui::{
    Color32, CursorIcon, EventFilter, Key, Modifiers, Rect, Response, Sense, Ui, Vec2, WidgetInfo,
    vec2,
};
use taffy::prelude::{AlignItems, AlignSelf, JustifyContent};

/// What the navigation shows.
pub struct Side {
    pub chosen: Option<Tab>,
    /// How many things need the person.
    pub today: usize,
    /// How many messages wait for an answer.
    pub inbox: usize,
    /// When the next meeting starts, such as "In 15 min".
    pub calendar: Option<String>,
    /// A meeting is recorded now.
    pub recording: bool,
    pub person: Person,
}

pub struct Person {
    pub name: String,
    pub letters: String,
    pub tone: Color32,
}

impl Side {
    /// What a screen reader says about a place.
    fn label(&self, tab: Tab) -> String {
        let name = tab.name();
        match tab {
            Tab::Today if self.today > 0 => format!("{name}, {} waiting for you", self.today),
            Tab::Inbox if self.inbox > 0 => format!("{name}, {} to answer", self.inbox),
            Tab::Calendar if self.recording => format!("{name}, recording"),
            Tab::Calendar => match &self.calendar {
                Some(when) => format!("{name}, {when}"),
                None => name.to_owned(),
            },
            _ => name.to_owned(),
        }
    }
}

/// The sidebar in this width, beside a page in a window of this size. The box
/// with the key "sessions" is the room for the session tree.
pub fn sidebar<'a>(
    p: &'static Palette,
    side: &Side,
    width: f32,
    window: Vec2,
) -> El<'a, FrameAction> {
    let slim = width <= ICONS;
    let low = window.y <= 660.;
    let places = Tab::listed(false).map(|tab| {
        let chosen = side.chosen == Some(tab);
        item(p, chosen)
            .h(if low { 30. } else { 34. })
            .when(slim, |el| el.pad(0.).justify(JustifyContent::CENTER))
            .label(side.label(tab))
            .selected(chosen)
            .tip(format!("{} · Alt+{}", tab.name(), tab.number()))
            .on(FrameAction::Go(tab))
            .kid(icon(tab.symbol(), 17.))
            .kid_if(!slim, || text(tab.name()).grow())
            .maybe(waits(p, side, tab, slim))
    });
    col()
        .align(AlignItems::STRETCH)
        .fill(p.rail)
        .border_r(1., p.line)
        .pad((0., 10.))
        .clip()
        .kids([
            col()
                .align(AlignItems::STRETCH)
                .gap(2.)
                .mt(if low { 5. } else { 10. })
                .fixed()
                .kids(places),
            // Icons reach down to the person, and the tree ends a little above.
            block()
                .id("sessions")
                .grow()
                .m((13., 0., if slim { 0. } else { 6. }, 0.)),
            person(p, &side.person, slim),
        ])
}

fn item<'a>(p: &'static Palette, chosen: bool) -> El<'a, FrameAction> {
    press(p)
        .justify(JustifyContent::FLEX_START)
        .gap(10.)
        .pad((0., 10.))
        .font(13., if chosen { 620 } else { 525 })
        .ink(if chosen { p.accent } else { p.body })
        .when(chosen, |el| el.fill(p.picked))
        .hover(move |skin| {
            // The chosen one keeps its color under the pointer.
            if !chosen {
                skin.fill(p.raised).ink(p.ink);
            }
        })
        .no_shrink()
}

/// What stands at the end of a place.
fn waits<'a>(
    p: &'static Palette,
    side: &Side,
    tab: Tab,
    slim: bool,
) -> Option<El<'a, FrameAction>> {
    let words = |words: String| small(p, words).font(11., 480).nowrap().no_shrink();
    match tab {
        Tab::Today if side.today == 0 => None,
        Tab::Today if slim => Some(dot(p.warn).at(Some(3.), Some(5.), None, None)),
        Tab::Today => Some(news(p, side.today)),
        Tab::Calendar if side.recording && slim => {
            Some(dot(p.bad).at(Some(3.), Some(5.), None, None))
        }
        Tab::Calendar if side.recording => Some(words("Recording".to_owned()).ink(p.bad)),
        _ if slim => None,
        Tab::Inbox if side.inbox > 0 => Some(words(format!("{} to answer", side.inbox))),
        Tab::Calendar => side.calendar.clone().map(words),
        _ => None,
    }
}

fn person<'a>(p: &'static Palette, person: &Person, slim: bool) -> El<'a, FrameAction> {
    press(p)
        .id("person")
        .gap(9.)
        .pad((0., if slim { 0. } else { 8. }))
        .min_h(if slim { 51. } else { 50. })
        .radius(0.)
        .border_t(1., p.line)
        .font(12.5, 525)
        .ink(p.muted)
        .no_shrink()
        .justify(if slim {
            JustifyContent::CENTER
        } else {
            JustifyContent::FLEX_START
        })
        .hover(|skin| {
            skin.fill(p.raised).ink(p.ink);
        })
        .label("Settings and connections")
        .tip("Settings and connections")
        .on(FrameAction::Settings)
        .kid(avatar(&person.letters, person.tone, 28.))
        .when(!slim, |el| {
            el.kids([
                text(&person.name).ink(p.ink).ellipsis().grow(),
                icon(Symbol::Settings, 16.),
            ])
        })
}

/// What someone made of the width of the sidebar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Edge {
    /// While the pointer holds the edge there is a new one in every frame.
    Width(f32),
    /// The one that it has by itself.
    Usual,
}

/// The edge of the sidebar in this box, which someone can drag. It is 10 wide,
/// with the edge in the middle.
pub fn divider(ui: &mut Ui, sidebar: Rect, sides: Sides) -> Option<Edge> {
    if sides.limit < NAMES {
        return None;
    }
    let place = Rect::from_center_size(sidebar.right_center(), vec2(10., sidebar.height()));
    let id = ui.id().with("resize-sidebar");
    let response = ui
        .interact(place, id, Sense::click_and_drag())
        .on_hover_cursor(CursorIcon::ResizeHorizontal);
    paint(ui, &response, place, sides.sidebar);
    if response.double_clicked() {
        return Some(Edge::Usual);
    }
    if response.drag_started() {
        ui.data_mut(|data| data.insert_temp(id, sides.sidebar));
    }
    let start = ui.input(|input| input.pointer.press_origin());
    if response.dragged()
        && let Some(at) = response.interact_pointer_pos()
        && let Some(start) = start
    {
        let from = ui.data(|data| data.get_temp(id)).unwrap_or(sides.sidebar);
        let width = sidebar_width(from + at.x - start.x, sides.limit);
        return Some(Edge::Width(width));
    }
    if !response.has_focus() {
        return None;
    }
    // The arrows move the edge and not the focus.
    let keys = EventFilter {
        horizontal_arrows: true,
        ..Default::default()
    };
    ui.memory_mut(|memory| memory.set_focus_lock_filter(id, keys));
    let known = [Key::Home, Key::End, Key::ArrowLeft, Key::ArrowRight];
    let pressed = |key: &Key| ui.input_mut(|input| input.consume_key(Modifiers::NONE, *key));
    let key = known.into_iter().find(pressed)?;
    by_key(key, sides.sidebar, sides.limit).map(Edge::Width)
}

fn paint(ui: &Ui, response: &Response, place: Rect, width: f32) {
    let value = if width <= ICONS {
        "Icons only".to_owned()
    } else {
        format!("{width} pixels")
    };
    response.widget_info(|| {
        let mut info = WidgetInfo::slider(true, f64::from(width), "Resize sidebar");
        info.current_text_value = Some(value.clone());
        info
    });
    let used = response.hovered() || response.has_focus() || response.dragged();
    // Without motion the line is there at once.
    let time = ui.style().animation_time.min(0.12);
    let line = response.id.with("line");
    let shown = ui.ctx().animate_bool_with_time(line, used, time);
    if shown > 0. {
        let p = colors(ui);
        let line = Rect::from_center_size(place.center(), vec2(2., place.height()));
        ui.painter()
            .rect_filled(line, 0, p.accent.gamma_multiply(shown));
    }
    let tip = "Drag to resize sidebar · Double-click to reset";
    response.clone().on_hover_text(tip);
}

/// How tall the strip is in a window of this height.
pub fn strip_height(window: f32) -> f32 {
    if window <= 500. { 45. } else { 63. }
}

/// The strip at the bottom of a phone, and of a window as narrow as one.
pub fn strip<'a>(p: &'static Palette, side: &Side, window: Vec2) -> El<'a, FrameAction> {
    let low = window.y <= 500.;
    let places = Tab::listed(true).map(|tab| {
        let chosen = side.chosen == Some(tab);
        let ink = if chosen { p.accent } else { p.muted };
        let over = match tab {
            Tab::Today if side.today > 0 => Some(count_over(p, side.today)),
            Tab::Calendar if side.recording => Some(over_icon(dot(p.bad)).pad((3., 0., 0., 8.))),
            _ => None,
        };
        press(p)
            .css(|css| css.flex_direction = taffy::prelude::FlexDirection::Column)
            .grow()
            .gap(4.)
            .pad((3., 2.))
            .min_h(if low { 40. } else { 48. })
            .font(12., 540)
            .ink(ink)
            .hover(move |skin| {
                if !chosen {
                    skin.fill(p.strong);
                }
            })
            .label(side.label(tab))
            .selected(chosen)
            .on(FrameAction::Go(tab))
            .kid(mark(tab, chosen, low))
            .kid(text(tab.name()))
            .maybe(over)
    });
    flex()
        .align(AlignItems::CENTER)
        .align_self(AlignSelf::STRETCH)
        .wide()
        .gap(4.)
        .pad(if low { (0., 8., 0.) } else { (6., 8., 8.) })
        .min_h(if low { 45. } else { 62. })
        .border_t(1., p.line)
        .fill(p.rail)
        .fixed()
        .kids(places)
}

/// The chosen place has a stronger line.
fn mark<'a>(tab: Tab, chosen: bool, low: bool) -> El<'a, FrameAction> {
    let width = if low { 16. } else { 20. };
    draw(width, 20., move |painter, rect, ink| {
        let square = Rect::from_center_size(rect.center(), vec2(width, width));
        if chosen {
            tab.symbol().paint_stroke(painter, square, ink, 2.2);
        } else {
            tab.symbol().paint(painter, square, ink);
        }
    })
}

fn count_over<'a>(p: &'static Palette, many: usize) -> El<'a, FrameAction> {
    let el = news(p, many)
        .min_w(15.)
        .h(15.)
        .pad((0., 4.))
        .px(9.)
        .shadow(0., 0., 0., 2., p.rail);
    over_icon(el)
}

/// Its left edge is a little right of the middle.
fn over_icon(el: El<'_, FrameAction>) -> El<'_, FrameAction> {
    flex()
        .at(Some(1.), Some(0.), None, None)
        .w_part(0.5)
        .pad((0., 0., 0., 5.))
        .kid(el)
}
