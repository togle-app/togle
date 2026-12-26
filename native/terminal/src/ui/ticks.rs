//! How far a message of the person's has got, as a chat app draws it: a
//! clock, one tick, two gray ticks and two ticks in the accent.
use super::{Density, Icon};
use crate::theme::palette;
use egui::{Rect, Response, Sense, Shape, Stroke, Ui, Vec2, WidgetInfo, WidgetType, vec2};
use togle_session::ChatMeta;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ticks {
    /// Togle still holds it.
    Waiting,
    /// Handed to the agent. Its record does not show it yet.
    Sent,
    /// In the agent's own queue.
    Queued,
    Taken,
    /// Nobody knows whether it arrived.
    Unconfirmed,
}

impl From<ChatMeta> for Ticks {
    fn from(meta: ChatMeta) -> Self {
        if meta.delivered() {
            Self::Taken
        } else {
            Self::Sent
        }
    }
}

impl Ticks {
    const fn label(self, density: Density) -> &'static str {
        match (self, density) {
            (Self::Waiting, Density::Desktop) => "Waiting",
            (Self::Waiting, Density::Touch) => "Sending",
            (Self::Sent, Density::Desktop) => "Sent to the agent",
            (Self::Sent, Density::Touch) => "Sent to computer",
            (Self::Queued, _) => "The agent has it, and will take it in",
            (Self::Taken, Density::Desktop) => "The agent took it in",
            (Self::Taken, Density::Touch) => "Delivered to agent",
            (Self::Unconfirmed, _) => "Delivery unconfirmed",
        }
    }

    pub(super) const fn size(self, density: Density) -> Vec2 {
        match (density, self) {
            (Density::Touch, _) => vec2(16., 16.),
            (_, Self::Waiting | Self::Unconfirmed) => vec2(12., 12.),
            _ => vec2(16., 12.),
        }
    }

    pub fn show(self, ui: &mut Ui, density: Density) -> Response {
        let (rect, response) = ui.allocate_exact_size(self.size(density), Sense::hover());
        self.put(ui, density, rect, response)
    }

    pub(super) fn put(self, ui: &Ui, density: Density, rect: Rect, response: Response) -> Response {
        let label = self.label(density);
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Other, true, label));
        self.paint(ui, density, rect);
        response.on_hover_text(label)
    }

    pub(super) fn paint(self, ui: &Ui, density: Density, rect: Rect) {
        let colors = palette(ui.visuals());
        let ink = match self {
            Self::Taken => colors.accent,
            Self::Unconfirmed => colors.wait,
            _ => colors.muted,
        };
        if density == Density::Touch {
            let icon = match self {
                Self::Waiting => Some(Icon::Clock),
                Self::Sent => Some(Icon::Check),
                Self::Queued | Self::Taken => Some(Icon::DoubleCheck),
                Self::Unconfirmed => None,
            };
            if let Some(icon) = icon {
                icon.paint(ui, rect, ink);
                return;
            }
        }
        // The original draws them in a box 14 units high.
        let unit = rect.height() / 14.;
        let wide = matches!(self, Self::Sent | Self::Queued | Self::Taken);
        let corner = rect.center() - vec2(if wide { 18. } else { 14. }, 14.) * unit / 2.;
        let at = |(x, y): (f32, f32)| corner + vec2(x, y) * unit;
        let stroke = Stroke::new(1.6 * unit, ink);
        let line = |points: &[(f32, f32)]| {
            let points = points.iter().copied().map(at).collect();
            ui.painter().add(Shape::line(points, stroke));
        };
        match self {
            Self::Waiting | Self::Unconfirmed => {
                ui.painter().circle_stroke(at((7., 7.)), 5.2 * unit, stroke);
                if self == Self::Waiting {
                    line(&[(7., 4.2), (7., 7.), (9., 8.3)]);
                } else {
                    line(&[(7., 4.2), (7., 7.7)]);
                    ui.painter().circle_filled(at((7., 9.9)), 0.8 * unit, ink);
                }
            }
            Self::Sent => line(&[(5.5, 7.6), (8.7, 10.8), (15., 3.4)]),
            Self::Queued | Self::Taken => {
                line(&[(1.5, 7.6), (4.7, 10.8), (11., 3.4)]);
                line(&[(7.6, 10.4), (8.1, 10.9), (15., 3.4)]);
            }
        }
    }
}
