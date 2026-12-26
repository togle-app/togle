//! Parts of a conversation on a phone: the cards that ask something, the
//! pictures, the facts about the session and the way it sits on a wide screen.
mod cards;
mod details;
mod person;
mod picture;
mod sign_in;
use crate::theme::palette;
pub use cards::{ApprovalCard, QuestionCard, thread_status};
pub use details::{AccountLimit, SessionFacts, SessionReadings};
use egui::{Align2, Stroke, Ui, UiBuilder, vec2};
pub use person::{Picture, Reached, attachments, attachments_width};
pub use picture::{Loaded, PictureView, picture_page};
pub use sign_in::{SignIn, SignInRequest};

/// The space at both sides of a conversation on a phone.
pub fn thread_side(width: f32) -> f32 {
    (width * 0.03).clamp(14., 26.).round()
}

/// The page of a session. On a wide screen it stands in the middle.
pub fn thread_page<R>(ui: &mut Ui, contents: impl FnOnce(&mut Ui) -> R) -> R {
    let room = ui.available_rect_before_wrap();
    if room.width() <= 800. {
        return contents(ui);
    }
    let size = vec2(room.width().min(820.), room.height());
    let place = Align2::CENTER_TOP.align_size_within_rect(size, room);
    let shown = contents(&mut ui.new_child(UiBuilder::new().max_rect(place)));
    let line = Stroke::new(1_f32, palette(ui.visuals()).line);
    for x in [place.left(), place.right()] {
        ui.painter().vline(x, place.y_range(), line);
    }
    ui.advance_cursor_after_rect(room);
    shown
}
