//! A new schedule for this computer, or a change to one, in the page beside
//! the list.
use super::{Target, Workers, page::HERE};
use eframe::egui;
use std::path::PathBuf;
use togle_native_terminal::ui::{
    BarLead, Density, EntryIntro, Icon, PageBar,
    page::{ButtonStyle, Field, Select, Setting, Words, actions, button},
    schedule::{local_stamp, proposal, time_fields},
    task_details,
    task_list::Sign,
};
use togle_session::{
    Action, Provider, Repeat, Schedule, ScheduledJob, ScheduledJobs,
    schedules::agent::{self, Place},
};

const DESKTOP: Density = Density::Desktop;

/// Someone fills it in. It stays while they look at something else.
pub(super) struct Editor {
    /// The job that it changes, in the version that they saw.
    pub job: Option<(u64, u64)>,
    pub draft: Schedule,
}

pub(super) enum Edited {
    Back,
    Save,
    Cancel,
}

impl Editor {
    pub fn change(job: &ScheduledJob) -> Self {
        Self {
            job: Some((job.id, job.version)),
            draft: job.schedule.clone(),
        }
    }

    /// Takes the time and the agent from the words when they name them.
    /// `computer` is the name of this one.
    pub fn new(
        report: &ScheduledJobs,
        workers: Workers<'_>,
        prompt: String,
        computer: &str,
    ) -> Self {
        let at = chrono::Utc::now().timestamp();
        let suggested = (at + 600 + 899).div_euclid(900) * 900;
        let local = local_stamp(suggested, &report.timezone);
        let first_day = local
            .as_ref()
            .map_or_else(|| report.today.clone(), |at| at.date_naive().to_string());
        let time = local.map_or_else(|| "09:00".into(), |at| at.format("%H:%M").to_string());
        let mut chosen = workers.profiles.first();
        let parsed = proposal(&prompt, &report.timezone, at);
        let (title, instructions, first_day, time, repeat) = if let Some(p) = parsed {
            let place = Place {
                name: computer,
                server: false,
                runs_geni: true,
            };
            let names = workers.names();
            let work = agent::assign(&p.instructions, place, names.iter().map(String::as_str));
            let task = if let Some(work) = work {
                let first = work.agents.first();
                chosen = first.and_then(|index| workers.profiles.get(*index));
                work.task
            } else {
                p.instructions
            };
            (task.clone(), task, p.first_day, p.time, p.repeat)
        } else {
            (String::new(), prompt, first_day, time, Repeat::Once)
        };
        Self {
            job: None,
            draft: Schedule {
                title,
                instructions,
                profile: chosen
                    .map(|profile| profile.schedule_key())
                    .unwrap_or_default(),
                folder: PathBuf::from(workers.folder),
                first_day,
                time,
                timezone: report.timezone.clone(),
                repeat,
                service: None,
                meeting: None,
            },
        }
    }

    pub fn target(&self) -> Target {
        self.job.map_or(Target::New, |(id, _)| Target::Here(id))
    }

    /// Whether something would be lost without it.
    pub fn changed(&self, report: Option<&ScheduledJobs>) -> bool {
        let Some((id, _)) = self.job else {
            let words = [&self.draft.title, &self.draft.instructions];
            return words.iter().any(|text| !text.trim().is_empty());
        };
        let mut jobs = report.into_iter().flat_map(|report| &report.jobs);
        let saved = jobs.find(|job| job.id == id);
        saved.is_none_or(|job| self.draft != job.schedule)
    }

    pub fn save(&self) -> Action {
        Action::SaveScheduledJob {
            id: self.job.map(|(id, _)| id),
            version: self.job.map(|(_, version)| version),
            schedule: self.draft.clone(),
        }
    }

    /// `adopts` says that another device owns the job until someone saves.
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        workers: Workers<'_>,
        alone: bool,
        adopts: bool,
    ) -> Option<Edited> {
        let title = match self.job {
            Some(_) => "Edit schedule",
            None => "Schedule a task",
        };
        let worker = workers.find(&self.draft.profile);
        let account = worker.map(|_| workers.account(&self.draft.profile));
        let bar = PageBar {
            title,
            alone,
            lead: Some(BarLead::Account(HERE, account.as_deref().unwrap_or(""))),
        };
        let (back, ()) = bar.show(ui, |_, _| ());
        let id = egui::Id::new(("schedule-form", self.job.map(|(id, _)| id)));
        let answer = task_details(ui, id, |ui| {
            let agent = self.draft.service.is_some();
            let intro = EntryIntro {
                title,
                brief: agent.then_some(self.draft.title.as_str()),
                sign: Sign::Icon(Icon::Clock),
                state: None,
                detail: "Runs on this computer while it is awake",
                account: None,
            };
            intro.show(ui);
            ui.add_space(5.);
            ui.spacing_mut().item_spacing.y = 10.;
            if !agent {
                self.work(ui, workers);
            }
            let draft = &mut self.draft;
            time_fields(
                ui,
                DESKTOP,
                &mut draft.first_day,
                &mut draft.time,
                &draft.timezone,
                &mut draft.repeat,
            );
            let worker = workers.find(&self.draft.profile);
            if adopts {
                Words::Note.show(ui, DESKTOP, "Saving here moves this schedule to this computer. It then keeps running after the other device loses access.");
            }
            if workers.profiles.is_empty() {
                let text = "Add an agent profile in Agents to save this schedule.";
                Words::Note.show(ui, DESKTOP, text);
            } else if worker.is_some_and(|profile| profile.provider != Provider::Codex) {
                Words::Note.show(ui, DESKTOP, "This profile has no verified subscription allowance. Use Run now for a manual run. Billing may apply.");
            }
            let words = [&self.draft.title, &self.draft.instructions];
            let ready = worker.is_some() && words.iter().all(|text| !text.trim().is_empty());
            actions(ui, DESKTOP, |ui| {
                let save = button(ui, DESKTOP, "Save schedule", ButtonStyle::Primary, ready);
                let cancel = button(ui, DESKTOP, "Cancel", ButtonStyle::Secondary, true);
                if save.clicked() {
                    Some(Edited::Save)
                } else {
                    cancel.clicked().then_some(Edited::Cancel)
                }
            })
        });
        if back { Some(Edited::Back) } else { answer }
    }

    /// What to do, and who does it where. A background agent has its own.
    fn work(&mut self, ui: &mut egui::Ui, workers: Workers<'_>) {
        let draft = &mut self.draft;
        Field::line("Task title", "", 180).show(ui, DESKTOP, &mut draft.title);
        let hint = "What should the agent do?";
        let work = Field::text("Instructions", hint, 12_000, 4);
        work.show(ui, DESKTOP, &mut draft.instructions);
        let names = workers.accounts();
        let mut chosen = workers.place(&draft.profile);
        let mut choices: Vec<_> = names
            .iter()
            .enumerate()
            .map(|(index, name)| (Some(index), name.as_str()))
            .collect();
        if chosen.is_none() {
            choices.insert(0, (None, "Choose an agent"));
        }
        let select = Select {
            label: "Agent",
            choices: &choices,
        };
        if select.show(ui, DESKTOP, &mut chosen)
            && let Some(profile) = chosen.and_then(|index| workers.profiles.get(index))
        {
            draft.profile = profile.schedule_key();
        }
        let folder = draft.folder.display().to_string();
        let project = Setting {
            title: (Words::Title, "Project folder"),
            note: "",
            detail: &folder,
            value: "Change",
            label: "Change the project folder",
        };
        if project.opens(ui, DESKTOP, true)
            && let Some(chosen) = rfd::FileDialog::new()
                .set_directory(&draft.folder)
                .pick_folder()
        {
            draft.folder = chosen;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use togle_session::AgentProfile;

    fn report() -> ScheduledJobs {
        serde_json::from_value(serde_json::json!({
            "jobs": [], "today": "2026-12-21", "timezone": "Europe/Berlin"
        }))
        .unwrap()
    }

    fn profile(id: &str, provider: Provider) -> AgentProfile {
        AgentProfile {
            id: id.into(),
            name: id.into(),
            provider,
        }
    }

    #[test]
    fn a_request_fills_the_form_and_anything_typed_must_not_be_lost() {
        let report = report();
        let (first, second) = (
            profile("Review", Provider::Codex),
            profile("Planning", Provider::Claude),
        );
        let profiles = [&first, &second];
        let workers = Workers {
            profiles: &profiles,
            folder: "project",
        };
        let blank = Editor::new(&report, workers, String::new(), "Desk");
        assert_eq!(blank.target(), Target::New);
        assert!(!blank.changed(Some(&report)));
        assert_eq!(blank.draft.profile, first.schedule_key());

        let prompt = "Check the builds every weekday at 9".to_owned();
        let filled = Editor::new(&report, workers, prompt, "Desk");
        assert_eq!(filled.draft.title, "Check the builds");
        assert_eq!(filled.draft.repeat, Repeat::Weekdays);
        assert_eq!(filled.draft.time, "09:00");
        assert_eq!(filled.draft.profile, first.schedule_key());
        // A profile or its program can do the work by name.
        for name in ["Planning", "Claude", "my Planning Claude"] {
            let prompt = format!("Ask {name} to check the builds every weekday at 9");
            let named = Editor::new(&report, workers, prompt, "Desk");
            assert_eq!(named.draft.profile, second.schedule_key(), "{name}");
            assert_eq!(named.draft.title, "check the builds", "{name}");
        }
        assert!(filled.changed(Some(&report)));
        assert!(matches!(
            filled.save(),
            Action::SaveScheduledJob {
                id: None,
                version: None,
                ..
            }
        ));
    }

    #[test]
    fn an_untouched_edit_can_close_and_a_removed_job_keeps_its_draft() {
        let mut report = report();
        let job: ScheduledJob = serde_json::from_value(serde_json::json!({
            "id": 5, "version": 2, "enabled": true, "next_at": 60, "latest": null,
            "schedule": {
                "title": "Check", "instructions": "Look", "profile": "codex:one",
                "folder": "project", "first_day": "2026-12-21", "time": "09:30",
                "timezone": "UTC", "repeat": "daily"
            }
        }))
        .unwrap();
        report.jobs.push(job.clone());
        let mut editor = Editor::change(&job);
        assert_eq!(editor.target(), Target::Here(5));
        assert!(!editor.changed(Some(&report)));
        editor.draft.time = "10:00".into();
        assert!(editor.changed(Some(&report)));
        editor.draft.time = "09:30".into();
        report.jobs.clear();
        assert!(editor.changed(Some(&report)));
    }
}
