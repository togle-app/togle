//! What the voice keys and the bar remember on this computer.
use super::bar::Place;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::path::{Path, PathBuf};
use togle_native_terminal::{
    theme::save_desktop_setting,
    ui::keys::{Hotkey, KeyRow, Keys},
};

/// A code editor uses the same key. The person hears about it once.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Offer {
    pub key: String,
    /// "VS Code".
    pub editor: String,
    pub answered: bool,
}

/// None leaves a key as it comes, and an empty one is turned off.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    talk: Option<String>,
    show: Option<String>,
    task: Option<String>,
    offer: Option<Offer>,
}

pub struct KeySet {
    file: PathBuf,
    dev: bool,
    saved: Saved,
}

fn read<T: DeserializeOwned>(file: &Path) -> Option<T> {
    serde_json::from_slice(&std::fs::read(file).ok()?).ok()
}

impl KeySet {
    /// `dev` is the build that runs beside the installed app.
    pub fn open(folder: &Path, dev: bool) -> Self {
        let file = folder.join("desktop-keys.json");
        Self {
            saved: read(&file).unwrap_or_default(),
            file,
            dev,
        }
    }

    fn place(&mut self, what: Hotkey) -> &mut Option<String> {
        match what {
            Hotkey::Talk => &mut self.saved.talk,
            Hotkey::Show => &mut self.saved.show,
            Hotkey::Task => &mut self.saved.task,
        }
    }

    pub fn of(&self, what: Hotkey) -> Option<Keys> {
        let saved = match what {
            Hotkey::Talk => &self.saved.talk,
            Hotkey::Show => &self.saved.show,
            Hotkey::Task => &self.saved.task,
        };
        match saved.as_deref() {
            None => Some(what.default_keys(self.dev)),
            Some("") => None,
            // A file from somewhere else must not take a letter from every
            // app.
            Some(saved) => Some(Keys::parse(saved)).filter(|keys| keys.problem().is_none()),
        }
    }

    pub fn row(&self, what: Hotkey, taken: bool) -> KeyRow {
        KeyRow {
            what,
            keys: self.of(what),
            default: what.default_keys(self.dev),
            taken,
        }
    }

    /// Why these keys can't be used, as far as Togle knows itself.
    pub fn refuses(&self, what: Hotkey, keys: &Keys) -> Option<String> {
        if let Some(problem) = keys.problem() {
            return Some(problem.into());
        }
        let other = Hotkey::ALL
            .into_iter()
            .find(|other| *other != what && self.of(*other).as_ref() == Some(keys))?;
        Some(format!(
            "{keys} is already the shortcut for \"{}\".",
            other.label()
        ))
    }

    pub fn set(&mut self, what: Hotkey, keys: Option<&Keys>) -> Result<(), String> {
        let default = what.default_keys(self.dev);
        let value = match keys {
            Some(keys) if *keys == default => None,
            Some(keys) => Some(keys.to_string()),
            None => Some(String::new()),
        };
        let before = std::mem::replace(self.place(what), value);
        self.save().inspect_err(|_| *self.place(what) = before)
    }

    fn save(&self) -> Result<(), String> {
        let text = serde_json::to_string(&self.saved).map_err(|error| error.to_string())?;
        save_desktop_setting(&self.file, &text)
            .map_err(|_| "Could not save the shortcut. Check free disk space.".into())
    }

    /// The person has not answered yet.
    pub fn offer(&self) -> Option<&Offer> {
        self.saved.offer.as_ref().filter(|offer| !offer.answered)
    }

    /// Returns whether this is news: it is said once ever.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn offer_change(&mut self, keys: &Keys, editor: &str) -> bool {
        let debugger = keys.alone() && matches!(keys.key.as_str(), "F8" | "F9" | "F10");
        if !debugger || self.saved.offer.is_some() {
            return false;
        }
        self.saved.offer = Some(Offer {
            key: keys.to_string(),
            editor: editor.into(),
            answered: false,
        });
        let _ = self.save();
        true
    }

    pub fn answer_offer(&mut self) {
        if let Some(offer) = &mut self.saved.offer {
            offer.answered = true;
            let _ = self.save();
        }
    }
}

/// Where the person put the voice bar.
pub struct BarPlace {
    file: PathBuf,
    pub place: Option<Place>,
}

impl BarPlace {
    pub fn open(folder: &Path) -> Self {
        let file = folder.join("voice-bar.json");
        Self {
            place: read::<Place>(&file).filter(Place::valid),
            file,
        }
    }

    pub fn save(&self) {
        if let Some(place) = &self.place
            && let Ok(text) = serde_json::to_string(place)
        {
            let _ = save_desktop_setting(&self.file, &text);
        }
    }
}

/// Code editors that use F8 to F10 for their debugger, by the name of their
/// program.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn code_editor(program: &str) -> Option<&'static str> {
    let name = program.to_lowercase();
    Some(match name.as_str() {
        "code" | "code - insiders" => "VS Code",
        "codium" | "vscodium" => "VSCodium",
        "cursor" => "Cursor",
        "windsurf" => "Windsurf",
        "devenv" => "Visual Studio",
        _ => match name.strip_suffix("64").unwrap_or(&name) {
            "idea" => "IntelliJ IDEA",
            "pycharm" => "PyCharm",
            "webstorm" => "WebStorm",
            "phpstorm" => "PhpStorm",
            "rider" => "Rider",
            "clion" => "CLion",
            "goland" => "GoLand",
            "rubymine" => "RubyMine",
            "datagrip" => "DataGrip",
            "dataspell" => "DataSpell",
            "rustrover" => "RustRover",
            "aqua" => "Aqua",
            "writerside" => "Writerside",
            "studio" => "Android Studio",
            _ => return None,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Rect, pos2, vec2};

    #[test]
    fn keys_come_back_and_clash_with_a_reason() {
        let folder = tempfile::tempdir().unwrap();
        let mut keys = KeySet::open(folder.path(), false);
        assert_eq!(keys.of(Hotkey::Talk).unwrap().to_string(), "F9");
        let wanted = Keys::parse("Ctrl+Alt+Shift+K");
        keys.set(Hotkey::Talk, Some(&wanted)).unwrap();
        keys.set(Hotkey::Task, None).unwrap();
        let keys = KeySet::open(folder.path(), false);
        assert_eq!(keys.of(Hotkey::Talk), Some(wanted.clone()));
        assert_eq!(keys.of(Hotkey::Task), None);
        let clash = keys.refuses(Hotkey::Show, &wanted).unwrap();
        assert_eq!(
            clash,
            "Ctrl+Alt+Shift+K is already the shortcut for \"Talk\"."
        );
        assert_eq!(keys.refuses(Hotkey::Talk, &wanted), None);
        assert!(keys.refuses(Hotkey::Show, &Keys::parse("K")).is_some());
        // A changed file can't take a letter from every app.
        let file = folder.path().join("desktop-keys.json");
        std::fs::write(&file, r#"{"talk":"A","show":"Ctrl+Shift+F8"}"#).unwrap();
        let keys = KeySet::open(folder.path(), false);
        assert_eq!(keys.of(Hotkey::Talk), None);
        assert!(keys.of(Hotkey::Show).is_some());
    }

    #[test]
    fn a_code_editor_is_mentioned_once_ever() {
        let folder = tempfile::tempdir().unwrap();
        let mut keys = KeySet::open(folder.path(), false);
        assert!(!keys.offer_change(&Keys::parse("Ctrl+Shift+F9"), "VS Code"));
        assert!(keys.offer_change(&Keys::parse("F9"), "VS Code"));
        assert!(!keys.offer_change(&Keys::parse("F8"), "Rider"));
        assert_eq!(keys.offer().unwrap().key, "F9");
        keys.answer_offer();
        let mut keys = KeySet::open(folder.path(), false);
        assert!(keys.offer().is_none());
        assert!(!keys.offer_change(&Keys::parse("F8"), "Rider"));
        assert_eq!(code_editor("Code"), Some("VS Code"));
        assert_eq!(code_editor("rider64"), Some("Rider"));
        assert_eq!(code_editor("notepad"), None);
    }

    #[test]
    fn the_bar_stays_where_it_was_put() {
        let folder = tempfile::tempdir().unwrap();
        let mut bar = BarPlace::open(folder.path());
        assert_eq!(bar.place, None);
        let area = Rect::from_min_size(pos2(0., 0.), vec2(1000., 800.));
        bar.place = Some(Place::of("one", area, pos2(250., 400.)));
        bar.save();
        assert_eq!(BarPlace::open(folder.path()).place, bar.place);
        let file = folder.path().join("voice-bar.json");
        std::fs::write(file, r#"{"screen":"one","x":4.0,"y":0.5}"#).unwrap();
        assert_eq!(BarPlace::open(folder.path()).place, None);
    }
}
