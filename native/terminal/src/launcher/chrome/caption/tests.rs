use super::*;
use crate::launcher::chrome::titlebar;
use eframe::egui::{Modifiers, pos2};
use togle_native_terminal::{
    pages::frame::Bar,
    theme,
    ui::GeniMark,
    view::{Dialog, dialog, para},
};

struct Window {
    ctx: Context,
    full: bool,
    dialog: bool,
    time: f64,
}

/// What a frame asked of the window, and what someone pressed in the bar.
struct Frame {
    commands: Vec<ViewportCommand>,
    pressed: Vec<FrameAction>,
}

impl Window {
    fn new(full: bool) -> Self {
        let ctx = Context::default();
        theme::apply_desktop(&ctx);
        let mut window = Self {
            ctx,
            full,
            dialog: false,
            time: 0.,
        };
        window.frame(vec![]);
        window
    }

    fn with_dialog() -> Self {
        let mut window = Self::new(false);
        window.dialog = true;
        for _ in 0..3 {
            window.frame(vec![]);
        }
        window
    }

    fn frame(&mut self, events: Vec<Event>) -> Frame {
        self.time += 0.05;
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(500., 620.))),
            time: Some(self.time),
            events,
            ..RawInput::default()
        };
        let info = input.viewports.get_mut(&ViewportId::ROOT).unwrap();
        info.maximized = Some(self.full);
        let edge = take_edge(&mut input);
        let bar = Bar {
            name: "Togle".into(),
            tools: true,
            geni: false,
            mark: GeniMark::Offline,
            news: 0,
            call: None,
            microphone: None,
            controls: Some(Controls {
                full: self.full,
                to_tray: true,
            }),
        };
        let mut pressed = Vec::new();
        let output = self.ctx.run(input, |ctx| {
            if let Some(direction) = edge {
                ctx.send_viewport_cmd(ViewportCommand::BeginResize(direction));
            }
            pressed.extend(titlebar(ctx, &bar, None));
            if self.dialog {
                let one = Dialog {
                    title: "Settings".into(),
                    width: 300.,
                    body: para("Words"),
                    footer: vec![],
                    close: (),
                };
                dialog(ctx, Id::new("one"), false, one);
            }
        });
        Frame {
            commands: output.viewport_output[&ViewportId::ROOT].commands.clone(),
            pressed,
        }
    }

    fn click(&mut self, at: Pos2) -> Frame {
        self.frame(vec![Event::PointerMoved(at)]);
        let mut down = self.frame(vec![button(at, true)]);
        let up = self.frame(vec![button(at, false)]);
        down.commands.extend(up.commands);
        down.pressed.extend(up.pressed);
        down
    }
}

fn button(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

const MINIMIZE: f32 = 405.;
const SIZE: f32 = 443.;
const CLOSE: f32 = 481.;
/// The button of Geni in a window that is this narrow.
const GENI: f32 = 325.;

#[test]
fn the_buttons_of_the_window_come_in_the_order_of_windows() {
    for (x, full, command) in [
        (MINIMIZE, false, ViewportCommand::Minimized(true)),
        (SIZE, false, ViewportCommand::Maximized(true)),
        (SIZE, true, ViewportCommand::Maximized(false)),
        (CLOSE, false, ViewportCommand::Close),
    ] {
        let done = Window::new(full).click(pos2(x, 22.));
        assert!(
            done.commands.contains(&command),
            "{:?} did not contain {command:?}",
            done.commands
        );
        assert!(done.pressed.is_empty(), "nothing is left to do");
    }
}

#[test]
fn the_free_parts_move_the_window_and_the_buttons_stay_buttons() {
    let start = pos2(170., 22.);
    let mut window = Window::new(false);
    window.frame(vec![Event::PointerMoved(start)]);
    window.frame(vec![button(start, true)]);
    let moved = window.frame(vec![Event::PointerMoved(start + vec2(25., 0.))]);
    assert!(moved.commands.contains(&ViewportCommand::StartDrag));

    for full in [false, true] {
        let mut window = Window::new(full);
        window.click(start);
        let twice = window.click(start);
        let command = ViewportCommand::Maximized(!full);
        assert!(twice.commands.contains(&command), "{:?}", twice.commands);
    }

    let geni = pos2(GENI, 22.);
    let done = Window::new(false).click(geni);
    assert_eq!(done.pressed, [FrameAction::Geni]);
    let mut window = Window::new(false);
    window.frame(vec![Event::PointerMoved(geni)]);
    window.frame(vec![button(geni, true)]);
    let moved = window.frame(vec![Event::PointerMoved(geni + vec2(40., 0.))]);
    assert!(!moved.commands.contains(&ViewportCommand::StartDrag));
}

#[test]
fn a_press_at_an_edge_changes_the_size_and_nothing_else() {
    let cases = [
        (pos2(250., 2.), ResizeDirection::North),
        (pos2(250., 618.), ResizeDirection::South),
        (pos2(498., 310.), ResizeDirection::East),
        (pos2(2., 310.), ResizeDirection::West),
        (pos2(498., 2.), ResizeDirection::NorthEast),
        (pos2(498., 618.), ResizeDirection::SouthEast),
        (pos2(2., 2.), ResizeDirection::NorthWest),
        (pos2(2., 618.), ResizeDirection::SouthWest),
        // The button that closes the window reaches up to the edge.
        (pos2(CLOSE, 2.), ResizeDirection::North),
    ];
    for full in [false, true] {
        for (at, direction) in cases {
            let done = Window::new(full).click(at);
            let command = ViewportCommand::BeginResize(direction);
            assert_eq!(done.commands.contains(&command), !full, "{at:?}");
            let closes = done.commands.contains(&ViewportCommand::Close);
            assert_eq!(closes, full && at.x >= CLOSE && at.y < 40., "{at:?}");
        }
    }
}

#[test]
fn the_window_still_moves_and_closes_under_a_dialog() {
    let start = pos2(170., 22.);
    let mut window = Window::with_dialog();
    window.frame(vec![Event::PointerMoved(start)]);
    window.frame(vec![button(start, true)]);
    let moved = window.frame(vec![Event::PointerMoved(start + vec2(25., 0.))]);
    assert!(moved.commands.contains(&ViewportCommand::StartDrag));

    let done = Window::with_dialog().click(pos2(CLOSE, 22.));
    assert!(done.commands.contains(&ViewportCommand::Close));
    let done = Window::with_dialog().click(pos2(GENI, 22.));
    assert!(done.pressed.is_empty(), "the dialog lies over Ask Geni");
}
