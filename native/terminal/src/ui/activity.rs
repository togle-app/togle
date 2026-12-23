//! Metadata and live indicators shared by local and paired conversations.
//! These read the current view only. Repainting never starts a network read.
use egui::{Color32, Pos2, Shape, Stroke, Ui, vec2};
use std::f32::consts::{FRAC_PI_2, TAU};
use std::time::Duration;

pub(super) fn local_time(at: Option<u64>) -> Option<chrono::DateTime<chrono::Local>> {
    let millis = at.filter(|v| (1..=253_402_300_799_999).contains(v))?;
    let stamp = chrono::DateTime::from_timestamp_millis(millis as i64)?;
    Some(stamp.with_timezone(&chrono::Local))
}

/// A moment on a page, for example "Tue, Dec 22, 10:29 PM".
pub(super) fn moment(at: u64) -> Option<String> {
    let at = local_time(Some(at))?;
    Some(at.format("%a, %b %-d, %-I:%M %p").to_string())
}

/// The time of a message on its day.
pub(super) fn clock_time(at: Option<u64>) -> Option<String> {
    Some(local_time(at)?.format("%H:%M").to_string())
}

/// Seconds for a moving indicator, or nothing while it should rest.
pub(super) fn clock(ui: &Ui, rect: egui::Rect) -> Option<f64> {
    if ui.style().animation_time <= 0. || !ui.is_rect_visible(rect) || !ui.input(|i| i.focused) {
        return None;
    }
    ui.ctx().request_repaint_after(Duration::from_millis(42));
    Some(ui.input(|input| input.time))
}

/// The track is stationary. Only the short solid arc turns, one rotation
/// every 1.45 seconds, following TaskSessionRow and task-review.css.
pub(super) fn working_ring(ui: &Ui, center: Pos2, radius: f32, ink: Color32) {
    let p = ui.painter();
    let rect = egui::Rect::from_center_size(center, vec2(radius, radius) * 2.);
    let phase = clock(ui, rect).unwrap_or_default().rem_euclid(1.45) as f32 / 1.45;
    let point = |fraction: f32| {
        let a = TAU * fraction - FRAC_PI_2;
        center + vec2(a.cos(), a.sin()) * radius
    };
    for dot in 0..12 {
        p.circle_filled(
            point(dot as f32 / 12.),
            radius * 0.14,
            ink.gamma_multiply(0.36),
        );
    }
    let arc = (0..=14)
        .map(|i| point(phase + i as f32 * (0.30 / 14.)))
        .collect();
    p.add(Shape::line(arc, Stroke::new(radius * 0.31, ink)));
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
}
