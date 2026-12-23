//! Where a task stands, and the ring that shows it.
use super::{SessionStatus, activity::working_ring};
use crate::theme::palette;
use egui::{Color32, Pos2, Sense, Shape, Stroke, Ui, vec2};
use std::f32::consts::{FRAC_PI_2, TAU};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TaskStatus {
    NeedsInput,
    Working,
    Ready,
    Open,
    Resolved,
    Failed,
    Stopped,
    Offline,
}

impl TaskStatus {
    pub fn linked(state: &str, waiting: bool) -> Self {
        if waiting {
            return Self::NeedsInput;
        }
        match SessionStatus::from_report(state, false) {
            SessionStatus::Waiting => Self::NeedsInput,
            SessionStatus::Failed => Self::Failed,
            SessionStatus::Working | SessionStatus::Watching => Self::Working,
            SessionStatus::Idle => Self::Ready,
            SessionStatus::Stopped => Self::Stopped,
            SessionStatus::Offline => Self::Offline,
        }
    }

    pub fn includes(self, status: Self) -> bool {
        self == status
            || (self == Self::Open && !matches!(status, Self::Resolved | Self::NeedsInput))
    }

    /// Whether the task moves up in its list when it goes from this state to
    /// `next`. It does when someone has to act on it, or did. An agent that
    /// starts, finishes or loses contact leaves every row in its place.
    pub fn rises_to(self, next: Self) -> bool {
        matches!(next, Self::NeedsInput | Self::Failed)
            || matches!(self, Self::Open | Self::Resolved)
            || matches!(next, Self::Open | Self::Resolved)
    }

    pub const ALL: [Self; 5] = [
        Self::NeedsInput,
        Self::Working,
        Self::Ready,
        Self::Open,
        Self::Resolved,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::NeedsInput => "Needs input",
            Self::Working => "Working",
            Self::Ready => "Ready for review",
            Self::Open => "Open tasks",
            Self::Resolved => "Resolved",
            Self::Failed => "Needs attention",
            Self::Stopped => "Stopped",
            Self::Offline => "Offline",
        }
    }

    pub fn summary(self) -> &'static str {
        match self {
            Self::Open => "To do",
            Self::Resolved => "Done",
            _ => self.label(),
        }
    }

    pub fn color(self, ui: &Ui) -> Color32 {
        let colors = palette(ui.visuals());
        match self {
            Self::NeedsInput => colors.wait,
            Self::Working => colors.accent,
            Self::Ready => colors.ok,
            _ => colors.muted,
        }
    }

    /// The ring beside a line of text.
    pub fn mark(self, ui: &mut Ui, side: f32) {
        let (rect, _) = ui.allocate_exact_size(vec2(side, side), Sense::hover());
        self.paint(ui, rect.center(), side);
    }

    /// The design draws the ring on a square of 20 units.
    pub(super) fn paint(self, ui: &Ui, center: Pos2, side: f32) {
        let unit = side / 20.;
        let radius = 8. * unit;
        let color = self.color(ui);
        if self == Self::Working {
            // Each row and each page has a `Ui` of its own.
            return working_ring(ui, ui.id().with("ring"), center, radius, color);
        }
        let line = |color| Stroke::new(1.7 * unit, color);
        let painter = ui.painter();
        // How far the ring has come round. The rest of it stays faint.
        let sweep = match self {
            Self::NeedsInput => 0.54,
            Self::Ready => 0.86,
            Self::Resolved => {
                painter.circle_stroke(center, radius, line(color.gamma_multiply(0.24)));
                let tick = [(-4., 0.), (-1.3, 2.7), (4., -3.)];
                let points = tick.map(|(x, y)| center + vec2(x, y) * unit);
                painter.add(Shape::line(points.to_vec(), line(color)));
                return;
            }
            _ => {
                painter.circle_stroke(center, radius, line(color.gamma_multiply(0.6)));
                return;
            }
        };
        painter.circle_stroke(center, radius, line(color.gamma_multiply(0.24)));
        let points = (0..=20)
            .map(|step| {
                let angle = TAU * sweep * step as f32 / 20. - FRAC_PI_2;
                center + radius * vec2(angle.cos(), angle.sin())
            })
            .collect();
        painter.add(Shape::line(points, line(color)));
    }
}
