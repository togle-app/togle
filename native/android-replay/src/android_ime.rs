use eframe::egui;
use jni::{
    JNIEnv,
    objects::{JClass, JString},
};
use std::{collections::VecDeque, ops::Range, sync::Mutex};

struct Pending {
    context: egui::Context,
    committed: VecDeque<String>,
    composing: bool,
    /// A terminal has the keyboard.
    terminal: bool,
}

static INPUT: Mutex<Option<Pending>> = Mutex::new(None);

#[unsafe(no_mangle)]
extern "system" fn Java_app_togle_devhost_TogleActivity_updateIme(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    text: JString<'_>,
    composing_start: i32,
    composing_end: i32,
) {
    let Ok(value) = env.get_string(&text) else {
        return;
    };
    let text: String = value.into();
    let composing = composing_start >= 0 && composing_end > composing_start;
    let composing = composing.then_some(composing_start as usize..composing_end as usize);
    let context = {
        let mut pending = INPUT.lock().unwrap();
        let Some(pending) = pending.as_mut() else {
            return;
        };
        pending.composing = composing.is_some();
        let text = written(text, composing, pending.terminal);
        if pending.committed.back() == Some(&text) {
            return;
        }
        if pending.committed.len() == 32 {
            pending.committed.pop_front();
        }
        pending.committed.push_back(text);
        pending.context.clone()
    };
    context.request_repaint();
}

#[cfg(feature = "workspace-client")]
pub(crate) fn busy() -> bool {
    INPUT.lock().map_or(true, |input| {
        input
            .as_ref()
            .is_some_and(|state| state.composing || !state.committed.is_empty())
    })
}

/// What a keyboard has written so far. A field waits for the end of a word that
/// the keyboard can still change. A terminal gets each letter at once, and the
/// other ones when the word does change. Some keyboards build every word that
/// way, also where nobody asked for suggestions.
fn written(mut text: String, composing: Option<Range<usize>>, terminal: bool) -> String {
    if let Some(word) = composing.filter(|_| !terminal) {
        let start = utf16_byte_offset(&text, word.start);
        let end = utf16_byte_offset(&text, word.end);
        text.replace_range(start..end, "");
    }
    text.truncate(text.floor_char_boundary(16_000));
    text
}

fn utf16_byte_offset(text: &str, mut units: usize) -> usize {
    for (offset, ch) in text.char_indices() {
        if units < ch.len_utf16() {
            return offset;
        }
        units -= ch.len_utf16();
    }
    text.len()
}

#[cfg(feature = "workspace-client")]
#[derive(Default)]
pub struct Keyboard {
    focused: Option<egui::Id>,
    committed: zeroize::Zeroizing<String>,
    terminal_keys: bool,
    pc_keyboard: bool,
    /// The last frame failed.
    failed: bool,
}

// winit can emit a printable character without an egui key, for example a
// layout-specific symbol. Only mark the original window events. The later
// editor snapshots may still belong to a field that just lost focus.
#[cfg(feature = "workspace-client")]
pub(crate) fn hardware_input(context: &egui::Context) -> bool {
    context
        .data(|data| data.get_temp::<bool>(egui::Id::new("terminal-hardware-input")))
        .unwrap_or(false)
}

#[cfg(feature = "workspace-client")]
#[derive(Clone, Copy)]
pub(crate) enum OnboardingInput {
    Email,
    Code,
    Invitation,
}

#[cfg(feature = "workspace-client")]
pub(crate) fn onboarding_input(ctx: &egui::Context, id: egui::Id, input: OnboardingInput) {
    ctx.data_mut(|data| data.insert_temp(id.with("onboarding-ime"), input));
}

#[cfg(feature = "workspace-client")]
impl Keyboard {
    /// A frame that failed lost what its field got. The system's keyboard still
    /// counts that as written there.
    pub fn frame_failed(&mut self) {
        self.failed = true;
    }

    pub fn apply(
        &mut self,
        android: &winit::platform::android::activity::AndroidApp,
        context: &egui::Context,
        input: &mut egui::RawInput,
        terminal: bool,
    ) {
        let focused = context.memory(|memory| memory.focused());
        let updates = {
            let mut pending = INPUT.lock().unwrap();
            let pending = pending.get_or_insert_with(|| Pending {
                context: context.clone(),
                committed: VecDeque::new(),
                composing: false,
                terminal,
            });
            pending.terminal = terminal;
            if focused != self.focused {
                pending.composing = false;
            }
            std::mem::take(&mut pending.committed)
        };
        let hardware = terminal
            && self.terminal_keys
            && focused == self.focused
            && focused.is_some()
            && (self.pc_keyboard || updates.is_empty())
            && !input
                .events
                .iter()
                .any(|event| matches!(event, egui::Event::Ime(_)));
        context
            .data_mut(|data| data.insert_temp(egui::Id::new("terminal-hardware-input"), hardware));
        let failed = std::mem::take(&mut self.failed);
        if focused != self.focused {
            self.focused = focused;
            self.committed = Default::default();
            android.set_text_input_state(Default::default());
            if let Some(focused) = focused {
                use winit::platform::android::activity::input::{
                    ImeOptions, InputType, TextInputAction,
                };
                let multiline = InputType::TYPE_CLASS_TEXT | InputType::TYPE_TEXT_FLAG_MULTI_LINE;
                let mut options = ImeOptions::IMG_FLAG_NO_EXTRACT_UI;
                let kind = if terminal {
                    options |= ImeOptions::IME_FLAG_NO_PERSONALIZED_LEARNING;
                    multiline | InputType::TYPE_TEXT_FLAG_NO_SUGGESTIONS
                } else if let Some(mode) = context.data_mut(|data| {
                    data.get_temp::<OnboardingInput>(focused.with("onboarding-ime"))
                }) {
                    options |= ImeOptions::IME_FLAG_NO_PERSONALIZED_LEARNING;
                    match mode {
                        OnboardingInput::Email => {
                            InputType::TYPE_CLASS_TEXT
                                | InputType::TYPE_TEXT_VARIATION_EMAIL_ADDRESS
                                | InputType::TYPE_TEXT_FLAG_NO_SUGGESTIONS
                        }
                        OnboardingInput::Code => {
                            InputType::TYPE_CLASS_NUMBER | InputType::TYPE_NUMBER_VARIATION_PASSWORD
                        }
                        OnboardingInput::Invitation => {
                            InputType::TYPE_CLASS_TEXT
                                | InputType::TYPE_TEXT_VARIATION_PASSWORD
                                | InputType::TYPE_TEXT_FLAG_NO_SUGGESTIONS
                        }
                    }
                } else {
                    multiline
                };
                android.set_ime_editor_info(kind, TextInputAction::None, options);
            }
            return;
        }
        if focused.is_none() || self.pc_keyboard {
            return;
        }
        if self.starts_anew(input, updates, terminal, failed) {
            android.set_text_input_state(Default::default());
        }
    }

    /// Hands over what the keyboard wrote. Returns whether its editor starts
    /// empty after that. A terminal wants this after each line. A field that
    /// missed a letter wants it too, or the next correction would take back a
    /// letter that was there before.
    fn starts_anew(
        &mut self,
        input: &mut egui::RawInput,
        updates: VecDeque<String>,
        terminal: bool,
        failed: bool,
    ) -> bool {
        self.apply_updates(input, updates, terminal);
        let anew = failed || terminal && input.events.iter().any(is_enter);
        if anew {
            self.committed = Default::default();
        }
        anew
    }

    /// Android's Back can put the keyboard away while its field keeps the
    /// cursor. A tap on that field asks for the keyboard again.
    pub fn show_again(
        &mut self,
        android: &winit::platform::android::activity::AndroidApp,
        context: &egui::Context,
    ) {
        let focused = context.memory(|memory| memory.focused());
        let terminal_keys = focused.is_some_and(|id| {
            context.data(|data| data.get_temp::<eframe::RawControlKeys>(id).is_some())
        });
        if self.terminal_keys != terminal_keys {
            self.terminal_keys = terminal_keys;
            self.pc_keyboard = crate::activity::call(android, |env, activity| {
                env.call_method(
                    activity,
                    "routeTerminalKeys",
                    "(Z)Z",
                    &[terminal_keys.into()],
                )?
                .z()
            })
            .unwrap_or(false);
            if self.pc_keyboard {
                // Also dismiss an IME carried over from the previous editor.
                android.hide_soft_input(false);
            }
        }
        if self.uses_soft_keyboard(context, focused) {
            android.show_soft_input(true);
        }
    }

    fn uses_soft_keyboard(&self, context: &egui::Context, focused: Option<egui::Id>) -> bool {
        let tapped = tapped_again(context, focused);
        if self.pc_keyboard {
            // Both winit's automatic request and our tap-to-reopen path must
            // leave PC input alone. The terminal shortcut row stays available.
            context.output_mut(|out| out.ime = None);
            return false;
        }
        focused.is_some() && focused == self.focused && tapped
    }

    fn apply_updates(
        &mut self,
        input: &mut egui::RawInput,
        updates: VecDeque<String>,
        terminal: bool,
    ) {
        if updates.is_empty() {
            return;
        }
        let mut events = std::mem::take(&mut input.events).into_iter();
        let mut enter_already_queued = !terminal && events.as_slice().iter().any(is_enter);
        let mut start = 0;
        for text in updates {
            let prefix: usize = self
                .committed
                .chars()
                .zip(text.chars())
                .take_while(|(old, new)| old == new)
                .map(|(_, ch)| ch.len_utf8())
                .sum();
            for _ in self.committed[prefix..].chars() {
                send_key(input, egui::Key::Backspace);
            }
            let added = &text[prefix..];
            let line = added
                .strip_suffix("\r\n")
                .or_else(|| added.strip_suffix(['\r', '\n']));
            if terminal && line.is_some_and(|word| pair_return(input, start, word, &mut events)) {
                start = input.events.len();
            } else if added == "\n" || added == "\r" {
                // A soft keyboard can report Return as a lone newline.
                if !std::mem::take(&mut enter_already_queued) {
                    send_key(input, egui::Key::Enter);
                }
            } else if added.contains(['\r', '\n']) {
                input.events.push(egui::Event::Paste(added.to_owned()));
            } else if !added.is_empty() {
                input.events.push(egui::Event::Text(added.to_owned()));
            }
            self.committed = zeroize::Zeroizing::new(text);
        }
        // A hardware keyboard can report the final word in both channels
        // but Return only as a key.
        if terminal && start < input.events.len() {
            pair_return(input, start, "", &mut events);
        }
        input.events.extend(events);
    }
}

/// The IME may commit a word and its line break in the same snapshot. Only
/// an explicit Return can submit that word. Consume the original key in
/// place so text in later snapshots stays on the other side of Return.
#[cfg(feature = "workspace-client")]
fn pair_return(
    input: &mut egui::RawInput,
    start: usize,
    word: &str,
    events: &mut std::vec::IntoIter<egui::Event>,
) -> bool {
    use egui::{Event, Key};
    let raw = events.as_slice();
    let Some(at) = raw.iter().position(is_enter) else {
        return false;
    };
    if word.chars().any(char::is_control)
        || !word.is_empty()
            && raw[..at]
                .iter()
                .any(|event| matches!(event, Event::Paste(_)))
    {
        return false;
    }
    // Some keyboards report the same printable characters through both
    // channels. Keep a single copy and leave ambiguous pastes for review.
    fn text(event: &Event) -> Option<&str> {
        match event {
            Event::Text(value) if !value.chars().any(char::is_control) => Some(value),
            _ => None,
        }
    }
    let mut native = raw[..at]
        .iter()
        .filter_map(text)
        .flat_map(str::chars)
        .peekable();
    if native.peek().is_some() {
        let committed = input.events[start..]
            .iter()
            .filter_map(text)
            .flat_map(str::chars);
        if input.events[start..]
            .iter()
            .all(|event| matches!(event, Event::Text(_)))
            && native.eq(committed.chain(word.chars()))
        {
            input.events.truncate(start);
        } else if !word.is_empty() {
            return false;
        }
    } else if !word.is_empty() {
        input.events.push(Event::Text(word.to_owned()));
    }
    let release = matches!(
        raw.get(at + 1),
        Some(Event::Key {
            key: Key::Enter,
            pressed: false,
            ..
        })
    );
    input
        .events
        .extend(events.by_ref().take(at + 1 + usize::from(release)));
    true
}

/// The terminal has no field of its own, so its page says when it was tapped.
#[cfg(feature = "workspace-client")]
pub(crate) fn tapped(context: &egui::Context, input: egui::Id) {
    context.data_mut(|data| data.insert_temp(egui::Id::new("tapped-input"), input));
}

#[cfg(feature = "workspace-client")]
fn tapped_again(context: &egui::Context, focused: Option<egui::Id>) -> bool {
    let key = egui::Id::new("tapped-input");
    let tapped = context.data_mut(|data| {
        let tapped = data.get_temp::<egui::Id>(key);
        data.remove::<egui::Id>(key);
        tapped
    });
    focused.is_some_and(|id| {
        tapped == focused
            || egui::TextEdit::load_state(context, id).is_some()
                && context
                    .read_response(id)
                    .is_some_and(|field| field.clicked())
    })
}

#[cfg(feature = "workspace-client")]
fn is_enter(event: &egui::Event) -> bool {
    matches!(
        event,
        egui::Event::Key {
            key: egui::Key::Enter,
            pressed: true,
            ..
        }
    )
}

#[cfg(feature = "workspace-client")]
fn send_key(input: &mut egui::RawInput, key: egui::Key) {
    for pressed in [true, false] {
        input.events.push(egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
    }
}

#[cfg(all(test, feature = "workspace-client"))]
mod tests {
    use super::*;
    use egui::{Event, Key, RawInput};
    use togle_native_terminal::keyboard::{Held, capture};

    #[test]
    fn ldplayer_keeps_pc_input_on_a_tap_and_the_next_phone_editor_can_show_its_ime() {
        let ctx = egui::Context::default();
        let id = egui::Id::new("terminal");
        let mut keyboard = Keyboard {
            focused: Some(id),
            terminal_keys: true,
            pc_keyboard: true,
            ..Default::default()
        };
        let paint = |keyboard: &Keyboard, tap: bool| {
            let mut manual = false;
            let out = ctx.run(RawInput::default(), |ctx| {
                let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::splat(1.));
                ctx.output_mut(|out| {
                    out.ime = Some(egui::output::IMEOutput {
                        rect,
                        cursor_rect: rect,
                    })
                });
                if tap {
                    tapped(ctx, id);
                }
                manual = keyboard.uses_soft_keyboard(ctx, Some(id));
            });
            (manual, out.platform_output.ime.is_some())
        };
        assert_eq!(paint(&keyboard, true), (false, false));
        assert_eq!(paint(&keyboard, true), (false, false));
        keyboard.pc_keyboard = false;
        assert_eq!(paint(&keyboard, false), (false, true));
        assert_eq!(paint(&keyboard, true), (true, true));
    }

    fn returns(count: usize) -> Vec<Event> {
        let mut input = RawInput::default();
        for _ in 0..count {
            send_key(&mut input, Key::Enter);
        }
        input.events
    }

    fn terminal(snapshots: &[&str], events: Vec<Event>) -> anyhow::Result<String> {
        let updates = snapshots.iter().map(|text| (*text).to_owned()).collect();
        let mut input = RawInput {
            events,
            ..Default::default()
        };
        Keyboard::default().apply_updates(&mut input, updates, true);
        capture(&input.events, &mut false, &mut Held::default())
    }

    /// A keyboard can hold every word back until its end, and change it then.
    #[test]
    fn a_terminal_gets_the_letters_of_a_word_before_its_end() {
        let steps = [
            ("k", Some(0..1)),
            ("ki", Some(0..2)),
            ("kichen", Some(0..6)),
            ("kitchen ", None),
            ("kitchen f", Some(8..9)),
            // The word before is open again.
            ("kitchen", Some(0..7)),
            ("kitchens", Some(0..8)),
        ];
        let read = |terminal: bool| -> Vec<String> {
            let steps = steps.iter().cloned();
            let texts = steps.map(|(text, word)| written(text.into(), word, terminal));
            texts.collect()
        };
        assert_eq!(read(false), ["", "", "", "kitchen ", "kitchen ", "", ""]);
        let texts = read(true);
        assert_eq!(texts[..3], ["k", "ki", "kichen"]);
        let texts: Vec<&str> = texts.iter().map(String::as_str).collect();
        let bytes = terminal(&texts, Vec::new()).unwrap();
        let corrected = "kichen\x7f\x7f\x7f\x7ftchen ";
        assert_eq!(bytes, format!("{corrected}f\x7f\x7fs"));
    }

    /// The field missed the last letter. Without a new start the next Backspace
    /// of the system's keyboard would take the letter before it.
    #[test]
    fn a_failed_frame_starts_the_editor_of_the_keyboard_anew() {
        let mut keyboard = Keyboard {
            committed: zeroize::Zeroizing::new("caf".into()),
            ..Default::default()
        };
        let texts = |input: &RawInput| -> Vec<String> {
            let texts = input.events.iter().filter_map(|event| match event {
                Event::Text(text) => Some(text.clone()),
                _ => None,
            });
            texts.collect()
        };
        let update = |text: &str| VecDeque::from([text.to_owned()]);
        let mut input = RawInput::default();
        assert!(!keyboard.starts_anew(&mut input, update("cafe"), false, false));
        assert_eq!(*keyboard.committed, "cafe");
        // What came in since then still counts from there.
        let mut input = RawInput::default();
        assert!(keyboard.starts_anew(&mut input, update("cafes"), false, true));
        assert_eq!((texts(&input), input.events.len()), (vec!["s".into()], 1));
        assert!(keyboard.committed.is_empty());
        let mut input = RawInput::default();
        assert!(!keyboard.starts_anew(&mut input, update("!"), false, false));
        assert_eq!((texts(&input), input.events.len()), (vec!["!".into()], 1));
    }

    #[test]
    fn the_last_word_and_return_go_in_once_before_the_next_word() {
        for end in ["\n", "\r", "\r\n"] {
            let line = format!("café{end}");
            let next = format!("{line}next");
            assert_eq!(
                terminal(&["ca", &line, &line, &next], returns(1)).unwrap(),
                "café\rnext"
            );
        }
        assert_eq!(
            terminal(&["a\n", "a\nb\n", "a\nb\nc"], returns(2)).unwrap(),
            "a\rb\rc"
        );
        assert_eq!(
            terminal(&["go", "go\n", "go\non"], returns(1)).unwrap(),
            "go\ron"
        );
    }

    #[test]
    fn matching_hardware_events_do_not_duplicate_the_ime_word_or_lose_modifiers() {
        for last in ["run", "run\n"] {
            let mut events = vec![Event::Text("r".into()), Event::Text("un".into())];
            events.extend(returns(1));
            assert_eq!(terminal(&["ru", last], events).unwrap(), "run\r");
        }
        let mut shifted = returns(1);
        for event in &mut shifted {
            if let Event::Key { modifiers, .. } = event {
                modifiers.shift = true;
            }
        }
        assert_eq!(terminal(&["run\n"], shifted).unwrap(), "run\x1b\r");
    }

    #[test]
    fn a_soft_return_is_distinct_from_pasted_text_ending_in_a_newline() {
        assert_eq!(terminal(&["go", "go\n", "go\n"], vec![]).unwrap(), "go\r");
        assert_eq!(terminal(&["\r"], vec![]).unwrap(), "\r");
        assert!(terminal(&["run\n"], vec![]).is_err());
        assert!(terminal(&["run\n"], returns(1).split_off(1)).is_err());
        for paste in ["run\nagain", "run\nagain\n", "run\n\n", "run\t\n"] {
            assert!(terminal(&[paste], returns(1)).is_err());
        }
        for other in [Event::Paste("run".into()), Event::Text("other".into())] {
            let mut events = vec![other];
            events.extend(returns(1));
            assert!(terminal(&["run\n"], events).is_err());
        }
    }

    #[test]
    fn ordinary_text_fields_keep_multiline_input_as_a_paste() {
        let mut input = RawInput {
            events: returns(1),
            ..Default::default()
        };
        Keyboard::default().apply_updates(&mut input, VecDeque::from(["line\n".to_owned()]), false);
        assert!(matches!(&input.events[0], Event::Paste(text) if text == "line\n"));
    }
}
