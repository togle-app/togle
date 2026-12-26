//! The folders that someone keeps at hand. Only this window knows them, and a
//! pin starts nothing by itself.
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use togle_native_terminal::theme;
use togle_session::project_key;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::launcher) struct Pin {
    /// None is this computer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    /// Of a paired computer it is the path inside the folder that this one
    /// shares.
    pub path: String,
    /// The account whose agents someone wants there first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
}

impl Pin {
    fn is(&self, device: Option<&str>, path: &str) -> bool {
        self.device.as_deref() == device && same(device, &self.path, path)
    }
}

/// Whether two paths lead to the same folder there.
pub(in crate::launcher) fn same(device: Option<&str>, one: &str, other: &str) -> bool {
    match device {
        None => project_key(one) == project_key(other),
        Some(_) => one.trim_end_matches('/') == other.trim_end_matches('/'),
    }
}

#[derive(Default)]
pub(in crate::launcher) struct Pins {
    file: Option<PathBuf>,
    list: Vec<Pin>,
}

impl Pins {
    pub fn load() -> Self {
        let home = togle_native_host::dev_home().ok();
        Self::read(home.map(|home| home.join("desktop-pinned-folders")))
    }

    fn read(file: Option<PathBuf>) -> Self {
        let text = file.as_ref().and_then(|file| std::fs::read(file).ok());
        let list = text.and_then(|text| serde_json::from_slice(&text).ok());
        Self {
            file,
            list: list.unwrap_or_default(),
        }
    }

    pub fn all(&self) -> &[Pin] {
        &self.list
    }

    /// Those on one computer, in the order in which someone pinned them.
    pub fn on<'a>(&'a self, device: Option<&'a str>) -> impl Iterator<Item = &'a Pin> {
        let pins = self.list.iter();
        pins.filter(move |pin| pin.device.as_deref() == device)
    }

    pub fn find(&self, device: Option<&str>, path: &str) -> Option<&Pin> {
        self.list.iter().find(|pin| pin.is(device, path))
    }

    /// Pins a folder. One that is pinned already only gets the account.
    pub fn pin(&mut self, new: Pin) {
        let place = |pin: &&mut Pin| pin.is(new.device.as_deref(), &new.path);
        match self.list.iter_mut().find(place) {
            Some(pin) => pin.account = new.account,
            None => self.list.push(new),
        }
        self.keep();
    }

    pub fn unpin(&mut self, device: Option<&str>, path: &str) {
        self.list.retain(|pin| !pin.is(device, path));
        self.keep();
    }

    fn keep(&self) {
        if let Some(file) = &self.file
            && let Ok(text) = serde_json::to_string(&self.list)
        {
            let _ = theme::save_desktop_setting(file, &text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pin(device: Option<&str>, path: &str, account: &str) -> Pin {
        Pin {
            device: device.map(str::to_owned),
            path: path.into(),
            account: Some(account.into()),
        }
    }

    #[test]
    fn pins_come_back_after_a_restart_and_stay_on_their_computer() {
        let root = tempfile::tempdir().unwrap();
        let file = Some(root.path().join("pins"));
        let mut pins = Pins::read(file.clone());
        pins.pin(pin(None, "/work/shop", "Work"));
        pins.pin(pin(Some("vps"), "shop", "Work"));
        // The same folder once more only changes the account.
        pins.pin(pin(None, "/work/shop/", "Personal"));
        let back = Pins::read(file.clone());
        assert_eq!(back.all().len(), 2);
        let shop = back.find(None, "/work/shop").unwrap();
        assert_eq!(shop.account.as_deref(), Some("Personal"));
        assert_eq!(back.on(Some("vps")).count(), 1);
        assert!(back.find(Some("laptop"), "shop").is_none());

        pins.unpin(Some("vps"), "shop/");
        let back = Pins::read(file.clone());
        assert_eq!(back.all(), [pin(None, "/work/shop", "Personal")]);
        std::fs::write(file.as_ref().unwrap(), "no list").unwrap();
        assert!(Pins::read(file).all().is_empty());
    }
}
