//! Session filters and status pills shared by the desktop and phone.
use super::lines::Passage;
use crate::theme::{palette, semibold};
use egui::{Color32, Response, Sense, Stroke, StrokeKind, Ui, WidgetInfo, WidgetType, pos2, vec2};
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
            // For a command that it started, and for nobody.
            Self::Watching => "Waiting",
            Self::Ready => "Ready for review",
            Self::Idle => "Idle",
            Self::Stopped => "Stopped",
            Self::Offline => "Offline",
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
    let fill = match tone {
        _ if works && response.is_pointer_button_down_on() => colors.raised,
        BarTone::Alarm => colors.danger_soft,
        BarTone::Plain | BarTone::Link => colors.surface,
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

/// The clock of another computer can be this much ahead.
const AHEAD: u64 = 60_000;
const DAY: u64 = 86_400_000;

impl SessionFilter {
    pub fn matches(self, status: SessionStatus, updated: u64, now: u64) -> bool {
        match self {
            Self::All => true,
            Self::Waiting => status == SessionStatus::Waiting,
            Self::Working => status == SessionStatus::Working,
            Self::Recent => {
                updated > 0
                    && updated <= now.saturating_add(AHEAD)
                    && now.saturating_sub(updated) < DAY
            }
        }
    }

    /// When [`Self::matches`] says something else about a session that does
    /// nothing until then.
    pub fn turns(self, updated: u64, now: u64) -> Option<u64> {
        if self != Self::Recent || updated == 0 {
            return None;
        }
        let from = updated.saturating_sub(AHEAD);
        let to = updated.saturating_add(DAY);
        [from, to].into_iter().find(|turn| *turn > now)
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

    #[test]
    fn the_next_turn_of_a_session_is_the_moment_when_it_gets_old() {
        let recent = |updated, now| {
            let status = SessionStatus::Idle;
            SessionFilter::Recent.matches(status, updated, now)
        };
        let start = 10 * DAY;
        // The second one comes from a computer whose clock is ahead.
        for updated in [start - 5, start + 2 * AHEAD, start - DAY, 0] {
            let mut now = start;
            let mut turns = 0;
            while let Some(turn) = SessionFilter::Recent.turns(updated, now) {
                assert_eq!(recent(updated, turn - 1), recent(updated, now));
                assert_ne!(recent(updated, turn), recent(updated, now));
                now = turn;
                turns += 1;
            }
            assert_eq!(recent(updated, now), recent(updated, now + 30 * DAY));
            let expected = match updated {
                at if at > start => 2,
                at if at > start - DAY => 1,
                _ => 0,
            };
            assert_eq!(turns, expected, "updated at {updated}");
        }
        assert_eq!(SessionFilter::All.turns(start, start), None);
    }
}
