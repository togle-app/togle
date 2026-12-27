//! Schedules on the page of the tasks: their list and the page of one. The
//! schedules themselves, and every change to them, belong to the panel of the
//! jobs.
use super::{
    Around, Asked, Canvas, Front, Leads, Message, TaskPanel, TaskTab, TaskTarget, feed::Folds,
    list::Devices, page::SAVING,
};
use crate::jobs::{Asker, WAIT, Wish};
use eframe::egui::{Context, Id, Key, Modifiers, Ui};
use std::time::Instant;
use togle_native_host::Client;
use togle_native_terminal::{
    lend,
    pages::{
        jobs::{
            Cadence, Change, Checks, Plan, PlanKey, PlanState, RunState,
            review::{Reviewed, stale},
            rules::edit_text,
        },
        tasks::{
            Detail, Further, Group, List, Mark, Nothing, PlanPage, PlanPress, PlanRun, Request,
            Review, Row, SourcePage, Tab, TasksAction,
        },
    },
    ui::Symbol,
};
use togle_session::TaskAccount;

/// What someone has open on Scheduled.
#[derive(Default)]
pub(super) struct ScheduledView {
    front: Front,
    selected: Option<PlanKey>,
    /// A narrow window shows the page of the selected one.
    open: bool,
    details: bool,
    /// Removes it, or runs it once, after someone confirms.
    review: Option<Reviewed>,
    /// The new words for what and when.
    edit: Option<(PlanKey, String)>,
    /// How the schedule stood when someone began to change it, and whether
    /// the box has its sentence.
    began: Option<Plan>,
    filled: bool,
    /// Why the new words were not saved, with those words.
    problem: Option<(String, String)>,
    focus_edit: bool,
    /// The new words that went out, until the host answers.
    saving: Option<(PlanKey, String)>,
    /// Words that were not saved after someone had left the box.
    unsaved: Option<(PlanKey, String)>,
    /// Opens the task of this run as soon as it exists.
    follows: Option<(PlanKey, String)>,
    /// Goes back to the list once this one is gone. The flag says it then.
    removes: Option<(PlanKey, bool)>,
}

impl ScheduledView {
    /// The review that is open on the page of this schedule.
    fn reviewed(&self, plan: &Plan) -> Option<&Reviewed> {
        let review = self.review.as_ref();
        review.filter(|review| review.plan.key == plan.key)
    }

    fn saves(&self, key: &PlanKey) -> bool {
        self.saving
            .as_ref()
            .is_some_and(|(saving, _)| saving == key)
    }

    /// The host makes a task of this run now.
    fn makes_task(&self, plan: &Plan, run: &str) -> bool {
        let follows = self.follows.as_ref();
        follows.is_some_and(|(key, follows)| *key == plan.key && follows == run)
    }

    /// The one on the page.
    pub(super) fn chosen(&self, plans: &[Plan]) -> Option<PlanKey> {
        let chosen = plans
            .iter()
            .find(|plan| Some(&plan.key) == self.selected.as_ref());
        chosen
            .or_else(|| plans.first())
            .map(|plan| plan.key.clone())
    }
}

/// One name for a schedule in the list.
fn name(key: &PlanKey) -> String {
    match key {
        PlanKey::Here(id) => format!("here {id}"),
        PlanKey::Paired { pairing, id } => format!("paired {pairing} {id}"),
        PlanKey::Checks { pairing, source } => format!("checks {pairing} {source}"),
    }
}

/// A name for a part of the list that no group of the other tabs has.
fn group_key(state: PlanState) -> String {
    format!("schedules {}", state.name())
}

/// The filter of a search, under which the groups fold on their own.
fn searched(words: &str) -> Option<Id> {
    let words = words.trim();
    (!words.is_empty()).then(|| Id::new(("schedules search", words)))
}

/// The schedules that the search leaves, by their part of the list. Active
/// ones stand by their next run.
fn sorted<'a>(plans: &'a [Plan], words: &str) -> Vec<&'a Plan> {
    let words = words.trim().to_lowercase();
    let holds = |text: &str| text.to_lowercase().contains(&words);
    let mut shown: Vec<_> = plans
        .iter()
        .filter(|plan| {
            words.is_empty()
                || holds(&plan.title)
                || holds(&plan.computer)
                || holds(&plan.account)
                || holds(&plan.timing(false))
        })
        .collect();
    shown.sort_by_key(|plan| {
        let next =
            (plan.state() == PlanState::Active).then(|| (plan.next.clone(), plan.at.clone()));
        (plan.state(), next)
    });
    shown
}

/// The groups that someone closed stay closed. `filter` is the one of a
/// search, which opens them again.
fn list(
    shown: &[&Plan],
    selected: Option<&PlanKey>,
    (folds, further): (&Folds, &Further),
    filter: Option<Id>,
    devices: Option<String>,
) -> List<'static> {
    let searched = filter.is_some();
    let groups = PlanState::ALL.into_iter().filter_map(|state| {
        let plans = shown.iter().filter(|plan| plan.state() == state);
        let plans: Vec<_> = plans.collect();
        let chosen = plans.iter().position(|plan| Some(&plan.key) == selected);
        let key = group_key(state);
        let open = folds.is_open(&key, filter);
        let most = if open { further.rows(&key, chosen) } else { 0 };
        let rows = plans
            .iter()
            .take(most)
            .map(|plan| {
                let timing = plan.timing(true);
                Row {
                    key: name(&plan.key),
                    mark: Mark::Icon(Symbol::Clock),
                    title: plan.title.clone(),
                    state: None,
                    detail: format!("{timing} · {}", plan.computer),
                    time: String::new(),
                    away: 0.,
                }
            })
            .collect();
        (!plans.is_empty()).then(|| Group {
            key,
            name: state.name().into(),
            count: plans.len(),
            open: Some(open),
            rows,
        })
    });
    let none = if searched {
        "No matching schedules"
    } else {
        Tab::Scheduled.empty()
    };
    List {
        tab: Tab::Scheduled,
        managing: false,
        devices,
        search: None,
        limits: false,
        request: None,
        note: None,
        groups: groups.collect(),
        selected: selected.map(name),
        reveal: false,
        none: Some(Nothing {
            words: none.into(),
            clear: searched,
        }),
        links: Vec::new(),
    }
}

fn server(plan: &Plan) -> Symbol {
    if plan.server {
        Symbol::Server
    } else {
        Symbol::Monitor
    }
}

/// The page of a background agent.
fn source(
    plan: &Plan,
    checks: &Checks,
    place: Option<(usize, usize)>,
    view: &ScheduledView,
) -> SourcePage {
    SourcePage {
        key: name(&plan.key),
        device: (server(plan), plan.computer.clone()),
        place,
        title: plan.title.clone(),
        checks: checks.clone(),
        warning: match view.reviewed(plan) {
            Some(review) => review.issue(plan),
            None => plan.access.clone(),
        },
        review: view.reviewed(plan).is_some(),
        waits: false,
    }
}

/// Where Check status of a background agent is.
fn checks_of(plan: &Plan) -> Option<Leads> {
    let checks = plan.checks.as_ref()?;
    let (job, device) = match &plan.key {
        PlanKey::Here(id) => (Some(*id), None),
        PlanKey::Paired { pairing, .. } | PlanKey::Checks { pairing, .. } => {
            (None, Some(pairing.clone()))
        }
    };
    Some(Leads::Checks {
        service: checks.service,
        account: checks.account.clone(),
        job,
        device,
    })
}

/// The page of one schedule.
fn page<'a>(
    plan: &Plan,
    place: Option<(usize, usize)>,
    view: &ScheduledView,
    edit: Option<Request<'a>>,
) -> PlanPage<'a> {
    let repeats = plan.next.is_some();
    let review = view.reviewed(plan).map(|review| {
        let removes = review.change == Change::Remove;
        let stale = review.issue(plan);
        let paired = matches!(plan.key, PlanKey::Paired { .. });
        Review {
            question: if removes {
                "Remove this schedule and its history?".into()
            } else {
                format!("Run once now on {}?", plan.computer)
            },
            words: if removes && paired {
                format!("Future runs stop. {} keeps earlier results.", plan.computer)
            } else if removes {
                "Future runs end on all devices.".into()
            } else {
                "The next scheduled run stays the same.".into()
            },
            stale,
            confirm: if removes {
                "Remove schedule"
            } else {
                "Confirm run"
            },
        }
    });
    // Nothing else starts beside an open question or edit.
    let free = edit.is_none() && review.is_none();
    let runs = plan
        .runs
        .iter()
        .map(|run| {
            let started = match run.scheduled {
                Some(true) => " · Scheduled",
                Some(false) => " · Manual",
                None => "",
            };
            let ready = run.state == RunState::Ready;
            PlanRun {
                key: run.key.clone(),
                state: run.state,
                title: format!("{}{started}", run.state.name()),
                when: format!("{} · {}", run.when, plan.zone),
                summary: run.summary.clone(),
                task: run.task,
                follow_up: (ready && run.task.is_none() && run.follow_up)
                    .then(|| free && plan.access.is_none() && !view.makes_task(plan, &run.key)),
                session: run.session,
            }
        })
        .collect();
    PlanPage {
        key: name(&plan.key),
        device: (server(plan), plan.computer.clone()),
        place,
        title: plan.title.clone(),
        state: plan.state(),
        timing: if repeats {
            plan.timing(false)
        } else {
            String::new()
        },
        warning: plan.access.clone().or_else(|| plan.blocked.clone()),
        turn: (repeats && !plan.named_only())
            .then(|| (plan.active, plan.blocked.is_none() && plan.access.is_none())),
        editable: plan.editable,
        unreached: plan.access.is_some(),
        // Without a tool there is no account that answers to the name.
        account: match plan.tool.is_empty() {
            true => String::new(),
            false => plan.account.clone(),
        },
        edit,
        review,
        open: view.details,
        owner: [&plan.computer, &plan.account, &plan.tool]
            .into_iter()
            .filter(|part| !part.is_empty())
            .cloned()
            .collect::<Vec<_>>()
            .join(" · "),
        folder: plan.folder.clone(),
        instructions: plan.instructions.clone().filter(|_| plan.editable),
        run_now: (repeats && !plan.named_only() && plan.cadence != Cadence::Every30Minutes)
            .then_some(free && plan.runnable),
        runs,
        earlier: plan.earlier,
        reading: plan.reading,
    }
}

impl TaskPanel {
    /// Draws Scheduled from the schedules that the panel of the jobs reports.
    pub(super) fn plans(
        &mut self,
        ui: &mut Ui,
        client: &mut Client,
        around: Around<'_>,
        plans: &[Plan],
    ) -> Asked {
        let view = &mut self.plan_view;
        let words = view.front.find.text().to_owned();
        let shown: Vec<_> = sorted(plans, &words)
            .into_iter()
            .filter(|plan| match &self.device {
                None => true,
                Some(device) => self.jobs.runs_on(plan, device),
            })
            .collect();
        let chosen = shown
            .iter()
            .position(|plan| Some(&plan.key) == view.selected.as_ref());
        let at = chosen.or((!shown.is_empty()).then_some(0));
        let current = at.map(|at| shown[at]);
        let order: Vec<PlanKey> = shown.iter().map(|plan| plan.key.clone()).collect();
        let selected = current.map(|plan| &plan.key);
        let filter = match &self.device {
            None => searched(&words),
            limited => Some(Id::new(("schedules of", limited, &words))),
        };
        let mut devices = Devices {
            chosen: &mut self.device,
            here: &self.here,
            hosts: &self.hosts,
        };
        let folds = (&self.folds, &self.further);
        let list = list(&shown, selected, folds, filter, devices.label());
        let sorted = Id::new(("schedules", words.as_str(), &*devices.chosen));
        let open = view.open && current.is_some();

        let edit_id = Id::new("new words for a schedule");
        // A paired computer says what a schedule is after someone asks.
        if let (Some((key, words)), Some(plan)) = (&mut view.edit, current)
            && *key == plan.key
            && !view.filled
            && plan.instructions.is_some()
        {
            *words = edit_text(plan);
            view.filled = true;
        }
        let edited = view.edit.as_ref();
        let problem = edited.and_then(|(_, words)| {
            let problem = view.problem.as_ref().filter(|(said, _)| said == words);
            let changed = current
                .zip(view.began.as_ref())
                .is_some_and(|(now, before)| stale(before, now));
            if view.saving.is_some() {
                None
            } else if changed {
                Some("This schedule changed. Close this edit and try again.".to_owned())
            } else {
                problem.map(|(_, problem)| problem.clone())
            }
        });
        let editing = edited.is_some_and(|(key, _)| current.is_some_and(|plan| plan.key == *key));
        let saving = editing && current.is_some_and(|plan| view.saves(&plan.key));
        let entered = editing
            && !saving
            && ui.memory(|memory| memory.has_focus(edit_id))
            && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter));
        if std::mem::take(&mut view.focus_edit) {
            ui.memory_mut(|memory| memory.request_focus(edit_id));
        }

        let place = at.map(|at| (at + 1, order.len()));
        let focused = ui.memory(|memory| memory.has_focus(edit_id));
        let draw = |view: &ScheduledView,
                    front: &mut Front,
                    edited: &mut Option<(PlanKey, String)>| {
            let canvas = Canvas::new(ui, front, list, sorted, open, around.geni);
            let detail = match current {
                Some(plan) => {
                    let edited = edited.as_mut().filter(|_| editing);
                    let edit = edited.map(|(_, words)| Request {
                        id: edit_id,
                        words,
                        focused,
                        problem,
                        waits: saving.then_some(SAVING),
                    });
                    match &plan.checks {
                        Some(checks) => Detail::Source(Box::new(source(plan, checks, place, view))),
                        None => Detail::Plan(Box::new(page(plan, place, view, edit))),
                    }
                }
                None => Detail::Empty,
            };
            let actions = canvas.draw(ui, detail);
            front.shown.filter(|ui| devices.menu(ui));
            actions
        };
        let mut actions = lend::part(
            view,
            |view| &mut view.front,
            |view, front| {
                lend::part(
                    view,
                    |view| &mut view.edit,
                    |view, edited| draw(view, front, edited),
                )
            },
        );
        if entered {
            actions.push(TasksAction::Plan(PlanPress::Save));
        }

        let mut asked = Asked::default();
        let current = current.cloned();
        for action in actions {
            match action {
                TasksAction::Search => self.plan_view.front.find.toggle(),
                TasksAction::Clear => {
                    self.plan_view.front.find.close();
                    self.device = None;
                }
                TasksAction::Back => self.plan_view.open = false,
                TasksAction::Fold(key) => self.folds.turn(&key, searched(&words)),
                TasksAction::Further(key) => self.further.ask(key),
                TasksAction::Row(key) => {
                    let row = order.iter().find(|row| name(row) == key);
                    if let Some(row) = row.cloned() {
                        self.choose_plan(row);
                    }
                }
                TasksAction::Step(on) => {
                    let next =
                        at.and_then(|at| order.get(if on { at + 1 } else { at.checked_sub(1)? }));
                    if let Some(next) = next.cloned() {
                        self.choose_plan(next);
                    }
                }
                TasksAction::Plan(PlanPress::Devices) => asked.leads = Some(Leads::Devices),
                TasksAction::Plan(PlanPress::CheckStatus) => {
                    asked.leads = current.as_ref().and_then(checks_of).or(asked.leads);
                }
                TasksAction::Plan(PlanPress::Session(run)) => {
                    let link = current
                        .as_ref()
                        .and_then(|plan| self.jobs.run_session(&plan.key, &run));
                    asked.leads = link.map(Leads::Run).or(asked.leads);
                }
                TasksAction::Plan(press) => {
                    if let Some(plan) = &current {
                        self.press_plan(ui.ctx(), client, plan, press);
                    }
                }
                TasksAction::Filter | TasksAction::RowMenu(_) => {}
                TasksAction::Request(words) => self.ask_schedule(client, &words),
                other => {
                    if self.turn(other, &mut asked) == Some(TasksAction::Brief) {
                        asked.leads = Some(Leads::Ask("Set up a morning briefing".into()));
                    }
                }
            }
            ui.ctx().request_repaint();
        }
        // A quick host has answered already.
        self.settle_plans();
        asked
    }

    /// Schedules what the box over the list asks for.
    fn ask_schedule(&mut self, client: &mut Client, words: &str) {
        let words = words.trim();
        if words.is_empty() || !self.plan_view.front.sends() {
            return;
        }
        let wish = Wish {
            asker: Asker::List,
            words: words.to_owned(),
            details: String::new(),
            account: TaskAccount::Work,
            on: self.device.clone(),
        };
        self.jobs.schedule(client, wish);
    }

    /// What became of the changes that went out from this page.
    pub(super) fn settle_plans(&mut self) {
        if let Some(made) = self.jobs.take_made(Asker::List) {
            let problem = made.result.as_ref().err().map(String::as_str);
            self.plan_view.front.answered(&made.words, problem);
            if let Ok(saved) = made.result {
                self.scheduled_now(saved);
            }
        }
        if let Some(made) = self.jobs.take_made(Asker::Edit) {
            self.edited(made.result.err());
        }
        if let Some(key) = self.jobs.take_removed() {
            self.plan_removed(&key);
        }
    }

    /// Shows the schedule that was made, and says so.
    pub(super) fn scheduled_now(&mut self, saved: Option<PlanKey>) {
        let words = match saved {
            Some(key) => {
                // An answer that took its time takes no edit off the screen.
                if self.plan_view.edit.is_none() {
                    // The new one shows, whatever the list was limited to.
                    self.device = None;
                    self.plan_view.front.find.close();
                    self.choose_plan(key);
                }
                "Scheduled with Geni"
            }
            None => "Sent to its computer",
        };
        self.message = Some(Message::new(words, None));
    }

    /// The host took the new words of a schedule, or says why it did not.
    fn edited(&mut self, problem: Option<String>) {
        let view = &mut self.plan_view;
        let Some((key, words)) = view.saving.take() else {
            return;
        };
        let open = view.edit.as_ref().filter(|(open, _)| *open == key);
        let typed = open.map(|(_, typed)| typed.clone());
        match (problem, typed) {
            (None, typed) => {
                match typed {
                    Some(typed) if typed != words => {
                        // What someone typed since then changes the new one.
                        let mut plans = self.jobs.plans().into_iter();
                        view.began = plans.find(|plan| plan.key == key);
                    }
                    Some(_) => view.edit = None,
                    None => {}
                }
                self.message = Some(Message::new("Schedule updated", None));
            }
            (Some(problem), Some(typed)) => view.problem = Some((typed, problem)),
            (Some(problem), None) => {
                view.unsaved = Some((key, words));
                self.error = Some(problem);
            }
        }
    }

    /// Goes back to the list from the page of a schedule that is gone.
    fn plan_removed(&mut self, key: &PlanKey) {
        let view = &mut self.plan_view;
        let Some((_, says)) = view.removes.take_if(|(removed, _)| removed == key) else {
            return;
        };
        if view.selected.as_ref().is_none_or(|chosen| chosen == key) {
            view.open = false;
        }
        if says {
            self.message = Some(Message::new("Schedule removed", None));
        }
    }

    pub(super) fn choose_plan(&mut self, key: PlanKey) {
        let view = &mut self.plan_view;
        view.open = true;
        if view.selected.as_ref() != Some(&key) {
            view.selected = Some(key);
            view.details = false;
            view.review = None;
            view.edit = None;
        }
    }

    fn press_plan(&mut self, ctx: &Context, client: &mut Client, plan: &Plan, press: PlanPress) {
        let key = plan.key.clone();
        let view = &mut self.plan_view;
        match press {
            PlanPress::Turn => {
                let turn = if plan.active {
                    Change::Pause
                } else {
                    Change::Resume
                };
                self.change_plan(ctx, client, &key, turn);
            }
            PlanPress::Edit if view.saves(&key) => self.error = Some(WAIT.into()),
            PlanPress::Edit => {
                view.review = None;
                view.problem = None;
                view.began = Some(plan.clone());
                view.filled = plan.instructions.is_some();
                let unsaved = view.unsaved.take_if(|(of, _)| *of == key);
                let words = match unsaved {
                    Some((_, words)) => words,
                    None if view.filled => edit_text(plan),
                    None => String::new(),
                };
                view.edit = Some((key.clone(), words));
                view.focus_edit = true;
                self.jobs.prepare(&key);
            }
            PlanPress::Remove | PlanPress::RunNow => {
                view.review = Some(Reviewed {
                    plan: plan.clone(),
                    change: match press {
                        PlanPress::Remove => Change::Remove,
                        _ => Change::Run,
                    },
                    at: Instant::now(),
                });
            }
            PlanPress::Cancel => {
                view.review = None;
                view.edit = None;
            }
            PlanPress::Confirm => {
                let review = view.review.take_if(|review| review.issue(plan).is_none());
                if let Some(Reviewed { change, .. }) = review {
                    let removes = change == Change::Remove;
                    // The design says nothing when checks end.
                    let says = plan.checks.is_none();
                    let sent = self.change_plan(ctx, client, &key, change);
                    if sent && removes {
                        self.plan_view.removes = Some((key.clone(), says));
                        // A paired computer has its own list to say it in.
                        if !matches!(key, PlanKey::Here(_)) {
                            self.plan_removed(&key);
                        }
                    }
                }
            }
            PlanPress::Save => {
                let changed = view
                    .began
                    .as_ref()
                    .is_some_and(|before| stale(before, plan));
                let typed = view.edit.as_ref().map(|(_, words)| words.clone());
                let typed = typed.filter(|words| !words.trim().is_empty());
                let Some(typed) = typed.filter(|_| !changed && view.saving.is_none()) else {
                    return;
                };
                let done = self
                    .jobs
                    .change(client, &key, Change::Edit(typed.trim().to_owned()));
                ctx.request_repaint();
                match done {
                    // The box stays until this computer has the new words.
                    Ok(()) if matches!(key, PlanKey::Here(_)) => {
                        self.plan_view.saving = Some((key, typed));
                    }
                    Ok(()) => {
                        self.plan_view.edit = None;
                        self.message = Some(Message::new("Sent to its computer", None));
                    }
                    Err(problem) => self.plan_view.problem = Some((typed, problem)),
                }
            }
            PlanPress::Details => view.details = !view.details,
            PlanPress::OpenTask(task) => self.show_in_all(task),
            PlanPress::FollowUp(run) => {
                let change = Change::FollowUp(run.clone());
                if self.change_plan(ctx, client, &key, change) {
                    self.plan_view.follows = Some((key, run));
                }
            }
            PlanPress::Earlier => {
                if let Err(problem) = self.jobs.show_earlier(client, &key) {
                    self.error = Some(problem);
                }
            }
            PlanPress::Session(_) | PlanPress::Devices | PlanPress::CheckStatus => {}
        }
    }

    /// Whether the change went out. Says why it did not.
    fn change_plan(
        &mut self,
        ctx: &Context,
        client: &mut Client,
        key: &PlanKey,
        change: Change,
    ) -> bool {
        let done = self.jobs.change(client, key, change);
        ctx.request_repaint();
        match done {
            Ok(()) => true,
            Err(error) => {
                self.error = Some(error);
                false
            }
        }
    }

    /// Goes to the task of a report as soon as the schedule names it.
    pub(super) fn follow_report(&mut self, plans: &[Plan]) {
        let Some((key, run)) = &self.plan_view.follows else {
            return;
        };
        let task = plans
            .iter()
            .filter(|plan| plan.key == *key)
            .flat_map(|plan| &plan.runs)
            .find_map(|row| (row.key == *run).then_some(row.task).flatten());
        let waits = self.jobs.makes_task(run);
        let mut chosen = self.plan_view.selected.iter();
        let stays = chosen.all(|chosen| chosen == key);
        match task {
            Some(task) => {
                self.plan_view.follows = None;
                self.message = Some(Message::new("Added to All as a to-do", None));
                // Someone who went on to another schedule stays there.
                if stays {
                    self.open_task(task);
                }
            }
            None if waits => {}
            None => self.plan_view.follows = None,
        }
    }

    /// Shows one task in All.
    pub(super) fn show_in_all(&mut self, task: u64) {
        self.tab = TaskTab::All;
        self.refreshed = None;
        self.select(Some(TaskTarget::Local(task)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use togle_native_terminal::pages::jobs::Run;

    fn plan(id: u64, title: &str, next: Option<&str>, active: bool) -> Plan {
        Plan {
            key: PlanKey::Here(id),
            title: title.into(),
            computer: "My computer".into(),
            server: false,
            account: "Work".into(),
            tool: "Codex".into(),
            folder: String::new(),
            instructions: Some("private words".into()),
            cadence: Cadence::Weekly,
            at: "09:00".into(),
            zone: "CET".into(),
            next: next.map(str::to_owned),
            active,
            access: None,
            blocked: None,
            editable: false,
            runnable: true,
            runs: Vec::new(),
            earlier: false,
            reading: false,
            checks: None,
        }
    }

    #[test]
    fn the_parts_of_the_list_stand_in_order_and_active_ones_by_their_next_run() {
        let plans = [
            plan(1, "done", None, true),
            plan(2, "paused", Some("2026-09-20"), false),
            plan(3, "later", Some("2026-09-30"), true),
            plan(4, "sooner", Some("2026-09-18"), true),
        ];
        let names: Vec<_> = sorted(&plans, "")
            .iter()
            .map(|plan| plan.title.as_str())
            .collect();
        assert_eq!(names, ["sooner", "later", "paused", "done"]);
        let found = sorted(&plans, "  SOON ");
        assert_eq!(found.len(), 1);
        let mut folds = Folds::default();
        folds.turn(&group_key(PlanState::Paused), None);
        let further = Further::default();
        let list = list(&sorted(&plans, ""), None, (&folds, &further), None, None);
        let open: Vec<_> = list.groups.iter().map(|group| group.open).collect();
        assert_eq!(open, [Some(true), Some(false), Some(true)]);
        let parts: Vec<_> = list
            .groups
            .iter()
            .map(|group| group.name.as_str())
            .collect();
        assert_eq!(parts, ["Active", "Paused", "Completed"]);
    }

    #[test]
    fn only_a_ready_report_without_a_task_offers_a_follow_up() {
        let run = |key: &str, state, task, follow_up| Run {
            key: key.into(),
            state,
            scheduled: Some(true),
            when: "2026-09-11 16:30".into(),
            summary: String::new(),
            task,
            follow_up,
            session: false,
        };
        let mut plan = plan(1, "report", Some("2026-09-18"), true);
        plan.runs = vec![
            run("skipped", RunState::Skipped, None, true),
            run("ready", RunState::Ready, None, true),
            run("taken", RunState::Ready, Some(4), true),
            run("old", RunState::Ready, None, false),
        ];
        let view = ScheduledView::default();
        let page = page(&plan, None, &view, None);
        let offered: Vec<_> = page.runs.iter().map(|run| run.follow_up).collect();
        assert_eq!(offered, [None, Some(true), None, None]);
        assert_eq!(page.runs[2].task, Some(4));
        // Its own instructions show only to someone who may edit it.
        assert_eq!(page.instructions, None);
    }
}
