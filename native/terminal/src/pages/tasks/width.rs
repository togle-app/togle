//! How wide the list of tasks is, and the divider that changes it.
use crate::{theme::Palette, view::snap};
use egui::{Painter, Rect, vec2};

/// No list is narrower than this.
pub const LIST_MIN: f32 = 260.;
/// No list is wider than this.
pub const LIST_MAX: f32 = 560.;
/// The least that the open task keeps beside the list.
pub const DETAIL_MIN: f32 = 360.;
/// An arrow key moves the divider this far.
pub const STEP: f32 = 16.;
/// How wide the divider is to the pointer.
pub const GRIP: f32 = 12.;

/// The list in one window: how narrow and how wide it can be there, and how
/// wide it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ListLayout {
    pub min: f32,
    pub max: f32,
    pub width: f32,
}

/// The list beside the open task, in `available` points for both. It is as wide
/// as someone chose, or a part of the room when nobody did.
pub fn list_layout(available: f32, preferred: Option<f32>) -> ListLayout {
    let max = (available.floor() - DETAIL_MIN).clamp(LIST_MIN, LIST_MAX);
    let initial = (available * 0.30).round().clamp(284., 368.);
    let wanted = preferred.filter(|width| width.is_finite());
    let width = wanted.map_or(initial, f32::round).max(LIST_MIN).min(max);
    ListLayout {
        min: LIST_MIN,
        max,
        width,
    }
}

/// The width that someone chose before, from the text of its file. Anything but
/// a whole number inside the limits is no choice.
pub fn list_preference(saved: &str) -> Option<f32> {
    let width = saved.trim().parse::<u16>().ok()?;
    let width = f32::from(width);
    (LIST_MIN..=LIST_MAX).contains(&width).then_some(width)
}

/// The grip of the divider, in the middle of its height. The line beside it
/// turns to the color of the accent while someone holds it.
pub fn divider(painter: &Painter, place: Rect, p: &Palette, lit: bool) {
    let ppp = painter.pixels_per_point();
    if lit {
        let line = Rect::from_center_size(place.center(), vec2(2., place.height()));
        painter.rect_filled(snap(line, ppp), 0, p.accent);
    }
    let grip = Rect::from_center_size(place.center(), vec2(3., 42.));
    let color = if lit { p.accent } else { p.border };
    painter.rect_filled(snap(grip, ppp), 1.5, color);
}

#[cfg(test)]
mod tests {
    use super::*;

    // task list width fits beside the detail view and restores the preference
    // after the dock closes
    #[test]
    fn the_list_fits_beside_the_task_and_gets_its_chosen_width_back() {
        assert_eq!(list_layout(1160., Some(492.)).width, 492.);
        assert_eq!(list_layout(650., Some(492.)).width, 290.);
        assert_eq!(list_layout(1160., Some(10000.)).width, 560.);
        assert_eq!(list_layout(1160., Some(-1.)).width, 260.);
        assert_eq!(list_layout(1160., Some(f32::NAN)), list_layout(1160., None));
        for available in [650., 678., 750., 950., 1600.] {
            for preferred in [None, Some(300.), Some(492.), Some(9999.)] {
                let layout = list_layout(available, preferred);
                assert!(layout.width >= layout.min && layout.width <= layout.max);
                assert!(available - layout.width >= DETAIL_MIN);
            }
        }
        // At 1440 by 900 the sidebar leaves 1194 points.
        assert_eq!(list_layout(1194., None).width, 358.);
    }

    // task width storage ignores invalid widths
    #[test]
    fn only_a_whole_width_inside_the_limits_counts() {
        assert_eq!(list_preference("340"), Some(340.));
        assert_eq!(list_preference(" 260\n"), Some(260.));
        assert_eq!(list_preference("560"), Some(560.));
        for saved in ["", "300.8", "\"340\"", "259", "561", "-300", "wide"] {
            assert_eq!(list_preference(saved), None, "{saved}");
        }
    }
}
