//! What the page asks for over itself: a new task, the words of one, and
//! whether something may go.
use super::{
    Around, Asked, Command, Leads, Message, SaveKind, Task, TaskDevice, TaskPanel, TaskTab,
    page::SAVING,
};
use crate::jobs::{Asker, Wish};
use eframe::egui::{Context, Id};
use togle_native_host::Client;
use togle_native_terminal::{
    lend,
    pages::tree::{
        ask::{self, Answer, Ask},
        form::{Choices, Fields, Took, answers},
        task::{self as new_task, NewTask, TaskAction, Trouble},
    },
    view::{self, Dialog, titled},
};
use togle_session::TaskAccount;

/// The list of accounts with one of them chosen.
fn accounts(at: TaskAccount) -> Choices {
    let at = TaskAccount::ALL.iter().position(|one| *one == at);
    Choices::new(TaskAccount::ALL.map(TaskAccount::label), at)
}

/// The words of a new task. They stay when its dialog closes.
#[derive(Default)]
pub(super) struct Adding {
    pub name: String,
    pub details: String,
    pub shows: bool,
    /// Work until someone chooses the other one.
    pub account: TaskAccount,
    /// An agent starts on it at once, unless its name asks for a time.
    agent: bool,
    /// A name that could not be saved or scheduled, and why.
    pub refused: Option<(String, String)>,
    /// The name and the details that went out as a task or a schedule. They
    /// stay as they are until the host answers.
    pub sent: Option<(String, String)>,
}

impl Adding {
    pub fn open(&mut self) {
        self.shows = true;
    }

    /// The task is on the list now.
    pub fn close(&mut self) {
        *self = Self::default();
    }

    pub fn unfinished(&self) -> bool {
        !self.name.trim().is_empty() || !self.details.trim().is_empty()
    }
}

/// Something that needs a yes or a name first.
pub(super) enum Question {
    Remove(Task),
    Clear(Vec<Task>),
    /// The name of a task on a paired computer.
    Rename(String, u64),
}

impl Question {
    pub fn remove(task: Task) -> Self {
        Self::Remove(task)
    }

    pub fn clear(tasks: Vec<Task>) -> Self {
        Self::Clear(tasks)
    }

    pub fn rename(device: &str, id: u64) -> Self {
        Self::Rename(device.to_owned(), id)
    }
}

#[derive(Clone)]
enum Edit {
    Save,
    Close,
}

impl TaskPanel {
    /// Opens the New task dialog, with the words that are still in it.
    pub(crate) fn new_task(&mut self) {
        self.adding.open();
    }

    pub(crate) fn adds(&self) -> bool {
        self.adding.shows
    }

    /// The New task dialog over a page other than Tasks. The flag says that it
    /// made something, which Tasks then shows. A task that takes longer comes
    /// with [`TaskPanel::take_added`].
    pub(crate) fn add_over(
        &mut self,
        ctx: &Context,
        client: &mut Client,
        around: Around<'_>,
    ) -> (Option<Leads>, bool) {
        let mut asked = Asked::default();
        self.add(ctx, client, around, &mut asked);
        let made = self.settle_added();
        if let Some(command) = asked.command {
            self.apply(ctx, client, command);
        }
        (asked.leads, self.take_added() || made)
    }

    /// Draws the dialog that is open and returns what someone decided in it.
    pub(super) fn dialogs(
        &mut self,
        ctx: &Context,
        client: &mut Client,
        around: Around<'_>,
    ) -> Asked {
        let mut asked = Asked::default();
        if self.adding.shows {
            self.add(ctx, client, around, &mut asked);
            self.settle_added();
        } else if self.draft.is_some() {
            asked.command = self.edit(ctx, client.supports_task_accounts());
        } else if self.asks.is_some() {
            asked.command = self.question(ctx, client);
        }
        asked
    }

    /// Draws the New task dialog.
    fn add(&mut self, ctx: &Context, client: &mut Client, around: Around<'_>, asked: &mut Asked) {
        // The schedules say where a name with a time runs.
        if !self.jobs.known() {
            self.jobs.refresh(ctx, client);
        }
        let ready = !self.adding.name.trim().is_empty();
        let waits = self.adding.sent.is_some();
        let saving = match self.changes.adds() {
            true => "Saving the task…",
            false => SAVING,
        };
        // It goes away as soon as the name changes.
        let refused = self.adding.refused.as_ref();
        let refused = refused.filter(|(name, _)| *name == self.adding.name && !waits);
        let trouble = refused.map(|(_, words)| Trouble {
            words: words.clone(),
            offer: None,
        });
        let mut folder = String::new();
        // A host from before accounts keeps none.
        let kept = client.supports_task_accounts();
        let account = self.adding.account;
        let starts = self.adding.agent;
        let runs = self.jobs.destination(client, &self.adding.name, account);
        let mut page = NewTask {
            title: "New task",
            review: None,
            name: &mut self.adding.name,
            details: &mut self.adding.details,
            asks: false,
            attach: false,
            files: Vec::new(),
            sources: Vec::new(),
            devices: Choices::new([self.here.as_str()], Some(0)),
            accounts: if kept {
                accounts(account)
            } else {
                Choices::default()
            },
            any_account: kept,
            home: "this computer".into(),
            runs,
            kept: None,
            agent: starts,
            later: true,
            fixed: None,
            groups: Choices::default(),
            group: None,
            master: None,
            folder: &mut folder,
            settled: false,
            path: String::new(),
            folders: Choices::default(),
            shelves: Choices::default(),
            agents: Choices::default(),
            mark: None,
            notes: waits.then(|| saving.to_owned()).into_iter().collect(),
            trouble,
            clear: false,
            ready,
            waits,
            verb: if starts {
                "Choose an agent"
            } else {
                "Create task"
            }
            .into(),
        };
        // A name with a time makes a schedule.
        new_task::scheduling(ctx);
        let actions = new_task::show(ctx, &mut page);
        if let Some((name, details)) = &self.adding.sent {
            name.clone_into(&mut self.adding.name);
            details.clone_into(&mut self.adding.details);
        }
        for action in actions {
            match action {
                TaskAction::Close => self.adding.shows = false,
                TaskAction::Start if waits => {}
                TaskAction::Start if starts => {
                    let words = self.adding.words();
                    asked.leads = Some(Leads::Start(words, kept.then_some(account)));
                    self.adding.close();
                }
                TaskAction::Start => asked.command = Some(self.adding.save()),
                TaskAction::Schedule => self.schedule_added(ctx, client, around),
                TaskAction::Account(Took::One(at)) => {
                    self.adding.account = TaskAccount::ALL[at];
                    self.adding.refused = None;
                    ctx.request_repaint();
                }
                TaskAction::Agent => self.adding.agent = !starts,
                _ => {}
            }
        }
    }

    /// Makes a schedule of the new task, on this computer unless its name asks
    /// for another one.
    fn schedule_added(&mut self, ctx: &Context, client: &mut Client, around: Around<'_>) {
        if self.adding.sent.is_some() {
            return;
        }
        self.jobs.refresh(ctx, client);
        self.jobs.learn(client, around.workers());
        let (name, details) = (self.adding.name.clone(), self.adding.details.clone());
        let wish = Wish {
            asker: Asker::NewTask,
            words: name.trim().to_owned(),
            details: details.trim().to_owned(),
            account: self.adding.account,
            on: Some(TaskDevice::Local),
        };
        self.adding.sent = Some((name, details));
        self.jobs.schedule(client, wish);
        ctx.request_repaint();
    }

    /// What became of the schedule of a new task. The page shows it unless
    /// someone closed the dialog in the meantime. The flag says that it does.
    pub(super) fn settle_added(&mut self) -> bool {
        let Some(made) = self.jobs.take_made(Asker::NewTask) else {
            return false;
        };
        self.adding.sent = None;
        let shows = self.adding.shows;
        match made.result {
            Ok(saved) => {
                self.adding.close();
                if shows {
                    self.turn_to(TaskTab::Scheduled);
                    self.scheduled_now(saved);
                } else {
                    self.message = Some(Message::new("Scheduled with Geni", None));
                }
                shows
            }
            Err(problem) => {
                if !shows {
                    self.error = Some(problem.clone());
                }
                self.adding.refused = Some((self.adding.name.clone(), problem));
                false
            }
        }
    }

    /// The name and the details of a task while someone changes them.
    fn edit(&mut self, ctx: &Context, kept: bool) -> Option<Command> {
        let saves = self.changes.edits(self.draft.as_ref()?.id);
        let draft = self.draft.as_mut()?;
        // What is on its way stays as it is.
        let mut sent = (draft.title.clone(), draft.notes.clone());
        let id = Id::new(("task-edit", draft.id));
        let (name, details) = (id.with("name"), id.with("details"));
        let form = Fields::new(ctx);
        let ready = !saves && !draft.title.trim().is_empty();
        let entered = form.entered(ctx, name) && ready;
        let verb = if saves { "Saving…" } else { "Save" };
        let footer = answers(form.p, &Edit::Close, verb, ready, Edit::Save);
        let listed = accounts(draft.account);
        let (title, notes) = match saves {
            true => (&mut sent.0, &mut sent.1),
            false => (&mut draft.title, &mut draft.notes),
        };
        let mut rows = form.rows().kids([
            form.line(name, "Task name", title, "What needs to be done?"),
            form.lines(
                details,
                "Details (optional)",
                notes,
                "Add instructions or a deadline",
            ),
        ]);
        rows = rows.kid_if(kept, || {
            let list = form.choose("account", "Account", &listed);
            titled(form.p, "Account", list, None)
        });
        let page = Dialog {
            title: "Edit task".into(),
            width: 478.,
            body: rows,
            footer,
            close: Edit::Close,
        };
        let seen = view::dialog(ctx, id, form.narrow, page);
        view::starts_in(ctx, id, name);
        if let Some(Took::One(at)) = listed.pick(seen.answer("account"))
            && !saves
        {
            draft.account = TaskAccount::ALL[at];
            ctx.request_repaint();
        }
        let answer = seen.actions.into_iter().next_back();
        match answer.or(entered.then_some(Edit::Save))? {
            Edit::Save => Some(Command::Save(draft.clone(), SaveKind::Edit)),
            Edit::Close => {
                self.draft = None;
                self.error = None;
                None
            }
        }
    }

    /// Asks before something goes, or for the name of a paired task.
    fn question(&mut self, ctx: &Context, client: &mut Client) -> Option<Command> {
        let mut command = None;
        lend::open(
            self,
            |panel| &mut panel.asks,
            |panel, question| {
                let (title, words, yes) = match question {
                    Question::Rename(device, id) => {
                        return panel.rename(ctx, client, device, *id);
                    }
                    Question::Remove(task) => (
                        "Remove this task?",
                        format!("“{}” leaves the list on this computer.", task.title),
                        "Remove task",
                    ),
                    Question::Clear(tasks) => (
                        "Clear the list?",
                        match tasks.len() {
                            1 => "This removes 1 task from this computer.".to_owned(),
                            count => format!("This removes {count} tasks from this computer."),
                        },
                        "Clear list",
                    ),
                };
                let mut page = Ask {
                    title: title.into(),
                    words,
                    field: None,
                    yes: yes.into(),
                    danger: true,
                    ready: true,
                    problem: None,
                };
                match ask::show(ctx, &mut page) {
                    None => return true,
                    Some(Answer::Close) => {}
                    Some(Answer::Yes) => {
                        command = match question {
                            Question::Remove(task) => Some(Command::Remove(task.clone())),
                            Question::Clear(tasks) => Some(Command::Clear(tasks.clone())),
                            Question::Rename(..) => None,
                        };
                    }
                }
                false
            },
        );
        command
    }

    /// Another name for a task of a paired computer. Returns whether the
    /// question stays.
    fn rename(&mut self, ctx: &Context, client: &mut Client, device: &str, id: u64) -> bool {
        let mut rows = self.shared.iter();
        let now = rows.find(|row| row.host == device && row.id == id);
        let now = now.map(|row| row.title.clone()).unwrap_or_default();
        let Some((name, changed)) = self.paired.name(device, id) else {
            return false;
        };
        // A frame that fails leaves the name as it was.
        let words = name.clone();
        let mut page = Ask {
            title: "Rename task".into(),
            words: if changed {
                format!("It is called “{now}” now.")
            } else {
                String::new()
            },
            ready: !words.trim().is_empty(),
            field: Some(("Task name".into(), words)),
            yes: if changed { "Keep my name" } else { "Save" }.into(),
            danger: false,
            problem: changed.then(|| "The task changed. Check the name before you save.".into()),
        };
        let answer = ask::show(ctx, &mut page);
        if let Some((name, _)) = self.paired.name(device, id) {
            *name = page.field.map(|(_, name)| name).unwrap_or_default();
        }
        match answer {
            None => true,
            Some(Answer::Yes) => {
                self.paired.rename(client, device, id);
                // A task that changed takes one more look.
                changed
            }
            Some(Answer::Close) => {
                self.paired.drop_name(device, id);
                false
            }
        }
    }
}

impl Adding {
    fn save(&self) -> Command {
        let task = Task {
            id: 0,
            version: 0,
            title: self.name.trim().to_owned(),
            notes: self.details.trim().to_owned(),
            done: false,
            updated_at: None,
            sessions: Vec::new(),
            links_version: None,
            account: self.account,
        };
        Command::Save(task, SaveKind::Add)
    }

    /// What an agent gets to read.
    fn words(&self) -> String {
        let parts = [self.name.trim(), self.details.trim()];
        let parts: Vec<_> = parts.into_iter().filter(|part| !part.is_empty()).collect();
        parts.join("\n\n")
    }
}
