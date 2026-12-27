//! The list of all schedules with the page of one of them: what it does, when,
//! and its runs. A run opens its result under its own line.
use super::{
    Group, JobPanel, Row, Standing, Target, Workers,
    menu::{Can, Choice},
    next_run,
    paired::Shown,
    report::{Report, RunSession},
    standing,
};
use crate::tasks::{Canvas, HERE};
use eframe::egui::{Id, Ui};
use std::cell::Cell;
use togle_native_host::Client;
use togle_native_terminal::{
    lend,
    pages::{
        computers::routine,
        tasks::{
            self as page, Detail, Entry, Line, List, Mark, Nothing, Notice, Press, Section, Tab,
            TasksAction,
        },
    },
    theme::Palette,
    ui::{MenuItem, Symbol, menu_divider, menu_heading, schedule::date_label},
    view::{self, Look, State},
};
use togle_session::{JobRun, Service, Session};

/// What a background agent does. Its own instructions are for the agent.
fn purpose(service: Service) -> &'static str {
    match service {
        Service::Email => "Reads new email and puts what needs you in the Inbox.",
        Service::Slack => "Reads new Slack messages and puts what needs you in the Inbox.",
        Service::Jira => "Reads Jira changes and puts what needs you in the Inbox.",
        Service::Github => "Reads GitHub changes and puts what needs you in the Inbox.",
        Service::Calendar => "Reads the calendar and shows its events in Calendar.",
    }
}

/// What someone did in the widgets on the page.
#[derive(Default)]
struct Done {
    run: Cell<Option<RunSession>>,
}

/// What the page of a schedule is drawn with.
struct Scene<'a> {
    p: &'static Palette,
    workers: Workers<'a>,
    sessions: &'a [Session],
    client: &'a mut Client,
    done: &'a Done,
}

/// The buttons of a schedule, each with what it does.
fn buttons(can: Can) -> Vec<(Choice, Press)> {
    let press = |look, words: &str, enabled| Press {
        look,
        symbol: None,
        words: words.to_owned(),
        leads: false,
        enabled,
    };
    let run = can.run.map(|on| {
        let press = press(Look::Outline, "Run now", on);
        (Choice::Run, press)
    });
    let turn = can.turn.map(|(goes_on, on)| {
        let words = if goes_on { "Resume" } else { "Pause" };
        (Choice::Turn(goes_on), press(Look::Outline, words, on))
    });
    let edit = can.edit.map(|on| {
        let press = press(Look::Text, "Edit schedule", on);
        (Choice::Edit, press)
    });
    let remove = can.remove.map(|(words, on)| {
        let press = press(Look::Quiet, words, on);
        (Choice::Remove, press)
    });
    [run, turn, edit, remove].into_iter().flatten().collect()
}

/// How a schedule stands, for its page.
fn stands(state: Option<Standing>, symbol: Symbol, device: &str) -> page::Standing {
    let (mark, words) = state.map_or((State::Working, "Active"), Standing::shown);
    page::Standing {
        state: mark,
        words: words.to_owned(),
        device: Some((symbol, device.to_owned())),
    }
}

impl JobPanel {
    /// Draws the tab. Returns what the tabs have in common, and the run whose
    /// session someone wants.
    pub(crate) fn show(
        &mut self,
        ui: &mut Ui,
        client: &mut Client,
        workers: Workers<'_>,
        sessions: &[Session],
        geni: bool,
    ) -> (Vec<TasksAction>, Option<RunSession>) {
        let target = self.current(workers);
        let list = self.list(workers, target.as_ref());
        let filter = self.filter_id();
        let sorted = Id::new(("schedules", filter, self.folds.state(filter)));
        let open = self.reads();
        let done = Done::default();
        let scene = Scene {
            p: view::colors(ui),
            workers,
            sessions,
            client,
            done: &done,
        };
        let (actions, choices) = lend::part(
            self,
            |panel| &mut panel.front,
            |panel, front| {
                let canvas = Canvas::new(ui, front, list, sorted, open, geni);
                let shown = target.as_ref().filter(|_| canvas.shows_entry());
                let (detail, choices) = shown
                    .and_then(|target| panel.entry(target, scene))
                    .map_or_else(
                        || (Detail::Empty, Vec::new()),
                        |(entry, choices)| (Detail::Entry(Box::new(entry)), choices),
                    );
                (canvas.draw(ui, detail), choices)
            },
        );

        let mut rest = Vec::new();
        for action in actions {
            match action {
                TasksAction::Search => self.front.find.toggle(),
                TasksAction::Note => self.refreshed = None,
                TasksAction::Schedule => self.begin(workers),
                TasksAction::Clear => {
                    self.front.find.close();
                    self.enabled = None;
                }
                TasksAction::Back => self.open = false,
                TasksAction::Fold(key) => self.folds.turn(&key, filter),
                TasksAction::Further(key) => self.further.ask(key),
                TasksAction::Row(key) => {
                    let row = self.target(&key, workers);
                    if let Some(target) = row {
                        self.select(target);
                    }
                }
                TasksAction::Run(key) => self.turn_result(target.as_ref(), &key),
                TasksAction::Press(index) => {
                    let choice = choices.get(index).copied();
                    if let Some((target, choice)) = target.clone().zip(choice) {
                        self.choose(target, choice);
                    }
                }
                TasksAction::Filter | TasksAction::RowMenu(_) => {}
                other => rest.push(other),
            }
        }
        self.menus(workers);
        (rest, done.run.take())
    }

    /// The menus that the controls of this frame opened.
    fn menus(&mut self, workers: Workers<'_>) {
        lend::part(
            self,
            |panel| &mut panel.front.shown,
            |panel, shown| {
                shown.filter(|ui| panel.filters(ui));
                let row = shown.row().and_then(|key| {
                    let mut rows = panel.rows(workers).into_iter();
                    let row = rows.find(|row| row.key() == key)?;
                    row.target.clone().map(|target| (target, row.can))
                });
                if let Some((target, can)) = row.filter(|(_, can)| can.any()) {
                    let choice = shown.row_menu(|ui| can.menu(ui)).flatten();
                    if let Some(choice) = choice {
                        panel.choose(target, choice);
                    }
                }
            },
        );
    }

    fn filters(&mut self, ui: &mut Ui) {
        if MenuItem::new("Search schedules").show(ui, true) {
            self.front.find.toggle();
        }
        menu_divider(ui);
        self.group.filter_menu(ui);
        menu_heading(ui, "State");
        for (enabled, label) in [
            (None, "All states"),
            (Some(true), "Active"),
            (Some(false), "Paused"),
        ] {
            let item = MenuItem::new(label).checked(self.enabled == enabled);
            if item.show(ui, true) {
                self.enabled = enabled;
            }
        }
    }

    /// Opens a new schedule, or says why nothing can run one.
    fn begin(&mut self, workers: Workers<'_>) {
        if self.unread.is_none() && self.group.can_start(!workers.profiles.is_empty()) {
            self.start();
        } else if self.unread.is_none() {
            self.error = Some("Add an agent profile to schedule a task.".into());
        }
    }

    /// What the page shows: the one that someone chose, or the first of the
    /// list.
    fn current(&self, workers: Workers<'_>) -> Option<Target> {
        if let Some(target) = self.shown() {
            return Some(target.clone());
        }
        let rows = self.rows(workers);
        let mut all = Group::ALL
            .into_iter()
            .flat_map(|group| rows.iter().filter(move |row| row.group == group));
        all.find_map(|row| row.target.clone())
    }

    fn target(&self, key: &str, workers: Workers<'_>) -> Option<Target> {
        let mut rows = self.rows(workers).into_iter();
        rows.find(|row| row.key() == key)?.target
    }

    fn list(&mut self, workers: Workers<'_>, current: Option<&Target>) -> List<'static> {
        let reveal = std::mem::take(&mut self.reveal);
        let filter = self.filter_id();
        let rows = self.rows(workers);
        let known = |group: &Group| rows.iter().any(|row| row.group == *group);
        // One part alone needs no way to close it.
        let folds = Group::ALL.iter().filter(|group| known(group)).count() > 1;
        let groups = Group::ALL.into_iter().filter(known).map(|group| {
            let rows: Vec<_> = rows.iter().filter(|row| row.group == group).collect();
            let key = group.name().to_owned();
            let chosen = rows.iter().position(|row| row.target.as_ref() == current);
            let chosen = chosen.filter(|_| current.is_some());
            let open = folds.then(|| self.folds.is_open(&key, filter));
            let shown = self.further.rows(&key, chosen);
            let shown = if open == Some(false) { 0 } else { shown };
            page::Group {
                name: key.clone(),
                count: rows.len(),
                open,
                rows: rows.into_iter().take(shown).map(Row::line).collect(),
                key,
            }
        });
        let status = self.enabled.map(|on| if on { "Active" } else { "Paused" });
        let limits = [Some(self.group.filter_name()), status.map(str::to_owned)];
        let limits: Vec<_> = limits.into_iter().flatten().collect();
        let away: Vec<_> = self
            .group
            .unavailable()
            .map(|name| format!("{name} · Schedules unavailable"))
            .collect();
        let note = match &self.unread {
            Some(words) => Some((words.clone(), Some("Try again".to_owned()))),
            None => (!away.is_empty()).then(|| (away.join("\n"), None)),
        };
        let filtered = filter.is_some() || !self.front.find.text().trim().is_empty();
        let none = if filtered {
            "No matching schedules"
        } else if workers.profiles.is_empty() && !self.group.has_hosts() {
            "Add an agent profile to schedule a task."
        } else {
            Tab::Scheduled.empty()
        };
        // One computer alone needs no choice, unless something else limits
        // the list.
        let devices = (self.group.has_hosts() || filter.is_some()).then(|| limits.join(" · "));
        List {
            tab: Tab::Scheduled,
            managing: false,
            devices,
            search: None,
            limits: false,
            request: None,
            note: note.map(|(words, button)| Notice { words, button }),
            groups: groups.collect(),
            selected: current.map(|target| format!("{target:?}")),
            reveal,
            none: self.report.is_some().then(|| Nothing {
                words: none.into(),
                clear: filtered,
            }),
            links: vec![("Schedule a daily brief", TasksAction::Brief)],
        }
    }

    /// The page of a schedule, and what its buttons do.
    fn entry<'a>(
        &'a mut self,
        target: &Target,
        scene: Scene<'a>,
    ) -> Option<(Entry<'a>, Vec<Choice>)> {
        match target {
            Target::Here(id) => self.here(*id, scene),
            Target::Paired(scope, id) => {
                let shown = self.group.entry(scope, *id)?;
                paired(target, &shown)
            }
            Target::New => None,
        }
    }

    fn here<'a>(&'a mut self, id: u64, scene: Scene<'a>) -> Option<(Entry<'a>, Vec<Choice>)> {
        let Scene {
            p,
            workers,
            sessions,
            client,
            done,
        } = scene;
        let report = self.report.as_ref()?;
        let job = report.jobs.iter().find(|job| job.id == id);
        let title = match job {
            Some(job) => job.schedule.title.clone(),
            None => report.past_jobs.get(&id)?.clone(),
        };
        let mut entry = blank(&Target::Here(id), title);
        let mut choices = Vec::new();
        if let Some(job) = job {
            let schedule = &job.schedule;
            let waits = self.waits(id).is_some();
            let state = match waits {
                true => Some(Standing::Saving),
                false => standing(job),
            };
            entry.standing = Some(stands(state, Symbol::Monitor, HERE));
            let next = (!super::completed(job)).then(|| next_run(job, report));
            let when = routine(schedule.repeat, &schedule.time);
            let parts = [Some(when), Some(report.timezone.clone()), next];
            entry.line = parts.into_iter().flatten().collect::<Vec<_>>().join(" · ");
            let what = schedule.service.map(purpose);
            entry.text = what.unwrap_or(&schedule.instructions).to_owned();
            let name = workers.find(&schedule.profile);
            let name = name.map_or("", |profile| profile.name.as_str());
            let color = view::account_color(p, name);
            entry.account = Some((color, workers.account(&schedule.profile)));
            let can = Can::of(report, job, self.unread.is_none() && !waits);
            (choices, entry.buttons) = buttons(can).into_iter().unzip();
        } else {
            entry.line = "Schedule removed. Its results stay here.".into();
        }

        let latest = job.and_then(|job| job.latest.as_ref());
        let earlier = report.history.get(&id).into_iter().flatten().rev();
        let mut open = self.result.as_mut().zip(Some(client));
        let rows = latest.into_iter().chain(earlier).map(|run| {
            let shown = open
                .as_ref()
                .is_some_and(|(result, _)| result.matches(id, run));
            let below = open.take_if(|_| shown).map(|(result, client)| {
                let run = run.clone();
                Box::new(move |ui: &mut Ui| {
                    done.run.set(result.show(ui, &run, sessions, client));
                }) as page::Slot<'a>
            });
            line(run, &report.timezone, below)
        });
        entry.parts = vec![Section {
            title: "Run history".into(),
            rows: rows.collect(),
            none: "No runs yet.".into(),
        }];
        Some((entry, choices))
    }

    /// Shows the result of a run, or hides it again.
    fn turn_result(&mut self, target: Option<&Target>, key: &str) {
        let (Some(Target::Here(id)), Some(report)) = (target, &self.report) else {
            return;
        };
        let latest = report.jobs.iter().find(|job| job.id == *id);
        let latest = latest.and_then(|job| job.latest.as_ref());
        let earlier = report.history.get(id).into_iter().flatten();
        let mut runs = latest.into_iter().chain(earlier);
        let Some(run) = runs.find(|run| run_key(run) == key) else {
            return;
        };
        let shown = self.result.as_ref();
        self.result = if shown.is_some_and(|result| result.matches(*id, run)) {
            None
        } else {
            Report::select(*id, run)
        };
    }
}

fn run_key(run: &JobRun) -> String {
    format!("{}-{}", run.id, run.at)
}

fn blank(target: &Target, title: String) -> Entry<'static> {
    Entry {
        key: format!("{target:?}"),
        account: None,
        title,
        standing: None,
        line: String::new(),
        text: String::new(),
        buttons: Vec::new(),
        warning: None,
        parts: Vec::new(),
    }
}

/// One run. A press on it shows its result.
fn line<'a>(run: &JobRun, zone: &str, below: Option<page::Slot<'a>>) -> Line<'a> {
    let key = run_key(run);
    let (state, words) = Standing::of(run.state).shown();
    Line {
        phase: view::phase(&key),
        key,
        state,
        title: words.to_owned(),
        detail: run.notice.clone().unwrap_or_default(),
        time: date_label(run.at, zone),
        opens: run.session.is_some(),
        below,
    }
}

/// A schedule on a paired computer. It sends the times of its runs and keeps
/// their results.
fn paired(target: &Target, shown: &Shown<'_>) -> Option<(Entry<'static>, Vec<Choice>)> {
    let Shown { entry: of, can, .. } = shown;
    let details = of.job.details.as_ref()?;
    let mut entry = blank(target, of.job.title.clone());
    let symbol = if of.server {
        Symbol::Server
    } else {
        Symbol::Monitor
    };
    entry.standing = Some(stands(shown.standing(), symbol, of.name));
    let next = of.job.next.filter(|_| of.job.enabled);
    let next = next.map(|at| format!("Next run {}", date_label(at, &details.timezone)));
    let when = routine(details.repeat, &details.time);
    let parts = [Some(when), Some(details.timezone.clone()), next];
    entry.line = parts.into_iter().flatten().collect::<Vec<_>>().join(" · ");
    let rows = details.history.iter().enumerate().map(|(index, run)| {
        let key = format!("{index}-{}", run.at);
        let (state, words) = Standing::of(run.state).shown();
        Line {
            phase: view::phase(&key),
            key,
            state,
            title: words.to_owned(),
            detail: String::new(),
            time: date_label(run.at, &details.timezone),
            opens: false,
            below: None,
        }
    });
    entry.parts = vec![Section {
        title: "Run history".into(),
        rows: rows.collect(),
        none: "No runs yet.".into(),
    }];
    if !details.history.is_empty() {
        entry.text = format!("{} keeps the results.", of.name);
    }
    let (choices, presses) = buttons(*can).into_iter().unzip();
    entry.buttons = presses;
    Some((entry, choices))
}

impl Row<'_> {
    pub(super) fn key(&self) -> String {
        match &self.target {
            Some(target) => format!("{target:?}"),
            None => format!("{:?} {}", self.device, self.title),
        }
    }

    fn line(&self) -> page::Row {
        let place = self.device.unwrap_or(HERE);
        let parts = [self.detail.as_str(), place].into_iter();
        let parts: Vec<_> = parts.filter(|part| !part.is_empty()).collect();
        // Only what is out of the ordinary has a color.
        let state = self.state.filter(|state| state.stands_out());
        page::Row {
            key: self.key(),
            mark: Mark::Icon(self.symbol),
            title: self.title.to_owned(),
            state: state.map(|state| {
                let (mark, words) = state.shown();
                (mark, words.to_owned())
            }),
            detail: parts.join(" · "),
            time: String::new(),
            away: 0.,
        }
    }
}
