//! "Send to computer": a private task goes to a computer as a copy. No agent
//! starts, and the original stays on the phone.
use super::super::task_feeds::{Edit, Feeds, Report};
use super::{CopyWords, Navigation, PersonalTasks, TaskList};
use eframe::egui;
use togle_native_terminal::pages::{
    goals::choose::fresh_id,
    tree::{
        form::{Choices, Took},
        task::{self as dialog, NewTask, TaskAction, Trouble},
    },
};
use togle_session::{ProjectTaskAdd, TASK_NOTES_LIMIT, TASK_TITLE_LIMIT, TaskAccount};

const DEVICES: &str = "Check devices";
const UNCONFIRMED: &str = "The computer didn’t confirm the task. Try again.";

#[derive(Clone)]
pub(super) struct Form {
    /// The private task.
    task: u64,
    name: String,
    details: String,
    /// The computer, by its host.
    device: Option<String>,
    account: TaskAccount,
    problem: Option<String>,
    /// It went out. The form stays until the computer has the copy.
    sent: bool,
}

impl Form {
    pub(super) fn new(task: u64, title: &str) -> Self {
        Self {
            task,
            name: title.into(),
            details: String::new(),
            device: None,
            account: TaskAccount::Personal,
            problem: None,
            sent: false,
        }
    }

    /// Why the copy that went out is not there.
    fn lost(&self, feeds: &Feeds) -> Option<String> {
        let lost = self.sent && !feeds.saving();
        lost.then(|| feeds.error.clone().unwrap_or_else(|| UNCONFIRMED.into()))
    }
}

/// Why nothing can be copied to this computer now.
fn trouble(report: Option<&Report<'_>>) -> Option<String> {
    let Some(report) = report else {
        return Some("Pair a computer to copy this task.".into());
    };
    if report.offline {
        return Some("This device is offline or access is off.".into());
    }
    if report.tasks.task_add.is_some() {
        return None;
    }
    // It lets this phone start tasks, so only its version is in the way.
    Some(match report.tasks.task_start {
        Some(_) => format!("Update Togle on {} to copy a task there.", report.name),
        None => "This device is offline or access is off.".into(),
    })
}

/// Draws the box while it is open. Returns the request for the computer.
pub(super) fn show(
    view: &mut TaskList,
    ctx: &egui::Context,
    feeds: &Feeds,
    personal: Option<&mut PersonalTasks>,
    save: &mut impl FnMut(&str) -> bool,
) -> Option<Navigation> {
    let mut draft = view.send.take()?;
    let personal = personal?;
    // The task left the list, or someone gave it an agent meanwhile.
    personal
        .task(draft.task)
        .filter(|task| task.link.is_none() && !task.done)?;
    let reports = feeds.reports();
    let at = draft
        .device
        .as_ref()
        .and_then(|device| reports.iter().position(|report| report.device == device))
        .or_else(|| {
            let mut offers = reports.iter();
            offers.position(|report| !report.offline && report.tasks.task_add.is_some())
        })
        .or_else(|| (!reports.is_empty()).then_some(0));
    let report = at.map(|at| &reports[at]);
    draft.device = report.map(|report| report.device.to_owned());
    let computer = report.map_or("the computer", |report| report.name);
    let kept = format!(
        "Only this name and these details will go to {computer} · {}. The original stays private \
         and no agent starts.",
        draft.account.label()
    );
    let title = draft.name.trim().to_owned();
    let long = if title.chars().count() > TASK_TITLE_LIMIT {
        Some("Use a shorter task name.".to_owned())
    } else if draft.details.trim().len() > TASK_NOTES_LIMIT {
        Some("Use shorter details.".to_owned())
    } else {
        None
    };
    let lost = draft.lost(feeds);
    let trouble = trouble(report);
    let ready = !title.is_empty() && long.is_none() && trouble.is_none();
    let empty = || Choices::new(Vec::<String>::new(), None);
    let account = TaskAccount::ALL
        .iter()
        .position(|one| *one == draft.account);
    let mut page = NewTask {
        title: "Send to computer",
        review: None,
        name: &mut draft.name,
        details: &mut draft.details,
        asks: false,
        attach: false,
        files: Vec::new(),
        sources: Vec::new(),
        devices: Choices::new(reports.iter().map(|report| report.name), at),
        accounts: Choices::new(TaskAccount::ALL.map(TaskAccount::label), account),
        any_account: true,
        home: String::new(),
        runs: None,
        kept: Some(kept),
        agent: false,
        later: false,
        fixed: None,
        groups: empty(),
        group: None,
        master: None,
        folder: &mut String::new(),
        settled: true,
        path: String::new(),
        folders: empty(),
        shelves: empty(),
        agents: empty(),
        mark: None,
        notes: long
            .iter()
            .chain(&draft.problem)
            .chain(&lost)
            .cloned()
            .collect(),
        trouble: trouble.map(|words| Trouble {
            words,
            offer: Some(DEVICES.into()),
        }),
        clear: false,
        ready,
        waits: feeds.saving(),
        verb: "Copy task".into(),
    };
    let actions = dialog::show(ctx, &mut page);
    for action in actions {
        match action {
            TaskAction::Device(Took::One(at)) => {
                draft.device = reports.get(at).map(|report| report.device.to_owned());
                draft.problem = None;
                draft.sent = false;
            }
            TaskAction::Account(Took::One(at)) => {
                if let Some(account) = TaskAccount::ALL.get(at) {
                    draft.account = *account;
                }
            }
            TaskAction::Close => return None,
            TaskAction::Repair => {
                view.send = Some(draft);
                return Some(Navigation::Devices);
            }
            TaskAction::Start if ready && !feeds.saving() => {
                let Some((host, offer)) = report
                    .and_then(|report| Some((report.device, report.tasks.task_add.as_ref()?)))
                else {
                    break;
                };
                let words = CopyWords {
                    title: draft.name.trim().to_owned(),
                    notes: draft.details.trim().to_owned(),
                    account: draft.account,
                };
                let named = words.clone();
                let key = personal.start_copy(draft.task, host, fresh_id(), named, &mut *save);
                let Some(key) = key else {
                    draft.problem = Some("Could not save the task on this phone.".into());
                    break;
                };
                let add = ProjectTaskAdd {
                    grant: offer.grant.clone(),
                    key,
                    title: words.title,
                    notes: words.notes,
                    account: words.account,
                    source: None,
                };
                draft.problem = None;
                draft.sent = true;
                view.send = Some(draft);
                ctx.request_repaint();
                return Some(Navigation::Change(host.into(), Edit::Add(Box::new(add))));
            }
            _ => {}
        }
    }
    view.send = Some(draft);
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_try_for_the_same_computer_keeps_the_name_of_the_first() {
        let mut list = PersonalTasks::new("service".into(), "user".into());
        list.load(None);
        assert!(list.add_title("Check the launch copy", None, |_| true));
        let id = list.items()[0].id;
        let words = |notes: &str| CopyWords {
            title: "Check the launch copy".into(),
            notes: notes.into(),
            account: TaskAccount::Personal,
        };
        let mut send = |host: &str, key: &str, notes: &str, saves: bool| {
            list.start_copy(id, host, key.into(), words(notes), |_| saves)
        };
        assert_eq!(send("pc", "aa", "", true).as_deref(), Some("aa"));
        // The answer of the first try may be all that got lost.
        assert_eq!(send("pc", "bb", "", true).as_deref(), Some("aa"));
        // That computer would answer "aa" with the task that it got first.
        assert_eq!(send("pc", "bb", "By noon", true).as_deref(), Some("bb"));
        assert_eq!(send("pc", "cc", "By noon", true).as_deref(), Some("bb"));
        assert_eq!(send("server", "cc", "", true).as_deref(), Some("cc"));
        // Nothing goes out when the phone can't keep the name.
        assert_eq!(send("pc", "dd", "", false), None);
        assert!(list.copied("cc", 7, |_| true));
        let copy = list.task(id).unwrap().copy.clone().unwrap();
        assert_eq!((copy.host.as_str(), copy.id), ("server", Some(7)));
        assert_eq!(copy.words, None);
    }

    #[test]
    fn a_copy_that_went_out_says_when_no_computer_confirmed_it() {
        let mut feeds = Feeds::default();
        let mut form = Form::new(1, "Check the launch copy");
        assert_eq!(form.lost(&feeds), None);
        form.sent = true;
        assert_eq!(form.lost(&feeds).as_deref(), Some(UNCONFIRMED));
        feeds.error = Some("Studio PC did not answer.".into());
        assert_eq!(form.lost(&feeds), feeds.error);
        // Nobody knows yet.
        let change = ProjectTaskAdd {
            grant: "a".into(),
            key: "b".into(),
            title: "Check the launch copy".into(),
            notes: String::new(),
            account: TaskAccount::Personal,
            source: None,
        };
        feeds.queue("pc".into(), Edit::Add(Box::new(change)));
        assert_eq!(form.lost(&feeds), None);
    }
}
