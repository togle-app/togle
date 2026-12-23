//! One local agent: its schedule, what it found and its private conversation.
use super::{
    InboxItem, InboxUpdate, InboxView, ServiceDestination, check_controls,
    discussion::{DiscussionPanel, Subject},
};
use crate::jobs::{
    account_name,
    menu::{Can, Choice},
};
use chrono_tz::Tz;
use eframe::egui;
use togle_native_host::Client;
use togle_native_terminal::{
    theme,
    ui::{
        Density, InboxHeader, InboxHeaderAction, InboxOverview, ToolbarIcon, inbox_page, menu,
        page::{SmallStyle, small_button},
    },
};
use togle_session::{Action, AgentProfile, InboxUpdateRef, JobState, ScheduledJob, ScheduledJobs};

/// What the person asked for in this frame.
#[derive(Default)]
pub(super) struct Review {
    pub action: Option<Action>,
    pub destination: Option<ServiceDestination>,
    pub open: Option<InboxUpdate>,
    pub back: bool,
    /// Someone wants to remove the agent.
    pub remove: bool,
}

pub(super) struct Source<'a> {
    pub job: &'a ScheduledJob,
    pub jobs: &'a ScheduledJobs,
    /// False while the host does not answer.
    pub online: bool,
    pub workers: &'a [&'a AgentProfile],
    pub zone: Tz,
    /// A narrow window shows the list and the conversation in turn.
    pub back: bool,
}

impl InboxView {
    pub(super) fn review(
        &self,
        ui: &mut egui::Ui,
        source: Source<'_>,
        client: &mut Client,
        discussion: &mut DiscussionPanel,
    ) -> Review {
        let Source {
            job,
            jobs,
            online,
            workers,
            zone,
            back,
        } = source;
        let mut review = Review::default();
        let status = workers
            .iter()
            .find(|worker| worker.schedule_key() == job.schedule.profile)
            .map_or_else(
                || "Review profile access".into(),
                |worker| format!("{} on this computer", account_name(worker)),
            );
        let header = InboxHeader {
            service: job.schedule.service,
            title: &job.schedule.title,
            status: &status,
            private: true,
            paused: Some(
                !job.enabled
                    && !job.enable_on_success
                    && AgentProfile::supports_recurring_checks(&job.schedule.profile),
            ),
            back,
        };
        // The button beside the menu leads to the schedule.
        let can = Can {
            edit: None,
            ..Can::of(jobs, job, online)
        };
        let (pressed, choice) = header.show_with(ui, Density::Desktop, |ui| {
            let more = ToolbarIcon::More.show(ui, Density::Desktop, false, "Agent options");
            menu(&more, |ui| can.menu(ui)).flatten()
        });
        let (id, version) = (job.id, job.version);
        match choice {
            Some(Choice::Run) => review.action = Some(Action::RunScheduledJob { id, version }),
            Some(Choice::Turn(enabled)) => {
                review.action = Some(Action::SetScheduleEnabled {
                    id,
                    version,
                    enabled,
                });
            }
            Some(Choice::Remove) => review.remove = true,
            Some(Choice::Edit) | None => {}
        }
        match pressed {
            Some(InboxHeaderAction::Back) => {
                review.back = true;
                return review;
            }
            Some(InboxHeaderAction::Schedule) => {
                review.destination = Some(ServiceDestination::Schedule(job.id));
            }
            None => {}
        }
        let report = self.report(job.id);
        let selected = self
            .selected_update
            .filter(|update| update.job == job.id)
            .and_then(|update| self.item(update).map(|item| (update, item)));
        let open: Vec<_> = report
            .into_iter()
            .flat_map(|(_, items)| items.iter().enumerate())
            .filter(|(_, item)| !item.handled)
            .collect();
        let titles: Vec<_> = open.iter().map(|(_, item)| item.title.as_str()).collect();
        let run = job.latest.as_ref();
        let problem = run.filter(|run| run.state == JobState::Failed).map(|run| {
            run.notice
                .as_deref()
                .unwrap_or("The last check failed. Open it to see what happened.")
        });
        let overview = InboxOverview {
            service: job.schedule.service,
            updates: &titles,
            reviewed: report.is_some(),
            checking: run.is_some_and(|run| run.state.active()),
            problem,
        };
        let mut chosen = None;
        let mut checks = (None, None);
        let mut overview = |ui: &mut egui::Ui| {
            chosen = overview.show(ui, Density::Desktop, |ui| {
                checks = check_controls(ui, job, false);
            });
        };
        if let Some((report, _)) = report
            && client.supports_inbox_discussion()
        {
            let subject = Subject {
                job,
                selected,
                run: report.published_run,
                zone,
            };
            let (action, destination) = discussion.show(ui, client, subject, overview);
            review.action = action.or(review.action.take());
            review.destination = destination.or(review.destination.take());
        } else {
            inbox_page(ui, Density::Desktop, |ui| {
                let Some((update, item)) = selected else {
                    overview(ui);
                    return;
                };
                show_inbox_item(ui, update, item);
                ui.add_space(10.0);
                let label = if item.handled {
                    "Mark unhandled"
                } else {
                    "Mark handled"
                };
                let able = client.supports_inbox_handling();
                if small_button(ui, Density::Desktop, label, SmallStyle::Plain, able).clicked() {
                    review.action = Some(Action::SetInboxHandled {
                        update: InboxUpdateRef {
                            job: update.job,
                            checked_at: update.checked_at,
                            published_run: report.and_then(|(report, _)| report.published_run),
                            index: update.index,
                            version: item.state_version,
                        },
                        handled: !item.handled,
                    });
                }
            });
        }
        let (action, destination) = checks;
        review.action = action.or(review.action.take());
        review.destination = destination.or(review.destination.take());
        review.open = chosen.and_then(|index| {
            let (report, _) = report?;
            Some(InboxUpdate {
                job: job.id,
                checked_at: report.updated_at,
                published_run: self.published_run(job.id),
                index: open.get(index)?.0,
            })
        });
        review
    }
}

/// An older host shares the report but keeps no conversation.
pub(super) fn show_inbox_item(ui: &mut egui::Ui, update: InboxUpdate, item: &InboxItem) {
    let colors = theme::palette(ui.visuals());
    ui.label(egui::RichText::new(&item.title).font(theme::display(22.0)));
    if item.urgent || item.sender.is_some() || item.due.is_some() {
        ui.horizontal_wrapped(|ui| {
            if item.urgent {
                ui.colored_label(colors.wait, "Urgent");
            }
            if let Some(sender) = &item.sender {
                ui.weak(sender);
            }
            if let Some(due) = &item.due {
                ui.weak(format!("Due {due}"));
            }
        });
    }
    ui.add_space(8.0);
    ui.label(&item.next);
    if ui.small_button("Copy update").clicked() {
        ui.ctx().copy_text(item.next.clone());
    }
    if let Some(draft) = &item.draft {
        ui.add_space(13.0);
        egui::Frame::new()
            .fill(colors.bg)
            .inner_margin(egui::Margin::symmetric(11, 9))
            .corner_radius(9)
            .show(ui, |ui| {
                egui::CollapsingHeader::new("Private draft")
                    .id_salt(update)
                    .show(ui, |ui| {
                        ui.label(draft);
                        if ui.small_button("Copy draft").clicked() {
                            ui.ctx().copy_text(draft.clone());
                        }
                    });
            });
    }
}
