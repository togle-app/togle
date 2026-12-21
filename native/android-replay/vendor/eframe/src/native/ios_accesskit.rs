use accesskit_ios::SubclassingAdapter;
use accesskit_uikit_schema::{ActionHandler, ActivationHandler, DeactivationHandler, TreeUpdate};
use egui_winit::accesskit_winit::{Event, WindowEvent};
use raw_window_handle::{HasWindowHandle as _, RawWindowHandle};
use winit::event_loop::EventLoopProxy;
use winit::window::{Window, WindowId};

use super::winit_integration::UserEvent;

#[path = "ios_accesskit_schema.rs"]
mod schema;

#[derive(Clone)]
struct EventHandler {
    window_id: WindowId,
    proxy: EventLoopProxy<UserEvent>,
}

impl EventHandler {
    fn send(&self, window_event: WindowEvent) {
        let _ = self.proxy.send_event(
            Event {
                window_id: self.window_id,
                window_event,
            }
            .into(),
        );
    }
}

impl ActivationHandler for EventHandler {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        self.send(WindowEvent::InitialTreeRequested);
        None
    }
}

impl ActionHandler for EventHandler {
    fn do_action(&mut self, request: accesskit_uikit_schema::ActionRequest) {
        if let Some(request) = schema::action_request(request) {
            self.send(WindowEvent::ActionRequested(request));
        }
    }
}

impl DeactivationHandler for EventHandler {
    fn deactivate_accessibility(&mut self) {
        self.send(WindowEvent::AccessibilityDeactivated);
    }
}

pub(super) struct Adapter(SubclassingAdapter);

impl Adapter {
    #[allow(unsafe_code)]
    pub(super) fn install(window: &Window, proxy: EventLoopProxy<UserEvent>) -> Option<Self> {
        let Ok(handle) = window.window_handle() else {
            log::warn!("The iOS window has no handle for VoiceOver");
            return None;
        };
        let RawWindowHandle::UiKit(handle) = handle.as_raw() else {
            log::warn!("VoiceOver requires a UIKit window");
            return None;
        };
        let handler = EventHandler {
            window_id: window.id(),
            proxy,
        };
        // Winit owns the UIView and this setup is called on the UIKit main thread
        // before the new window is painted. The adapter is dropped with its viewport.
        let adapter = unsafe {
            SubclassingAdapter::new(
                handle.ui_view.as_ptr(),
                handler.clone(),
                handler.clone(),
                handler,
            )
        };
        Some(Self(adapter))
    }
}

pub(super) fn update(
    adapter: Option<&Adapter>,
    mut output: egui::PlatformOutput,
) -> egui::PlatformOutput {
    if let (Some(adapter), Some(update)) = (adapter, output.accesskit_update.take())
        && let Some(events) = adapter.0.update_if_active(|| schema::tree_update(update))
    {
        events.raise();
    }
    output
}
