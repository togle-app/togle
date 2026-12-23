use super::{InboxUpdate, ServiceDestination};
use chrono_tz::Tz;
use eframe::egui;
use std::collections::{BTreeMap, BTreeSet};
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
    /// Why the last read failed, while an older one still shows.
    unread: Option<String>,
    /// The chats of every agent that someone opened.
    chats: BTreeMap<u64, BTreeSet<String>>,
    editor: InboxEditor,
}

/// The agent, and the update that the person opened.
pub(super) struct Subject<'a> {
    pub job: &'a ScheduledJob,
    pub selected: Option<(InboxUpdate, &'a InboxItem)>,
    pub run: Option<u64>,
    pub zone: Tz,
}

/// Whether both are the same conversation, maybe in two versions.
fn same(one: &InboxTarget, other: &InboxTarget) -> bool {
    let update = |target: &InboxTarget| {
        let update = target.update?;
        Some((update.checked_at, update.published_run, update.index))
    };
    one.job == other.job && update(one) == update(other)
}

impl DiscussionPanel {
    pub(super) fn has_input(&self) -> bool {
        self.editor.has_input()
    }

    pub(super) fn unread(&self) -> Option<&str> {
        self.unread.as_deref()
    }

    /// Drops the chats and the drafts of every agent that is gone.
    pub(super) fn keep(&mut self, exists: impl Fn(u64) -> bool) {
        self.chats.retain(|job, chats| {
            let stays = exists(*job);
            if !stays {
                for chat in chats.iter() {
                    self.editor.forget("local", chat);
                }
            }
            stays
        });
        if let Some((target, ..)) = &self.current
            && !exists(target.job)
        {
            self.current = None;
            self.unread = None;
        }
    }

    fn take(&mut self, target: InboxTarget, chat: InboxDiscussion) {
        let chats = self.chats.entry(target.job).or_default();
        if !chats.contains(&chat.channel) {
            chats.insert(chat.channel.clone());
        }
        self.unread = None;
        self.current = Some((target, chat, Instant::now()));
    }

    /// The last conversation stays until a read works again.
    fn failed(&mut self, target: &InboxTarget, problem: String) {
        self.unread = None;
        match &mut self.current {
            Some((shown, _, at)) if same(shown, target) => {
                *at = Instant::now();
                self.unread = Some(problem);
            }
            _ => {
                self.current = None;
                self.unread = Some(problem);
            }
        }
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
        if self.current.as_ref().is_none_or(|(previous, chat, at)| {
            *previous != target
                || at.elapsed()
                    >= if chat.waiting {
                        Duration::from_millis(450)
                    } else {
                        Duration::from_secs(2)
                    }
        }) {
            match client.call(Action::Inbox {
                target,
                command: InboxCommand::Read,
            }) {
                Ok(Reply::InboxDiscussion(chat)) => self.take(target, chat),
                Ok(Reply::Error(message)) => self.failed(&target, message),
                _ => self.failed(&target, "Could not load this conversation.".into()),
            }
        }
        let Some((_, chat, _)) = &self.current else {
            inbox_page(ui, Density::Desktop, |ui| {
                if selected.is_none() {
                    overview(ui);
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
        self.take(target, view);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(job: u64, version: u64, index: Option<usize>) -> InboxTarget {
        InboxTarget {
            job,
            version,
            update: index.map(|index| InboxUpdateRef {
                job,
                checked_at: 100,
                published_run: Some(4),
                index,
                version,
            }),
        }
    }

    fn chat(channel: &str) -> InboxDiscussion {
        InboxDiscussion {
            channel: channel.into(),
            revision: "one".into(),
            turns: Vec::new(),
            waiting: false,
            can_ask: true,
            task: None,
            notice: None,
        }
    }

    #[test]
    fn a_failed_read_keeps_the_same_conversation_and_never_shows_another() {
        let mut panel = DiscussionPanel::default();
        panel.take(target(1, 1, Some(0)), chat("first"));
        // Someone paused the agent, so the target has a new version.
        panel.failed(&target(1, 2, Some(0)), "No answer".into());
        assert_eq!(panel.current.as_ref().unwrap().1.channel, "first");
        assert_eq!(panel.unread(), Some("No answer"));
        panel.take(target(1, 2, Some(0)), chat("first"));
        assert_eq!(panel.unread(), None);
        for other in [
            target(1, 2, Some(1)),
            target(1, 2, None),
            target(2, 1, None),
        ] {
            panel.take(target(1, 2, Some(0)), chat("first"));
            panel.failed(&other, "No answer".into());
            assert!(panel.current.is_none(), "{other:?}");
        }
    }

    #[test]
    fn the_chats_of_an_agent_leave_with_it() {
        let mut panel = DiscussionPanel::default();
        for (job, update, channel) in [(1, None, "own"), (1, Some(0), "mail"), (2, None, "other")] {
            panel.take(target(job, 1, update), chat(channel));
        }
        assert_eq!(panel.chats[&1].len(), 2);
        panel.keep(|job| job == 2);
        assert_eq!(panel.chats.keys().copied().collect::<Vec<_>>(), [2]);
        assert_eq!(panel.current.as_ref().unwrap().1.channel, "other");
        panel.keep(|_| false);
        assert!(panel.chats.is_empty() && panel.current.is_none());
    }
}
