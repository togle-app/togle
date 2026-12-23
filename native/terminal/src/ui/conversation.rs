//! The boxes that people write in. An agent has its own reply box. Ask Geni
//! and Inbox share one composer.
pub(crate) mod editor;
pub(crate) mod keys;
mod reply;
use super::{Density, ToolbarIcon};
use crate::theme::palette;
use editor::Editor;
use egui::{Frame, Id, Margin, Rect, Sense, Stroke, Ui, UiBuilder, Vec2, pos2, vec2};
pub use reply::{ReplyBox, TalkKey, Turn};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageAction {
    Attach,
    ToggleShortcuts,
    Send,
    /// Stop the agent and send this first.
    Interrupt,
    Stop,
    /// Bring the last queued message back.
    Recall,
    /// Start or stop speaking into the reply.
    Talk,
}

#[derive(Clone, Copy, Debug)]
pub struct ComposerResponse {
    pub changed: bool,
    pub action: Option<MessageAction>,
    pub rect: Rect,
}

impl Default for ComposerResponse {
    fn default() -> Self {
        Self {
            changed: false,
            action: None,
            rect: Rect::NOTHING,
        }
    }
}

const ASSISTANT_BYTES: usize = 8_000;
/// The most characters of a question about a meeting.
const MEETING_LIMIT: usize = 6_000;

#[derive(Clone, Copy)]
pub enum MessageComposer<'a> {
    /// A question to a background agent. Nothing reaches its service.
    Private { hint: &'a str, can_send: bool },
    Assistant {
        /// The assistant's own name.
        name: &'a str,
        shortcuts: bool,
        responding: bool,
        available: bool,
    },
    /// A question to Geni about one meeting.
    Meeting {
        hint: &'a str,
        responding: bool,
        available: bool,
    },
}

/// The sizes of one composer. The buttons stay beside the last line.
struct Look {
    radius: u8,
    margin: Margin,
    gap: f32,
    button: f32,
    text: f32,
    lowest: f32,
    tallest: f32,
}

impl MessageComposer<'_> {
    fn look(self, density: Density) -> Look {
        match (self, density) {
            (Self::Assistant { .. }, Density::Desktop) => Look {
                radius: 13,
                margin: Margin::same(8),
                gap: 7.,
                button: 30.,
                text: 13.,
                lowest: 30.,
                tallest: 118.,
            },
            (Self::Meeting { .. }, Density::Desktop) => Look {
                radius: 14,
                margin: Margin {
                    left: 12,
                    right: 8,
                    top: 7,
                    bottom: 7,
                },
                gap: 8.,
                button: 30.,
                text: 14.,
                lowest: 33.,
                tallest: 115.,
            },
            (Self::Private { .. }, Density::Desktop) => Look {
                radius: 14,
                margin: Margin::symmetric(8, 2),
                gap: 3.,
                button: 30.,
                text: 13.,
                lowest: 42.,
                tallest: 112.,
            },
            (_, Density::Touch) => {
                let assistant = matches!(self, Self::Assistant { .. });
                Look {
                    radius: if assistant { 14 } else { 20 },
                    margin: Margin::symmetric(4, 2),
                    gap: 3.,
                    button: 42.,
                    text: 15.,
                    lowest: 44.,
                    tallest: if assistant { 135. } else { 104. },
                }
            }
        }
    }

    fn fits(self, text: &str) -> bool {
        match self {
            Self::Private { .. } => text.chars().count() <= togle_session::INBOX_LIMIT,
            Self::Meeting { .. } => text.chars().count() <= MEETING_LIMIT,
            Self::Assistant { .. } => text.len() <= ASSISTANT_BYTES,
        }
    }

    fn limit(self) -> usize {
        match self {
            Self::Private { .. } => togle_session::INBOX_LIMIT,
            Self::Meeting { .. } => MEETING_LIMIT,
            Self::Assistant { .. } => ASSISTANT_BYTES,
        }
    }

    fn hint(self, touch: bool, width: f32) -> String {
        match self {
            Self::Private { hint, .. } | Self::Meeting { hint, .. } => hint.to_owned(),
            Self::Assistant { name, .. } => {
                if touch && (width < 340. || name.chars().count() > 7) {
                    format!("Ask {name}")
                } else {
                    format!("Ask {name} or type / for skills")
                }
            }
        }
    }

    /// The button before the text.
    fn leading(self, ui: &mut Ui, density: Density) -> Option<MessageAction> {
        let Self::Assistant {
            shortcuts,
            responding,
            ..
        } = self
        else {
            return None;
        };
        let (icon, label) = match (density, shortcuts) {
            (Density::Desktop, _) => (ToolbarIcon::Slash, "Skills"),
            (Density::Touch, true) => (ToolbarIcon::Close, "Close skills"),
            (Density::Touch, false) => (ToolbarIcon::Slash, "Choose skill"),
        };
        ui.add_enabled_ui(!responding, |ui| icon.show(ui, density, shortcuts, label))
            .inner
            .clicked()
            .then_some(MessageAction::ToggleShortcuts)
    }

    /// Send, or Stop while Geni answers.
    fn trailing(self, ui: &mut Ui, density: Density, enabled: bool) -> bool {
        let (icon, label) = match self {
            Self::Assistant {
                name,
                responding: true,
                ..
            } => {
                let label = match density {
                    Density::Desktop => "Stop answer".to_owned(),
                    Density::Touch => format!("Stop {name}’s answer"),
                };
                (ToolbarIcon::StopAnswer, label)
            }
            Self::Assistant { name, .. } => (ToolbarIcon::Ask, format!("Send to {name}")),
            Self::Meeting {
                responding: true, ..
            } => (ToolbarIcon::StopAnswer, "Stop Geni".to_owned()),
            Self::Meeting { .. } => (ToolbarIcon::Ask, "Send to Geni".to_owned()),
            _ if density == Density::Desktop => (ToolbarIcon::Send, "Send".to_owned()),
            _ => (ToolbarIcon::Submit, "Send".to_owned()),
        };
        ui.add_enabled_ui(enabled, |ui| icon.show(ui, density, false, &label))
            .inner
            .clicked()
    }

    pub fn show(
        self,
        ui: &mut Ui,
        density: Density,
        id: Id,
        draft: &mut String,
    ) -> ComposerResponse {
        let touch = density == Density::Touch;
        let look = self.look(density);
        let colors = palette(ui.visuals());
        let (ready, responding) = match self {
            Self::Private { can_send, .. } => (can_send, false),
            Self::Assistant {
                available,
                responding,
                ..
            }
            | Self::Meeting {
                available,
                responding,
                ..
            } => (available, responding),
        };
        let mut output = ComposerResponse::default();
        let focused = ui.memory(|memory| memory.has_focus(id));
        let enter = !touch && !responding && keys::submitted(ui, id).is_some();
        let border = if focused { colors.accent } else { colors.line };
        let frame = Frame::new()
            .fill(colors.surface)
            .stroke(Stroke::new(1.0_f32, border))
            .corner_radius(look.radius)
            .inner_margin(look.margin);
        output.rect = frame
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                let leading = matches!(self, Self::Assistant { .. });
                let step = look.button + look.gap;
                let before = match leading {
                    true => step,
                    false if touch => 7.,
                    false => 0.,
                };
                let width = ui.available_width();
                let field = (width - before - step).max(24.);
                let hint = self.hint(touch, ui.ctx().content_rect().width());
                let label = match self {
                    Self::Private { .. } => hint.clone(),
                    Self::Meeting { .. } => "Message Geni about this meeting".to_owned(),
                    Self::Assistant { name, .. } => format!("Ask {name} a question"),
                };
                let editor = Editor {
                    id,
                    hint: &hint,
                    label: &label,
                    size: look.text,
                    lowest: look.lowest,
                    tallest: look.tallest,
                    // A long paste stays whole on the desktop. Its first
                    // part alone must never go out without notice.
                    limit: match self {
                        Self::Private { .. } | Self::Meeting { .. } if !touch => usize::MAX,
                        _ => self.limit(),
                    },
                };
                let height = editor.height(ui, draft, field);
                let (row, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
                // Center a single line. A longer message keeps the buttons low.
                let foot = row.bottom() - (look.lowest - look.button) / 2. - look.button;
                let slot = |x: f32| {
                    let place = Rect::from_min_size(pos2(x, foot), Vec2::splat(look.button));
                    UiBuilder::new().max_rect(place).id_salt(x.to_bits())
                };
                if leading {
                    output.action = ui
                        .scope_builder(slot(row.left()), |ui| self.leading(ui, density))
                        .inner;
                }
                let place = Rect::from_min_size(row.min + vec2(before, 0.), vec2(field, height));
                output.changed = editor.show(ui, place, draft);
                let written = !draft.trim().is_empty() && self.fits(draft);
                let enabled = ready && (responding || written);
                let clicked = ui
                    .scope_builder(slot(row.right() - look.button), |ui| {
                        self.trailing(ui, density, enabled)
                    })
                    .inner;
                if output.action.is_none() && (clicked || (enter && enabled)) {
                    output.action = Some(if responding {
                        MessageAction::Stop
                    } else {
                        MessageAction::Send
                    });
                }
            })
            .response
            .rect;
        if !self.fits(draft) {
            ui.colored_label(
                colors.danger,
                match self {
                    Self::Private { .. } => "Messages can be up to 2,000 characters.",
                    Self::Meeting { .. } => "Messages can be up to 6,000 characters.",
                    Self::Assistant { .. } => "Messages can be up to 8 KB.",
                },
            );
        }
        output
    }
}
