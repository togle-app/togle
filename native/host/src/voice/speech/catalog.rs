//! Which speech files belong on this computer, and which are there.
//!
//! The engine is whisper.cpp's own release build. Its Parakeet library hears
//! 25 European languages, its Whisper library hears the others.
use serde::Deserialize;
use std::path::{Path, PathBuf};
use togle_session::voice::SpeechState;

/// The languages Parakeet TDT 0.6B v3 hears. It finds out which one by itself.
const PARAKEET_LANGUAGES: &[&str] = &[
    "bg", "hr", "cs", "da", "nl", "en", "et", "fi", "fr", "de", "el", "hu", "it", "lv", "lt", "mt",
    "pl", "pt", "ro", "ru", "sk", "sl", "es", "sv", "uk",
];

pub fn parakeet_hears(language: &str) -> bool {
    language == "auto" || PARAKEET_LANGUAGES.contains(&language)
}

/// An engine build: the folder in its archive with the libraries, their file
/// names and the size of the download.
pub struct Build {
    pub id: &'static str,
    folder: &'static str,
    parakeet: &'static str,
    whisper: &'static str,
    /// Loads the compute backends, where they are separate libraries.
    backends: Option<&'static str>,
    pub gpu: bool,
    pub bytes: u64,
}

const BUILDS: &[Build] = &[
    Build {
        id: "win-cuda",
        folder: "Release",
        parakeet: "parakeet.dll",
        whisper: "whisper.dll",
        backends: Some("ggml.dll"),
        gpu: true,
        bytes: 684_913_404,
    },
    Build {
        id: "win-cpu",
        folder: "Release",
        parakeet: "parakeet.dll",
        whisper: "whisper.dll",
        backends: Some("ggml.dll"),
        gpu: false,
        bytes: 8_928_640,
    },
    Build {
        id: "win-arm64",
        folder: "Release",
        parakeet: "parakeet.dll",
        whisper: "whisper.dll",
        backends: Some("ggml.dll"),
        gpu: false,
        bytes: 4_371_193,
    },
    Build {
        id: "linux-x64",
        folder: "whisper-bin-ubuntu-x64",
        parakeet: "libparakeet.so",
        whisper: "libwhisper.so",
        backends: Some("libggml.so"),
        gpu: false,
        bytes: 10_364_195,
    },
    Build {
        id: "linux-arm64",
        folder: "whisper-bin-ubuntu-arm64",
        parakeet: "libparakeet.so",
        whisper: "libwhisper.so",
        backends: Some("libggml.so"),
        gpu: false,
        bytes: 4_608_377,
    },
    // One library for Apple silicon and Intel with both sets of functions.
    Build {
        id: "mac",
        folder: "build-apple/whisper.xcframework/macos-arm64_x86_64/whisper.framework/Versions/A",
        parakeet: "whisper",
        whisper: "whisper",
        backends: None,
        gpu: true,
        bytes: 65_816_082,
    },
];

pub struct Model {
    pub id: &'static str,
    pub name: &'static str,
    file: &'static str,
    pub bytes: u64,
}

pub const PARAKEET: Model = Model {
    id: "parakeet",
    name: "Parakeet",
    file: "ggml-parakeet-tdt-0.6b-v3-q8_0.bin",
    bytes: 668_757_119,
};
/// The most accurate one first.
const WHISPER: &[Model] = &[
    Model {
        id: "whisper-turbo",
        name: "Whisper large-v3-turbo",
        file: "ggml-large-v3-turbo-q5_0.bin",
        bytes: 574_041_195,
    },
    Model {
        id: "whisper-small",
        name: "Whisper small",
        file: "ggml-small-q5_1.bin",
        bytes: 190_085_487,
    },
    Model {
        id: "whisper-base",
        name: "Whisper base",
        file: "ggml-base.bin",
        bytes: 147_951_465,
    },
];

/// The build this computer would download. A graphics card is only known
/// once someone installs, so this counts the build for the processor.
pub fn build_here() -> Option<&'static Build> {
    let id = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "aarch64") => "win-arm64",
        ("windows", _) => "win-cpu",
        ("linux", "x86_64") => "linux-x64",
        ("linux", "aarch64") => "linux-arm64",
        ("macos", _) => "mac",
        _ => return None,
    };
    BUILDS.iter().find(|build| build.id == id)
}

/// The models a language needs. On a graphics card Whisper turbo checks what
/// Parakeet is unsure of. A processor takes seconds for each sentence there,
/// so it gets Whisper only for the languages Parakeet does not hear.
pub fn models_for(language: &str, gpu: bool) -> Vec<&'static Model> {
    let whisper = if gpu {
        Some(&WHISPER[0])
    } else if language == "auto" || !parakeet_hears(language) {
        Some(&WHISPER[1])
    } else {
        None
    };
    parakeet_hears(language)
        .then_some(&PARAKEET)
        .into_iter()
        .chain(whisper)
        .collect()
}

/// A model on this computer and the library that runs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recipe {
    pub library: PathBuf,
    pub backends: Option<PathBuf>,
    pub model: PathBuf,
    pub gpu: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installed {
    pub parakeet: Option<Recipe>,
    pub whisper: Option<Recipe>,
    pub gpu: bool,
    /// "Parakeet and Whisper large-v3-turbo · GPU"
    pub name: String,
}

#[derive(Deserialize)]
struct Record {
    engine: String,
    dir: String,
    #[serde(default)]
    models: Vec<String>,
}

/// Where the engine and the models are kept. Both editions of Togle use the
/// same files: they take about 2 GB.
pub fn home() -> Option<PathBuf> {
    let folder = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty());
    if let Some(home) = folder("TOGLE_SPEECH_HOME") {
        return Some(home.into());
    }
    if cfg!(windows) {
        return folder("LOCALAPPDATA").map(|base| PathBuf::from(base).join("togle").join("speech"));
    }
    let user = folder("HOME").map(PathBuf::from);
    if cfg!(target_os = "macos") {
        return user.map(|home| home.join("Library/Application Support/togle/speech"));
    }
    folder("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| user.map(|home| home.join(".local/share")))
        .map(|base| base.join("togle").join("speech"))
}

/// What is ready to run. A file cut short by a broken download does not
/// count: loading it would crash the engine.
pub fn installed(home: &Path) -> Option<Installed> {
    complete(home, |path| Some(std::fs::metadata(path).ok()?.len()))
}

fn complete(home: &Path, size: impl Fn(&Path) -> Option<u64>) -> Option<Installed> {
    let record = std::fs::read(home.join("installed.json")).ok()?;
    let record: Record = serde_json::from_slice(&record).ok()?;
    let plain = Path::new(&record.dir)
        .components()
        .all(|part| matches!(part, std::path::Component::Normal(_)));
    let build = BUILDS.iter().find(|build| build.id == record.engine)?;
    if !plain || record.dir.is_empty() {
        return None;
    }
    let folder = home.join(&record.dir).join(build.folder);
    let recipe = |library: &str, model: &Model| {
        let recipe = Recipe {
            library: folder.join(library),
            backends: build.backends.map(|file| folder.join(file)),
            model: home.join("models").join(model.file),
            gpu: build.gpu,
        };
        let complete = record.models.iter().any(|id| id == model.id)
            && recipe.library.is_file()
            && recipe.backends.as_ref().is_none_or(|file| file.is_file())
            && size(&recipe.model) == Some(model.bytes);
        complete.then_some(recipe)
    };
    let parakeet = recipe(build.parakeet, &PARAKEET);
    let whisper = WHISPER
        .iter()
        .find_map(|model| Some((recipe(build.whisper, model)?, model.name)));
    let names: Vec<_> = parakeet
        .as_ref()
        .map(|_| PARAKEET.name)
        .into_iter()
        .chain(whisper.as_ref().map(|(_, name)| *name))
        .collect();
    if names.is_empty() {
        return None;
    }
    Some(Installed {
        name: format!(
            "{} · {}",
            names.join(" and "),
            if build.gpu { "GPU" } else { "CPU" }
        ),
        parakeet,
        whisper: whisper.map(|(recipe, _)| recipe),
        gpu: build.gpu,
    })
}

/// What a person has to download for this language.
pub fn missing(language: &str) -> SpeechState {
    let Some(build) = build_here() else {
        return SpeechState::Failed("Speech recognition has no build for this computer.".into());
    };
    let models = models_for(language, build.gpu);
    SpeechState::Missing {
        bytes: build.bytes + models.iter().map(|model| model.bytes).sum::<u64>(),
        what: models.iter().map(|model| model.name.to_owned()).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_language_gets_the_models_that_hear_it() {
        let ids = |language, gpu| {
            models_for(language, gpu)
                .iter()
                .map(|model| model.id)
                .collect::<Vec<_>>()
        };
        assert_eq!(ids("en", false), ["parakeet"]);
        assert_eq!(ids("en", true), ["parakeet", "whisper-turbo"]);
        assert_eq!(ids("auto", false), ["parakeet", "whisper-small"]);
        assert_eq!(ids("ja", false), ["whisper-small"]);
        assert_eq!(ids("ja", true), ["whisper-turbo"]);
    }

    #[test]
    fn only_complete_files_inside_the_speech_folder_are_used() {
        let folder = tempfile::tempdir().unwrap();
        let home = folder.path();
        assert_eq!(installed(home), None);
        let release = home.join("engine").join("Release");
        std::fs::create_dir_all(&release).unwrap();
        for file in ["parakeet.dll", "whisper.dll", "ggml.dll"] {
            std::fs::write(release.join(file), b"library").unwrap();
        }
        let record = |engine: &str, dir: &str| {
            let models = ["parakeet", "whisper-turbo"];
            let text = serde_json::json!({"engine": engine, "dir": dir, "models": models});
            std::fs::write(home.join("installed.json"), text.to_string()).unwrap();
        };
        let sizes = |parakeet: u64| {
            move |path: &Path| {
                let name = path.file_name()?.to_str()?;
                Some(if name == PARAKEET.file {
                    parakeet
                } else {
                    WHISPER[0].bytes
                })
            }
        };
        record("win-cuda", "engine");
        let found = complete(home, sizes(PARAKEET.bytes)).unwrap();
        assert_eq!(found.name, "Parakeet and Whisper large-v3-turbo · GPU");
        let parakeet = found.parakeet.unwrap();
        assert!(parakeet.gpu && parakeet.library.ends_with("Release/parakeet.dll"));
        assert!(
            found
                .whisper
                .unwrap()
                .library
                .ends_with("Release/whisper.dll")
        );

        // A model cut short by a broken download would crash the engine.
        let found = complete(home, sizes(5)).unwrap();
        assert_eq!(found.parakeet, None);
        assert_eq!(found.name, "Whisper large-v3-turbo · GPU");
        assert_eq!(installed(home), None);

        for (engine, dir) in [
            ("win-cuda", "../engine"),
            ("win-cuda", ""),
            ("other", "engine"),
        ] {
            record(engine, dir);
            assert_eq!(complete(home, sizes(PARAKEET.bytes)), None);
        }
    }

    #[test]
    fn a_download_names_its_files_and_size() {
        let SpeechState::Missing { what, bytes } = missing("en") else {
            panic!("this computer has a build");
        };
        assert_eq!(what[0], "Parakeet");
        assert!(bytes > PARAKEET.bytes);
    }
}
