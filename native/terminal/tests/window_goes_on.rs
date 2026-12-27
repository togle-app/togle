//! A real window on a desktop that nobody sees. A frame that panics and a size
//! that the graphics device can't draw must not take the window with them.
#![cfg(all(windows, feature = "window"))]

use eframe::egui::{self, Context, TextureHandle, ViewportBuilder, ViewportCommand, ViewportId};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    ptr,
    sync::{Arc, Mutex},
};
use windows_sys::Win32::{
    System::StationsAndDesktops::{CreateDesktopW, SetThreadDesktop},
    UI::WindowsAndMessaging::{SWP_NOACTIVATE, SWP_NOZORDER, SetWindowPos},
};

#[derive(Default)]
struct Seen {
    frames: u32,
    failed: Vec<u32>,
    /// The texture that came in a frame which failed was still there later.
    kept: bool,
    ended: bool,
}

struct App {
    seen: Arc<Mutex<Seen>>,
    fails: fn(u32) -> bool,
    /// The panic happens in a window of the window.
    inside: bool,
    /// The app gives up after so many failures in a row.
    patience: u32,
    sizes: Vec<(i32, i32)>,
    picture: Option<TextureHandle>,
}

impl eframe::App for App {
    fn update(&mut self, ctx: &Context, frame: &mut eframe::Frame) {
        let nth = {
            let mut seen = self.seen.lock().unwrap();
            seen.frames += 1;
            seen.frames
        };
        ctx.request_repaint();
        let fails = (self.fails)(nth);
        if fails && self.picture.is_none() {
            let image = egui::ColorImage::filled([4, 4], egui::Color32::RED);
            self.picture = Some(ctx.load_texture("picture", image, Default::default()));
        }
        let id = ViewportId::from_hash_of("inside");
        let builder = ViewportBuilder::default().with_inner_size([90., 60.]);
        if self.inside {
            ctx.show_viewport_immediate(id, builder, |ctx, _| {
                egui::CentralPanel::default().show(ctx, |ui| ui.label("inside"));
                assert!(!fails, "made up, inside");
            });
        }
        egui::CentralPanel::default().show(ctx, |ui| {
            // Letters that no frame had before change the atlas.
            ui.label(format!("{nth} {}", char::from_u32(0x100 + nth).unwrap()));
            if let Some(picture) = &self.picture {
                ui.image(picture);
            }
            assert!(!fails, "made up");
        });
        if let Some((width, height)) = self.sizes.pop() {
            let RawWindowHandle::Win32(window) = frame.window_handle().unwrap().as_raw() else {
                panic!("not a window of Windows");
            };
            let window = window.hwnd.get() as _;
            let flags = SWP_NOZORDER | SWP_NOACTIVATE;
            unsafe { SetWindowPos(window, ptr::null_mut(), 5, 5, width, height, flags) };
        } else if nth > 24 {
            let mut seen = self.seen.lock().unwrap();
            seen.kept = self.picture.is_some();
            seen.ended = true;
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
    }

    fn frame_failed(&mut self, _ctx: &Context, in_a_row: u32) -> bool {
        self.seen.lock().unwrap().failed.push(in_a_row);
        in_a_row <= self.patience
    }
}

fn run(app: App) -> eframe::Result {
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        persist_window: false,
        viewport: ViewportBuilder::default().with_inner_size([320., 200.]),
        event_loop_builder: Some(Box::new(|builder| {
            use winit::platform::windows::EventLoopBuilderExtWindows;
            builder.with_any_thread(true);
        })),
        ..Default::default()
    };
    eframe::run_native("test", options, Box::new(|_| Ok(Box::new(app))))
}

/// One test, because a program has only one event loop.
#[test]
fn a_window_outlives_a_failed_frame_and_an_enormous_size() {
    let name: Vec<u16> = "togle-window-test\0".encode_utf16().collect();
    let all = 0x1000_0000; // GENERIC_ALL
    let desktop = unsafe {
        let (device, mode, rights) = (ptr::null(), ptr::null(), ptr::null());
        CreateDesktopW(name.as_ptr(), device, mode, 0, all, rights)
    };
    assert!(!desktop.is_null() && unsafe { SetThreadDesktop(desktop) } != 0);

    let app = |fails, seen: &Arc<Mutex<Seen>>| App {
        seen: Arc::clone(seen),
        fails,
        inside: false,
        patience: 4,
        sizes: Vec::new(),
        picture: None,
    };
    for inside in [false, true] {
        let seen = Arc::default();
        let fails = |nth| matches!(nth, 5 | 6 | 9);
        run(App {
            inside,
            ..app(fails, &seen)
        })
        .unwrap();
        let seen = seen.lock().unwrap();
        assert_eq!(seen.failed, [1, 2, 1], "inside: {inside}");
        assert!(seen.kept && seen.ended);
    }

    let seen = Arc::default();
    let sizes = vec![(320, 200), (30_000, 400), (400, 30_000), (9_000, 900)];
    run(App {
        sizes,
        ..app(|_| false, &seen)
    })
    .unwrap();
    assert!(seen.lock().unwrap().ended && seen.lock().unwrap().failed.is_empty());

    // An app that gives up ends with the first message, as before.
    let seen = Arc::default();
    let ended = catch_unwind(AssertUnwindSafe(|| run(app(|nth| nth > 5, &seen))));
    let words = ended.unwrap_err();
    assert_eq!(words.downcast_ref::<&str>(), Some(&"made up"));
    assert_eq!(seen.lock().unwrap().failed, [1, 2, 3, 4, 5]);
}
