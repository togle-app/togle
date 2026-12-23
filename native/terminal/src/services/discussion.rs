use super::{InboxUpdate, ServiceDestination};
use chrono_tz::Tz;
use eframe::egui;
use std::time::{Duration, Instant};
use togle_native_host::Client;
use togle_native_terminal::ui::{
    Density, InboxAction, InboxEditor, InboxOptions, InboxTopic, inbox_page,
};
use togle_session::{
    Action, InboxCommand, InboxDiscussion, InboxItem, InboxTarget, InboxUpdateRef, Reply,
    ScheduledJob,
};

#[derive(Default)]
pub(super) struct DiscussionPanel {
    current: Option<(InboxTarget, InboxDiscussion, Instant)>,
    editor: InboxEditor,
}

/// The agent, and the update that the person opened.
pub(super) struct Subject<'a> {
    pub job: &'a ScheduledJob,
    pub selected: Option<(InboxUpdate, &'a InboxItem)>,
    pub run: Option<u64>,
    pub zone: Tz,
}

impl DiscussionPanel {
    pub(super) fn has_input(&self) -> bool {
        self.editor.has_input()
    }

    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        client: &mut Client,
        subject: Subject<'_>,
        overview: impl FnOnce(&mut egui::Ui),
    ) -> (Option<Action>, Option<ServiceDestination>) {
        let Subject {
            job,
            selected,
            run,
            zone,
        } = subject;
        let target = InboxTarget {
            job: job.id,
            version: job.version,
            update: selected.map(|(update, item)| InboxUpdateRef {
                job: job.id,
                checked_at: update.checked_at,
                published_run: run,
                index: update.index,
                version: item.state_version,
            }),
        };
        let mut problem = None;
        if self.current.as_ref().is_none_or(|(previous, chat, at)| {
            *previous != target
                || at.elapsed()
                    >= if chat.waiting {
                        Duration::from_millis(450)
                    } else {
                        Duration::from_secs(2)
                    }
        }) {
            self.current = None;
            match client.call(Action::Inbox {
                target,
                command: InboxCommand::Read,
            }) {
                Ok(Reply::InboxDiscussion(chat)) => {
                    self.current = Some((target, chat, Instant::now()))
                }
                Ok(Reply::Error(message)) => problem = Some(message),
                _ => problem = Some("Could not load this conversation.".into()),
            }
        }
        let Some((_, chat, _)) = &self.current else {
            inbox_page(ui, Density::Desktop, |ui| {
                if selected.is_none() {
                    overview(ui);
                }
                if let Some(message) = problem {
                    ui.colored_label(ui.visuals().error_fg_color, message);
                }
            });
            return (None, None);
        };
        if chat.waiting {
            ui.ctx().request_repaint_after(Duration::from_millis(450));
        }
        let options = InboxOptions {
            scope: "local",
            label: &job.schedule.title,
            service: job.schedule.service,
            topic: selected.map(|(_, item)| InboxTopic {
                title: &item.title,
                sender: item.sender.as_deref(),
                due: item.due.as_deref(),
                handled: item.handled,
            }),
            allow_task: true,
            zone: Some(zone),
        };
        match self
            .editor
            .show(ui, Density::Desktop, chat, options, overview)
        {
            Some(InboxAction::Change(command)) => (Some(Action::Inbox { target, command }), None),
            Some(InboxAction::OpenTask(id)) => (None, Some(ServiceDestination::Task(id))),
            None => (None, None),
        }
    }

    pub(super) fn received(
        &mut self,
        target: InboxTarget,
        command: &InboxCommand,
        view: InboxDiscussion,
    ) {
        self.editor.accepted("local", &view.channel, command);
        self.current = Some((target, view, Instant::now()));
    }
}
