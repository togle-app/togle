//! Microphones, and what the computer plays. Every sound device is opened
//! here, behind `Inputs`, so tests use pretend ones.
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};
use std::sync::mpsc::{SyncSender, TrySendError};
use togle_session::voice::Microphone;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Listen {
    /// A device's own ID. Empty follows the system's choice.
    Microphone(String),
    /// What this computer plays: the other side of a call.
    Speakers,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Heard {
    /// Mono samples from -1 to 1, at the device's own rate.
    Sound(Vec<f32>),
    /// The device is gone, or nobody took its sound in time.
    Stopped,
}

pub struct Opened {
    pub name: String,
    pub rate: u32,
    /// Listens until it is dropped.
    pub stream: Box<dyn std::any::Any>,
}

/// Why a device did not open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// This computer has none.
    None,
    /// The chosen one is not connected.
    Unlisted,
    /// The system does not let desktop apps use it.
    Blocked,
    /// Another app holds it, or its format is unknown.
    Busy,
}

impl Refusal {
    pub fn dictation(self) -> &'static str {
        match self {
            Self::None | Self::Unlisted => {
                "That microphone is disconnected or unavailable. Choose another under Settings → Voice & meetings."
            }
            Self::Blocked if cfg!(windows) => {
                "Windows is blocking the microphone: turn on Settings → Privacy & security → Microphone → “Let desktop apps access your microphone”."
            }
            Self::Blocked => {
                "Could not open your microphone. Check the device and microphone access, then try again."
            }
            Self::Busy => {
                "The microphone is busy or unavailable. Check the device, then try again."
            }
        }
    }
}

pub trait Inputs: Send + Sync {
    fn microphones(&self) -> Vec<Microphone>;
    fn open(&self, what: &Listen, heard: SyncSender<Heard>) -> Result<Opened, Refusal>;
    /// The device `open` would choose now. A call follows a change of it.
    fn chosen(&self, what: &Listen) -> Option<String>;
}

/// The sound devices of this computer.
pub struct Devices;

impl Devices {
    fn find(what: &Listen) -> Result<cpal::Device, Refusal> {
        let host = cpal::default_host();
        match what {
            Listen::Speakers => host.default_output_device().ok_or(Refusal::None),
            Listen::Microphone(id) if id.is_empty() => {
                host.default_input_device().ok_or(Refusal::None)
            }
            Listen::Microphone(id) => id
                .parse()
                .ok()
                .and_then(|id| host.device_by_id(&id))
                .ok_or(Refusal::Unlisted),
        }
    }
}

impl Inputs for Devices {
    fn microphones(&self) -> Vec<Microphone> {
        let Ok(devices) = cpal::default_host().input_devices() else {
            return Vec::new();
        };
        devices
            .filter_map(|device| {
                Some(Microphone {
                    id: device.id().ok()?.to_string(),
                    name: device.description().ok()?.name().to_owned(),
                })
            })
            .collect()
    }

    fn chosen(&self, what: &Listen) -> Option<String> {
        #[cfg(target_os = "linux")]
        if *what == Listen::Speakers {
            return pulse::speakers();
        }
        Some(Self::find(what).ok()?.id().ok()?.to_string())
    }

    fn open(&self, what: &Listen, heard: SyncSender<Heard>) -> Result<Opened, Refusal> {
        #[cfg(target_os = "linux")]
        if *what == Listen::Speakers {
            return pulse::open(heard);
        }
        let device = Self::find(what)?;
        // An input on an output device hears what it plays.
        let format = if *what == Listen::Speakers {
            device.default_output_config()
        } else {
            device.default_input_config()
        }
        .map_err(|error| refusal(&error.to_string()))?;
        let config = format.config();
        let rate = config.sample_rate;
        if !(8_000..=192_000).contains(&rate) || !(1..=32).contains(&config.channels) {
            return Err(Refusal::Busy);
        }
        let stream = match format.sample_format() {
            SampleFormat::F32 => stream::<f32>(&device, &config, heard),
            SampleFormat::I16 => stream::<i16>(&device, &config, heard),
            SampleFormat::I32 => stream::<i32>(&device, &config, heard),
            SampleFormat::U16 => stream::<u16>(&device, &config, heard),
            _ => return Err(Refusal::Busy),
        }
        .map_err(|error| refusal(&error.to_string()))?;
        stream.play().map_err(|error| refusal(&error.to_string()))?;
        Ok(Opened {
            name: device
                .description()
                .map_or_else(|_| "Microphone".into(), |about| about.name().to_owned()),
            rate,
            stream: Box::new(stream),
        })
    }
}

fn refusal(error: &str) -> Refusal {
    // E_ACCESSDENIED: the privacy switch for desktop apps is off.
    if error.contains("0x80070005") {
        Refusal::Blocked
    } else {
        Refusal::Busy
    }
}

fn stream<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    heard: SyncSender<Heard>,
) -> Result<cpal::Stream, cpal::BuildStreamError>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let channels = usize::from(config.channels);
    let stopped = heard.clone();
    device.build_input_stream::<T, _, _>(
        config,
        move |samples, _| {
            let mono = samples
                .chunks_exact(channels)
                .map(|frame| {
                    let sum: f32 = frame.iter().copied().map(f32::from_sample_).sum();
                    (sum / channels as f32).clamp(-1.0, 1.0)
                })
                .collect();
            // The reader sees the gap by the clock. Waiting here would stop
            // the device.
            if let Err(TrySendError::Full(_)) = heard.try_send(Heard::Sound(mono)) {
                let _ = heard.try_send(Heard::Stopped);
            }
        },
        move |_| {
            let _ = stopped.try_send(Heard::Stopped);
        },
        None,
    )
}

/// What the speakers play, from the PulseAudio monitor of the output. The
/// PulseAudio tools talk to PipeWire as well.
#[cfg(target_os = "linux")]
mod pulse {
    use super::{Heard, Opened, Refusal};
    use std::io::Read;
    use std::process::{Child, Command, Stdio};
    use std::sync::mpsc::{SyncSender, TrySendError};

    const RATE: u32 = 48_000;

    struct Recorder(Child);

    impl Drop for Recorder {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    pub fn speakers() -> Option<String> {
        let output = Command::new("pactl")
            .arg("get-default-sink")
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        let name = String::from_utf8(output.stdout).ok()?.trim().to_owned();
        (output.status.success() && !name.is_empty()).then_some(name)
    }

    pub fn open(heard: SyncSender<Heard>) -> Result<Opened, Refusal> {
        let sink = speakers().ok_or(Refusal::None)?;
        let mut child = Command::new("parec")
            .arg(format!("--device={sink}.monitor"))
            .arg(format!("--rate={RATE}"))
            .args([
                "--raw",
                "--format=float32le",
                "--channels=1",
                "--latency-msec=30",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| Refusal::None)?;
        let mut output = child.stdout.take().ok_or(Refusal::Busy)?;
        let recorder = Recorder(child);
        std::thread::Builder::new()
            .name("togle-speakers".into())
            .spawn(move || {
                let mut bytes = vec![0; 4 * RATE as usize / 50];
                while output.read_exact(&mut bytes).is_ok() {
                    let sound = bytes
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .map(|sample| f32::from_le_bytes(*sample).clamp(-1.0, 1.0))
                        .collect();
                    match heard.try_send(Heard::Sound(sound)) {
                        Ok(()) | Err(TrySendError::Full(_)) => {}
                        Err(TrySendError::Disconnected(_)) => return,
                    }
                }
                let _ = heard.try_send(Heard::Stopped);
            })
            .map_err(|_| Refusal::Busy)?;
        Ok(Opened {
            name: "Speakers".into(),
            rate: RATE,
            stream: Box::new(recorder),
        })
    }
}

/// Devices that play what a test gives them.
#[cfg(test)]
pub mod fixture {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Each device hands out its sound when it opens and then stays silent.
    #[derive(Default)]
    pub struct Tape {
        pub microphone: Mutex<VecDeque<Result<Vec<f32>, Refusal>>>,
        pub speakers: Mutex<VecDeque<Result<Vec<f32>, Refusal>>>,
        pub listening: std::sync::Arc<AtomicUsize>,
        pub opened: Mutex<Vec<Listen>>,
        /// Kept, so a test can say more later.
        pub lines: Mutex<Vec<(Listen, SyncSender<Heard>)>>,
        pub name: Mutex<String>,
    }

    struct Open(std::sync::Arc<AtomicUsize>);

    impl Drop for Open {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::SeqCst);
        }
    }

    impl Tape {
        pub fn says(sound: Vec<f32>) -> Self {
            let tape = Self::default();
            tape.microphone.lock().unwrap().push_back(Ok(sound));
            tape
        }
    }

    impl Inputs for Tape {
        fn microphones(&self) -> Vec<Microphone> {
            vec![Microphone {
                id: "fixture:desk".into(),
                name: "Desk microphone".into(),
            }]
        }

        fn chosen(&self, _: &Listen) -> Option<String> {
            Some(self.name.lock().unwrap().clone())
        }

        fn open(&self, what: &Listen, heard: SyncSender<Heard>) -> Result<Opened, Refusal> {
            self.opened.lock().unwrap().push(what.clone());
            let tape = match what {
                Listen::Speakers => &self.speakers,
                Listen::Microphone(_) => &self.microphone,
            };
            let sound = tape.lock().unwrap().pop_front().unwrap_or(Ok(Vec::new()))?;
            for block in sound.chunks(4_096) {
                heard.send(Heard::Sound(block.to_vec())).unwrap();
            }
            self.lines.lock().unwrap().push((what.clone(), heard));
            self.listening.fetch_add(1, Ordering::SeqCst);
            Ok(Opened {
                name: "Desk microphone".into(),
                rate: 16_000,
                stream: Box::new(Open(self.listening.clone())),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_blocked_microphone_says_where_to_allow_it() {
        let error = "Could not start: Access is denied. (0x80070005)";
        assert_eq!(refusal(error), Refusal::Blocked);
        assert_eq!(refusal("The device is gone"), Refusal::Busy);
        if cfg!(windows) {
            let text = refusal(error).dictation();
            assert!(text.contains("Let desktop apps access your microphone"));
        }
    }
}
