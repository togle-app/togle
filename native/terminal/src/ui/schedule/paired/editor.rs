//! A schedule draft never follows a device switch. The computer rechecks
//! this exact project, profile and grant before accepting the request.
use super::super::form::{self, ButtonStyle, Look, label};
use super::{Event, Report, Request, Status, picker};
use crate::ui::{Answer, Density, page::Field, schedule};
use egui::{Context, Id, Ui};
use togle_session::{
    Repeat,
    checks::{RESERVE, Worker},
    schedules::{Create, INSTRUCTION_BYTES, Manage, Managed, Management, Setup, TITLE_BYTES},
};

#[derive(Clone, Default)]
pub(super) struct Creator {
    pub(super) geni_host: Option<picker::Origin>,
    choosing: Option<(Option<String>, String)>,
    draft: Option<Draft>,
}

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
enum Page {
    Form,
    Agent,
    Review,
    Discard,
}

#[derive(Clone)]
struct Draft {
    host: String,
    original: Option<(Managed, Create)>,
    task: Create,
    /// The agents that the request named, or all of them.
    agents: Vec<String>,
    page: Page,
    sent: bool,
    failure: Option<String>,
}

fn worker_caption(worker: &Worker) -> String {
    match worker.remaining {
        Some(percent) if worker.automatic => format!("{percent}% left"),
        Some(percent) if percent <= RESERVE => format!("{percent}% left · Below reserve"),
        Some(percent) => format!("{percent}% left · Unavailable"),
        None => "No confirmed subscription allowance".into(),
    }
}

impl Draft {
    fn new(host: &str, offer: &Setup, agents: &[usize]) -> Self {
        // A single eligible choice is still shown on the review screen. Once
        // selected, disappearing or busy workers are never silently replaced.
        let worker = picker::only_ready(offer, agents)
            .map(|w| w.key.clone())
            .unwrap_or_default();
        let named = agents.iter().filter_map(|index| offer.workers.get(*index));
        Self {
            agents: named.map(|worker| worker.key.clone()).collect(),
            host: host.into(),
            original: None,
            task: Create {
                grant: offer.grant.clone(),
                worker,
                title: String::new(),
                instructions: String::new(),
                first_day: offer.day.clone(),
                time: offer.time.clone(),
                timezone: offer.timezone.clone(),
                repeat: Repeat::Once,
            },
            page: Page::Form,
            sent: false,
            failure: None,
        }
    }

    fn current<'a>(&self, reports: &[Report<'a>]) -> Option<(&'a str, &'a Setup)> {
        let report = reports.iter().find(|r| r.device == self.host)?;
        let offer = report.schedule_setup?;
        (offer.grant == self.task.grant
            && offer.timezone == self.task.timezone
            && self
                .original
                .as_ref()
                .is_none_or(|(job, _)| job.current(offer)))
        .then_some((report.name, offer))
    }

    fn fill_initial_worker(&mut self, offer: &Setup) {
        if self.task.worker.is_empty()
            && self.original.is_none()
            && let agents = (offer.workers.iter().enumerate())
                .filter(|(_, worker)| self.agents.contains(&worker.key))
                .map(|(index, _)| index)
                .collect::<Vec<_>>()
            && let Some(only) = picker::only_ready(offer, &agents)
        {
            self.task.worker.clone_from(&only.key);
        }
    }

    fn choice<'a>(&self, offer: &'a Setup) -> Option<&'a Worker> {
        offer
            .workers
            .iter()
            .find(|worker| worker.key == self.task.worker)
    }

    fn request(&self, offer: &Setup) -> Result<Create, &'static str> {
        if let Some((job, original)) = &self.original
            && (!job.current(offer) || original.worker != self.task.worker)
        {
            return Err("This schedule changed. Reopen it before saving.");
        }
        let mut request = self.task.clone();
        request.title = request.title.trim().into();
        request.instructions = request.instructions.trim().into();
        if request.title.is_empty() || request.instructions.is_empty() {
            return Err("Enter a task title and instructions.");
        }
        if request.title.len() > TITLE_BYTES || request.instructions.len() > INSTRUCTION_BYTES {
            return Err("Shorten the title or instructions before scheduling.");
        }
        if self.choice(offer).is_none() {
            return Err("Choose an agent.");
        }
        if schedule::wall_time(&request.first_day, &request.time, &request.timezone)
            .is_none_or(|t| t.timestamp() <= now())
        {
            return Err("Choose a future time in the computer’s time zone.");
        }
        if let Err(error) = request.check(offer) {
            error.check()?;
        }
        Ok(request)
    }

    fn cancel(&mut self) -> bool {
        if self.sent {
            return false;
        }
        match self.page {
            Page::Form if self.task.title.is_empty() && self.task.instructions.is_empty() => {
                return true;
            }
            Page::Form
                if self
                    .original
                    .as_ref()
                    .is_some_and(|(_, initial)| initial == &self.task) =>
            {
                return true;
            }
            Page::Form => self.page = Page::Discard,
            _ => self.page = Page::Form,
        }
        false
    }

    fn fields(&mut self, ui: &mut Ui, look: Look) {
        if look.0 == Density::Desktop {
            let title = Field::line("Task title", "Visible in shared Tasks", TITLE_BYTES);
            title.show(ui, look.0, &mut self.task.title);
            ui.add_space(8.);
            let hint = "Describe the work and the result you need";
            let work = Field::text("Task instructions", hint, INSTRUCTION_BYTES, 4);
            work.show(ui, look.0, &mut self.task.instructions);
            ui.add_space(9.);
            return;
        }
        let name = label(ui, "Task title");
        ui.add_space(4.);
        ui.add_sized(
            [ui.available_width(), 42.],
            egui::TextEdit::singleline(&mut self.task.title)
                .vertical_align(egui::Align::Center)
                .margin(egui::Margin::symmetric(9, 5))
                .id_salt("title")
                .char_limit(TITLE_BYTES)
                .hint_text("Visible in shared Tasks"),
        )
        .labelled_by(name.id);
        ui.add_space(8.);
        let name = label(ui, "Task instructions");
        ui.add_space(4.);
        ui.add(
            egui::TextEdit::multiline(&mut self.task.instructions)
                .margin(egui::Margin::symmetric(9, 7))
                .id_salt("instructions")
                .char_limit(INSTRUCTION_BYTES)
                .desired_width(f32::INFINITY)
                .desired_rows(3)
                .hint_text("Describe the work and the result you need"),
        )
        .labelled_by(name.id);
        ui.add_space(9.);
    }

    fn choose(&mut self, ui: &mut Ui, look: Look, offer: &Setup) {
        look.heading(ui, "Choose an agent");
        for worker in &offer.workers {
            let selected = worker.key == self.task.worker;
            let enabled = worker.automatic && !offer.reading;
            let detail = worker_caption(worker);
            let words = (worker.name.as_str(), detail.as_str());
            if look.choice(ui, &worker.key, words, Some(selected), enabled) {
                self.task.worker.clone_from(&worker.key);
                self.page = Page::Form;
            }
            if look.0 == Density::Touch {
                look.note(ui, &detail);
                ui.add_space(4.);
            }
        }
        if offer.workers.is_empty() {
            look.note(
                ui,
                "Connect a subscription on the computer to schedule work.",
            );
        }
        ui.add_space(6.);
        if look.cancel(ui) {
            self.page = Page::Form;
        }
    }

    fn form(&mut self, ui: &mut Ui, look: Look, host: &str, offer: &Setup) -> Option<Answer> {
        self.name(ui, look);
        look.note(ui, format!("Run on {host} · {}", offer.folder));
        ui.add_space(10.);
        self.fields(ui, look);
        look.label(ui, "Agent");
        ui.add_space(4.);
        self.fill_initial_worker(offer);
        let choice = self.choice(offer);
        let agent = choice.map_or("Choose an agent", |w| &w.name);
        if self.original.is_some() {
            look.text(ui, agent);
            let text = "This job keeps its agent, reports and pause setting.";
            look.note(ui, text);
        } else if look.button(ui, agent, ButtonStyle::Secondary, true) {
            self.page = Page::Agent;
        }
        ui.add_space(3.);
        if offer.reading || (offer.can_refresh && choice.is_none()) {
            look.note(ui, "Checking allowance…");
        } else if offer.workers.is_empty() {
            look.note(
                ui,
                "Connect a subscription on the computer to schedule work.",
            );
        } else if !offer.workers.iter().any(|w| w.automatic) {
            look.note(ui, "Use an idle subscription profile with available allowance. Profiles assigned to service checks stay reserved, even when paused.");
        } else if let Some(worker) = choice {
            let left = worker_caption(worker);
            look.note(ui, format!("{left} · Keep {RESERVE}% in reserve"));
        }
        ui.add_space(10.);
        let task = &mut self.task;
        schedule::time_fields(
            ui,
            look.0,
            &mut task.first_day,
            &mut task.time,
            &task.timezone,
            &mut task.repeat,
        );
        ui.add_space(6.);
        let awake =
            format!("{host} needs to be awake with Togle running. Missed calls are skipped.");
        look.note(ui, awake);
        if task.repeat == Repeat::Weekdays {
            look.note(ui, "Weekend dates move to Monday.");
        }
        if let Some(error) = &self.failure {
            look.notice(ui, error);
        }
        let ready = self.request(offer);
        if let Err(problem) = ready
            && !self.task.title.is_empty()
            && !self.task.instructions.is_empty()
        {
            look.notice(ui, problem);
        }
        look.answers(
            ui,
            "Review what the agent receives",
            ready.is_ok(),
            "Cancel",
        )
    }

    fn name(&self, ui: &mut Ui, look: Look) {
        let title = if self.original.is_some() {
            "Edit schedule"
        } else {
            "Schedule a job"
        };
        look.heading(ui, title);
    }

    fn review(
        &mut self,
        ui: &mut Ui,
        look: Look,
        host: &str,
        offer: &Setup,
    ) -> Option<Option<Event>> {
        look.heading(ui, "Review schedule");
        look.label(ui, self.task.title.trim());
        look.note(ui, format!("Schedule on {host} · {}", offer.folder));
        ui.add_space(9.);
        if let Some(worker) = self.choice(offer) {
            look.label(ui, &worker.name);
            look.note(ui, worker_caption(worker));
        }
        let task = &self.task;
        if let Some(date) = schedule::wall_time(&task.first_day, &task.time, &task.timezone)
            .and_then(|at| schedule::first_run(at, task.repeat))
        {
            look.text(ui, schedule::timing(task.repeat, &task.time));
            let day = date.format("%a, %b %-d, %Y");
            look.note(ui, format!("{day} · {}", task.timezone));
        }
        ui.add_space(10.);
        look.label(ui, "Task instructions");
        look.text(ui, task.instructions.trim());
        ui.add_space(10.);
        look.note(ui, "Runs in a separate CLI session. Removing this device’s scheduling permission pauses future runs.");
        let ready = self.request(offer);
        if let Err(problem) = ready {
            look.notice(ui, problem);
        }
        let main = if self.original.is_some() {
            "Save changes"
        } else {
            "Schedule job"
        };
        let answer = look.answers(ui, main, ready.is_ok(), "Back to edit")?;
        let Some(request) = ready.ok().filter(|_| answer == Answer::Confirm) else {
            return Some(None);
        };
        self.sent = true;
        self.failure = None;
        let edit = match &self.original {
            Some((job, _)) => Request::Manage(Box::new(Manage {
                job: job.clone(),
                action: Management::Save(Box::new(request)),
            })),
            None => Request::Create(Box::new(request)),
        };
        Some(Some(Event::Change(self.host.clone(), edit)))
    }

    fn show(&mut self, ui: &mut Ui, reports: &[Report<'_>], feeds: &Status<'_>) -> Reply {
        let look = Look(feeds.density());
        if self.sent {
            if feeds.saving {
                look.heading(ui, "Confirming…");
                look.note(ui, "Waiting for the computer.");
                return Reply::Keep;
            }
            // A refresh, timeout or relaunch never implies a write succeeded.
            // The person needs to inspect the list and review before retrying.
            self.sent = false;
            self.failure = Some(feeds.error.map(str::to_owned).unwrap_or_else(|| {
                "Could not confirm. Check Scheduled before trying again.".into()
            }));
            self.page = Page::Form;
        }
        if self.page == Page::Discard {
            let (title, text) = if self.original.is_some() {
                ("Discard changes?", "The saved schedule stays as it is.")
            } else {
                (
                    "Discard schedule?",
                    "The title and instructions in this draft will be lost.",
                )
            };
            look.heading(ui, title);
            look.text(ui, text);
            return match look.answers(ui, "Discard draft", true, "Keep editing") {
                Some(Answer::Confirm) => Reply::Close,
                Some(_) => {
                    self.page = Page::Form;
                    Reply::Keep
                }
                None => Reply::Keep,
            };
        }
        let cancelled = if let Some((host, offer)) = self.current(reports) {
            match self.page {
                Page::Agent => {
                    self.choose(ui, look, offer);
                    return Reply::Keep;
                }
                Page::Review => {
                    return match self.review(ui, look, host, offer) {
                        Some(Some(request)) => Reply::Submit(request),
                        Some(None) => {
                            self.page = Page::Form;
                            Reply::Keep
                        }
                        None => Reply::Keep,
                    };
                }
                Page::Form => match self.form(ui, look, host, offer) {
                    Some(Answer::Confirm) => {
                        self.page = Page::Review;
                        false
                    }
                    answer => answer.is_some(),
                },
                Page::Discard => unreachable!(),
            }
        } else {
            self.page = Page::Form;
            self.name(ui, look);
            self.fields(ui, look);
            look.notice(
                ui,
                if self.original.is_some() {
                    "This schedule or its permission changed. Reopen it before saving."
                } else {
                    "The original computer or permission is unavailable. This draft stays on this device."
                },
            );
            if let Some(problem) = &self.failure {
                look.notice(ui, problem);
            }
            look.cancel(ui)
        };
        if cancelled && self.cancel() {
            return Reply::Close;
        }
        Reply::Keep
    }
}

enum Reply {
    Keep,
    Close,
    Submit(Event),
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |time| time.as_secs() as i64)
}

impl Creator {
    pub(super) fn edit(&mut self, host: String, job: Managed, task: Create) {
        self.geni_host = None;
        self.draft = Some(Draft {
            host,
            original: Some((job, task.clone())),
            agents: vec![task.worker.clone()],
            task,
            page: Page::Form,
            sent: false,
            failure: None,
        });
    }
    pub(super) fn reviewing(&self, device: &str, name: &str, server: bool, grant: &str) -> bool {
        if let Some(draft) = &self.draft {
            return !draft.sent
                && draft.page != Page::Discard
                && draft.host == device
                && draft.task.grant == grant;
        }
        self.choosing.as_ref().is_some_and(|(selected, _)| {
            selected.as_deref().is_none_or(|id| id == device)
                && self
                    .geni_host
                    .as_ref()
                    .is_none_or(|origin| origin.allows(device, name, server))
        })
    }
    pub(super) fn active(&self) -> bool {
        self.choosing.is_some() || self.editing()
    }
    pub(super) fn editing(&self) -> bool {
        self.draft.is_some()
            || self
                .choosing
                .as_ref()
                .is_some_and(|(_, prompt)| !prompt.is_empty())
    }
    pub(super) fn propose(&mut self, host: Option<String>, instructions: String) {
        if !self.active() {
            self.geni_host = None;
            self.choosing = Some((host, instructions));
        }
    }
    pub(super) fn saved(&mut self, host: &str) -> bool {
        if self
            .draft
            .as_ref()
            .is_some_and(|draft| draft.sent && draft.host == host)
        {
            self.draft = None;
            return true;
        }
        false
    }

    /// The way to a new schedule in the list of a phone.
    pub(super) fn button(&mut self, ui: &mut Ui, reports: &[Report<'_>], saving: bool) {
        let available = reports.iter().any(|r| r.schedule_setup.is_some());
        if !available && !self.active() {
            return;
        }
        let ready = !saving && !self.active() && available;
        if form::button(ui, "Schedule a task", ButtonStyle::Link, ready) {
            self.propose(None, String::new());
        }
    }

    pub(super) fn show(
        &mut self,
        ctx: &Context,
        reports: &[Report<'_>],
        feeds: &Status<'_>,
    ) -> Option<Event> {
        if let Some((host, prompt)) = self.choosing.as_ref() {
            use picker::Decision;
            let work = schedule::new_task(prompt).map(|(work, _)| work);
            let job = picker::Job {
                origin: self.geni_host.as_ref(),
                text: work.as_deref().unwrap_or_default(),
            };
            match picker::choose(ctx, reports, feeds, host.as_deref(), job) {
                Decision::Pending => {}
                Decision::Cancel => self.choosing = None,
                Decision::Local => {
                    let (_, text) = self.choosing.take()?;
                    return Some(Event::Here(text));
                }
                Decision::Remote(device, offer) => {
                    let report = reports.iter().find(|report| report.device == device)?;
                    let place = (device, report.name, report.server);
                    let work = job.assign(place, picker::names(offer))?;
                    let mut draft = Draft::new(device, offer, &work.agents);
                    let task = &mut draft.task;
                    if let Some(values) = schedule::proposal(prompt, &offer.timezone, now()) {
                        task.title.clone_from(&work.task);
                        task.instructions = work.task;
                        task.repeat = values.repeat;
                        task.time = values.time;
                        task.first_day = values.first_day;
                    } else {
                        task.instructions.clone_from(prompt);
                    }
                    self.draft = Some(draft);
                    self.choosing = None;
                    ctx.request_repaint();
                }
            }
            return None;
        }
        let draft = self.draft.as_mut()?;
        let id = Id::new((
            "create-schedule",
            draft
                .original
                .as_ref()
                .map(|(job, _)| (job.target.id, job.target.version)),
            &draft.host,
            &draft.task.grant,
            draft.page,
        ));
        let before = draft.page;
        let look = Look(feeds.density());
        let dialog = look.sheet(ctx, id, |ui| {
            if let Some(origin) = &self.geni_host
                && matches!(draft.page, Page::Form | Page::Review)
            {
                look.note(ui, format!("Geni runs on {}", origin.name));
                ui.add_space(4.);
            }
            draft.show(ui, reports, feeds)
        });
        if dialog.should_close() && draft.page == before && draft.cancel() {
            self.draft = None;
            return None;
        }
        if draft.page != before {
            ctx.request_repaint();
        }
        match dialog.inner {
            Reply::Close => self.draft = None,
            Reply::Submit(nav) => return Some(nav),
            Reply::Keep => {}
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::super::fixtures::{offer, report};
    use super::*;
    #[test]
    fn only_the_open_review_can_request_an_idle_worker_on_its_intended_host() {
        let mut panel = super::super::Schedules::default();
        let setup = offer();
        let host =
            |panel: &super::super::Schedules| panel.reviewing("vps", "TSOL", true, &setup.grant);
        assert!(!host(&panel));
        panel.propose_from_geni(
            "desktop",
            "Computer",
            "Review builds daily at 9 on TSOL".into(),
        );
        assert!(host(&panel));
        assert!(!panel.reviewing("desktop", "Computer", false, &setup.grant));
        panel.creator.draft = Some(Draft::new("vps", &setup, &[0]));
        assert!(host(&panel));
        assert!(!panel.reviewing("vps", "TSOL", true, &"d".repeat(32)));
        assert!(!panel.reviewing("other", "TSOL", true, &setup.grant));
        panel.creator.draft.as_mut().unwrap().sent = true;
        assert!(!host(&panel));
    }

    #[test]
    fn changes_preserve_the_owner_and_cannot_overwrite_a_newer_version() {
        let mut setup = offer();
        let key = togle_session::schedules::ScheduleRef {
            id: 11,
            version: 2,
            grant: "c".repeat(32),
        };
        setup.managed.push(key.clone());
        let job = Managed {
            target: key,
            grant: setup.grant.clone(),
        };
        let mut old = Draft::new("pc", &setup, &[0]).task;
        old.title = "Planning".into();
        old.instructions = "Report release blockers".into();
        let mut creator = Creator::default();
        creator.edit("pc".into(), job, old.clone());
        let draft = creator.draft.as_mut().unwrap();
        assert!(draft.cancel(), "an untouched job needs no discard prompt");
        draft.task.time = "13:25".into();
        assert!(!draft.cancel());
        assert!(draft.page == Page::Discard);
        assert!(!draft.cancel());
        assert_eq!(draft.request(&setup).unwrap().time, "13:25");
        draft.task.worker = "e".repeat(64);
        assert!(draft.request(&setup).is_err());
        draft.task.worker = old.worker;
        setup.managed[0].version += 1;
        assert!(draft.request(&setup).is_err());
        assert_eq!(draft.task.time, "13:25");
    }
    #[test]
    fn a_renamed_or_unavailable_worker_is_never_silently_reassigned() {
        let mut setup = offer();
        let mut draft = Draft::new("computer", &setup, &[0]);
        assert!(draft.request(&setup).is_err());
        draft.task.title = "  Weekly check ".into();
        draft.task.instructions = "  Check status.\nReport blockers. ".into();
        let saved = draft.request(&setup).unwrap();
        assert_eq!(saved.title, "Weekly check");
        assert_eq!(saved.instructions, "Check status.\nReport blockers.");
        setup.workers[0].key = "d".repeat(64);
        assert!(draft.request(&setup).is_err());
        setup = offer();
        setup.workers[0].automatic = false;
        assert!(draft.request(&setup).is_err());
        setup = offer();
        setup.reading = true;
        assert!(draft.request(&setup).is_err());
        setup = offer();
        setup.grant = "c".repeat(32);
        assert!(draft.request(&setup).is_err());
        setup = offer();
        draft.task.first_day = "2041-02-29".into();
        assert!(draft.request(&setup).is_err());
        draft.task.first_day = "2000-01-01".into();
        assert!(draft.request(&setup).is_err());
        assert_eq!(draft.task.worker, saved.worker);
    }

    #[test]
    fn drafts_and_receipts_stay_with_the_original_device() {
        let setup = offer();
        let mut draft = Draft::new("desktop", &setup, &[0]);
        let mut reports = [report(&setup)];
        assert!(draft.current(&reports).is_some());
        reports[0].device = "same-name";
        assert!(draft.current(&reports).is_none());
        assert!(draft.current(&[]).is_none());
        draft.task.instructions = "Read only".into();
        assert!(!draft.cancel() && draft.page == Page::Discard);
        assert!(!draft.cancel() && draft.page == Page::Form);
        let mut creator = Creator {
            geni_host: None,
            choosing: None,
            draft: Some(draft),
        };
        assert!(!creator.saved("desktop"));
        creator.draft.as_mut().unwrap().sent = true;
        assert!(!creator.saved("other") && creator.editing());
        assert!(creator.saved("desktop") && !creator.editing());
        assert!(!creator.saved("desktop"));
    }

    #[test]
    fn a_pending_schedule_keeps_its_original_host_and_text() {
        let mut creator = Creator::default();
        creator.propose(Some("desktop".into()), "Review the plan".into());
        assert!(creator.editing());
        creator.propose(None, "not authorized".into());
        assert_eq!(
            creator.choosing,
            Some((Some("desktop".into()), "Review the plan".into()))
        );
    }

    #[test]
    fn allowance_can_fill_a_blank_draft_but_never_replace_a_worker() {
        let mut setup = offer();
        setup.reading = true;
        let mut draft = Draft::new("server", &setup, &[0]);
        assert!(draft.task.worker.is_empty());
        setup.reading = false;
        draft.fill_initial_worker(&setup);
        assert_eq!(draft.task.worker, setup.workers[0].key);
        setup.workers[0].key = "d".repeat(64);
        draft.fill_initial_worker(&setup);
        assert_ne!(draft.task.worker, setup.workers[0].key);
        assert!(draft.choice(&setup).is_none());
    }
    #[test]
    fn multiple_eligible_agents_require_a_choice() {
        let mut setup = offer();
        setup.workers.push(Worker {
            key: "d".repeat(64),
            name: "QA".into(),
            automatic: true,
            remaining: Some(53),
        });
        let draft = Draft::new("computer", &setup, &[0, 1]);
        assert!(draft.task.worker.is_empty());
        // A request that names one of them already made the choice.
        let named = Draft::new("computer", &setup, &[1]);
        assert_eq!(named.task.worker, setup.workers[1].key);
        setup.workers[1].automatic = false;
        let mut waiting = Draft::new("computer", &setup, &[1]);
        waiting.fill_initial_worker(&setup);
        assert!(waiting.task.worker.is_empty());
        setup.workers[1].automatic = true;
        waiting.fill_initial_worker(&setup);
        assert_eq!(waiting.task.worker, setup.workers[1].key);
    }
}
