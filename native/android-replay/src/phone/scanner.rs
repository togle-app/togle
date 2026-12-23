//! Android owns the camera and permission prompts. Invitations remain in Rust,
//! in memory, until the originating pairing screen resumes.
use super::Invitation;
use anyhow::{Result, ensure};
use jni::{
    JNIEnv, JavaVM,
    objects::{JByteBuffer, JClass, JObject, JValue},
    sys::{jint, jlong},
};
use std::sync::{
    Mutex,
    atomic::{AtomicI64, Ordering},
};
use winit::platform::android::activity::AndroidApp;
use zeroize::Zeroizing;

#[derive(PartialEq)]
pub(super) enum Outcome {
    Canceled,
    Paste,
    Unavailable,
    Invitation(Zeroizing<String>),
}

struct Scan {
    ticket: i64,
    invitation: Option<Zeroizing<String>>,
    result: Option<Outcome>,
}

static NEXT: AtomicI64 = AtomicI64::new(1);
static ACTIVE: Mutex<Option<Scan>> = Mutex::new(None);

pub(super) struct Scanner(i64);

impl Scanner {
    pub fn open(android: &AndroidApp) -> Result<Self> {
        let ticket = NEXT.fetch_add(1, Ordering::Relaxed);
        let scanner = Self(ticket);
        *ACTIVE.lock().unwrap() = Some(Scan {
            ticket,
            invitation: None,
            result: None,
        });
        // AndroidApp owns the Activity reference and the VM for the app lifetime.
        let vm = unsafe { JavaVM::from_raw(android.vm_as_ptr().cast()) }?;
        let mut env = vm.attach_current_thread()?;
        let activity = unsafe { JObject::from_raw(android.activity_as_ptr().cast()) };
        let opened = env.call_method(activity, "scanInvitation", "(J)V", &[JValue::Long(ticket)]);
        if env.exception_check()? {
            env.exception_clear()?;
            anyhow::bail!("The camera is unavailable. Paste the invitation to continue.");
        }
        opened?;
        Ok(scanner)
    }

    pub fn take(&self) -> Option<Outcome> {
        let mut active = ACTIVE.lock().unwrap();
        active
            .as_mut()
            .filter(|scan| scan.ticket == self.0)?
            .result
            .take()
    }
}

impl Drop for Scanner {
    fn drop(&mut self) {
        let mut active = ACTIVE.lock().unwrap();
        if active.as_ref().is_some_and(|scan| scan.ticket == self.0) {
            *active = None;
        }
    }
}

enum Frame {
    Empty,
    Other,
    Togle(Zeroizing<String>),
}

fn decode(bytes: &[u8], width: usize, height: usize, stride: usize) -> Result<Frame> {
    ensure!(
        (32..=2560).contains(&width)
            && (32..=2560).contains(&height)
            && width * height <= 2560 * 1440
            && (width..=8192).contains(&stride)
            && (height - 1) * stride + width <= bytes.len(),
        "Invalid camera frame"
    );
    let mut image =
        rqrr::PreparedImage::prepare_from_greyscale(width, height, |x, y| bytes[y * stride + x]);
    let mut result = Frame::Empty;
    for grid in image.detect_grids().into_iter().take(6) {
        if let Ok((_, text)) = grid.decode() {
            let text = Zeroizing::new(text);
            if Invitation::parse(&text).is_ok() {
                return Ok(Frame::Togle(text));
            }
            result = Frame::Other;
        }
    }
    Ok(result)
}

#[unsafe(no_mangle)]
extern "system" fn Java_app_togle_devhost_PairingScannerActivity_analyze(
    env: JNIEnv<'_>,
    _: JClass<'_>,
    ticket: jlong,
    buffer: JByteBuffer<'_>,
    width: jint,
    height: jint,
    stride: jint,
) -> jint {
    let Some((ptr, length)) = env
        .get_direct_buffer_address(&buffer)
        .ok()
        .zip(env.get_direct_buffer_capacity(&buffer).ok())
        .filter(|(_, length)| *length <= 8192 * 2560)
    else {
        return -1;
    };
    // CameraX holds ImageProxy open for this synchronous call. The read-only
    // Y-plane slice and the decoder never outlive this analyzer invocation.
    let bytes = unsafe { std::slice::from_raw_parts(ptr, length) };
    let result = std::panic::catch_unwind(|| {
        decode(bytes, width as usize, height as usize, stride as usize)
    });
    match result {
        Ok(Ok(Frame::Empty)) => 0,
        Ok(Ok(Frame::Other)) => 1,
        Ok(Ok(Frame::Togle(text))) => {
            let Ok(mut active) = ACTIVE.lock() else {
                return -1;
            };
            let Some(scan) = active
                .as_mut()
                .filter(|scan| scan.ticket == ticket && scan.result.is_none())
            else {
                return -1;
            };
            scan.invitation = Some(text);
            2
        }
        _ => -1,
    }
}

#[unsafe(no_mangle)]
extern "system" fn Java_app_togle_devhost_TogleActivity_scannerClosed(
    _: JNIEnv<'_>,
    _: JClass<'_>,
    ticket: jlong,
    result: jint,
) {
    let Ok(mut active) = ACTIVE.lock() else {
        return;
    };
    if let Some(scan) = active
        .as_mut()
        .filter(|scan| scan.ticket == ticket && scan.result.is_none())
    {
        scan.result = Some(match result {
            -1 => scan
                .invitation
                .take()
                .map(Outcome::Invitation)
                .unwrap_or(Outcome::Unavailable),
            1 => Outcome::Paste,
            0 => Outcome::Canceled,
            _ => Outcome::Unavailable,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use qrcodegen::{QrCode, QrCodeEcc};

    fn camera_frame(text: &str, rotation: usize) -> Frame {
        let qr = QrCode::encode_text(text, QrCodeEcc::Medium).unwrap();
        let size = qr.size() as usize;
        let side = (size + 8) * 4;
        let stride = side + 16;
        let mut bytes = vec![245; stride * (side - 1) + side];
        for y in 0..side {
            for x in 0..side {
                let (mut col, mut row) = (x / 4, y / 4);
                for _ in 0..rotation {
                    (col, row) = (row, size + 7 - col);
                }
                if qr.get_module(col as i32 - 4, row as i32 - 4) {
                    bytes[y * stride + x] = 18;
                }
            }
        }
        decode(&bytes, side, side, stride).unwrap()
    }

    #[test]
    fn rotates_and_validates_invitations_without_opening_other_codes() {
        let text = format!(
            "togle-pair:v2:{}.{}:{}",
            "Zx-9".repeat(84),
            "b".repeat(86),
            "A".repeat(64)
        );
        for rotation in 0..4 {
            assert!(matches!(camera_frame(&text, rotation), Frame::Togle(value) if *value == text));
        }
        assert!(matches!(
            camera_frame("https://example.com", 0),
            Frame::Other
        ));
        assert!(matches!(
            camera_frame("togle-pair:v2:incomplete", 1),
            Frame::Other
        ));
        assert!(decode(&[0; 128], 640, 480, 672).is_err());
        assert!(decode(&[0; 4096], 64, 64, 63).is_err());
        assert!(decode(&[], usize::MAX, 0, usize::MAX).is_err());
    }
}
