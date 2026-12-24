//! Session filters and status pills shared by the desktop and phone.
use super::{Density, agent_row::status_icon, lines::Passage};
use crate::theme::{palette, semibold};
use egui::{
    Color32, FontId, Response, RichText, Sense, Stroke, StrokeKind, Ui, WidgetInfo, WidgetType,
    pos2, vec2,
};
use togle_session::AgentStatus;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum SessionStatus {
    Waiting,
    Failed,
    Working,
    Watching,
    Ready,
    Idle,
    Stopped,
    Offline,
}

impl From<AgentStatus> for SessionStatus {
    fn from(status: AgentStatus) -> Self {
        match status {
            AgentStatus::Waiting => Self::Waiting,
            AgentStatus::Failed => Self::Failed,
            AgentStatus::Working => Self::Working,
            AgentStatus::Watching => Self::Watching,
            AgentStatus::Ready => Self::Ready,
            AgentStatus::Idle => Self::Idle,
            AgentStatus::Stopped => Self::Stopped,
            AgentStatus::Offline => Self::Offline,
        }
    }
}

impl SessionStatus {
    pub const ORDER: [Self; 8] = [
        Self::Waiting,
        Self::Failed,
        Self::Working,
        Self::Watching,
        Self::Ready,
        Self::Idle,
        Self::Stopped,
        Self::Offline,
    ];

    pub fn from_report(state: &str, pending: bool) -> Self {
        AgentStatus::from_report(state, pending).into()
    }

    pub fn from_local(row: &togle_session::Session) -> Self {
        // A question can stay open while its turn keeps working. A
        // stopped, failed or disconnected session still takes precedence.
        Self::from_report(row.agent_status().as_str(), row.waiting > 0)
    }

    pub fn heading(self) -> &'static str {
        match self {
            Self::Waiting => "Waiting for you",
            Self::Failed => "Needs attention",
            Self::Working => "Working",
            Self::Watching => "Background",
            Self::Ready => "Ready for review",
            Self::Idle => "Idle",
            Self::Stopped => "Stopped",
            Self::Offline => "Offline",
        }
    }

    pub(super) fn colors(self, ui: &Ui) -> (egui::Color32, egui::Color32) {
        let colors = palette(ui.visuals());
        match self {
            Self::Waiting => (colors.wait, colors.wait_soft),
            Self::Failed => (colors.danger, colors.danger_soft),
            Self::Working | Self::Watching => (colors.accent, colors.accent_soft),
            Self::Ready => (colors.ok, colors.ok_soft),
            Self::Idle | Self::Stopped | Self::Offline => (colors.muted, colors.raised),
        }
    }
    pub(super) fn short(self) -> &'static str {
        if self == Self::Waiting {
            "Waiting"
        } else {
            self.heading()
        }
    }

    /// The word of a pill. A phone names a state in full.
    pub(super) fn word(self, density: Density) -> &'static str {
        match (density, self) {
            (Density::Desktop, _) => self.short(),
            (Density::Touch, Self::Failed) => "Failed",
            (Density::Touch, _) => self.heading(),
        }
    }

    /// The width of a pill that says this.
    pub(super) fn width_of(self, ui: &Ui, density: Density, says: &str) -> f32 {
        let look = Pill::of(density);
        look.before + self.words(ui, &look, says).width().ceil() + AFTER
    }

    fn words(self, ui: &Ui, look: &Pill, says: &str) -> Passage {
        let (ink, _) = self.colors(ui);
        let font = look.font.clone();
        Passage::new(ui, says, font, ink, look.line, f32::INFINITY)
    }

    /// Its mark and its word in a rounded box.
    pub fn pill(self, ui: &mut Ui, density: Density) {
        self.pill_saying(ui, density, self.word(density));
    }

    /// Preserve space for the session title and controls in narrow headers.
    /// The state remains available to screen readers when only its mark fits.
    pub fn pill_fitting(self, ui: &mut Ui, density: Density, max_width: f32) {
        self.pill_saying_fitting(ui, density, self.word(density), max_width);
    }

    /// Its mark with more exact words, such as "Question for you".
    pub fn pill_saying(self, ui: &mut Ui, density: Density, says: &str) {
        self.pill_saying_fitting(ui, density, says, f32::INFINITY);
    }

    /// A custom status also keeps its exact description when space is tight.
    pub fn pill_saying_fitting(self, ui: &mut Ui, density: Density, says: &str, max_width: f32) {
        let look = Pill::of(density);
        let (_, fill) = self.colors(ui);
        let words = self.words(ui, &look, says);
        let width = look.before + words.width().ceil() + AFTER;
        let height = look.line + 2. * look.above;
        if width > max_width {
            let size = vec2(height.min(max_width.max(0.)), height);
            let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
            response.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, says));
            if rect.width() >= 14. {
                status_icon(ui, response.id, rect.center(), self);
            }
            response.on_hover_text(says);
            return;
        }
        let size = vec2(width, height);
        let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
        ui.painter().rect_filled(rect, 12, fill);
        let start = rect.min + vec2(look.before, look.above);
        words.show(ui, start, response.id.with("words"));
        let mark = pos2(rect.left() + look.mark, rect.center().y);
        status_icon(ui, response.id, mark, self);
    }
}

/// The room after the word.
const AFTER: f32 = 8.;

struct Pill {
    font: FontId,
    line: f32,
    above: f32,
    /// The middle of the mark, and where the word starts.
    mark: f32,
    before: f32,
}

impl Pill {
    fn of(density: Density) -> Self {
        match density {
            Density::Desktop => Self {
                font: semibold(11.),
                line: 14.,
                above: 4.,
                mark: 12.,
                before: 24.,
            },
            Density::Touch => Self {
                font: semibold(11.),
                line: 16.,
                above: 3.,
                mark: 14.,
                before: 25.,
            },
        }
    }
}

/// What a small button in the bar of a session means.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarTone {
    Plain,
    /// Something that can do harm is on.
    Alarm,
    /// It leads to another page.
    Link,
}

/// The width of a [`bar_button`] with this label.
pub fn bar_button_width(ui: &Ui, label: &str) -> f32 {
    let ink = egui::Color32::PLACEHOLDER;
    let words = Passage::new(ui, label, semibold(12.), ink, 17., f32::INFINITY);
    words.width().ceil() + 20.
}

/// A small button in the bar of a session on a phone. A finger can also press
/// a little above it and below it.
pub fn bar_button(ui: &mut Ui, label: &str, tone: BarTone, enabled: bool) -> Response {
    let colors = palette(ui.visuals());
    let (ink, edge) = match tone {
        BarTone::Plain => (colors.ink, colors.line),
        BarTone::Alarm => (colors.danger, colors.danger),
        BarTone::Link => (colors.accent, colors.line),
    };
    let faint = |color: Color32| color.gamma_multiply(if enabled { 1. } else { 0.5 });
    let ink = faint(ink);
    let words = Passage::new(ui, label, semibold(12.), ink, 17., f32::INFINITY);
    let size = vec2(bar_button_width(ui, label), 32.);
    let (id, rect) = ui.allocate_space(size);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let response = ui.interact(rect.expand2(vec2(0., 5.)), id, sense);
    let works = enabled && ui.is_enabled();
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, works, label));
    let fill = if works && response.is_pointer_button_down_on() {
        colors.raised
    } else {
        colors.surface
    };
    let edge = if response.has_focus() {
        colors.accent
    } else {
        faint(edge)
    };
    let line = Stroke::new(1_f32, edge);
    ui.painter().rect(rect, 9, fill, line, StrokeKind::Inside);
    let top = rect.center().y - words.height() / 2.;
    words.paint(ui, pos2(rect.left() + 10., top));
    response
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum SessionFilter {
    #[default]
    All,
    Waiting,
    Working,
    Recent,
}

impl SessionFilter {
    pub const ALL: [Self; 4] = [Self::All, Self::Waiting, Self::Working, Self::Recent];

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Waiting => "Waiting",
            Self::Working => "Working",
            Self::Recent => "Recent",
        }
    }

    pub fn matches(self, status: SessionStatus, updated: u64, now: u64) -> bool {
        match self {
            Self::All => true,
            Self::Waiting => status == SessionStatus::Waiting,
            Self::Working => status == SessionStatus::Working,
            Self::Recent => {
                updated > 0
                    && updated <= now.saturating_add(60_000)
                    && now.saturating_sub(updated) < 86_400_000
            }
        }
    }
}

impl SessionFilter {
    pub fn count(counts: &mut [usize; 4], status: SessionStatus, updated: u64, now: u64) {
        for (index, filter) in Self::ALL.into_iter().enumerate() {
            counts[index] += usize::from(filter.matches(status, updated, now));
        }
    }

    /// Keep the order, time window and counts identical on mobile and desktop.
    pub fn show(&mut self, ui: &mut Ui, density: Density, counts: [usize; 4]) {
        let colors = palette(ui.visuals());
        let touch = density == Density::Touch;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = if touch { 2.0 } else { 4.0 };
            if !touch {
                ui.spacing_mut().button_padding.x = 4.;
            }
            for (index, filter) in Self::ALL.into_iter().enumerate() {
                let selected = *self == filter;
                let label = if index == 0 {
                    "All".to_string()
                } else {
                    format!("{} {}", filter.label(), counts[index])
                };
                let style = RichText::new(label)
                    .font(semibold(if touch { 12.0 } else { 11.0 }))
                    .color(if selected {
                        colors.accent
                    } else if touch {
                        colors.ink
                    } else {
                        colors.muted
                    });
                let button = egui::Button::selectable(selected, style)
                    .frame_when_inactive(!touch)
                    .min_size(if touch {
                        egui::vec2(43.0, 38.0)
                    } else {
                        egui::vec2(24.0, 26.0)
                    })
                    .corner_radius(if touch { 18 } else { 7 })
                    .fill(if selected {
                        colors.accent_soft
                    } else {
                        colors.surface
                    })
                    .stroke(egui::Stroke::new(
                        1.0_f32,
                        if selected { colors.accent } else { colors.line },
                    ));
                let response = ui.add(button);
                if response.clicked() {
                    *self = filter;
                }
                if filter == Self::Recent {
                    response.on_hover_text("Updated in the last 24 hours");
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_conversation_from_outside_shows_what_its_agent_does() {
        let row = |more: serde_json::Value| -> togle_session::Session {
            let mut row = serde_json::json!({
                "id": 7, "pid": 0, "folder": "/work/project", "ended": true,
                "cli": {"id": "claude", "name": "Default", "provider": "claude"},
            });
            row.as_object_mut()
                .unwrap()
                .extend(more.as_object().unwrap().clone());
            serde_json::from_value(row).unwrap()
        };
        let state = |more| SessionStatus::from_local(&row(more));
        let json = |text| serde_json::from_str(text).unwrap();
        assert_eq!(state(json("{}")), SessionStatus::Stopped);
        assert_eq!(state(json(r#"{"outside":"saved"}"#)), SessionStatus::Idle);
        let busy = json(r#"{"outside":"terminal","working":true}"#);
        assert_eq!(state(busy), SessionStatus::Working);
        let asks = json(r#"{"outside":"window","working":true,"waiting":1}"#);
        assert_eq!(state(asks), SessionStatus::Waiting);
        let asks = json(r#"{"ended":false,"agent_status":"working","working":true,"waiting":1}"#);
        assert_eq!(state(asks), SessionStatus::Waiting);
        let ended = json(r#"{"agent_status":"working","working":true,"waiting":1}"#);
        assert_eq!(state(ended), SessionStatus::Stopped);
    }

    #[test]
    fn recent_uses_activity_and_waiting_takes_precedence_over_working() {
        let status = SessionStatus::from_report("working", true);
        assert!(SessionFilter::Waiting.matches(status, 0, 1));
        assert!(!SessionFilter::Working.matches(status, 0, 1));
        assert!(SessionFilter::Recent.matches(status, 1, 86_400_000));
        assert!(!SessionFilter::Recent.matches(status, 1, 86_400_001));
        assert!(!SessionFilter::Recent.matches(status, 0, 1));
        assert_eq!(
            SessionStatus::from_report("stopped", true),
            SessionStatus::Stopped
        );
    }
}
