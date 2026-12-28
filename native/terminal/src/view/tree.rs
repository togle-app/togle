//! Places the boxes of a page, paints them and finds out what was pressed.
use super::{
    Body, El, Node, Scroll,
    boxes::{self, Skin, Tone, snap},
    text::{Placed, Type, Words, Wrap, span},
};
use crate::{
    theme::{SELECTED, on_phone, palette},
    ui::{
        motion::Curve,
        sight::{self, Painted},
    },
};
use egui::{
    Align, Color32, Context, CornerRadius, CursorIcon, Galley, Id, Layout, Painter, Pos2, Rect,
    Response, ScrollArea, Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2, WidgetInfo, WidgetType,
    pos2,
    scroll_area::{ScrollBarVisibility, State},
    style::ScrollAnimation,
    text_selection::LabelSelectionState,
    vec2,
};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};
use taffy::{
    AvailableSpace, LayoutInput, LayoutOutput, NodeId, TaffyTree, compute_leaf_layout,
    geometry::Size,
    prelude::{Dimension, Display, LengthPercentage, Position},
    style::{Overflow, Style},
};

/// How much of the width a scroll bar takes beside a page that is too long.
const BAR: f32 = 10.;
/// A press target that can't be used fades to this.
pub(super) const FADED: f32 = 0.4;

/// What happened on a page, and where its boxes are.
pub struct Seen<A> {
    /// What someone pressed, in the order of the page.
    pub actions: Vec<A>,
    pub rect: Rect,
    root: Id,
    places: HashMap<Id, Rect>,
    answers: HashMap<Id, Response>,
}

impl<A> Seen<A> {
    /// Where the box with this key is.
    pub fn place(&self, key: impl std::hash::Hash) -> Option<Rect> {
        self.places.get(&self.root.with(Id::new(key))).copied()
    }

    /// The same with other names for what someone pressed.
    pub(super) fn renamed<B>(self, name: impl FnMut(A) -> Option<B>) -> Seen<B> {
        Seen {
            actions: self.actions.into_iter().filter_map(name).collect(),
            rect: self.rect,
            root: self.root,
            places: self.places,
            answers: self.answers,
        }
    }

    /// How the box with this key was used.
    pub fn answer(&self, key: impl std::hash::Hash) -> Option<&Response> {
        self.answers.get(&self.root.with(Id::new(key)))
    }
}

/// A page with a place for everything on it.
pub struct Laid<'a, A> {
    slots: Vec<Slot<'a, A>>,
    tree: TaffyTree<usize>,
    root: Id,
    memory: Memory,
    /// Something wants to scroll into view, so nothing may be left out.
    reveals: bool,
    /// How often a page that stays had to place its letters.
    #[cfg(test)]
    pub(super) placed: usize,
    /// How often a box had to put its kids in order.
    #[cfg(test)]
    sorted: usize,
}

struct Slot<'a, A> {
    node: Node<'a, A>,
    id: Id,
    tree: NodeId,
    kind: Type,
    words: Option<Words>,
    /// The words in the place that they had in the last frame.
    placed: Option<Placed>,
    kids: Vec<usize>,
    /// The height of egui widgets, from the last time they were drawn.
    tall: f32,
    /// It has a bar to go sideways and one to go down.
    gutter: [bool; 2],
}

/// Lays a page out in this width and height, or in as much as it needs.
pub fn lay<'a, A>(ui: &Ui, el: El<'a, A>, width: Option<f32>, height: Option<f32>) -> Laid<'a, A> {
    let root = match el.0.key {
        Some(key) => ui.id().with(key),
        None => ui.id().with("page"),
    };
    let ctx = ui.ctx();
    let mut laid = Laid {
        slots: Vec::new(),
        tree: TaffyTree::new(),
        root,
        memory: Memory::of(ctx),
        reveals: false,
        #[cfg(test)]
        placed: 0,
        #[cfg(test)]
        sorted: 0,
    };
    laid.tree.disable_rounding();
    let mut el = el;
    if let Some(width) = width {
        el = el.w(width);
    }
    if let Some(height) = height {
        el = el.h(height);
    }
    laid.plant(ctx, el, Type::default(), root);
    laid.compute(ctx);
    laid
}

/// Shows a page in this place, all of which it fills.
pub fn show<'a, A>(ui: &mut Ui, rect: Rect, el: El<'a, A>) -> Seen<A> {
    lay(ui, el, Some(rect.width()), Some(rect.height())).show(ui, rect.min)
}

/// Shows a page in the width that is left and as high as it needs to be, and
/// moves on below it.
pub fn show_flow<'a, A>(ui: &mut Ui, el: El<'a, A>) -> Seen<A> {
    let at = ui.next_widget_position();
    let at = pos2(ui.cursor().left(), at.y.min(ui.cursor().top()));
    let laid = lay(ui, el, Some(ui.available_width()), None);
    let size = laid.size();
    let seen = laid.show(ui, at);
    ui.advance_cursor_after_rect(Rect::from_min_size(at, size));
    seen
}

/// The width of a box that fits the widest of its texts.
fn fitting<A>(ctx: &Context, node: &Node<'_, A>, kind: Type) -> f32 {
    let kind = Type {
        wrap: Wrap::Never,
        ..kind
    };
    let texts = node.fits.iter();
    let widest = texts
        .map(|words| Words::new(ctx, kind, vec![span(words)]).widths().0)
        .fold(0., f32::max);
    let (pad, edge) = (node.css.padding, node.css.border);
    let sides = [pad.left, pad.right, edge.left, edge.right];
    widest.ceil()
        + sides
            .map(|side| side.into_raw().value())
            .iter()
            .sum::<f32>()
}

fn length(points: f32) -> LengthPercentage {
    LengthPercentage::length(points)
}

impl<'a, A> Laid<'a, A> {
    fn plant(&mut self, ctx: &Context, el: El<'a, A>, outer: Type, id: Id) -> usize {
        let mut node = *el.0;
        let kind = node.set.over(&outer);
        let ppp = ctx.pixels_per_point();
        node.borders = node.borders.map(|width| boxes::border_width(width, ppp));
        let [top, right, bottom, left] = node.borders.map(length);
        node.css.border = taffy::geometry::Rect {
            left,
            right,
            top,
            bottom,
        };
        self.reveals |= node.reveal.is_some() || node.near || node.seek;
        if !node.fits.is_empty() {
            node.css.size.width = Dimension::length(fitting(ctx, &node, kind));
        }
        if let Some(scroll) = &mut node.scroll {
            scroll.overlay |= on_phone(ctx);
        }
        let mut kids = Vec::new();
        let mut words = None;
        let mut tall = 0.;
        match std::mem::replace(&mut node.body, Body::Kids(Vec::new())) {
            Body::Kids(all) => {
                kids.reserve(all.len());
                for (index, kid) in all.into_iter().enumerate() {
                    let own = match kid.0.key {
                        Some(key) => self.root.with(key),
                        None => id.with(index),
                    };
                    kids.push(self.plant(ctx, kid, kind, own));
                }
            }
            Body::Words(spans) => words = Some(Words::new(ctx, kind, spans)),
            Body::Flow(add) => {
                tall = self.memory.flow(id);
                node.body = Body::Flow(add);
            }
            body => node.body = body,
        }
        let bar = node.key.unwrap_or(id);
        let mut gutter = match node.scroll {
            Some(scroll) if !scroll.overlay => self.memory.bar(bar),
            _ => [false; 2],
        };
        gutter[1] |= node.steady && node.scroll.is_some_and(|scroll| !scroll.overlay);
        reserve(&mut node.css, node.scroll, gutter);
        let index = self.slots.len();
        let css = node.css.clone();
        let tree = if kids.is_empty() {
            self.tree.new_leaf_with_context(css, index)
        } else {
            let kids: Vec<NodeId> = kids.iter().map(|&kid| self.slots[kid].tree).collect();
            self.tree.new_with_children(css, &kids)
        };
        self.slots.push(Slot {
            node,
            id,
            tree: tree.expect("a new box fits into the tree"),
            kind,
            words,
            placed: None,
            kids,
            tall,
            gutter,
        });
        index
    }

    fn compute(&mut self, ctx: &Context) {
        let root = self.slots.last().expect("a page has a root").tree;
        let space = Size {
            width: AvailableSpace::MaxContent,
            height: AvailableSpace::MaxContent,
        };
        let ppp = ctx.pixels_per_point();
        // A bar takes room, and with less room more text wraps.
        for _ in 0..4 {
            let slots = &self.slots;
            let measure =
                |input: LayoutInput, _: NodeId, index: Option<&mut usize>, css: &Style| {
                    let slot = index.map(|index| &slots[*index]);
                    measure(ctx, ppp, input, slot, css)
                };
            self.tree
                .compute_layout_with_measure(root, space, measure)
                .expect("the root is in the tree");
            let mut changed = false;
            for slot in &mut self.slots {
                if !slot.node.scroll.is_some_and(|scroll| !scroll.overlay) {
                    continue;
                }
                let layout = self.tree.layout(slot.tree).expect("the box was laid out");
                let sideways = slot.node.scroll.is_some_and(|scroll| scroll.sideways);
                let wide = sideways && layout.scroll_width() > 0.5;
                let long = slot.node.steady || layout.scroll_height() > 0.5;
                let bars = [wide, long];
                if bars != slot.gutter {
                    slot.gutter = bars;
                    reserve(&mut slot.node.css, slot.node.scroll, bars);
                    let css = slot.node.css.clone();
                    let set = self.tree.set_style(slot.tree, css);
                    set.expect("the box is in the tree");
                    changed = true;
                }
                let bar = slot.node.key.unwrap_or(slot.id);
                self.memory.set_bar(bar, bars);
            }
            if !changed {
                break;
            }
        }
    }

    pub fn size(&self) -> Vec2 {
        let root = self.slots.last().expect("a page has a root").tree;
        let layout = self.tree.layout(root).expect("the page was laid out");
        vec2(layout.size.width, layout.size.height)
    }

    pub fn show(mut self, ui: &mut Ui, at: Pos2) -> Seen<A> {
        self.paint(ui, at, None)
    }

    /// Whether it can be painted in the next frame too. A page that moved
    /// something into view must not do that again.
    pub(super) fn stays(&self) -> bool {
        !self.reveals && self.slots.iter().all(|slot| slot.node.body.stays())
    }

    /// Whether it was laid out with what this window keeps about its pages.
    pub(super) fn belongs(&self, ctx: &Context) -> bool {
        Arc::ptr_eq(&self.memory.0, &Memory::of(ctx).0)
    }

    /// `again` copies what a press means, so that it is still there when the
    /// page is painted in the next frame.
    pub(super) fn paint(&mut self, ui: &mut Ui, at: Pos2, again: Option<fn(&A) -> A>) -> Seen<A> {
        let rect = Rect::from_min_size(at, self.size());
        let colors = palette(ui.visuals());
        let place = Place {
            origin: at,
            ink: colors.body,
            tone: Tone::default(),
            back: colors.paper,
            lit: false,
            inside: false,
            view: ui.clip_rect(),
            around: rect,
            enabled: ui.is_enabled(),
        };
        let root = self.slots.len() - 1;
        let mut pass = Pass {
            whole: self.reveals || self.unmeasured(),
            now: ui.input(|input| input.time),
            quick: ui.style().animation_time <= 0.,
            ppp: ui.ctx().pixels_per_point(),
            seen: Seen {
                actions: Vec::new(),
                rect,
                root: self.root,
                places: HashMap::new(),
                answers: HashMap::new(),
            },
            again,
            atlas: again.map(|_| Placed::atlas(ui.ctx())),
            laid: self,
        };
        pass.paint(ui, root, &place);
        pass.seen
    }

    /// Whether egui widgets that take the height they need have not been
    /// drawn in their width yet. Nobody knows how long the page is then.
    fn unmeasured(&self) -> bool {
        self.slots.iter().any(|slot| {
            if !matches!(slot.node.body, Body::Flow(_)) {
                return false;
            }
            let layout = self.tree.layout(slot.tree).expect("the box was laid out");
            let (border, padding) = (layout.border, layout.padding);
            let sides = border.left + border.right + padding.left + padding.right;
            let width = layout.size.width - sides;
            let known = self.memory.with(|kept| kept.flows.get(&slot.id).copied());
            width > 0.5 && known.is_none_or(|known| (known.x - width).abs() > 0.5)
        })
    }
}

/// Leaves room for the bars that show.
fn reserve(css: &mut Style, scroll: Option<Scroll>, bars: [bool; 2]) {
    let [wide, long] = bars;
    css.scrollbar_width = if wide || long { BAR } else { 0. };
    if scroll.is_some_and(|scroll| scroll.sideways) {
        let shows = |bar| {
            if bar {
                Overflow::Scroll
            } else {
                Overflow::Hidden
            }
        };
        // The bar to go down takes from the width, and the other one from the height.
        css.overflow.x = shows(wide);
        css.overflow.y = shows(long);
    }
}

fn measure<A>(
    ctx: &Context,
    ppp: f32,
    input: LayoutInput,
    slot: Option<&Slot<'_, A>>,
    css: &Style,
) -> LayoutOutput {
    let Some(slot) = slot else {
        return compute_leaf_layout(input, css, |_, _| 0., |_, _| Size::ZERO);
    };
    let mut output = compute_leaf_layout(
        input,
        css,
        |_, _| 0.,
        |known, space| {
            let Some(words) = &slot.words else {
                let wants = slot.node.wants;
                let width = known.width.unwrap_or(match space.width {
                    AvailableSpace::Definite(width) => wants.min(width.max(0.)),
                    AvailableSpace::MinContent => 0.,
                    AvailableSpace::MaxContent => wants,
                });
                let height = known.height.unwrap_or(slot.tall);
                return Size { width, height };
            };
            let (most, least) = words.widths();
            // A known width counts the padding too, the space does not.
            let size = words.size(
                ctx,
                match space.width {
                    AvailableSpace::Definite(width) => width.max(0.),
                    AvailableSpace::MinContent => least,
                    AvailableSpace::MaxContent => most,
                },
            );
            Size {
                width: known.width.unwrap_or(size.x),
                height: known.height.unwrap_or(size.y),
            }
        },
    );
    if slot.words.is_some() {
        let above = css.padding.top.into_raw().value() + css.border.top.into_raw().value();
        output.baselines.first = Some(above + slot.kind.drop(ppp));
    }
    output
}

/// What a box passes on to the boxes in it while they are painted.
#[derive(Clone)]
struct Place {
    /// Where the box around it starts.
    origin: Pos2,
    ink: Color32,
    tone: Tone,
    /// The color that shows behind it.
    back: Color32,
    /// The pointer is over the group around it.
    lit: bool,
    /// It belongs to something that can be pressed, which has the name.
    inside: bool,
    /// The visible part of the page that scrolls.
    view: Rect,
    around: Rect,
    enabled: bool,
}

struct Pass<'p, 'a, A> {
    laid: &'p mut Laid<'a, A>,
    /// The page stays, so nothing may be taken out of it.
    again: Option<fn(&A) -> A>,
    /// The letters that egui has now, for a page that stays.
    atlas: Option<Arc<Galley>>,
    /// Also draws what is out of sight.
    whole: bool,
    seen: Seen<A>,
    ppp: f32,
    now: f64,
    quick: bool,
}

impl<A> Pass<'_, '_, A> {
    fn paint(&mut self, ui: &mut Ui, index: usize, place: &Place) {
        let slot = &mut self.laid.slots[index];
        if slot.node.css.display == Display::None {
            return;
        }
        let layout = *self.laid.tree.layout(slot.tree).expect("it was laid out");
        let id = slot.id;
        let mut rect = Rect::from_min_size(
            place.origin + vec2(layout.location.x, layout.location.y),
            vec2(layout.size.width, layout.size.height),
        );
        if let Some(top) = slot.node.sticky {
            let most = (place.around.bottom() - rect.bottom()).max(0.);
            let down = (place.view.top() + top - rect.top()).clamp(0., most);
            rect = rect.translate(vec2(0., down));
        }
        let shown = snap(rect, self.ppp);
        if slot.node.key.is_some() {
            self.seen.places.insert(id, shown);
        }
        if let Some(align) = slot.node.reveal {
            ui.scroll_to_rect(shown, align);
        }
        let view = place.view;
        if slot.node.seek && (shown.top() < view.top() || shown.bottom() > view.bottom()) {
            let top = Rect::from_min_size(shown.min, vec2(shown.width(), 0.));
            ui.scroll_to_rect_animation(top, Some(Align::Center), ScrollAnimation::none());
        }
        let reach = layout.scrollable_overflow_rect;
        let full = Rect::from_min_max(
            shown.min + vec2(reach.left(), reach.top()),
            shown.min + vec2(reach.right(), reach.bottom()),
        );
        let shadow = slot.node.skin.shades.iter();
        let shadow = shadow.map(|shade| shade.blur + shade.spread + shade.y.abs());
        let all = shown.union(full).expand(shadow.fold(2., f32::max));
        if !self.whole && !ui.clip_rect().intersects(all) {
            return;
        }

        let enabled = place.enabled && !slot.node.disabled;
        let response = self.press(ui, index, shown, enabled, place);
        let slot = &mut self.laid.slots[index];
        let node = &mut slot.node;
        let over = enabled && response.as_ref().is_some_and(Response::contains_pointer);
        let lit = if node.group { over } else { place.lit };
        let mut skin = node.skin.clone();
        if let Some(change) = &node.lit
            && place.lit
        {
            change(&mut skin);
        }
        if let Some(change) = &node.hover
            && over
        {
            change(&mut skin);
        }
        let focused = response.as_ref().is_some_and(Response::has_focus);
        let mut ring = focused;
        if let Some((change, keeps)) = &node.focus
            && focused
        {
            change(&mut skin);
            ring = *keeps;
        }
        if response.is_some() && !self.quick {
            let (look, moving) = self.laid.memory.glide(id, skin, self.now);
            skin = look;
            if moving {
                ui.ctx().request_repaint();
            }
        }

        let tone = place.tone.fade(skin.opacity, place.back);
        let ink = skin.ink.unwrap_or(place.ink);
        let borders = [
            layout.border.top,
            layout.border.right,
            layout.border.bottom,
            layout.border.left,
        ];
        let toned = skin.toned(&tone);
        boxes::paint(ui.painter(), shown, borders, &toned);
        let back = boxes::over(toned.fill, place.back);

        let inner = Rect::from_min_max(
            shown.min + vec2(borders[3], borders[0]),
            shown.max - vec2(borders[1], borders[2]),
        );
        let area = Rect::from_min_max(
            rect.min
                + vec2(
                    borders[3] + layout.padding.left,
                    borders[0] + layout.padding.top,
                ),
            rect.max
                - vec2(
                    borders[1] + layout.padding.right,
                    borders[2] + layout.padding.bottom,
                ),
        );
        // What can be pressed has one name for all of it. The parts of a window keep their own.
        let window = node.role == Some(WidgetType::Window);
        let named = node.label.is_some() && !window;
        let inside = place.inside || node.press.is_some() || named;
        let next = Place {
            origin: rect.min,
            ink,
            tone,
            back,
            lit,
            inside,
            view: place.view,
            around: area,
            enabled,
        };
        let selectable = node.selectable;
        let alert = node.alert;
        let scroll = node.scroll;
        let clip = node.clip;
        let round = toned.radius[0];
        match node.body.take() {
            Body::Kids(_) => {
                if let Some(words) = slot.words.take() {
                    self.words(ui, index, &words, area, &next, selectable);
                    self.laid.slots[index].words = Some(words);
                    if alert {
                        announce(ui, id.with("words"));
                    }
                } else if let Some(scroll) = scroll {
                    self.scroll(ui, index, inner, scroll, &next);
                } else if clip {
                    let around = ui.clip_rect();
                    ui.set_clip_rect(around.intersect(inner));
                    self.kids(ui, index, &next);
                    ui.set_clip_rect(around);
                } else {
                    self.kids(ui, index, &next);
                }
            }
            Body::Words(_) => {}
            Body::Icon(symbol) => {
                symbol.paint(ui.painter(), snap(area, self.ppp), next.tone.of(ink));
            }
            Body::Draw(draw) => {
                draw(&toned_painter(ui, &next), snap(area, self.ppp), ink);
            }
            Body::Drawn(draw) => {
                draw(&toned_painter(ui, &next), snap(area, self.ppp), ink);
            }
            Body::Widget(add) => {
                widget(ui, id, area, &next, add);
            }
            Body::Sign(add) => {
                widget(ui, id, area, &next, |ui| add(ui));
            }
            Body::Flow(add) => {
                let tall = widget(ui, id, area, &next, add).height();
                self.laid.memory.set_flow(id, vec2(area.width(), tall));
                if (tall - self.laid.slots[index].tall).abs() > 0.4 {
                    ui.ctx()
                        .request_discard("a part of the page changed its height");
                    ui.ctx().request_repaint();
                }
            }
        }
        if ring {
            let accent = palette(ui.visuals()).accent;
            let round = CornerRadius::same((round + 1.).round() as u8);
            let ring = shown.expand(1.);
            let line = Stroke::new(2.0_f32, accent);
            ui.painter()
                .rect_stroke(ring, round, line, StrokeKind::Inside);
        }
    }

    /// Follows the pointer over a box and keeps what a press on it means.
    fn press(
        &mut self,
        ui: &mut Ui,
        index: usize,
        shown: Rect,
        enabled: bool,
        place: &Place,
    ) -> Option<Response> {
        let slot = &self.laid.slots[index];
        let node = &slot.node;
        let id = slot.id;
        let presses = node.press.is_some() || node.context.is_some();
        let follows = node.hover.is_some() || node.group || node.tip.is_some();
        let named = node.label.is_some() || node.role.is_some();
        let sense = match node.sense {
            Some(sense) => sense,
            None if presses => Sense::click(),
            None if follows || named => Sense::hover(),
            None => return None,
        };
        let sense = if enabled { sense } else { Sense::hover() };
        let more = ((node.reach - shown.height()) / 2.).max(0.);
        let mut response = ui.interact(shown.expand2(vec2(0., more)), id, sense);
        if (presses || named) && !place.inside {
            let role = node.role.unwrap_or(if presses {
                WidgetType::Button
            } else {
                WidgetType::Other
            });
            let name = match &node.label {
                Some(label) => label.clone(),
                None => self.caption(index),
            };
            response.widget_info(|| match node.selected {
                Some(selected) => WidgetInfo::selected(role, enabled, selected, &name),
                None => WidgetInfo::labeled(role, enabled, &name),
            });
            if let Some(about) = &node.about {
                let ctx = ui.ctx();
                ctx.accesskit_node_builder(response.id, |node| node.set_description(&**about));
            }
        }
        let node = &mut self.laid.slots[index].node;
        if let Some(tip) = &node.tip {
            response = if enabled {
                response.on_hover_ui(|ui| tell(ui, tip))
            } else {
                response.on_disabled_hover_ui(|ui| tell(ui, tip))
            };
        }
        if enabled {
            if presses && response.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            let actions = &mut self.seen.actions;
            if response.clicked() && node.press.is_some() {
                if let Some(again) = self.again {
                    actions.extend(node.press.as_ref().map(again));
                } else {
                    actions.extend(node.press.take());
                    // It still has a name for the boxes in it.
                    node.label.get_or_insert_default();
                }
            }
            if response.secondary_clicked() {
                actions.extend(match self.again {
                    Some(again) => node.context.as_ref().map(again),
                    None => node.context.take(),
                });
            }
        }
        if node.key.is_some() {
            self.seen.answers.insert(id, response.clone());
        }
        Some(response)
    }

    /// All text in a box, for a screen reader.
    fn caption(&self, index: usize) -> String {
        let mut parts = Vec::new();
        self.collect(index, &mut parts);
        parts.join(" ")
    }

    fn collect(&self, index: usize, parts: &mut Vec<String>) {
        let slot = &self.laid.slots[index];
        if slot.node.css.display == Display::None {
            return;
        }
        if let Some(words) = &slot.words {
            let words = words.plain();
            if !words.trim().is_empty() {
                parts.push(words.trim().to_owned());
            }
        }
        for &kid in &slot.kids {
            self.collect(kid, parts);
        }
    }

    fn kids(&mut self, ui: &mut Ui, index: usize, place: &Place) {
        let kids = std::mem::take(&mut self.laid.slots[index].kids);
        // What has a place of its own lies over the rest, as in a browser.
        let layer = |node: &Node<'_, A>| {
            let placed = node.css.position == Position::Absolute || node.sticky.is_some();
            node.z.or(placed.then_some(0))
        };
        let layer = |&kid: &usize| layer(&self.laid.slots[kid].node);
        // Each box in sight comes here in each frame, and most have no layers.
        if kids.iter().all(|kid| layer(kid).is_none()) {
            for &kid in &kids {
                self.paint(ui, kid, place);
            }
        } else {
            let mut order = kids.clone();
            order.sort_by_key(layer);
            #[cfg(test)]
            {
                self.laid.sorted += 1;
            }
            for kid in order {
                self.paint(ui, kid, place);
            }
        }
        self.laid.slots[index].kids = kids;
    }

    /// Where something in this box is that wants to be seen, from the top of
    /// the box to its first and its last line.
    fn near(&self, index: usize) -> Option<(f32, f32)> {
        let mut kids = self.laid.slots[index].kids.iter();
        kids.find_map(|&kid| {
            let slot = &self.laid.slots[kid];
            let layout = self.laid.tree.layout(slot.tree).ok()?;
            let top = layout.location.y;
            if slot.node.near {
                return Some((top, top + layout.size.height));
            }
            let own = slot.node.scroll.is_some();
            let (from, to) = self.near(kid).filter(|_| !own)?;
            Some((top + from, top + to))
        })
    }

    fn scroll(&mut self, ui: &mut Ui, index: usize, inner: Rect, scroll: Scroll, place: &Place) {
        let slot = &self.laid.slots[index];
        let id = slot.id;
        let reads = slot.node.reads;
        let layout = self.laid.tree.layout(slot.tree).expect("it was laid out");
        let long = layout.scroll_height();
        let wide = if scroll.sideways {
            layout.scroll_width()
        } else {
            0.
        };
        let border = vec2(layout.border.left, layout.border.top);
        let mut own = ui.new_child(
            UiBuilder::new()
                .id(id.with("scroll"))
                .max_rect(inner)
                .layout(Layout::top_down(Align::Min)),
        );
        let clip = ui.clip_rect().intersect(inner);
        own.set_clip_rect(clip);
        let style = own.style().clone();
        if !scroll.overlay {
            let color = palette(own.visuals()).border;
            let bar = &mut own.spacing_mut().scroll;
            bar.floating = true;
            bar.bar_width = 6.;
            bar.floating_width = 6.;
            bar.floating_allocated_width = 0.;
            bar.bar_inner_margin = 0.;
            bar.bar_outer_margin = 2.;
            bar.handle_min_length = 24.;
            bar.foreground_color = false;
            bar.dormant_background_opacity = 0.;
            bar.active_background_opacity = 0.;
            bar.interact_background_opacity = 0.;
            bar.dormant_handle_opacity = 1.;
            bar.active_handle_opacity = 1.;
            bar.interact_handle_opacity = 1.;
            let looks = &mut own.visuals_mut().widgets;
            for look in [&mut looks.inactive, &mut looks.hovered, &mut looks.active] {
                look.bg_fill = color;
                look.corner_radius = CornerRadius::same(3);
                look.expansion = 0.;
            }
        }
        let shows = if long > 0.5 || wide > 0.5 {
            ScrollBarVisibility::VisibleWhenNeeded
        } else {
            ScrollBarVisibility::AlwaysHidden
        };
        let mut track = inner;
        if !scroll.overlay && long > 0.5 && wide > 0.5 {
            track.max -= vec2(BAR, BAR);
        }
        let mut list = ScrollArea::new([wide > 0.5, true])
            .id_salt("area")
            .min_scrolled_width(0.)
            .min_scrolled_height(0.)
            .scroll_bar_rect(track)
            .auto_shrink(false)
            .scroll_bar_visibility(shows)
            .stick_to_bottom(scroll.stick);
        if scroll.starts > 0. && long > 0.5 {
            // Once. After that it stays where someone scrolled it to.
            let opened = id.with("opened");
            let before = own.data_mut(|data| data.get_temp::<bool>(opened).is_some());
            if !before {
                own.data_mut(|data| data.insert_temp(opened, true));
                list = list.vertical_scroll_offset(scroll.starts.min(long));
            }
        }
        if self.laid.reveals
            && let Some((top, bottom)) = self.near(index)
        {
            let state = State::load(own.ctx(), own.make_persistent_id(Id::new("area")));
            let now = state.map_or(0., |state| state.offset.y);
            let last = now.max(bottom - border.y - inner.height());
            list = list.vertical_scroll_offset(last.min(top - border.y));
        }
        let shown = list.show(&mut own, |ui| {
            ui.set_style(style);
            ui.set_clip_rect(clip);
            // The box shows on whole pixels. What is in it keeps its exact place, as in a browser.
            let top = ui.max_rect().min + (place.origin + border - inner.min);
            // A browser scrolls by whole pixels, also to the very end.
            let long = (long * self.ppp - 0.01).ceil().max(0.) / self.ppp;
            ui.set_min_size(vec2(inner.width() + wide, inner.height() + long));
            let place = Place {
                origin: top - border,
                view: inner,
                ..place.clone()
            };
            self.kids(ui, index, &place);
            Painted::of(ui)
        });
        if let Some(text) = reads {
            let layer = ui.layer_id();
            let top = ui.memory(|memory| memory.top_modal_layer());
            let keys = top.is_none_or(|top| top == layer);
            sight::follow(ui, text, &shown, shown.inner, keys);
        }
    }

    /// The letters of a text. In a page that stays they are the ones from the
    /// last frame, unless they moved or egui has other pictures of them.
    fn letters(
        &mut self,
        ctx: &Context,
        index: usize,
        words: &Words,
        area: Rect,
    ) -> (Pos2, Arc<Galley>) {
        let Some(atlas) = &self.atlas else {
            return words.place(ctx, area);
        };
        let known = &mut self.laid.slots[index].placed;
        if let Some(placed) = known.as_ref().filter(|known| known.fits(area, atlas)) {
            return placed.get();
        }
        #[cfg(test)]
        {
            self.laid.placed += 1;
        }
        known
            .insert(Placed::new(words, ctx, area, atlas.clone()))
            .get()
    }

    fn words(
        &mut self,
        ui: &mut Ui,
        index: usize,
        words: &Words,
        area: Rect,
        place: &Place,
        selectable: bool,
    ) {
        let id = self.laid.slots[index].id;
        let ink = place.tone.of(place.ink);
        if selectable {
            // Marking text with a finger would keep the page from scrolling.
            let touch = ui.input(egui::InputState::has_touch_screen);
            let mut sense = if touch {
                Sense::click()
            } else {
                Sense::click_and_drag()
            };
            sense -= Sense::FOCUSABLE;
            let response = ui.interact(area, id.with("words"), sense);
            let name = || WidgetInfo::labeled(WidgetType::Label, true, words.plain());
            response.widget_info(name);
            words.note(ui.painter(), area, ink);
            let (at, galley) = self.letters(ui.ctx(), index, words, area);
            // Selected words keep their color, as in a browser.
            let around = ui.visuals().selection;
            let selection = &mut ui.visuals_mut().selection;
            selection.bg_fill = SELECTED;
            selection.stroke.color = ink;
            LabelSelectionState::label_text_selection(ui, &response, at, galley, ink, Stroke::NONE);
            ui.visuals_mut().selection = around;
            return;
        }
        if !place.inside {
            let response = ui.interact(area, id.with("words"), Sense::hover());
            let name = || WidgetInfo::labeled(WidgetType::Label, true, words.plain());
            response.widget_info(name);
        }
        let placed = self.letters(ui.ctx(), index, words, area);
        words.paint(ui.painter(), area, ink, placed);
    }
}

/// A screen reader says this text without being asked for it.
fn announce(ui: &Ui, id: Id) {
    #[cfg(feature = "terminal-accessibility")]
    ui.ctx().accesskit_node_builder(id, |node| {
        node.set_role(egui::accesskit::Role::Alert);
        node.set_live(egui::accesskit::Live::Assertive);
    });
    #[cfg(not(feature = "terminal-accessibility"))]
    let _ = (ui, id);
}

/// The words beside the pointer, as `on_hover_text` of egui sets them. They
/// are only copied while they show.
fn tell(ui: &mut Ui, tip: &str) {
    ui.set_max_width(ui.spacing().tooltip_width);
    ui.label(tip);
}

/// Paints as pale as the box around it.
fn toned_painter(ui: &Ui, place: &Place) -> Painter {
    let mut painter = ui.painter().clone();
    painter.multiply_opacity(place.tone.part());
    painter
}

fn widget(ui: &mut Ui, id: Id, area: Rect, place: &Place, add: impl FnOnce(&mut Ui)) -> Rect {
    let mut own = ui.new_child(
        UiBuilder::new()
            .id(id.with("widget"))
            .max_rect(area)
            .layout(Layout::top_down(Align::Min)),
    );
    if !place.enabled {
        // The place says how pale it is.
        own.visuals_mut().disabled_alpha = 1.;
        own.disable();
    }
    own.multiply_opacity(place.tone.part());
    add(&mut own);
    own.min_rect()
}

/// What a page keeps from one frame to the next.
#[derive(Clone, Default)]
struct Memory(Arc<Mutex<Kept>>);

#[derive(Default)]
struct Kept {
    pass: u64,
    /// The width that widgets had, and the height that they needed in it.
    flows: HashMap<Id, Vec2>,
    bars: HashMap<Id, [bool; 2]>,
    moves: HashMap<Id, Move>,
}

/// A box on its way from one look to another.
struct Move {
    from: Skin,
    to: Skin,
    start: f64,
    pass: u64,
}

/// `transition: background .13s, color .13s, border-color .13s`.
const GLIDE: f64 = 0.13;

impl Move {
    fn at(&self, now: f64) -> Skin {
        let part = ((now - self.start) / GLIDE).clamp(0., 1.) as f32;
        self.from.toward(&self.to, Curve::Easing.at(part))
    }
}

impl Memory {
    fn of(ctx: &Context) -> Self {
        let memory: Self =
            ctx.data_mut(|data| data.get_temp_mut_or_default::<Self>(Id::NULL).clone());
        memory.with(|kept| {
            let pass = ctx.cumulative_pass_nr();
            if pass > kept.pass + 240 {
                kept.pass = pass;
                kept.moves.retain(|_, one| one.pass + 240 > pass);
            }
        });
        memory
    }

    fn with<R>(&self, read: impl FnOnce(&mut Kept) -> R) -> R {
        let mut kept = self.0.lock().unwrap_or_else(|error| error.into_inner());
        read(&mut kept)
    }

    fn flow(&self, id: Id) -> f32 {
        self.with(|kept| kept.flows.get(&id).map_or(0., |size| size.y))
    }

    fn set_flow(&self, id: Id, size: Vec2) {
        self.with(|kept| kept.flows.insert(id, size));
    }

    fn bar(&self, id: Id) -> [bool; 2] {
        self.with(|kept| kept.bars.get(&id).copied().unwrap_or_default())
    }

    fn set_bar(&self, id: Id, long: [bool; 2]) {
        self.with(|kept| kept.bars.insert(id, long));
    }

    /// The look of a box on its way to a new one, and whether it still moves.
    fn glide(&self, id: Id, to: Skin, now: f64) -> (Skin, bool) {
        self.with(|kept| {
            let pass = kept.pass;
            let Some(known) = kept.moves.get_mut(&id) else {
                let first = Move {
                    from: to.clone(),
                    to: to.clone(),
                    start: now - GLIDE,
                    pass,
                };
                kept.moves.insert(id, first);
                return (to, false);
            };
            known.pass = pass;
            if !known.to.same(&to) {
                known.from = known.at(now);
                known.start = now;
            }
            // Only colors move. Everything else is new at once.
            known.to = to;
            let moving = now - known.start < GLIDE;
            (known.at(now), moving)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Wrap, block, col, draw, flow, grid, row, space, text};
    use super::*;
    use egui::{Event, Modifiers, PointerButton, RawInput};
    use std::cell::RefCell;

    fn run<R>(ctx: &Context, events: Vec<Event>, mut page: impl FnMut(&mut Ui) -> R) -> R {
        let mut out = None;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400., 300.))),
            events,
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| {
            let area = egui::CentralPanel::default().frame(egui::Frame::NONE);
            area.show(ctx, |ui| out = Some(page(ui)));
        });
        out.expect("the page was shown")
    }

    fn ready() -> Context {
        let ctx = Context::default();
        crate::theme::apply_desktop(&ctx);
        ctx
    }

    fn screen() -> Rect {
        Rect::from_min_size(Pos2::ZERO, vec2(400., 300.))
    }

    #[test]
    fn only_a_box_with_layers_puts_its_kids_in_order() {
        let order = &RefCell::new(Vec::new());
        let sorted = run(&ready(), vec![], |ui| {
            order.borrow_mut().clear();
            let one = |name| draw(9., 9., move |_, _, _| order.borrow_mut().push(name));
            let page: El<'_, ()> = col().kids([
                row().kids([one("a"), one("b")]),
                row().kids([one("over").z(2), one("below").z(1), one("c"), one("d")]),
                row().kids([one("e")]),
            ]);
            let mut laid = lay(ui, page, Some(400.), None);
            laid.paint(ui, Pos2::ZERO, None);
            laid.sorted
        });
        assert_eq!(*order.borrow(), ["a", "b", "c", "d", "below", "over", "e"]);
        assert_eq!(sorted, 1);
    }

    #[test]
    fn boxes_take_the_places_that_css_gives_them() {
        let ctx = ready();
        let seen = run(&ctx, vec![], |ui| {
            let page: El<()> = col().pad((10., 20.)).gap(8.).kids([
                row().id("head").h(40.).kids([
                    text("Today").id("title"),
                    space(),
                    block().id("end").square(24.),
                ]),
                grid([taffy::prelude::fr(1.), taffy::prelude::fr(2.)])
                    .id("grid")
                    .gap(12.)
                    .kids([block().id("one").h(30.), block().id("two").h(50.)]),
                block().id("rest").grow(),
            ]);
            show(ui, screen(), page)
        });
        let place = |key: &str| seen.place(key).unwrap();
        assert_eq!(
            place("head"),
            Rect::from_min_size(pos2(20., 10.), vec2(360., 40.))
        );
        assert_eq!(place("end").min, pos2(356., 18.));
        assert_eq!(
            place("one"),
            Rect::from_min_size(pos2(20., 58.), vec2(116., 30.))
        );
        assert_eq!(place("two").min.x, 148.);
        assert_eq!(place("rest").min.y, 116.);
        assert_eq!(place("rest").max.y, 290.);
    }

    #[test]
    fn text_with_padding_wraps_in_the_room_that_is_left() {
        let ctx = ready();
        let words = "Reconnect this computer first";
        let seen = run(&ctx, vec![], |ui| {
            let page: El<()> = row().kid(text(words).line_px(20.).id("line"));
            show(ui, screen(), page)
        });
        let line = seen.place("line").unwrap().width();
        // Wide enough for the words, but not with the padding.
        let seen = run(&ctx, vec![], |ui| {
            let note = text(words).line_px(20.).pad(12.).id("note");
            let stretch = taffy::prelude::AlignItems::STRETCH;
            let page: El<()> = col().w(line + 10.).align(stretch).kid(note);
            show(ui, screen(), block().kid(page))
        });
        assert_eq!(seen.place("note").unwrap().height(), 64.);
    }

    #[test]
    fn a_press_returns_its_action_and_reaches_the_inner_box_first() {
        let ctx = ready();
        let page = |ui: &mut Ui| {
            let page: El<&str> = block().kid(
                row()
                    .on("row")
                    .h(40.)
                    .wide()
                    .kids([text("Release notes"), text("Open").on("open").id("open")]),
            );
            show(ui, screen(), page)
        };
        let open = run(&ctx, vec![], page).place("open").unwrap().center();
        let press = |at: Pos2| {
            let button = |pressed| Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            run(&ctx, vec![Event::PointerMoved(at)], page);
            run(&ctx, vec![button(true)], page);
            run(&ctx, vec![button(false)], page).actions
        };
        assert_eq!(press(open), ["open"]);
        assert_eq!(press(pos2(300., 20.)), ["row"]);
        assert!(press(pos2(300., 200.)).is_empty());
    }

    #[test]
    fn a_finger_reaches_a_button_just_beside_its_look() {
        for (reach, hits) in [(0., false), (44., true)] {
            let ctx = ready();
            let page = move |ui: &mut Ui| {
                let button = block().h(34.).mt(20.).reach(reach).on("button");
                show(ui, screen(), block().on("sheet").h(200.).kid(button))
            };
            let press = |at: Pos2| {
                let button = |pressed| Event::PointerButton {
                    pos: at,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                };
                run(&ctx, vec![Event::PointerMoved(at)], page);
                run(&ctx, vec![button(true)], page);
                run(&ctx, vec![button(false)], page).actions
            };
            let beside = if hits { ["button"] } else { ["sheet"] };
            assert_eq!(press(pos2(100., 16.)), beside);
            assert_eq!(press(pos2(100., 58.)), beside);
            assert_eq!(press(pos2(100., 40.)), ["button"]);
            assert_eq!(press(pos2(100., 12.)), ["sheet"]);
        }
    }

    #[test]
    fn a_long_page_gives_room_to_its_bar_and_scrolls() {
        let ctx = ready();
        let page = |rows: usize| {
            move |ui: &mut Ui| {
                let rows = (0..rows).map(|at| block().id(("line", at)).h(30.).fixed());
                let page: El<()> = col().scroll().kids(rows);
                show(ui, screen(), page)
            }
        };
        let short = run(&ctx, vec![], page(3)).place(("line", 0)).unwrap();
        assert_eq!(short.width(), 400.);
        let long = run(&ctx, vec![], page(30)).place(("line", 0)).unwrap();
        assert_eq!(long.width(), 390.);
        let wheel = Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: vec2(0., -90.),
            modifiers: Modifiers::NONE,
        };
        let moved = Event::PointerMoved(pos2(100., 100.));
        run(&ctx, vec![moved, wheel], page(30));
        for _ in 0..60 {
            run(&ctx, vec![], page(30));
        }
        let after = run(&ctx, vec![], page(30)).place(("line", 0)).unwrap();
        assert!(after.top() <= -80., "{after}");
    }

    #[test]
    fn a_page_opens_further_down_once() {
        let ctx = ready();
        let page = |ui: &mut Ui| {
            let from = Scroll {
                starts: 120.,
                ..Scroll::default()
            };
            let lines = (0..30).map(|line| block().id(("line", line)).h(20.));
            let page: El<()> = block().scrolls(from).kids(lines);
            show(ui, screen(), page)
        };
        for _ in 0..3 {
            let top = run(&ctx, vec![], page).place(("line", 6)).unwrap().top();
            assert!((top - screen().top()).abs() < 1., "{top}");
        }
        let up = egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: vec2(0., 4_000.),
            modifiers: Default::default(),
        };
        run(
            &ctx,
            vec![egui::Event::PointerMoved(screen().center())],
            page,
        );
        run(&ctx, vec![up], page);
        for _ in 0..60 {
            run(&ctx, vec![], page);
        }
        let top = run(&ctx, vec![], page).place(("line", 0)).unwrap().top();
        assert!((top - screen().top()).abs() < 1., "{top}");
    }

    #[test]
    fn a_wide_page_scrolls_sideways_and_down() {
        let ctx = ready();
        let sideways = Scroll {
            sideways: true,
            ..Scroll::default()
        };
        let draw = |events| {
            run(&ctx, events, |ui| {
                let grid = block().id("grid").w(500.).h(450.);
                let page: El<()> = block().scrolls(sideways).kid(grid);
                show(ui, screen(), page)
            })
        };
        let grid = draw(vec![]).place("grid").unwrap();
        assert_eq!(grid, Rect::from_min_size(Pos2::ZERO, vec2(500., 450.)));
        let wheel = Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: vec2(-500., -500.),
            modifiers: Modifiers::NONE,
        };
        draw(vec![Event::PointerMoved(pos2(20., 20.)), wheel]);
        let mut end = Rect::NOTHING;
        for _ in 0..60 {
            end = draw(vec![]).place("grid").unwrap();
        }
        // Both bars take ten points from what shows.
        let room = screen().size() - vec2(BAR, BAR);
        assert_eq!(end.min, (room - vec2(500., 450.)).to_pos2());
    }

    #[test]
    fn a_steady_page_is_as_wide_with_a_bar_as_without_one() {
        let ctx = ready();
        for rows in [3, 30] {
            let seen = run(&ctx, vec![], move |ui: &mut Ui| {
                let rows = (0..rows).map(|at| block().id(("line", at)).h(30.).fixed());
                let page: El<()> = col().scroll().steady().kids(rows);
                show(ui, screen(), page)
            });
            assert_eq!(seen.place(("line", 0)).unwrap().width(), 390.);
        }
    }

    #[test]
    fn a_page_that_scrolls_keeps_its_part_of_a_pixel() {
        let ctx = ready();
        let seen = run(&ctx, vec![], |ui| {
            let lines = [block().h(10.2).fixed(), block().id("second").h(10.).fixed()];
            let list = col().scroll().grow().kids(lines);
            let page: El<()> = col().pad((0.4, 0., 0., 0.)).kid(list);
            show(ui, screen(), page)
        });
        assert_eq!(seen.place("second").unwrap().top(), 11.);
    }

    #[test]
    fn lists_in_a_page_that_scrolls_keep_their_part_of_a_pixel() {
        let ctx = ready();
        let seen = run(&ctx, vec![], |ui| {
            let list = col().scroll().h(60.).kids([
                block().id("first").h(40.).ml(0.5).fixed(),
                block().h(40.).fixed(),
            ]);
            let page: El<()> = col()
                .pad((0., 0.5))
                .kid(col().scroll().grow().kids([list, block().h(900.).fixed()]));
            show(ui, screen(), page)
        });
        assert_eq!(seen.place("first").unwrap().left(), 1.);
    }

    #[test]
    fn a_box_with_its_own_place_belongs_to_the_box_around_it() {
        let ctx = ready();
        let seen = run(&ctx, vec![], |ui| {
            let knob = block()
                .id("knob")
                .square(10.)
                .at(Some(3.), Some(5.), None, None);
            let toggle = block().id("toggle").w(40.).h(20.).ml(30.).kid(knob);
            let page: El<()> = block().pad(20.).kid(toggle);
            show(ui, screen(), page)
        });
        let toggle = seen.place("toggle").unwrap();
        assert_eq!(toggle.min, pos2(50., 20.));
        assert_eq!(seen.place("knob").unwrap().min, pos2(75., 23.));
    }

    #[test]
    fn a_part_out_of_sight_has_its_height_from_the_first_frame() {
        let ctx = ready();
        // Its height depends on its width, as with a paragraph.
        let page = |width: f32| {
            move |ui: &mut Ui| {
                let page: El<()> = col().scroll().kids([
                    block().h(900.).fixed(),
                    flow("far", |ui: &mut Ui| {
                        let wide = ui.available_width();
                        ui.allocate_space(vec2(wide, 12_000. / wide));
                    })
                    .w(width)
                    .fixed(),
                    block().id("end").h(10.).fixed(),
                ]);
                show(ui, screen(), page)
            }
        };
        let seen = run(&ctx, vec![], page(300.));
        assert_eq!(seen.place("end").unwrap().top(), 940.);
        let seen = run(&ctx, vec![], page(200.));
        assert_eq!(seen.place("end").unwrap().top(), 960.);
    }

    #[test]
    fn a_message_grows_with_its_lines_and_then_scrolls() {
        let ctx = ready();
        let high = |words: &str| {
            let mut words = words.to_owned();
            let seen = run(&ctx, vec![], |ui| {
                let field = super::super::Message {
                    id: Id::new("message"),
                    name: "Reply",
                    hint: "Reply…",
                    size: 14.,
                    line: 1.5,
                    pad: 5.,
                    tallest: 100.,
                };
                let field = super::super::message(super::super::colors(ui), field, &mut words);
                let page: El<()> = col().kid(row().id("box").kid(field));
                show(ui, screen(), page)
            });
            seen.place("box").unwrap().height()
        };
        assert_eq!(high(""), 31.);
        assert_eq!(high("One line"), 31.);
        assert_eq!(high("One\nTwo\n"), 73.);
        assert_eq!(high("1\n2\n3\n4\n5\n6"), 100.);
        assert_eq!(high("One line"), 31.);
    }

    #[test]
    fn widgets_of_their_own_height_push_the_rest_down() {
        let ctx = ready();
        let seen = run(&ctx, vec![], |ui| {
            let page: El<()> = col().kids([
                flow("note", |ui: &mut Ui| {
                    ui.allocate_space(vec2(50., 77.));
                }),
                text("below").id("below"),
            ]);
            show(ui, screen(), page)
        });
        assert_eq!(seen.place("below").unwrap().top(), 77.);
    }

    #[test]
    fn a_long_title_leaves_room_for_what_follows() {
        let ctx = ready();
        let seen = run(&ctx, vec![], |ui| {
            let long = "A title that is far too long for the place that it has here";
            let line = row().w(200.).kids([
                text(long).id("title").words(Wrap::Ellipsis).min_w(0.),
                block().id("end").square(20.).fixed(),
            ]);
            show(ui, screen(), block::<()>().kid(line))
        });
        assert_eq!(seen.place("end").unwrap().right(), 200.);
        assert_eq!(seen.place("title").unwrap().right(), 171.);
    }
}
