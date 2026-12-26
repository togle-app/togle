//! Shared task actions. Every row is scoped to a particular
//! host even if the same numeric task ID is visible on another computer.
use super::{
    super::task_feeds::UNCONFIRMED, Feeds, Navigation, PersonalTasks, Report, title_matches,
    valid_title,
};
use eframe::egui;
use togle_native_terminal::{
    pages::{
        accounts::account,
        choices::{About, Choice, choose},
        tree::ask::{self, Answer, Ask},
    },
    ui::{ProjectTaskEditor, Symbol, group::service_named},
};
use togle_session::{
    InboxAccess, PairedProjectTask, ProjectTaskAdd, ProjectTaskChange, Service, TASK_TITLE_LIMIT,
};

#[derive(Default, Clone)]
pub(super) struct SharedReview {
    pub(super) selected: Option<(String, u64)>,
    pub editor: ProjectTaskEditor,
    /// The name went out. It stays in its field until the computer shows it.
    sent: bool,
    /// Why the computer doesn't show it.
    problem: Option<String>,
}

/// What someone chooses from the menu of a shared task.
enum Act {
    Agent(String),
    Rename,
    Close,
}

impl SharedReview {
    /// What else someone can do with a task of a computer: rename it, or open
    /// one of its agents. `open` says that someone asked for it.
    pub fn review<'a>(
        &mut self,
        ctx: &egui::Context,
        id: egui::Id,
        feeds: &Feeds,
        agent: impl Fn(&str, &str) -> Option<&'a str>,
        open: &mut bool,
    ) -> Option<Navigation> {
        let (device, task_id) = self.selected.clone()?;
        // A Dev checkpoint stores the device and ID only. Wait for the
        // first fresh report before deciding whether the review is valid.
        if !feeds.checked(&device) && !self.editor.editing() {
            return None;
        }
        let Some(row) = feeds
            .reports()
            .iter()
            .flat_map(|report| report.rows())
            .find(|row| row.device == device && row.task.id == task_id)
        else {
            *self = Self::default();
            return None;
        };
        if !*open {
            return None;
        }
        self.editor.reconcile(&device, row.task);
        if self.renamed(feeds, &device, row.task) {
            *open = false;
            return None;
        }
        if self.editor.editing() {
            return self.rename(ctx, &device, row.task, feeds.saving(), open);
        }
        let mut choices: Vec<_> = row
            .task
            .agents
            .iter()
            .filter_map(|key| {
                let name = agent(&device, key)?;
                let open = Act::Agent(key.clone());
                Some(Choice::new(Symbol::ArrowNe, "Open agent", open).note(name))
            })
            .collect();
        let gone = choices.is_empty() && !row.task.agents.is_empty();
        let revision = row.task.revision.as_ref();
        if revision.is_some_and(|revision| revision.can_rename) {
            let rename = Choice::new(Symbol::Pencil, "Rename task", Act::Rename);
            choices.push(rename.enabled(!feeds.saving()));
        }
        let mut words = format!("Shared by {}", row.name);
        if revision.is_none() {
            words.push_str(" · Read only");
        }
        let about = About {
            title: "Task options",
            words: &words,
            problem: gone.then_some("The linked agent is unavailable."),
        };
        let id = id.with(("task-review", &device, task_id));
        match choose(ctx, id, about, choices, Act::Close)? {
            Act::Agent(session) => {
                *open = false;
                let host = device;
                Some(Navigation::OpenSession(super::SessionLink {
                    host,
                    session,
                }))
            }
            Act::Rename => {
                self.editor.begin_rename(&device, row.task);
                self.sent = false;
                self.problem = None;
                ctx.request_repaint();
                None
            }
            Act::Close => {
                *open = false;
                None
            }
        }
    }

    /// Whether the computer has the name that went out. It can also show it
    /// after its answer got lost.
    fn renamed(&mut self, feeds: &Feeds, device: &str, task: &PairedProjectTask) -> bool {
        if feeds.saving() || !self.sent && self.problem.is_none() {
            return false;
        }
        let Some((name, changed)) = self.editor.name(task) else {
            return false;
        };
        if changed && name.trim() == task.title {
            self.editor.clear();
            return true;
        }
        if self.sent {
            let silent = feeds.checked(device) && !changed;
            let unknown = || silent.then(|| UNCONFIRMED.to_owned());
            self.problem = feeds.error.clone().or_else(unknown);
            self.sent = self.problem.is_none() && !changed;
        }
        false
    }

    /// Someone confirms the name in the field.
    fn confirm(&mut self, task: &PairedProjectTask) -> Option<ProjectTaskChange> {
        let change = self.editor.confirm(task);
        self.problem = None;
        self.sent = change.is_some();
        change
    }

    /// Another name for the task. One that changed since then takes one more
    /// look before anything goes out.
    fn rename(
        &mut self,
        ctx: &egui::Context,
        device: &str,
        task: &PairedProjectTask,
        saving: bool,
        open: &mut bool,
    ) -> Option<Navigation> {
        let (name, changed) = self.editor.name(task)?;
        let name = std::mem::take(name);
        let mut page = Ask {
            title: "Rename task".into(),
            words: match () {
                () if self.sent => "Saving…".into(),
                () if changed => format!("It is called “{}” now.", task.title),
                () => String::new(),
            },
            ready: !saving && !self.sent && valid_title(&name),
            field: Some(("Task name".into(), name)),
            yes: if changed { "Keep my name" } else { "Save" }.into(),
            danger: false,
            problem: changed
                .then(|| "The task changed. Check the name before you save.".into())
                .or_else(|| self.problem.clone()),
        };
        let answer = ask::show(ctx, &mut page);
        if let Some((name, _)) = self.editor.name(task) {
            *name = page.field.map(|(_, name)| name).unwrap_or_default();
        }
        match answer? {
            Answer::Yes => {
                let change = self.confirm(task);
                // The task had this name already.
                *open = self.editor.editing();
                change.map(|change| Navigation::Change(device.to_owned(), change.into()))
            }
            Answer::Close => {
                self.editor.clear();
                *open = false;
                None
            }
        }
    }
}

/// A follow-up from a paired Inbox that nobody added or dismissed yet.
pub(super) struct Idea {
    pub key: String,
    /// What to do, which becomes the title of the task.
    pub title: String,
    /// The message that it comes from.
    pub source: String,
    /// Where someone wrote it, when the computer names that.
    pub service: Option<Service>,
    /// Work or Personal, or the name that someone gave the account.
    pub account: String,
    sender: Option<String>,
    due: Option<String>,
    /// What opens the message, when this phone may read it.
    pub letter: Option<InboxAccess>,
    pub device: String,
    pub server: bool,
    /// Its computer, by its host.
    pub host: String,
    /// How to add it there, or why only this phone can keep it.
    pub there: Result<Box<ProjectTaskAdd>, String>,
}

impl Idea {
    /// Why Geni suggests it, in the words that a computer uses too.
    pub fn reason(&self) -> String {
        let from = self.sender.as_ref().map(|name| format!(" from {name}"));
        let within = self.service.map(|one| format!(" in {}", one.label()));
        let due = self.due.as_ref().map(|due| format!(" Due {due}."));
        format!(
            "This is the next step for “{}”{}{}.{}",
            self.source,
            from.unwrap_or_default(),
            within.unwrap_or_default(),
            due.unwrap_or_default()
        )
    }
}

/// The name of a task from words that can have line breaks: one line, no
/// longer than a computer takes.
pub(super) fn task_title(words: &str) -> String {
    let words = words.split(|one: char| one.is_whitespace() || one.is_control());
    let words: Vec<_> = words.filter(|word| !word.is_empty()).collect();
    let name: String = words.join(" ").chars().take(TASK_TITLE_LIMIT).collect();
    name.trim_end().to_owned()
}

/// What that computer has to take for this follow-up.
fn there(
    report: &Report<'_>,
    item: &togle_native_reach::ProjectInboxItem,
    key: &str,
    title: &str,
) -> Result<Box<ProjectTaskAdd>, String> {
    let name = report.name;
    let message = item.access.as_ref();
    let message = message.filter(|access| access.target.update.is_some());
    match (&report.tasks.task_add, message) {
        (Some(offer), Some(access)) => {
            Ok(Box::new(ProjectTaskAdd {
                grant: offer.grant.clone(),
                // The same suggestion is the same request, so it adds once.
                key: key.to_owned(),
                title: task_title(title),
                notes: String::new(),
                account: Default::default(),
                source: Some(access.clone()),
            }))
        }
        // It lets this phone start tasks, so only its version is in the way.
        (None, _) if report.tasks.task_start.is_some() => {
            Err(format!("Update Togle on {name} to add it there."))
        }
        _ => Err(format!(
            "To add it on {name}, allow this phone to add tasks and discuss the Inbox."
        )),
    }
}

/// The follow-ups that match, without the ones that someone decided.
pub(super) fn ideas(
    reports: &[&Report<'_>],
    query: &str,
    personal: Option<&PersonalTasks>,
) -> Vec<Idea> {
    let reviewed = personal.and_then(|personal| {
        let store = personal.data.as_ref()?;
        store
            .accounts
            .iter()
            .find(|list| list.scope == personal.scope)
    });
    let mut ideas = Vec::new();
    for report in reports {
        for item in report.suggestions {
            if !title_matches(&item.title, query) && !title_matches(&item.next, query) {
                continue;
            }
            let key = togle_native_reach::inbox_suggestion_key(item, report.device);
            if reviewed.is_some_and(|list| list.reviewed.contains(&key)) {
                continue;
            }
            let title = item.next.split_whitespace().collect::<Vec<_>>().join(" ");
            let service = service_named(&item.source);
            ideas.push(Idea {
                there: there(report, item, &key, &title),
                key,
                title,
                source: item.title.clone(),
                service,
                account: account(&item.source, service),
                sender: item.sender.clone(),
                due: item.due.clone(),
                letter: item.access.clone(),
                device: report.name.to_owned(),
                server: report.server,
                host: report.device.to_owned(),
            });
        }
    }
    ideas
}

/// What the list has to say about the computers that it could not ask.
pub(super) fn unasked(reports: &[&Report<'_>]) -> Option<String> {
    reports.iter().find_map(|report| {
        if report.suggestions_due {
            Some(format!("Checking {} for suggestions…", report.name))
        } else if report.suggestions_failed {
            Some(format!(
                "Couldn’t check Inbox on {}. Retrying…",
                report.name
            ))
        } else {
            None
        }
    })
}

/// Adds a follow-up to the tasks of this phone, or dismisses it. It does not
/// come back either way.
pub(super) fn decide(
    personal: &mut PersonalTasks,
    idea: &Idea,
    add: bool,
    save: &mut impl FnMut(&str) -> bool,
) -> bool {
    personal.edit(
        |list| {
            if add {
                if !valid_title(&idea.title) || !list.add(idea.title.clone(), false, None) {
                    return false;
                }
                if let Some(task) = list.items.first_mut() {
                    task.source = Some(idea.source.clone());
                }
            }
            remember(list, &idea.key);
            true
        },
        save,
    )
}

fn remember(list: &mut super::AccountTasks, key: &str) {
    list.reviewed.push(key.to_owned());
    if list.reviewed.len() > 512 {
        list.reviewed.remove(0);
    }
}

/// Its computer has it as a task, so it does not come back.
pub(super) fn settled(
    personal: &mut PersonalTasks,
    key: &str,
    save: impl FnOnce(&str) -> bool,
) -> bool {
    personal.edit(
        |list| {
            remember(list, key);
            true
        },
        save,
    )
}

#[cfg(test)]
mod tests {
    use super::{super::super::ProjectTasks, *};
    use togle_native_reach::ProjectInboxItem;
    use togle_session::{InboxAccess, InboxTarget, InboxUpdateRef, ProjectTaskOffer};

    #[test]
    fn a_new_name_stays_in_its_field_until_the_computer_shows_it() {
        let feeds = |title: &str, version: u64| {
            let report = serde_json::json!({
                "tasks": [{"id": 1, "title": title, "done": false, "revision":
                    {"version": version, "links": 1, "grant": "a".repeat(32), "can_rename": true}}],
                "scheduled": []
            });
            Feeds::fixture(serde_json::from_value(report).unwrap())
        };
        let task = |feeds: &Feeds| feeds.reports()[0].tasks.tasks[0].clone();
        let mut before = feeds("Check the copy", 1);
        let old = task(&before);
        let mut review = SharedReview::default();
        review.editor.begin_rename("desktop", &old);
        *review.editor.name(&old).unwrap().0 = "Check the launch copy".into();
        let change = review.confirm(&old).expect("a change");
        before.queue("desktop".into(), change);
        assert!(!review.renamed(&before, "desktop", &old));
        assert!(review.sent && review.problem.is_none());

        // It never went out. The name waits for another try.
        before.ask_again();
        assert!(!review.renamed(&before, "desktop", &old));
        let name = review.editor.name(&old).unwrap().0.clone();
        assert_eq!(name, "Check the launch copy");
        assert!(!review.sent && review.problem.is_some());
        assert_eq!(review.problem, before.error);

        // The computer shows it after the second try, or without one.
        let mut again = review.clone();
        assert!(again.confirm(&old).is_some());
        let after = feeds(&name, 2);
        for mut review in [review, again] {
            assert!(review.renamed(&after, "desktop", &task(&after)));
            assert!(!review.editor.editing());
        }
    }

    #[test]
    fn a_follow_up_goes_to_its_computer_only_with_both_rights() {
        let mut tasks = ProjectTasks {
            tasks: Vec::new(),
            scheduled: Vec::new(),
            schedule_setup: None,
            task_start: None,
            plans: None,
            task_add: Some(ProjectTaskOffer {
                grant: "a".repeat(32),
            }),
        };
        let mut letter = ProjectInboxItem {
            title: "Updated copy".into(),
            next: "Follow up with Sofia".into(),
            access: Some(InboxAccess {
                grant: "b".repeat(32),
                target: InboxTarget {
                    job: 1,
                    version: 1,
                    update: Some(InboxUpdateRef {
                        job: 1,
                        checked_at: 10,
                        published_run: Some(1),
                        index: 0,
                        version: 1,
                    }),
                },
            }),
            ..ProjectInboxItem::default()
        };
        let key = "c".repeat(64);
        let ask = |tasks: &ProjectTasks, letter: &ProjectInboxItem, title: &str| {
            let report = Report {
                device: "pc",
                name: "Studio PC",
                tasks,
                server: false,
                offline: false,
                suggestions: &[],
                suggestions_due: false,
                suggestions_failed: false,
            };
            there(&report, letter, &key, title)
        };
        let add = ask(&tasks, &letter, &letter.next).unwrap();
        assert!(add.valid() && add.source.is_some());
        let long = "word ".repeat(80);
        assert!(ask(&tasks, &letter, &long).unwrap().valid());
        // Without the right to discuss the Inbox, only the phone keeps it.
        letter.access = None;
        let why = ask(&tasks, &letter, "Follow up").unwrap_err();
        assert!(why.starts_with("To add it on Studio PC"), "{why}");
        tasks.task_add = None;
        assert!(ask(&tasks, &letter, "Follow up").is_err());
    }
}
