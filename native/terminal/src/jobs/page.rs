//! The page of a schedule: what it does, when, and its runs. A run opens its
//! result under its own row.
use super::{
    JobPanel, Standing, Target, Workers, menu::Choice, next_run, paired::Shown, report::Report,
    sign, standing, timing,
};
use crate::jobs::{RunSession, menu::Can};
use eframe::egui;
use togle_native_host::Client;
use togle_native_terminal::ui::{
    BarLead, Density, EntryIntro, Icon, Listed, PageBar, StartPane, TaskPage,
    page::Words,
    schedule::{date_label, repeat_label, state_label},
    task_details,
    task_list::{ListRow, RowAction, Sign, page_rows},
};
use togle_session::{JobRun, Repeat, Service, Session};

const DESKTOP: Density = Density::Desktop;
pub(super) const HERE: &str = "This computer";

/// What a background agent does. Its own instructions are for the agent.
fn purpose(service: Service) -> &'static str {
    match service {
        Service::Email => "Reads new email and puts what needs you in the Inbox.",
        Service::Slack => "Reads new Slack messages and puts what needs you in the Inbox.",
        Service::Jira => "Reads Jira changes and puts what needs you in the Inbox.",
        Service::Github => "Reads GitHub changes and puts what needs you in the Inbox.",
        Service::Calendar => "Reads the calendar and shows its events in Meetings.",
    }
}

impl JobPanel {
    pub(crate) fn page(
        &mut self,
        ui: &mut egui::Ui,
        client: &mut Client,
        workers: Workers<'_>,
        sessions: &[Session],
        alone: bool,
    ) -> Option<RunSession> {
        let target = self.shown().cloned();
        if self
            .editor
            .as_ref()
            .is_some_and(|editor| Some(editor.target()) == target)
        {
            self.form_page(ui, workers, alone);
            return None;
        }
        match target {
            Some(Target::Here(id)) => {
                return self.job_page(ui, client, workers, sessions, alone, id);
            }
            Some(Target::Paired(scope, id)) => self.paired_page(ui, alone, &scope, id),
            Some(Target::New) | None => {
                StartPane {
                    listed: Listed::Schedules,
                    title: "Scheduled tasks",
                    text: "Choose a schedule to review its history.",
                    action: None,
                }
                .show(ui);
            }
        }
        None
    }

    fn form_page(&mut self, ui: &mut egui::Ui, workers: Workers<'_>, alone: bool) {
        use super::form::Edited;
        let Some(editor) = &mut self.editor else {
            return;
        };
        let adopts = editor.job.is_some_and(|(id, _)| {
            let mut reports = self.report.iter();
            reports.any(|report| report.phone_jobs.contains(&id))
        });
        match editor.show(ui, workers, alone, adopts) {
            // The draft stays for later.
            Some(Edited::Back) => self.open = false,
            Some(Edited::Save) => self.asked = Some(editor.save()),
            Some(Edited::Cancel) => {
                if editor.job.is_none() {
                    self.selected = None;
                    self.open = false;
                }
                self.editor = None;
            }
            None => return,
        }
        ui.ctx().request_repaint();
    }

    fn job_page(
        &mut self,
        ui: &mut egui::Ui,
        client: &mut Client,
        workers: Workers<'_>,
        sessions: &[Session],
        alone: bool,
        id: u64,
    ) -> Option<RunSession> {
        let report = self.report.as_ref()?;
        let job = report.jobs.iter().find(|job| job.id == id);
        let title = match job {
            Some(job) => job.schedule.title.as_str(),
            None => report.past_jobs.get(&id)?,
        };
        let account = job.map(|job| workers.account(&job.schedule.profile));
        let account = account.as_deref().map(|name| (HERE, name));
        let can = job.map(|job| Can::of(report, job, self.unread.is_none()));
        let bar = PageBar {
            title,
            alone,
            lead: Some(BarLead::Account(HERE, account.map_or("", |(_, name)| name))),
        };
        let (back, choice) = bar.show(ui, |ui, _| can.unwrap_or_default().tools(ui));
        let place = egui::Id::new(("schedule-page", id));
        let open = &mut self.result;
        let run = task_details(ui, place, |ui| {
            let wide = TaskPage::of(ui.clip_rect().width()) == TaskPage::Wide;
            let service = job.and_then(|job| job.schedule.service);
            let brief = match (job, service) {
                (_, Some(service)) => Some(purpose(service)),
                (Some(job), None) => Some(job.schedule.instructions.as_str()),
                (None, None) => None,
            };
            let detail = match job {
                Some(job) if super::completed(job) => timing(job),
                Some(job) if !job.enabled => timing(job),
                Some(job) => format!("{}  ·  {}", timing(job), next_run(job, report, false)),
                None => "Schedule removed. Its results stay here.".to_owned(),
            };
            let state = job.and_then(standing).map(|state| state.shown(ui));
            EntryIntro {
                title,
                brief,
                sign: job.map_or(Sign::Icon(Icon::History), sign),
                state,
                detail: &detail,
                account: account.filter(|_| alone || !wide),
            }
            .show(ui);
            let latest = job.and_then(|job| job.latest.as_ref());
            let earlier = report.history.get(&id).into_iter().flatten().rev();
            let runs: Vec<_> = latest.into_iter().chain(earlier).collect();
            runs_heading(ui, runs.is_empty());
            page_rows(ui, |ui| {
                let mut session = None;
                for run in runs {
                    let zone = &report.timezone;
                    session = run_row(ui, id, run, zone, open, sessions, client).or(session);
                }
                session
            })
        });
        self.after_bar(ui, back, choice, Target::Here(id));
        run
    }

    fn after_bar(&mut self, ui: &egui::Ui, back: bool, choice: Option<Choice>, target: Target) {
        if back {
            self.open = false;
            ui.ctx().request_repaint();
        }
        if let Some(choice) = choice {
            self.choose(target, choice);
        }
    }

    /// A schedule on a paired device. It sends the times of its runs and
    /// keeps their results.
    fn paired_page(&mut self, ui: &mut egui::Ui, alone: bool, scope: &str, id: u64) {
        let Some(shown) = self.group.entry(scope, id) else {
            return;
        };
        let Shown { entry, can, .. } = &shown;
        let Some(details) = &entry.job.details else {
            return;
        };
        let title = entry.job.title.as_str();
        let bar = PageBar {
            title,
            alone,
            lead: Some(BarLead::From(Icon::host(entry.server), entry.name)),
        };
        let (back, choice) = bar.show(ui, |ui, _| can.tools(ui));
        let place = egui::Id::new(("paired-schedule", scope, id));
        task_details(ui, place, |ui| {
            let timing = if details.repeat == Repeat::Every30Minutes {
                repeat_label(details.repeat).to_owned()
            } else {
                togle_native_terminal::ui::schedule::timing(details.repeat, &details.time)
            };
            let next = entry.job.next.filter(|_| entry.job.enabled);
            let next = next.map(|at| format!("Next run {}", date_label(at, &details.timezone)));
            let parts = [Some(timing), next, Some(details.timezone.clone())];
            let parts: Vec<_> = parts.into_iter().flatten().collect();
            EntryIntro {
                title,
                brief: None,
                sign: shown.sign(),
                state: shown.standing().map(|state| state.shown(ui)),
                detail: &parts.join("  ·  "),
                account: None,
            }
            .show(ui);
            runs_heading(ui, details.history.is_empty());
            page_rows(ui, |ui| {
                for run in &details.history {
                    let state = Standing::of(run.state);
                    ListRow {
                        sign: Sign::Icon(state.icon()),
                        title: &date_label(run.at, &details.timezone),
                        state: Some(state.shown(ui)),
                        detail: "",
                        selected: false,
                        action: RowAction::Text,
                    }
                    .show(ui);
                }
            });
            if !details.history.is_empty() {
                ui.add_space(8.);
                let text = format!("{} keeps the results.", entry.name);
                Words::Note.show(ui, DESKTOP, text);
            }
        });
        let target = Target::Paired(scope.to_owned(), id);
        self.after_bar(ui, back, choice, target);
    }
}

fn runs_heading(ui: &mut egui::Ui, empty: bool) {
    ui.add_space(9.);
    Words::Title.show(ui, DESKTOP, "Runs");
    ui.add_space(6.);
    if empty {
        Words::Note.show(ui, DESKTOP, "No runs yet.");
    }
}

/// One run. A press shows or hides its result below it.
fn run_row(
    ui: &mut egui::Ui,
    job: u64,
    run: &JobRun,
    zone: &str,
    open: &mut Option<Report>,
    sessions: &[Session],
    client: &mut Client,
) -> Option<RunSession> {
    let shown = open.as_ref().is_some_and(|report| report.matches(job, run));
    let state = Standing::of(run.state);
    let mut session = None;
    ui.push_id(("run", run.id, run.at), |ui| {
        let row = ListRow {
            sign: Sign::Icon(state.icon()),
            title: &date_label(run.at, zone),
            state: Some((state_label(run.state), state.shown(ui).1)),
            detail: run.notice.as_deref().unwrap_or_default(),
            selected: shown,
            action: if run.session.is_some() {
                RowAction::Open
            } else {
                RowAction::Text
            },
        };
        if row.show(ui).row.clicked() {
            *open = if shown {
                None
            } else {
                Report::select(job, run)
            };
        }
        if let Some(report) = open.as_mut().filter(|_| shown) {
            let margin = egui::Margin {
                left: 35,
                right: 9,
                top: 8,
                bottom: 14,
            };
            let place = egui::Frame::NONE.inner_margin(margin);
            place.show(ui, |ui| {
                session = report.show(ui, run, sessions, client);
            });
        }
    });
    session
}
