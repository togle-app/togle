//! Keyboard shortcuts: the ones that work from every app and can be changed,
//! and the ones inside Togle.
use super::{Launcher, show};
use eframe::egui::Context;
use togle_native_terminal::{
    pages::settings::{Block, End, Line, Row},
    view::{block, flow},
};

/// The key that starts a command, as this system names it.
const COMMAND: &str = if cfg!(target_os = "macos") {
    "⌘"
} else {
    "Ctrl"
};

/// What the keys do while Togle is in front.
fn inside() -> [(&'static str, String); 12] {
    let command = |keys: &str| format!("{COMMAND} {keys}");
    [
        ("Search and commands", command("K")),
        ("Ask Geni", "Alt G".into()),
        (
            "Today, Tasks, Sessions, Inbox, Calendar, Devices",
            "Alt 1–6".into(),
        ),
        ("Close panel or leave focus mode", "Esc".into()),
        ("Commands in terminal", command("Shift P")),
        ("Split right", command("Shift D")),
        ("Split down", command("Shift E")),
        ("Focus terminal", command("Shift M")),
        ("Find in terminal", command("Shift F")),
        ("Bigger or smaller text in a terminal", command("+ / −")),
        ("Usual text size in a terminal", command("0")),
        ("Command history", "↑ / ↓".into()),
    ]
}

impl Launcher {
    pub(super) fn show_keys(&mut self, ctx: &Context) -> bool {
        let mut page = Vec::new();
        let mut desktop: Block<bool> = Block::new("Desktop shortcuts");
        // Without voice typing the tray holds the key of the quick task, and
        // nobody can change it.
        #[cfg(windows)]
        if self.voice.is_none() {
            let keys = End::Keys("Ctrl Shift F10".into());
            desktop = desktop.line(Row::new("Quick task").end(keys));
        }
        if let Some(voice) = &mut self.voice {
            let keys = flow("desktop-keys", |ui| voice.key_settings(ui));
            desktop = desktop.line(Line::Own(block().kid(keys)));
        }
        #[cfg(target_os = "linux")]
        if let Some(alerts) = &self.desktop_alerts {
            desktop = desktop.line(alerts.quick_task_row());
        }
        if !desktop.is_empty() {
            page.push(desktop.into());
        }
        let inside = inside().map(|(name, keys)| Row::new(name).end(End::Keys(keys)).into());
        page.push(Block::new("Inside Togle").lines(inside).into());
        // Only the key that a desktop on Linux gives can be pressed here.
        let (pressed, close) = show::<bool>(ctx, &mut self.settings.place, page);
        for on in pressed {
            #[cfg(target_os = "linux")]
            if let Some(alerts) = &mut self.desktop_alerts {
                alerts.set_quick_task_key(ctx, on);
            }
            #[cfg(not(target_os = "linux"))]
            let _ = on;
        }
        close
    }
}
