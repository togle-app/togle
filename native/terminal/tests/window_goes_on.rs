//! A real window on a desktop that nobody sees. A frame that panics, graphics
//! that fail and a size that the graphics device can't draw must not take the
//! window with them.
#![cfg(all(windows, feature = "window"))]

use eframe::{
    egui::mutex::RwLock,
    egui::{
        self, Color32, ColorImage, Context, Id, Rect, TextureHandle, Ui, ViewportBuilder,
        ViewportCommand, ViewportId,
    },
    egui_wgpu::{
        self, CallbackResources, Renderer, ScreenDescriptor, WgpuConfiguration, WgpuSetup,
    },
    wgpu,
};
use raw_window_handle::{
    HasWindowHandle, RawWindowHandle, Win32WindowHandle, WindowsDisplayHandle,
};
use std::{
    num::NonZeroIsize,
    panic::{AssertUnwindSafe, catch_unwind},
    ptr,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, Ordering},
    },
    time::Duration,
};
use windows_sys::Win32::{
    Foundation::{HWND, RECT},
    System::StationsAndDesktops::{CreateDesktopW, SetThreadDesktop},
    UI::WindowsAndMessaging::{
        FindWindowW, GetClientRect, GetSystemMetrics, GetWindowRect, PostMessageW, SM_CXSCREEN,
        SM_CYSCREEN, SWP_NOACTIVATE, SWP_NOZORDER, SendMessageW, SetWindowPos, WM_CLOSE,
        WM_DPICHANGED, WM_GETOBJECT,
    },
};

/// The panics inside the library for screen readers.
static OF_THE_READER: AtomicU32 = AtomicU32::new(0);

/// The pause between two frames of the window beside the other one.
const BESIDE: Duration = Duration::from_millis(50);

/// The windows and frames of this test so far.
static WINDOWS: AtomicU32 = AtomicU32::new(0);
static FRAMES: AtomicU32 = AtomicU32::new(0);

#[derive(Default)]
struct Seen {
    frames: u32,
    failed: Vec<u32>,
    /// The texture that came in a frame which failed was still there later.
    kept: bool,
    ended: bool,
    /// The new graphics devices after the first one.
    devices: u32,
    /// What the graphics refused.
    errors: u32,
    /// The frames without a graphics device, how often someone pressed the
    /// close button in them, and whether the app heard of its end.
    blind: u32,
    presses: u32,
    left: bool,
    /// How large the atlas of the letters may be, in this window and in the
    /// one inside.
    sides: [Vec<usize>; 2],
    /// The window as it looked at the end, how many of its pixels belong to
    /// one point, and where the picture and the letters are.
    look: Option<(Arc<ColorImage>, f32, [Rect; 2])>,
    /// Whether the field of each window still has the keyboard at the end.
    keyboard: [bool; 2],
    /// What the field of the main window holds.
    text: String,
    /// The width of the window before it came to a larger scale, and after.
    widths: Vec<i32>,
    /// The frames of the window beside this one, and how many of them there
    /// were at each failure.
    beside: u32,
    between: Vec<u32>,
}

#[derive(Clone, Copy, PartialEq)]
enum Break {
    /// The device is lost.
    Lose,
    /// It is lost while the surface has given out its picture.
    LoseLate,
    /// The graphics refuse a step.
    Error,
    /// They refuse it only in the window inside this one.
    ErrorInside,
    /// The graphics panic while they have the picture of the surface.
    Panic,
}

struct App {
    seen: Arc<Mutex<Seen>>,
    fails: fn(u32) -> bool,
    /// The same for the frames without a graphics device.
    fails_blind: fn(u32) -> bool,
    /// How the graphics fail in a frame. The second number counts new devices.
    breaks: fn(u32, u32) -> Option<Break>,
    /// The window has a window. Whatever fails does so in that one.
    inside: bool,
    /// That one opens only while there is no graphics device.
    late: bool,
    /// Another window draws by itself.
    beside: bool,
    /// A frame that fails does so in its second pass.
    twice: bool,
    /// Something reads the window aloud, and then the window says nonsense.
    reader: bool,
    /// The window comes to a screen with a larger scale.
    grows: bool,
    /// Someone closes the window while there is no graphics device.
    closes: bool,
    /// The app gives up after so many failures in a row.
    patience: u32,
    /// The app closes the window after so many frames.
    last: u32,
    sizes: Vec<(i32, i32)>,
    picture: Option<TextureHandle>,
    halved: bool,
    forgets: bool,
    /// Someone types a letter right after a frame that failed.
    types: bool,
    /// It belongs to one device. A device itself equals the one after it.
    renderer: Option<Arc<RwLock<Renderer>>>,
    text: String,
}

impl App {
    fn new(seen: &Arc<Mutex<Seen>>) -> Self {
        Self {
            seen: Arc::clone(seen),
            fails: |_| false,
            fails_blind: |_| false,
            breaks: |_, _| None,
            inside: false,
            late: false,
            beside: false,
            twice: false,
            reader: false,
            grows: false,
            closes: false,
            patience: 4,
            last: 34,
            sizes: Vec::new(),
            picture: None,
            halved: false,
            forgets: false,
            types: false,
            renderer: None,
            text: String::new(),
        }
    }

    /// The picture is red. It becomes half blue in the frame that fails.
    fn textures(&mut self, ctx: &Context, frame: &eframe::Frame, now: Option<Break>, fails: bool) {
        let Some(state) = frame.wgpu_render_state() else {
            return;
        };
        if std::mem::take(&mut self.forgets)
            && let Some(picture) = &self.picture
        {
            // As if the device had refused it.
            state.renderer.write().free_texture(&picture.id());
        }
        let early = (self.breaks)(8, 0) != Some(Break::Error);
        if self.picture.is_none() && (fails || now.is_some() || early) {
            let image = ColorImage::filled([4, 4], Color32::RED);
            self.picture = Some(ctx.load_texture("picture", image, Default::default()));
        }
        if (now.is_some() || self.twice) && !std::mem::replace(&mut self.halved, true) {
            let half = ColorImage::filled([4, 2], Color32::BLUE);
            let picture = self.picture.as_mut().unwrap();
            picture.set_partial([0, 2], half, Default::default());
            self.forgets = now == Some(Break::Error);
        }
        if now == Some(Break::Lose) {
            state.device.destroy();
        }
    }

    fn field(&mut self, ui: &mut Ui, nth: u32) -> bool {
        let id = Id::new("field");
        ui.add(egui::TextEdit::singleline(&mut self.text).id(id));
        if nth == 2 {
            ui.memory_mut(|memory| memory.request_focus(id));
        }
        ui.memory(|memory| memory.has_focus(id))
    }

    fn talk(&self, ctx: &Context, window: HWND, nth: u32, letters: Id) {
        if self.reader {
            if nth == 5 || nth == 25 {
                let ask_all = -25; // UiaRootObjectId
                unsafe { SendMessageW(window, WM_GETOBJECT, 0, ask_all) };
            }
            if nth >= 12 {
                // This part of the window exists nowhere.
                let nobody = egui::accesskit::NodeId(1);
                ctx.accesskit_node_builder(letters, |node| node.push_child(nobody));
            }
        }
        if self.grows {
            let (mut inner, mut outer) = (RECT::default(), RECT::default());
            unsafe {
                GetClientRect(window, &mut inner);
                GetWindowRect(window, &mut outer);
            }
            if nth == 8 || nth == 16 {
                self.seen.lock().unwrap().widths.push(inner.right);
            }
            if nth == 8 {
                let scale = ctx.input(|input| input.viewport().native_pixels_per_point);
                let dots = (scale.unwrap() * 96. * 1.5) as usize;
                let place = &raw const outer as isize;
                unsafe { SendMessageW(window, WM_DPICHANGED, dots | dots << 16, place) };
            }
        }
    }
}

impl App {
    /// Someone presses the close button while there is no graphics device. The
    /// app stays the first time.
    fn leave(&self, ctx: &Context, window: HWND) {
        let mut seen = self.seen.lock().unwrap();
        let asked = ctx.input(|input| input.viewport().close_requested());
        if asked {
            seen.presses += 1;
        }
        if asked && seen.presses == 1 {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        }
        if self.closes && (seen.blind == 6 || asked && seen.presses == 1) {
            unsafe { PostMessageW(window, WM_CLOSE, 0, 0) };
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &Context, frame: &mut eframe::Frame) {
        let state = frame.wgpu_render_state();
        let mut is_new = false;
        if let Some(state) = state {
            let before = self.renderer.replace(Arc::clone(&state.renderer));
            is_new = before.is_some_and(|before| !Arc::ptr_eq(&before, &state.renderer));
        }
        let blind = state.is_none();
        let (nth, devices, blind_nth) = {
            let mut seen = self.seen.lock().unwrap();
            seen.frames += u32::from(!blind);
            seen.blind += u32::from(blind);
            seen.devices += u32::from(is_new);
            (seen.frames, seen.devices, seen.blind)
        };
        FRAMES.fetch_add(1, Ordering::Relaxed);
        ctx.request_repaint();
        let RawWindowHandle::Win32(window) = frame.window_handle().unwrap().as_raw() else {
            panic!("not a window of Windows");
        };
        let window = window.hwnd.get() as HWND;
        let fails = match blind {
            true => (self.fails_blind)(blind_nth),
            false => (self.fails)(nth),
        };
        let now = (self.breaks)(nth, devices).filter(|_| !blind);
        let device = state.map(|state| state.device.clone());
        if self.twice && (self.fails)(nth + 1) {
            ctx.request_discard("made up");
        }
        self.textures(ctx, frame, now, fails);
        let builder = || ViewportBuilder::default().with_inner_size([90., 60.]);
        if self.beside {
            let seen = Arc::clone(&self.seen);
            let id = ViewportId::from_hash_of("beside");
            ctx.show_viewport_deferred(id, builder(), move |ctx, _| {
                egui::CentralPanel::default().show(ctx, |ui| ui.label("beside"));
                seen.lock().unwrap().beside += 1;
                // Windows lets a window that always wants to draw go first.
                ctx.request_repaint_after(BESIDE);
            });
            if fails {
                std::thread::sleep(BESIDE * 2);
            }
        }
        let mut keyboard = [false; 2];
        let side = |ctx: &Context| ctx.fonts(|fonts| fonts.max_texture_side());
        self.seen.lock().unwrap().sides[0].push(side(ctx));
        if self.inside && (blind || !self.late) {
            let id = ViewportId::from_hash_of("inside");
            ctx.show_viewport_immediate(id, builder().with_title("inside"), |ctx, _| {
                self.seen.lock().unwrap().sides[1].push(side(ctx));
                egui::CentralPanel::default().show(ctx, |ui| {
                    ui.label("inside");
                    assert!(!fails, "made up, inside");
                    spoil(ui, now, &device);
                    keyboard[1] = self.field(ui, nth);
                });
            });
        }
        let places = egui::CentralPanel::default().show(ctx, |ui| {
            // These letters are in the atlas since the first frame.
            let letters = ui.label("Letters");
            // Letters that no frame had before change the atlas.
            let other = char::from_u32(0x100 + nth % 0x80).unwrap();
            ui.label(format!("{nth} {other}"));
            let picture = self.picture.as_ref().map(|picture| {
                let size = egui::vec2(40., 40.);
                ui.image((picture.id(), size)).rect
            });
            assert!(!fails, "made up");
            // Both windows refuse the textures, or the other one takes them.
            if !self.inside || now == Some(Break::Error) {
                spoil(ui, now, &device);
            }
            keyboard[0] = self.field(ui, nth);
            self.talk(ctx, window, nth, letters.id);
            [picture.unwrap_or(Rect::NOTHING), letters.rect]
        });
        ctx.input(|input| {
            for event in &input.events {
                if let egui::Event::Screenshot { image, .. } = event {
                    let look = (Arc::clone(image), input.pixels_per_point, places.inner);
                    self.seen.lock().unwrap().look = Some(look);
                }
            }
        });
        if blind {
            self.leave(ctx, window);
        } else if let Some((width, height)) = self.sizes.pop() {
            let flags = SWP_NOZORDER | SWP_NOACTIVATE;
            unsafe { SetWindowPos(window, ptr::null_mut(), 5, 5, width, height, flags) };
        } else if nth == self.last - 4 {
            ctx.send_viewport_cmd(ViewportCommand::Screenshot(Default::default()));
        } else if nth > self.last {
            let mut seen = self.seen.lock().unwrap();
            seen.kept = self.picture.is_some();
            seen.keyboard = keyboard;
            seen.text.clone_from(&self.text);
            seen.ended = true;
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
    }

    fn on_exit(&mut self) {
        self.seen.lock().unwrap().left = true;
    }

    fn raw_input_hook(&mut self, _ctx: &Context, input: &mut egui::RawInput) {
        if std::mem::take(&mut self.types) {
            input.events.push(egui::Event::Text("x".to_owned()));
        }
    }

    fn frame_failed(&mut self, _ctx: &Context, in_a_row: u32) -> bool {
        self.types = true;
        let mut seen = self.seen.lock().unwrap();
        seen.failed.push(in_a_row);
        let beside = seen.beside;
        seen.between.push(beside);
        in_a_row <= self.patience
    }
}

/// Lets the graphics fail in the window of this part.
fn spoil(ui: &Ui, how: Option<Break>, device: &Option<wgpu::Device>) {
    struct Spoil {
        how: Break,
        device: wgpu::Device,
    }

    impl egui_wgpu::CallbackTrait for Spoil {
        fn prepare(
            &self,
            device: &wgpu::Device,
            _queue: &wgpu::Queue,
            _screen: &ScreenDescriptor,
            _encoder: &mut wgpu::CommandEncoder,
            _resources: &mut CallbackResources,
        ) -> Vec<wgpu::CommandBuffer> {
            if matches!(self.how, Break::Error | Break::ErrorInside) {
                let _ = device.create_buffer(&wgpu::BufferDescriptor {
                    label: None,
                    size: device.limits().max_buffer_size + 4,
                    usage: wgpu::BufferUsages::VERTEX,
                    mapped_at_creation: false,
                });
            }
            Vec::new()
        }

        fn paint(
            &self,
            _info: egui::PaintCallbackInfo,
            _pass: &mut wgpu::RenderPass<'static>,
            _resources: &CallbackResources,
        ) {
            assert!(self.how != Break::Panic, "made up, graphics");
            if self.how == Break::LoseLate {
                self.device.destroy();
            }
        }
    }

    if let Some(how) = how.filter(|how| *how != Break::Lose)
        && let Some(device) = device.clone()
    {
        let place = Rect::from_min_size(ui.max_rect().min, egui::vec2(9., 9.));
        let callback = egui_wgpu::Callback::new_paint_callback(place, Spoil { how, device });
        ui.painter().add(callback);
    }
}

/// egui itself panics twice while it begins to draw this window.
struct Begins {
    window: ViewportId,
    passes: u32,
}

impl egui::Plugin for Begins {
    fn debug_name(&self) -> &'static str {
        "begins"
    }

    fn on_begin_pass(&mut self, ctx: &Context) {
        if ctx.viewport_id() == self.window {
            self.passes += 1;
            assert!(!matches!(self.passes, 5 | 6), "made up, begins");
        }
    }
}

/// How many pixels of a place have a color.
fn count(image: &ColorImage, scale: f32, place: Rect, is: impl Fn([u8; 4]) -> bool) -> usize {
    let part = image.region(&place, Some(scale));
    part.pixels.iter().filter(|it| is(it.to_array())).count()
}

/// The picture and the letters are there.
fn check_look(seen: &Seen) {
    let (image, scale, [picture, letters]) = seen.look.as_ref().expect("a screenshot");
    let all = count(image, *scale, *picture, |_| true);
    let red = count(image, *scale, *picture, |[r, _, b, _]| r > 200 && b < 60);
    let blue = count(image, *scale, *picture, |[r, _, b, _]| b > 200 && r < 60);
    assert!(red * 3 > all && blue * 3 > all, "{red}, {blue} of {all}");
    let ground = image.pixels[0].to_array();
    let ink = count(image, *scale, *letters, |it| it[0].abs_diff(ground[0]) > 60);
    assert!(ink > 40, "{ink} pixels of letters");
}

fn run(app: App) -> eframe::Result {
    run_with(app, Default::default(), None)
}

fn run_with(app: App, wgpu_options: WgpuConfiguration, begins: Option<Begins>) -> eframe::Result {
    WINDOWS.fetch_add(1, Ordering::Relaxed);
    let seen = Arc::clone(&app.seen);
    let options = eframe::NativeOptions {
        wgpu_options,
        on_graphics_error: Some(Arc::new(move |_| seen.lock().unwrap().errors += 1)),
        renderer: eframe::Renderer::Wgpu,
        persist_window: false,
        viewport: ViewportBuilder::default().with_inner_size([320., 200.]),
        event_loop_builder: Some(Box::new(|builder| {
            use winit::platform::windows::EventLoopBuilderExtWindows;
            builder.with_any_thread(true);
        })),
        ..Default::default()
    };
    let start = move |context: &eframe::CreationContext<'_>| {
        if let Some(begins) = begins {
            context.egui_ctx.add_plugin(begins);
        }
        Ok(Box::new(app) as Box<dyn eframe::App>)
    };
    eframe::run_native("test", options, Box::new(start))
}

/// The driver isn't ready for some devices.
fn slow_driver(refuses: fn(u32) -> bool) -> WgpuConfiguration {
    let mut wgpu = WgpuConfiguration::default();
    let WgpuSetup::CreateNew(setup) = &mut wgpu.wgpu_setup else {
        unreachable!();
    };
    let asked = AtomicU32::new(0);
    setup.native_adapter_selector = Some(Arc::new(move |adapters, surface| {
        if refuses(asked.fetch_add(1, Ordering::Relaxed)) {
            return Err("made up".to_owned());
        }
        let fits = |adapter: &&wgpu::Adapter| {
            surface.is_none_or(|surface| adapter.is_surface_supported(surface))
        };
        let found = adapters.iter().find(fits);
        found.cloned().ok_or_else(|| "none".to_owned())
    }));
    wgpu
}

/// While the main window gets its next device, something else takes the window
/// inside. Windows then refuses that one another surface.
fn thief() -> WgpuConfiguration {
    let mut wgpu = WgpuConfiguration::default();
    let WgpuSetup::CreateNew(setup) = &mut wgpu.wgpu_setup else {
        unreachable!();
    };
    let stolen = Mutex::new((0, None));
    setup.native_adapter_selector = Some(Arc::new(move |adapters, surface| {
        let mut stolen = stolen.lock().unwrap();
        stolen.0 += 1;
        if stolen.0 == 2 {
            stolen.1 = Some(steal());
        }
        let fits = |adapter: &&wgpu::Adapter| {
            surface.is_none_or(|surface| adapter.is_surface_supported(surface))
        };
        let found = adapters.iter().find(fits);
        found.cloned().ok_or_else(|| "none".to_owned())
    }));
    wgpu
}

fn steal() -> (wgpu::Surface<'static>, wgpu::Device, wgpu::Queue) {
    // DirectX lets go of the window a moment later.
    std::thread::sleep(Duration::from_millis(500));
    let title: Vec<u16> = "inside\0".encode_utf16().collect();
    let window = unsafe { FindWindowW(ptr::null(), title.as_ptr()) };
    let window = Win32WindowHandle::new(NonZeroIsize::new(window as isize).unwrap());
    let target = wgpu::SurfaceTargetUnsafe::RawHandle {
        raw_display_handle: WindowsDisplayHandle::new().into(),
        raw_window_handle: window.into(),
    };
    let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor::from_env_or_default());
    let surface = unsafe { instance.create_surface_unsafe(target) }.unwrap();
    let asked = wgpu::RequestAdapterOptions {
        compatible_surface: Some(&surface),
        ..Default::default()
    };
    let adapter = pollster::block_on(instance.request_adapter(&asked)).unwrap();
    let made = pollster::block_on(adapter.request_device(&Default::default()));
    let (device, queue) = made.unwrap();
    let size = surface.get_default_config(&adapter, 90, 60).unwrap();
    surface.configure(&device, &size);
    (surface, device, queue)
}

/// Panics that belong to the test say nothing. A window that hangs ends it.
fn watch_over_the_test() {
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        let place = panic.location().map_or("", |place| place.file());
        if place.contains("accesskit") {
            OF_THE_READER.fetch_add(1, Ordering::Relaxed);
        } else if !panic.payload_as_str().unwrap_or("").starts_with("made up") {
            hook(panic);
        }
    }));
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(240));
        let (window, frame) = (&WINDOWS, &FRAMES);
        eprintln!("The test hangs in window {window:?}, frame {frame:?}");
        std::process::exit(3);
    });
}

/// One test, because a program has only one event loop.
#[test]
fn a_window_outlives_failed_frames_and_graphics() {
    let name: Vec<u16> = "togle-window-test\0".encode_utf16().collect();
    let all = 0x1000_0000; // GENERIC_ALL
    let desktop = unsafe {
        let (device, mode, rights) = (ptr::null(), ptr::null(), ptr::null());
        CreateDesktopW(name.as_ptr(), device, mode, 0, all, rights)
    };
    assert!(!desktop.is_null() && unsafe { SetThreadDesktop(desktop) } != 0);
    watch_over_the_test();

    // A failed frame takes neither the window nor the keyboard.
    for inside in [false, true] {
        let seen = Arc::default();
        run(App {
            inside,
            fails: |nth| matches!(nth, 5 | 6 | 9),
            ..App::new(&seen)
        })
        .unwrap();
        let seen = seen.lock().unwrap();
        assert_eq!(seen.failed, [1, 2, 1], "inside: {inside}");
        assert!(seen.kept && seen.ended);
        assert_eq!(seen.keyboard, [true, inside], "inside: {inside}");
        // The letter after the first failure went with the second one.
        assert_eq!(seen.text, "xx", "inside: {inside}");
    }

    // A frame can fail after a pass that already made the letters and images.
    for inside in [false, true] {
        let seen = Arc::default();
        run(App {
            inside,
            fails: |nth| nth == 2,
            twice: true,
            ..App::new(&seen)
        })
        .unwrap();
        let seen = seen.lock().unwrap();
        assert_eq!(seen.failed, [1], "inside: {inside}");
        assert!(seen.ended);
        check_look(&seen);
    }

    // egui can panic before it asks the app to draw.
    for inside in [false, true] {
        let window = match inside {
            true => ViewportId::from_hash_of("inside"),
            false => ViewportId::ROOT,
        };
        let seen = Arc::default();
        let app = App {
            inside,
            ..App::new(&seen)
        };
        let begins = Begins { window, passes: 0 };
        run_with(app, Default::default(), Some(begins)).unwrap();
        let seen = seen.lock().unwrap();
        assert_eq!(seen.failed, [1, 2], "inside: {inside}");
        assert!(seen.ended);
    }

    let seen = Arc::default();
    let sizes = vec![(320, 200), (30_000, 400), (400, 30_000), (9_000, 900)];
    run(App {
        sizes,
        ..App::new(&seen)
    })
    .unwrap();
    assert!(seen.lock().unwrap().ended && seen.lock().unwrap().failed.is_empty());

    // The window hears of the larger scale when it already has its new size.
    let (width, height) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
    let seen = Arc::default();
    run(App {
        sizes: vec![(width * 6 / 10, height * 4 / 10)],
        grows: true,
        ..App::new(&seen)
    })
    .unwrap();
    let widths = seen.lock().unwrap().widths.clone();
    assert!((widths[0] * 3 / 2).abs_diff(widths[1]) < 4, "{widths:?}");

    // The window goes on without a screen reader that it can't talk to.
    let seen = Arc::default();
    run(App {
        reader: true,
        ..App::new(&seen)
    })
    .unwrap();
    assert!(seen.lock().unwrap().ended && seen.lock().unwrap().failed.is_empty());
    assert_eq!(OF_THE_READER.load(Ordering::Relaxed), 1);
    assert_eq!(seen.lock().unwrap().keyboard, [true, false]);

    for inside in [false, true] {
        let broken = |breaks, options| {
            let seen = Arc::default();
            let app = App {
                inside,
                breaks,
                ..App::new(&seen)
            };
            run_with(app, options, None).unwrap();
            let seen = std::mem::take(&mut *seen.lock().unwrap());
            assert!(seen.ended);
            check_look(&seen);
            seen
        };
        // Some errors cost some pictures, and no texture.
        let seen = broken(
            |nth, _| matches!(nth, 8..=10).then_some(Break::Error),
            Default::default(),
        );
        assert!(seen.failed.is_empty() && seen.errors >= 3);
        assert_eq!(seen.devices, 0);
        // Many in a row cost the device.
        let seen = broken(
            |nth, devices| (nth >= 8 && devices == 0).then_some(Break::Error),
            Default::default(),
        );
        assert!(seen.failed.is_empty() && seen.errors >= 10);
        assert_eq!(seen.devices, 1);
        // The surface gives out a picture again after a panic.
        let seen = broken(
            |nth, _| (nth == 8).then_some(Break::Panic),
            Default::default(),
        );
        assert_eq!((seen.failed, seen.errors, seen.devices), (vec![1], 0, 0));
        // The device is lost, before a picture and in the middle of one.
        let seen = broken(
            |nth, _| match nth {
                8 => Some(Break::Lose),
                14 => Some(Break::LoseLate),
                _ => None,
            },
            slow_driver(|nth| matches!(nth, 1 | 2)),
        );
        assert!(seen.failed.is_empty(), "{:?}", seen.failed);
        assert_eq!(seen.devices, 2);
    }

    // The device is lost while the window is larger than it can draw.
    let seen = Arc::default();
    let mut sizes = vec![(30_000, 400); 12];
    sizes.insert(0, (320, 200));
    run(App {
        sizes,
        breaks: |nth, _| (nth == 8).then_some(Break::Lose),
        ..App::new(&seen)
    })
    .unwrap();
    {
        let seen = seen.lock().unwrap();
        assert!(seen.ended && seen.failed.is_empty());
        assert_eq!((seen.devices, seen.errors), (1, 0));
        check_look(&seen);
    }

    // Without a device the app still hears of its own failures, good frames
    // end a row of them, and someone can close the window.
    let seen = Arc::default();
    let app = App {
        closes: true,
        fails_blind: |nth| matches!(nth, 1..=3 | 5),
        breaks: |nth, _| (nth == 8).then_some(Break::Lose),
        ..App::new(&seen)
    };
    run_with(app, slow_driver(|nth| nth > 0), None).unwrap();
    {
        let seen = seen.lock().unwrap();
        assert_eq!((seen.frames, seen.presses), (8, 2));
        assert_eq!(seen.failed, [1, 2, 3, 1]);
        assert!(seen.left && !seen.ended);
    }

    // A window that opens meanwhile leaves the letters as they are.
    let seen = Arc::default();
    let app = App {
        inside: true,
        late: true,
        breaks: |nth, _| (nth == 8).then_some(Break::Lose),
        ..App::new(&seen)
    };
    run_with(app, slow_driver(|nth| matches!(nth, 1 | 2)), None).unwrap();
    {
        let seen = seen.lock().unwrap();
        assert!(seen.ended && seen.failed.is_empty());
        let [main, inside] = &seen.sides;
        assert!(!inside.is_empty() && inside.iter().chain(main).all(|side| *side == main[0]));
        check_look(&seen);
    }

    // The window inside gets no surface on the new device. The main one goes on.
    let seen = Arc::default();
    let app = App {
        inside: true,
        breaks: |nth, _| (nth == 8).then_some(Break::Lose),
        ..App::new(&seen)
    };
    run_with(app, thief(), None).unwrap();
    {
        let seen = seen.lock().unwrap();
        assert!(seen.ended);
        assert_eq!(seen.devices, 2);
        check_look(&seen);
    }

    // Errors that stay in the window inside cost it its picture, and the main
    // window goes on.
    let seen = Arc::default();
    run(App {
        inside: true,
        breaks: |nth, _| (nth >= 8).then_some(Break::ErrorInside),
        last: 60,
        ..App::new(&seen)
    })
    .unwrap();
    {
        let seen = seen.lock().unwrap();
        assert!(seen.ended && seen.failed.is_empty());
        assert_eq!((seen.devices, seen.errors), (1, 20));
        check_look(&seen);
    }

    // New devices that don't help either end the window with an error.
    let seen = Arc::default();
    let ended = run(App {
        breaks: |nth, _| (nth >= 8).then_some(Break::Error),
        last: 1000,
        ..App::new(&seen)
    });
    assert!(matches!(ended, Err(eframe::Error::GraphicsFailed)));
    assert_eq!(seen.lock().unwrap().devices, 3);

    // An app that gives up ends with the first message, as before. The good
    // frames of a window beside it change nothing.
    let seen = Arc::default();
    let ended = catch_unwind(AssertUnwindSafe(|| {
        run(App {
            fails: |nth| nth > 5,
            beside: true,
            ..App::new(&seen)
        })
    }));
    let words = ended.unwrap_err();
    assert_eq!(words.downcast_ref::<&str>(), Some(&"made up"));
    let seen = seen.lock().unwrap();
    assert_eq!(seen.failed, [1, 2, 3, 4, 5]);
    let drew = |pair: &[u32]| pair[0] < pair[1];
    assert!(seen.between.windows(2).all(drew), "{:?}", seen.between);
}
