//! Shadows with the numbers of the design's style sheets.
use egui::{Color32, Rect, Shape, epaint::RectShape, vec2};

/// `box-shadow: 0 y blur spread`.
#[derive(Clone, Copy)]
pub(super) struct Shadow {
    pub y: f32,
    pub blur: f32,
    pub spread: f32,
}

impl Shadow {
    /// The shadow of a box with round corners. Paint it before the box.
    pub(super) fn under(self, place: Rect, radius: f32, color: Color32) -> Shape {
        let rect = place.translate(vec2(0., self.y)).expand(self.spread);
        let side = rect.width().min(rect.height());
        if side <= 0. {
            return Shape::Noop;
        }
        // A browser blurs with a Gaussian whose deviation is half of the
        // blur. A straight ramp of this width spreads as far.
        let ramp = self.blur * 1.73;
        // A box smaller than its blur never casts the whole shadow.
        let color = color.gamma_multiply((side / ramp).min(1.));
        let corner = (radius + self.spread).max(0.) as u8;
        RectShape::filled(rect, corner, color)
            .with_blur_width(ramp.min(side))
            .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_box_smaller_than_its_spread_casts_nothing() {
        let shadow = Shadow {
            y: 14.,
            blur: 30.,
            spread: -18.,
        };
        let place = |height| Rect::from_min_size(egui::Pos2::ZERO, vec2(300., height));
        let cast = |height| shadow.under(place(height), 14., Color32::BLACK);
        assert!(matches!(cast(36.), Shape::Noop));
        let Shape::Rect(small) = cast(40.) else {
            panic!("a thin shadow");
        };
        let Shape::Rect(tall) = cast(200.) else {
            panic!("a whole shadow");
        };
        assert!(small.fill.a() < 30 && tall.fill == Color32::BLACK);
        assert_eq!(tall.rect.top(), 32.);
    }
}
