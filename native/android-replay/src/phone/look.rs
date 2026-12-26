//! How the app and its terminals look on this phone. The choices are no secret,
//! so each is a small file of its own that counts from the first frame on.
use anyhow::Result;
use eframe::egui::{Context, Theme};
use std::{fs, io::Write as _, path::Path};
use togle_native_terminal::{pages::settings::Appearance, terminal_look::TerminalLook};

const FILE: &str = "terminal-look";
const APP: &str = "app-look";

pub(super) fn restore(store: &Path, ctx: &Context) {
    let text = fs::read_to_string(store.join(FILE)).unwrap_or_default();
    TerminalLook::read(&text).set(ctx);
}

pub(super) fn keep(store: &Path, ctx: &Context) -> Result<()> {
    write(store, FILE, &TerminalLook::of(ctx).text())
}

fn write(store: &Path, name: &str, text: &str) -> Result<()> {
    fs::create_dir_all(store)?;
    let mut file = tempfile::NamedTempFile::new_in(store)?;
    file.write_all(text.as_bytes())?;
    file.persist(store.join(name))?;
    Ok(())
}

/// How the whole app looks, and whether screenshots leave it out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct AppChoice {
    pub look: Appearance,
    pub hidden: bool,
}

impl Default for AppChoice {
    fn default() -> Self {
        Self {
            look: Appearance::System,
            hidden: false,
        }
    }
}

impl AppChoice {
    pub fn read(store: &Path) -> Self {
        let text = fs::read_to_string(store.join(APP)).unwrap_or_default();
        let mut words = text.split_whitespace();
        let look = match words.next() {
            Some("light") => Appearance::Light,
            Some("dark") => Appearance::Dark,
            _ => Appearance::System,
        };
        Self {
            look,
            hidden: words.next() == Some("hidden"),
        }
    }

    pub fn keep(self, store: &Path) -> Result<()> {
        let look = match self.look {
            Appearance::Light => "light",
            Appearance::Dark => "dark",
            Appearance::System => "system",
        };
        let shown = if self.hidden { "hidden" } else { "shown" };
        write(store, APP, &format!("{look} {shown}"))
    }

    /// None follows the phone.
    pub fn theme(self) -> Option<Theme> {
        match self.look {
            Appearance::Light => Some(Theme::Light),
            Appearance::Dark => Some(Theme::Dark),
            Appearance::System => None,
        }
    }

    /// Android draws the clock over the page, so it needs to know the look.
    /// It also keeps the app out of screenshots.
    #[cfg(target_os = "android")]
    pub fn apply(self, app: &winit::platform::android::activity::AndroidApp) {
        let look = match self.look {
            Appearance::System => 0,
            Appearance::Light => 1,
            Appearance::Dark => 2,
        };
        let told = crate::activity::call(app, |env, activity| {
            let choice = [
                jni::objects::JValue::Int(look),
                jni::objects::JValue::Bool(self.hidden.into()),
            ];
            env.call_method(activity, "applyChoice", "(IZ)V", &choice)?
                .v()
        });
        if let Err(error) = told {
            log::warn!("Android did not take the look of the app: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use togle_native_terminal::terminal_look::{Scheme, Shade};

    #[test]
    fn the_phone_keeps_the_look_of_its_terminals() {
        let folder = tempfile::tempdir().unwrap();
        let store = folder.path().join("devices");
        let look = || {
            let ctx = Context::default();
            restore(&store, &ctx);
            TerminalLook::of(&ctx)
        };
        assert_eq!(look(), TerminalLook::default());
        let chosen = TerminalLook {
            scheme: Scheme::Solarized,
            shade: Shade::Dark,
            size: Some(11.),
        };
        let ctx = Context::default();
        chosen.set(&ctx);
        keep(&store, &ctx).unwrap();
        assert_eq!(look(), chosen);
        fs::write(store.join(FILE), [0xff, 0xfe]).unwrap();
        assert_eq!(look(), TerminalLook::default(), "a damaged file");
    }

    #[test]
    fn the_phone_keeps_the_look_of_the_app() {
        let folder = tempfile::tempdir().unwrap();
        let store = folder.path().join("devices");
        assert_eq!(AppChoice::read(&store), AppChoice::default());
        assert_eq!(AppChoice::default().theme(), None, "it follows the phone");
        for look in Appearance::ALL {
            for hidden in [false, true] {
                let chosen = AppChoice { look, hidden };
                chosen.keep(&store).unwrap();
                assert_eq!(AppChoice::read(&store), chosen);
            }
        }
        fs::write(store.join(APP), [0xff, 0xfe]).unwrap();
        assert_eq!(AppChoice::read(&store), AppChoice::default(), "damaged");
    }
}
