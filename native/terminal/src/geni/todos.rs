//! "Work through my to-dos": one request to the host of this computer, and what
//! Geni says about it while the tasks start one at a time.
use crate::launcher::refresh::{Errand, Line, Pending};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};
use togle_native_host::Client;
use togle_native_terminal::ui::assistant::{TodoAnswer as Answer, TodoProgress as Progress};
use togle_session::{
    Action, Reply, Session, Task,
    asks::WorkIntent,
    checks::{Automatic, CheckCommand},
};

/// The host reads the usage of an agent in the background. The request waits
/// this long for it.
const READING: Duration = Duration::from_secs(30);
const READING_USAGE: &str = "Wait for the latest allowance reading.";
const UNREACHED: &str = "Connection interrupted. Check Tasks before you ask again.";
const UPDATE: &str = "Let the Togle update finish, then ask again.";
const NO_ACCOUNT: &str = "Connect an account in Ask Geni to work on your tasks.";
const NOT_OPEN: &str = "Open an unassigned task on this computer first.";
const NOTHING_WAITS: &str = "No further tasks are waiting to start.";

#[derive(Default)]
enum State {
    #[default]
    None,
    /// The host has not answered yet.
    Asking {
        command: CheckCommand,
        folder: PathBuf,
        since: Instant,
    },
    Refused(String),
    /// Someone asked to stop, and the host has not answered yet.
    Stopping {
        folder: PathBuf,
        /// They wrote it. Otherwise they pressed the button below an answer.
        words: bool,
    },
    /// Someone asked to stop, and the running task goes on.
    Stopped,
    Running(Automatic),
}

/// A request that the host still works on. The next one waits for its answer.
struct Sent {
    errand: Errand,
    /// The number of the answer that it is for.
    ask: u32,
    context: String,
    stops: bool,
}

#[derive(Default)]
pub(super) struct Todos {
    /// Counts the requests. Each answer belongs to one of them.
    ask: u32,
    state: State,
    /// The last task that the answer names, and how it stands.
    task: Option<(u64, Option<(String, Progress)>)>,
    /// When the host last said how the request stands.
    read: Option<Instant>,
    reading: Pending,
    line: Line,
    sent: Option<Sent>,
}

impl Todos {
    /// Takes a request and returns the number of its answer. `context` is the
    /// account of Geni, `open` the task that the Tasks page shows.
    pub(super) fn ask(
        &mut self,
        client: &mut Client,
        context: Option<&str>,
        folder: PathBuf,
        intent: WorkIntent,
        open: Option<u64>,
    ) -> u32 {
        self.ask += 1;
        let before = std::mem::take(&mut self.state);
        let mut stop = None;
        let refused = |words: &str| State::Refused(words.to_owned());
        // A host from before accounts cannot tell the Personal tasks apart.
        let personal = intent == WorkIntent::All { personal: true };
        self.state = match (intent, context) {
            _ if !client.supports_automatic_tasks() => refused(UPDATE),
            _ if personal && !client.supports_task_accounts() => refused(UPDATE),
            (_, None) => refused(NO_ACCOUNT),
            (WorkIntent::Stop, Some(context)) => match before {
                State::Running(run) if run.more => {
                    let command = CheckCommand::StopWork {
                        request: run.request,
                    };
                    stop = Some((context, folder.clone(), command));
                    State::Stopping {
                        folder,
                        words: true,
                    }
                }
                // The host has to say first what it started.
                State::Asking { .. } | State::Stopping { .. } if self.sent.is_some() => {
                    State::Stopping {
                        folder,
                        words: true,
                    }
                }
                _ => refused(NOTHING_WAITS),
            },
            (WorkIntent::This, _) if open.is_none() => refused(NOT_OPEN),
            (intent, Some(_)) => State::Asking {
                command: command(intent, open),
                folder,
                since: Instant::now(),
            },
        };
        self.task = None;
        self.read = None;
        self.reading.cancel();
        match stop {
            Some((context, folder, command)) => self.send(client, context, folder, command),
            None => self.start(client, context),
        }
        self.ask
    }

    /// Stops after the running task, from the button under the answer.
    pub(super) fn stop(&mut self, client: &mut Client, context: Option<&str>, folder: PathBuf) {
        let (Some(context), State::Running(run)) = (context, &self.state) else {
            return;
        };
        let request = run.request.clone();
        self.state = State::Stopping {
            folder: folder.clone(),
            words: false,
        };
        self.send(client, context, folder, CheckCommand::StopWork { request });
    }

    fn send(&mut self, client: &mut Client, context: &str, folder: PathBuf, command: CheckCommand) {
        let stops = matches!(command, CheckCommand::StopWork { .. });
        let action = request(context, folder, command);
        self.reading.cancel();
        self.sent = Some(Sent {
            errand: self.line.ask(client, action),
            ask: self.ask,
            context: context.to_owned(),
            stops,
        });
        self.settle(client);
    }

    /// Takes the answer of the host once it is there. The window calls this
    /// with every frame.
    pub(super) fn settle(&mut self, client: &mut Client) {
        let sent = self.sent.as_ref();
        let Some(reply) = sent.and_then(|sent| sent.errand.take(client)) else {
            return;
        };
        let Some(sent) = self.sent.take() else {
            return;
        };
        // What was read before the answer knows nothing of it.
        self.reading.cancel();
        let reply = match reply {
            Ok(Reply::GeniChecks(view)) => Ok(view.automatic),
            Ok(Reply::Error(error)) => Err(error),
            _ => Err(UNREACHED.to_owned()),
        };
        self.state = match (std::mem::take(&mut self.state), reply) {
            (State::Stopping { words, .. }, reply) if sent.stops => match reply {
                Ok(Some(run)) if !words => State::Running(run),
                Ok(_) => State::Stopped,
                Err(error) => State::Refused(error),
            },
            // Someone asked to stop before the host said what it started.
            (State::Stopping { folder, words }, Ok(Some(run))) if run.more => {
                let command = CheckCommand::StopWork {
                    request: run.request,
                };
                self.state = State::Stopping {
                    folder: folder.clone(),
                    words,
                };
                return self.send(client, &sent.context, folder, command);
            }
            (State::Stopping { .. }, Ok(Some(run))) => State::Running(run),
            (State::Stopping { .. }, Err(error)) if error != READING_USAGE => State::Refused(error),
            (State::Stopping { .. }, _) => State::Refused(NOTHING_WAITS.into()),
            // It belongs to an earlier request, and the new one still waits.
            (asking @ State::Asking { .. }, _) if sent.ask != self.ask => asking,
            (State::Asking { .. }, Ok(Some(run))) => State::Running(run),
            (State::Asking { .. }, Ok(None)) => State::Refused(UNREACHED.into()),
            (
                State::Asking {
                    command,
                    folder,
                    since,
                },
                Err(error),
            ) => match error == READING_USAGE && since.elapsed() < READING {
                true => State::Asking {
                    command,
                    folder,
                    since,
                },
                false => State::Refused(error),
            },
            (state, _) => state,
        };
    }

    /// Follows the request. The window calls this about once a second.
    pub(super) fn refresh(
        &mut self,
        ctx: &eframe::egui::Context,
        client: &mut Client,
        context: Option<&str>,
    ) {
        self.start(client, context);
        let (Some(context), State::Running(_), None) = (context, &self.state, &self.sent) else {
            return;
        };
        let ask = || {
            let progress = request(context, PathBuf::new(), CheckCommand::Progress);
            vec![progress, Action::Tasks, Action::List]
        };
        let every = Duration::ZERO;
        let read = (self.reading).renew_all(ctx, client, &mut self.read, every, ask);
        let Some(Ok([progress, tasks, sessions])) = read.map(<[_; 3]>::try_from) else {
            return;
        };
        match progress {
            Ok(Reply::GeniChecks(view)) => match view.automatic {
                Some(run) => self.state = State::Running(run),
                None => self.state = State::None,
            },
            _ => return,
        }
        if let (State::Running(run), Ok(Reply::Tasks(tasks)), Ok(Reply::Sessions(sessions))) =
            (&self.state, tasks, sessions)
        {
            self.task = Some((run.last, found(run.last, &tasks, &sessions)));
        }
    }

    /// Passes a request on until the host takes it.
    fn start(&mut self, client: &mut Client, context: Option<&str>) {
        if self.sent.is_some() {
            return;
        }
        if let (
            Some(context),
            State::Asking {
                command, folder, ..
            },
        ) = (context, &self.state)
        {
            let (command, folder) = (command.clone(), folder.clone());
            self.send(client, context, folder, command);
        }
    }

    /// The answer to the request with this number.
    pub(super) fn answer(&self, ask: u32) -> Answer {
        if ask != self.ask {
            return Answer::said("See Tasks for the latest progress.");
        }
        match &self.state {
            State::None => Answer::said("See Tasks for the latest progress."),
            State::Asking { .. } => Answer::said("Checking your tasks and agent…"),
            State::Refused(error) => Answer::said(error),
            State::Stopping { .. } => Answer {
                open: self.task.as_ref().map(|(id, _)| *id),
                ..Answer::said("Stopping after the current task…")
            },
            State::Stopped => {
                Answer::said("I won’t start another task. The current one can finish.")
            }
            State::Running(run) => {
                let task = self.task.as_ref().filter(|(id, _)| *id == run.last);
                running(run, task.map(|(_, task)| task.as_ref()))
            }
        }
    }
}

/// What the host is asked to start: the Personal tasks, the Work tasks, or the
/// open task in its own account.
fn command(intent: WorkIntent, open: Option<u64>) -> CheckCommand {
    match intent {
        WorkIntent::All { personal: true } => CheckCommand::WorkPersonal,
        intent => CheckCommand::Work {
            task: open.filter(|_| intent == WorkIntent::This),
        },
    }
}

fn request(context: &str, folder: PathBuf, command: CheckCommand) -> Action {
    Action::GeniChecks {
        context: context.to_owned(),
        folder: (!folder.as_os_str().is_empty()).then_some(folder),
        command,
    }
}

/// The title of a task and how its agent stands. None when the task is gone.
fn found(id: u64, tasks: &[Task], sessions: &[Session]) -> Option<(String, Progress)> {
    let task = tasks.iter().find(|task| task.id == id)?;
    let linked = || {
        sessions
            .iter()
            .filter(|session| !session.ended && task.sessions.contains(&session.id))
    };
    let progress = if task.done {
        Progress::Ready
    } else if linked().any(|session| session.waiting > 0) {
        Progress::Waits
    } else if linked().any(|session| session.working) {
        Progress::Works
    } else if linked().next().is_some() {
        Progress::Ready
    } else {
        Progress::Waits
    };
    Some((task.title.clone(), progress))
}

/// What Geni says about a request that the host took. `task` is missing while
/// it is not read yet, and empty when it is gone.
fn running(run: &Automatic, task: Option<Option<&(String, Progress)>>) -> Answer {
    let task = task.map(|task| task.map(|(title, progress)| (title.as_str(), *progress)));
    Answer::running(run, task)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run() -> Automatic {
        Automatic {
            request: "one".into(),
            last: 4,
            started: 1,
            extra: 0,
            more: true,
            error: None,
            stopped: false,
        }
    }

    #[test]
    fn the_answer_follows_the_request() {
        let task = ("Check the form".to_owned(), Progress::Works);
        let answer = running(&run(), Some(Some(&task)));
        assert_eq!(
            answer.lines,
            [
                "I’m working on “Check the form”. I’ll continue with the remaining tasks as each one finishes."
            ]
        );
        assert_eq!((answer.open, answer.stops), (Some(4), true));
        let ready = ("Check the form".to_owned(), Progress::Ready);
        let done = Automatic {
            more: false,
            started: 2,
            extra: 1,
            ..run()
        };
        let answer = running(&done, Some(Some(&ready)));
        assert_eq!(answer.lines[0], "2 tasks are ready to review.");
        assert!(answer.lines[1].starts_with("I can handle 12"));
        assert!(!answer.stops);
        let stopped = Automatic {
            more: false,
            error: Some("A selected task changed. Review the list again.".into()),
            ..run()
        };
        assert_eq!(
            running(&stopped, Some(Some(&task))).lines,
            [
                "I stopped before starting another task. A selected task changed. Review the list again."
            ]
        );
        assert_eq!(
            running(&run(), Some(None)).lines,
            ["This task is no longer available."]
        );
        let todos = Todos {
            ask: 2,
            state: State::Running(run()),
            ..Todos::default()
        };
        assert_eq!(
            todos.answer(1).lines,
            ["See Tasks for the latest progress."]
        );
    }

    /// A host that starts the first task and stops after it.
    fn host() -> crate::made_up_host::Held {
        crate::made_up_host::Held::start(|action| {
            let Action::GeniChecks { command, .. } = action else {
                panic!("another request")
            };
            let mut run = run();
            match command {
                CheckCommand::Work { .. } => {}
                CheckCommand::StopWork { request } if request == run.request => {
                    (run.more, run.stopped) = (false, true);
                }
                _ => return Some(Reply::Error(NOTHING_WAITS.into())),
            }
            let view = serde_json::json!({
                "at": "1", "frequency": "off", "next": null, "note": "", "open": 1,
                "items": [], "workers": [], "starting": false, "meeting": false,
                "reading_usage": false, "folder": "Storefront", "queued": [],
            });
            let mut view: togle_session::checks::CheckView = serde_json::from_value(view).unwrap();
            view.automatic = Some(run);
            Some(Reply::GeniChecks(view))
        })
    }

    /// A stop that comes before the host said what it started goes out once
    /// it is known.
    #[test]
    fn a_stop_waits_for_the_start_before_it_and_goes_out_once() {
        use crate::made_up_host::Held;
        let host = host();
        let (mut client, _window) = host.client();
        let mut todos = Todos {
            ask: 1,
            state: State::Asking {
                command: CheckCommand::Work { task: None },
                folder: "work".into(),
                since: Instant::now(),
            },
            ..Todos::default()
        };
        for _ in 0..3 {
            todos.start(&mut client, Some("work"));
        }
        assert_eq!(todos.answer(1).lines, ["Checking your tasks and agent…"]);
        // The words of someone who changed their mind.
        todos.ask = 2;
        todos.state = State::Stopping {
            folder: "work".into(),
            words: true,
        };
        host.hold(false);
        Held::until(|| {
            todos.settle(&mut client);
            matches!(todos.state, State::Stopped).then_some(())
        });
        assert!(todos.sent.is_none());
        assert_eq!(host.asked(), ["GeniChecks"; 2]);
    }

    #[test]
    fn the_button_stops_once_and_says_so_until_the_host_answers() {
        use crate::made_up_host::Held;
        let host = host();
        let (mut client, _window) = host.client();
        let mut todos = Todos {
            ask: 1,
            state: State::Running(run()),
            task: Some((4, None)),
            ..Todos::default()
        };
        for _ in 0..3 {
            todos.stop(&mut client, Some("work"), "work".into());
        }
        let answer = todos.answer(1);
        assert_eq!(answer.lines, ["Stopping after the current task…"]);
        assert_eq!((answer.open, answer.stops), (Some(4), false));
        host.hold(false);
        Held::until(|| {
            todos.settle(&mut client);
            todos.sent.is_none().then_some(())
        });
        assert!(matches!(&todos.state, State::Running(run) if run.stopped));
        assert_eq!(host.asked(), ["GeniChecks"]);
    }

    #[test]
    fn a_request_names_one_account_or_the_open_task() {
        let asked = |intent| command(intent, Some(4));
        assert!(matches!(
            asked(WorkIntent::All { personal: false }),
            CheckCommand::Work { task: None }
        ));
        assert!(matches!(
            asked(WorkIntent::All { personal: true }),
            CheckCommand::WorkPersonal
        ));
        assert!(matches!(
            asked(WorkIntent::This),
            CheckCommand::Work { task: Some(4) }
        ));
    }

    #[test]
    fn a_task_stands_as_its_agent_does() {
        let mut task: Task = serde_json::from_value(serde_json::json!({
            "id": 4, "version": 1, "title": "Check the form", "notes": "",
            "done": false, "updated_at": 0, "sessions": [9]
        }))
        .unwrap();
        let mut session: Session =
            serde_json::from_value(serde_json::json!({"id": 9, "pid": 1, "folder": "."})).unwrap();
        session.working = true;
        let state = |task: &Task, session: &Session| {
            found(4, std::slice::from_ref(task), std::slice::from_ref(session)).map(|one| one.1)
        };
        assert_eq!(state(&task, &session), Some(Progress::Works));
        session.waiting = 1;
        assert_eq!(state(&task, &session), Some(Progress::Waits));
        (session.waiting, session.working) = (0, false);
        assert_eq!(state(&task, &session), Some(Progress::Ready));
        session.ended = true;
        assert_eq!(state(&task, &session), Some(Progress::Waits));
        task.done = true;
        assert_eq!(state(&task, &session), Some(Progress::Ready));
        assert_eq!(found(5, &[task], &[session]), None);
    }
}
