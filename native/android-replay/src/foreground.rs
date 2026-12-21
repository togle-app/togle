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
    use objc2::{
        MainThreadMarker, MainThreadOnly, class, define_class, msg_send, rc::Retained,
        runtime::AnyObject, sel,
    };
    use objc2_foundation::{NSObject, ns_string};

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
pub use ios::Observer;
