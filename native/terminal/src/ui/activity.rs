//! Metadata and live indicators shared by local and paired conversations.
//! These read the current view only. Repainting never starts a network read.
use egui::{Color32, Id, Pos2, Shape, Stroke, Ui, vec2};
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

/// How far the ring of `own` has come round. Each has a start and a pace of
/// its own, about 1.45 seconds for a turn. So no two agents turn in step.
fn turn(own: Id, time: f64) -> f32 {
    let share = |bits: u64| (bits & 0xffff) as f64 / 65_536.;
    let pace = 1.45 * (0.85 + 0.3 * share(own.value()));
    (time / pace + share(own.value() >> 16)).fract() as f32
}

/// The track is stationary. Only the short solid arc turns, following
/// TaskSessionRow and task-review.css. `own` stays the same for one agent.
pub(super) fn working_ring(ui: &Ui, own: Id, center: Pos2, radius: f32, ink: Color32) {
    let p = ui.painter();
    let rect = egui::Rect::from_center_size(center, vec2(radius, radius) * 2.);
    let phase = clock(ui, rect).map_or(0., |time| turn(own, time));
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
    fn agents_never_turn_in_step() {
        let rings = ["Paint the fence", "Plant tulips", "Fix the gate"].map(Id::new);
        for (at, one) in rings.iter().enumerate() {
            let frame = 0.042;
            let step = (turn(*one, 9. + frame) - turn(*one, 9.)).rem_euclid(1.);
            assert!((0.024..0.035).contains(&step), "{step}");
            for other in &rings[at + 1..] {
                let apart = |time| (turn(*one, time) - turn(*other, time)).rem_euclid(1.);
                let ever = (0..600).map(|second| apart(f64::from(second)));
                assert!(ever.filter(|apart| !(0.02..0.98).contains(apart)).count() < 60);
                assert_ne!(turn(*one, 0.), turn(*other, 0.));
            }
        }
    }

    #[test]
    fn hide_missing_or_invalid_message_times() {
        for at in [None, Some(0), Some(u64::MAX)] {
            assert!(local_time(at).is_none());
        }
        let at = 1_783_942_718_201;
        assert_eq!(local_time(Some(at)).unwrap().timestamp_millis(), at as i64);
    }
}
