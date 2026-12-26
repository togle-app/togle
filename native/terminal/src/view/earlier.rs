//! The way to what came before the first part of a list or a conversation.
use super::{El, Look, btn, row};
use crate::theme::Palette;

/// `what` names what the list has, such as "messages". Nobody can ask again
/// while the part before is on its way. On a phone, which is `narrow`, a
/// finger has more room to hit it.
pub fn earlier<'a, A>(
    p: &'static Palette,
    what: &str,
    reading: bool,
    narrow: bool,
    to: A,
) -> El<'a, A> {
    let words = match reading {
        true => format!("Reading earlier {what}…"),
        false => format!("Show earlier {what}"),
    };
    let button = btn(p, Look::Quiet, words)
        .when(narrow, |el| el.min_h(40.))
        .disabled(reading)
        .on(to);
    // Its words begin where the ones below it begin.
    row().ml(-7.).kid(button)
}
