//! A schedule draft never follows a device switch. The computer rechecks
//! this exact project, profile and grant before accepting the request.
use super::super::form::{self as fields, AGENT, Time, When};
use super::{Event, Report, Request, Status, picker};
use crate::{
    pages::{
        route::warning,
        tree::form::{Fields, answers},
    },
    ui::schedule,
    view::{self, Dialog, Look, block, btn, para, small, strong, text, titled},
};
use egui::{Context, Id};
use togle_session::{
    Repeat,
    checks::Worker,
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
    Review,
    Discard,
}

/// What someone pressed in the dialog.
#[derive(Clone)]
enum Press {
    When(When),
    /// Shows what the agent gets.
    Review,
    Send,
    /// Closes the draft without a schedule.
    Discard,
    /// The way back, and what the cross and the Escape key mean.
    Back,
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

const NOBODY: &str = "Connect a subscription on the computer to schedule work.";

fn worker_caption(worker: &Worker, reserve: u16) -> String {
    match worker.remaining {
        Some(percent) if worker.automatic => format!("{percent}% left"),
        Some(percent) if percent <= reserve => format!("{percent}% left · Below reserve"),
        Some(percent) => format!("{percent}% left · Unavailable"),
        None if worker.usage_private() => "Usage private".into(),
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

    /// The agents of the computer, and which of them does the work.
    fn offered(&self, offer: &Setup) -> (Vec<fields::Worker>, Option<usize>) {
        let agents = offer.workers.iter().map(|worker| fields::Worker {
            name: worker.name.clone(),
            note: worker_caption(worker, offer.reserve),
            free: worker.automatic && !offer.reading,
        });
        let mut keys = offer.workers.iter().map(|worker| &worker.key);
        let at = keys.position(|key| *key == self.task.worker);
        (agents.collect(), at)
    }

    /// What someone has to know about the agent, or about having none.
    fn allowance(&self, offer: &Setup) -> Option<String> {
        let choice = self.choice(offer);
        if offer.reading || (offer.can_refresh && choice.is_none()) {
            return Some("Checking allowance…".into());
        }
        if offer.workers.is_empty() {
            return Some(NOBODY.into());
        }
        if !offer.workers.iter().any(|worker| worker.automatic) {
            return Some("Use an idle subscription profile with available allowance. Profiles assigned to service checks stay reserved, even when paused.".into());
        }
        choice.map(|worker| {
            let left = worker_caption(worker, offer.reserve);
            format!("{left} · Keep {}% in reserve", offer.reserve)
        })
    }

    fn heading(&self) -> &'static str {
        match self.original {
            Some(_) => "Edit schedule",
            None => "Schedule a task",
        }
    }

    fn form<'a>(
        &'a mut self,
        form: Fields,
        geni: Option<&str>,
        host: &str,
        offer: &Setup,
    ) -> Dialog<'a, Press> {
        let p = form.p;
        let title = self.heading();
        let request = self.request(offer);
        let ready = request.is_ok();
        let (workers, at) = self.offered(offer);
        let agent = match self.original {
            Some(_) => {
                let name = self
                    .choice(offer)
                    .map_or("Choose an agent", |one| &one.name);
                let keeps = "This job keeps its agent, reports and pause setting.";
                titled(p, "Agent", text(name), Some(keeps))
            }
            None => fields::agents(form, &workers, at, None),
        };
        let agent = block().kid(agent);
        let agent = agent.maybe(self.allowance(offer).map(|words| small(p, words).mt(5.)));
        let begun = !self.task.title.is_empty() && !self.task.instructions.is_empty();
        let problem = request.err().filter(|_| begun);
        let problems = self.failure.as_deref().into_iter().chain(problem);
        let problems: Vec<_> = problems.map(|words| warning(p, words).m(0.)).collect();
        let weekdays = self.task.repeat == Repeat::Weekdays;
        let awake =
            format!("{host} needs to be awake with Togle running. Missed runs are skipped.");
        let task = &mut self.task;
        let time = Time {
            day: &mut task.first_day,
            time: &mut task.time,
            zone: &task.timezone,
            repeat: &mut task.repeat,
        };
        let rows = form
            .rows()
            .kid(
                block()
                    .maybe(geni.map(|name| small(p, format!("Geni runs on {name}"))))
                    .kid(small(p, format!("Run on {host} · {}", offer.folder))),
            )
            .kids(words(form, &mut task.title, &mut task.instructions))
            .kid(agent)
            .kid(fields::times(form, time, Press::When))
            .kid(
                block()
                    .kid(small(p, awake))
                    .kid_if(weekdays, || small(p, "Weekend dates move to Monday.")),
            )
            .kids(problems);
        Dialog {
            title: title.into(),
            width: 478.,
            body: rows,
            footer: answers(
                p,
                &Press::Back,
                "Review what the agent receives",
                ready,
                Press::Review,
            ),
            close: Press::Back,
        }
    }

    /// The draft while its computer or the permission is away.
    fn stranded<'a>(&'a mut self, form: Fields) -> Dialog<'a, Press> {
        let p = form.p;
        let why = if self.original.is_some() {
            "This schedule or its permission changed. Reopen it before saving."
        } else {
            "The original computer or permission is unavailable. This draft stays on this device."
        };
        let title = self.heading();
        let problems = [Some(why), self.failure.as_deref()].into_iter().flatten();
        let problems: Vec<_> = problems.map(|words| warning(p, words).m(0.)).collect();
        let task = &mut self.task;
        Dialog {
            title: title.into(),
            width: 478.,
            body: form
                .rows()
                .kids(words(form, &mut task.title, &mut task.instructions))
                .kids(problems),
            footer: vec![btn(p, Look::Plain, "Cancel").on(Press::Back)],
            close: Press::Back,
        }
    }

    fn review(
        &self,
        form: Fields,
        geni: Option<&str>,
        host: &str,
        offer: &Setup,
    ) -> Dialog<'static, Press> {
        let p = form.p;
        let task = &self.task;
        let first = schedule::wall_time(&task.first_day, &task.time, &task.timezone)
            .and_then(|at| schedule::first_run(at, task.repeat));
        let ready = self.request(offer);
        let problem = ready.as_ref().err();
        let place = form
            .review()
            .maybe(geni.map(|name| form.quiet(format!("Geni runs on {name}"))))
            .kid(form.quiet(format!("Schedule on {host} · {}", offer.folder)))
            .kid(strong(p, task.title.trim()))
            .kid(para(task.instructions.trim()));
        let when = first.map(|first| {
            let day = first.format("%a, %b %-d, %Y");
            block().kids([
                strong(p, schedule::timing(task.repeat, &task.time)),
                small(p, format!("{day} · {}", task.timezone)).mt(3.),
            ])
        });
        let who = self.choice(offer).map(|worker| {
            block().kids([
                strong(p, &worker.name),
                small(p, worker_caption(worker, offer.reserve)).mt(3.),
            ])
        });
        let main = if self.original.is_some() {
            "Save changes"
        } else {
            "Schedule job"
        };
        Dialog {
            title: "Review schedule".into(),
            width: 478.,
            body: form
                .rows()
                .kid(place)
                .maybe(when)
                .maybe(who)
                .kid(small(p, "Runs in a separate CLI session. Removing this device’s scheduling permission pauses future runs."))
                .maybe(problem.map(|words| warning(p, *words).m(0.))),
            footer: vec![
                btn(p, Look::Plain, "Back to edit").on(Press::Back),
                btn(p, Look::Primary, main)
                    .disabled(ready.is_err())
                    .on(Press::Send),
            ],
            close: Press::Back,
        }
    }

    fn discard(&self, form: Fields) -> Dialog<'static, Press> {
        let (title, words) = if self.original.is_some() {
            ("Discard changes?", "The saved schedule stays as it is.")
        } else {
            (
                "Discard schedule?",
                "The title and instructions in this draft will be lost.",
            )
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

    /// The request that the review shows, once.
    fn send(&mut self, offer: &Setup) -> Option<Event> {
        let request = self.request(offer).ok()?;
        self.sent = true;
        self.failure = None;
        let edit = match &self.original {
            Some((job, _)) => Request::Manage(Box::new(Manage {
                job: job.clone(),
                action: Management::Save(Box::new(request)),
            })),
            None => Request::Create(Box::new(request)),
        };
        Some(Event::Change(self.host.clone(), edit))
    }

    fn show(
        &mut self,
        ctx: &Context,
        geni: Option<&str>,
        reports: &[Report<'_>],
        feeds: &Status<'_>,
    ) -> Reply {
        if self.sent && !feeds.saving {
            // A refresh, timeout or relaunch never implies a write succeeded.
            // The person needs to inspect the list and review before retrying.
            self.sent = false;
            self.failure = Some(feeds.error.map(str::to_owned).unwrap_or_else(|| {
                "Could not confirm. Check Scheduled before trying again.".into()
            }));
            self.page = Page::Form;
        }
        let current = self.current(reports);
        if current.is_none() && self.page == Page::Review && !self.sent {
            self.page = Page::Form;
        }
        if let Some((_, offer)) = current {
            self.fill_initial_worker(offer);
        }
        let form = Fields::new(ctx);
        let id = self.id();
        let opens = self.page == Page::Form && !self.sent;
        let agents = current.filter(|_| opens && self.original.is_none());
        let agents = agents.map(|(_, offer)| (offer, self.offered(offer)));
        let dialog = match (self.page, current) {
            _ if self.sent => Dialog {
                title: "Confirming…".into(),
                width: 412.,
                body: block().kid(para("Waiting for the computer.")),
                footer: Vec::new(),
                close: Press::Back,
            },
            (Page::Discard, _) => self.discard(form),
            (Page::Review, Some((host, offer))) => self.review(form, geni, host, offer),
            (Page::Form, Some((host, offer))) => self.form(form, geni, host, offer),
            (_, None) => self.stranded(form),
        };
        let seen = view::dialog(ctx, id, form.narrow, dialog);
        // On a phone the keyboard would cover most of the form.
        if opens && !form.narrow {
            view::starts_in(ctx, id, fields::title());
        }
        if let Some((offer, (workers, at))) = agents
            && let Some(taken) = fields::pick(seen.answer(AGENT), &workers, at)
            && let Some(worker) = offer.workers.get(taken)
        {
            self.task.worker.clone_from(&worker.key);
            ctx.request_repaint();
        }
        for press in seen.actions {
            ctx.request_repaint();
            match press {
                Press::When(when) => {
                    let task = &mut self.task;
                    let time = Time {
                        day: &mut task.first_day,
                        time: &mut task.time,
                        zone: &task.timezone,
                        repeat: &mut task.repeat,
                    };
                    time.set(when);
                }
                Press::Review => self.page = Page::Review,
                Press::Send => {
                    let event = current.and_then(|(_, offer)| self.send(offer));
                    return event.map_or(Reply::Keep, Reply::Submit);
                }
                Press::Discard => return Reply::Close,
                Press::Back if self.cancel() => return Reply::Close,
                Press::Back => {}
            }
        }
        Reply::Keep
    }

    /// One dialog for each step of each draft.
    fn id(&self) -> Id {
        let job = self.original.as_ref().map(|(job, _)| &job.target);
        Id::new((
            "create-schedule",
            job.map(|target| (target.id, target.version)),
            &self.host,
            &self.task.grant,
            self.page,
            self.sent,
        ))
    }
}

/// What the task is called and what the agent gets.
fn words<'a>(
    form: Fields,
    title: &'a mut String,
    instructions: &'a mut String,
) -> [view::El<'a, Press>; 2] {
    let hint = "What should the agent do?";
    [
        form.line(
            fields::title(),
            "Task name",
            title,
            "Visible in shared Tasks",
        ),
        form.lines(fields::work(), "Instructions", instructions, hint),
    ]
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
        let geni = self.geni_host.as_ref().map(|origin| origin.name.as_str());
        match draft.show(ctx, geni, reports, feeds) {
            Reply::Close => self.draft = None,
            Reply::Submit(event) => return Some(event),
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
            |panel: &super::super::Schedules| panel.reviewing("vps", "VEGA", true, &setup.grant);
        assert!(!host(&panel));
        panel.propose_from_geni(
            "desktop",
            "Computer",
            "Review builds daily at 9 on VEGA".into(),
        );
        assert!(host(&panel));
        assert!(!panel.reviewing("desktop", "Computer", false, &setup.grant));
        panel.creator.draft = Some(Draft::new("vps", &setup, &[0]));
        assert!(host(&panel));
        assert!(!panel.reviewing("vps", "VEGA", true, &"d".repeat(32)));
        assert!(!panel.reviewing("other", "VEGA", true, &setup.grant));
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

    use crate::ui::{Density, probe::Probe};

    fn status(saving: bool) -> Status<'static> {
        Status {
            saving,
            checking: false,
            error: None,
            local: None,
        }
    }

    #[test]
    fn a_schedule_goes_out_once_from_its_review() {
        for density in [Density::Touch, Density::Desktop] {
            let mut setup = offer();
            setup.workers.push(Worker {
                key: "d".repeat(64),
                name: "QA".into(),
                automatic: false,
                remaining: Some(4),
            });
            setup.workers.push(Worker {
                key: "e".repeat(64),
                name: "Release".into(),
                automatic: true,
                remaining: Some(53),
            });
            let mut creator = Creator {
                draft: Some(Draft::new("desktop", &setup, &[0, 1, 2])),
                ..Creator::default()
            };
            let mut sent = Vec::new();
            let mut draw = |ui: &mut egui::Ui| {
                let reports = [report(&setup)];
                sent.extend(creator.show(ui.ctx(), &reports, &status(false)));
            };
            let mut probe = Probe::new(density);
            let next = "Review what the agent receives";
            probe.show(&mut draw);
            assert!(probe.says("Run on Computer · Project") && !probe.offers(next));
            probe.write("Task name", "Check the builds", &mut draw);
            probe.write("Instructions", "Report what failed", &mut draw);
            assert!(probe.says("Choose an agent.") && !probe.offers(next));
            probe.press("Agent: Choose an agent", &mut draw);
            assert!(!probe.offers("QA · 4% left · Below reserve"));
            probe.press("Release", &mut draw);
            assert!(probe.says("53% left · Keep 10% in reserve"));
            probe.press("Daily", &mut draw);
            probe.press(next, &mut draw);
            assert!(probe.says("Report what failed") && probe.says("Daily at 4:00 PM"));
            probe.press("Back to edit", &mut draw);
            assert_eq!(probe.value("Task name"), Some("Check the builds"));
            probe.press("Cancel", &mut draw);
            probe.press("Keep editing", &mut draw);
            probe.press(next, &mut draw);
            probe.press("Schedule job", &mut draw);
            // Without an answer nobody knows whether it is there.
            assert!(probe.says("Could not confirm. Check Scheduled before trying again."));
            assert_eq!(sent.len(), 1);
            let Event::Change(host, Request::Create(request)) = &sent[0] else {
                panic!("expected a new schedule");
            };
            assert_eq!(host, "desktop");
            assert_eq!(request.title, "Check the builds");
            assert_eq!(request.worker, setup.workers[2].key);
            assert_eq!(request.repeat, Repeat::Daily);
        }
    }

    #[test]
    fn a_draft_whose_computer_left_can_only_go_or_wait() {
        let setup = offer();
        let mut creator = Creator {
            draft: Some(Draft::new("desktop", &setup, &[0])),
            ..Creator::default()
        };
        let mut draw = |ui: &mut egui::Ui| {
            assert!(creator.show(ui.ctx(), &[], &status(false)).is_none());
        };
        let mut probe = Probe::new(Density::Touch);
        probe.show(&mut draw);
        assert!(probe.says("This draft stays on this device."));
        assert!(!probe.offers("Review what the agent receives"));
        probe.write("Instructions", "Report what failed", &mut draw);
        probe.press("Cancel", &mut draw);
        assert!(probe.says("Discard schedule?"));
        probe.press("Discard draft", &mut draw);
        assert!(!probe.says("Discard schedule?"));
        assert!(creator.draft.is_none());
    }
}
