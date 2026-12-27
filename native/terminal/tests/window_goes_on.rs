//! A real window on a desktop that nobody sees. A frame that panics and a size
//! that the graphics device can't draw must not take the window with them.
#![cfg(all(windows, feature = "window"))]

use eframe::{
    egui::{
        self, Color32, ColorImage, Context, Rect, TextureHandle, ViewportBuilder, ViewportCommand,
        ViewportId,
    },
    egui_wgpu::{RenderState, WgpuSetup},
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    ptr,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, Ordering},
    },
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
    /// The new graphics devices after the first one.
    devices: u32,
    /// The window as it looked at the end, how many of its pixels belong to
    /// one point, and where the picture and the letters are.
    look: Option<(Arc<ColorImage>, f32, [Rect; 2])>,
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
    /// The graphics device is lost in these frames.
    loses: &'static [u32],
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
        if (fails || !self.loses.is_empty()) && self.picture.is_none() {
            let image = ColorImage::filled([4, 4], Color32::RED);
            self.picture = Some(ctx.load_texture("picture", image, Default::default()));
        }
        if self.loses.contains(&nth) {
            // The lower half comes in the same frame, so no device gets it.
            if let Some(picture) = &mut self.picture {
                let half = ColorImage::filled([4, 2], Color32::BLUE);
                picture.set_partial([0, 2], half, Default::default());
            }
            frame.wgpu_render_state().unwrap().device.destroy();
        }
        let id = ViewportId::from_hash_of("inside");
        let builder = ViewportBuilder::default().with_inner_size([90., 60.]);
        if self.inside {
            ctx.show_viewport_immediate(id, builder, |ctx, _| {
                egui::CentralPanel::default().show(ctx, |ui| ui.label("inside"));
                assert!(!fails, "made up, inside");
            });
        }
        let places = egui::CentralPanel::default().show(ctx, |ui| {
            // These letters are in the atlas since the first frame.
            let letters = ui.label("Letters").rect;
            // Letters that no frame had before change the atlas.
            ui.label(format!("{nth} {}", char::from_u32(0x100 + nth).unwrap()));
            let picture = self.picture.as_ref().map(|picture| {
                let size = egui::vec2(40., 40.);
                ui.image((picture.id(), size)).rect
            });
            assert!(!fails, "made up");
            [picture.unwrap_or(Rect::NOTHING), letters]
        });
        ctx.input(|input| {
            for event in &input.events {
                if let egui::Event::Screenshot { image, .. } = event {
                    let look = (Arc::clone(image), input.pixels_per_point, places.inner);
                    self.seen.lock().unwrap().look = Some(look);
                }
            }
        });
        if let Some((width, height)) = self.sizes.pop() {
            let RawWindowHandle::Win32(window) = frame.window_handle().unwrap().as_raw() else {
                panic!("not a window of Windows");
            };
            let window = window.hwnd.get() as _;
            let flags = SWP_NOZORDER | SWP_NOACTIVATE;
            unsafe { SetWindowPos(window, ptr::null_mut(), 5, 5, width, height, flags) };
        } else if nth == 30 {
            ctx.send_viewport_cmd(ViewportCommand::Screenshot(Default::default()));
        } else if nth > 34 {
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

    fn graphics_again(&mut self, _state: &RenderState) {
        self.seen.lock().unwrap().devices += 1;
    }
}

/// How many pixels of a place have a color.
fn count(image: &ColorImage, scale: f32, place: Rect, is: impl Fn([u8; 4]) -> bool) -> usize {
    let part = image.region(&place, Some(scale));
    part.pixels.iter().filter(|it| is(it.to_array())).count()
}

fn run(app: App) -> eframe::Result {
    run_with(app, Default::default())
}

fn run_with(app: App, wgpu_options: eframe::egui_wgpu::WgpuConfiguration) -> eframe::Result {
    let options = eframe::NativeOptions {
        wgpu_options,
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
        loses: &[],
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

    // The device is lost, and the driver isn't ready for the next one at once.
    for inside in [false, true] {
        let seen = Arc::default();
        let mut wgpu = eframe::egui_wgpu::WgpuConfiguration::default();
        let WgpuSetup::CreateNew(setup) = &mut wgpu.wgpu_setup else {
            unreachable!();
        };
        let asked = AtomicU32::new(0);
        setup.native_adapter_selector = Some(Arc::new(move |adapters, surface| {
            if matches!(asked.fetch_add(1, Ordering::Relaxed), 1 | 2) {
                return Err("made up".to_owned());
            }
            let fits = |adapter: &&eframe::wgpu::Adapter| {
                surface.is_none_or(|surface| adapter.is_surface_supported(surface))
            };
            let found = adapters.iter().find(fits);
            found.cloned().ok_or_else(|| "none".to_owned())
        }));
        let app = App {
            inside,
            loses: &[8, 14],
            ..app(|_| false, &seen)
        };
        run_with(app, wgpu).unwrap();
        let seen = seen.lock().unwrap();
        assert!(seen.failed.is_empty() && seen.ended, "{:?}", seen.failed);
        assert_eq!(seen.devices, 2);
        // The picture and the letters are there again.
        let (image, scale, [picture, letters]) = seen.look.as_ref().expect("a screenshot");
        let all = count(image, *scale, *picture, |_| true);
        let red = count(image, *scale, *picture, |[r, _, b, _]| r > 200 && b < 60);
        let blue = count(image, *scale, *picture, |[r, _, b, _]| b > 200 && r < 60);
        assert!(red * 3 > all && blue * 3 > all, "{red}, {blue} of {all}");
        let ground = image.pixels[0].to_array();
        let ink = count(image, *scale, *letters, |it| it[0].abs_diff(ground[0]) > 60);
        assert!(ink > 40, "{ink} pixels of letters");
    }

    // An app that gives up ends with the first message, as before.
    let seen = Arc::default();
    let ended = catch_unwind(AssertUnwindSafe(|| run(app(|nth| nth > 5, &seen))));
    let words = ended.unwrap_err();
    assert_eq!(words.downcast_ref::<&str>(), Some(&"made up"));
    assert_eq!(seen.lock().unwrap().failed, [1, 2, 3, 4, 5]);
}
