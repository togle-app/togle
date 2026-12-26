//! To-dos and the sessions that work on them.
use super::{
    Host, Need, Question, Step,
    log::Note,
    registry::{Args, Operation, change, open, read},
    review::{self, Change, Draft},
    sessions::ago,
    told,
};
use anyhow::Result;
use serde_json::{Value, json};
use std::cmp::Reverse;
use togle_session::{
    Action, Reply, Task,
    geni_work::{CHANGED, Fact, Place, Review, Show, Words},
};

const MOST: usize = 60;
const TITLE: usize = 160;

pub(super) const OPERATIONS: &[Operation] = &[
    read(
        "todo.list",
        "List to-dos with their linked sessions, open ones first",
        Need::Tasks,
        "query?",
        list,
    ),
    change(
        "todo.add",
        "Add a to-do, and link sessions that work on it",
        Need::Owner,
        "title notes? sessions?",
        add,
    ),
    change(
        "todo.setDone",
        "Check a to-do off, or open it again",
        Need::ChangeTasks,
        "task done",
        set_done,
    ),
    change(
        "todo.edit",
        "Change the title or the notes of a to-do",
        Need::ChangeTasks,
        "task title? notes?",
        edit,
    ),
    change(
        "todo.remove",
        "Remove a to-do. Its sessions stay.",
        Need::Owner,
        "task",
        remove,
    ),
    change(
        "todo.link",
        "Link a session to a to-do",
        Need::Owner,
        "task session",
        |host, question, args| link(host, question, args, true),
    ),
    change(
        "todo.unlink",
        "Remove the link between a session and a to-do",
        Need::Owner,
        "task session",
        |host, question, args| link(host, question, args, false),
    ),
    open(
        "todo.open",
        "Open the to-dos",
        Need::Tasks,
        "",
        |_, _, _| Ok(Show::open(Place::Todo)),
    ),
];

/// A new to-do and the sessions that it starts with.
pub(super) struct NewTask {
    pub title: String,
    pub notes: String,
    pub sessions: Vec<u64>,
}

impl Host {
    /// To-dos that this viewer may see. A phone sees the ones whose sessions
    /// all belong to the shared project.
    pub(super) fn tasks_for(&self, question: &Question) -> Vec<Task> {
        #[cfg(feature = "reach-setup")]
        if let Some(folder) = question.viewer.folder() {
            let sessions = self.list_sessions();
            return crate::reach_setup::shared_tasks(&self.workspace, &sessions, folder).collect();
        }
        let _ = question;
        self.workspace.tasks()
    }

    fn task(&self, question: &Question, args: &Args<'_>) -> Result<Task> {
        let id = args.text("task").strip_prefix('T');
        self.task_number(question, id.and_then(|id| id.parse().ok()))
    }

    pub(super) fn task_number(&self, question: &Question, id: Option<u64>) -> Result<Task> {
        self.tasks_for(question)
            .into_iter()
            .find(|task| Some(task.id) == id)
            .ok_or_else(|| told("Use a to-do ID from todo_list."))
    }

    /// Saves the to-do and links its sessions. A link that fails is no
    /// reason to save the to-do twice.
    pub(super) fn save_new_task(&mut self, client: u64, task: NewTask) -> Result<()> {
        let action = Action::SaveTask {
            id: None,
            version: None,
            title: task.title,
            notes: task.notes,
            done: false,
            account: None,
        };
        let Reply::Task(mut saved) = self.request(client, action)? else {
            return Err(told(CHANGED));
        };
        for session in task.sessions {
            let action = Action::LinkTaskSession {
                task: saved.id,
                version: saved.version,
                links_version: saved.links_version,
                session,
                linked: true,
            };
            if let Ok(Reply::Task(linked)) = self.request(client, action) {
                saved = linked;
            }
        }
        Ok(())
    }
}

/// Open to-dos first, then the ones that changed last.
pub(super) fn sorted(mut tasks: Vec<Task>) -> Vec<Task> {
    tasks.sort_by_key(|task| (task.done, Reverse(task.updated_at), Reverse(task.id)));
    tasks
}

pub(super) fn line(question: &Question, task: &Task) -> Value {
    let short = |text: &str, most: usize| crate::credentials::redacted(text, most);
    let sessions: Vec<_> = task
        .sessions
        .iter()
        .filter_map(|id| {
            let here =
                |row: &&super::Row| row.target().host.is_none() && row.target().session == *id;
            question.id(question.rows.iter().find(here)?.target())
        })
        .collect();
    json!({
        "id": format!("T{}", task.id),
        "title": short(&task.title, 140),
        "done": task.done,
        "notes": (question.viewer.phone().is_none() && !task.notes.trim().is_empty())
            .then(|| short(task.notes.trim(), 200)),
        "sessions": sessions,
        "changed": task.updated_at.map(|at| ago(at.max(0) as u64 * 1000)),
    })
}

fn list(host: &mut Host, question: &mut Question, args: &Args<'_>) -> Result<Step<Value>> {
    let query = args.text("query").to_lowercase();
    let found = sorted(host.tasks_for(question)).into_iter().filter(|task| {
        let text = format!("{} {}", task.title, task.notes).to_lowercase();
        query.split_whitespace().all(|word| text.contains(word))
    });
    let list: Vec<_> = found.take(MOST).map(|task| line(question, &task)).collect();
    Ok(Step::Done(if list.is_empty() {
        json!("No matching to-dos.")
    } else {
        json!(list)
    }))
}

fn base(title: &str, task: &Task) -> Review {
    let mut review = review::review(title, "Review to-do", &crate::computer::label());
    review.facts = vec![Fact::new("To-do", &task.title)];
    review
}

fn updated(text: &str) -> Note {
    Note::new("Updated Tasks", text).at(Show::open(Place::Todo))
}

fn add(_: &mut Host, question: &mut Question, args: &Args<'_>) -> Result<Draft> {
    let title = args.text("title");
    let mut review = review::review("Add a to-do", "Review to-do", &crate::computer::label());
    review.words = Some(Words {
        label: "To-do".into(),
        value: title.into(),
        hint: "What needs to be done".into(),
        limit: TITLE,
    });
    let notes = args.text("notes");
    if !notes.is_empty() {
        review.quote = Some(notes.into());
    }
    let mut sessions = Vec::new();
    for id in args.list("sessions") {
        let row = question.row(id)?;
        if row.target().host.is_some() {
            return Err(told("Link this session on its own computer."));
        }
        sessions.push(row.target().session);
        review.sessions.push(row.session.clone());
    }
    review.confirm = "Add to-do".into();
    Ok(Draft {
        review,
        change: Change::Task(NewTask {
            title: title.into(),
            notes: notes.into(),
            sessions,
        }),
        done: "To-do added.".into(),
        note: Some(updated(title)),
        need: Need::Owner,
    })
}

fn save(task: &Task, title: String, notes: String, done: bool) -> Action {
    Action::SaveTask {
        id: Some(task.id),
        version: Some(task.version),
        title,
        notes,
        done,
        account: None,
    }
}

/// Checking an item off is a decision about the work, so the review shows
/// what its agents do right now.
pub(super) fn close(question: &Question, task: &Task, done: bool) -> Draft {
    let title = if done {
        "Check off to-do"
    } else {
        "Open to-do again"
    };
    let mut review = base(title, task);
    let linked = |row: &&super::Row| {
        row.target().host.is_none() && task.sessions.contains(&row.target().session)
    };
    for row in question.rows.iter().filter(linked) {
        review.facts.push(Fact::new(
            "Session",
            format!("{} · {}", row.session.title, row.status()),
        ));
    }
    if done && !task.sessions.is_empty() {
        review.notes = vec!["A finished turn does not prove that the work is done.".into()];
    }
    let action = save(task, task.title.clone(), task.notes.clone(), done);
    let note = updated(&task.title);
    review::action(
        review,
        Need::ChangeTasks,
        "To-do updated.",
        Some(note),
        vec![action],
    )
}

fn set_done(host: &mut Host, question: &mut Question, args: &Args<'_>) -> Result<Draft> {
    let task = host.task(question, args)?;
    let done = args.flag("done") == Some(true);
    if task.done == done {
        return Err(told(if done {
            "This to-do is already done."
        } else {
            "This to-do is already open."
        }));
    }
    Ok(close(question, &task, done))
}

fn edit(host: &mut Host, question: &mut Question, args: &Args<'_>) -> Result<Draft> {
    let task = host.task(question, args)?;
    let title = args.given("title").unwrap_or(&task.title).to_owned();
    let notes = match args.given("notes") {
        // A phone reads titles only, so it cannot replace what it never saw.
        Some(_) if question.viewer.phone().is_some() => {
            return Err(told("Edit the notes on the computer."));
        }
        Some(notes) => notes.to_owned(),
        None => task.notes.clone(),
    };
    if title == task.title && notes == task.notes {
        return Err(told("Say what should change: the title or the notes."));
    }
    let mut review = base("Edit to-do", &task);
    if title != task.title {
        review.facts.push(Fact::new("New title", &title));
    }
    if notes != task.notes {
        review.quote = Some(notes.clone());
    }
    review.confirm = "Save changes".into();
    let note = updated(&title);
    let action = save(&task, title, notes, task.done);
    Ok(review::action(
        review,
        Need::ChangeTasks,
        "To-do updated.",
        Some(note),
        vec![action],
    ))
}

fn remove(host: &mut Host, question: &mut Question, args: &Args<'_>) -> Result<Draft> {
    let task = host.task(question, args)?;
    let mut review = base("Remove to-do", &task);
    review.notes = vec!["Its sessions stay.".into()];
    review.danger = true;
    let note = Note::new("Removed a to-do", &task.title);
    let action = Action::RemoveTask {
        id: task.id,
        version: task.version,
        links_version: task.links_version,
    };
    Ok(review::action(
        review,
        Need::Owner,
        "To-do removed.",
        Some(note),
        vec![action],
    ))
}

fn link(host: &mut Host, question: &mut Question, args: &Args<'_>, linked: bool) -> Result<Draft> {
    let task = host.task(question, args)?;
    let row = question.row(args.text("session"))?;
    if row.target().host.is_some() {
        return Err(told("Link this session on its own computer."));
    }
    let session = row.target().session;
    if task.sessions.contains(&session) == linked {
        return Err(told(if linked {
            "This session is already linked."
        } else {
            "This session is not linked to the to-do."
        }));
    }
    let title = if linked {
        "Link agent to To-do"
    } else {
        "Remove link"
    };
    let mut review = base(title, &task);
    review.sessions = vec![row.session.clone()];
    let label = if linked {
        "Linked agent to To-do"
    } else {
        "Removed a link"
    };
    let note = Note::new(label, format!("{} · {}", task.title, row.session.title));
    let action = Action::LinkTaskSession {
        task: task.id,
        version: task.version,
        links_version: task.links_version,
        session,
        linked,
    };
    Ok(review::action(
        review,
        Need::Owner,
        "To-do updated.",
        Some(note.at(Show::open(Place::Todo))),
        vec![action],
    ))
}
