//! Private conversations with background agents. The desktop, paired computers
//! and the phone use the same thread, overview and composer.
mod overview;
pub mod rows;
mod thread;
use super::{Density, Icon, MessageAction, MessageComposer, ReplyDock, draw_chat_header};
use crate::theme::palette;
use chrono_tz::Tz;
use egui::{Align, Label, Layout, Rangef, Rect, RichText, Sense, Ui, vec2};
pub use overview::InboxOverview;
use std::collections::BTreeMap;
pub use thread::{InboxHeader, InboxHeaderAction, InboxTopic};
use thread::{Step, Thread, column};
use togle_session::{INBOX_LIMIT, InboxCommand, InboxDiscussion, InboxTurn, Service};

#[derive(Default)]
pub struct InboxEditor {
    // Unsent input stays on this device. The scope separates computers and
    // grants even if both hosts contain a copy of the same workspace.
    drafts: BTreeMap<(String, String), String>,
}

pub enum InboxAction {
    Change(InboxCommand),
    OpenTask(u64),
}

pub struct InboxOptions<'a> {
    pub scope: &'a str,
    /// The agent as the list names it, such as "Email · Work".
    pub label: &'a str,
    pub service: Option<Service>,
    /// Absent for the agent's own conversation.
    pub topic: Option<InboxTopic<'a>>,
    pub allow_task: bool,
    /// The configured time zone. The phone uses its own clock.
    pub zone: Option<Tz>,
}

impl InboxOptions<'_> {
    fn hint(&self, density: Density) -> String {
        match (density, self.topic) {
            (Density::Touch, _) => format!("Ask {}", self.label),
            (Density::Desktop, Some(topic)) => {
                format!("Ask about {}…", topic.sender.unwrap_or("this update"))
            }
            (Density::Desktop, None) => format!("Ask your {}…", agent_name(self.service)),
        }
    }
}

/// "Email agent", or the general name when a host sends no known service.
pub(super) fn agent_name(service: Option<Service>) -> String {
    format!("{} agent", service.map_or("Inbox", Service::label))
}

fn quote(text: &str, draft: &str) -> String {
    let remaining = INBOX_LIMIT.saturating_sub(draft.chars().count());
    if remaining < 4 {
        return draft.into();
    }
    let excerpt = text
        .chars()
        .take(800.min(remaining - 3))
        .collect::<String>();
    format!("“{excerpt}”\n{draft}")
}

impl InboxEditor {
    pub fn has_input(&self) -> bool {
        self.drafts.values().any(|text| !text.is_empty())
    }

    pub fn accepted(&mut self, scope: &str, channel: &str, command: &InboxCommand) {
        let key = (scope.into(), channel.into());
        if let InboxCommand::Ask {
            text, draft: false, ..
        } = command
            && self
                .drafts
                .get(&key)
                .is_some_and(|draft| draft.trim() == text.trim())
        {
            self.drafts.remove(&key);
        }
    }

    /// Drops what someone typed for a conversation that is gone.
    pub fn forget(&mut self, scope: &str, channel: &str) {
        self.drafts.remove(&(scope.into(), channel.into()));
    }

    /// Fills the remaining space. The conversation scrolls and the composer
    /// stays at the foot. `overview` draws above the agent's own conversation.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        density: Density,
        view: &InboxDiscussion,
        options: InboxOptions<'_>,
        overview: impl FnOnce(&mut Ui),
    ) -> Option<InboxAction> {
        let key = (options.scope.to_owned(), view.channel.clone());
        let draft = self.drafts.entry(key.clone()).or_default();
        let action = ui
            .push_id(("inbox-chat", &key), |ui| {
                conversation(ui, density, view, &options, draft, overview)
            })
            .inner;
        if draft.is_empty() {
            self.drafts.remove(&key);
        }
        action
    }
}

/// A scrolling page on the conversation's column, for a source that has no
/// conversation to show yet.
pub fn inbox_page<R>(ui: &mut Ui, density: Density, contents: impl FnOnce(&mut Ui) -> R) -> R {
    egui::ScrollArea::vertical()
        .id_salt("inbox-page")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            column(ui, density, |ui| {
                ui.add_space(if density == Density::Touch { 12. } else { 20. });
                contents(ui)
            })
            .inner
        })
        .inner
}

/// One update as its agent reported it, without a conversation or actions.
pub fn inbox_summary(
    ui: &mut Ui,
    density: Density,
    service: Option<Service>,
    turn: InboxTurn,
    zone: Option<Tz>,
) {
    let view = InboxDiscussion {
        channel: String::new(),
        revision: String::new(),
        turns: vec![turn],
        waiting: false,
        can_ask: false,
        task: None,
        notice: None,
    };
    let thread = Thread {
        density,
        view: &view,
        agent: &agent_name(service),
        service,
        topic: None,
        allow_task: false,
        zone,
    };
    thread.summary(ui);
}

fn conversation(
    ui: &mut Ui,
    density: Density,
    view: &InboxDiscussion,
    options: &InboxOptions<'_>,
    draft: &mut String,
    overview: impl FnOnce(&mut Ui),
) -> Option<InboxAction> {
    let touch = density == Density::Touch;
    let agent = agent_name(options.service);
    let thread = Thread {
        density,
        view,
        agent: &agent,
        service: options.service,
        topic: options.topic,
        allow_task: options.allow_task,
        zone: options.zone,
    };
    let input = ui.make_persistent_id("message");
    let edge = if touch { 12. } else { 20. };
    let mut width = Rangef::NOTHING;
    let dock = ReplyDock::new(ui, ui.id().with("dock"), if touch { 86. } else { 80. });
    let log = dock.transcript().show(ui, |ui| {
        let body = column(ui, density, |ui| {
            ui.spacing_mut().item_spacing.y = 0.;
            ui.add_space(edge);
            if options.topic.is_none() {
                overview(ui);
            }
            let result = thread.show(ui);
            let colors = palette(ui.visuals());
            if view.waiting {
                ui.add_space(edge);
                let status = format!("{agent} is working…");
                ui.label(RichText::new(status).size(13.).color(colors.muted));
            }
            if let Some(message) = &view.notice {
                ui.add_space(edge);
                ui.add(Label::new(RichText::new(message).size(13.).color(colors.wait)).wrap());
            }
            ui.add_space(edge);
            result
        });
        width = body.response.rect.x_range();
        body.inner
    });
    let (prompts, step) = log.inner;
    draw_chat_header(
        ui,
        Rect::from_x_y_ranges(width, log.inner_rect.y_range()),
        &prompts,
        "You",
    );
    let mut action = None;
    match step {
        Some(Step::Quote(text)) => {
            *draft = quote(&text, draft);
            ui.memory_mut(|memory| memory.request_focus(input));
        }
        Some(Step::Draft(text)) => {
            action = Some(InboxAction::Change(InboxCommand::Ask {
                revision: view.revision.clone(),
                text: text.into(),
                draft: true,
            }));
        }
        Some(Step::Handled(handled)) => {
            action = Some(InboxAction::Change(InboxCommand::SetHandled {
                revision: view.revision.clone(),
                handled,
            }));
        }
        Some(Step::CreateTask) => {
            action = Some(InboxAction::Change(InboxCommand::CreateTask {
                revision: view.revision.clone(),
            }));
        }
        Some(Step::ViewTask(id)) => action = Some(InboxAction::OpenTask(id)),
        None => {}
    }
    let send = dock.show(ui, |ui| {
        column(ui, density, |ui| {
            ui.spacing_mut().item_spacing.y = 0.;
            ui.add_space(if touch { 4. } else { 12. });
            if touch {
                privacy(ui, options.service);
            }
            let send = if view.can_ask {
                let composer = MessageComposer::Private {
                    hint: &options.hint(density),
                    can_send: !view.waiting,
                };
                composer.show(ui, density, input, draft).action == Some(MessageAction::Send)
            } else {
                let muted = palette(ui.visuals()).muted;
                let text = "Run a check first. Questions need a confirmed service connection.";
                ui.with_layout(Layout::top_down(Align::Center), |ui| {
                    ui.add(Label::new(RichText::new(text).size(13.).color(muted)).wrap());
                });
                false
            };
            ui.add_space(if touch { 8. } else { 20. });
            send
        })
        .inner
    });
    if send {
        action = Some(InboxAction::Change(InboxCommand::Ask {
            revision: view.revision.clone(),
            text: draft.trim().to_owned(),
            draft: false,
        }));
    }
    action
}

fn privacy(ui: &mut Ui, service: Option<Service>) {
    let muted = palette(ui.visuals()).muted;
    let service = service.map_or("the service", Service::label);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.;
        let (mark, _) = ui.allocate_exact_size(vec2(13., 17.), Sense::hover());
        let mark = Rect::from_center_size(mark.center(), vec2(13., 13.));
        Icon::Lock.paint(ui, mark, muted);
        let text = format!("Private chat · Nothing is sent to {service}");
        ui.add(Label::new(RichText::new(text).size(12.).color(muted)).truncate());
    });
    ui.add_space(8.);
}

#[cfg(all(test, feature = "window"))]
mod tests;

#[cfg(test)]
mod draft_tests {
    use super::*;

    #[test]
    fn only_the_accepted_input_is_cleared() {
        let mut input = InboxEditor::default();
        for scope in ["local", "other"] {
            input
                .drafts
                .insert((scope.into(), "a".into()), "Unsent".into());
        }
        let command = |text: &str, draft| InboxCommand::Ask {
            revision: "test".into(),
            text: text.into(),
            draft,
        };
        input.accepted("local", "a", &command("Unsent", true));
        input.accepted("local", "a", &command("Earlier text", false));
        assert_eq!(input.drafts.len(), 2);
        input.accepted("local", "a", &command("Unsent", false));
        assert_eq!(input.drafts.len(), 1);
        assert_eq!(input.drafts[&("other".into(), "a".into())], "Unsent");
        input.forget("local", "a");
        assert!(input.has_input());
        // The agent is gone, and nobody can see what someone typed to it.
        input.forget("other", "a");
        assert!(!input.has_input());
        let prior = "é".repeat(1995);
        let quoted = quote("中文 example", &prior);
        assert_eq!(quoted.chars().count(), 2000);
        assert!(quoted.ends_with(&prior));
    }
}
