//! The schedules, and the to-dos that Geni works through, for the pages and
//! the requests that lead here.
use super::Launcher;
use crate::jobs::{Asker, Wish, Workers};
use eframe::egui;
use togle_native_terminal::{
    pages::jobs::{Change, Plan, PlanKey},
    ui::assistant::{Known, Receipt},
};
use togle_session::TaskAccount;

impl Launcher {
    /// The schedules of all computers that this window knows.
    pub(crate) fn schedules(&self) -> Vec<Plan> {
        self.tasks.job_panel().plans()
    }

    /// Opens Ask Geni and has it work through the to-dos, one task after each
    /// reply.
    #[allow(dead_code)]
    pub(crate) fn check_tasks(&mut self, ctx: &egui::Context) {
        self.geni.ask("Work through my to-dos".into());
        ctx.request_repaint();
    }

    /// Schedules what someone asked Geni for, as the box over Scheduled does.
    pub(super) fn schedule_in_chat(&mut self, ctx: &egui::Context, words: &str) {
        let profiles = self.setup.background_profiles();
        let workers = Workers {
            profiles: &profiles,
            folder: &self.folder,
        };
        let jobs = self.tasks.job_panel_mut();
        jobs.refresh(ctx, &mut self.client);
        jobs.learn(&mut self.client, workers);
        let wish = Wish {
            asker: Asker::Geni,
            words: words.to_owned(),
            details: String::new(),
            account: TaskAccount::Work,
            on: None,
        };
        jobs.schedule(&mut self.client, wish);
        ctx.request_repaint();
        self.settle_chat_schedule();
    }

    /// Says in the conversation what became of a schedule that someone asked
    /// Geni for.
    pub(super) fn settle_chat_schedule(&mut self) {
        let jobs = self.tasks.job_panel_mut();
        let Some(made) = jobs.take_made(Asker::Geni) else {
            return;
        };
        let outcome = made.result.map(|saved| {
            let plan = saved.and_then(|key| {
                let plans = self.schedules();
                plans.into_iter().find(|plan| plan.key == key)
            });
            Box::new(match plan {
                Some(plan) => {
                    let paused = if plan.active { "" } else { "Paused · " };
                    Receipt {
                        line: format!("{paused}{} · {}", plan.timing(false), plan.computer),
                        job: match plan.key {
                            PlanKey::Here(job) => Some(job),
                            PlanKey::Paired { .. } | PlanKey::Checks { .. } => None,
                        },
                        title: plan.title,
                    }
                }
                None => Receipt {
                    title: "Sent to its computer".into(),
                    line: "It shows on Scheduled when that computer has it.".into(),
                    job: None,
                },
            })
        });
        let label = match &outcome {
            Ok(receipt) if receipt.job.is_some() => format!("Schedule “{}”", receipt.title),
            _ => "Schedule a task".into(),
        };
        if outcome.is_err() {
            self.geni.keep_words(&made.words);
        }
        self.geni.answer_here(label, Known::Scheduled(outcome));
    }

    /// Changes one schedule. The words say why it could not.
    #[allow(dead_code)]
    pub(crate) fn change_schedule(
        &mut self,
        ctx: &egui::Context,
        key: &PlanKey,
        change: Change,
    ) -> Result<(), String> {
        let done = self
            .tasks
            .job_panel_mut()
            .change(&mut self.client, key, change);
        ctx.request_repaint();
        done
    }
}
