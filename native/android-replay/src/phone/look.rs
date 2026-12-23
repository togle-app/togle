//! How terminals look on this phone. The choice is no secret, so it is a small
//! file of its own, and terminals have it from the first frame on.
use anyhow::Result;
use eframe::egui::Context;
use std::{fs, io::Write as _, path::Path};
use togle_native_terminal::terminal_look::TerminalLook;

const FILE: &str = "terminal-look";

pub(super) fn restore(store: &Path, ctx: &Context) {
    let text = fs::read_to_string(store.join(FILE)).unwrap_or_default();
    TerminalLook::read(&text).set(ctx);
}

pub(super) fn keep(store: &Path, ctx: &Context) -> Result<()> {
    fs::create_dir_all(store)?;
    let mut file = tempfile::NamedTempFile::new_in(store)?;
    file.write_all(TerminalLook::of(ctx).text().as_bytes())?;
    file.persist(store.join(FILE))?;
    Ok(())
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
}
