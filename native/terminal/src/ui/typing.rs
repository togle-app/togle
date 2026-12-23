//! Words that come from the voice instead of the keyboard. A field says what
//! it takes, and a page can put a microphone beside it. The voice typing of
//! the app reads both here, so no page has to know it.
use super::TalkKey;
use egui::{Context, Id, Response, TextEdit, Ui, text_edit::TextEditState};

/// What the place with the cursor takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Takes {
    /// Words with line breaks.
    Words,
    /// Words, and files as attachments.
    Files,
    /// One line. A line break would press Enter there.
    Line,
    /// A password, or a screen that takes no input now.
    Nothing,
}

/// Says what a widget takes. A text box takes words without saying so.
pub fn takes(ctx: &Context, id: Id, what: Takes) {
    ctx.data_mut(|data| data.insert_temp(id.with("takes"), what));
}

/// A field for a password or a code. Nobody dictates into it.
pub fn secret(ui: &mut Ui, field: TextEdit<'_>) -> Response {
    let response = ui.add(field.password(true));
    takes(ui.ctx(), response.id, Takes::Nothing);
    response
}

/// The widget with the cursor, and what it takes.
pub fn cursor(ctx: &Context) -> Option<(Id, Takes)> {
    let id = ctx.memory(|memory| memory.focused())?;
    let said = ctx.data(|data| data.get_temp(id.with("takes")));
    let what = said.or_else(|| TextEditState::load(ctx, id).map(|_| Takes::Words))?;
    Some((id, what))
}

/// Voice typing, as a page shows it. None while nothing can hear.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Talk {
    /// "F9". Empty when the key is turned off.
    pub key: String,
    /// The person speaks while the key is down.
    pub hold: bool,
    pub listening: bool,
    /// A press would start or stop it.
    pub ready: bool,
}

impl<'a> From<&'a Talk> for TalkKey<'a> {
    fn from(talk: &'a Talk) -> Self {
        Self {
            key: &talk.key,
            hold: talk.hold,
            listening: talk.listening,
            ready: talk.ready,
        }
    }
}

fn place() -> Id {
    Id::new("voice-typing")
}

pub fn set_talk(ctx: &Context, talk: Option<Talk>) {
    ctx.data_mut(|data| data.insert_temp(place(), talk));
}

pub fn talk(ctx: &Context) -> Option<Talk> {
    ctx.data(|data| data.get_temp::<Option<Talk>>(place()))
        .flatten()
}

/// The microphone beside a field was pressed. The words go into that field.
pub fn press_talk(ctx: &Context, field: Id) {
    ctx.memory_mut(|memory| memory.request_focus(field));
    ctx.data_mut(|data| data.insert_temp(place().with("pressed"), true));
    ctx.request_repaint();
}

/// Whether a microphone was pressed since the last look.
pub fn take_press(ctx: &Context) -> bool {
    ctx.data_mut(|data| data.remove_temp::<bool>(place().with("pressed")))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{RawInput, TextEdit};

    #[test]
    fn a_field_with_the_cursor_says_what_it_takes() {
        let ctx = Context::default();
        let (words, secret) = (Id::new("words"), Id::new("secret"));
        let mut texts = [String::new(), String::new()];
        let mut look = |focus: Option<Id>| {
            let mut found = None;
            let _ = ctx.run(RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    if let Some(id) = focus {
                        ui.memory_mut(|memory| memory.request_focus(id));
                    }
                    let [one, two] = &mut texts;
                    ui.add(TextEdit::singleline(one).id(words));
                    super::secret(ui, TextEdit::singleline(two).id(secret));
                    found = cursor(ctx);
                });
            });
            found
        };
        assert_eq!(look(None), None);
        assert_eq!(look(Some(words)), Some((words, Takes::Words)));
        assert_eq!(look(Some(secret)), Some((secret, Takes::Nothing)));
    }

    #[test]
    fn a_microphone_is_pressed_once_and_gives_its_field_the_cursor() {
        let ctx = Context::default();
        assert_eq!(talk(&ctx), None);
        let state = Talk {
            key: "F9".into(),
            hold: true,
            listening: false,
            ready: true,
        };
        set_talk(&ctx, Some(state.clone()));
        assert_eq!(talk(&ctx), Some(state));
        assert!(!take_press(&ctx));
        press_talk(&ctx, Id::new("reply"));
        assert!(take_press(&ctx) && !take_press(&ctx));
        assert_eq!(
            ctx.memory(|memory| memory.focused()),
            Some(Id::new("reply"))
        );
    }
}
