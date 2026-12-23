use eframe::egui;
use jni::{
    JNIEnv,
    objects::{JClass, JString},
};
use std::{collections::VecDeque, sync::Mutex};

struct Pending {
    context: egui::Context,
    committed: VecDeque<String>,
    composing: bool,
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
        pending.composing = composing_start >= 0 && composing_end > composing_start;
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
            });
            if focused != self.focused {
                pending.composing = false;
            }
            std::mem::take(&mut pending.committed)
        };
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

    /// Android's Back can put the keyboard away while its field keeps the
    /// cursor. A tap on that field asks for the keyboard again.
    pub fn show_again(
        &self,
        android: &winit::platform::android::activity::AndroidApp,
        context: &egui::Context,
    ) {
        let focused = context.memory(|memory| memory.focused());
        if focused.is_some() && focused == self.focused && tapped_again(context, focused) {
            android.show_soft_input(true);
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
