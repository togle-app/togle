//! Lays out and paints a part of the interface by the rules of CSS.
//!
//! A page is a tree of boxes with the sizes, gaps and colors of its design.
//! [`show`] measures the tree, places it, paints it and returns what someone
//! pressed. The code of a page reads like its markup:
//!
//! ```ignore
//! let page = col().pad((23., 25.)).kids([
//!     row().kids([icon(Symbol::Sun, 17.), text("Today").font(13., 530)]),
//!     btn("Open").on(Action::Open),
//! ]);
//! let seen = show(ui, rect, page);
//! ```
use crate::{theme::palette, ui::Symbol};
use egui::{Align, Color32, Id, Painter, Rect, Sense, Ui};
use std::rc::Rc;
use taffy::prelude::{
    AlignItems, AlignSelf, Dimension, Display, FlexDirection, FlexWrap, JustifyContent,
    LengthPercentage, LengthPercentageAuto, Position, Style, TaffyAuto, TrackSizingFunction,
};

mod boxes;
mod earlier;
mod entry;
mod overlay;
mod page;
mod parts;
mod stay;
mod text;
mod tree;
pub use boxes::{Shade, Skin, Wash, border_width, mix, snap};
pub use earlier::earlier;
pub use entry::{Entry, entry, entry_spaced};
pub(crate) use overlay::title_bar;
pub use overlay::{
    Dialog, Form, Sheet, after_dialog, dialog, dialog_as, keep_dialogs, note_stays, pass_begins,
    pass_is_whole, passing, sheet, starts_in, toast, under_dialog, warning,
};
pub use page::{Lies, chosen, covered, go_back, goes_back, lies, take_chosen};
pub use parts::*;
pub use stay::Stay;
pub use text::{Face, Note, Span, Type, Wrap, notes, span, typed_rows, width_of};
pub use tree::{Laid, Seen, lay, show, show_flow};

type Change<'a> = Box<dyn Fn(&mut Skin) + 'a>;

/// One box with everything in it. `A` is what a press on it can mean.
pub struct El<'a, A = ()>(Box<Node<'a, A>>);

struct Node<'a, A> {
    css: Style,
    /// Top, right, bottom and left, before they snap to device pixels.
    borders: [f32; 4],
    set: text::TypeSet,
    skin: Skin,
    hover: Option<Change<'a>>,
    lit: Option<Change<'a>>,
    group: bool,
    body: Body<'a, A>,
    press: Option<A>,
    context: Option<A>,
    sense: Option<Sense>,
    key: Option<Id>,
    label: Option<String>,
    about: Option<String>,
    tip: Option<String>,
    role: Option<egui::WidgetType>,
    /// A screen reader says it as soon as it shows.
    alert: bool,
    selected: Option<bool>,
    disabled: bool,
    /// What it fades to while it can't be used.
    faded: f32,
    clip: bool,
    scroll: Option<Scroll>,
    /// Keeps the room of the scroll bar free also without one.
    steady: bool,
    /// Stands for the text that scrolls, to know whether someone read it.
    reads: Option<Id>,
    selectable: bool,
    reveal: Option<Option<Align>>,
    /// Scrolls to the middle when it is out of sight.
    seek: bool,
    /// It is as wide as the widest of these.
    fits: Vec<String>,
    /// How wide egui widgets are where nothing limits them.
    wants: f32,
    /// How it looks with the focus, and whether it also gets a ring.
    focus: Option<(Change<'a>, bool)>,
    /// Scrolls just as far as it takes to show all of it.
    near: bool,
    /// Stays this far from the top of what scrolls.
    sticky: Option<f32>,
    /// Lies over the boxes beside it.
    z: Option<i32>,
    /// The least height of the place that takes a press.
    reach: f32,
}

type Draw<'a> = Box<dyn FnOnce(&Painter, Rect, Color32) + 'a>;
type Widget<'a> = Box<dyn FnOnce(&mut Ui) + 'a>;
type Drawn<'a> = Rc<dyn Fn(&Painter, Rect, Color32) + 'a>;
type Sign<'a> = Rc<dyn Fn(&mut Ui) + 'a>;

enum Body<'a, A> {
    Kids(Vec<El<'a, A>>),
    Words(Vec<Span>),
    /// A line icon in the color of the text around it.
    Icon(Symbol),
    /// Paints into its box. It also gets the color of the text around it.
    Draw(Draw<'a>),
    /// The same for a page that stays, which paints it in every frame.
    Drawn(Drawn<'a>),
    /// Egui widgets in a box whose size the page sets.
    Widget(Widget<'a>),
    /// The same for a page that stays.
    Sign(Sign<'a>),
    /// Egui widgets that say themselves how tall they are.
    Flow(Widget<'a>),
}

impl<A> Body<'_, A> {
    /// What the box paints now. What can paint once more stays in the box.
    fn take(&mut self) -> Self {
        match self {
            Self::Icon(symbol) => Self::Icon(*symbol),
            Self::Drawn(paint) => Self::Drawn(paint.clone()),
            Self::Sign(add) => Self::Sign(add.clone()),
            _ => std::mem::replace(self, Self::Kids(Vec::new())),
        }
    }

    /// It can be painted in more than one frame.
    fn stays(&self) -> bool {
        !matches!(self, Self::Draw(_) | Self::Widget(_) | Self::Flow(_))
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Scroll {
    /// Stays at the end while more comes in.
    pub stick: bool,
    /// A bar lies over the page and takes no room, as on a phone.
    pub overlay: bool,
    /// It also scrolls sideways when its content is wider.
    pub sideways: bool,
    /// How far down it is when it opens.
    pub starts: f32,
}

/// One, two, three or four lengths, in the order of CSS.
pub struct Sides([f32; 4]);

impl From<f32> for Sides {
    fn from(all: f32) -> Self {
        Self([all; 4])
    }
}

impl From<(f32, f32)> for Sides {
    fn from((y, x): (f32, f32)) -> Self {
        Self([y, x, y, x])
    }
}

impl From<(f32, f32, f32)> for Sides {
    fn from((top, x, bottom): (f32, f32, f32)) -> Self {
        Self([top, x, bottom, x])
    }
}

impl From<(f32, f32, f32, f32)> for Sides {
    fn from((top, right, bottom, left): (f32, f32, f32, f32)) -> Self {
        Self([top, right, bottom, left])
    }
}

fn boxed<'a, A>(mut css: Style, body: Body<'a, A>) -> El<'a, A> {
    // A box with a place of its own takes it from the box around it.
    css.position = Position::Relative;
    El(Box::new(Node {
        css,
        borders: [0.; 4],
        set: Default::default(),
        skin: Skin::default(),
        hover: None,
        lit: None,
        group: false,
        body,
        press: None,
        context: None,
        sense: None,
        key: None,
        label: None,
        about: None,
        tip: None,
        role: None,
        alert: false,
        selected: None,
        disabled: false,
        faded: tree::FADED,
        clip: false,
        scroll: None,
        steady: false,
        reads: None,
        selectable: false,
        reveal: None,
        seek: false,
        fits: Vec::new(),
        wants: 0.,
        focus: None,
        near: false,
        sticky: None,
        z: None,
        reach: 0.,
    }))
}

fn container<'a, A>(display: Display) -> El<'a, A> {
    let mut css = Style {
        display,
        ..Default::default()
    };
    css.min_size.width = LengthPercentageAuto::length(0.);
    boxed(css, Body::Kids(Vec::new()))
}

/// `display: block`: one thing below the other, and margins that meet
/// collapse.
pub fn block<'a, A>() -> El<'a, A> {
    container(Display::Block)
}

/// `display: flex`, from left to right.
pub fn flex<'a, A>() -> El<'a, A> {
    container(Display::Flex)
}

/// `display: flex; flex-direction: column`.
pub fn col<'a, A>() -> El<'a, A> {
    let mut el = flex();
    el.0.css.flex_direction = FlexDirection::Column;
    el
}

/// The class `row` of the design: centered, with gaps of 9.
pub fn row<'a, A>() -> El<'a, A> {
    flex().align(AlignItems::CENTER).gap(9.)
}

/// The class `inline` of the design: centered, with gaps of 6.
pub fn inline<'a, A>() -> El<'a, A> {
    let mut el = flex().align(AlignItems::CENTER).gap(6.).line(1.4);
    // It is as wide as what is in it, also in a block.
    el.0.css.justify_self = Some(AlignSelf::START);
    el
}

/// `display: grid` with these columns.
pub fn grid<'a, A>(columns: impl IntoIterator<Item = TrackSizingFunction>) -> El<'a, A> {
    let mut el = container(Display::Grid);
    el.0.css.grid_template_columns = columns.into_iter().map(Into::into).collect();
    el
}

/// `flex: 1`, which pushes what follows to the end.
pub fn space<'a, A>() -> El<'a, A> {
    flex().grow()
}

pub fn text<'a, A>(words: impl Into<String>) -> El<'a, A> {
    rich([span(words)])
}

/// Text in several colors or weights.
pub fn rich<'a, A>(spans: impl IntoIterator<Item = Span>) -> El<'a, A> {
    let css = Style {
        display: Display::Block,
        ..Default::default()
    };
    boxed(css, Body::Words(spans.into_iter().collect()))
}

/// A box of this size that paints itself.
pub fn draw<'a, A>(
    width: f32,
    height: f32,
    paint: impl FnOnce(&Painter, Rect, Color32) + 'a,
) -> El<'a, A> {
    let el = boxed(Style::default(), Body::Draw(Box::new(paint)));
    el.w(width).h(height).fixed()
}

/// The same for a page that can stay, see [`Stay`].
pub fn drawn<'a, A>(
    width: f32,
    height: f32,
    paint: impl Fn(&Painter, Rect, Color32) + 'a,
) -> El<'a, A> {
    let el = boxed(Style::default(), Body::Drawn(Rc::new(paint)));
    el.w(width).h(height).fixed()
}

/// A line icon in the color of the text around it.
pub fn icon<'a, A>(symbol: Symbol, size: f32) -> El<'a, A> {
    boxed(Style::default(), Body::Icon(symbol))
        .square(size)
        .fixed()
}

/// Egui widgets in a box. Give it its size, or let it grow.
pub fn widget<'a, A>(add: impl FnOnce(&mut Ui) + 'a) -> El<'a, A> {
    let el = boxed(Style::default(), Body::Widget(Box::new(add)));
    el.min_w(0.).min_h(0.)
}

/// The same for a page that can stay, see [`Stay`]. A mark that moves is one.
pub fn sign<'a, A>(add: impl Fn(&mut Ui) + 'a) -> El<'a, A> {
    let el = boxed(Style::default(), Body::Sign(Rc::new(add)));
    el.min_w(0.).min_h(0.)
}

/// Egui widgets that take the width of their place and as much height as they
/// need. The key finds that height again in the next frame. A box that is as
/// wide as its content needs to know their width: see [`El::wants`].
pub fn flow<'a, A>(key: impl std::hash::Hash, add: impl FnOnce(&mut Ui) + 'a) -> El<'a, A> {
    let el = boxed(Style::default(), Body::Flow(Box::new(add)));
    el.id(key).min_w(0.)
}

/// What a page draws nothing for.
pub fn nothing<'a, A>() -> El<'a, A> {
    let css = Style {
        display: Display::None,
        ..Default::default()
    };
    boxed(css, Body::Kids(Vec::new()))
}

impl<'a, A> El<'a, A> {
    pub fn kid(mut self, kid: El<'a, A>) -> Self {
        if let Body::Kids(kids) = &mut self.0.body {
            kids.push(kid);
        }
        self
    }

    pub fn kids(mut self, more: impl IntoIterator<Item = El<'a, A>>) -> Self {
        if let Body::Kids(kids) = &mut self.0.body {
            kids.extend(more);
        }
        self
    }

    pub fn kid_if(self, shown: bool, kid: impl FnOnce() -> El<'a, A>) -> Self {
        if shown { self.kid(kid()) } else { self }
    }

    pub fn maybe(self, kid: Option<El<'a, A>>) -> Self {
        self.kids(kid)
    }

    /// Changes every box directly in it, as `> *` does.
    pub fn each(mut self, change: impl Fn(Self) -> Self) -> Self {
        if let Body::Kids(kids) = &mut self.0.body {
            *kids = std::mem::take(kids).into_iter().map(change).collect();
        }
        self
    }

    /// Changes it only when something holds.
    pub fn when(self, holds: bool, change: impl FnOnce(Self) -> Self) -> Self {
        if holds { change(self) } else { self }
    }

    /// The style as the layout library knows it, for what has no name here.
    pub fn css(mut self, change: impl FnOnce(&mut Style)) -> Self {
        change(&mut self.0.css);
        self
    }

    pub fn w(self, width: f32) -> Self {
        self.css(|css| css.size.width = Dimension::length(width))
    }

    pub fn h(self, height: f32) -> Self {
        self.css(|css| css.size.height = Dimension::length(height))
    }

    pub fn square(self, side: f32) -> Self {
        self.w(side).h(side)
    }

    /// `width` as a part of the box around it, from 0 to 1.
    pub fn w_part(self, part: f32) -> Self {
        self.css(|css| css.size.width = Dimension::percent(part))
    }

    /// `width: 100%`.
    pub fn wide(self) -> Self {
        self.w_part(1.)
    }

    pub fn min_w(self, width: f32) -> Self {
        self.css(|css| css.min_size.width = LengthPercentageAuto::length(width))
    }

    pub fn min_h(self, height: f32) -> Self {
        self.css(|css| css.min_size.height = LengthPercentageAuto::length(height))
    }

    pub fn max_w(self, width: f32) -> Self {
        self.css(|css| css.max_size.width = LengthPercentageAuto::length(width))
    }

    pub fn max_h(self, height: f32) -> Self {
        self.css(|css| css.max_size.height = LengthPercentageAuto::length(height))
    }

    pub fn max_w_part(self, part: f32) -> Self {
        self.css(|css| css.max_size.width = LengthPercentageAuto::percent(part))
    }

    /// The class `grow`: `flex: 1 1 0%; min-width: 0; min-height: 0`.
    pub fn grow(self) -> Self {
        self.css(|css| {
            css.flex_grow = 1.;
            css.flex_shrink = 1.;
            css.flex_basis = Dimension::percent(0.);
        })
        .min_w(0.)
        .min_h(0.)
    }

    /// `flex: none`.
    pub fn fixed(self) -> Self {
        self.css(|css| {
            css.flex_grow = 0.;
            css.flex_shrink = 0.;
        })
    }

    /// `flex-shrink: 0`.
    pub fn no_shrink(self) -> Self {
        self.css(|css| css.flex_shrink = 0.)
    }

    /// `flex: 1`, but never narrower than what is in it.
    pub fn stretch(self) -> Self {
        self.css(|css| {
            css.flex_grow = 1.;
            css.flex_shrink = 1.;
            css.flex_basis = Dimension::percent(0.);
        })
    }

    /// `flex: grow shrink basis`.
    pub fn flexes(self, grow: f32, shrink: f32, basis: f32) -> Self {
        self.css(|css| {
            css.flex_grow = grow;
            css.flex_shrink = shrink;
            css.flex_basis = Dimension::length(basis);
        })
    }

    pub fn wrap(self) -> Self {
        self.css(|css| css.flex_wrap = FlexWrap::Wrap)
    }

    pub fn gap(self, gap: f32) -> Self {
        self.gaps(gap, gap)
    }

    /// Between rows, and between columns.
    pub fn gaps(self, y: f32, x: f32) -> Self {
        self.css(|css| {
            css.gap.height = LengthPercentage::length(y);
            css.gap.width = LengthPercentage::length(x);
        })
    }

    pub fn pad(self, sides: impl Into<Sides>) -> Self {
        let [top, right, bottom, left] = sides.into().0.map(LengthPercentage::length);
        self.css(|css| {
            css.padding = taffy::geometry::Rect {
                left,
                right,
                top,
                bottom,
            };
        })
    }

    pub fn m(self, sides: impl Into<Sides>) -> Self {
        let [top, right, bottom, left] = sides.into().0.map(LengthPercentageAuto::length);
        self.css(|css| {
            css.margin = taffy::geometry::Rect {
                left,
                right,
                top,
                bottom,
            };
        })
    }

    pub fn mt(self, top: f32) -> Self {
        self.css(|css| css.margin.top = LengthPercentageAuto::length(top))
    }

    pub fn mb(self, bottom: f32) -> Self {
        self.css(|css| css.margin.bottom = LengthPercentageAuto::length(bottom))
    }

    pub fn ml(self, left: f32) -> Self {
        self.css(|css| css.margin.left = LengthPercentageAuto::length(left))
    }

    pub fn mr(self, right: f32) -> Self {
        self.css(|css| css.margin.right = LengthPercentageAuto::length(right))
    }

    /// `margin-left: auto`: to the right end.
    pub fn to_end(self) -> Self {
        self.css(|css| css.margin.left = LengthPercentageAuto::AUTO)
    }

    /// `margin-inline: auto`: in the middle of what is wider.
    pub fn centered(self) -> Self {
        self.css(|css| {
            css.margin.left = LengthPercentageAuto::AUTO;
            css.margin.right = LengthPercentageAuto::AUTO;
        })
    }

    pub fn align(self, align: AlignItems) -> Self {
        self.css(|css| css.align_items = align)
    }

    pub fn align_self(self, align: AlignSelf) -> Self {
        self.css(|css| css.align_self = Some(align))
    }

    pub fn justify(self, justify: JustifyContent) -> Self {
        self.css(|css| css.justify_content = justify)
    }

    /// `place-items: center` for a single thing in a box.
    pub fn center(self) -> Self {
        self.align(AlignItems::CENTER)
            .justify(JustifyContent::CENTER)
    }

    /// `position: absolute` in the box around it. `None` leaves a side free.
    pub fn at(
        self,
        top: Option<f32>,
        right: Option<f32>,
        bottom: Option<f32>,
        left: Option<f32>,
    ) -> Self {
        let side = |length: Option<f32>| {
            length.map_or(LengthPercentageAuto::AUTO, LengthPercentageAuto::length)
        };
        self.css(|css| {
            css.position = Position::Absolute;
            css.inset = taffy::geometry::Rect {
                left: side(left),
                right: side(right),
                top: side(top),
                bottom: side(bottom),
            };
        })
    }

    /// Text size and weight in one.
    pub fn font(self, size: f32, weight: u16) -> Self {
        self.px(size).weight(weight)
    }

    pub fn px(mut self, size: f32) -> Self {
        self.0.set.size = Some(size);
        self
    }

    pub fn weight(mut self, weight: u16) -> Self {
        self.0.set.weight = Some(weight);
        self
    }

    /// `letter-spacing` in points.
    pub fn spacing(mut self, spacing: f32) -> Self {
        self.0.set.spacing = Some(spacing);
        self
    }

    /// `line-height` as a number.
    pub fn line(mut self, times: f32) -> Self {
        self.0.set.line = Some(times);
        self
    }

    /// `line-height` in points.
    pub fn line_px(mut self, height: f32) -> Self {
        self.0.set.line = Some(-height);
        self
    }

    pub fn face(mut self, face: Face) -> Self {
        self.0.set.face = Some(face);
        self
    }

    /// `font-variant-numeric: tabular-nums`.
    pub fn tabular(mut self) -> Self {
        self.0.set.tabular = Some(true);
        self
    }

    pub fn upper(mut self) -> Self {
        self.0.set.upper = Some(true);
        self
    }

    /// `text-indent`: leaves room for a small mark before the first line.
    pub fn indent(mut self, points: f32) -> Self {
        self.0.set.indent = Some(points);
        self
    }

    pub fn words(mut self, wrap: Wrap) -> Self {
        self.0.set.wrap = Some(wrap);
        self
    }

    /// `white-space: nowrap`.
    pub fn nowrap(self) -> Self {
        self.words(Wrap::Never)
    }

    /// The class `ellipsis`.
    pub fn ellipsis(self) -> Self {
        self.words(Wrap::Ellipsis).min_w(0.)
    }

    pub fn text_align(mut self, align: Align) -> Self {
        self.0.set.align = Some(align);
        self
    }

    pub fn ink(mut self, ink: Color32) -> Self {
        self.0.skin.ink = Some(ink);
        self
    }

    pub fn fill(mut self, fill: Color32) -> Self {
        self.0.skin.fill = fill;
        self
    }

    pub fn wash(mut self, wash: Wash) -> Self {
        self.0.skin.wash = Some(wash);
        self
    }

    pub fn radius(mut self, radius: f32) -> Self {
        self.0.skin.radius = [radius; 4];
        self
    }

    /// Top left, top right, bottom right and bottom left.
    pub fn radii(mut self, radius: [f32; 4]) -> Self {
        self.0.skin.radius = radius;
        self
    }

    pub fn border(mut self, width: f32, color: Color32) -> Self {
        self.0.borders = [width; 4];
        self.0.skin.edge = [color; 4];
        self
    }

    /// `border: dashed`, a row of short lines.
    pub fn dashed(mut self, width: f32, color: Color32) -> Self {
        self.0.skin.dashed = true;
        self.border(width, color)
    }

    fn side(mut self, side: usize, width: f32, color: Color32) -> Self {
        self.0.borders[side] = width;
        self.0.skin.edge[side] = color;
        self
    }

    pub fn border_t(self, width: f32, color: Color32) -> Self {
        self.side(0, width, color)
    }

    pub fn border_r(self, width: f32, color: Color32) -> Self {
        self.side(1, width, color)
    }

    pub fn border_b(self, width: f32, color: Color32) -> Self {
        self.side(2, width, color)
    }

    pub fn border_l(self, width: f32, color: Color32) -> Self {
        self.side(3, width, color)
    }

    pub fn shadow(mut self, x: f32, y: f32, blur: f32, spread: f32, color: Color32) -> Self {
        self.0.skin.shades.push(Shade {
            x,
            y,
            blur,
            spread,
            color,
        });
        self
    }

    /// `box-shadow: inset x y 0 width color`.
    pub fn inset(mut self, x: f32, y: f32, width: f32, color: Color32) -> Self {
        self.0.skin.inset = Some(([x, y], width, color));
        self
    }

    pub fn opacity(mut self, opacity: f32) -> Self {
        self.0.skin.opacity = opacity;
        self
    }

    /// How it looks under the pointer.
    pub fn hover(mut self, change: impl Fn(&mut Skin) + 'a) -> Self {
        self.0.hover = Some(Box::new(change));
        self
    }

    /// The pointer over this box counts for everything in it that has
    /// [`Self::lit`].
    pub fn group(mut self) -> Self {
        self.0.group = true;
        self
    }

    /// How it looks while the pointer is over the group around it.
    pub fn lit(mut self, change: impl Fn(&mut Skin) + 'a) -> Self {
        self.0.lit = Some(Box::new(change));
        self
    }

    /// How it looks while it has the focus. `ring` keeps the line around it
    /// that every other box gets.
    pub fn focus(mut self, ring: bool, change: impl Fn(&mut Skin) + 'a) -> Self {
        self.0.focus = Some((Box::new(change), ring));
        self
    }

    /// What a press means.
    pub fn on(mut self, action: A) -> Self {
        self.0.press = Some(action);
        self
    }

    pub fn on_context(mut self, action: A) -> Self {
        self.0.context = Some(action);
        self
    }

    /// For a box that reads its own [`Response`] through [`Seen::get`].
    pub fn sense(mut self, sense: Sense) -> Self {
        self.0.sense = Some(sense);
        self
    }

    /// Finds the box again: in [`Seen`], and in the next frame when the list
    /// around it changes.
    pub fn id(mut self, key: impl std::hash::Hash) -> Self {
        self.0.key = Some(Id::new(key));
        self
    }

    /// Its name for a screen reader. Without one, that is the text in it.
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.0.label = Some(label.into());
        self
    }

    /// What a screen reader says after the name, when the name is not all of
    /// the text in it.
    pub fn describe(mut self, about: impl Into<String>) -> Self {
        self.0.about = Some(about.into()).filter(|about| !about.is_empty());
        self
    }

    /// A note beside the pointer.
    pub fn tip(mut self, tip: impl Into<String>) -> Self {
        self.0.tip = Some(tip.into());
        self
    }

    pub fn role(mut self, role: egui::WidgetType) -> Self {
        self.0.role = Some(role);
        self
    }

    /// A text that a screen reader says at once, such as what went wrong.
    pub fn alert(mut self) -> Self {
        self.0.alert = true;
        self
    }

    /// Whether it is the chosen one, for a screen reader.
    pub fn selected(mut self, selected: bool) -> Self {
        self.0.selected = Some(selected);
        self
    }

    /// Fades it and stops its presses. A button of its own color keeps that.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.0.disabled = disabled;
        if disabled {
            self.0.skin.opacity = self.0.faded;
        }
        self
    }

    /// A `select` that can't be used stays easier to read than a button.
    pub(crate) fn like_select(mut self) -> Self {
        self.0.faded = 0.7;
        self.role(egui::WidgetType::ComboBox)
    }

    /// `position: sticky` with this much room above it.
    pub fn sticky(mut self, top: f32) -> Self {
        self.0.sticky = Some(top);
        self
    }

    /// `z-index`, among the boxes beside it.
    pub fn z(mut self, z: i32) -> Self {
        self.0.z = Some(z);
        self
    }

    /// A finger can also press just above it and below it, in a place of at
    /// least this height. It keeps its look and its room on the page.
    pub fn reach(mut self, height: f32) -> Self {
        self.0.reach = height;
        self
    }

    /// `overflow: hidden`. The corners stay square.
    pub fn clip(mut self) -> Self {
        self.0.clip = true;
        self.css(|css| {
            css.overflow.x = taffy::style::Overflow::Hidden;
            css.overflow.y = taffy::style::Overflow::Hidden;
        })
    }

    /// `overflow: auto` from top to bottom.
    pub fn scroll(self) -> Self {
        self.scrolls(Scroll::default())
    }

    pub fn scrolls(mut self, scroll: Scroll) -> Self {
        self.0.scroll = Some(scroll);
        self.css(|css| {
            css.overflow.x = taffy::style::Overflow::Hidden;
            css.overflow.y = if scroll.sideways {
                taffy::style::Overflow::Hidden
            } else {
                taffy::style::Overflow::Scroll
            };
        })
    }

    /// `scrollbar-gutter: stable`: what scrolls is as wide with a bar as
    /// without one.
    pub fn steady(mut self) -> Self {
        self.0.steady = true;
        self
    }

    /// Follows whether the end of what scrolls was in view, and says that it
    /// goes on until then. `text` stands for exactly these words. Something
    /// that waits for it asks `ui::sight::was_read`.
    pub(crate) fn reads(mut self, text: Id) -> Self {
        self.0.reads = Some(text);
        self
    }

    /// Lets someone mark and copy the text.
    pub fn selectable(mut self) -> Self {
        self.0.selectable = true;
        self
    }

    /// Gives its presses the meaning that they have in the page around it.
    pub fn map<B>(self, change: impl Fn(A) -> B) -> El<'a, B> {
        self.turn(&change)
    }

    fn turn<B>(self, change: &dyn Fn(A) -> B) -> El<'a, B> {
        let Node {
            css,
            borders,
            set,
            skin,
            hover,
            lit,
            group,
            body,
            press,
            context,
            sense,
            key,
            label,
            about,
            tip,
            role,
            alert,
            selected,
            disabled,
            faded,
            clip,
            scroll,
            steady,
            reads,
            selectable,
            reveal,
            near,
            seek,
            fits,
            wants,
            focus,
            sticky,
            z,
            reach,
        } = *self.0;
        let body = match body {
            Body::Kids(kids) => Body::Kids(kids.into_iter().map(|kid| kid.turn(change)).collect()),
            Body::Words(spans) => Body::Words(spans),
            Body::Icon(symbol) => Body::Icon(symbol),
            Body::Draw(paint) => Body::Draw(paint),
            Body::Drawn(paint) => Body::Drawn(paint),
            Body::Widget(add) => Body::Widget(add),
            Body::Sign(add) => Body::Sign(add),
            Body::Flow(add) => Body::Flow(add),
        };
        El(Box::new(Node {
            css,
            borders,
            set,
            skin,
            hover,
            lit,
            group,
            body,
            press: press.map(change),
            context: context.map(change),
            sense,
            key,
            label,
            about,
            tip,
            role,
            alert,
            selected,
            disabled,
            faded,
            clip,
            scroll,
            steady,
            reads,
            selectable,
            reveal,
            near,
            seek,
            fits,
            wants,
            focus,
            sticky,
            z,
            reach,
        }))
    }

    /// Scrolls it into view in this frame. `None` moves as little as it can.
    pub fn reveal(mut self, align: Option<Align>) -> Self {
        self.0.reveal = Some(align);
        self
    }

    /// Jumps in this frame until its top is in the middle of what shows,
    /// unless all of it shows already.
    pub fn seek(mut self) -> Self {
        self.0.seek = true;
        self
    }

    /// How wide the widgets of a [`flow`] are where nothing limits them, as
    /// with a text on one line. Without it a box around them that is only as
    /// wide as its content has no room for them.
    pub fn wants(mut self, width: f32) -> Self {
        self.0.wants = width;
        self
    }

    /// As wide as the widest of these texts on one line, in whole points.
    pub fn fits(mut self, texts: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.0.fits = texts.into_iter().map(Into::into).collect();
        self
    }

    /// `scrollIntoView({block: 'nearest'})`: jumps in this frame, and only as
    /// far as it takes to show all of it.
    pub fn nearest(mut self) -> Self {
        self.0.near = true;
        self
    }
}

/// The room that the window has left for a page, without a margin around it.
pub fn page<R>(ctx: &egui::Context, add: impl FnOnce(&mut Ui) -> R) -> R {
    let bare = egui::CentralPanel::default().frame(egui::Frame::NONE);
    let lies = page::how_it_lies(ctx);
    let shown = bare.show(ctx, |ui| match lies {
        Lies::Alone => add(ui),
        Lies::Under(list) => {
            let room = ui.max_rect();
            ui.set_clip_rect(room.with_max_x(room.left() + list));
            add(ui)
        }
        Lies::Over => ui.push_id("over", add).inner,
    });
    shown.inner
}

/// Whether the interface has the layout of a phone: on a phone, and in a
/// window that is as narrow as one. A page beside the panel of Geni can have
/// less room than that in a wide window, so it gets this as a part of its data.
pub fn narrow(ctx: &egui::Context) -> bool {
    crate::theme::on_phone(ctx) || ctx.content_rect().width() < NARROW
}

/// Below this width a window looks like a phone.
const NARROW: f32 = 740.;

/// The sizes of a CSS `clamp(low, value, high)`.
pub fn clamp(low: f32, value: f32, high: f32) -> f32 {
    value.min(high).max(low)
}

/// The colors of the design for the theme that shows.
pub fn colors(ui: &Ui) -> &'static crate::theme::Palette {
    palette(ui.visuals())
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Context, RawInput, pos2, vec2};

    #[test]
    fn a_phone_is_narrow_at_any_width_and_a_window_below_740() {
        let shows = |phone: bool, width: f32| {
            let ctx = Context::default();
            if phone {
                crate::theme::apply(&ctx);
            } else {
                crate::theme::apply_desktop(&ctx);
            }
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(width, 800.))),
                ..Default::default()
            };
            let mut found = false;
            let _ = ctx.run(input, |ctx| found = narrow(ctx));
            found
        };
        assert!(shows(false, 739.));
        assert!(!shows(false, 740.));
        assert!(shows(true, 390.));
        assert!(shows(true, 1180.));
    }
}
