//! "Work through my to-dos" from this phone. The computer starts the tasks
//! one at a time, and Geni says in the chat how they go.
use super::{Command, DeviceGeniScope, Duration, Instant, Panel, Request};
use togle_native_terminal::ui::assistant::{Known, TodoAnswer, TodoProgress};
use togle_session::{
    asks::WorkIntent,
    checks::{Automatic, CheckCommand},
};

const NOTHING_WAITS: &str = "No further tasks are waiting to start.";
/// The computer reads the usage of an agent in the background.
const READING_USAGE: &str = "Wait for the latest allowance reading.";
const READING: Duration = Duration::from_secs(30);
const POLL: Duration = Duration::from_secs(3);

/// The last request about the to-dos.
#[derive(Default)]
pub(in crate::phone) struct Todos {
    /// Counts the requests. Each answer belongs to one of them.
    ask: u32,
    /// What goes to the computer next.
    next: Option<CheckCommand>,
    /// What the computer has not answered yet.
    sent: Option<CheckCommand>,
    /// Someone wrote "Stop after this task" before the computer had answered.
    stops: bool,
    run: Option<Automatic>,
    since: Option<Instant>,
    /// When the computer answered last.
    pub(super) heard: Option<Instant>,
    /// When this phone last read the tasks of that computer.
    read: Option<Instant>,
}

impl Todos {
    /// The task that started last, as far as its computer said.
    pub(in crate::phone) fn task(&self) -> Option<u64> {
        self.run.as_ref().map(|run| run.last)
    }

    /// Whether it is time to read its computer's tasks again.
    pub(in crate::phone) fn read_due(&mut self) -> bool {
        let due = self.read.is_none_or(|read| read.elapsed() >= POLL);
        if due {
            self.read = Some(Instant::now());
        }
        due
    }
}

impl Panel {
    /// Takes a request about all to-dos, or about ending one, and answers it
    /// in the chat.
    pub(super) fn work_through(&mut self, words: String, intent: WorkIntent) {
        let ask = self.todos.ask + 1;
        self.messages.known(words, Known::Todos { intent, ask });
        if intent == WorkIntent::Stop {
            self.todos.ask = ask;
            return self.stop_written();
        }
        self.todos = Todos {
            ask,
            since: Some(Instant::now()),
            ..Todos::default()
        };
        if self.check_grant.is_none() {
            let chosen = (self.hosts.iter()).find(|(id, _)| Some(id) == self.chosen.as_ref());
            let computer = chosen.map_or("your computer", |(_, name)| name.as_str());
            let problem = format!("Turn on “Allow automatic tasks” for this phone on {computer}.");
            self.answer_todos(&TodoAnswer::said(&problem));
            return;
        }
        self.todos.next = Some(match intent {
            WorkIntent::All { personal: true } => CheckCommand::WorkPersonal,
            _ => CheckCommand::Work { task: None },
        });
        self.answer_todos(&TodoAnswer::said("Checking your tasks and agent…"));
    }

    /// No further task starts. The running one goes on.
    pub(super) fn stop_todos(&mut self) {
        if let Some(run) = self.todos.run.as_ref().filter(|run| run.more) {
            let request = run.request.clone();
            self.todos.next = Some(CheckCommand::StopWork { request });
        }
    }

    fn stop_written(&mut self) {
        let starts = |command: &Option<CheckCommand>| {
            let command = command.as_ref();
            command.is_some_and(|one| {
                matches!(one, CheckCommand::Work { .. } | CheckCommand::WorkPersonal)
            })
        };
        // A start that has not left this phone does not leave it any more.
        let unsent = starts(&self.todos.next);
        if unsent {
            self.todos.next = None;
        }
        self.todos.stops = starts(&self.todos.sent);
        let runs = self.todos.run.as_ref().is_some_and(|run| run.more);
        self.stop_todos();
        let words = if unsent || runs || self.todos.stops {
            "I won’t start another task."
        } else {
            NOTHING_WAITS
        };
        self.answer_todos(&TodoAnswer::said(words));
    }

    fn answer_todos(&mut self, answer: &TodoAnswer) {
        self.messages.todos(self.todos.ask, answer);
    }

    /// The next question for the computer about the running request.
    pub(super) fn todo_request(
        &mut self,
        desktop: &str,
        scope: &DeviceGeniScope,
        working: bool,
    ) -> Option<Command> {
        if working || self.todos.sent.is_some() || !self.allowed(desktop, scope) {
            return None;
        }
        let grant = self.check_grant.clone()?;
        let todos = &mut self.todos;
        let due = todos.heard.is_none_or(|heard| heard.elapsed() >= POLL);
        let follows = todos.run.as_ref().is_some_and(|run| run.more);
        let command = match &todos.next {
            // A refused start waits a moment before it asks again.
            Some(CheckCommand::Work { .. } | CheckCommand::WorkPersonal) if !due => return None,
            Some(_) => todos.next.take()?,
            None if follows && due => CheckCommand::Progress,
            None => return None,
        };
        todos.sent = Some(command.clone());
        let request = Request::Checks {
            scope: scope.clone(),
            grant,
            command,
        };
        Some(Command::Request(desktop.to_owned(), request))
    }

    /// Takes what the computer says. Returns false for another page's reply.
    pub(super) fn todo_reply(
        &mut self,
        command: &CheckCommand,
        reply: Result<Option<Automatic>, String>,
    ) -> bool {
        // The To-do checks page asks other things.
        let kind = std::mem::discriminant(command);
        if !(self.todos.sent.as_ref()).is_some_and(|sent| std::mem::discriminant(sent) == kind) {
            return false;
        }
        self.todos.sent = None;
        self.todos.heard = Some(Instant::now());
        match reply {
            Ok(run) => {
                self.todos.run = run.or(self.todos.run.take());
                if std::mem::take(&mut self.todos.stops) {
                    self.stop_todos();
                }
            }
            Err(problem) => {
                let stops = std::mem::take(&mut self.todos.stops);
                let waited = self.todos.since.is_some_and(|at| at.elapsed() >= READING);
                if problem == READING_USAGE && (stops || !waited) {
                    // Nothing started, and after a stop nothing asks again.
                    self.todos.next = (!stops).then(|| command.clone());
                } else if !matches!(command, CheckCommand::Progress) {
                    self.answer_todos(&TodoAnswer::said(&problem));
                }
            }
        }
        true
    }

    /// Writes how the request goes. `task` is the title and progress of the
    /// task that started last, as far as this phone read them.
    pub(in crate::phone) fn todo_found(&mut self, task: Option<Option<(&str, TodoProgress)>>) {
        let Some(run) = &self.todos.run else {
            return;
        };
        let answer = TodoAnswer::running(run, task);
        self.answer_todos(&answer);
    }
}
