//! The Tasks page and where its links lead.
use super::{Launcher, Page, task_agent};
use crate::tasks::{AgentTarget, Around, GoalOf, Leads, SessionSources, TaskTarget};
use eframe::egui;
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};
use togle_session::{
    Service,
    plans::{Phase, Role},
};

impl Launcher {
    pub(super) fn show_tasks(&mut self, ctx: &egui::Context) {
        let every = Duration::from_secs(1);
        if self.refreshed.is_none_or(|last| last.elapsed() >= every) {
            self.error = self.poll_sessions(ctx).err().map(|error| error.to_string());
            if self.error.is_some() {
                self.refreshed = Some(Instant::now());
            }
        }
        self.tasks.restore_width();
        // Opening Ask Geni ends Manage Tasks.
        self.tasks.managing &= !self.geni.open;
        if self.tasks.managing {
            let head = self.geni.panel_head();
            let (leads, left) = self.geni.lend(ctx, |ui, room| {
                ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
                self.tasks.manage(ui, room, head, &self.sessions)
            });
            self.tasks.managing &= !left;
            if let Some(leads) = leads {
                self.follow_task(ctx, leads);
            }
        }
        let before = self
            .desk
            .window()
            .and_then(|window| window.master_process());
        let led = self.leads();
        let mut away = self.inbox.away_checks(false);
        away.extend(self.meetings.away_checks(true));
        self.tasks.job_panel_mut().away = away;
        self.tasks.goals = self.goals_of_tasks();
        self.tasks.letters = self.inbox.letters_of_tasks(ctx, &mut self.client);
        let leads = self.tasks.show(
            ctx,
            &mut self.client,
            Around {
                profiles: &self.setup.background_profiles(),
                folder: &self.folder,
                setup: &self.setup,
                groups: &self.agents.groups,
                geni: self.geni.open || self.tasks.managing,
                leads: &led,
            },
            SessionSources {
                local: &self.sessions,
                archived: self.agents.archived(),
                names: &self.agents.names,
                paired: &mut self.paired,
            },
            self.geni.attention(),
            &mut task_agent::TaskAgent {
                desk: &mut self.desk,
                sessions: &self.sessions,
            },
        );
        let reads = self.tasks.in_sight().and_then(|id| {
            let row = self.sessions.iter().find(|row| row.id == id)?;
            Some((id, row.pid))
        });
        self.mark_seen(ctx, self.in_sight().or(reads));
        self.follow_process(ctx, before);
        if let Some(leads) = leads {
            self.follow_task(ctx, leads);
            ctx.request_repaint();
        }
    }

    /// The plan behind each task that a plan made. The newest one counts.
    fn goals_of_tasks(&mut self) -> HashMap<TaskTarget, GoalOf> {
        let computers = self.computers();
        let mut goals = HashMap::new();
        for found in self.plans(&computers) {
            let stopped = found.plan.phase == Phase::Stopped;
            for role in Role::BOTH {
                let Some(task) = found.task(role) else {
                    continue;
                };
                let id = found.plan.step(role).task;
                goals.entry(task).or_insert_with(|| GoalOf {
                    key: found.card_key(),
                    stopped,
                    keeps: id.is_some_and(|id| found.plan.keeps(id)),
                });
            }
        }
        goals
    }

    fn tasks_in_view(&self) -> bool {
        self.in_view() == Page::Tasks && !self.covered()
    }

    /// Takes what the host did with the presses on the Tasks page. They count
    /// on every other page too.
    pub(super) fn settle_tasks(&mut self, ctx: &egui::Context) {
        let here = self.tasks_in_view();
        self.tasks.settle(ctx, &mut self.client, here);
        if self.tasks.take_added() && !here {
            self.turn_to(ctx, Page::Tasks);
        }
    }

    /// The New task dialog over the page that asked for it. The Tasks page
    /// draws its own.
    pub(super) fn show_new_task(&mut self, ctx: &egui::Context) {
        if self.tasks_in_view() || !self.tasks.adds() {
            return;
        }
        let led = self.leads();
        let around = Around {
            profiles: &self.setup.background_profiles(),
            folder: &self.folder,
            setup: &self.setup,
            groups: &self.agents.groups,
            geni: self.geni.open,
            leads: &led,
        };
        let (leads, made) = self.tasks.add_over(ctx, &mut self.client, around);
        if made {
            self.turn_to(ctx, Page::Tasks);
        }
        if let Some(leads) = leads {
            self.follow_task(ctx, leads);
        }
    }

    /// Opens Manage Tasks beside the page, or closes it. It takes the place
    /// of Ask Geni.
    fn manage_tasks(&mut self, ctx: &egui::Context) {
        self.tasks.turn_manage();
        self.geni.open = false;
        ctx.request_repaint();
    }

    /// Opens Check status on one source, over the page in view.
    pub(super) fn open_source(
        &mut self,
        ctx: &egui::Context,
        service: Service,
        account: String,
        job: Option<u64>,
        device: Option<&str>,
    ) {
        let panel = if service == Service::Calendar {
            &mut self.meetings
        } else {
            &mut self.inbox
        };
        panel.open_source(service, account, job, device);
        ctx.request_repaint();
    }

    fn follow_task(&mut self, ctx: &egui::Context, leads: Leads) {
        let opened = match leads {
            Leads::Ask(words) => return self.geni.ask(words),
            Leads::Manage => return self.manage_tasks(ctx),
            Leads::Go(to) => return self.follow(ctx, to),
            Leads::Panel => {
                self.geni.open = true;
                return;
            }
            Leads::Lead(place) => {
                self.geni.reveal_destination(ctx);
                return self.open_lead(ctx, place);
            }
            Leads::Choose(leads) => return self.choose_lead(ctx, leads),
            Leads::MeetingCalled(title) => {
                self.geni.reveal_destination(ctx);
                self.preparation.select_called(&title);
                self.page = Page::Meetings;
                return;
            }
            Leads::Start(words, account) => {
                self.geni.reveal_destination(ctx);
                return self.quick_task.open_for(words, account, &self.setup);
            }
            Leads::Meeting(meeting) => {
                self.geni.reveal_destination(ctx);
                self.preparation.select(meeting);
                self.page = Page::Meetings;
                return;
            }
            Leads::Letter(letter) => {
                self.geni.reveal_destination(ctx);
                self.inbox.open_letter(&letter);
                self.page = Page::Inbox;
                return;
            }
            Leads::Goal(key) => return self.open_goal(ctx, &key),
            Leads::Devices => return self.turn_to(ctx, Page::Devices),
            Leads::AddAgent => return self.add_agent(),
            Leads::Checks {
                service,
                account,
                job,
                device,
            } => return self.open_source(ctx, service, account, job, device.as_deref()),
            Leads::Sessions => {
                self.browse_sessions(ctx);
                return;
            }
            Leads::Run(link) => {
                self.geni.reveal_destination(ctx);
                self.open_scheduled_session(link)
            }
            Leads::Agent(AgentTarget::Local(id)) => {
                self.geni.reveal_destination(ctx);
                self.open_task_terminal(ctx, id)
            }
            Leads::Agent(AgentTarget::Shared(selection)) => {
                self.geni.reveal_destination(ctx);
                self.suspend_local();
                self.paired
                    .open_task_agent(ctx, &mut self.client, selection);
                Ok(())
            }
        };
        self.error = opened.err().map(|error| error.to_string());
        self.page = Page::Agents;
    }
}
