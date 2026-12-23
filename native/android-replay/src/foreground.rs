use std::sync::atomic::{AtomicU32, Ordering};

// Even generations are active. Odd generations record a loss of activity
// even when the graphics surface disappears before the next frame.
static GENERATION: AtomicU32 = AtomicU32::new(0);

#[cfg(feature = "workspace-client")]
pub fn generation() -> u32 {
    GENERATION.load(Ordering::Acquire)
}

fn set_active(active: bool) {
    // The platform activity callbacks run serially on the main thread.
    let generation = GENERATION.load(Ordering::Relaxed);
    if generation.is_multiple_of(2) != active {
        GENERATION.store(generation.wrapping_add(1), Ordering::Release);
    }
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
extern "system" fn Java_app_togle_devhost_TogleActivity_setForeground(
    _: jni::JNIEnv<'_>,
    _: jni::objects::JClass<'_>,
    active: jni::sys::jboolean,
) {
    set_active(active != 0);
}

#[cfg(target_os = "ios")]
mod ios {
    use anyhow::{Context, Result};
    use eframe::egui::{self, SafeAreaInsets};
    use objc2::{
        MainThreadMarker, MainThreadOnly, class, define_class, msg_send, rc::Retained,
        runtime::AnyObject, sel,
    };
    use objc2_foundation::{NSObject, NSRect, ns_string};
    use std::sync::{
        Mutex,
        atomic::{AtomicU32, Ordering},
    };

    /// Where the keyboard starts, in points from the top. Zero without one.
    static KEYBOARD: AtomicU32 = AtomicU32::new(0);
    static CONTEXT: Mutex<Option<egui::Context>> = Mutex::new(None);

    pub fn register(context: &egui::Context) {
        *CONTEXT.lock().unwrap() = Some(context.clone());
    }

    fn keyboard_moved(top: f32) {
        let top = top.max(0.).to_bits();
        if KEYBOARD.swap(top, Ordering::AcqRel) != top
            && let Some(context) = CONTEXT.lock().unwrap().as_ref()
        {
            context.request_repaint();
        }
    }

    /// The part of the page that the keyboard covers.
    fn covered(height: f32) -> f32 {
        match f32::from_bits(KEYBOARD.load(Ordering::Acquire)) {
            0. => 0.,
            top => (height - top).max(0.),
        }
    }

    /// Keeps the page above the keyboard. UIKit reports its own safe area
    /// only when that changes, so this remembers it.
    #[derive(Default)]
    pub struct Keyboard {
        system: SafeAreaInsets,
        covered: f32,
    }

    impl Keyboard {
        pub fn is_open(&self) -> bool {
            self.covered > 0.
        }

        pub fn apply(&mut self, context: &egui::Context, input: &mut egui::RawInput) {
            let covered = covered(context.viewport_rect().height());
            let changed = input.safe_area_insets.is_some() || covered != self.covered;
            if let Some(system) = input.safe_area_insets {
                self.system = system;
            }
            self.covered = covered;
            if changed {
                let mut insets = self.system;
                insets.0.bottom = insets.0.bottom.max(covered);
                input.safe_area_insets = Some(insets);
            }
        }
    }

    define_class!(
        // SAFETY: NSObject is the base class. Notification selectors take one
        // argument and UIKit posts them on the main thread.
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        struct ActivityObserver;

        impl ActivityObserver {
            #[unsafe(method(togleWillResignActive:))]
            fn pause(&self, _: &AnyObject) {
                super::set_active(false);
            }

            #[unsafe(method(togleDidBecomeActive:))]
            fn resume(&self, _: &AnyObject) {
                super::set_active(true);
            }

            #[unsafe(method(togleKeyboardMoves:))]
            fn keyboard(&self, notification: &AnyObject) {
                // SAFETY: UIKit's keyboard notifications carry a dictionary whose
                // end frame is an NSValue with a CGRect.
                let frame: Option<NSRect> = unsafe {
                    let details: Option<Retained<AnyObject>> = msg_send![notification, userInfo];
                    let key = ns_string!("UIKeyboardFrameEndUserInfoKey");
                    let end: Option<Retained<AnyObject>> =
                        details.and_then(|details| msg_send![&*details, objectForKey: key]);
                    end.map(|end| msg_send![&*end, CGRectValue])
                };
                let frame = frame.filter(|frame| frame.size.height > 0.);
                keyboard_moved(frame.map_or(0., |frame| frame.origin.y as f32));
            }

            #[unsafe(method(togleKeyboardHides:))]
            fn keyboard_gone(&self, _: &AnyObject) {
                keyboard_moved(0.);
            }
        }
    );

    pub struct Observer {
        center: Retained<AnyObject>,
        observer: Retained<ActivityObserver>,
    }

    impl Observer {
        pub fn new() -> Result<Self> {
            let main = MainThreadMarker::new().context("Start Togle on the UIKit main thread")?;
            // SAFETY: Foundation returns the default NSNotificationCenter. These
            // UIKit notification selectors and names match their registered handlers.
            unsafe {
                let center: Retained<AnyObject> =
                    msg_send![class!(NSNotificationCenter), defaultCenter];
                let observer: Retained<ActivityObserver> =
                    msg_send![ActivityObserver::alloc(main), init];
                for (name, selector) in [
                    (
                        ns_string!("UIApplicationWillResignActiveNotification"),
                        sel!(togleWillResignActive:),
                    ),
                    (
                        ns_string!("UIApplicationDidBecomeActiveNotification"),
                        sel!(togleDidBecomeActive:),
                    ),
                    (
                        ns_string!("UIKeyboardWillChangeFrameNotification"),
                        sel!(togleKeyboardMoves:),
                    ),
                    (
                        ns_string!("UIKeyboardWillHideNotification"),
                        sel!(togleKeyboardHides:),
                    ),
                ] {
                    let (): () = msg_send![
                        &*center, addObserver: &*observer, selector: selector,
                        name: name, object: None::<&AnyObject>
                    ];
                }
                Ok(Self { center, observer })
            }
        }
    }

    impl Drop for Observer {
        fn drop(&mut self) {
            // SAFETY: This is the same observer registered with this center on
            // the UIKit main thread.
            let (): () = unsafe { msg_send![&*self.center, removeObserver: &*self.observer] };
        }
    }
}

#[cfg(target_os = "ios")]
pub use ios::{Keyboard, Observer, register};
