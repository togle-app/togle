//! Note that this file contains code very similar to [`super::glow_integration`].
//! When making changes to one you often also want to apply it to the other.
//!
//! This is also very complex code, and not very pretty.
//! There is a bunch of improvements we could do,
//! like removing a bunch of `unwraps`.

use std::{
    cell::RefCell,
    num::NonZeroU32,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use egui_winit::ActionRequested;
use parking_lot::Mutex;
use raw_window_handle::{HasDisplayHandle as _, HasWindowHandle as _};
use winit::{
    event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy},
    window::{Window, WindowId},
};

use ahash::HashMap;
use egui::{
    DeferredViewportUiCallback, FullOutput, ImmediateViewport, OrderedViewportIdMap,
    ViewportBuilder, ViewportClass, ViewportId, ViewportIdPair, ViewportIdSet, ViewportInfo,
    ViewportOutput,
};
#[cfg(feature = "accesskit")]
use egui_winit::accesskit_winit;
use winit_integration::UserEvent;

use crate::{
    App, AppCreator, CreationContext, NativeOptions, Result, Storage,
    native::{epi_integration::EpiIntegration, winit_integration::EventResult},
};

#[cfg(all(target_os = "ios", feature = "accesskit"))]
use super::ios_accesskit;
use super::{
    epi_integration, event_loop_context,
    lost_device::{Graphics, Renewal},
    painter::Painter,
    shown::{Picture, Sight, Step},
    triangles::Triangles,
    winit_integration,
    winit_integration::{WinitApp, nobody_sees},
};

// ----------------------------------------------------------------------------
// Types:

pub struct WgpuWinitApp<'app> {
    repaint_proxy: Arc<Mutex<EventLoopProxy<UserEvent>>>,
    app_name: String,
    native_options: NativeOptions,

    /// Set at initialization, then taken and set to `None` in `init_run_state`.
    app_creator: Option<AppCreator<'app>>,

    /// Set when we are actually up and running.
    running: Option<WgpuWinitRunning<'app>>,
}

/// Togle: how long the app waits between two frames while there is no graphics device.
const BLIND_PAUSE: Duration = Duration::from_millis(200);

/// State that is initialized when the application is first starts running via
/// a Resumed event. On Android this ensures that any graphics state is only
/// initialized once the application has an associated `SurfaceView`.
struct WgpuWinitRunning<'app> {
    integration: EpiIntegration,

    /// The users application.
    app: Box<dyn 'app + App>,

    /// Togle: how many frames of a window panicked since its last good one.
    failed_frames: HashMap<WindowId, u32>,

    /// Togle: the last frame changed nothing on the screen.
    still: bool,

    /// Togle: when a window last ran without a graphics device.
    blind_frames: HashMap<WindowId, Instant>,

    /// Togle: what a new painter needs after the graphics device was lost.
    painter_setup: PainterSetup,

    /// Wrapped in an `Rc<RefCell<…>>` so it can be re-entrantly shared via a weak-pointer.
    shared: Rc<RefCell<SharedState>>,
}

/// Everything needed by the immediate viewport renderer.\
///
/// This is shared by all viewports.
///
/// Wrapped in an `Rc<RefCell<…>>` so it can be re-entrantly shared via a weak-pointer.
pub struct SharedState {
    egui_ctx: egui::Context,
    viewports: Viewports,
    painter: Painter,
    /// Togle: whether the painter can still draw, and the images for the next one.
    graphics: Graphics,
    /// Togle: the memory of the last pictures, for the next ones.
    triangles: Triangles,
    viewport_from_window: HashMap<WindowId, ViewportId>,
    focused_viewport: Option<ViewportId>,
    resized_viewport: Option<ViewportId>,
    #[cfg(all(target_os = "ios", feature = "accesskit"))]
    ios_accesskit_events: EventLoopProxy<UserEvent>,
}

pub type Viewports = egui::OrderedViewportIdMap<Viewport>;

/// Togle: makes each painter in the same way.
struct PainterSetup {
    configuration: egui_wgpu::WgpuConfiguration,
    transparent: bool,
    options: egui_wgpu::RendererOptions,
}

impl PainterSetup {
    fn new(options: &NativeOptions, configuration: egui_wgpu::WgpuConfiguration) -> Self {
        Self {
            configuration,
            transparent: options.viewport.transparent.unwrap_or(false),
            options: egui_wgpu::RendererOptions {
                msaa_samples: options.multisampling as _,
                depth_stencil_format: egui_wgpu::depth_format_from_bits(
                    options.depth_buffer,
                    options.stencil_buffer,
                ),
                dithering: options.dithering,
                ..Default::default()
            },
        }
    }

    /// The painter gets its device with its first window.
    fn painter(&self, egui_ctx: &egui::Context) -> Painter {
        pollster::block_on(Painter::new(
            egui_ctx.clone(),
            self.configuration.clone(),
            self.transparent,
            self.options,
        ))
    }
}

pub struct Viewport {
    ids: ViewportIdPair,
    class: ViewportClass,
    builder: ViewportBuilder,
    deferred_commands: Vec<egui::viewport::ViewportCommand>,
    info: ViewportInfo,

    /// Togle: the size of the window that the app knows. The window itself can be ahead.
    known_size: Option<winit::dpi::PhysicalSize<u32>>,

    actions_requested: Vec<ActionRequested>,

    /// `None` for sync viewports.
    viewport_ui_cb: Option<Arc<DeferredViewportUiCallback>>,

    #[cfg(all(target_os = "ios", feature = "accesskit"))]
    ios_accesskit: Option<ios_accesskit::Adapter>,

    /// Window surface state that's initialized when the app starts running via a Resumed event
    /// and on Android will also be destroyed if the application is paused.
    window: Option<Arc<Window>>,

    /// `window` and `egui_winit` are initialized together.
    egui_winit: Option<egui_winit::State>,
}

// ----------------------------------------------------------------------------

impl<'app> WgpuWinitApp<'app> {
    pub fn new(
        event_loop: &EventLoop<UserEvent>,
        app_name: &str,
        native_options: NativeOptions,
        app_creator: AppCreator<'app>,
    ) -> Self {
        profiling::function_scope!();

        #[cfg(feature = "__screenshot")]
        assert!(
            std::env::var("EFRAME_SCREENSHOT_TO").is_err(),
            "EFRAME_SCREENSHOT_TO not yet implemented for wgpu backend"
        );

        Self {
            repaint_proxy: Arc::new(Mutex::new(event_loop.create_proxy())),
            app_name: app_name.to_owned(),
            native_options,
            running: None,
            app_creator: Some(app_creator),
        }
    }

    /// Create a window for all viewports lacking one.
    fn initialized_all_windows(&mut self, event_loop: &ActiveEventLoop) {
        let Some(running) = &mut self.running else {
            return;
        };
        let mut shared = running.shared.borrow_mut();
        let SharedState {
            viewports,
            painter,
            graphics,
            viewport_from_window,
            #[cfg(all(target_os = "ios", feature = "accesskit"))]
            ios_accesskit_events,
            ..
        } = &mut *shared;

        for viewport in viewports.values_mut() {
            viewport.initialize_window(
                event_loop,
                &running.integration.egui_ctx,
                viewport_from_window,
                painter,
                graphics,
            );
            #[cfg(all(target_os = "ios", feature = "accesskit"))]
            viewport.install_ios_accesskit(ios_accesskit_events);
        }
    }

    #[cfg(target_os = "android")]
    fn recreate_window(&self, event_loop: &ActiveEventLoop, running: &WgpuWinitRunning<'app>) {
        let SharedState {
            egui_ctx,
            viewports,
            viewport_from_window,
            painter,
            graphics,
            ..
        } = &mut *running.shared.borrow_mut();

        let viewport = initialize_or_update_viewport(
            viewports,
            ViewportIdPair::ROOT,
            ViewportClass::Root,
            self.native_options.viewport.clone(),
            None,
            painter,
        );
        if viewport.window.is_some() {
            return;
        }
        viewport.initialize_window(
            event_loop,
            egui_ctx,
            viewport_from_window,
            painter,
            graphics,
        );
        // Android replaces both the window and its egui-winit state on resume.
        #[cfg(feature = "accesskit")]
        if let (Some(window), Some(state)) = (&viewport.window, &mut viewport.egui_winit) {
            let event_loop_proxy = self.repaint_proxy.lock().clone();
            state.init_accesskit(event_loop, window, event_loop_proxy);
        }
    }

    #[cfg(target_os = "android")]
    fn drop_window(&mut self) -> Result<(), egui_wgpu::WgpuError> {
        if let Some(running) = &mut self.running {
            let mut shared = running.shared.borrow_mut();
            shared.viewports.remove(&ViewportId::ROOT);
            pollster::block_on(shared.painter.set_window(ViewportId::ROOT, None))?;
        }
        Ok(())
    }

    fn init_run_state(
        &mut self,
        egui_ctx: egui::Context,
        event_loop: &ActiveEventLoop,
        storage: Option<Box<dyn Storage>>,
        window: Window,
        builder: ViewportBuilder,
    ) -> crate::Result<&mut WgpuWinitRunning<'app>> {
        profiling::function_scope!();
        let mut configuration = self.native_options.wgpu_options.clone();
        let on_error = self.native_options.on_graphics_error.clone();
        let mut graphics = Graphics::new(&mut configuration, on_error);
        let painter_setup = PainterSetup::new(&self.native_options, configuration);
        let mut painter = painter_setup.painter(&egui_ctx);

        let mut viewport_info = ViewportInfo::default();
        egui_winit::update_viewport_info(&mut viewport_info, &egui_ctx, &window, true);

        {
            // Tell egui right away about native_pixels_per_point etc,
            // so that the app knows about it during app creation:
            let pixels_per_point = egui_winit::pixels_per_point(&egui_ctx, &window);

            egui_ctx.input_mut(|i| {
                i.raw
                    .viewports
                    .insert(ViewportId::ROOT, viewport_info.clone());
                i.pixels_per_point = pixels_per_point;
            });
        }

        let window = Arc::new(window);

        {
            profiling::scope!("set_window");
            pollster::block_on(painter.set_window(ViewportId::ROOT, Some(window.clone())))?;
        }

        let wgpu_render_state = painter.render_state();
        if let Some(state) = &wgpu_render_state {
            graphics.watch(state);
        }

        let integration = EpiIntegration::new(
            egui_ctx.clone(),
            &window,
            &self.app_name,
            &self.native_options,
            storage,
            #[cfg(feature = "glow")]
            None,
            #[cfg(feature = "glow")]
            None,
            wgpu_render_state.clone(),
        );

        {
            let event_loop_proxy = self.repaint_proxy.clone();

            egui_ctx.set_request_repaint_callback(move |info| {
                log::trace!("request_repaint_callback: {info:?}");
                let when = Instant::now() + info.delay;
                let cumulative_pass_nr = info.current_cumulative_pass_nr;

                event_loop_proxy
                    .lock()
                    .send_event(UserEvent::RequestRepaint {
                        when,
                        cumulative_pass_nr,
                        viewport_id: info.viewport_id,
                    })
                    .ok();
            });
        }

        #[allow(unused_mut, clippy::allow_attributes)] // used for accesskit
        let mut egui_winit = egui_winit::State::new(
            egui_ctx.clone(),
            ViewportId::ROOT,
            event_loop,
            Some(window.scale_factor() as f32),
            event_loop.system_theme(),
            atlas_side(&painter),
        );

        #[cfg(all(not(target_os = "ios"), feature = "accesskit"))]
        {
            let event_loop_proxy = self.repaint_proxy.lock().clone();
            egui_winit.init_accesskit(event_loop, &window, event_loop_proxy);
        }
        #[cfg(all(target_os = "ios", feature = "accesskit"))]
        let ios_accesskit =
            ios_accesskit::Adapter::install(&window, self.repaint_proxy.lock().clone());

        let app_creator = std::mem::take(&mut self.app_creator)
            .expect("Single-use AppCreator has unexpectedly already been taken");
        let cc = CreationContext {
            egui_ctx: egui_ctx.clone(),
            integration_info: integration.frame.info().clone(),
            storage: integration.frame.storage(),
            #[cfg(feature = "glow")]
            gl: None,
            #[cfg(feature = "glow")]
            get_proc_address: None,
            wgpu_render_state,
            raw_display_handle: window.display_handle().map(|h| h.as_raw()),
            raw_window_handle: window.window_handle().map(|h| h.as_raw()),
        };
        let app = {
            profiling::scope!("user_app_creator");
            app_creator(&cc).map_err(crate::Error::AppCreation)?
        };

        let mut viewport_from_window = HashMap::default();
        viewport_from_window.insert(window.id(), ViewportId::ROOT);

        let mut viewports = Viewports::default();
        viewports.insert(
            ViewportId::ROOT,
            Viewport {
                ids: ViewportIdPair::ROOT,
                class: ViewportClass::Root,
                builder,
                deferred_commands: vec![],
                info: viewport_info,
                known_size: None,
                actions_requested: Default::default(),
                viewport_ui_cb: None,
                #[cfg(all(target_os = "ios", feature = "accesskit"))]
                ios_accesskit,
                window: Some(window),
                egui_winit: Some(egui_winit),
            },
        );

        let shared = Rc::new(RefCell::new(SharedState {
            egui_ctx,
            viewport_from_window,
            viewports,
            painter,
            graphics,
            triangles: Triangles::default(),
            focused_viewport: Some(ViewportId::ROOT),
            resized_viewport: None,
            #[cfg(all(target_os = "ios", feature = "accesskit"))]
            ios_accesskit_events: self.repaint_proxy.lock().clone(),
        }));

        {
            // Create a weak pointer so that we don't keep state alive for too long.
            let shared = Rc::downgrade(&shared);
            let beginning = integration.beginning;

            egui::Context::set_immediate_viewport_renderer(move |_egui_ctx, immediate_viewport| {
                if let Some(shared) = shared.upgrade() {
                    render_immediate_viewport(beginning, &shared, immediate_viewport);
                } else {
                    log::warn!("render_sync_callback called after window closed");
                }
            });
        }

        Ok(self.running.insert(WgpuWinitRunning {
            integration,
            app,
            failed_frames: HashMap::default(),
            still: false,
            blind_frames: HashMap::default(),
            painter_setup,
            shared,
        }))
    }
}

impl WinitApp for WgpuWinitApp<'_> {
    fn egui_ctx(&self) -> Option<&egui::Context> {
        self.running.as_ref().map(|r| &r.integration.egui_ctx)
    }

    fn window(&self, window_id: WindowId) -> Option<Arc<Window>> {
        self.running
            .as_ref()
            .and_then(|r| {
                let shared = r.shared.borrow();
                let id = shared.viewport_from_window.get(&window_id)?;
                shared.viewports.get(id).map(|v| v.window.clone())
            })
            .flatten()
    }

    fn window_id_from_viewport_id(&self, id: ViewportId) -> Option<WindowId> {
        Some(
            self.running
                .as_ref()?
                .shared
                .borrow()
                .viewports
                .get(&id)?
                .window
                .as_ref()?
                .id(),
        )
    }

    fn save(&mut self) {
        log::debug!("WinitApp::save called");
        if let Some(running) = self.running.as_mut() {
            running.save();
        }
    }

    fn save_and_destroy(&mut self) {
        if let Some(mut running) = self.running.take() {
            running.save_and_destroy();
        }
    }

    fn run_ui_and_paint(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
    ) -> Result<EventResult> {
        self.initialized_all_windows(event_loop);

        if let Some(running) = &mut self.running {
            running.run_ui_and_paint(window_id)
        } else {
            Ok(EventResult::Wait)
        }
    }

    fn stood_still(&mut self) -> bool {
        let running = self.running.as_mut();
        running.is_some_and(|running| std::mem::take(&mut running.still))
    }

    fn resumed(&mut self, event_loop: &ActiveEventLoop) -> crate::Result<EventResult> {
        log::debug!("Event::Resumed");

        let running = if let Some(running) = &self.running {
            #[cfg(target_os = "android")]
            self.recreate_window(event_loop, running);
            running
        } else {
            let storage = if let Some(file) = &self.native_options.persistence_path {
                epi_integration::create_storage_with_file(file)
            } else {
                epi_integration::create_storage(
                    self.native_options
                        .viewport
                        .app_id
                        .as_ref()
                        .unwrap_or(&self.app_name),
                )
            };
            let egui_ctx = winit_integration::create_egui_context(storage.as_deref());
            let (window, builder) = create_window(
                &egui_ctx,
                event_loop,
                storage.as_deref(),
                &mut self.native_options,
            )?;
            self.init_run_state(egui_ctx, event_loop, storage, window, builder)?
        };

        let viewport = &running.shared.borrow().viewports[&ViewportId::ROOT];
        if let Some(window) = &viewport.window {
            Ok(EventResult::RepaintNow(window.id()))
        } else {
            Ok(EventResult::Wait)
        }
    }

    fn suspended(&mut self, _: &ActiveEventLoop) -> crate::Result<EventResult> {
        #[cfg(target_os = "android")]
        self.drop_window()?;
        Ok(EventResult::Save)
    }

    fn device_event(
        &mut self,
        _: &ActiveEventLoop,
        _: winit::event::DeviceId,
        event: winit::event::DeviceEvent,
    ) -> crate::Result<EventResult> {
        if let winit::event::DeviceEvent::MouseMotion { delta } = event
            && let Some(running) = &mut self.running
        {
            let mut shared = running.shared.borrow_mut();
            if let Some(viewport) = shared
                .focused_viewport
                .and_then(|viewport| shared.viewports.get_mut(&viewport))
            {
                if let Some(egui_winit) = viewport.egui_winit.as_mut() {
                    egui_winit.on_mouse_motion(delta);
                }

                if let Some(window) = viewport.window.as_ref() {
                    return Ok(EventResult::RepaintNext(window.id()));
                }
            }
        }

        Ok(EventResult::Wait)
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        event: winit::event::WindowEvent,
    ) -> crate::Result<EventResult> {
        self.initialized_all_windows(event_loop);

        if let Some(running) = &mut self.running {
            Ok(running.on_window_event(window_id, &event))
        } else {
            // running is removed to get ready for exiting
            Ok(EventResult::Exit)
        }
    }

    #[cfg(feature = "accesskit")]
    fn on_accesskit_event(&mut self, event: accesskit_winit::Event) -> crate::Result<EventResult> {
        if let Some(running) = &mut self.running {
            let mut shared_lock = running.shared.borrow_mut();
            let SharedState {
                viewport_from_window,
                viewports,
                ..
            } = &mut *shared_lock;
            if let Some(viewport) = viewport_from_window
                .get(&event.window_id)
                .and_then(|id| viewports.get_mut(id))
                && let Some(egui_winit) = &mut viewport.egui_winit
            {
                return Ok(winit_integration::on_accesskit_window_event(
                    egui_winit,
                    event.window_id,
                    &event.window_event,
                ));
            }
        }

        Ok(EventResult::Wait)
    }
}

impl WgpuWinitRunning<'_> {
    /// Saves the application state
    fn save(&mut self) {
        let shared = self.shared.borrow();
        // This is done because of the "save on suspend" logic on Android. Once the application is suspended, there is no window associated to it.
        let window = if let Some(Viewport { window, .. }) = shared.viewports.get(&ViewportId::ROOT)
        {
            window.as_deref()
        } else {
            None
        };
        self.integration.save(self.app.as_mut(), window);
    }

    fn save_and_destroy(&mut self) {
        profiling::function_scope!();

        self.save();

        #[cfg(feature = "glow")]
        self.app.on_exit(None);

        #[cfg(not(feature = "glow"))]
        self.app.on_exit();
    }

    /// Togle: a frame that panics doesn't have to take the window with it. The app decides.
    fn run_ui_and_paint(&mut self, window_id: WindowId) -> Result<EventResult> {
        use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

        if self.lost_graphics()
            && let Some(device) = self.renew_graphics()?
            && let Some(frame) = self.pause_without_device(window_id)
        {
            return Ok(EventResult::RepaintAt(window_id, frame.min(device)));
        }
        let blind = self.lost_graphics();
        let panic = match catch_unwind(AssertUnwindSafe(|| self.frame(window_id))) {
            Ok(result) => {
                let mut shared = self.shared.borrow_mut();
                let id = shared.viewport_from_window.get(&window_id).copied();
                // A frame of another window says nothing about this one, and neither does a frame
                // that came to no picture, unless there is no device for one.
                if blind || id.is_some_and(|id| shared.graphics.take_drawn(id)) {
                    self.failed_frames.remove(&window_id);
                }
                if shared.graphics.take_again() && matches!(result, Ok(EventResult::Wait)) {
                    return Ok(EventResult::RepaintNext(window_id));
                }
                return result;
            }
            Err(panic) => panic,
        };
        let Some(textures) = self.integration.frame_panicked() else {
            resume_unwind(panic);
        };
        let lost = self.lost_graphics_in_a_panic();
        {
            let SharedState {
                painter, graphics, ..
            } = &mut *self.shared.borrow_mut();
            if graphics.panicked(textures) && !lost {
                // The surface can still hold its picture, and wgpu gives out no second one. The
                // next frame makes new surfaces.
                catch_unwind(AssertUnwindSafe(|| {
                    pollster::block_on(painter.set_window(ViewportId::ROOT, None)).ok();
                }))
                .ok();
            }
        }
        if lost && !blind {
            // The app did nothing wrong. The next frame gets a new device.
            return Ok(EventResult::RepaintNext(window_id));
        }
        let in_a_row = self.failed_frames.entry(window_id).or_default();
        *in_a_row += 1;
        if !self.app.frame_failed(&self.integration.egui_ctx, *in_a_row) {
            resume_unwind(panic);
        }
        Ok(EventResult::RepaintNext(window_id))
    }

    /// Togle: the app also runs while there is no device, but slowly and without a picture. So it
    /// hears when someone closes its window, and it can hide the window or ask about unsaved words
    /// as always. `Some` until its next frame.
    fn pause_without_device(&mut self, window_id: WindowId) -> Option<Instant> {
        let now = Instant::now();
        let last = self.blind_frames.get(&window_id);
        let next = last
            .map(|last| *last + BLIND_PAUSE)
            .filter(|next| now < *next);
        if next.is_none() {
            self.blind_frames.insert(window_id, now);
        }
        next
    }

    fn lost_graphics(&self) -> bool {
        self.shared.borrow().graphics.is_lost()
    }

    /// Togle: wgpu can say late that the device is gone, when the work before that is done.
    fn lost_graphics_in_a_panic(&self) -> bool {
        use std::panic::{AssertUnwindSafe, catch_unwind};

        let state = self.shared.borrow().painter.render_state();
        if !self.lost_graphics()
            && let Some(state) = state
        {
            catch_unwind(AssertUnwindSafe(|| {
                let done = egui_wgpu::wgpu::PollType::Wait {
                    submission_index: None,
                    timeout: Some(Duration::from_millis(200)),
                };
                state.device.poll(done).ok();
            }))
            .ok();
        }
        self.lost_graphics()
    }

    /// Togle: makes the painter and its device anew, and gives them the main window and every
    /// image.
    /// While there is nothing to draw with, this tells when to try again.
    fn renew_graphics(&mut self) -> Result<Option<Instant>> {
        use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

        // The app must not use the old one.
        self.integration.frame.wgpu_render_state = None;
        let mut shared = self.shared.borrow_mut();
        let SharedState {
            egui_ctx,
            viewports,
            painter,
            graphics,
            ..
        } = &mut *shared;
        let now = Instant::now();
        match graphics.may_renew(now) {
            Renewal::Now => {}
            Renewal::At(next) => return Ok(Some(next)),
            Renewal::Never => return Err(crate::Error::GraphicsFailed),
        }

        // Windows gives a window no second swap chain, so the old one goes first. A device that is
        // gone can refuse even that.
        let empty = |painter: &mut Painter| {
            let mut old = std::mem::replace(painter, self.painter_setup.painter(egui_ctx));
            catch_unwind(AssertUnwindSafe(move || {
                pollster::block_on(old.set_window(ViewportId::ROOT, None)).ok();
            }))
            .ok();
        };
        empty(painter);
        let made = catch_unwind(AssertUnwindSafe(|| {
            // The device has to suit the main window. The others get their surface before their
            // next picture, so their errors stay their own.
            let root = viewports.get(&ViewportId::ROOT);
            let window = root.and_then(|root| root.window.clone());
            window.map_or(Ok(()), |window| {
                pollster::block_on(painter.set_window(ViewportId::ROOT, Some(window)))
            })
        }));
        // The computer can also sleep during the attempt, so its beginning counts.
        let too_long = graphics.outage(now).is_too_long(now);
        let state = match (&made, painter.render_state()) {
            (Ok(Ok(())), Some(state)) if too_long || !graphics.is_poorer(&state) => state,
            _ if too_long => {
                return match made {
                    // No window is there, so nobody waits for this.
                    Ok(Ok(())) => Ok(Some(graphics.outage(now).next())),
                    Ok(Err(error)) => Err(error.into()),
                    Err(panic) => resume_unwind(panic),
                };
            }
            _ => {
                empty(painter);
                return Ok(Some(graphics.outage(now).next()));
            }
        };

        graphics.renew(egui_ctx, &state, Instant::now());
        self.integration.frame.wgpu_render_state = Some(state);
        if let Some(side) = atlas_side(painter) {
            for viewport in viewports.values_mut() {
                if let Some(egui_winit) = &mut viewport.egui_winit {
                    egui_winit.set_max_texture_side(side);
                }
            }
        }
        log::warn!("The graphics device was lost and made anew");
        Ok(None)
    }

    /// This is called both for the root viewport, and all deferred viewports
    fn frame(&mut self, window_id: WindowId) -> Result<EventResult> {
        profiling::function_scope!();

        let Some(viewport_id) = self
            .shared
            .borrow()
            .viewport_from_window
            .get(&window_id)
            .copied()
        else {
            return Ok(EventResult::Wait);
        };

        profiling::finish_frame!();

        let Self {
            app,
            integration,
            shared,
            still,
            ..
        } = self;

        let mut frame_timer = crate::stopwatch::Stopwatch::new();
        frame_timer.start();

        let (viewport_ui_cb, raw_input) = {
            profiling::scope!("Prepare");
            let mut shared_lock = shared.borrow_mut();

            let SharedState {
                viewports,
                painter,
                graphics,
                ..
            } = &mut *shared_lock;

            if viewport_id != ViewportId::ROOT {
                let Some(viewport) = viewports.get(&viewport_id) else {
                    return Ok(EventResult::Wait);
                };

                if viewport.viewport_ui_cb.is_none() {
                    // This will only happen if this is an immediate viewport.
                    // That means that the viewport cannot be rendered by itself and needs his parent to be rendered.
                    if let Some(viewport) = viewports.get(&viewport.ids.parent)
                        && let Some(window) = viewport.window.as_ref()
                    {
                        return Ok(EventResult::RepaintNext(window.id()));
                    }
                    return Ok(EventResult::Wait);
                }
            }

            let Some(viewport) = viewports.get_mut(&viewport_id) else {
                return Ok(EventResult::Wait);
            };

            let Viewport {
                viewport_ui_cb,
                window,
                egui_winit,
                info,
                known_size,
                ..
            } = viewport;

            let viewport_ui_cb = viewport_ui_cb.clone();

            let Some(window) = window else {
                return Ok(EventResult::Wait);
            };
            egui_winit::update_viewport_info(info, &integration.egui_ctx, window, false);
            remember_size(known_size, window.inner_size());

            if graphics.draws(viewport_id) {
                profiling::scope!("set_window");
                let made = graphics.guard(viewport_id, |_| {
                    pollster::block_on(painter.set_window(viewport_id, Some(window.clone())))
                });
                if let Err(err) = made {
                    // Togle: a new device may help.
                    log::error!("No surface for viewport_id={viewport_id:?}: {err}");
                    graphics.give_up(viewport_id);
                    return Ok(EventResult::RepaintNext(window_id));
                }
            }

            let Some(egui_winit) = egui_winit.as_mut() else {
                return Ok(EventResult::Wait);
            };
            let mut raw_input = egui_winit.take_egui_input(window);

            integration.pre_update();

            raw_input.time = Some(integration.beginning.elapsed().as_secs_f64());
            raw_input.viewports = viewports
                .iter()
                .map(|(id, viewport)| (*id, viewport.info.clone()))
                .collect();

            painter.handle_screenshots(&mut raw_input.events);

            (viewport_ui_cb, raw_input)
        };

        // ------------------------------------------------------------

        // Runs the update, which could call immediate viewports,
        // so make sure we hold no locks here!
        let full_output = integration.update(app.as_mut(), viewport_ui_cb.as_deref(), raw_input);

        // ------------------------------------------------------------

        let mut shared_mut = shared.borrow_mut();

        let SharedState {
            egui_ctx,
            viewports,
            painter,
            graphics,
            triangles,
            viewport_from_window,
            ..
        } = &mut *shared_mut;

        let FullOutput {
            platform_output,
            textures_delta,
            shapes,
            pixels_per_point,
            viewport_output,
        } = full_output;
        graphics.hand_out(textures_delta);

        remove_viewports_not_in(viewports, painter, viewport_from_window, &viewport_output);
        graphics.forget_closed(|id| viewports.contains_key(id));

        let Some(viewport) = viewports.get_mut(&viewport_id) else {
            return Ok(EventResult::Wait);
        };

        viewport.info.events.clear(); // they should have been processed

        let Viewport {
            window: Some(window),
            egui_winit: Some(egui_winit),
            ..
        } = viewport
        else {
            return Ok(EventResult::Wait);
        };

        #[cfg(all(target_os = "ios", feature = "accesskit"))]
        let platform_output =
            ios_accesskit::update(viewport.ios_accesskit.as_ref(), platform_output);
        tell_system(egui_winit, viewport_id, window, platform_output);

        let mut screenshot_commands = vec![];
        viewport.actions_requested.retain(|cmd| {
            if let ActionRequested::Screenshot(info) = cmd {
                screenshot_commands.push(info.clone());
                false
            } else {
                true
            }
        });
        let clear_color = app.clear_color(&egui_ctx.style().visuals);
        let sight = if !nobody_sees(window) {
            Sight::Seen
        } else if integration.has_painted() {
            Sight::Unseen
        } else {
            // The main window comes to the screen with its first picture.
            Sight::Hidden
        };
        let picture = Picture {
            shapes,
            pixels_per_point,
            options: egui_ctx.options(|options| options.tessellation_options),
            clear_color,
            size: window.inner_size().into(),
            made: Instant::now(),
        };
        let waited = show(
            painter,
            graphics,
            triangles,
            viewport_id,
            picture,
            sight,
            screenshot_commands,
        );
        *still = waited.is_none();
        let vsync_secs = waited.unwrap_or_default();

        for action in viewport.actions_requested.drain(..) {
            match action {
                ActionRequested::Screenshot { .. } => {
                    // already handled above
                }
                ActionRequested::Cut => {
                    egui_winit.egui_input_mut().events.push(egui::Event::Cut);
                }
                ActionRequested::Copy => {
                    egui_winit.egui_input_mut().events.push(egui::Event::Copy);
                }
                ActionRequested::Paste => {
                    if let Some(contents) = egui_winit.clipboard_text() {
                        let contents = contents.replace("\r\n", "\n");
                        if !contents.is_empty() {
                            egui_winit
                                .egui_input_mut()
                                .events
                                .push(egui::Event::Paste(contents));
                        }
                    }
                }
            }
        }

        integration.post_rendering(window);

        let active_viewports_ids: ViewportIdSet = viewport_output.keys().copied().collect();

        handle_viewport_output(
            &integration.egui_ctx,
            &viewport_output,
            viewports,
            painter,
            viewport_from_window,
        );

        // Prune dead viewports:
        viewports.retain(|id, _| active_viewports_ids.contains(id));
        viewport_from_window.retain(|_, id| active_viewports_ids.contains(id));
        painter.gc_viewports(&active_viewports_ids);
        triangles.retain(&active_viewports_ids);

        let window = viewport_from_window
            .get(&window_id)
            .and_then(|id| viewports.get(id))
            .and_then(|vp| vp.window.as_ref());

        integration.report_frame_time(frame_timer.total_time_sec() - vsync_secs); // don't count auto-save time as part of regular frame time

        integration.maybe_autosave(app.as_mut(), window.map(|w| w.as_ref()));

        if let Some(window) = window
            && window.is_minimized() == Some(true)
        {
            // On Mac, a minimized Window uses up all CPU:
            // https://github.com/emilk/egui/issues/325
            profiling::scope!("minimized_sleep");
            std::thread::sleep(Duration::from_millis(10));
        }

        if integration.should_close() {
            Ok(EventResult::CloseRequested)
        } else {
            Ok(EventResult::Wait)
        }
    }

    fn on_window_event(
        &mut self,
        window_id: WindowId,
        event: &winit::event::WindowEvent,
    ) -> EventResult {
        let Self {
            integration,
            shared,
            ..
        } = self;
        let mut shared = shared.borrow_mut();

        let viewport_id = shared.viewport_from_window.get(&window_id).copied();

        // On Windows, if a window is resized by the user, it should repaint synchronously, inside the
        // event handler. If this is not done, the compositor will assume that the window does not want
        // to redraw and continue ahead.
        //
        // In eframe's case, that causes the window to rapidly flicker, as it struggles to deliver
        // new frames to the compositor in time. The flickering is technically glutin or glow's fault, but we should be responding properly
        // to resizes anyway, as doing so avoids dropping frames.
        //
        // See: https://github.com/emilk/egui/issues/903
        let mut repaint_asap = false;

        // On MacOS the asap repaint is not enough. The drawn frames must be synchronized with
        // the CoreAnimation transactions driving the window resize process.
        //
        // Thus, Painter, responsible for wgpu surfaces and their resize, has to be notified of the
        // resize lifecycle, yet winit does not provide any events for that. To work around,
        // the last resized viewport is tracked until any next non-resize event is received.
        //
        // Accidental state change during the resize process due to an unexpected event fire
        // is ok, state will switch back upon next resize event.
        //
        // See: https://github.com/emilk/egui/issues/903
        if let Some(id) = viewport_id
            && shared.resized_viewport == viewport_id
        {
            shared.painter.on_window_resize_state_change(id, false);
            shared.resized_viewport = None;
        }

        match event {
            winit::event::WindowEvent::Focused(focused) => {
                let focused = if cfg!(target_os = "macos")
                    && let Some(viewport_id) = viewport_id
                    && let Some(viewport) = shared.viewports.get(&viewport_id)
                    && let Some(window) = &viewport.window
                {
                    // TODO(emilk): remove this work-around once we update winit
                    // https://github.com/rust-windowing/winit/issues/4371
                    // https://github.com/emilk/egui/issues/7588
                    window.has_focus()
                } else {
                    *focused
                };

                shared.focused_viewport = focused.then_some(viewport_id).flatten();
            }

            winit::event::WindowEvent::Resized(physical_size) => {
                // Resize with 0 width and height is used by winit to signal a minimize event on Windows.
                // See: https://github.com/rust-windowing/winit/issues/208
                // This solves an issue where the app would panic when minimizing on Windows.
                if let Some(id) = viewport_id
                    && let (Some(width), Some(height)) = (
                        NonZeroU32::new(physical_size.width),
                        NonZeroU32::new(physical_size.height),
                    )
                {
                    if shared.resized_viewport != viewport_id {
                        shared.resized_viewport = viewport_id;
                        shared.painter.on_window_resize_state_change(id, true);
                    }
                    if let Some(viewport) = shared.viewports.get_mut(&id) {
                        remember_size(&mut viewport.known_size, *physical_size);
                    }
                    // A new device takes the size of the window by itself.
                    if !shared.graphics.is_lost() {
                        shared.painter.on_window_resized(id, width, height);
                    }
                    repaint_asap = true;
                }
            }

            // Togle: a window keeps its size in points when it comes to a screen with a larger
            // scale. A wide one could then be much larger than that screen, and be enlarged
            // again each time it crosses over. It gets the size of the screen at most.
            #[cfg(target_os = "windows")]
            winit::event::WindowEvent::ScaleFactorChanged {
                scale_factor,
                inner_size_writer,
            } => {
                if let Some(viewport) = viewport_id.and_then(|id| shared.viewports.get(&id))
                    && let Some(window) = &viewport.window
                    && !window.is_maximized()
                    && window.fullscreen().is_none()
                    && let Some(before) = viewport.info.native_pixels_per_point
                    && let Some(screen) = window.current_monitor()
                    && let Some(size) = size_after_scaling(
                        window.inner_size(),
                        viewport.known_size,
                        scale_factor / f64::from(before),
                        screen.size(),
                    )
                {
                    inner_size_writer.clone().request_inner_size(size).ok();
                }
            }

            winit::event::WindowEvent::CloseRequested => {
                if viewport_id == Some(ViewportId::ROOT) && integration.should_close() {
                    log::debug!(
                        "Received WindowEvent::CloseRequested for main viewport - shutting down."
                    );
                    return EventResult::CloseRequested;
                }

                log::debug!("Received WindowEvent::CloseRequested for viewport {viewport_id:?}");

                if let Some(viewport_id) = viewport_id
                    && let Some(viewport) = shared.viewports.get_mut(&viewport_id)
                {
                    // Tell viewport it should close:
                    viewport.info.events.push(egui::ViewportEvent::Close);

                    // We may need to repaint both us and our parent to close the window,
                    // and perhaps twice (once to notice the close-event, once again to enforce it).
                    // `request_repaint_of` does a double-repaint though:
                    integration.egui_ctx.request_repaint_of(viewport_id);
                    integration.egui_ctx.request_repaint_of(viewport.ids.parent);
                }
            }

            _ => {}
        }

        let event_response = viewport_id
            .and_then(|viewport_id| {
                let viewport = shared.viewports.get_mut(&viewport_id)?;
                Some(integration.on_window_event(
                    viewport.window.as_deref()?,
                    viewport.egui_winit.as_mut()?,
                    event,
                ))
            })
            .unwrap_or_default();

        if integration.should_close() {
            EventResult::CloseRequested
        } else if event_response.repaint {
            if repaint_asap {
                EventResult::RepaintNow(window_id)
            } else {
                EventResult::RepaintNext(window_id)
            }
        } else {
            EventResult::Wait
        }
    }
}

impl Viewport {
    #[cfg(all(target_os = "ios", feature = "accesskit"))]
    fn install_ios_accesskit(&mut self, proxy: &EventLoopProxy<UserEvent>) {
        if self.ios_accesskit.is_none()
            && let Some(window) = &self.window
        {
            self.ios_accesskit = ios_accesskit::Adapter::install(window, proxy.clone());
        }
    }

    /// Create winit window, if needed.
    fn initialize_window(
        &mut self,
        event_loop: &ActiveEventLoop,
        egui_ctx: &egui::Context,
        windows_id: &mut HashMap<WindowId, ViewportId>,
        painter: &mut Painter,
        graphics: &Graphics,
    ) {
        if self.window.is_some() {
            return; // we already have one
        }

        profiling::function_scope!();

        let viewport_id = self.ids.this;

        match egui_winit::create_window(egui_ctx, event_loop, &self.builder) {
            Ok(window) => {
                windows_id.insert(window.id(), viewport_id);

                let window = Arc::new(window);

                // Togle: a new device comes to this window by itself.
                if !graphics.is_lost()
                    && let Err(err) =
                        pollster::block_on(painter.set_window(viewport_id, Some(window.clone())))
                {
                    log::error!("on set_window: viewport_id {viewport_id:?} {err}");
                }

                // Togle: another side than that of the main window would make the atlas of the
                // letters anew in each frame. Without a device, only egui knows it.
                let side = atlas_side(painter).unwrap_or_else(|| {
                    egui_ctx.input_for(ViewportId::ROOT, |input| input.max_texture_side)
                });
                self.egui_winit = Some(egui_winit::State::new(
                    egui_ctx.clone(),
                    viewport_id,
                    event_loop,
                    Some(window.scale_factor() as f32),
                    event_loop.system_theme(),
                    Some(side),
                ));

                egui_winit::update_viewport_info(&mut self.info, egui_ctx, &window, true);
                self.window = Some(window);
            }
            Err(err) => {
                log::error!("Failed to create window: {err}");
            }
        }
    }
}

fn create_window(
    egui_ctx: &egui::Context,
    event_loop: &ActiveEventLoop,
    storage: Option<&dyn Storage>,
    native_options: &mut NativeOptions,
) -> Result<(Window, ViewportBuilder), winit::error::OsError> {
    profiling::function_scope!();

    let window_settings = epi_integration::load_window_settings(storage);
    let viewport_builder = epi_integration::viewport_builder(
        egui_ctx.zoom_factor(),
        event_loop,
        native_options,
        window_settings,
    )
    .with_visible(false); // Start hidden until we render the first frame to fix white flash on startup (https://github.com/emilk/egui/pull/3631)

    let window = egui_winit::create_window(egui_ctx, event_loop, &viewport_builder)?;
    epi_integration::apply_window_settings(&window, window_settings);
    Ok((window, viewport_builder))
}

fn render_immediate_viewport(
    beginning: Instant,
    shared: &RefCell<SharedState>,
    immediate_viewport: ImmediateViewport<'_>,
) {
    profiling::function_scope!();

    let ImmediateViewport {
        ids,
        builder,
        mut viewport_ui_cb,
    } = immediate_viewport;

    let input = {
        let SharedState {
            egui_ctx,
            viewports,
            painter,
            graphics,
            viewport_from_window,
            #[cfg(all(target_os = "ios", feature = "accesskit"))]
            ios_accesskit_events,
            ..
        } = &mut *shared.borrow_mut();

        let viewport = initialize_or_update_viewport(
            viewports,
            ids,
            ViewportClass::Immediate,
            builder,
            None,
            painter,
        );
        if viewport.window.is_none() {
            event_loop_context::with_current_event_loop(|event_loop| {
                viewport.initialize_window(
                    event_loop,
                    egui_ctx,
                    viewport_from_window,
                    painter,
                    graphics,
                );
            });
        }
        #[cfg(all(target_os = "ios", feature = "accesskit"))]
        viewport.install_ios_accesskit(ios_accesskit_events);

        let (Some(window), Some(egui_winit)) = (&viewport.window, &mut viewport.egui_winit) else {
            return;
        };
        egui_winit::update_viewport_info(&mut viewport.info, egui_ctx, window, false);
        remember_size(&mut viewport.known_size, window.inner_size());

        let mut input = egui_winit.take_egui_input(window);
        input.viewports = viewports
            .iter()
            .map(|(id, viewport)| (*id, viewport.info.clone()))
            .collect();
        input.time = Some(beginning.elapsed().as_secs_f64());
        input
    };

    let egui_ctx = shared.borrow().egui_ctx.clone();

    // ------------------------------------------

    // Run the user code, which could re-entrantly call this function again (!).
    // Make sure no locks are held during this call.
    let egui::FullOutput {
        platform_output,
        textures_delta,
        shapes,
        pixels_per_point,
        viewport_output,
    } = epi_integration::run_passes(&egui_ctx, input, |ctx| {
        viewport_ui_cb(ctx);
    });

    // ------------------------------------------

    let mut shared_mut = shared.borrow_mut();
    let SharedState {
        viewports,
        painter,
        graphics,
        triangles,
        viewport_from_window,
        ..
    } = &mut *shared_mut;
    graphics.hand_out(textures_delta);

    let Some(viewport) = viewports.get_mut(&ids.this) else {
        return;
    };
    viewport.info.events.clear(); // they should have been processed
    let (Some(egui_winit), Some(window)) = (&mut viewport.egui_winit, &viewport.window) else {
        return;
    };

    if graphics.draws(ids.this) {
        profiling::scope!("set_window");
        let made = graphics.guard(ids.this, |_| {
            pollster::block_on(painter.set_window(ids.this, Some(window.clone())))
        });
        if let Err(err) = made {
            log::error!(
                "when rendering viewport_id={:?}, set_window Error {err}",
                ids.this
            );
            // Togle: a new device may help.
            graphics.give_up(ids.this);
        }
    }

    // Togle: a minimized window has no size, and a surface without one can't be drawn on.
    let size = window.inner_size();
    let sight = if size.width == 0 || size.height == 0 {
        Sight::Unseen
    } else if nobody_sees(window) {
        Sight::Hidden
    } else {
        Sight::Seen
    };
    let picture = Picture {
        shapes,
        pixels_per_point,
        options: egui_ctx.options(|options| options.tessellation_options),
        clear_color: [0.0; 4],
        size: size.into(),
        made: Instant::now(),
    };
    show(
        painter,
        graphics,
        triangles,
        ids.this,
        picture,
        sight,
        vec![],
    );

    #[cfg(all(target_os = "ios", feature = "accesskit"))]
    let platform_output = ios_accesskit::update(viewport.ios_accesskit.as_ref(), platform_output);
    tell_system(egui_winit, ids.this, window, platform_output);

    handle_viewport_output(
        &egui_ctx,
        &viewport_output,
        viewports,
        painter,
        viewport_from_window,
    );
}

/// Togle: tells the system what a frame asks for. A panic about what a screen reader sees leaves
/// its library in a state that it can't come back from, and a call of the system would then end
/// the program. A visible window can't get that part a second time, so it goes on without it.
fn tell_system(
    egui_winit: &mut egui_winit::State,
    id: ViewportId,
    window: &Window,
    output: egui::PlatformOutput,
) {
    use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

    // Only the main window has a reader.
    #[cfg(feature = "accesskit")]
    let is_read = id == ViewportId::ROOT && output.accesskit_update.is_some();
    #[cfg(not(feature = "accesskit"))]
    let is_read = false;

    let told = catch_unwind(AssertUnwindSafe(|| {
        egui_winit.handle_platform_output(window, output);
    }));
    let Err(panic) = told else { return };
    if !is_read {
        resume_unwind(panic);
    }
    let ctx = egui_winit.egui_ctx().clone();
    #[cfg(feature = "accesskit")]
    ctx.disable_accesskit();
    let mut next = egui_winit::State::new(ctx, id, window, None, None, None);
    next.set_allow_ime(egui_winit.allow_ime());
    // The scale, the theme and what the user did since.
    *next.egui_input_mut() = std::mem::take(egui_winit.egui_input_mut());
    let broken = std::mem::replace(egui_winit, next);
    catch_unwind(AssertUnwindSafe(|| drop(broken))).ok();
    log::error!("The window goes on without its part for screen readers");
}

/// Togle: a minimized window has no size and comes back with the one from before.
fn remember_size(
    known: &mut Option<winit::dpi::PhysicalSize<u32>>,
    size: winit::dpi::PhysicalSize<u32>,
) {
    if size.width > 0 && size.height > 0 {
        *known = Some(size);
    }
}

/// Togle: the size of a window on a screen with another scale, if that screen can't hold the
/// size that it would get. The news of the scale can come late, when the window already has its
/// new size. Its size `now` is then not the `known` one from before.
#[cfg(any(target_os = "windows", test))]
fn size_after_scaling(
    now: winit::dpi::PhysicalSize<u32>,
    known: Option<winit::dpi::PhysicalSize<u32>>,
    larger: f64,
    screen: winit::dpi::PhysicalSize<u32>,
) -> Option<winit::dpi::PhysicalSize<u32>> {
    let is_late = known.is_some_and(|known| known != now);
    let larger = if is_late { 1.0 } else { larger };
    let fits = |side: u32, most: u32| ((f64::from(side) * larger).round() as u32).min(most);
    let next = winit::dpi::PhysicalSize::new(
        fits(now.width, screen.width),
        fits(now.height, screen.height),
    );
    let known = larger > 0.0 && screen.width > 0 && screen.height > 0;
    let cut = next.width == screen.width || next.height == screen.height;
    (known && cut).then_some(next)
}

/// Togle: the letters keep their usual atlas on a graphics device with a higher limit.
fn atlas_side(painter: &Painter) -> Option<usize> {
    painter.max_texture_side().map(|side| side.min(8192))
}

/// Togle: brings the picture of a frame to the screen, unless its window shows the same one already.
/// Tells how long the screen took for it, and nothing when there is no new one.
fn show(
    painter: &mut Painter,
    graphics: &mut Graphics,
    triangles: &mut Triangles,
    id: ViewportId,
    mut picture: Picture,
    sight: Sight,
    screenshots: Vec<egui::UserData>,
) -> Option<f32> {
    if graphics.has_news() {
        painter.forget_shown();
    }
    let needed = !screenshots.is_empty() || painter.is_capturing();
    // Other systems can ask for a picture again that they lost, and nothing here would know.
    let kept = cfg!(target_os = "windows");
    let Step::Draw { lasts } = picture.step(painter.shown(id), sight, needed, kept) else {
        // The device can still have something to say about the picture that is there.
        graphics.paint(id, |_| Some(()));
        if graphics.has_drawn(id) {
            return None;
        }
        painter.set_shown(id, None);
        return Some(0.0);
    };

    painter.set_shown(id, None);
    let shapes = if lasts {
        picture.shapes.clone()
    } else {
        std::mem::take(&mut picture.shapes)
    };
    let made = triangles.make(&painter.context(), id, shapes, picture.pixels_per_point);
    let waited = graphics.paint(id, |textures| {
        if sight == Sight::Unseen {
            return update_textures(painter, textures).map(|()| 0.0);
        }
        painter.paint_and_update_textures(
            id,
            picture.pixels_per_point,
            picture.clear_color,
            &made,
            textures,
            screenshots,
        )
    });
    triangles.keep(id, made);
    if lasts && graphics.has_drawn(id) {
        painter.set_shown(id, Some(picture));
    }
    Some(waited)
}

/// Togle: takes what a frame changed about the textures, without a picture.
/// A window that nobody sees has no use for one, and waiting for its surface
/// would hold up the windows it opened.
fn update_textures(painter: &Painter, delta: &egui::TexturesDelta) -> Option<()> {
    let state = painter.render_state()?;
    let mut renderer = state.renderer.write();
    for (id, image) in &delta.set {
        renderer.update_texture(&state.device, &state.queue, *id, image);
    }
    for id in &delta.free {
        renderer.free_texture(id);
    }
    state.queue.submit([]);
    Some(())
}

pub(crate) fn remove_viewports_not_in(
    viewports: &mut Viewports,
    painter: &mut Painter,
    viewport_from_window: &mut HashMap<WindowId, ViewportId>,
    viewport_output: &OrderedViewportIdMap<ViewportOutput>,
) {
    let active_viewports_ids: ViewportIdSet = viewport_output.keys().copied().collect();

    // Prune dead viewports:
    viewports.retain(|id, _| active_viewports_ids.contains(id));
    viewport_from_window.retain(|_, id| active_viewports_ids.contains(id));
    painter.gc_viewports(&active_viewports_ids);
}

/// Add new viewports, and update existing ones:
fn handle_viewport_output(
    egui_ctx: &egui::Context,
    viewport_output: &OrderedViewportIdMap<ViewportOutput>,
    viewports: &mut Viewports,
    painter: &mut Painter,
    viewport_from_window: &mut HashMap<WindowId, ViewportId>,
) {
    for (
        viewport_id,
        ViewportOutput {
            parent,
            class,
            builder,
            viewport_ui_cb,
            mut commands,
            repaint_delay: _, // ignored - we listened to the repaint callback instead
        },
    ) in viewport_output.clone()
    {
        let ids = ViewportIdPair::from_self_and_parent(viewport_id, parent);

        let viewport =
            initialize_or_update_viewport(viewports, ids, class, builder, viewport_ui_cb, painter);

        if let Some(window) = viewport.window.as_ref() {
            let old_inner_size = window.inner_size();

            viewport.deferred_commands.append(&mut commands);

            egui_winit::process_viewport_commands(
                egui_ctx,
                &mut viewport.info,
                std::mem::take(&mut viewport.deferred_commands),
                window,
                &mut viewport.actions_requested,
            );

            // For Wayland : https://github.com/emilk/egui/issues/4196
            if cfg!(target_os = "linux") {
                let new_inner_size = window.inner_size();
                if new_inner_size != old_inner_size
                    && let (Some(width), Some(height)) = (
                        NonZeroU32::new(new_inner_size.width),
                        NonZeroU32::new(new_inner_size.height),
                    )
                {
                    painter.on_window_resized(viewport_id, width, height);
                }
            }
        }
    }

    remove_viewports_not_in(viewports, painter, viewport_from_window, viewport_output);
}

fn initialize_or_update_viewport<'a>(
    viewports: &'a mut Viewports,
    ids: ViewportIdPair,
    class: ViewportClass,
    mut builder: ViewportBuilder,
    viewport_ui_cb: Option<Arc<dyn Fn(&egui::Context) + Send + Sync>>,
    painter: &mut Painter,
) -> &'a mut Viewport {
    use std::collections::btree_map::Entry;

    profiling::function_scope!();

    if builder.icon.is_none() {
        // Inherit icon from parent
        builder.icon = viewports
            .get_mut(&ids.parent)
            .and_then(|vp| vp.builder.icon.clone());
    }

    match viewports.entry(ids.this) {
        Entry::Vacant(entry) => {
            // New viewport:
            log::debug!("Creating new viewport {:?} ({:?})", ids.this, builder.title);
            entry.insert(Viewport {
                ids,
                class,
                builder,
                deferred_commands: vec![],
                info: Default::default(),
                known_size: None,
                actions_requested: Vec::new(),
                viewport_ui_cb,
                #[cfg(all(target_os = "ios", feature = "accesskit"))]
                ios_accesskit: None,
                window: None,
                egui_winit: None,
            })
        }

        Entry::Occupied(mut entry) => {
            // Patch an existing viewport:
            let viewport = entry.get_mut();

            viewport.class = class;
            viewport.ids.parent = ids.parent;
            viewport.viewport_ui_cb = viewport_ui_cb;

            let (mut delta_commands, recreate) = viewport.builder.patch(builder);

            if recreate {
                log::debug!(
                    "Recreating window for viewport {:?} ({:?})",
                    ids.this,
                    viewport.builder.title
                );
                #[cfg(all(target_os = "ios", feature = "accesskit"))]
                {
                    viewport.ios_accesskit = None;
                }
                viewport.window = None;
                viewport.egui_winit = None;
                if let Err(err) = pollster::block_on(painter.set_window(viewport.ids.this, None)) {
                    log::error!(
                        "when rendering viewport_id={:?}, set_window Error {err}",
                        viewport.ids.this
                    );
                }
            }

            viewport.deferred_commands.append(&mut delta_commands);

            entry.into_mut()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::size_after_scaling;
    use winit::dpi::PhysicalSize;

    #[test]
    fn a_window_is_never_enlarged_beyond_the_screen_it_comes_to() {
        let large = PhysicalSize::new(2560, 1600);
        let after = |width, height, larger| {
            let now = PhysicalSize::new(width, height);
            size_after_scaling(now, Some(now), larger, large)
        };
        // An ordinary window keeps its size in points.
        assert_eq!(after(960, 820, 1.5), None);
        assert_eq!(after(2270, 1000, 1.5), Some(PhysicalSize::new(2560, 1500)));
        assert_eq!(after(5540, 640, 1.5), Some(PhysicalSize::new(2560, 960)));
        // The way back makes it smaller, so it can't grow with each crossing.
        assert_eq!(after(2560, 1500, 1.0 / 1.5), None);
        // Without a scale or a screen nothing is known.
        assert_eq!(after(5540, 640, 0.0), None);
        let none = PhysicalSize::new(0, 0);
        assert_eq!(size_after_scaling(large, None, 1.5, none), None);

        // Late news about a window that already has its new size.
        let late = |before, now| {
            let size = |(width, height)| PhysicalSize::new(width, height);
            size_after_scaling(size(now), Some(size(before)), 1.5, large)
        };
        assert_eq!(late((1600, 1000), (2400, 1500)), None);
        let cut = Some(PhysicalSize::new(2560, 1500));
        assert_eq!(late((2000, 1000), (3000, 1500)), cut);
    }
}
