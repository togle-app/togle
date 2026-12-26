//! Where the panel lies: beside the page behind a divider, over the page in a
//! smaller window, and over all of it in a narrow one.
use eframe::egui::{
    Area, Context, CursorIcon, Frame, Id, Key, Modifiers, Order, Rect, Sense, SidePanel, Ui,
    UiBuilder, WidgetInfo, WidgetType, pos2, vec2,
};
use std::path::PathBuf;
use togle_native_terminal::{
    pages::{
        frame::Panel,
        geni::{Room, grip},
    },
    theme, view,
};

const WIDTH: f32 = 377.;
const MIN: f32 = 322.;
const MAX: f32 = 565.;
/// What the page beside the panel keeps of the window.
const PAGE: f32 = 752.;
/// In a smaller window the panel lies over the page.
const BESIDE: f32 = 1080.;
/// Its width there.
const OVER: f32 = 410.;
/// An arrow key moves the divider this far.
const STEP: f32 = 16.;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Place {
    /// It takes this much of the window.
    Beside(f32),
    Over(f32),
    Full,
}

pub(super) struct Shown<R> {
    pub inner: R,
    /// Someone pressed the page behind the panel.
    pub left: bool,
}

pub(super) struct Dock {
    /// What someone chose, which a small window can't always give.
    width: f32,
    drag: Option<(f32, f32)>,
    file: Option<PathBuf>,
    /// What the page in view allows. Without it the window alone decides.
    room: Option<Panel>,
}

impl Default for Dock {
    fn default() -> Self {
        Self {
            width: WIDTH,
            drag: None,
            file: None,
            room: None,
        }
    }
}

impl Dock {
    /// Takes what the page in view allows the panel.
    pub fn fit(&mut self, room: Panel) {
        self.room = Some(room);
    }

    /// The widest that the panel can be beside a page.
    fn limit(&self, window: f32) -> f32 {
        let widest = || (window - PAGE).clamp(MIN, MAX);
        self.room.map_or_else(widest, |room| room.widest)
    }

    pub fn load(&mut self) {
        if let Ok(home) = togle_native_host::dev_home() {
            self.restore(home.join("desktop-geni-width"));
        }
    }

    fn restore(&mut self, file: PathBuf) {
        let saved = std::fs::read_to_string(&file).ok();
        let saved = saved.and_then(|text| text.trim().parse::<f32>().ok());
        if let Some(width) = saved.filter(|width| width.is_finite()) {
            self.width = width.clamp(MIN, MAX);
        }
        self.file = Some(file);
    }

    fn place(&self, ctx: &Context) -> Place {
        let window = ctx.content_rect().width();
        if view::narrow(ctx) {
            Place::Full
        } else if self.room.map_or(window < BESIDE, |room| room.over) {
            Place::Over(OVER)
        } else {
            Place::Beside(self.width.min(self.limit(window)))
        }
    }

    /// Whether the open panel hides a part of the page.
    pub fn over(&self, ctx: &Context) -> bool {
        !matches!(self.place(ctx), Place::Beside(_))
    }

    /// The width of a panel beside the page, open or not. `None` when the
    /// window is too small for one.
    pub fn beside(&self, ctx: &Context) -> Option<f32> {
        match self.place(ctx) {
            Place::Beside(width) => Some(width),
            Place::Over(_) | Place::Full => None,
        }
    }

    /// What the open panel takes of the window.
    pub fn taken(&self, ctx: &Context) -> f32 {
        match self.place(ctx) {
            Place::Beside(width) => width,
            Place::Over(_) | Place::Full => 0.,
        }
    }

    fn grip() -> Id {
        Id::new("native-geni-splitter")
    }

    /// Follows the divider. A drag counts from where it began, and only its
    /// end is saved.
    fn resize(&mut self, ctx: &Context) {
        let Place::Beside(current) = self.place(ctx) else {
            self.drag = None;
            return;
        };
        let Some(handle) = ctx.read_response(Self::grip()) else {
            self.drag = None;
            return;
        };
        let limit = self.limit(ctx.content_rect().width());
        let held = handle.is_pointer_button_down_on();
        let ended = handle.drag_stopped()
            || self.drag.is_some()
                && ctx.input(|input| input.pointer.primary_released() || !input.focused);
        if self.drag.is_none() && (held || handle.drag_started()) {
            let start = ctx.input(|input| input.pointer.press_origin());
            self.drag = start.map(|start| (start.x, current));
        }
        if let Some((start, width)) = self.drag
            && (held || handle.dragged() || ended)
            && let Some(at) = ctx.input(|input| input.pointer.latest_pos())
            && at.x != start
        {
            self.width = (width + start - at.x).round().clamp(MIN, limit);
        }
        let mut changed = false;
        if ended {
            let began = self.drag.take();
            changed = began.is_some_and(|(_, width)| width != self.width.min(limit));
        } else if !held && !handle.dragged() {
            self.drag = None;
        }
        let wanted = if handle.double_clicked() {
            Some(WIDTH)
        } else if handle.has_focus() {
            let keys = [
                (Key::ArrowLeft, current + STEP),
                (Key::ArrowRight, current - STEP),
                (Key::Home, MIN),
                (Key::End, limit),
                (Key::Enter, WIDTH),
            ];
            ctx.input_mut(|input| {
                let mut keys = keys.into_iter();
                keys.find(|(key, _)| input.consume_key(Modifiers::NONE, *key))
            })
            .map(|(_, width)| width)
        } else {
            None
        };
        if let Some(width) = wanted {
            self.width = width.clamp(MIN, limit);
            changed = true;
        }
        if changed && let Some(file) = &self.file {
            let _ = theme::save_desktop_setting(file, &self.width.to_string());
        }
    }

    pub fn show<R>(&mut self, ctx: &Context, add: impl FnOnce(&mut Ui, Room) -> R) -> Shown<R> {
        self.resize(ctx);
        let sizes = self.limit(ctx.content_rect().width()) > MIN;
        match self.place(ctx) {
            Place::Beside(width) => beside(ctx, width, sizes, self.drag.is_some(), add),
            Place::Over(width) => over(ctx, Some(width), add),
            Place::Full => over(ctx, None, add),
        }
    }
}

/// The panel in its place, behind a line where it borders on the page.
fn body<R>(ui: &mut Ui, rect: Rect, line: bool, add: impl FnOnce(&mut Ui, Room) -> R) -> R {
    let p = view::colors(ui);
    let edge = if line { 1. } else { 0. };
    let inner = rect.with_min_x(rect.left() + edge);
    let room = Room {
        width: inner.width(),
        height: inner.height(),
        window: ui.ctx().content_rect().height(),
        narrow: view::narrow(ui.ctx()),
    };
    let mut body = ui.new_child(UiBuilder::new().id_salt("contents").max_rect(inner));
    body.set_clip_rect(inner.intersect(ui.clip_rect()));
    body.painter().rect_filled(inner, 0, p.list);
    let result = add(&mut body, room);
    if line {
        let line = Rect::from_min_max(rect.min, pos2(rect.left() + edge, rect.bottom()));
        ui.painter().rect_filled(line, 0, p.line);
    }
    result
}

fn beside<R>(
    ctx: &Context,
    width: f32,
    sizes: bool,
    moving: bool,
    add: impl FnOnce(&mut Ui, Room) -> R,
) -> Shown<R> {
    let size = vec2(width, ctx.available_rect().height().max(1.));
    let show = |ui: &mut Ui| {
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        let inner = body(ui, rect, true, add);
        // With one width to have there is nothing to drag.
        if !sizes {
            return inner;
        }
        let p = view::colors(ui);
        let place = Rect::from_min_size(rect.min - vec2(4., 0.), vec2(9., rect.height()));
        ui.set_clip_rect(ctx.content_rect());
        let handle = ui.interact(place, Dock::grip(), Sense::click_and_drag());
        let handle = handle.on_hover_cursor(CursorIcon::ResizeHorizontal);
        handle.widget_info(|| WidgetInfo::labeled(WidgetType::Slider, true, "Resize Ask Geni"));
        if handle.clicked() {
            handle.request_focus();
        }
        let lit = moving || handle.hovered() || handle.dragged() || handle.has_focus();
        grip(ui.painter(), rect, if lit { p.accent } else { p.border });
        inner
    };
    // The divider already gave this frame its width. A second handle would
    // compete for the same pointer.
    let shown = SidePanel::right("native-geni")
        .resizable(false)
        .exact_width(width)
        .show_separator_line(false)
        .frame(Frame::NONE)
        .show(ctx, show);
    Shown {
        inner: shown.inner,
        left: false,
    }
}

/// Without a width it covers the whole page. The title bar stays free.
fn over<R>(ctx: &Context, width: Option<f32>, add: impl FnOnce(&mut Ui, Room) -> R) -> Shown<R> {
    let below = ctx
        .content_rect()
        .with_min_y(ctx.available_rect().top().min(ctx.content_rect().bottom()));
    let shown = Area::new(Id::new("native-geni-overlay"))
        .order(Order::Foreground)
        .fixed_pos(below.min)
        .default_size(below.size())
        .movable(false)
        .constrain(false)
        .fade_in(false)
        .show(ctx, |ui| {
            let layer = ui.layer_id();
            ui.set_clip_rect(below);
            let (_, behind) = ui.allocate_exact_size(below.size(), Sense::click_and_drag());
            let mut rect = below;
            if let Some(width) = width {
                let p = view::colors(ui);
                rect = below.with_min_x(below.right() - width);
                ui.painter().rect_filled(below, 0, p.veil);
                view::show(ui, rect, view::block().fill(p.list).floating(p)) as view::Seen<()>;
            }
            // What the panel leaves empty is no way to the page either.
            ui.interact(rect, layer.id.with("panel"), Sense::click());
            let inner = body(ui, rect, width.is_some(), add);
            keep_focus(ctx, below, layer.order);
            Shown {
                inner,
                left: behind.clicked() && width.is_some(),
            }
        });
    shown.inner
}

/// Nobody types into a page that the panel covers.
fn keep_focus(ctx: &Context, below: Rect, order: Order) {
    let Some(focused) = ctx.memory(|memory| memory.focused()) else {
        return;
    };
    let hidden = ctx.read_response(focused).is_some_and(|response| {
        response.layer_id.order < order && below.contains(response.rect.center())
    });
    if hidden {
        ctx.memory_mut(|memory| memory.surrender_focus(focused));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Event, PointerButton, Pos2, RawInput};

    struct Look {
        /// What the panel gives its content.
        width: f32,
        /// What is left for a page.
        page: f32,
        left: bool,
    }

    fn frame(dock: &mut Dock, ctx: &Context, width: f32, events: Vec<Event>) -> Look {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 710.))),
            events,
            ..Default::default()
        };
        let mut look = Look {
            width: 0.,
            page: 0.,
            left: false,
        };
        let output = ctx.run(input, |ctx| {
            let shown = dock.show(ctx, |ui, room| {
                // A wide code block, a long model and a picture must all
                // stay inside the panel, even on the following pass.
                ui.set_min_width(2100.);
                ui.label("A wide message");
                room.width
            });
            look = Look {
                width: shown.inner,
                page: ctx.available_rect().width(),
                left: shown.left,
            };
        });
        assert!(!output.shapes.is_empty());
        look
    }

    fn button(pos: Pos2, pressed: bool) -> Vec<Event> {
        vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            },
        ]
    }

    fn key(key: Key) -> Vec<Event> {
        [true, false]
            .map(|pressed| Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: Modifiers::NONE,
            })
            .into()
    }

    #[test]
    fn drag_tracks_the_pointer_and_only_commits_the_final_width() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("desktop-geni-width");
        let ctx = Context::default();
        let mut dock = Dock::default();
        dock.restore(file.clone());
        let start = pos2(1600. - WIDTH + 1., 210.);
        assert_eq!(frame(&mut dock, &ctx, 1600., vec![]).page, 1600. - WIDTH);
        frame(&mut dock, &ctx, 1600., button(start, true));
        for step in 1..=30 {
            let distance = 6. * step as f32;
            let next = start - vec2(distance, 0.);
            let look = frame(&mut dock, &ctx, 1600., vec![Event::PointerMoved(next)]);
            assert_eq!(look.page, 1600. - WIDTH - distance);
            assert_eq!(look.width, WIDTH + distance - 1.);
            assert!(!file.exists());
        }
        let last = start - vec2(180., 0.);
        frame(&mut dock, &ctx, 1600., button(last, false));
        let mut again = Dock::default();
        again.restore(file);
        for width in [1600., 1599., 1610., 1600.] {
            let look = frame(&mut again, &ctx, width, vec![]);
            assert_eq!(look.page, width - WIDTH - 180.);
        }
    }

    #[test]
    fn the_window_decides_whether_the_page_keeps_its_room() {
        let ctx = Context::default();
        let mut dock = Dock {
            width: MAX,
            ..Dock::default()
        };
        // The width of the content, and what the panel takes from the page.
        for (window, inner, taken) in [
            (1900., MAX - 1., MAX),
            (1160., 407., 408.),
            (1080., 327., 328.),
            (1079., 409., 0.),
            (740., 409., 0.),
            (739., 739., 0.),
            (480., 480., 0.),
            (1900., MAX - 1., MAX),
        ] {
            let look = frame(&mut dock, &ctx, window, vec![]);
            assert_eq!(look.width, inner, "{window}");
            assert_eq!(look.page, window - taken, "{window}");
        }
    }

    #[test]
    fn the_divider_has_keys_and_goes_back_with_a_double_click() {
        let ctx = Context::default();
        let mut dock = Dock::default();
        let at = pos2(1500. - WIDTH, 300.);
        frame(&mut dock, &ctx, 1500., vec![]);
        frame(&mut dock, &ctx, 1500., button(at, true));
        frame(&mut dock, &ctx, 1500., button(at, false));
        frame(&mut dock, &ctx, 1500., vec![]);
        for (pressed, width) in [
            (Key::ArrowLeft, WIDTH + 16.),
            (Key::ArrowRight, WIDTH),
            (Key::ArrowRight, WIDTH - 16.),
            (Key::Home, MIN),
            (Key::ArrowRight, MIN),
            (Key::End, MAX),
            (Key::ArrowLeft, MAX),
            (Key::Enter, WIDTH),
        ] {
            let look = frame(&mut dock, &ctx, 1500., key(pressed));
            assert_eq!(look.page, 1500. - width, "{pressed:?}");
        }
        dock.width = 500.;
        let at = pos2(1500. - 500., 300.);
        frame(&mut dock, &ctx, 1500., vec![]);
        for pressed in [true, false, true, false] {
            frame(&mut dock, &ctx, 1500., button(at, pressed));
        }
        assert_eq!(frame(&mut dock, &ctx, 1500., vec![]).page, 1500. - WIDTH);
    }

    #[test]
    fn a_press_on_the_covered_page_leaves_the_panel() {
        let ctx = Context::default();
        let mut dock = Dock::default();
        let mut left = |at: Pos2, window: f32| {
            // Nobody can press what a new layer shows in its first frame.
            frame(&mut dock, &ctx, window, vec![]);
            frame(&mut dock, &ctx, window, vec![]);
            frame(&mut dock, &ctx, window, button(at, true));
            frame(&mut dock, &ctx, window, button(at, false)).left
        };
        assert!(left(pos2(120., 300.), 1000.));
        assert!(!left(pos2(800., 300.), 1000.), "the panel is no way out");
        assert!(!left(pos2(120., 300.), 600.), "nothing else is there");
        assert!(!left(pos2(120., 300.), 1400.), "the page can be used");
    }
}
