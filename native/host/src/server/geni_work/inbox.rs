//! What the connected inboxes brought, and checks that run now or on a
//! schedule. An agent reads the mail. Nothing is ever sent.
use super::{
    Host, Need, Question, Step,
    log::Note,
    registry::{Args, Operation, change, open, read},
    review::{self, Change, Draft},
    schedules::When,
    told,
};
use crate::credentials::redacted;
use anyhow::Result;
use serde_json::{Value, json};
use togle_session::{
    Action, InboxCommand, InboxDiscussion, InboxItem, InboxRole, InboxTarget, InboxUpdateRef,
    Reply, ScheduledJob, Service, ServiceRows,
    geni_work::{CHANGED, Fact, Place, Show},
};

const MOST: usize = 25;
const NONE: &str = "No inbox is connected. Set up email, Slack, Jira or GitHub first.";
const WRONG: &str = "Use an inbox ID from inbox_list.";

pub(super) const OPERATIONS: &[Operation] = &[
    read(
        "inbox.list",
        "List what the connected inboxes found, urgent items first",
        Need::Inbox,
        "query?",
        list,
    ),
    read(
        "inbox.read",
        "Read one inbox item with its next step, its draft reply and its discussion",
        Need::Inbox,
        "update",
        one,
    ),
    change(
        "inbox.setHandled",
        "Mark an inbox item as handled in Togle, or as open again",
        Need::Owner,
        "update handled",
        set_handled,
    ),
    change(
        "inbox.todo",
        "Add a to-do from an inbox item",
        Need::Owner,
        "update",
        todo,
    ),
    change(
        "inbox.check",
        "Check the connected inboxes now, or at a time once, daily or on weekdays",
        Need::Owner,
        "day? time? repeat?",
        |host, question, args| {
            let when = ["day", "time", "repeat"]
                .iter()
                .any(|name| args.given(name).is_some())
                .then(|| host.when(args))
                .transpose()?;
            host.inbox_check(question, when)
        },
    ),
    open(
        "inbox.open",
        "Open the inbox",
        Need::Inbox,
        "",
        |_, _, _| Ok(Show::open(Place::Inbox)),
    ),
];

/// One line that an inbox check found.
pub(super) struct Found {
    pub job: ScheduledJob,
    pub at: InboxUpdateRef,
    pub item: InboxItem,
}

impl Host {
    pub(super) fn inbox_jobs(&self, question: &Question) -> Vec<ScheduledJob> {
        let mut jobs = self.workspace.scheduled_jobs(crate::workspace::now()).jobs;
        jobs.retain(|job| {
            #[cfg(feature = "reach-setup")]
            if let Some(folder) = question.viewer.folder()
                && !crate::reach_setup::shares(folder, &job.schedule.folder)
            {
                return false;
            }
            let _ = question;
            job.schedule.service.is_some_and(Service::is_inbox)
        });
        jobs
    }

    /// Open items first, and among them the urgent ones.
    pub(super) fn inbox_items(&self, question: &Question) -> Vec<Found> {
        let mut found = Vec::new();
        for job in self.inbox_jobs(question) {
            for report in self.workspace.service_report(job.id) {
                let ServiceRows::Inbox { items } = report.rows else {
                    continue;
                };
                for (index, item) in items.into_iter().enumerate() {
                    found.push(Found {
                        at: InboxUpdateRef {
                            job: job.id,
                            checked_at: report.updated_at,
                            published_run: report.published_run,
                            index,
                            version: item.state_version,
                        },
                        job: job.clone(),
                        item,
                    });
                }
            }
        }
        let now = crate::workspace::now();
        found.sort_by_key(|row| {
            let newest = std::cmp::Reverse(row.at.checked_at);
            (
                !row.item.is_open(now),
                !row.item.urgent,
                newest,
                row.at.index,
            )
        });
        found
    }

    fn inbox_item(&self, question: &Question, args: &Args<'_>) -> Result<Found> {
        let at = Question::at(&question.inbox, 'I', args.text("update"))
            .map(|at| question.inbox[at])
            .ok_or_else(|| told(WRONG))?;
        self.inbox_items(question)
            .into_iter()
            .find(|row| row.at == at)
            .ok_or_else(|| told("This inbox item changed. Read inbox_list again."))
    }

    /// `/inbox`: the connected checks run now, or get a new time.
    pub(super) fn inbox_check(
        &mut self,
        question: &mut Question,
        when: Option<When>,
    ) -> Result<Draft> {
        let jobs = self.inbox_jobs(question);
        if jobs.is_empty() {
            question.show = Some(Show::open(Place::EmailSetup));
            return Err(told(NONE));
        }
        let idle = |job: &&ScheduledJob| !job.latest.as_ref().is_some_and(|run| run.state.active());
        let ready: Vec<_> = jobs.iter().filter(idle).collect();
        if ready.is_empty() {
            return Err(told("The inbox check runs already."));
        }
        let title = if when.is_some() {
            "Schedule inbox check"
        } else {
            "Check inbox"
        };
        let button = if when.is_some() {
            "Review schedule"
        } else {
            "Review agent call"
        };
        let mut review = review::review(title, button, &crate::computer::label());
        for job in &ready {
            let service = job.schedule.service.map_or("Inbox", Service::label);
            let agent = self.agent_name(&job.schedule.profile);
            review.facts.push(Fact::new(service, agent));
        }
        if let Some(when) = &when {
            review.facts.push(Fact::new("When", when.label()));
            review.facts.push(Fact::new("Next", when.next()));
        }
        review.notes = vec![
            "The agent looks for urgent decisions and deadlines and drafts replies. Nothing will be sent."
                .into(),
        ];
        if when.is_some() && ready.iter().any(|job| !job.enabled) {
            review
                .notes
                .push("A paused check stays paused. Resume it in Scheduled jobs.".into());
        }
        let actions = ready
            .iter()
            .map(|job| match &when {
                None => Action::RunScheduledJob {
                    id: job.id,
                    version: job.version,
                },
                Some(when) => {
                    let mut schedule = job.schedule.clone();
                    schedule.first_day.clone_from(&when.day);
                    schedule.time.clone_from(&when.time);
                    schedule.timezone.clone_from(&when.timezone);
                    schedule.repeat = when.repeat;
                    Action::SaveScheduledJob {
                        id: Some(job.id),
                        version: Some(job.version),
                        schedule,
                    }
                }
            })
            .collect();
        let (label, done) = if when.is_some() {
            ("Scheduled the inbox check", "Inbox check scheduled.")
        } else {
            (
                "Checked the inbox",
                "The inbox check started. Its results appear in Inbox.",
            )
        };
        let detail = when.map_or_else(|| "Run now".into(), |when| when.label());
        let note = Note::new(label, detail).at(Show::open(Place::Inbox));
        Ok(review::action(
            review,
            Need::Owner,
            done,
            Some(note),
            actions,
        ))
    }
}

pub(super) fn line(index: usize, row: &Found) -> Value {
    json!({
        "id": format!("I{}", index + 1),
        "title": redacted(&row.item.title, 140),
        "from": row.item.sender.as_ref().map(|sender| redacted(sender, 60)),
        "due": row.item.due,
        "urgent": row.item.urgent,
        "handled": row.item.handled,
        "snoozed": row.item.sleeps(crate::workspace::now()),
        "next": redacted(&row.item.next, 160),
        "source": row.job.schedule.service.map(Service::label),
    })
}

/// Numbers the items of this question, I1 first.
pub(super) fn remember(question: &mut Question, found: &[Found]) {
    question.inbox = found.iter().take(MOST).map(|row| row.at).collect();
}

fn list(host: &mut Host, question: &mut Question, args: &Args<'_>) -> Result<Step<Value>> {
    if host.inbox_jobs(question).is_empty() {
        return Ok(Step::Done(json!(NONE)));
    }
    let found = host.inbox_items(question);
    remember(question, &found);
    let query = args.text("query").to_lowercase();
    let list: Vec<_> = found
        .iter()
        .take(MOST)
        .enumerate()
        .filter(|(_, row)| {
            let sender = row.item.sender.as_deref().unwrap_or_default();
            let text = format!("{} {sender} {}", row.item.title, row.item.next).to_lowercase();
            query.split_whitespace().all(|word| text.contains(word))
        })
        .map(|(index, row)| line(index, row))
        .collect();
    Ok(Step::Done(if list.is_empty() {
        json!("No matching inbox items.")
    } else {
        json!(list)
    }))
}

fn one(host: &mut Host, question: &mut Question, args: &Args<'_>) -> Result<Step<Value>> {
    let row = host.inbox_item(question, args)?;
    let index = Question::at(&question.inbox, 'I', args.text("update")).unwrap_or_default();
    let mut page = line(index, &row);
    page["next"] = json!(redacted(&row.item.next, 600));
    page["draftReply"] = json!(row.item.draft.as_ref().map(|text| redacted(text, 1_500)));
    if question.viewer.phone().is_none()
        && let Ok(discussion) = host.discussion(question, &row)
    {
        let turns: Vec<_> = discussion
            .turns
            .iter()
            .rev()
            .take(6)
            .rev()
            .map(|turn| {
                let user = turn.role == InboxRole::Question;
                json!({"from": if user {"user"} else {"agent"}, "text": redacted(&turn.text, 400)})
            })
            .collect();
        page["discussion"] = json!(turns);
        page["hasToDo"] = json!(discussion.task.is_some());
    }
    Ok(Step::Done(page))
}

impl Host {
    fn discussion(&mut self, question: &Question, row: &Found) -> Result<InboxDiscussion> {
        let action = Action::Inbox {
            target: target(row),
            command: InboxCommand::Read,
        };
        match self.request(question.viewer.client(), action)? {
            Reply::InboxDiscussion(discussion) => Ok(discussion),
            _ => Err(told(CHANGED)),
        }
    }
}

fn target(row: &Found) -> InboxTarget {
    InboxTarget {
        job: row.job.id,
        version: row.job.version,
        update: Some(row.at),
    }
}

fn set_handled(host: &mut Host, question: &mut Question, args: &Args<'_>) -> Result<Draft> {
    let row = host.inbox_item(question, args)?;
    let handled = args.flag("handled") == Some(true);
    if row.item.handled == handled {
        return Err(told(if handled {
            "This item is already handled."
        } else {
            "This item is already open."
        }));
    }
    let title = if handled {
        "Mark as handled"
    } else {
        "Open again"
    };
    let mut review = review::review(title, "Review inbox item", &crate::computer::label());
    let name = redacted(&row.item.title, 160);
    review.facts = vec![Fact::new("Item", &name)];
    review.notes = vec!["This changes Togle only, not the mailbox.".into()];
    let label = if handled {
        "Handled an inbox item"
    } else {
        "Opened an inbox item"
    };
    let action = Action::SetInboxHandled {
        update: row.at,
        handled,
    };
    Ok(review::action(
        review,
        Need::Owner,
        "Inbox updated.",
        Some(Note::new(label, name).at(Show::open(Place::Inbox))),
        vec![action],
    ))
}

fn todo(host: &mut Host, question: &mut Question, args: &Args<'_>) -> Result<Draft> {
    let row = host.inbox_item(question, args)?;
    let discussion = host.discussion(question, &row)?;
    if discussion.task.is_some() {
        return Err(told("This item has a to-do already."));
    }
    let mut review = review::review("Add a to-do", "Review to-do", &crate::computer::label());
    let name = redacted(&row.item.title, 160);
    review.facts = vec![
        Fact::new("Item", &name),
        Fact::new("Next", redacted(&row.item.next, 240)),
    ];
    review.confirm = "Add to-do".into();
    let action = Action::Inbox {
        target: target(&row),
        command: InboxCommand::CreateTask {
            revision: discussion.revision,
            title: None,
        },
    };
    let note = Note::new("Updated Tasks", name).at(Show::open(Place::Todo));
    Ok(Draft {
        review,
        change: Change::Actions(vec![action]),
        done: "To-do added.".into(),
        note: Some(note),
        need: Need::Owner,
    })
}
