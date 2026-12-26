//! The window of the task box. It opens over whatever is in front, on the
//! screen with the pointer, and is as tall as what it shows. It closes when
//! the person turns to something else.
use eframe::egui::{
    self, Align2, Area, CentralPanel, Context, Frame, Id, Key, Modifiers, Order, Pos2, Rect,
    ScrollArea, Ui, ViewportBuilder, ViewportClass, ViewportCommand, ViewportId, WindowLevel, pos2,
    scroll_area::ScrollBarVisibility, vec2,
};
use togle_native_terminal::{
    theme::palette,
    ui::task_box::{LOWEST, Reach, TALLEST, WIDTH, close_lists, outline, task_box},
};

/// The corners of a dialog.
const RADIUS: u8 = 18;

#[derive(Clone, Copy, Default, PartialEq)]
enum Step {
    /// Its content is not measured yet, so nobody sees it.
    #[default]
    New,
    Placed,
    Open,
}

#[derive(Default)]
pub(super) struct BoxWindow {
    step: Step,
    height: f32,
    /// It had the keyboard, so losing it means that the person left.
    focused: bool,
    /// A dialog of the system is open above it.
    below: bool,
}

/// What else asks for the person's attention.
#[derive(Clone, Copy, Default)]
pub(super) struct Above {
    /// A dialog of the system. It must not open behind the box.
    pub dialog: bool,
    /// A screenshot that is being taken or cropped.
    pub review: bool,
}

/// Where the box goes on a screen, in the pixels of that screen.
fn place(work: Rect, scale: f32) -> Pos2 {
    let left = work.center().x - WIDTH * scale / 2.;
    let top = work.top() + work.height() * 0.16;
    pos2(left.max(work.left()), top).round()
}

/// The part of the screen with the pointer that no bar covers.
#[cfg(windows)]
fn work_area() -> Option<Rect> {
    use windows_sys::Win32::{
        Foundation::POINT,
        Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint},
        UI::WindowsAndMessaging::GetCursorPos,
    };
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let mut pointer = POINT { x: 0, y: 0 };
    // Without a pointer it is the main screen.
    let found = unsafe {
        GetCursorPos(&mut pointer);
        let screen = MonitorFromPoint(pointer, MONITOR_DEFAULTTONEAREST);
        GetMonitorInfoW(screen, &mut info)
    };
    let work = info.rcWork;
    let corner = |x: i32, y: i32| pos2(x as f32, y as f32);
    (found != 0)
        .then(|| Rect::from_min_max(corner(work.left, work.top), corner(work.right, work.bottom)))
}

#[cfg(not(windows))]
fn work_area() -> Option<Rect> {
    None
}

/// The parts of the box, and the height of the window they need.
fn draw(ui: &mut Ui, last: f32, parts: &mut dyn FnMut(&mut Ui, &mut Reach)) -> f32 {
    let mut reach = Reach::default();
    let bars = if last > TALLEST {
        ScrollBarVisibility::VisibleWhenNeeded
    } else {
        ScrollBarVisibility::AlwaysHidden
    };
    let shown = ScrollArea::vertical()
        .auto_shrink([false, true])
        .scroll_bar_visibility(bars)
        .show(ui, |ui| task_box(ui, |ui| parts(ui, &mut reach)).1);
    reach.height(shown.inner)
}

impl BoxWindow {
    /// Shows the box, and tells whether it stays open. It closes when it
    /// loses the keyboard, unless that is to something `above` it.
    pub fn show(
        &mut self,
        ctx: &Context,
        above: Above,
        mut parts: impl FnMut(&mut Ui, &mut Reach),
    ) -> bool {
        let builder = ViewportBuilder::default()
            .with_title("Quick task")
            .with_icon(crate::app_icon::icon())
            .with_inner_size([WIDTH, LOWEST])
            .with_decorations(false)
            .with_resizable(false)
            .with_taskbar(false)
            .with_always_on_top()
            .with_visible(false);
        let id = ViewportId::from_hash_of("quick-task");
        let stays = ctx.show_viewport_immediate(id, builder, |ctx, class| {
            if class == ViewportClass::Embedded {
                self.inside(ctx, &mut parts)
            } else {
                self.own(ctx, above, &mut parts)
            }
        });
        if !stays {
            close_lists(ctx);
            *self = Self::default();
        }
        stays
    }

    /// In a window of its own.
    fn own(
        &mut self,
        ctx: &Context,
        above: Above,
        parts: &mut dyn FnMut(&mut Ui, &mut Reach),
    ) -> bool {
        let colors = palette(&ctx.style().visuals);
        let last = self.height;
        let height = CentralPanel::default()
            .frame(Frame::new().fill(colors.float))
            .show(ctx, |ui| {
                let height = draw(ui, last, parts);
                outline(ui, ctx.content_rect());
                height
            })
            .inner;
        if height != self.height {
            self.height = height;
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(vec2(WIDTH, height)));
        }
        if above.dialog != self.below {
            self.below = above.dialog;
            self.focused = false;
            let level = if above.dialog {
                WindowLevel::Normal
            } else {
                WindowLevel::AlwaysOnTop
            };
            ctx.send_viewport_cmd(ViewportCommand::WindowLevel(level));
            if !above.dialog {
                ctx.send_viewport_cmd(ViewportCommand::Focus);
            }
        }
        self.arrive(ctx);
        let (focused, close) = ctx.input_mut(|input| {
            let escape = input.consume_key(Modifiers::NONE, Key::Escape);
            let view = input.viewport();
            (view.focused, escape || view.close_requested())
        });
        if above.dialog || above.review {
            self.focused = false;
            return !close;
        }
        let left = self.step == Step::Open && self.focused && focused == Some(false);
        self.focused |= focused == Some(true);
        !close && !left
    }

    /// The first two frames measure and place it. Then it is there.
    fn arrive(&mut self, ctx: &Context) {
        if self.step == Step::Open {
            return;
        }
        let scale = ctx.pixels_per_point();
        let monitor = || {
            let size = ctx.input(|input| input.viewport().monitor_size)?;
            Some(Rect::from_min_size(Pos2::ZERO, size * scale))
        };
        // The scale is right once the window is on that screen.
        if let Some(work) = work_area().or_else(monitor) {
            let place = place(work, scale) / scale;
            ctx.send_viewport_cmd(ViewportCommand::OuterPosition(place));
        }
        if self.step == Step::New {
            // Nobody else sees a draft when a screen is shared.
            ctx.send_viewport_cmd(ViewportCommand::ContentProtected(true));
            self.step = Step::Placed;
        } else {
            ctx.send_viewport_cmd(ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(ViewportCommand::Focus);
            self.step = Step::Open;
        }
        ctx.request_repaint();
    }

    /// Where the system gives one window only, it lies over the page and
    /// looks like a dialog there.
    fn inside(&mut self, ctx: &Context, parts: &mut dyn FnMut(&mut Ui, &mut Reach)) -> bool {
        let colors = palette(&ctx.style().visuals);
        let width = WIDTH.min(ctx.content_rect().width() - 16.);
        let shown = Area::new(Id::new("quick-task"))
            .order(Order::Middle)
            .anchor(
                Align2::CENTER_TOP,
                vec2(0., ctx.content_rect().height() * 0.16),
            )
            .show(ctx, |ui| {
                ui.set_width(width);
                let frame = Frame::new().fill(colors.float).corner_radius(RADIUS);
                frame.show(ui, |ui| draw(ui, self.height, parts)).inner
            });
        self.height = shown.inner;
        let rect = shown.response.rect;
        let line = egui::Stroke::new(1_f32, colors.border);
        ctx.layer_painter(shown.response.layer_id).rect_stroke(
            rect,
            RADIUS,
            line,
            egui::StrokeKind::Inside,
        );
        !ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_box_is_in_the_middle_near_the_top_of_the_screen_with_the_pointer() {
        let work = Rect::from_min_size(pos2(0., 0.), vec2(1920., 1040.));
        assert_eq!(place(work, 1.), pos2(660., 166.));
        // A second screen to the left, with larger points.
        let work = Rect::from_min_size(pos2(-2560., 120.), vec2(2560., 1400.));
        assert_eq!(place(work, 1.5), pos2(-1730., 344.));
        // A screen that is too narrow keeps the left edge.
        let work = Rect::from_min_size(pos2(100., 0.), vec2(500., 900.));
        assert_eq!(place(work, 1.).x, 100.);
    }

    #[test]
    fn escape_closes_the_box_and_a_new_one_starts_over() {
        let ctx = Context::default();
        togle_native_terminal::theme::register_fonts(&ctx);
        let mut window = BoxWindow::default();
        let mut frame = |events| {
            let mut stays = None;
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900., 600.))),
                events,
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                stays = Some(window.show(ctx, Above::default(), |ui, _| {
                    ui.label("What should the agent do?");
                }));
            });
            (stays.unwrap(), window.height)
        };
        assert!(frame(vec![]).0);
        let (stays, height) = frame(vec![]);
        assert!(stays && height >= LOWEST);
        let escape = egui::Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        assert_eq!(frame(vec![escape]), (false, 0.));
    }
}
