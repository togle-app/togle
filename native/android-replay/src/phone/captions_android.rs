use anyhow::{Result, anyhow, ensure};
use jni::{
    JNIEnv, JavaVM,
    objects::{JObject, JValue},
};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, SyncSender, TryRecvError, sync_channel},
    },
    thread,
};
use togle_session::CAPTION_RATE;
use winit::platform::android::activity::AndroidApp;

const PERMISSION: &str = "android.permission.RECORD_AUDIO";
const SAMPLES: usize = CAPTION_RATE as usize / 4;

pub fn request_permission(app: &AndroidApp) -> Result<bool> {
    let vm = java(app)?;
    let mut env = vm.attach_current_thread()?;
    let activity = activity(app);
    let permission = env.new_string(PERMISSION)?;
    let allowed = env
        .call_method(
            &activity,
            "checkSelfPermission",
            "(Ljava/lang/String;)I",
            &[JValue::Object(permission.as_ref())],
        )?
        .i()?
        == 0;
    if !allowed {
        let activity = env.new_global_ref(activity)?;
        let app_on_main = app.clone();
        app.run_on_java_main_thread(Box::new(move || {
            let setup = || -> Result<()> {
                let vm = java(&app_on_main)?;
                let mut env = vm.attach_current_thread()?;
                let value = env.new_string(PERMISSION)?;
                let permissions = env.new_object_array(1, "java/lang/String", value)?;
                env.call_method(
                    activity.as_obj(),
                    "requestPermissions",
                    "([Ljava/lang/String;I)V",
                    &[JValue::Object(permissions.as_ref()), JValue::Int(130)],
                )?;
                Ok(())
            };
            if setup().is_err() {
                log::warn!("Could not show the microphone permission prompt");
            }
        }));
    }
    Ok(allowed)
}

pub struct Microphone {
    stop: Arc<AtomicBool>,
    frames: Receiver<Result<Vec<i16>>>,
}

impl Microphone {
    pub fn start(app: &AndroidApp) -> Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let recording = stop.clone();
        let (send, frames) = sync_channel(12);
        let app = app.clone();
        thread::Builder::new()
            .name("togle-phone-microphone".into())
            .spawn(move || {
                if let Err(error) = record(&app, &recording, &send) {
                    let _ = send.try_send(Err(error));
                }
            })?;
        Ok(Self { stop, frames })
    }

    pub fn next(&self) -> Result<Option<Vec<i16>>> {
        match self.frames.try_recv() {
            Ok(frame) => frame.map(Some),
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => Err(anyhow!("The microphone stopped")),
        }
    }

    pub fn finish(self, buffer: &mut Vec<i16>) -> Result<()> {
        self.stop.store(true, Ordering::Release);
        for frame in self.frames.try_iter() {
            buffer.extend(frame?);
        }
        Ok(())
    }
}

impl Drop for Microphone {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

fn record(
    app: &AndroidApp,
    stop: &AtomicBool,
    frames: &SyncSender<Result<Vec<i16>>>,
) -> Result<()> {
    let vm = java(app)?;
    let mut env = vm.attach_current_thread()?;
    let rate = CAPTION_RATE as i32;
    let channel_in_mono = 16;
    let encoding_pcm_16bit = 2;
    let minimum = env
        .call_static_method(
            "android/media/AudioRecord",
            "getMinBufferSize",
            "(III)I",
            &[
                JValue::Int(rate),
                JValue::Int(channel_in_mono),
                JValue::Int(encoding_pcm_16bit),
            ],
        )?
        .i()?;
    ensure!(
        minimum > 0,
        "This phone cannot open the microphone for live captions"
    );
    let microphone = env.new_object(
        "android/media/AudioRecord",
        "(IIIII)V",
        &[
            JValue::Int(1),
            JValue::Int(rate),
            JValue::Int(channel_in_mono),
            JValue::Int(encoding_pcm_16bit),
            JValue::Int(minimum.max((SAMPLES * 4) as i32)),
        ],
    )?;
    let outcome = read_audio(&mut env, &activity(app), &microphone, stop, frames);
    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_clear();
    }
    let _ = env.call_method(&microphone, "stop", "()V", &[]);
    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_clear();
    }
    let _ = env.call_method(&microphone, "release", "()V", &[]);
    outcome.map_err(|_| anyhow!("Check microphone permission and restart live captions"))
}

fn read_audio(
    env: &mut JNIEnv<'_>,
    activity: &JObject<'_>,
    microphone: &JObject<'_>,
    stop: &AtomicBool,
    frames: &SyncSender<Result<Vec<i16>>>,
) -> Result<()> {
    ensure!(
        env.call_method(microphone, "getState", "()I", &[])?.i()? == 1,
        "The microphone is unavailable"
    );
    if stop.load(Ordering::Acquire)
        || !env
            .call_method(activity, "hasWindowFocus", "()Z", &[])?
            .z()?
    {
        return Ok(());
    }
    let samples = env.new_short_array(SAMPLES as i32)?;
    env.call_method(microphone, "startRecording", "()V", &[])?;
    while !stop.load(Ordering::Acquire)
        && env
            .call_method(activity, "hasWindowFocus", "()Z", &[])?
            .z()?
    {
        // Use nonblocking reads so leaving the meeting also releases a disconnected microphone.
        let count = env
            .call_method(
                microphone,
                "read",
                "([SIII)I",
                &[
                    JValue::Object(samples.as_ref()),
                    JValue::Int(0),
                    JValue::Int(SAMPLES as i32),
                    JValue::Int(1),
                ],
            )?
            .i()?;
        ensure!(
            count >= 0 && count as usize <= SAMPLES,
            "The microphone disconnected"
        );
        if stop.load(Ordering::Acquire) {
            break;
        }
        if count == 0 {
            thread::sleep(std::time::Duration::from_millis(25));
            continue;
        }
        let mut packet = vec![0; count as usize];
        env.get_short_array_region(&samples, 0, &mut packet)?;
        frames
            .try_send(Ok(packet))
            .map_err(|_| anyhow!("Could not buffer the microphone"))?;
        // Let the host worker coalesce these nonblocking reads to one request per quarter second.
        thread::sleep(std::time::Duration::from_millis(85));
    }
    Ok(())
}

fn java(app: &AndroidApp) -> Result<JavaVM> {
    // SAFETY: AndroidApp supplies the VM that owns the current Activity.
    Ok(unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) }?)
}

fn activity(app: &AndroidApp) -> JObject<'_> {
    // SAFETY: The app owns this global reference for the duration of the borrow.
    unsafe { JObject::from_raw(app.activity_as_ptr().cast()) }
}
