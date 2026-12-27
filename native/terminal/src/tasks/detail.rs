//! The page of a task: its bar and its heading, the conversation with its
//! agent or the terminal, and what else someone can do with it.
use super::{
    About, AgentScreen, AgentTarget, Around, Asked, Canvas, Command, HERE, Leads, SessionSources,
    SharedTask, Shows, Task, TaskLink, TaskPanel, TaskStatus, TaskTarget, Visit, agent_of,
    chats::TaskChat, dialogs::Question, feed, leads_of, linked_agent, project_tag, review,
    task_time, toggle_completion, visible_notes, wall_millis,
};
use crate::devices::{PairedSelection, PairedSessions};
use eframe::egui::{Id, Ui, UiBuilder};
use std::{
    cell::Cell,
    time::{Duration, Instant},
};
use togle_native_host::Client;
use togle_native_terminal::{
    lend,
    pages::{
        computers::Place,
        jobs::{Plan, PlanKey},
        tasks::{self as page, Bar, Conversation, Decision, Detail, Foot, TasksAction},
    },
    ui::{
        self as components, AgentMark, MenuItem, MessageAction, ReplyBox, Symbol, TalkKey,
        menu_divider, menu_heading,
        typing::{Takes, press_talk, takes, talk},
        updated_age,
    },
    view,
};
use togle_session::{Session, plans::KEEPS};

/// How long the page waits before it looks for a terminal again.
const AGAIN: Duration = Duration::from_secs(2);

/// What the page of a task is drawn with, besides the task itself.
pub(super) struct Stage<'a, 's> {
    pub client: &'a mut Client,
    pub around: Around<'a>,
    pub sources: &'a mut SessionSources<'s>,
    pub screen: &'a mut dyn AgentScreen,
    /// Its place in the list, and how many there are.
    pub place: Option<(usize, usize)>,
}

/// What someone chose in a menu of a task.
pub(super) enum Choice {
    Agent(AgentTarget),
    Command(Command),
    /// Marks it as done, or opens it again.
    Decide,
    Edit,
    Remove,
    /// Shows the terminal in the place of the conversation, or the other way
    /// round.
    Face(bool),
    /// Another agent of the task.
    Session(u64),
}

/// How the notes of a task from a meeting begin, as the host writes them.
const MEETING_NOTE: &str = "Meeting follow-up: ";

/// The icon and the words of a link.
fn link_words(link: &TaskLink) -> (Symbol, String) {
    let (symbol, words) = match link {
        TaskLink::Terminal(_) => (Symbol::Terminal, "Open terminal"),
        TaskLink::Schedule(_) => (Symbol::Clock, "View schedule"),
        TaskLink::Letter(_) => (Symbol::Link, "Source"),
        TaskLink::Goal(_) => (Symbol::Branch, "View plan"),
        TaskLink::Meeting(_) => (Symbol::Calendar2, "Meeting"),
    };
    (symbol, words.to_owned())
}

/// Goes where the button at the end of the bar leads, when it leads anywhere.
fn follow_bar(actions: &mut Vec<TasksAction>, asked: &mut Asked, to: Option<Leads>) {
    let Some(to) = to else { return };
    let before = actions.len();
    actions.retain(|action| *action != TasksAction::Agent);
    if actions.len() < before {
        asked.leads = Some(to);
    }
}

/// When something last happened, after "Updated".
fn updated(at: u64, note: Option<&str>) -> String {
    let age = updated_age(at, wall_millis());
    let parts = [Some(age.as_str()), note].into_iter().flatten();
    let parts: Vec<_> = parts.filter(|part| !part.is_empty()).collect();
    parts.join(" · ")
}

/// The program and the account of an agent on a paired computer, from the name
/// that the other pages show.
fn paired_agent(caption: &str) -> (Option<AgentMark>, String) {
    let (program, account) = caption.split_once(" · ").unwrap_or((caption, caption));
    (AgentMark::reported(program), account.to_owned())
}

/// The page of a task without its conversation.
fn head(task: &TaskTarget, title: &str, status: TaskStatus, bar: Bar) -> page::Task<'static> {
    let key = task.name();
    let (state, words) = feed::stands(status);
    page::Task {
        phase: view::phase(&key),
        key,
        bar: Bar { more: true, ..bar },
        title: title.to_owned(),
        text: String::new(),
        state,
        words: words.to_owned(),
        age: String::new(),
        links: Vec::new(),
        turns: Vec::new(),
        choices: Default::default(),
        progress: None,
        warning: None,
        decision: None,
        foot: None,
        screen: None,
        stick: true,
        away: false,
        jump: None,
    }
}

/// What the button at the end does. An agent that works has to finish first.
fn decision(status: TaskStatus, can: bool) -> Option<(Decision, bool)> {
    match status {
        TaskStatus::Working => None,
        TaskStatus::Resolved => Some((Decision::Reopen, can)),
        _ => Some((Decision::Done, can)),
    }
}

/// While a plan leads the task, its button waits and the page says why.
fn plan_first(head: &mut page::Task<'_>, planned: bool) {
    if planned && let Some((_, can)) = &mut head.decision {
        *can = false;
        head.warning = Some(KEEPS.into());
    }
}

/// Puts the conversation on the page of its task.
fn talks<'a>(head: page::Task<'static>, talk: Conversation<'a>) -> page::Task<'a> {
    let head: page::Task<'a> = head;
    page::Task {
        text: talk.text,
        turns: talk.turns,
        choices: talk.choices,
        // Next to the button that ends the task nothing says that it works.
        progress: talk.progress.filter(|_| head.decision.is_none()),
        warning: head.warning.or(talk.warning),
        foot: talk.foot,
        ..head
    }
}

/// Draws the page with the terminal of its agent in the place of everything
/// below the bar.
fn on_screen(
    ui: &mut Ui,
    stage: &mut Stage<'_, '_>,
    canvas: Canvas<'_>,
    task: page::Task<'static>,
    visit: &Visit<'_>,
) -> (Vec<TasksAction>, Shows) {
    let shows = Cell::new(Shows::Nothing);
    let mut task: page::Task<'_> = task;
    let Stage {
        client,
        sources,
        screen,
        ..
    } = stage;
    task.bar.more = true;
    task.screen = Some(Box::new(|ui: &mut Ui| {
        let builder = UiBuilder::new()
            .id_salt("task-terminal")
            .max_rect(ui.max_rect() - components::PANE_MARGIN);
        let mut place = ui.new_child(builder);
        place.reset_style();
        shows.set(screen.show(&mut place, client, sources.paired, visit));
    }));
    let actions = canvas.draw(ui, Detail::Task(Box::new(task)));
    (actions, shows.get())
}

impl TaskPanel {
    /// The list of all tasks with the page of one of them.
    pub(super) fn all(
        &mut self,
        ui: &mut Ui,
        client: &mut Client,
        around: Around<'_>,
        sources: &mut SessionSources<'_>,
        screen: &mut dyn AgentScreen,
    ) -> Asked {
        let sessions = sources.local;
        let order = self.order(sessions);
        let current = self.current(&order);
        let list = self.list(sessions, current.as_ref());
        let sorted = self.sorted();
        let open = self.review_on_narrow && current.is_some();
        let pager = current
            .as_ref()
            .and_then(|task| review::Pager::locate(&order, task));
        let mut stage = Stage {
            client,
            around,
            sources,
            screen,
            place: pager.as_ref().map(review::Pager::shown),
        };
        let mut asked = Asked::default();
        let actions = lend::part(
            self,
            |panel| &mut panel.front,
            |panel, front| {
                let canvas = Canvas::new(ui, front, list, sorted, open, around.geni);
                let shown = current.as_ref().filter(|_| canvas.shows_entry());
                match shown {
                    Some(task @ TaskTarget::Local(id)) => {
                        panel.local(ui, &mut stage, canvas, (task, *id), &mut asked)
                    }
                    Some(task @ TaskTarget::Shared(..)) => {
                        panel.shared(ui, &mut stage, canvas, task, &mut asked)
                    }
                    None => canvas.draw(ui, Detail::Empty),
                }
            },
        );

        for action in actions {
            let action = self.turn(action, &mut asked);
            let Some(action) = action.and_then(|action| self.on_list(action)) else {
                continue;
            };
            let next = match action {
                TasksAction::Back => {
                    self.review_on_narrow = false;
                    None
                }
                TasksAction::Step(true) => pager.as_ref().and_then(|pager| pager.next.clone()),
                TasksAction::Step(false) => pager.as_ref().and_then(|pager| pager.previous.clone()),
                TasksAction::Decide => {
                    if let Some(task) = &current {
                        self.choose(&mut stage, task, Choice::Decide, &mut asked);
                    }
                    None
                }
                TasksAction::Link(index) => {
                    self.follow_link(index, &mut asked);
                    None
                }
                _ => None,
            };
            if next.is_some() {
                self.select(next);
            }
            ui.ctx().request_repaint();
        }
        self.menus(&mut stage, current.as_ref(), &mut asked);
        asked
    }

    /// The menus that the controls of this frame opened.
    fn menus(
        &mut self,
        stage: &mut Stage<'_, '_>,
        current: Option<&TaskTarget>,
        asked: &mut Asked,
    ) {
        lend::part(
            self,
            |panel| &mut panel.front.shown,
            |panel, shown| {
                shown.filter(|ui| panel.filters(ui, stage.sources.local));
                let named = shown.row().and_then(|key| panel.called(key));
                if let Some(task) = named {
                    let choice = shown.row_menu(|ui| panel.tools(ui, stage.sources, &task, false));
                    if let Some(choice) = choice.flatten() {
                        panel.choose(stage, &task, choice, asked);
                    }
                }
                let Some(task) = current else {
                    return;
                };
                let choice = shown.more(|ui| panel.tools(ui, stage.sources, task, true));
                if let Some(choice) = choice.flatten() {
                    panel.choose(stage, task, choice, asked);
                }
                if let TaskTarget::Shared(device, id) = task {
                    let can = panel.paired.can(device, *id, stage.sources.paired);
                    let agents = can.map(|can| can.agents).unwrap_or_default();
                    if agents.len() > 1 {
                        let key = shown.agents(|ui| agent_menu(ui, &agents)).flatten();
                        if let Some(key) = key {
                            let to = PairedSelection::of(device.clone(), key);
                            asked.leads = Some(Leads::Agent(AgentTarget::Shared(to)));
                        }
                    }
                }
            },
        );
    }

    /// Does what someone chose for a task.
    fn choose(
        &mut self,
        stage: &mut Stage<'_, '_>,
        task: &TaskTarget,
        choice: Choice,
        asked: &mut Asked,
    ) {
        let saved = match task {
            TaskTarget::Local(id) => self.tasks.iter().find(|task| task.id == *id).cloned(),
            TaskTarget::Shared(..) => None,
        };
        match (choice, task) {
            (Choice::Agent(agent), _) => asked.leads = Some(Leads::Agent(agent)),
            (Choice::Command(command), _) => asked.command = Some(command),
            (Choice::Decide, TaskTarget::Shared(device, id)) => {
                self.paired.toggle(stage.client, device, *id);
            }
            (Choice::Decide, _) => asked.command = saved.map(toggle_completion),
            (Choice::Edit, TaskTarget::Shared(device, id)) => {
                self.paired.begin_rename(device, *id);
                self.asks = Some(Question::rename(device, *id));
            }
            (Choice::Edit, _) => {
                self.draft = saved.map(|task| self.edits.remove(&task.id).unwrap_or(task));
            }
            (Choice::Remove, _) => self.asks = saved.map(Question::remove),
            (Choice::Face(terminal), _) => self.turn_face(task.clone(), terminal),
            (Choice::Session(session), _) => {
                self.selected_session = Some(session);
                self.chosen = true;
            }
        }
    }

    /// Whether the terminal of a task was missing a moment ago.
    fn lacks_screen(&self, task: &TaskTarget) -> bool {
        let missing = self.no_screen.as_ref();
        missing.is_some_and(|(of, since)| of == task && since.elapsed() < AGAIN)
    }

    /// Draws the page with the terminal of its agent. The page has to show
    /// something else when that returns nothing.
    #[allow(clippy::too_many_arguments)]
    fn terminal(
        &mut self,
        ui: &mut Ui,
        stage: &mut Stage<'_, '_>,
        canvas: Canvas<'_>,
        head: page::Task<'static>,
        task: &TaskTarget,
        agent: &AgentTarget,
        done: bool,
    ) -> Vec<TasksAction> {
        let visit = Visit {
            agent,
            chosen: self.chosen && self.selected.as_ref() == Some(task),
            opens: self.opens_agent(task, done),
        };
        let (actions, shows) = on_screen(ui, stage, canvas, head, &visit);
        match shows {
            Shows::Terminal => self.chosen = false,
            Shows::Read => self.turn_face(task.clone(), false),
            Shows::Nothing => {
                self.no_screen = Some((task.clone(), Instant::now()));
                ui.ctx().request_discard("the agent has no terminal");
                ui.ctx().request_repaint_after(AGAIN);
            }
        }
        actions
    }

    /// The page of a task on this computer.
    fn local(
        &mut self,
        ui: &mut Ui,
        stage: &mut Stage<'_, '_>,
        canvas: Canvas<'_>,
        (target, id): (&TaskTarget, u64),
        asked: &mut Asked,
    ) -> Vec<TasksAction> {
        let Some(task) = self.tasks.iter().find(|task| task.id == id).cloned() else {
            return canvas.draw(ui, Detail::Empty);
        };
        let sessions = stage.sources.local;
        let linked = self.linked_session(&task, sessions);
        let chosen = self.selected.as_ref() == Some(target);
        if chosen {
            self.selected_session = linked;
        }
        let session = linked.and_then(|id| linked_agent(id, sessions));
        let status = self.status(target, sessions).unwrap_or(TaskStatus::Open);
        let starts = !task.done && task.sessions.is_empty() && !stage.around.profiles.is_empty();
        let leads = session.map_or_else(Vec::new, |session| {
            leads_of(&self.led, &Place::Local(session.id))
        });
        let geni = self.geni_of(target, leads);
        let bar = Bar {
            device: (Symbol::Monitor, self.here.clone()),
            // Without an agent the bar says whose task it is.
            agent: session.map_or_else(
                || {
                    let account = self.accounts.then(|| task.account.label().to_owned());
                    (None, account.unwrap_or_default())
                },
                |session| agent_of(session, stage.around.profiles),
            ),
            dot: false,
            place: stage.place,
            open: match session {
                _ if geni.is_some() => Some("Open Geni".into()),
                Some(_) => Some("Open agent".into()),
                None => starts.then(|| "Add agent".into()),
            },
            more: false,
        };
        let mut head = head(target, &task.title, status, bar);
        let stamp = self.status_stamps.get(&task.id);
        head.age = updated(task_time(&task, stamp), None);
        let busy = self.draft.is_some() || self.open_assignment.is_some();
        head.decision = decision(status, !busy);
        plan_first(&mut head, self.planned(target));
        let mut links = Vec::from_iter(self.plan_link(target, geni.as_ref()));
        if let Some(session) = session.filter(|_| geni.is_some()) {
            let agent = AgentTarget::Local(session.id);
            links.push(TaskLink::Terminal(agent));
        }
        links.extend(self.schedule_of(task.id).map(TaskLink::Schedule));
        links.extend(self.letters.get(&task.id).cloned().map(TaskLink::Letter));
        let meeting = task.notes.strip_prefix(MEETING_NOTE);
        let meeting = meeting.and_then(|rest| rest.lines().next());
        links.extend(meeting.map(|title| TaskLink::Meeting(title.trim().to_owned())));
        head.links = links.iter().map(link_words).collect();
        self.links = links;
        let Some(session) = session else {
            head.text = visible_notes(&task).trim().to_owned();
            let mut actions = self.unassigned(ui, canvas, head, &task, starts);
            follow_bar(&mut actions, asked, geni);
            return actions;
        };

        let agent = AgentTarget::Local(session.id);
        // A scheduled run has no terminal, only what it said.
        let types = session.background_job.is_none();
        let rests = task.done && !session.opens_terminal();
        let terminal = !session.has_chat() || self.shows_terminal(target, rests);
        // The page above can have the same terminal.
        let covered = view::covered(ui.ctx());
        let mut actions = if types && terminal && !covered && !self.lacks_screen(target) {
            self.terminal(ui, stage, canvas, head, target, &agent, task.done)
        } else {
            let about = About {
                notes: visible_notes(&task),
                first: opened(project_tag(session), &self.here),
                done: task.done,
                small: canvas.room.detail() <= 545.,
                focus: chosen && self.chosen && !covered,
            };
            let chat = self.chats.take(session);
            let (answered, opens) = lend::taken(
                self,
                chat,
                |tasks, TaskChat { panel, sent, .. }| {
                    panel.refresh(ui.ctx(), stage.client, session);
                    let answered = lend::part(
                        tasks,
                        |tasks| &mut tasks.reading,
                        |_, reading| {
                            panel.on_page(ui, stage.client, session, about, sent, |ui, talk| {
                                reading.draw(ui, canvas, talks(head, talk))
                            })
                        },
                    );
                    // The conversation stays here when the agent runs again.
                    panel.take_resumed_cli();
                    let opens = panel.take_open_terminal() || answered.terminal;
                    (answered, opens)
                },
                |tasks, chat| tasks.chats.keep(chat),
            );
            self.in_sight = Some(session.id);
            self.answered(target, answered.sent, chosen && answered.focused);
            if opens {
                asked.leads = Some(Leads::Agent(AgentTarget::Local(session.id)));
            }
            answered.actions
        };
        let to = geni.unwrap_or(Leads::Agent(AgentTarget::Local(session.id)));
        follow_bar(&mut actions, asked, Some(to));
        actions
    }

    /// The schedule whose report became this task.
    fn schedule_of(&self, task: u64) -> Option<PlanKey> {
        let plans = self.jobs.plans();
        let made = |plan: &Plan| plan.runs.iter().any(|run| run.task == Some(task));
        plans
            .iter()
            .find(|plan| made(plan))
            .map(|plan| plan.key.clone())
    }

    /// What the page remembers after someone used the conversation.
    fn answered(&mut self, task: &TaskTarget, sent: bool, focused: bool) {
        if sent {
            self.expects = Some((task.clone(), Instant::now()));
            self.reading.end();
        }
        if focused {
            self.chosen = false;
        }
    }

    /// The page of a task without an agent. What someone writes there goes to
    /// the first one.
    fn unassigned(
        &mut self,
        ui: &mut Ui,
        canvas: Canvas<'_>,
        mut head: page::Task<'static>,
        task: &Task,
        starts: bool,
    ) -> Vec<TasksAction> {
        if !task.sessions.is_empty() {
            head.warning = Some("This session is unavailable. Your task is still here.".into());
        }
        if !starts {
            return lend::part(
                self,
                |panel| &mut panel.reading,
                |_, reading| reading.draw(ui, canvas, head),
            );
        }
        let words = self.instructions.remove(&task.id).unwrap_or_default();
        lend::taken(
            self,
            words,
            |panel, words| panel.instruct(ui, canvas, head, task, words),
            |panel, words| {
                if !words.is_empty() {
                    panel.instructions.insert(task.id, words);
                }
            },
        )
    }

    /// Draws that page with a box for the first agent. `words` stands there.
    fn instruct(
        &mut self,
        ui: &mut Ui,
        canvas: Canvas<'_>,
        head: page::Task<'static>,
        task: &Task,
        words: &mut String,
    ) -> Vec<TasksAction> {
        let ctx = ui.ctx().clone();
        let field = instructions(task.id);
        if self.chosen && self.selected == Some(TaskTarget::Local(task.id)) {
            self.chosen = false;
            ctx.memory_mut(|memory| memory.request_focus(field));
        }
        let voice = talk(&ctx);
        let rules = ReplyBox {
            agent: "the agent",
            can_attach: false,
            attached: false,
            can_send: true,
            waits: false,
            turn: None,
            task: true,
            talk: voice.as_ref().map(TalkKey::from),
        };
        let hint = "Give instructions to an agent…";
        let (actions, means) = lend::part(
            self,
            |panel| &mut panel.reading,
            |_, reading| {
                let (reply, means, problem) = page::reply(ui, field, hint, rules, words);
                takes(&ctx, field, Takes::Words);
                let mut page: page::Task<'_> = head;
                page.foot = Some(Foot {
                    above: None,
                    reply: Some(reply),
                    problem,
                });
                (reading.draw(ui, canvas, page), means)
            },
        );
        let written = means.of(&actions);
        let sends = written == Some(MessageAction::Send) && !words.trim().is_empty();
        if written == Some(MessageAction::Talk) {
            press_talk(&ctx, field);
        }
        let asks = actions.contains(&TasksAction::Agent);
        if sends || asks {
            self.start(task, words.trim());
        }
        actions
    }

    /// Opens the dialog that starts an agent for a task.
    fn start(&mut self, task: &Task, words: &str) {
        let assignment = self.assignments.entry(task.id);
        let assignment =
            assignment.or_insert_with(|| crate::quick_task::TaskAssignment::new(task.clone()));
        assignment.refresh_review(task.clone());
        if !words.is_empty() {
            assignment.ask(words);
        }
        self.open_assignment = Some(task.id);
    }

    /// The page of a task on a paired computer.
    fn shared(
        &mut self,
        ui: &mut Ui,
        stage: &mut Stage<'_, '_>,
        canvas: Canvas<'_>,
        target: &TaskTarget,
        asked: &mut Asked,
    ) -> Vec<TasksAction> {
        let mut rows = self.shared.iter();
        let Some(task) = rows.find(|row| row.key() == *target).cloned() else {
            return canvas.draw(ui, Detail::Empty);
        };
        let device = task.host.as_str();
        let paired: &PairedSessions = stage.sources.paired;
        let can = self.paired.can(device, task.id, paired);
        let status = task.activity.status;
        let done = status == TaskStatus::Resolved;
        let session = task.agent.as_ref().map(|(session, _)| session.to_string());
        let several = can.as_ref().is_some_and(|can| can.agents.len() > 1);
        let opens = match &session {
            Some(key) => paired.can_open(device, key),
            None => several,
        };
        let place = if task.server {
            Symbol::Server
        } else {
            Symbol::Monitor
        };
        let leads = session.as_ref().map_or_else(Vec::new, |key| {
            let place = Place::Paired {
                device: device.to_owned(),
                key: key.clone(),
            };
            leads_of(&self.led, &place)
        });
        let geni = self.geni_of(target, leads);
        let bar = Bar {
            device: (place, task.name.clone()),
            agent: match &task.agent {
                Some((_, caption)) => paired_agent(caption),
                None => (None, String::new()),
            },
            dot: false,
            place: stage.place,
            open: match &geni {
                Some(_) => Some("Open Geni".into()),
                None => opens.then(|| "Open agent".into()),
            },
            more: false,
        };
        let mut head = head(target, &task.title, status, bar);
        let note = match &can {
            None => Some("Refreshing…"),
            Some(can) if can.saves => Some("Saving changes…"),
            Some(can) if can.reads => Some("Read only"),
            Some(_) => None,
        };
        head.age = updated(task.activity.updated_at, note);
        head.decision = decision(status, can.as_ref().is_some_and(|can| can.mark));
        plan_first(&mut head, self.planned(target));
        if can.is_none() && session.is_some() {
            head.warning = Some(offline(&task));
        }
        self.links = Vec::from_iter(self.plan_link(target, geni.as_ref()));
        if let Some(key) = session.as_ref().filter(|_| geni.is_some()) {
            let to = PairedSelection::of(device.to_owned(), key.clone());
            self.links.push(TaskLink::Terminal(AgentTarget::Shared(to)));
        }
        head.links = self.links.iter().map(link_words).collect();
        let Some(key) = session else {
            let mut actions = lend::part(
                self,
                |panel| &mut panel.reading,
                |_, reading| reading.draw(ui, canvas, head),
            );
            follow_bar(&mut actions, asked, geni);
            return actions;
        };

        let agent = AgentTarget::Shared(PairedSelection::of(device.to_owned(), key.clone()));
        let rests = done && !paired.runs(device, &key);
        let covered = view::covered(ui.ctx());
        let terminal = self.shows_terminal(target, rests) && !covered;
        let mut actions = if terminal && !self.lacks_screen(target) {
            self.terminal(ui, stage, canvas, head, target, &agent, done)
        } else {
            let chosen = self.selected.as_ref() == Some(target);
            let about = About {
                notes: "",
                first: opened(task.activity.project.clone(), &task.name),
                done,
                small: canvas.room.detail() <= 545.,
                focus: chosen && self.chosen && !covered,
            };
            let of = (device, key.as_str());
            let paired = &mut *stage.sources.paired;
            let answered = lend::part(
                self,
                |panel| &mut panel.reading,
                |_, reading| {
                    paired.on_page(ui, stage.client, of, about, |ui, talk| {
                        reading.draw(ui, canvas, talks(head, talk))
                    })
                },
            );
            self.answered(target, answered.sent, chosen && answered.focused);
            if answered.terminal {
                let to = PairedSelection::of(device.to_owned(), key.clone());
                asked.leads = Some(Leads::Agent(AgentTarget::Shared(to)));
            }
            answered.actions
        };
        let to = geni.unwrap_or(Leads::Agent(agent));
        follow_bar(&mut actions, asked, Some(to));
        actions
    }

    /// What someone can do with a task. The page of a task has what its row
    /// has not: the other face and the sessions.
    fn tools(
        &mut self,
        ui: &mut Ui,
        sources: &SessionSources<'_>,
        task: &TaskTarget,
        page: bool,
    ) -> Option<Choice> {
        let mut choice = None;
        let sessions = sources.local;
        let status = self.status(task, sessions)?;
        let done = status == TaskStatus::Resolved;
        let decide = if done { "Reopen task" } else { "Mark as done" };
        let free = status != TaskStatus::Working && !self.planned(task);
        match task {
            TaskTarget::Local(id) => {
                let saved = self.tasks.iter().find(|task| task.id == *id)?.clone();
                let linked = self.linked_session(&saved, sessions);
                let session = linked.and_then(|id| linked_agent(id, sessions));
                if !page {
                    if let Some(session) = session
                        && MenuItem::new("Open agent").show(ui, true)
                    {
                        choice = Some(Choice::Agent(AgentTarget::Local(session.id)));
                    }
                    if MenuItem::new(decide).show(ui, free) {
                        choice = Some(Choice::Decide);
                    }
                }
                if MenuItem::new("Edit task").show(ui, true) {
                    choice = Some(Choice::Edit);
                }
                if let Some(session) = session.filter(|_| page)
                    && session.background_job.is_none()
                    && session.has_chat()
                {
                    let rests = done && !session.opens_terminal();
                    choice = self.face(ui, task, rests).or(choice);
                }
                if page {
                    choice = links(ui, &saved, linked, sources).or(choice);
                }
                if self.removable {
                    menu_divider(ui);
                    if MenuItem::new("Remove task").danger().show(ui, true) {
                        choice = Some(Choice::Remove);
                    }
                }
            }
            TaskTarget::Shared(device, id) => {
                let can = self.paired.can(device, *id, sources.paired);
                let can = can.unwrap_or_default();
                if !page && MenuItem::new(decide).show(ui, can.mark && free) {
                    choice = Some(Choice::Decide);
                }
                if MenuItem::new("Rename task").show(ui, can.rename) {
                    choice = Some(Choice::Edit);
                }
                let row = self.shared.iter().find(|row| row.key() == *task)?;
                let key = row.agent.as_ref().map(|(session, _)| session.to_string());
                if let Some(key) = key.filter(|_| page)
                    && sources.paired.can_run(device, &key)
                {
                    let rests = done && !sources.paired.runs(device, &key);
                    choice = self.face(ui, task, rests).or(choice);
                }
            }
        }
        choice
    }

    /// Turns between the terminal of the agent and the conversation with it.
    fn face(&self, ui: &mut Ui, task: &TaskTarget, rests: bool) -> Option<Choice> {
        let terminal = self.shows_terminal(task, rests);
        let words = if terminal {
            "Show conversation"
        } else {
            "Show terminal here"
        };
        let turns = MenuItem::new(words).show(ui, true);
        turns.then_some(Choice::Face(!terminal))
    }
}

/// Where someone writes to an agent that the task doesn't have yet.
fn instructions(task: u64) -> Id {
    Id::new(("instructions for a task", task))
}

/// What an agent did first.
fn opened(project: Option<String>, device: &str) -> Option<String> {
    let on = if device == HERE {
        "this computer"
    } else {
        device
    };
    project.map(|project| format!("Opened the {project} project on {on}."))
}

fn offline(task: &SharedTask) -> String {
    format!(
        "{} is offline. Your draft stays here until it reconnects.",
        task.name
    )
}

/// The agents that work on a task of a paired computer. Returns the key of one.
fn agent_menu(ui: &mut Ui, agents: &[(String, String)]) -> Option<String> {
    menu_heading(ui, "Agents of this task");
    let mut chosen = None;
    for (key, name) in agents {
        if MenuItem::new(name).show(ui, true) {
            chosen = Some(key.clone());
        }
    }
    chosen
}

/// The agents of a task, and those that it can take.
fn links(
    ui: &mut Ui,
    task: &Task,
    selected: Option<u64>,
    sources: &SessionSources<'_>,
) -> Option<Choice> {
    let sessions = sources.local;
    let name = |session: &Session| sources.names.session(session).to_owned();
    let agents = sessions.iter().filter(|row| row.agent_item());
    let others: Vec<_> = agents
        .filter(|row| !task.sessions.contains(&row.id))
        .collect();
    if task.sessions.is_empty() && others.is_empty() {
        return None;
    }
    let mut choice = None;
    let link = |id, linked| Choice::Command(Command::Link(task.clone(), id, linked));
    menu_divider(ui);
    menu_heading(ui, "Linked sessions");
    for id in &task.sessions {
        let session = linked_agent(*id, sessions);
        let words = session.map_or_else(|| "Saved agent session".to_owned(), name);
        let item = MenuItem::new(&words).checked(selected == Some(*id));
        if item.show(ui, session.is_some()) {
            choice = Some(Choice::Session(*id));
        }
    }
    for id in &task.sessions {
        let session = linked_agent(*id, sessions);
        let words = session.map_or_else(|| "saved session".to_owned(), name);
        if MenuItem::new(&format!("Unlink {words}")).show(ui, true) {
            choice = Some(link(*id, false));
        }
    }
    for session in others {
        if MenuItem::new(&format!("Link {}", name(session))).show(ui, true) {
            choice = Some(link(session.id, true));
        }
    }
    choice
}
