//! Metadata and live indicators shared by local and paired conversations.
//! These read the current view only. Repainting never starts a network read.
use egui::Ui;
use std::time::Duration;

/// How long a moving sign waits before its next step. Each step draws the
/// whole window again.
const STEP: Duration = Duration::from_millis(42);

pub(super) fn local_time(at: Option<u64>) -> Option<chrono::DateTime<chrono::Local>> {
    let millis = at.filter(|v| (1..=253_402_300_799_999).contains(v))?;
    let stamp = chrono::DateTime::from_timestamp_millis(millis as i64)?;
    Some(stamp.with_timezone(&chrono::Local))
}

/// A moment on a page, for example "Tue, Dec 22, 10:29 PM".
pub fn moment(at: u64) -> Option<String> {
    let at = local_time(Some(at))?;
    Some(at.format("%a, %b %-d, %-I:%M %p").to_string())
}

/// The time of a message on its day.
pub(crate) fn clock_time(at: Option<u64>) -> Option<String> {
    Some(local_time(at)?.format("%H:%M").to_string())
}

/// Seconds for a moving sign, or nothing while it should rest: out of sight,
/// in a window without the focus, or for someone who wants no motion.
pub(crate) fn clock(ui: &Ui, rect: egui::Rect) -> Option<f64> {
    // Each new surface on Android gets a new input state, which starts without
    // the focus. The window itself says in every frame whether it has it.
    let focused = ui.input(|input| input.viewport().focused.unwrap_or(input.focused));
    if ui.style().animation_time <= 0. || !ui.is_rect_visible(rect) || !focused {
        return None;
    }
    crate::canvas::after(ui.ctx(), STEP);
    Some(ui.input(|input| input.time))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hide_missing_or_invalid_message_times() {
        for at in [None, Some(0), Some(u64::MAX)] {
            assert!(local_time(at).is_none());
        }
        let at = 1_783_942_718_201;
        assert_eq!(local_time(Some(at)).unwrap().timestamp_millis(), at as i64);
    }

    #[test]
    fn a_sign_moves_when_the_window_says_that_it_has_the_focus() {
        let moves = |window: Option<bool>, input: bool| {
            let ctx = egui::Context::default();
            let mut raw = egui::RawInput {
                focused: input,
                ..Default::default()
            };
            let root = raw.viewports.get_mut(&egui::ViewportId::ROOT).unwrap();
            root.focused = window;
            let mut moves = false;
            let _ = ctx.run(raw, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    moves = clock(ui, ui.max_rect()).is_some();
                });
            });
            moves
        };
        assert!(moves(Some(true), false), "a new input state on Android");
        assert!(!moves(Some(false), true), "another window has the focus");
        assert!(moves(None, true), "only the input knows it");
        assert!(!moves(None, false), "only the input knows it");
    }
}
