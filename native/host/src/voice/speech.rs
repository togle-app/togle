//! Turns sound into text. This computer hears it, unless the person chose
//! their AI service for that. Nothing else in the host sends sound anywhere.
mod catalog;
mod install;
mod library;
mod recognizer;
pub mod worker;

use anyhow::{Context, Result, ensure};
use catalog::{Installed, parakeet_hears};
use recognizer::{Ask, Limits, Recognize, Recognizer, State};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use togle_session::voice::{SpeechState, language_name};

pub use catalog::home;
pub use install::{Engine, Files, Install};
pub use recognizer::Source;

/// The samples per second every recognizer wants.
pub const RATE: usize = 16_000;

/// Below this Parakeet was guessing. Whisper then hears the sentence again.
const UNSURE: f32 = 0.8;
/// Dictation is one person close to the microphone.
const UNSURE_DICTATION: f32 = 0.6;
/// With more noise than this under the words, Parakeet leaves some out while
/// it still sounds sure of itself.
const NOISY_DB: f32 = 25.0;
/// Whisper would guess at a shorter sound in which Parakeet hears nothing.
const SHORT_SOUND: usize = RATE * 3 / 2;

/// How long an answer may take when everything else goes first.
const QUIET_ANSWER: Duration = Duration::from_secs(300);

/// Lines Whisper invents on silence or noise.
const INVENTED: &[&str] = &[
    "thank you.",
    "thank you",
    "thank you very much.",
    "thanks for watching!",
    "thanks for watching.",
    "thank you for watching.",
    "thank you for watching!",
    "please subscribe.",
    "you",
    "bye.",
    "bye!",
    "okay.",
    "hvala.",
    "hvala na gledanju.",
    "subtitles by the amara.org community",
];

/// One sentence of a call, or the part of it said so far.
pub struct Clip<'a> {
    pub source: Source,
    pub sound: &'a [f32],
    pub language: &'a str,
    /// Names and terms, separated by commas.
    pub words: &'a str,
    pub partial: bool,
}

pub trait Ears: Send + Sync {
    /// The words of one dictated phrase. Empty when nothing was said.
    fn dictation(&self, sound: &[f32], language: &str, words: &str) -> Result<String>;
    /// None when a newer clip of the same person replaced this one.
    fn sentence(&self, clip: Clip<'_>) -> Result<Option<String>>;
    /// Whether unfinished sentences can be shown as they are said.
    fn live(&self) -> bool;
}

/// The recognizers on this computer.
pub struct Local {
    parakeet: Option<Box<dyn Recognize>>,
    whisper: Option<Box<dyn Recognize>>,
    gpu: bool,
    name: String,
}

impl Local {
    /// A quiet one gives way to everything else on this computer, so an
    /// answer can take long without being stuck.
    fn open(program: &Path, installed: &Installed, quiet: bool) -> Result<Self> {
        let start = |kind: &'static str, recipe: &Option<catalog::Recipe>, mut limits: Limits| {
            let Some(recipe) = recipe.clone() else {
                return Ok(None);
            };
            if quiet {
                limits.answer = QUIET_ANSWER;
            }
            let program = program.to_path_buf();
            let recognizer = Recognizer::new(kind, limits, move || {
                Ok(Box::new(worker::Worker::start(
                    &program, kind, &recipe, quiet,
                )?))
            })?;
            Ok::<_, anyhow::Error>(Some(Box::new(recognizer) as Box<dyn Recognize>))
        };
        Ok(Self {
            parakeet: start(
                "parakeet",
                &installed.parakeet,
                Limits {
                    answer: Duration::from_secs(20),
                    restarts: 3,
                    pause: Duration::from_secs(2),
                    // Whisper hears the sentence instead.
                    retry: installed.whisper.is_none(),
                },
            )?,
            whisper: start(
                "whisper",
                &installed.whisper,
                Limits {
                    answer: Duration::from_secs(30),
                    restarts: 4,
                    pause: Duration::from_secs(1),
                    retry: true,
                },
            )?,
            gpu: installed.gpu,
            name: installed.name.clone(),
        })
    }

    pub fn warm(&self) {
        for recognizer in [&self.parakeet, &self.whisper].into_iter().flatten() {
            recognizer.warm();
        }
    }

    pub fn state(&self) -> SpeechState {
        let states: Vec<_> = [&self.parakeet, &self.whisper]
            .into_iter()
            .flatten()
            .map(|recognizer| recognizer.state())
            .collect();
        if states.contains(&State::Ready) {
            return SpeechState::Ready {
                with: self.name.clone(),
            };
        }
        if states.contains(&State::Loading) {
            return SpeechState::Loading;
        }
        states
            .into_iter()
            .find_map(|state| match state {
                State::Failed(reason) => Some(SpeechState::Failed(reason)),
                _ => None,
            })
            .unwrap_or(SpeechState::Asleep)
    }

    fn usable(recognizer: &Option<Box<dyn Recognize>>) -> Option<&dyn Recognize> {
        recognizer
            .as_deref()
            .filter(|recognizer| !matches!(recognizer.state(), State::Failed(_)))
    }

    fn no_recognizer(&self, language: &str) -> anyhow::Error {
        for recognizer in [&self.whisper, &self.parakeet].into_iter().flatten() {
            if let State::Failed(reason) = recognizer.state() {
                return anyhow::anyhow!(reason);
            }
        }
        let what = if language == "auto" {
            "Detecting the language"
        } else {
            language_name(language)
        };
        anyhow::anyhow!("{what} needs one more download on this computer. Add it in Settings.")
    }
}

impl Ears for Local {
    fn dictation(&self, sound: &[f32], language: &str, words: &str) -> Result<String> {
        let ask = Ask {
            source: Source::Dictation,
            language: language.into(),
            words: words.into(),
            partial: false,
        };
        let whisper = Self::usable(&self.whisper);
        let recheck = whisper.is_some() && (self.gpu || language == "auto");
        let mut unsure = None;
        if let Some(parakeet) = Self::usable(&self.parakeet)
            && (parakeet_hears(language) || whisper.is_none())
            && let Ok(Some(said)) = parakeet.hear(sound, &ask)
        {
            let text = tidy(&said.text);
            let trusted = said.sure >= UNSURE_DICTATION && !switched_language(&text, language);
            if !text.is_empty() && (!recheck || trusted) {
                return Ok(text);
            }
            unsure = Some(text);
        }
        let Some(whisper) = whisper else {
            return unsure.ok_or_else(|| self.no_recognizer(language));
        };
        let said = whisper.hear(sound, &ask)?.unwrap_or_default();
        Ok(clean(&said.text, None))
    }

    fn sentence(&self, clip: Clip<'_>) -> Result<Option<String>> {
        let ask = Ask {
            source: clip.source,
            language: clip.language.into(),
            words: clip.words.into(),
            partial: clip.partial,
        };
        let whisper = Self::usable(&self.whisper);
        let checks = whisper.is_some() && self.gpu;
        let recheck = checks || (whisper.is_some() && clip.language == "auto");
        let noisy = !clip.partial && signal_to_noise(clip.sound) < NOISY_DB;
        let by_whisper = |whisper: &dyn Recognize| -> Result<Option<String>> {
            Ok(whisper
                .hear(clip.sound, &ask)?
                .map(|said| clean(&said.text, Some(clip.sound.len()))))
        };
        // Without Whisper, Parakeet tries a language it does not list: better
        // than losing the sentence.
        let parakeet = Self::usable(&self.parakeet)
            .filter(|_| parakeet_hears(clip.language) || whisper.is_none())
            .filter(|_| !(noisy && checks));
        let Some(parakeet) = parakeet else {
            return by_whisper(whisper.ok_or_else(|| self.no_recognizer(clip.language))?);
        };
        let said = match (parakeet.hear(clip.sound, &ask), whisper) {
            (Ok(Some(said)), _) => said,
            (Ok(None), _) => return Ok(None),
            (Err(_), Some(whisper)) => return by_whisper(whisper),
            (Err(error), None) => return Err(error),
        };
        let text = tidy(&said.text);
        let trusted =
            !text.is_empty() && said.sure >= UNSURE && !switched_language(&text, clip.language);
        let silence = text.is_empty() && clip.sound.len() < SHORT_SOUND;
        if clip.partial || trusted || silence || !recheck {
            return Ok(Some(text));
        }
        let second = whisper.and_then(|whisper| by_whisper(whisper).ok().flatten());
        Ok(Some(second.filter(|text| !text.is_empty()).unwrap_or(text)))
    }

    fn live(&self) -> bool {
        true
    }
}

/// The AI service the person connected. It receives the sound of each phrase.
pub struct Online(pub PathBuf);

impl Online {
    fn hear(&self, sound: &[f32], language: &str, words: &str) -> Result<String> {
        let credential = crate::geni::api::load(&self.0)?
            .context("Connect an AI model in Settings, or hear speech on this computer")?;
        let hint = crate::geni::api::SpeechHint {
            language: (language != "auto").then_some(language),
            words,
        };
        crate::geni::api::transcribe(credential, wave(sound)?, hint)
    }
}

impl Ears for Online {
    fn dictation(&self, sound: &[f32], language: &str, words: &str) -> Result<String> {
        Ok(clean(&self.hear(sound, language, words)?, None))
    }

    fn sentence(&self, clip: Clip<'_>) -> Result<Option<String>> {
        ensure!(!clip.partial, "Only finished sentences are sent");
        let text = self.hear(clip.sound, clip.language, clip.words)?;
        Ok(Some(clean(&text, Some(clip.sound.len()))))
    }

    fn live(&self) -> bool {
        false
    }
}

/// The recognizers this computer has, opened once.
pub struct Speech {
    program: PathBuf,
    home: Option<PathBuf>,
    open: Option<(Installed, Arc<Local>)>,
}

impl Speech {
    pub fn new(home: Option<PathBuf>) -> Self {
        Self {
            program: std::env::current_exe().unwrap_or_default(),
            home,
            open: None,
        }
    }

    /// The program that can run as the worker, where it is not this one.
    #[cfg(test)]
    pub fn with_program(mut self, program: PathBuf) -> Self {
        self.program = program;
        self
    }

    /// Looks at the files again, so a finished download works at once.
    pub fn local(&mut self) -> Result<Option<Arc<Local>>> {
        let installed = self.home.as_deref().and_then(catalog::installed);
        let Some(installed) = installed else {
            self.open = None;
            return Ok(None);
        };
        if let Some((known, local)) = &self.open
            && *known == installed
        {
            return Ok(Some(local.clone()));
        }
        let local = Arc::new(Local::open(&self.program, &installed, false)?);
        self.open = Some((installed, local.clone()));
        Ok(Some(local))
    }

    /// The same files for work that nobody waits for, and to fetch them.
    pub fn files(&self) -> Files {
        Files {
            program: self.program.clone(),
            home: self.home.clone(),
        }
    }

    pub fn state(&mut self, language: &str) -> SpeechState {
        match self.local() {
            Ok(Some(local)) => local.state(),
            Ok(None) => catalog::missing(language),
            Err(error) => SpeechState::Failed(error.to_string()),
        }
    }
}

fn tidy(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Drops what a recognizer writes when nobody spoke: punctuation alone, a
/// sound in brackets, or a known invented line in a call's short clip.
fn clean(text: &str, call_samples: Option<usize>) -> String {
    let text = tidy(text);
    let nothing = text
        .chars()
        .all(|c| c.is_whitespace() || ".,!?…-".contains(c));
    let sound = text.starts_with(['[', '(']) && text.ends_with([']', ')']);
    let invented = call_samples.is_some_and(|samples| samples < 3 * RATE)
        && INVENTED.contains(&text.to_lowercase().as_str());
    if nothing || sound || invented {
        String::new()
    } else {
        text
    }
}

/// Whether the text is in another language than the one that was set: for
/// English any accented letter, otherwise mostly letters of another alphabet.
fn switched_language(text: &str, language: &str) -> bool {
    match language {
        "auto" => false,
        "en" => text
            .chars()
            .any(|c| !c.is_ascii() && !"‘’“”–—…".contains(c)),
        code => {
            let letters: Vec<char> = text.chars().filter(|c| c.is_alphabetic()).collect();
            let foreign = letters
                .iter()
                .filter(|c| alphabet(**c) != expected(code))
                .count();
            foreign * 2 > letters.len()
        }
    }
}

#[derive(PartialEq, Eq)]
enum Alphabet {
    Latin,
    Cyrillic,
    Greek,
    Other,
}

fn expected(language: &str) -> Alphabet {
    match language {
        "ru" | "uk" | "bg" => Alphabet::Cyrillic,
        "el" => Alphabet::Greek,
        _ => Alphabet::Latin,
    }
}

fn alphabet(c: char) -> Alphabet {
    match c as u32 {
        0x41..=0x5a | 0x61..=0x7a | 0xaa | 0xba | 0xc0..=0x24f | 0x1e00..=0x1eff => Alphabet::Latin,
        0x400..=0x52f | 0x1c80..=0x1c8f | 0x2de0..=0x2dff | 0xa640..=0xa69f => Alphabet::Cyrillic,
        0x370..=0x3ff | 0x1f00..=0x1fff => Alphabet::Greek,
        _ => Alphabet::Other,
    }
}

/// How far the words stand out from the noise under them, in decibels: the
/// loud moments of the clip against its quietest ones.
fn signal_to_noise(sound: &[f32]) -> f32 {
    let (frames, _) = sound.as_chunks::<512>();
    let mut levels: Vec<f32> = frames
        .iter()
        .map(|frame| super::sound::loudness(frame))
        .collect();
    if levels.len() < 10 {
        return f32::INFINITY;
    }
    levels.sort_by(f32::total_cmp);
    let at = |share: usize| levels[levels.len() * share / 10];
    if at(1) > 0.0 {
        20.0 * (at(9) / at(1)).log10()
    } else {
        f32::INFINITY
    }
}

/// A 16-bit wave file of 16 kHz mono sound.
fn wave(sound: &[f32]) -> Result<Vec<u8>> {
    let mut bytes = super::wave_header(RATE as u32, u32::try_from(sound.len() * 2)?).to_vec();
    for sample in sound {
        let sample = (sample.clamp(-1.0, 1.0) * f32::from(i16::MAX)).round() as i16;
        bytes.extend_from_slice(&sample.to_le_bytes());
    }
    Ok(bytes)
}

#[cfg(test)]
pub mod fixture {
    use super::*;

    /// Hears "one", "two", … in the order the phrases come.
    pub struct Counting(pub std::sync::atomic::AtomicUsize);

    impl Counting {
        pub fn new() -> Self {
            Self(Default::default())
        }

        fn next(&self) -> String {
            let names = ["one", "two", "three", "four", "five", "six"];
            let at = self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            names[at % names.len()].into()
        }
    }

    impl Ears for Counting {
        fn dictation(&self, _: &[f32], _: &str, _: &str) -> Result<String> {
            Ok(self.next())
        }
        fn sentence(&self, clip: Clip<'_>) -> Result<Option<String>> {
            Ok(Some(if clip.partial {
                "so far".into()
            } else {
                self.next()
            }))
        }
        fn live(&self) -> bool {
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use super::library::Said;
    use super::*;
    use std::sync::Mutex;

    /// Answers every clip the same way and remembers that it was asked.
    struct Fixed {
        says: Result<Said, &'static str>,
        asked: Arc<Mutex<Vec<&'static str>>>,
        name: &'static str,
    }

    impl Recognize for Fixed {
        fn state(&self) -> State {
            match self.says {
                Ok(_) => State::Ready,
                Err(reason) => State::Failed(reason.into()),
            }
        }
        fn warm(&self) {}
        fn hear(&self, _: &[f32], _: &Ask) -> Result<Option<Said>> {
            self.asked.lock().unwrap().push(self.name);
            self.says.clone().map(Some).map_err(anyhow::Error::msg)
        }
    }

    struct Bench {
        local: Local,
        asked: Arc<Mutex<Vec<&'static str>>>,
    }

    impl Bench {
        fn new(gpu: bool, parakeet: Option<(&str, f32)>, whisper: Option<&str>) -> Self {
            let asked = Arc::default();
            let make = |name, said: Said| {
                Box::new(Fixed {
                    says: Ok(said),
                    asked: Arc::clone(&asked),
                    name,
                }) as Box<dyn Recognize>
            };
            Self {
                local: Local {
                    parakeet: parakeet.map(|(text, sure)| {
                        let text = text.into();
                        make("parakeet", Said { text, sure })
                    }),
                    whisper: whisper.map(|text| {
                        let text = text.into();
                        make("whisper", Said { text, sure: 1.0 })
                    }),
                    gpu,
                    name: "Both".into(),
                },
                asked,
            }
        }

        fn dictated(&self, language: &str) -> String {
            self.local.dictation(&[0.0; 9_000], language, "").unwrap()
        }

        fn asked(&self) -> Vec<&'static str> {
            std::mem::take(&mut self.asked.lock().unwrap())
        }
    }

    #[test]
    fn whisper_hears_what_parakeet_is_unsure_of_where_that_is_quick() {
        let sure = Bench::new(true, Some(("Send  the file", 0.9)), Some("Send a file."));
        assert_eq!(sure.dictated("en"), "Send the file");
        assert_eq!(sure.asked(), ["parakeet"]);
        let unsure = Bench::new(true, Some(("Send the fire", 0.4)), Some("Send the file."));
        assert_eq!(unsure.dictated("en"), "Send the file.");
        assert_eq!(unsure.asked(), ["parakeet", "whisper"]);
        // On a processor alone Whisper takes seconds for a sentence.
        let slow = Bench::new(false, Some(("Send the fire", 0.4)), Some("Send the file."));
        assert_eq!(slow.dictated("en"), "Send the fire");
        assert_eq!(slow.dictated("auto"), "Send the file.");
        slow.asked();
        assert_eq!(slow.dictated("ja"), "Send the file.");
        assert_eq!(slow.asked(), ["whisper"]);
        // An accented letter in English means that it switched languages.
        let switched = Bench::new(true, Some(("Šalji datoteku", 0.9)), Some("Send the file."));
        assert_eq!(switched.dictated("en"), "Send the file.");
        assert_eq!(switched.dictated("hr"), "Šalji datoteku");
    }

    #[test]
    fn a_language_without_a_recognizer_says_what_to_add() {
        let bench = Bench::new(false, None, None);
        let error = bench.local.dictation(&[0.0; 9_000], "ja", "").unwrap_err();
        assert!(
            error
                .to_string()
                .starts_with("Japanese needs one more download")
        );
        // Parakeet heard silence: that is an answer.
        let quiet = Bench::new(false, Some(("", 0.0)), None);
        assert_eq!(quiet.dictated("en"), "");
    }

    #[test]
    fn a_noisy_line_in_a_call_goes_to_whisper_first() {
        let clip = |sound| Clip {
            source: Source::Them,
            sound,
            language: "en",
            words: "",
            partial: false,
        };
        let bench = Bench::new(true, Some(("Yes", 0.9)), Some("Yes, on Friday."));
        // Words and gaps alike: noise fills the gaps.
        let noisy = vec![0.1; RATE * 2];
        let heard = bench.local.sentence(clip(&noisy)).unwrap();
        assert_eq!(heard.as_deref(), Some("Yes, on Friday."));
        assert_eq!(bench.asked(), ["whisper"]);
        let clear: Vec<f32> = (0..RATE * 2)
            .map(|at| if at % 8_192 < 4_096 { 0.1 } else { 0.0001 })
            .collect();
        let heard = bench.local.sentence(clip(&clear)).unwrap();
        assert_eq!(heard.as_deref(), Some("Yes"));
        assert_eq!(bench.asked(), ["parakeet"]);
        // A caption of an unfinished sentence stays with the quick one.
        let live = Clip {
            partial: true,
            ..clip(&noisy)
        };
        assert_eq!(bench.local.sentence(live).unwrap().as_deref(), Some("Yes"));
    }

    #[test]
    fn invented_lines_and_sounds_are_dropped_but_dictated_words_stay() {
        assert_eq!(clean("[Music]", None), "");
        assert_eq!(clean(" … ", None), "");
        assert_eq!(clean("Thank you.", Some(RATE)), "");
        assert_eq!(clean("Thank you.", Some(RATE * 4)), "Thank you.");
        assert_eq!(clean("Thank  you.", None), "Thank you.");
        assert!(switched_language("Привет, как дела", "hr"));
        assert!(!switched_language("Привет, как дела", "ru"));
        assert!(!switched_language("It’s fine…", "en"));
        assert!(!switched_language("Πού είσαι", "auto"));
    }

    /// Runs the engine installed on this computer on a wave file. It opens no
    /// microphone and sends nothing.
    #[test]
    #[ignore = "needs TOGLE_SPEECH_WAVE and TOGLE_SPEECH_PROGRAM"]
    fn the_installed_engine_hears_a_wave_file() -> Result<()> {
        let path = |name| std::env::var_os(name).map(PathBuf::from).context(name);
        let bytes = std::fs::read(path("TOGLE_SPEECH_WAVE")?)?;
        let data = bytes.windows(4).position(|name| name == b"data");
        let sound: Vec<f32> = bytes[data.context("No sound")? + 8..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|sample| f32::from(i16::from_le_bytes(*sample)) / 32_768.0)
            .collect();
        let mut speech = Speech::new(home()).with_program(path("TOGLE_SPEECH_PROGRAM")?);
        let local = speech.local()?.context("Nothing is installed")?;
        for recognizer in [&local.parakeet, &local.whisper].into_iter().flatten() {
            for partial in [true, false] {
                let started = std::time::Instant::now();
                let ask = Ask {
                    source: Source::Dictation,
                    language: "en".into(),
                    words: "Togle, Debezium".into(),
                    partial,
                };
                let said = recognizer.hear(&sound, &ask)?.context("replaced")?;
                println!("{:?} {:.2} {}", started.elapsed(), said.sure, said.text);
            }
        }
        println!("{:?}", local.state());
        println!("dictation: {}", local.dictation(&sound, "en", "")?);
        Ok(())
    }
}
