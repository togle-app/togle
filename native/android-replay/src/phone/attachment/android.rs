use super::{MAX_IMAGE_BYTES, PickResult};
use anyhow::{Result, ensure};
use jni::{
    JNIEnv, JavaVM,
    objects::{JByteArray, JClass, JObject, JString, JValue},
    sys::{jboolean, jlong},
};
use std::sync::{
    Mutex,
    atomic::{AtomicI64, Ordering},
};
use winit::platform::android::activity::AndroidApp;
use zeroize::Zeroizing;

static NEXT_TICKET: AtomicI64 = AtomicI64::new(1);
static PICK: Mutex<Option<Pick>> = Mutex::new(None);

struct Pick {
    ticket: i64,
    result: Option<PickResult>,
}

pub(in crate::phone) struct Picker {
    ticket: i64,
}

impl Picker {
    pub fn open(android: &AndroidApp) -> Result<Self> {
        let ticket = NEXT_TICKET.fetch_add(1, Ordering::Relaxed);
        *PICK.lock().unwrap() = Some(Pick {
            ticket,
            result: None,
        });
        let picker = Self { ticket };
        // AndroidApp owns the Activity global reference and process VM for the app lifetime.
        let vm = unsafe { JavaVM::from_raw(android.vm_as_ptr().cast()) }?;
        let mut env = vm.attach_current_thread()?;
        let activity = unsafe { JObject::from_raw(android.activity_as_ptr().cast()) };
        let opened = env.call_method(activity, "chooseChatImage", "(J)V", &[JValue::Long(ticket)]);
        if env.exception_check()? {
            env.exception_clear()?;
            anyhow::bail!("Could not open Android’s image picker");
        }
        opened?;
        Ok(picker)
    }

    pub(super) fn take(&self) -> Option<PickResult> {
        let mut state = PICK.lock().unwrap();
        let picked = state.as_mut().filter(|entry| entry.ticket == self.ticket)?;
        picked.result.take()
    }
}

impl Drop for Picker {
    fn drop(&mut self) {
        let mut state = PICK.lock().unwrap();
        if state
            .as_ref()
            .is_some_and(|entry| entry.ticket == self.ticket)
        {
            *state = None;
        }
    }
}

#[unsafe(no_mangle)]
extern "system" fn Java_app_togle_devhost_TogleActivity_pickedChatImage(
    mut env: JNIEnv<'_>,
    _: JClass<'_>,
    ticket: jlong,
    name: JString<'_>,
    bytes: JByteArray<'_>,
    failed: jboolean,
) {
    let mut state = PICK.lock().unwrap();
    let Some(entry) = state.as_mut().filter(|entry| entry.ticket == ticket) else {
        return;
    };
    entry.result = Some((|| {
        ensure!(failed == 0, "Choose a PNG or JPEG image up to 8 MB");
        if bytes.is_null() {
            return Ok(None);
        }
        let len = env.get_array_length(&bytes)? as usize;
        ensure!(
            (1..=MAX_IMAGE_BYTES).contains(&len),
            "Choose an image up to 8 MB"
        );
        let bytes = Zeroizing::new(env.convert_byte_array(bytes)?);
        let name = if name.is_null() {
            "Image".into()
        } else {
            env.get_string(&name)?.into()
        };
        Ok(Some((name, bytes)))
    })());
    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_clear();
    }
}
