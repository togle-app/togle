use eframe::egui;
use jni::{
    JNIEnv,
    objects::{JClass, JString},
};
use std::{collections::VecDeque, sync::Mutex};

struct Pending {
    context: egui::Context,
    committed: VecDeque<String>,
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
    let mut text: String = value.into();
    if composing_start >= 0 && composing_end > composing_start {
        let start = utf16_byte_offset(&text, composing_start as usize);
        let end = utf16_byte_offset(&text, composing_end as usize);
        text.replace_range(start..end, "");
    }
    text.truncate(text.floor_char_boundary(16_000));
    let context = {
        let mut pending = INPUT.lock().unwrap();
        let Some(pending) = pending.as_mut() else {
            return;
        };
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
}

#[cfg(feature = "workspace-client")]
impl Keyboard {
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
            });
            std::mem::take(&mut pending.committed)
        };
        if focused != self.focused {
            self.focused = focused;
            self.committed = Default::default();
            android.set_text_input_state(Default::default());
            if focused.is_some() {
                use winit::platform::android::activity::input::{
                    ImeOptions, InputType, TextInputAction,
                };
                let mut kind = InputType::TYPE_CLASS_TEXT | InputType::TYPE_TEXT_FLAG_MULTI_LINE;
                let mut options = ImeOptions::IMG_FLAG_NO_EXTRACT_UI;
                if terminal {
                    kind |= InputType::TYPE_TEXT_FLAG_NO_SUGGESTIONS;
                    options |= ImeOptions::IME_FLAG_NO_PERSONALIZED_LEARNING;
                }
                android.set_ime_editor_info(kind, TextInputAction::None, options);
            }
            return;
        }
        if focused.is_none() {
            return;
        }
        let events = std::mem::take(&mut input.events);
        let mut enter_already_queued = events.iter().any(is_enter);
        for update in updates {
            self.apply_update(input, update, &mut enter_already_queued);
        }
        input.events.extend(events);
        if terminal && input.events.iter().any(is_enter) {
            self.committed = Default::default();
            android.set_text_input_state(Default::default());
        }
    }

    fn apply_update(
        &mut self,
        input: &mut egui::RawInput,
        text: String,
        enter_already_queued: &mut bool,
    ) {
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
        if added == "\n" || added == "\r" {
            if !std::mem::take(enter_already_queued) {
                send_key(input, egui::Key::Enter);
            }
        } else if added.contains(['\r', '\n']) {
            input.events.push(egui::Event::Paste(added.to_owned()));
        } else if !added.is_empty() {
            input.events.push(egui::Event::Text(added.to_owned()));
        }
        self.committed = zeroize::Zeroizing::new(text);
    }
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
