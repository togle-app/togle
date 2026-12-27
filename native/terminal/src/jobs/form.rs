//! A new schedule for this computer, or a change to one, over the page.
use super::{Target, Workers};
use crate::file_dialog::{Choosing, FileDialog};
use eframe::egui::{Context, Id};
use std::path::PathBuf;
use togle_native_terminal::{
    pages::{
        route::warning,
        tree::form::{Fields, answers},
    },
    ui::{
        AgentMark, Symbol,
        schedule::{
            form::{self as fields, AGENT, Time, When},
            local_stamp, proposal,
        },
    },
    view::{self, Dialog, El, Look, block, btn, icon, para, row, small, strong, text, titled},
};
use togle_session::{
    Action, Provider, Repeat, Schedule, ScheduledJob, ScheduledJobs,
    schedules::{
        INSTRUCTION_BYTES, TITLE_BYTES,
        agent::{self, Place},
    },
};

/// Someone fills it in. It stays while they look at something else.
pub(super) struct Editor {
    /// The job that it changes, in the version that they saw.
    pub job: Option<(u64, u64)>,
    pub draft: Schedule,
    /// Someone wants to close it, and something would be lost.
    leaves: bool,
    /// The dialog for another folder.
    choosing: Choosing,
}

pub(super) enum Edited {
    Save,
    Cancel,
}

/// How the schedule of a form stands.
#[derive(Clone, Copy, Default)]
pub(super) struct Stands {
    /// The host still saves it, so nobody can change it.
    pub saves: bool,
    /// Another device owns the job until someone saves it here.
    pub adopts: bool,
    /// Something would be lost without the form.
    pub changed: bool,
}

/// What someone pressed in the form.
#[derive(Clone)]
enum Press {
    When(When),
    Folder,
    Save,
    /// Closes the form without its changes.
    Discard,
    /// The way back, and what the cross and the Escape key mean.
    Back,
}

impl Editor {
    pub fn change(job: &ScheduledJob) -> Self {
        Self {
            job: Some((job.id, job.version)),
            draft: job.schedule.clone(),
            leaves: false,
            choosing: Choosing::default(),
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
            leaves: false,
            choosing: Choosing::default(),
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

    /// What keeps the words from being saved, once there are some.
    fn problem(&self) -> Option<&'static str> {
        let long = self.draft.title.trim().len() > TITLE_BYTES
            || self.draft.instructions.trim().len() > INSTRUCTION_BYTES;
        long.then_some("Shorten the title or instructions before scheduling.")
    }

    fn ready(&self, workers: Workers<'_>) -> bool {
        let words = [&self.draft.title, &self.draft.instructions];
        workers.find(&self.draft.profile).is_some()
            && words.iter().all(|text| !text.trim().is_empty())
            && self.problem().is_none()
    }

    /// Draws the form over the page. Returns how someone finished it.
    pub fn show(&mut self, ctx: &Context, workers: Workers<'_>, stands: Stands) -> Option<Edited> {
        let form = Fields::new(ctx);
        self.take_folder(stands);
        self.leaves &= stands.changed && !stands.saves;
        let id = Id::new(("schedule-form", self.job.map(|(id, _)| id), self.leaves));
        let asks = self.leaves;
        let agents = workers.offered();
        let at = workers.place(&self.draft.profile);
        let dialog = match asks {
            true => self.question(form),
            false => self.fields(form, workers, (&agents, at), stands),
        };
        let seen = view::dialog(ctx, id, form.narrow, dialog);
        if !asks && self.draft.service.is_none() {
            view::starts_in(ctx, id, fields::title());
        }
        if !asks
            && !stands.saves
            && let Some(taken) = fields::pick(seen.answer(AGENT), &agents, at)
            && let Some(profile) = workers.profiles.get(taken)
        {
            self.draft.profile = profile.schedule_key();
            ctx.request_repaint();
        }
        let press = seen.actions.into_iter().next()?;
        ctx.request_repaint();
        self.done(ctx, press, workers, stands)
    }

    /// Takes the folder that someone chose. What goes to the host stays as it
    /// is.
    fn take_folder(&mut self, stands: Stands) {
        if !stands.saves
            && let Some(((), folder)) = self.choosing.take_path()
        {
            self.draft.folder = folder;
        }
    }

    /// Does what someone pressed. Returns how that finishes the form.
    fn done(
        &mut self,
        ctx: &Context,
        press: Press,
        workers: Workers<'_>,
        stands: Stands,
    ) -> Option<Edited> {
        match press {
            Press::When(when) => {
                let draft = &mut self.draft;
                let time = Time {
                    day: &mut draft.first_day,
                    time: &mut draft.time,
                    zone: &draft.timezone,
                    repeat: &mut draft.repeat,
                };
                time.set(when);
            }
            Press::Folder => {
                let dialog = FileDialog::folder().starts_in(&self.draft.folder);
                self.choosing.open(ctx, dialog, ());
            }
            Press::Save => return self.ready(workers).then_some(Edited::Save),
            Press::Discard => return Some(Edited::Cancel),
            // What goes to the host stays as it is.
            Press::Back if stands.saves => {}
            Press::Back if self.leaves => self.leaves = false,
            Press::Back if stands.changed => self.leaves = true,
            Press::Back => return Some(Edited::Cancel),
        }
        None
    }

    /// Asks before the words are lost.
    fn question(&self, form: Fields) -> Dialog<'static, Press> {
        let (title, words) = match self.job {
            Some(_) => ("Discard changes?", "The saved schedule stays as it is."),
            None => (
                "Discard schedule?",
                "The title and instructions in this draft will be lost.",
            ),
        };
        Dialog {
            title: title.into(),
            width: 412.,
            body: block().kid(para(words)),
            footer: vec![
                btn(form.p, Look::Plain, "Keep editing").on(Press::Back),
                btn(form.p, Look::Danger, "Discard draft").on(Press::Discard),
            ],
            close: Press::Back,
        }
    }

    fn fields<'a>(
        &'a mut self,
        form: Fields,
        workers: Workers<'_>,
        agents: (&[fields::Worker], Option<usize>),
        stands: Stands,
    ) -> Dialog<'a, Press> {
        let p = form.p;
        let title = match self.job {
            Some(_) => "Edit schedule",
            None => "Schedule a task",
        };
        let ready = self.ready(workers) && !stands.saves;
        let problem = self.problem();
        let worker = workers.find(&self.draft.profile);
        let unproven = worker.is_some_and(|profile| profile.provider != Provider::Codex);
        let mark = worker.map(|profile| AgentMark::from(profile.provider));
        let service = self.draft.service.is_some();
        let folder = self.draft.folder.display().to_string();
        let mut notes = Vec::new();
        if stands.adopts {
            notes.push("Saving here moves this schedule to this computer. It then keeps running after the other device loses access.");
        }
        if workers.profiles.is_empty() {
            notes.push("Add an agent under Settings → Agent profiles to save this schedule.");
        } else if unproven {
            notes.push("This profile has no verified subscription allowance. Use Run now for a manual run. Billing may apply.");
        }
        if stands.saves {
            notes.push("Saving the schedule…");
        }
        let notes: Vec<_> = notes.into_iter().map(|words| small(p, words)).collect();

        let draft = &mut self.draft;
        let about = block()
            .kid_if(service, || strong(p, &draft.title))
            .kid(small(p, "Runs on this computer while it is awake"));
        let time = Time {
            day: &mut draft.first_day,
            time: &mut draft.time,
            zone: &draft.timezone,
            repeat: &mut draft.repeat,
        };
        let times = fields::times(form, time, Press::When);
        // A background agent has its own work, account and folder.
        let mut work = Vec::new();
        if !service {
            let hint = "What should the agent do?";
            let (agents, at) = agents;
            let words = &mut draft.instructions;
            work.extend([
                form.line(fields::title(), "Task name", &mut draft.title, ""),
                form.lines(fields::work(), "Instructions", words, hint),
                fields::agents(form, agents, at, mark),
                place(form, &folder),
            ]);
        }
        let rows = form
            .rows()
            .kid(about)
            .kids(work)
            .kid(times)
            .kids(notes)
            .maybe(problem.map(|words| warning(p, words).m(0.)));
        Dialog {
            title: title.into(),
            width: 478.,
            body: rows.when(stands.saves, |rows| rows.disabled(true)),
            footer: answers(p, &Press::Back, "Save schedule", ready, Press::Save),
            close: Press::Back,
        }
    }
}

/// The folder that the agent works in.
fn place(form: Fields, folder: &str) -> El<'static, Press> {
    let p = form.p;
    let change = btn(p, Look::Outline, "Change").label("Change the project folder");
    let shown = row().gap(8.).kids([
        icon(Symbol::Folder, 17.).ink(p.muted),
        text(folder).ellipsis().tip(folder).grow(),
        change.on(Press::Folder),
    ]);
    titled(p, "Project folder", shown, None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file_dialog::MadeUp;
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

    #[test]
    fn a_form_saves_what_it_shows_and_asks_before_it_drops_it() {
        let report = report();
        let first = profile("Review", Provider::Codex);
        let profiles = [&first];
        let workers = Workers {
            profiles: &profiles,
            folder: "project",
        };
        let ctx = Context::default();
        let press = |editor: &mut Editor, press: Press, stands: Stands| {
            editor.done(&ctx, press, workers, stands)
        };
        let prompt = "Check the builds every weekday at 9".to_owned();
        let mut editor = Editor::new(&report, workers, prompt, "Desk");
        let stands = Stands {
            changed: true,
            ..Stands::default()
        };
        assert!(press(&mut editor, Press::Back, stands).is_none());
        assert!(editor.leaves);
        assert!(press(&mut editor, Press::Back, stands).is_none());
        assert!(!editor.leaves);
        press(
            &mut editor,
            Press::When(When::Repeat(Repeat::Daily)),
            stands,
        );
        assert_eq!(editor.draft.repeat, Repeat::Daily);
        assert!(matches!(
            press(&mut editor, Press::Save, stands),
            Some(Edited::Save)
        ));
        let saves = Stands {
            saves: true,
            ..stands
        };
        assert!(press(&mut editor, Press::Back, saves).is_none() && !editor.leaves);
        // Another folder counts once someone chose it, and never for what is
        // on its way.
        let dialog = MadeUp::over(&ctx);
        press(&mut editor, Press::Folder, stands);
        dialog.cancel();
        editor.take_folder(stands);
        assert_eq!(editor.draft.folder, PathBuf::from("project"));
        press(&mut editor, Press::Folder, stands);
        dialog.choose(["other"]);
        editor.take_folder(saves);
        assert_eq!(editor.draft.folder, PathBuf::from("project"));
        editor.take_folder(stands);
        assert_eq!(editor.draft.folder, PathBuf::from("other"));
        editor.draft.title = "x".repeat(TITLE_BYTES + 1);
        assert!(press(&mut editor, Press::Save, stands).is_none());
        press(&mut editor, Press::Back, stands);
        assert!(matches!(
            press(&mut editor, Press::Discard, stands),
            Some(Edited::Cancel)
        ));
        let mut blank = Editor::new(&report, workers, String::new(), "Desk");
        assert!(matches!(
            press(&mut blank, Press::Back, Stands::default()),
            Some(Edited::Cancel)
        ));
    }
}
