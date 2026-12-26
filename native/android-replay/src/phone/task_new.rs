//! The New task form of the phone. It starts on a computer that takes to-dos
//! from this phone. Someone can start an agent on the task at once, keep the
//! task on this phone, or name a time and get a schedule. A task that comes
//! from a message goes to the computer of that message.
use super::super::task_feeds::{Edit, Feeds, Report};
use super::{Navigation, PersonalTasks, Sent, Tab, TaskList, sentence, valid_title};
use eframe::egui;
use togle_native_terminal::{
    pages::{
        goals::choose::fresh_id,
        tree::{
            form::{Choices, Took},
            task::{self as dialog, NewTask, Source, TaskAction, Trouble},
        },
    },
    ui::{AgentMark, Symbol},
};
use togle_session::{
    InboxAccess, ProjectTaskAdd, TASK_NOTES_LIMIT, TASK_TITLE_LIMIT, TaskAccount,
    task_launch::{Offer, valid_prompt},
};

const PRIVATE: &str =
    "Private checklist on this phone. To use an agent, review a copy for a computer later.";
const PHONE: &str = "This phone only";
const CLOSED: &str = "This device is offline or access is off.";

/// The message that a task comes from, as it was when someone opened the form.
#[derive(Clone)]
pub(in crate::phone) struct Origin {
    /// Its computer, which also gets the task.
    pub host: String,
    /// The permission that opened it. A later one doesn't open this form.
    pub access: InboxAccess,
    pub subject: String,
    pub symbol: Symbol,
    /// The name of its account.
    pub account: String,
    /// What the suggestion of the same message is called.
    pub suggestion: String,
    /// Its computer has a task of it already.
    pub taken: bool,
}

#[derive(Clone, Default)]
pub(super) struct Form {
    name: String,
    details: String,
    /// The computer, by its host. Without one the task stays on this phone.
    device: Option<String>,
    /// The form has its first place. From then on only a person moves it.
    placed: bool,
    account: TaskAccount,
    agent: bool,
    /// The key of the agent profile.
    profile: Option<String>,
    /// The to-do that went to a computer, until that computer has it.
    sent: Option<(String, ProjectTaskAdd)>,
    problem: Option<String>,
    origin: Option<Origin>,
    /// The message went away while the form was open. It stays closed to the
    /// form, also when this phone may open it again.
    gone: bool,
}

impl Form {
    /// The form as someone sent it, with what went wrong.
    pub(super) fn again(mut self, problem: &str) -> Self {
        self.problem = Some(problem.to_owned());
        self
    }

    /// A new task that starts with these words as its name.
    pub(super) fn named(name: String, account: Option<&str>) -> Self {
        Self {
            name,
            account: TaskAccount::named(account.unwrap_or_default()),
            ..Self::default()
        }
    }

    /// A task that comes from a message, with its subject as the name.
    pub(super) fn from_message(origin: Origin) -> Self {
        Self {
            name: super::shared::task_title(&origin.subject),
            device: Some(origin.host.clone()),
            placed: true,
            account: TaskAccount::named(&origin.account),
            origin: Some(origin),
            ..Self::default()
        }
    }

    pub(super) fn origin(&self) -> Option<&Origin> {
        self.origin.as_ref()
    }

    /// Compares the message with what its computer shares now. Returns whether
    /// it just went away.
    pub(super) fn check(&mut self, shares: impl Fn(&str, &InboxAccess) -> bool) -> bool {
        let lost = |from: &Origin| !shares(&from.host, &from.access);
        let lost = !self.gone && self.origin.as_ref().is_some_and(lost);
        self.gone |= lost;
        lost
    }

    /// The computer has a task of the message already.
    pub(super) fn is_taken(&mut self) {
        self.sent = None;
        if let Some(origin) = &mut self.origin {
            origin.taken = true;
        }
    }

    /// Whether it sent the to-do with this key.
    pub(super) fn sent(&self, key: &str) -> bool {
        self.sent.as_ref().is_some_and(|(_, add)| add.key == key)
    }

    /// The to-do for a computer. The same words keep their key, so sending
    /// them again after a lost answer adds nothing.
    fn todo_for(&mut self, host: &str, grant: &str) -> ProjectTaskAdd {
        let mut add = ProjectTaskAdd {
            grant: grant.into(),
            key: String::new(),
            title: self.name.trim().to_owned(),
            notes: self.details.trim().to_owned(),
            account: self.account,
            source: self.origin.as_ref().map(|from| from.access.clone()),
        };
        let same = self.sent.as_ref().filter(|(to, old)| {
            to == host
                && (&old.title, &old.notes, old.account) == (&add.title, &add.notes, add.account)
        });
        add.key = same.map_or_else(fresh_id, |(_, old)| old.key.clone());
        self.sent = Some((host.into(), add.clone()));
        add
    }
}

/// Whether an agent starts on the task, and why that cannot change.
fn agent(report: &Report<'_>, wanted: bool) -> (bool, Option<String>) {
    let name = report.name;
    let ready = |offer: &Offer| !offer.profiles.is_empty();
    match (&report.tasks.task_add, &report.tasks.task_start) {
        (Some(_), Some(offer)) if ready(offer) => (wanted, None),
        (None, Some(offer)) if ready(offer) => {
            let words = format!("Update Togle on {name} to add a task without an agent.");
            (true, Some(words))
        }
        (_, Some(_)) => (false, Some(format!("No agent is available on {name}."))),
        (_, None) => {
            let words = format!("Allow new tasks for this phone on {name} to start an agent.");
            (false, Some(words))
        }
    }
}

/// Why the words can't go to the computer as they are.
fn too_long(title: &str, details: &str) -> Option<&'static str> {
    if title.chars().count() > TASK_TITLE_LIMIT {
        Some("Use a shorter task name.")
    } else if details.len() > TASK_NOTES_LIMIT {
        Some("Use shorter details.")
    } else {
        None
    }
}

/// Draws the form while it is open. Returns where a task for a computer goes.
pub(super) fn show(
    view: &mut TaskList,
    ctx: &egui::Context,
    feeds: &Feeds,
    personal: Option<&mut PersonalTasks>,
    save: &mut impl FnMut(&str) -> bool,
) -> Option<Navigation> {
    let mut draft = view.new_task.take()?;
    if draft.gone {
        if !dialog::source_gone(ctx) {
            view.new_task = Some(draft);
        }
        return None;
    }
    let from = draft.origin.clone();
    let reports = feeds.reports();
    let adds = |report: &Report<'_>| report.tasks.task_add.is_some();
    let computers: Vec<_> = reports
        .iter()
        .filter(|report| {
            let tasks = report.tasks;
            match &from {
                Some(from) => report.device == from.host && adds(report),
                None => {
                    adds(report) || tasks.task_start.is_some() || tasks.schedule_setup.is_some()
                }
            }
        })
        .collect();
    if !draft.placed {
        let mut offers = computers.iter();
        let first = offers.find(|report| !report.offline && adds(report));
        draft.device = first.map(|report| report.device.to_owned());
        draft.placed = true;
    }
    let at = draft
        .device
        .as_ref()
        .and_then(|device| computers.iter().position(|one| one.device == device));
    if at.is_none() && from.is_none() {
        draft.device = None;
    }
    let report = at.map(|at| computers[at]);
    let schedules = reports.iter().any(|one| one.tasks.schedule_setup.is_some());
    if schedules {
        dialog::scheduling(ctx);
    }
    let timed = schedules && report.is_some() && from.is_none() && dialog::timed(&draft.name);
    let (with_agent, fixed) = match (&from, report) {
        // The request that starts an agent has no place for a message.
        (Some(_), _) => {
            let words = "This phone adds the task without an agent.";
            (false, Some(words.to_owned()))
        }
        (None, Some(report)) => agent(report, draft.agent),
        (None, None) => (false, None),
    };
    let offer = report.and_then(|report| report.tasks.task_start.as_ref());
    let offer = offer.filter(|_| with_agent);
    if let Some(offer) = offer
        && draft.profile.is_none()
    {
        draft.profile = offer.profiles.first().map(|one| one.key.clone());
    }
    let chosen = offer.and_then(|offer| {
        let mut profiles = offer.profiles.iter();
        profiles.position(|one| Some(&one.key) == draft.profile.as_ref())
    });

    let title = draft.name.trim().to_owned();
    let details = draft.details.trim().to_owned();
    let words = match details.as_str() {
        "" => title.clone(),
        details => format!("{title}\n{details}"),
    };
    let mut notes = Vec::new();
    let ready = match report {
        None if from.is_some() => false,
        None => valid_title(&title) && personal.as_deref().is_some_and(PersonalTasks::available),
        Some(_) if timed => true,
        Some(report) if with_agent => {
            if !title.is_empty() && !valid_prompt(&words) {
                notes.push(
                    "Use a message of up to 4,000 characters without slash commands or control \
                     codes."
                        .to_owned(),
                );
            }
            let agent = offer.zip(chosen).map(|(offer, at)| &offer.profiles[at]);
            if let Some(agent) = agent {
                let name = &agent.name;
                notes.push(format!(
                    "{name} starts in a new terminal. Usage may be billed to this profile."
                ));
            }
            !report.offline && agent.is_some() && valid_prompt(&words)
        }
        Some(report) => {
            let long = too_long(&title, &details);
            notes.extend(long.map(str::to_owned));
            !report.offline && adds(report) && !title.is_empty() && long.is_none()
        }
    };
    let taken = from.as_ref().is_some_and(|from| from.taken);
    if taken {
        notes.push("This source is already linked to a task.".to_owned());
    }
    let ready = ready && !taken;
    notes.extend(draft.problem.clone());
    if draft.sent.is_some() && !feeds.saving() {
        let failed = "The computer didn’t confirm the task. Try again.";
        notes.push(feeds.error.clone().unwrap_or_else(|| failed.to_owned()));
    }
    let closed = match (report, &from) {
        (Some(report), _) => report.offline.then(|| CLOSED.to_owned()),
        // The first answer of this computer is still on its way.
        (None, Some(from)) if feeds.unread(&from.host) => None,
        (None, Some(from)) => {
            let mut every = reports.iter();
            let old = every.find(|one| one.device == from.host && one.tasks.task_start.is_some());
            let words = old.map(|one| format!("Update Togle on {} to add it there.", one.name));
            Some(words.unwrap_or_else(|| CLOSED.to_owned()))
        }
        (None, None) => None,
    };
    let trouble = closed.map(|words| Trouble {
        words,
        offer: Some("Check devices".into()),
    });
    let runs = timed.then(|| {
        let preferred = draft.device.as_deref();
        let found = sentence::destination(feeds, &title, draft.account, preferred);
        found.unwrap_or_else(|| "Check computer name".to_owned())
    });
    let empty = || Choices::new(Vec::<String>::new(), None);
    let devices = match &from {
        // The task stays with its message.
        Some(from) => {
            let mut every = feeds.members();
            let name = every
                .find(|one| one.device == from.host)
                .map(|one| one.name);
            Choices::new(name, Some(0))
        }
        None => {
            let options = computers.iter().map(|one| one.name);
            let options = options.chain(std::iter::once(PHONE));
            Choices::new(options, Some(at.unwrap_or(computers.len())))
        }
    };
    let account = TaskAccount::ALL
        .iter()
        .position(|one| *one == draft.account);
    let mut page = NewTask {
        title: "New task",
        review: None,
        name: &mut draft.name,
        details: &mut draft.details,
        asks: false,
        attach: false,
        files: Vec::new(),
        sources: Vec::from_iter(from.as_ref().map(|from| Source {
            symbol: from.symbol,
            words: from.subject.clone(),
            account: Some(from.account.clone()),
            remove: None,
        })),
        devices,
        // An agent has the account of its profile.
        accounts: if (report.is_some() || from.is_some()) && !with_agent {
            Choices::new(TaskAccount::ALL.map(TaskAccount::label), account)
        } else {
            empty()
        },
        any_account: from.is_none(),
        home: String::new(),
        runs,
        kept: (report.is_none() && from.is_none()).then(|| PRIVATE.to_owned()),
        agent: with_agent,
        later: false,
        fixed,
        groups: empty(),
        group: None,
        master: None,
        folder: &mut offer.map_or_else(String::new, |offer| offer.folder.clone()),
        settled: true,
        path: String::new(),
        folders: empty(),
        shelves: empty(),
        agents: offer.map_or_else(empty, |offer| {
            Choices::new(offer.profiles.iter().map(|one| &one.name), chosen)
        }),
        mark: offer
            .and_then(|offer| offer.profiles.get(chosen?))
            .and_then(|one| AgentMark::reported(&one.agent)),
        notes,
        trouble,
        clear: false,
        ready,
        waits: feeds.saving(),
        verb: if with_agent {
            "Create and start"
        } else {
            "Create task"
        }
        .into(),
    };
    let actions = dialog::show(ctx, &mut page);
    for action in actions {
        match action {
            TaskAction::Device(Took::One(index)) if from.is_none() => {
                draft.device = computers.get(index).map(|one| one.device.to_owned());
                draft.profile = None;
                draft.sent = None;
                draft.problem = None;
            }
            TaskAction::Account(Took::One(index)) => {
                if let Some(account) = TaskAccount::ALL.get(index) {
                    draft.account = *account;
                }
            }
            TaskAction::Agent => draft.agent = !with_agent,
            TaskAction::Profile(Took::One(index)) => {
                let profile = offer.and_then(|offer| offer.profiles.get(index));
                draft.profile = profile.map(|one| one.key.clone());
            }
            TaskAction::Repair => {
                view.new_task = Some(draft);
                return Some(Navigation::Devices);
            }
            TaskAction::Close => return None,
            TaskAction::Schedule => {
                let preferred = draft.device.as_deref();
                match sentence::plan(feeds, &title, &details, draft.account, preferred) {
                    Ok(planned) => {
                        view.apply_tab(Tab::Scheduled);
                        view.sent = Some(Sent::Form {
                            form: Box::new(draft),
                            receipt: planned.receipt.line,
                        });
                        let change = Edit::Create(Box::new(planned.create));
                        return Some(Navigation::Change(planned.device, change));
                    }
                    Err(problem) => {
                        draft.problem = Some(problem);
                        view.new_task = Some(draft);
                        return None;
                    }
                }
            }
            TaskAction::Start if !ready => {}
            TaskAction::Start => {
                ctx.request_repaint();
                let Some(report) = report else {
                    let list = personal.map(|list| list.add_title(&title, None, &mut *save));
                    if list == Some(true) {
                        view.folded.remove("Open");
                        view.query.clear();
                        view.searching = false;
                        return None;
                    }
                    let failed = "Could not save the task on this phone. Try again.";
                    draft.problem = Some(failed.into());
                    view.new_task = Some(draft);
                    return None;
                };
                if let Some((offer, at)) = offer.zip(chosen) {
                    let profile = &offer.profiles[at].key;
                    return view.launcher.start(&words, report.device, offer, profile);
                }
                let Some(target) = &report.tasks.task_add else {
                    break;
                };
                draft.problem = None;
                let add = draft.todo_for(report.device, &target.grant);
                view.new_task = Some(draft);
                let change = Edit::Add(Box::new(add));
                return Some(Navigation::Change(report.device.into(), change));
            }
            _ => {}
        }
    }
    view.new_task = Some(draft);
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::phone::ProjectTasks;

    fn report(tasks: &ProjectTasks) -> Report<'_> {
        Report {
            device: "pc",
            name: "Studio PC",
            tasks,
            server: false,
            offline: false,
            suggestions: &[],
            suggestions_due: false,
            suggestions_failed: false,
        }
    }

    fn letter() -> Origin {
        let target = togle_session::InboxTarget {
            job: 7,
            version: 1,
            update: None,
        };
        Origin {
            host: "pc".into(),
            access: InboxAccess {
                grant: "first".into(),
                target,
            },
            subject: "Can we ship\non Friday? ".into(),
            symbol: Symbol::Mail,
            account: "Personal".into(),
            suggestion: "s".into(),
            taken: false,
        }
    }

    #[test]
    fn a_task_from_a_message_takes_its_words_account_and_permission_along() {
        let mut form = Form::from_message(letter());
        let add = form.todo_for("pc", "a");
        assert_eq!(add.title, "Can we ship on Friday?");
        assert_eq!(add.account, TaskAccount::Personal);
        assert_eq!(add.source, Some(letter().access));
    }

    #[test]
    fn a_message_that_went_away_stays_closed_to_its_form() {
        let mut form = Form::from_message(letter());
        let with = |grant: &'static str| {
            move |host: &str, access: &InboxAccess| host == "pc" && access.grant == grant
        };
        assert!(!form.check(with("first")) && !form.gone);
        // Sharing again is a new permission.
        assert!(form.check(with("second")) && form.gone);
        // Not even the old one opens it once more.
        assert!(!form.check(with("first")) && form.gone);
        // A form without a message has nothing to lose.
        let mut plain = Form::named("Check".into(), None);
        assert!(!plain.check(|_, _| false) && !plain.gone);
    }

    #[test]
    fn a_lost_answer_keeps_the_key_and_other_words_get_a_new_one() {
        let mut form = Form::named("Check the launch copy ".into(), None);
        let first = form.todo_for("pc", "a");
        assert_eq!(first.title, "Check the launch copy");
        assert!(form.sent(&first.key));
        assert_eq!(form.todo_for("pc", "b").key, first.key);
        form.details = "Before noon".into();
        let second = form.todo_for("pc", "b");
        assert_ne!(second.key, first.key);
        assert!(!form.sent(&first.key));
        assert_ne!(form.todo_for("server", "b").key, second.key);
    }

    #[test]
    fn words_from_another_page_never_replace_an_open_form() {
        let ctx = egui::Context::default();
        let write = |title: &str| super::super::write_task_titled(&ctx, None, title.into(), None);
        assert!(write("Call the landlord"));
        // The page that sent these keeps them.
        assert!(!write("Check exports"));
        let form = TaskList::load(&ctx, None).new_task.expect("the open form");
        assert_eq!(form.name, "Call the landlord");
    }

    /// JOB-03: a form without an answer waits for the one that is open now.
    #[test]
    fn a_form_that_became_no_schedule_comes_back_after_the_open_one() {
        let named = |name: &str| Form::named(name.into(), None);
        let mut view = TaskList {
            sent: Some(Sent::Form {
                form: Box::new(named("Review builds every day at 9 AM")),
                receipt: "Every day at 09:00 UTC · Studio PC".into(),
            }),
            new_task: Some(named("Call the landlord")),
            ..TaskList::default()
        };
        let mut feeds = Feeds::default();
        feeds.error = Some("Studio PC did not answer.".into());
        view.give_back(&feeds);
        let open = |view: &TaskList| {
            let form = view.new_task.as_ref().expect("an open form");
            (form.name.clone(), form.problem.clone())
        };
        assert_eq!(open(&view), ("Call the landlord".into(), None));
        view.new_task = None;
        view.give_back(&feeds);
        let (name, problem) = open(&view);
        assert_eq!(name, "Review builds every day at 9 AM");
        assert_eq!(problem, feeds.error);
        assert!(view.said.is_none());
    }

    #[test]
    fn an_agent_starts_only_when_someone_wants_it_and_the_computer_offers_one() {
        let read = |value| serde_json::from_value::<ProjectTasks>(value).unwrap();
        let add = serde_json::json!({"grant": "e".repeat(32)});
        let start = |profiles: serde_json::Value| {
            serde_json::json!({
                "grant": "a".repeat(64), "folder": "storefront", "profiles": profiles,
            })
        };
        let codex = serde_json::json!([{"key": "b".repeat(64), "name": "Codex"}]);
        let both = read(serde_json::json!({
            "tasks": [], "scheduled": [], "task_add": add, "task_start": start(codex.clone()),
        }));
        assert_eq!(agent(&report(&both), false), (false, None));
        assert_eq!(agent(&report(&both), true), (true, None));
        // A computer from before to-dos can only start an agent.
        let older = read(serde_json::json!({
            "tasks": [], "scheduled": [], "task_start": start(codex),
        }));
        let (starts, why) = agent(&report(&older), false);
        assert!(starts && why.unwrap().starts_with("Update Togle on Studio PC"));
        let bare = read(serde_json::json!({
            "tasks": [], "scheduled": [], "task_add": add,
            "task_start": start(serde_json::json!([])),
        }));
        let closed = read(serde_json::json!({"tasks": [], "scheduled": [], "task_add": add}));
        for tasks in [&bare, &closed] {
            let (starts, why) = agent(&report(tasks), true);
            assert!(!starts && why.is_some());
        }
    }
}
