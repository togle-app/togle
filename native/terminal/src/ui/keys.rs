//! The keys that work from every app: how they are written, which ones can be
//! used, and the rows in Settings that change them.
use super::Density;
use crate::{
    theme::palette,
    view::{Look, block, btn, colors, flex, show_flow, small, strong},
};
use egui::{
    Event, EventFilter, FontId, Id, Key, Modifiers, Response, Sense, Stroke, StrokeKind, Ui, Vec2,
    WidgetInfo, WidgetType, vec2,
};
use std::fmt;
use taffy::prelude::{AlignItems, JustifyContent};

/// What a key does, whichever app is in front.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Hotkey {
    /// Speak, and the words go where the cursor is.
    Talk,
    /// A part of the screen, drawn on while speaking.
    Show,
    /// The box that starts a task.
    Task,
}

impl Hotkey {
    pub const ALL: [Self; 3] = [Self::Talk, Self::Show, Self::Task];

    pub fn label(self) -> &'static str {
        match self {
            Self::Talk => "Talk",
            Self::Show => "Show",
            Self::Task => "Task",
        }
    }

    /// Its name in Settings.
    pub fn title(self) -> &'static str {
        match self {
            Self::Talk => "Dictate",
            Self::Show => "Show and talk",
            Self::Task => "Quick task",
        }
    }

    /// What the keys do, for Settings.
    pub fn about(self) -> &'static str {
        match self {
            Self::Talk => "Speak, and the words go where the cursor is.",
            Self::Show => "Draw on a part of the screen while you speak.",
            Self::Task => "Start a task from any app.",
        }
    }

    /// A Dev build runs beside the installed app, which has the plain keys.
    pub fn default_keys(self, dev: bool) -> Keys {
        let key = match self {
            Self::Talk => "F9",
            Self::Show => "F8",
            Self::Task => "F10",
        };
        Keys {
            ctrl: dev,
            shift: dev,
            key: key.into(),
            ..Keys::default()
        }
    }
}

/// Keys pressed together, as Settings writes them: "Ctrl+Alt+Space".
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Keys {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// The Windows key, or Command on a Mac.
    pub system: bool,
    /// Empty while only the others are down.
    pub key: String,
}

/// Keys besides letters, digits and F keys: their name, egui's key and the
/// number Windows gives them.
const NAMED: &[(&str, Key, u16)] = &[
    ("Space", Key::Space, 0x20),
    ("Enter", Key::Enter, 0x0d),
    ("Tab", Key::Tab, 0x09),
    ("Backspace", Key::Backspace, 0x08),
    ("Delete", Key::Delete, 0x2e),
    ("Insert", Key::Insert, 0x2d),
    ("Home", Key::Home, 0x24),
    ("End", Key::End, 0x23),
    ("PageUp", Key::PageUp, 0x21),
    ("PageDown", Key::PageDown, 0x22),
    ("Up", Key::ArrowUp, 0x26),
    ("Down", Key::ArrowDown, 0x28),
    ("Left", Key::ArrowLeft, 0x25),
    ("Right", Key::ArrowRight, 0x27),
];

/// The number pad. egui reports its keys like the ones above the letters.
const PAD: &[(&str, u16)] = &[
    ("num0", 0x60),
    ("num1", 0x61),
    ("num2", 0x62),
    ("num3", 0x63),
    ("num4", 0x64),
    ("num5", 0x65),
    ("num6", 0x66),
    ("num7", 0x67),
    ("num8", 0x68),
    ("num9", 0x69),
    ("nummult", 0x6a),
    ("numadd", 0x6b),
    ("numsub", 0x6d),
    ("numdec", 0x6e),
    ("numdiv", 0x6f),
];

impl Keys {
    pub fn parse(text: &str) -> Self {
        let mut keys = Self::default();
        for part in text.split('+').map(str::trim) {
            match part.to_lowercase().as_str() {
                "" => {}
                "ctrl" | "control" | "commandorcontrol" | "cmdorctrl" => keys.ctrl = true,
                "alt" | "option" => keys.alt = true,
                "shift" => keys.shift = true,
                "super" | "meta" | "win" | "windows" | "cmd" | "command" => keys.system = true,
                name => {
                    let known = NAMED
                        .iter()
                        .map(|(known, ..)| *known)
                        .chain(PAD.iter().map(|(known, _)| *known))
                        .find(|known| known.eq_ignore_ascii_case(name));
                    keys.key = known.map_or_else(|| part.to_uppercase(), str::to_owned);
                }
            }
        }
        keys
    }

    /// The keys that are down when `key` is pressed. A letter goes by what the
    /// keyboard writes, the rest by where it is.
    pub fn pressed(key: Key, physical: Option<Key>, modifiers: Modifiers) -> Self {
        let place = physical.unwrap_or(key);
        let letter = key.name();
        let name = if letter.len() == 1 && letter.as_bytes()[0].is_ascii_uppercase() {
            letter
        } else {
            NAMED
                .iter()
                .find(|(_, named, _)| *named == place)
                .map_or(place.name(), |(name, ..)| name)
        };
        Self {
            ctrl: modifiers.ctrl,
            alt: modifiers.alt,
            shift: modifiers.shift,
            system: modifiers.mac_cmd,
            key: name.into(),
        }
    }

    fn function(&self) -> Option<u16> {
        let number: u16 = self.key.strip_prefix('F')?.parse().ok()?;
        (1..=24).contains(&number).then_some(number)
    }

    fn types_a_character(&self) -> bool {
        self.key.len() == 1 && self.key.as_bytes()[0].is_ascii_alphanumeric()
    }

    /// The number Windows gives the key. None for a key that can't be used.
    pub fn code(&self) -> Option<u16> {
        if let Some(number) = self.function() {
            return Some(0x6f + number);
        }
        if self.types_a_character() {
            return Some(u16::from(self.key.as_bytes()[0]));
        }
        let named = NAMED.iter().map(|(name, _, code)| (name, code));
        let pad = PAD.iter().map(|(name, code)| (name, code));
        named
            .chain(pad)
            .find_map(|(name, code)| (*name == self.key).then_some(*code))
    }

    /// Only an F key: a code editor uses F8 to F10 itself.
    pub fn alone(&self) -> bool {
        !(self.ctrl || self.alt || self.shift || self.system)
    }

    /// Why these keys can't work from every app, which also takes them away
    /// from every other app. Whether another app has them shows on trying.
    pub fn problem(&self) -> Option<&'static str> {
        let Self {
            ctrl, alt, shift, ..
        } = *self;
        let system = self.system;
        if self.key.is_empty() {
            return Some("Press a key too, with Ctrl or Alt.");
        }
        if matches!(self.key.as_str(), "Esc" | "Escape" | "ESC" | "ESCAPE") {
            return Some("Esc closes things in every app: pick another key.");
        }
        if self.code().is_none() {
            return Some(
                "That key can't be a shortcut: use a letter, a digit, an F key, Space, Enter or an arrow.",
            );
        }
        if self.function().is_none() && !ctrl && !alt && !system {
            return Some(
                "Add Ctrl or Alt: without them, that key would stop working in every other app.",
            );
        }
        if !self.types_a_character() || system {
            return None;
        }
        match (ctrl, alt, shift) {
            (true, true, false) => Some(
                "On many keyboards Ctrl+Alt with a letter types a character (AltGr, as @ or €): add Shift, or pick another key.",
            ),
            (true, false, _) => Some(
                "Ctrl with a letter or a digit is a shortcut in most apps (Ctrl+C copies): add Alt, or pick another key.",
            ),
            (false, true, false) => {
                Some("Alt with a letter opens menus in most apps: add Ctrl, or pick another key.")
            }
            _ => None,
        }
    }
}

impl fmt::Display for Keys {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names = [
            (self.ctrl, "Ctrl"),
            (self.alt, "Alt"),
            (self.shift, "Shift"),
            (self.system, "Super"),
            (!self.key.is_empty(), self.key.as_str()),
        ];
        let mut first = true;
        for (_, name) in names.into_iter().filter(|(down, _)| *down) {
            if !std::mem::take(&mut first) {
                f.write_str("+")?;
            }
            f.write_str(name)?;
        }
        Ok(())
    }
}

/// One of the three in Settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyRow {
    pub what: Hotkey,
    /// None is turned off.
    pub keys: Option<Keys>,
    pub default: Keys,
    /// Another app has them, so they do nothing here.
    pub taken: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyChange {
    /// The next keys pressed are meant for Settings: none of the three may
    /// act on them.
    Listen,
    /// The keys work again as they were.
    Stop,
    /// None turns it off. The keys work again after it.
    Set(Hotkey, Option<Keys>),
}

/// How long a reason stays. What was in the way may be gone by then.
const PROBLEM_SECONDS: f64 = 10.;

/// Records new keys for one row at a time.
#[derive(Default)]
pub struct KeyEditor {
    recording: Option<Hotkey>,
    /// The keys down so far, while no whole shortcut is pressed.
    held: String,
    problem: Option<(Hotkey, String, Option<f64>)>,
}

impl KeyEditor {
    /// Keys pressed now belong to Settings.
    pub fn recording(&self) -> bool {
        self.recording.is_some()
    }

    /// Says why the keys were not taken.
    pub fn refuse(&mut self, what: Hotkey, reason: impl Into<String>) {
        self.problem = Some((what, reason.into(), None));
    }

    /// The page with the rows is gone. The keys must work again.
    pub fn leave(&mut self) -> Option<KeyChange> {
        self.recording.take().map(|_| KeyChange::Stop)
    }

    pub fn show(&mut self, ui: &mut Ui, _: Density, rows: &[KeyRow]) -> Option<KeyChange> {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        let mut change = None;
        for (at, row) in rows.iter().enumerate() {
            let ends = (at == 0, at + 1 == rows.len());
            let salt = ("hotkey", row.what.label());
            let next = ui.push_id(salt, |ui| self.row(ui, row, ends)).inner;
            change = next.or(change);
        }
        if let Some(KeyChange::Set(what, Some(keys))) = &change
            && rows
                .iter()
                .any(|row| row.what != *what && row.keys.as_ref() == Some(keys))
        {
            self.refuse(*what, "Already assigned to another action.");
            return Some(KeyChange::Stop);
        }
        change
    }

    fn row(&mut self, ui: &mut Ui, row: &KeyRow, (first, last): (bool, bool)) -> Option<KeyChange> {
        let recording = self.recording == Some(row.what);
        let mut change = None;
        if recording {
            change = self.listen(ui, row.what);
        }
        let label = row.what.title();
        let keys = row.keys.as_ref().map(Keys::to_string);
        let text = match (recording, &keys) {
            (true, _) if self.held.is_empty() => "Press keys…",
            (true, _) => &self.held,
            (false, Some(keys)) => keys,
            (false, None) => "Off",
        }
        .to_owned();
        let p = colors(ui);
        let button = |look, words: &str| btn(p, look, words).px(12.5).min_h(30.).pad((4., 6.));
        let words = block().grow().kids([
            strong(p, label).px(13.5).line_px(21.06),
            small(p, row.what.about()).line(1.55).mt(3.),
        ]);
        let reset = !recording && row.keys.as_ref() != Some(&row.default);
        let line = flex()
            .align(AlignItems::CENTER)
            .justify(JustifyContent::SPACE_BETWEEN)
            .gap(9.)
            .min_h(37.)
            .kid(words)
            .kid_if(reset, || {
                button(Look::Text, "Reset")
                    .label(format!("Reset {label}"))
                    .on(true)
            })
            .kid(
                button(Look::Outline, &text)
                    .label(format!("Change {label}: {text}"))
                    .tip(if recording {
                        "Press the keys (Esc: as it was, Backspace: off)"
                    } else {
                        "Click, then press other keys"
                    })
                    .id("keys")
                    .on(false),
            );
        let reason = self.reason(ui, row);
        let padding = (
            if first { 0. } else { 12. },
            0.,
            if last { 0. } else { 12. },
            0.,
        );
        let seen = show_flow(
            ui,
            block()
                .pad(padding)
                .when(!first, |el| el.border_t(1., p.line))
                .kid(line)
                .maybe(reason.map(|reason| small(p, reason).ink(p.bad).mt(3.))),
        );
        // Nothing answers while the row is out of sight.
        let cap = seen.answer("keys");
        if recording {
            // It also loses the focus there, so no key would reach it.
            let ends = cap.is_none_or(|cap| {
                keep_keys(ui, cap.id);
                cap.clicked() || cap.lost_focus() || !cap.has_focus() && !cap.gained_focus()
            });
            if change.is_none() && ends {
                self.recording = None;
                change = Some(KeyChange::Stop);
            }
        } else if seen.actions.contains(&false) {
            if let Some(cap) = cap {
                cap.request_focus();
            }
            self.recording = Some(row.what);
            self.held.clear();
            self.problem = None;
            change = Some(KeyChange::Listen);
        } else if seen.actions.contains(&true) {
            change = Some(KeyChange::Set(row.what, Some(row.default.clone())));
        }
        change
    }

    /// Why the keys of this row don't work, or why new ones were not taken.
    fn reason(&mut self, ui: &Ui, row: &KeyRow) -> Option<String> {
        let now = ui.input(|input| input.time);
        if let Some((_, _, since)) = &mut self.problem {
            let since = *since.get_or_insert(now);
            if now - since >= PROBLEM_SECONDS {
                self.problem = None;
            } else {
                let rest = PROBLEM_SECONDS - (now - since);
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_secs_f64(rest));
            }
        }
        let own = self.problem.as_ref().filter(|(what, ..)| *what == row.what);
        let taken = row.keys.as_ref().filter(|_| row.taken);
        own.map(|(_, reason, _)| reason.clone())
            .or_else(|| taken.map(|keys| format!("Another app has {keys}: pick other keys.")))
    }

    /// Takes the keys that are pressed now, before anything else acts on them.
    fn listen(&mut self, ui: &mut Ui, what: Hotkey) -> Option<KeyChange> {
        let (keys, modifiers) = ui.input_mut(|input| {
            let mut keys = Vec::new();
            input.events.retain(|event| match event {
                Event::Key {
                    key,
                    physical_key,
                    pressed,
                    repeat,
                    modifiers,
                } => {
                    if *pressed && !repeat {
                        keys.push(Keys::pressed(*key, *physical_key, *modifiers));
                    }
                    false
                }
                Event::Text(_) | Event::Copy | Event::Cut | Event::Paste(_) => false,
                _ => true,
            });
            (keys, input.modifiers)
        });
        let held = Keys::pressed(Key::F1, None, modifiers);
        self.held = match held.to_string().strip_suffix("F1") {
            Some("") | None => String::new(),
            Some(held) => format!("{held}…"),
        };
        for keys in keys {
            if keys.alone() && keys.key == "Escape" {
                self.recording = None;
                return Some(KeyChange::Stop);
            }
            let off = keys.alone() && matches!(keys.key.as_str(), "Backspace" | "Delete");
            // Other keys can be pressed at once.
            if let Some(reason) = keys.problem().filter(|_| !off) {
                self.refuse(what, reason);
                continue;
            }
            self.recording = None;
            return Some(KeyChange::Set(what, (!off).then_some(keys)));
        }
        None
    }
}

/// Tab, the arrows and Esc are keys to record here, not a way to leave.
fn keep_keys(ui: &Ui, button: Id) {
    let filter = EventFilter {
        tab: true,
        horizontal_arrows: true,
        vertical_arrows: true,
        escape: true,
    };
    ui.memory_mut(|memory| memory.set_focus_lock_filter(button, filter));
}

/// Keys inside a sentence: "Hold F9 to speak".
pub fn key_words(ui: &mut Ui, text: &str, size: f32, most: f32) -> Response {
    let colors = palette(ui.visuals());
    let mut job = egui::text::LayoutJob::simple_singleline(
        text.to_owned(),
        FontId::proportional(size),
        colors.ink,
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width(most - 10.);
    let words = ui.painter().layout_job(job);
    let size = vec2(
        (words.size().x + 10.).round(),
        (words.size().y + 3.).round(),
    );
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    let border = Stroke::new(1_f32, colors.line);
    ui.painter()
        .rect(rect, 4, colors.raised, border, StrokeKind::Inside);
    let corner = rect.center() - words.size() / 2.;
    ui.painter().galley(corner, words, colors.ink);
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, text));
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Context, RawInput};

    #[test]
    fn keys_are_written_one_way_and_only_safe_ones_are_taken() {
        for (written, kept) in [
            ("alt+ctrl+space", "Ctrl+Alt+Space"),
            ("CommandOrControl+Shift+F9", "Ctrl+Shift+F9"),
            ("control + shift + alt + k", "Ctrl+Alt+Shift+K"),
            ("Ctrl+NUM5", "Ctrl+num5"),
        ] {
            let keys = Keys::parse(written);
            assert_eq!(keys.to_string(), kept);
            assert_eq!(Keys::parse(kept), keys);
            assert_eq!(keys.problem(), None, "{kept}");
        }
        for (keys, starts) in [
            ("Ctrl", "Press a key too"),
            ("Ctrl+Esc", "Esc closes"),
            ("Ctrl+;", "That key can't be"),
            ("Space", "Add Ctrl or Alt"),
            ("Shift+Enter", "Add Ctrl or Alt"),
            ("Ctrl+Alt+Q", "On many keyboards"),
            ("Ctrl+C", "Ctrl with a letter"),
            ("Ctrl+Shift+5", "Ctrl with a letter"),
            ("Alt+F", "Alt with a letter"),
            ("F25", "That key can't be"),
        ] {
            let problem = Keys::parse(keys).problem().unwrap_or_default();
            assert!(problem.starts_with(starts), "{keys}: {problem}");
        }
        assert_eq!(Keys::parse("Alt+Shift+F").problem(), None);
        assert_eq!(Keys::parse("Super+K").problem(), None);
        assert_eq!(Keys::parse("F9").code(), Some(0x78));
        assert_eq!(Keys::parse("Ctrl+Alt+Shift+K").code(), Some(0x4b));
        assert_eq!(
            Hotkey::Task.default_keys(true).to_string(),
            "Ctrl+Shift+F10"
        );
        assert_eq!(Hotkey::Talk.default_keys(false).to_string(), "F9");
    }

    #[test]
    fn a_letter_goes_by_what_the_keyboard_writes_and_the_rest_by_place() {
        let both = Modifiers {
            ctrl: true,
            shift: true,
            ..Modifiers::NONE
        };
        // Z on a German keyboard is where Y is on an English one.
        let keys = Keys::pressed(Key::Z, Some(Key::Y), both);
        assert_eq!(keys.to_string(), "Ctrl+Shift+Z");
        // Shift makes an exclamation mark of the 1.
        let keys = Keys::pressed(Key::Exclamationmark, Some(Key::Num1), both);
        assert_eq!(keys.to_string(), "Ctrl+Shift+1");
        let keys = Keys::pressed(Key::ArrowLeft, Some(Key::ArrowLeft), both);
        assert_eq!(keys.to_string(), "Ctrl+Shift+Left");
    }

    struct Stage {
        ctx: Context,
        editor: KeyEditor,
        rows: Vec<KeyRow>,
        time: f64,
        /// The place that the rows scroll in, and how far down they are.
        view: Option<(Vec2, f32)>,
    }

    /// The page with the rows, as large as someone made the window.
    fn page(ctx: &Context, view: Option<(Vec2, f32)>, rows: impl FnOnce(&mut Ui)) {
        let page = egui::CentralPanel::default();
        page.show(ctx, |ui| match view {
            None => rows(ui),
            Some((_, down)) => {
                let list = egui::ScrollArea::vertical().vertical_scroll_offset(down);
                list.show(ui, |ui| {
                    rows(ui);
                    // What stands below them on the page.
                    ui.allocate_space(vec2(10., 2000.));
                });
            }
        });
    }

    fn screen(view: Option<(Vec2, f32)>) -> Option<egui::Rect> {
        view.map(|(size, _)| egui::Rect::from_min_size(egui::Pos2::ZERO, size))
    }

    impl Stage {
        fn new() -> Self {
            let ctx = Context::default();
            crate::theme::apply_desktop_style(&ctx);
            ctx.enable_accesskit();
            let rows = Hotkey::ALL.map(|what| KeyRow {
                what,
                keys: Some(what.default_keys(false)),
                default: what.default_keys(false),
                taken: what == Hotkey::Show,
            });
            Self {
                ctx,
                editor: KeyEditor::default(),
                rows: rows.into(),
                time: 0.,
                view: None,
            }
        }

        fn frame(
            &mut self,
            events: Vec<Event>,
            modifiers: Modifiers,
        ) -> (Option<KeyChange>, String) {
            self.time += 0.1;
            let input = RawInput {
                events,
                modifiers,
                time: Some(self.time),
                screen_rect: screen(self.view),
                ..RawInput::default()
            };
            let mut change = None;
            let output = self.ctx.run(input, |ctx| {
                page(ctx, self.view, |ui| {
                    // A frame can be drawn twice.
                    let next = self.editor.show(ui, Density::Desktop, &self.rows);
                    change = next.or(change.take());
                });
            });
            let words = output.shapes.iter().filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) => Some(text.galley.text().to_owned()),
                _ => None,
            });
            (change, words.collect::<Vec<_>>().join("|"))
        }

        fn press(&mut self, label: &str) -> Option<KeyChange> {
            let input = RawInput {
                screen_rect: screen(self.view),
                ..RawInput::default()
            };
            let output = self.ctx.run(input, |ctx| {
                page(ctx, self.view, |ui| {
                    self.editor.show(ui, Density::Desktop, &self.rows);
                });
            });
            let nodes = output.platform_output.accesskit_update.unwrap().nodes;
            let (target, _) = nodes
                .iter()
                .find(|(_, node)| node.label().is_some_and(|name| name.starts_with(label)))
                .unwrap_or_else(|| panic!("no {label}"));
            let request = egui::accesskit::ActionRequest {
                target: *target,
                action: egui::accesskit::Action::Click,
                data: None,
            };
            self.frame(
                vec![Event::AccessKitActionRequest(request)],
                Modifiers::NONE,
            )
            .0
        }
    }

    fn key(key: Key, modifiers: Modifiers) -> Vec<Event> {
        vec![Event::Key {
            key,
            physical_key: Some(key),
            pressed: true,
            repeat: false,
            modifiers,
        }]
    }

    #[test]
    fn new_keys_are_recorded_checked_and_can_be_turned_off() {
        let mut stage = Stage::new();
        let (_, words) = stage.frame(Vec::new(), Modifiers::NONE);
        assert!(
            words.contains("Another app has F8: pick other keys."),
            "{words}"
        );
        assert!(!words.contains("Reset"));

        assert_eq!(stage.press("Change Dictate"), Some(KeyChange::Listen));
        assert!(stage.editor.recording());
        assert!(
            stage
                .frame(Vec::new(), Modifiers::NONE)
                .1
                .contains("Press keys…")
        );
        let (none, words) = stage.frame(Vec::new(), Modifiers::CTRL);
        assert_eq!(none, None);
        assert!(words.contains("Ctrl+…"), "{words}");
        // Wrong keys: the reason shows, and other keys can be pressed at once.
        let (none, words) = stage.frame(key(Key::C, Modifiers::CTRL), Modifiers::CTRL);
        assert_eq!(none, None);
        assert!(words.contains("Ctrl with a letter"), "{words}");
        let (tab, _) = stage.frame(key(Key::Tab, Modifiers::NONE), Modifiers::NONE);
        assert_eq!(tab, None);
        assert!(stage.editor.recording());
        let wanted = Keys::parse("Ctrl+Shift+F9");
        let both = Modifiers::CTRL | Modifiers::SHIFT;
        let (set, _) = stage.frame(key(Key::F9, both), both);
        assert_eq!(
            set,
            Some(KeyChange::Set(Hotkey::Talk, Some(wanted.clone())))
        );
        assert!(!stage.editor.recording());

        stage.rows[0].keys = Some(wanted);
        assert!(stage.frame(Vec::new(), Modifiers::NONE).1.contains("Reset"));
        let reset = KeyChange::Set(Hotkey::Talk, Some(Keys::parse("F9")));
        assert_eq!(stage.press("Reset Dictate"), Some(reset));

        stage.press("Change Quick task");
        let (off, _) = stage.frame(key(Key::Backspace, Modifiers::NONE), Modifiers::NONE);
        assert_eq!(off, Some(KeyChange::Set(Hotkey::Task, None)));
        stage.press("Change Quick task");
        let (stop, _) = stage.frame(key(Key::Escape, Modifiers::NONE), Modifiers::NONE);
        assert_eq!(stop, Some(KeyChange::Stop));
        // Leaving the page must not leave the keys dead.
        stage.press("Change Quick task");
        assert_eq!(stage.editor.leave(), Some(KeyChange::Stop));
        assert_eq!(stage.editor.leave(), None);
    }

    #[test]
    fn keys_of_another_action_are_refused_at_once() {
        let mut stage = Stage::new();
        stage.press("Change Dictate");
        let (stop, _) = stage.frame(key(Key::F10, Modifiers::NONE), Modifiers::NONE);
        assert_eq!(stop, Some(KeyChange::Stop));
        assert!(!stage.editor.recording());
        let (_, words) = stage.frame(Vec::new(), Modifiers::NONE);
        assert!(
            words.contains("Already assigned to another action."),
            "{words}"
        );
        assert!(words.contains("|F9|"), "{words}");
    }

    #[test]
    fn a_refusal_goes_away_after_a_while() {
        let mut stage = Stage::new();
        stage.editor.refuse(Hotkey::Task, "Taken.");
        assert!(
            stage
                .frame(Vec::new(), Modifiers::NONE)
                .1
                .contains("Taken.")
        );
        stage.time += PROBLEM_SECONDS;
        assert!(
            !stage
                .frame(Vec::new(), Modifiers::NONE)
                .1
                .contains("Taken.")
        );
    }

    /// The view library draws and answers only what is in sight.
    #[test]
    fn rows_that_are_out_of_sight_do_nothing() {
        for size in [vec2(700., 480.), vec2(300., 480.), vec2(700., 30.)] {
            let mut stage = Stage::new();
            stage.rows[0].keys = Some(Keys::parse("Ctrl+Shift+F9"));
            for down in (0..500).step_by(10) {
                stage.view = Some((size, down as f32));
                let (change, _) = stage.frame(Vec::new(), Modifiers::NONE);
                assert_eq!(change, None, "{size} {down}");
            }
            assert!(!stage.frame(Vec::new(), Modifiers::NONE).1.contains("F9"));
            // They work as before when they are back.
            stage.view = Some((vec2(size.x, 480.), 0.));
            let reset = KeyChange::Set(Hotkey::Talk, Some(Keys::parse("F9")));
            assert_eq!(stage.press("Reset Dictate"), Some(reset));
            assert_eq!(stage.press("Change Quick task"), Some(KeyChange::Listen));
        }
    }

    /// The keys pressed next would go nowhere, and the global keys must work.
    #[test]
    fn a_row_that_leaves_the_sight_stops_waiting_for_keys() {
        let size = vec2(700., 200.);
        let mut stage = Stage::new();
        stage.view = Some((size, 0.));
        assert_eq!(stage.press("Change Dictate"), Some(KeyChange::Listen));
        assert_eq!(stage.frame(Vec::new(), Modifiers::NONE).0, None);
        stage.view = Some((size, 900.));
        let (stop, _) = stage.frame(Vec::new(), Modifiers::NONE);
        assert_eq!(stop, Some(KeyChange::Stop));
        assert!(!stage.editor.recording());
        assert_eq!(stage.frame(Vec::new(), Modifiers::NONE).0, None);
        stage.view = Some((size, 0.));
        let (none, words) = stage.frame(key(Key::F7, Modifiers::NONE), Modifiers::NONE);
        assert_eq!(none, None);
        assert!(!words.contains("Press keys…"), "{words}");

        // Keys that came with the last turn of the wheel still count.
        assert_eq!(stage.press("Change Dictate"), Some(KeyChange::Listen));
        stage.frame(Vec::new(), Modifiers::NONE);
        stage.view = Some((size, 900.));
        let both = Modifiers::CTRL | Modifiers::SHIFT;
        let (set, _) = stage.frame(key(Key::F9, both), both);
        let wanted = Keys::parse("Ctrl+Shift+F9");
        assert_eq!(set, Some(KeyChange::Set(Hotkey::Talk, Some(wanted))));
        assert!(!stage.editor.recording());
        assert_eq!(stage.frame(Vec::new(), Modifiers::NONE).0, None);
    }

    #[test]
    fn a_row_without_the_focus_stops_waiting_for_keys() {
        let mut stage = Stage::new();
        assert_eq!(stage.press("Change Show and talk"), Some(KeyChange::Listen));
        assert_eq!(stage.frame(Vec::new(), Modifiers::NONE).0, None);
        let focused = stage.ctx.memory(|memory| memory.focused());
        let focused = focused.expect("the row waits for keys");
        stage
            .ctx
            .memory_mut(|memory| memory.surrender_focus(focused));
        let (stop, _) = stage.frame(Vec::new(), Modifiers::NONE);
        assert_eq!(stop, Some(KeyChange::Stop));
        assert!(!stage.editor.recording());
        assert_eq!(stage.frame(Vec::new(), Modifiers::NONE).0, None);
    }
}
