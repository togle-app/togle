use eframe::egui;
use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained,
    runtime::{AnyObject, Sel},
    sel,
};
use objc2_app_kit::{NSMenu, NSMenuItem, NSStatusBar, NSStatusItem, NSVariableStatusItemLength};
use objc2_foundation::{NSObject, NSString, ns_string};
use std::cell::Cell;

/// Keep AppKit's real window buttons and resize border, with the workspace
/// painting behind them instead of a second row with the bundle name.
pub fn workspace_viewport(viewport: egui::ViewportBuilder) -> egui::ViewportBuilder {
    viewport
        .with_fullsize_content_view(true)
        .with_title_shown(false)
        .with_titlebar_shown(false)
        .with_titlebar_buttons_shown(true)
}

/// The compact toolbar centers the native buttons in a 40-point row.
/// AppKit owns their placement through resizing and full-screen transitions.
pub fn align_window_buttons(context: &eframe::CreationContext<'_>) {
    use eframe::wgpu::rwh::{HasWindowHandle, RawWindowHandle};
    use objc2_app_kit::{NSToolbar, NSView, NSWindowToolbarStyle};

    let Some(main) = MainThreadMarker::new() else {
        return;
    };
    let Ok(handle) = context.window_handle() else {
        return;
    };
    let RawWindowHandle::AppKit(raw) = handle.as_raw() else {
        return;
    };
    // SAFETY: The borrowed AppKit handle supplies an NSView for the
    // lifetime of the handle, and we're on the main thread.
    let view = unsafe { raw.ns_view.cast::<NSView>().as_ref() };
    if let Some(window) = view.window()
        && objc2::available!(macos = 11.0)
    {
        window.setToolbarStyle(NSWindowToolbarStyle::UnifiedCompact);
        window.setToolbar(Some(&NSToolbar::new(main)));
    }
}

const OPEN: u8 = 1;
const REVIEW: u8 = 2;
const QUICK: u8 = 4;

struct MenuState {
    actions: Cell<u8>,
    ctx: egui::Context,
}

define_class!(
    // SAFETY: NSObject is a valid subclass base and all AppKit access is on
    // the main thread. These selectors accept the menu item as their sender.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = MenuState]
    struct MenuTarget;

    impl MenuTarget {
        #[unsafe(method(togleOpen:))]
        fn open(&self, _sender: &AnyObject) {
            self.raise(OPEN);
        }

        #[unsafe(method(togleReview:))]
        fn review(&self, _sender: &AnyObject) {
            self.raise(REVIEW);
        }

        #[unsafe(method(togleQuickTask:))]
        fn quick_task(&self, _sender: &AnyObject) {
            self.raise(QUICK);
        }
    }
);

impl MenuTarget {
    fn raise(&self, action: u8) {
        let state = self.ivars();
        state.actions.set(state.actions.get() | action);
        state.ctx.request_repaint();
    }
}

pub struct DesktopMenu {
    bar: Retained<NSStatusBar>,
    item: Retained<NSStatusItem>,
    target: Retained<MenuTarget>,
    unread: usize,
}

impl DesktopMenu {
    pub fn new(ctx: egui::Context) -> Option<Self> {
        let main = MainThreadMarker::new()?;
        let state = MenuState {
            actions: Cell::new(0),
            ctx,
        };
        let allocation = MenuTarget::alloc(main).set_ivars(state);
        // SAFETY: The NSObject initializer runs exactly once for this allocation.
        let target: Retained<MenuTarget> = unsafe { msg_send![super(allocation), init] };
        let menu = NSMenu::new(main);
        for (title, selector) in [
            (ns_string!("Open Togle"), sel!(togleOpen:)),
            (ns_string!("Ask Geni"), sel!(togleReview:)),
            (ns_string!("Quick task"), sel!(togleQuickTask:)),
        ] {
            attach(&menu, &target, main, title, selector);
        }
        let bar = NSStatusBar::systemStatusBar();
        let item = bar.statusItemWithLength(NSVariableStatusItemLength);
        if let Some(button) = item.button(main) {
            button.setTitle(ns_string!("Togle"));
        }
        item.setMenu(Some(&menu));
        Some(Self {
            bar,
            item,
            target,
            unread: 0,
        })
    }

    pub fn poll(&mut self, ctx: &egui::Context, unread: usize) -> (bool, bool) {
        if unread != self.unread
            && let Some(main) = MainThreadMarker::new()
            && let Some(button) = self.item.button(main)
        {
            let title = if unread == 0 {
                "Togle".into()
            } else {
                format!("Togle · {unread}")
            };
            button.setTitle(&NSString::from_str(&title));
            self.unread = unread;
        }
        let actions = self.target.ivars().actions.replace(0);
        if actions != 0 {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
        (actions & REVIEW != 0, actions & QUICK != 0)
    }
}

impl Drop for DesktopMenu {
    fn drop(&mut self) {
        self.bar.removeStatusItem(&self.item);
    }
}

fn attach(
    menu: &NSMenu,
    target: &MenuTarget,
    main: MainThreadMarker,
    title: &NSString,
    selector: Sel,
) {
    // SAFETY: Each selector belongs to this target and accepts an NSMenuItem.
    let item = unsafe {
        let item = NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(main),
            title,
            Some(selector),
            ns_string!(""),
        );
        item.setTarget(Some(target));
        item
    };
    menu.addItem(&item);
}
