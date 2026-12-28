//! Project tasks are shared only while every linked session stays in scope.
//! A title or completion edit never overwrites notes or session links.
use super::{REQUEST_WINDOW, calendar_view, in_scope, inbox::Inbox, receipt, redacted, shares};
use crate::workspace::Workspace;
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::path::Path;
use togle_session::{
    PairedProjectTask, ProjectTaskChange, ProjectTaskEdit, ProjectTaskResult, ProjectTaskRevision,
    Session, Task, WorkspaceView,
};

pub(crate) struct ViewGrant {
    pub allowed: bool,
    pub terminal: bool,
    pub edit_epoch: Option<String>,
    pub schedule_epoch: Option<String>,
    /// The device may send invitations, so it reads what a letter asks for.
    pub meetings: bool,
}

pub(crate) fn request_id(request: &Value, now: u64) -> Result<&str> {
    let id = request["n"]
        .as_str()
        .filter(|n| receipt(n))
        .context("Invalid project request")?;
    let at = request["at"]
        .as_u64()
        .context("Missing project request time")?;
    ensure!(
        now.saturating_sub(at) <= REQUEST_WINDOW && at <= now.saturating_add(10_000),
        "The project request expired"
    );
    Ok(id)
}

pub(crate) fn shared_tasks<'a>(
    workspace: &Workspace,
    sessions: &'a [Session],
    folder: &'a crate::reach_setup::SharedFolder,
) -> impl Iterator<Item = Task> + 'a {
    // A phone put these into this folder, so they need no session.
    let copied: std::collections::BTreeSet<u64> = workspace
        .phone_tasks()
        .filter(|(_, place)| shares(folder, Path::new(place)))
        .map(|(id, _)| id)
        .collect();
    workspace
        .tasks()
        .into_iter()
        .filter(move |task| {
            (copied.contains(&task.id) || !task.sessions.is_empty())
                && task.sessions.iter().all(|id| {
                    sessions
                        .iter()
                        .any(|session| session.id == *id && in_scope(session, folder))
                })
        })
        .take(32)
}

/// A completed task still has a review, but it should not take an agent's
/// waiting badge away from Agents unless another open task refers to it.
pub(super) fn linked_tasks(
    workspace: &Workspace,
    sessions: &[Session],
    folder: &crate::reach_setup::SharedFolder,
) -> std::collections::BTreeMap<u64, bool> {
    let mut linked = std::collections::BTreeMap::new();
    for task in shared_tasks(workspace, sessions, folder) {
        if row(&task, None).is_none() {
            continue;
        }
        for id in task.sessions {
            *linked.entry(id).or_insert(false) |= !task.done;
        }
    }
    linked
}

fn row(task: &Task, epoch: Option<&str>) -> Option<PairedProjectTask> {
    let title = redacted(&task.title, 180);
    let revision = epoch
        .zip(task.links_version)
        .map(|(grant, links)| ProjectTaskRevision {
            version: task.version,
            links,
            grant: grant.into(),
            can_rename: task.title == title,
        });
    let row = PairedProjectTask {
        agents: Vec::new(),
        id: task.id,
        title,
        done: task.done,
        revision,
    };
    row.valid().then_some(row)
}

/// The shared schedules that a device gets, the newest ones when there are more
/// than one message holds.
pub(crate) fn shared_schedules<'a>(
    jobs: &'a [togle_session::ScheduledJob],
    folder: &crate::reach_setup::SharedFolder,
) -> Vec<&'a togle_session::ScheduledJob> {
    let mut jobs: Vec<_> = jobs
        .iter()
        .filter(|job| shared_schedule(job, folder))
        .collect();
    let over = jobs
        .len()
        .saturating_sub(togle_session::schedules::JOB_LIMIT);
    jobs.drain(..over);
    jobs
}

pub(crate) fn shared_schedule(
    job: &togle_session::ScheduledJob,
    folder: &crate::reach_setup::SharedFolder,
) -> bool {
    job.schedule.service.is_none()
        && job.schedule.meeting.is_none()
        && shares(folder, &job.schedule.folder)
}

pub fn project_report(
    workspace: &crate::workspace::Workspace,
    folder: &crate::reach_setup::SharedFolder,
    sessions: &[Session],
    grant: ViewGrant,
    now: u64,
    request: Value,
    view: WorkspaceView,
) -> Result<Value> {
    let id = request_id(&request, now)?;
    let allowed = grant.allowed;
    let kind = match view {
        WorkspaceView::Tasks => "project-tasks-report",
        WorkspaceView::Inbox => "project-inbox-report",
        WorkspaceView::Calendar => "project-calendar-report",
        WorkspaceView::TaskChanges
        | WorkspaceView::ScheduleControl
        | WorkspaceView::ScheduleCreation
        | WorkspaceView::TaskCreation
        | WorkspaceView::InboxChat
        | WorkspaceView::InboxAgents
        | WorkspaceView::GithubAgents
        | WorkspaceView::CalendarAgents
        | WorkspaceView::BriefRequests
        | WorkspaceView::CalendarChanges
        | WorkspaceView::GroupChanges
        | WorkspaceView::AgentSetup
        | WorkspaceView::AgentUsage => {
            anyhow::bail!("Invalid project report")
        }
    };
    let base = json!({"kind": kind, "n": id, "allowed": allowed});
    if !allowed {
        return Ok(base);
    }
    if view == WorkspaceView::Inbox {
        let shared = Inbox::shared(workspace, folder);
        let epoch = grant.edit_epoch.as_deref();
        return Ok(shared.report(workspace, base, epoch, grant.meetings));
    }
    if view == WorkspaceView::Calendar {
        return Ok(calendar_view(workspace, folder, base, (now / 1000) as i64));
    }
    let tasks: Vec<_> = shared_tasks(workspace, sessions, folder)
        .filter_map(|task| {
            let mut result = row(&task, grant.edit_epoch.as_deref())?;
            if grant.terminal {
                result.agents = task
                    .sessions
                    .iter()
                    .filter(|id| sessions.iter().any(|s| s.id == **id && s.agent_item()))
                    .map(u64::to_string)
                    .collect();
            }
            Some(result)
        })
        .collect();
    use togle_session::schedules::{Details, HISTORY_LIMIT, Reason, RunSummary, ScheduleRef};
    let scheduled = workspace.scheduled_jobs((now / 1000) as i64);
    let jobs=shared_schedules(&scheduled.jobs,folder).into_iter()
        .map(|job| {
            let title=redacted(&job.schedule.title,180).split_whitespace().collect::<Vec<_>>().join(" ");
            let title=title.replace(char::is_control,"");
            let mut summary=json!({
                "title":if title.is_empty() {"Scheduled task"}else{title.as_str()},"enabled":job.enabled,"next":job.next_at,
                "state":job.latest.as_ref().map(|run|run.state),
            });
            if let Some(epoch)=&grant.schedule_epoch{
                // This is deliberately a timeline, not a transcript. Session IDs,
                // error strings and local profile paths stay on this machine.
                // `Reason` lets the fixed words about a skipped run through.
                let previous=scheduled.history.get(&job.id).into_iter().flatten().rev();
                let mut runs=job.latest.iter().chain(previous);
                let listed:Vec<_>=runs.by_ref().take(HISTORY_LIMIT).collect();
                let history=listed.iter().map(|run|RunSummary{at:run.at,state:run.state}).collect();
                let reasons=listed.iter().filter_map(|run|Reason::of(run)).collect();
                let earlier=runs.next().is_some()||scheduled.earlier.contains_key(&job.id);
                let details=Details{
                    target:ScheduleRef{id:job.id,version:job.version,grant:epoch.clone()},
                    time:chrono::NaiveTime::parse_from_str(&job.schedule.time,"%H:%M")
                        .map_or_else(|_|String::new(),|time|time.format("%H:%M").to_string()),
                    repeat:job.schedule.repeat,
                    timezone:job.schedule.timezone.clone(),
                    history,
                    earlier,
                    reasons,
                };
                if details.valid(){summary["details"]=json!(details);}
            }
            summary
        }).collect::<Vec<_>>();
    let mut report = base;
    report["tasks"] = json!(tasks);
    report["scheduled"] = json!(jobs);
    Ok(report)
}

pub(crate) fn change_task(
    workspace: &mut Workspace,
    sessions: &[Session],
    folder: &crate::reach_setup::SharedFolder,
    epoch: Option<&str>,
    planned: impl Fn(u64) -> bool,
    now: u64,
    request: &Value,
) -> Result<Value> {
    let id = request_id(request, now)?;
    let result = match (
        epoch,
        serde_json::from_value::<ProjectTaskChange>(request["request"].clone()),
    ) {
        (None, _) => ProjectTaskResult::Denied,
        (Some(epoch), Ok(change)) if change.valid() => {
            save(workspace, sessions, folder, epoch, planned, change)
        }
        _ => ProjectTaskResult::Invalid,
    };
    Ok(json!({"kind":"native-task-change-report", "n":id, "response":result}))
}

fn save(
    workspace: &mut Workspace,
    sessions: &[Session],
    folder: &crate::reach_setup::SharedFolder,
    epoch: &str,
    planned: impl Fn(u64) -> bool,
    change: ProjectTaskChange,
) -> ProjectTaskResult {
    if change.revision.grant != epoch {
        return ProjectTaskResult::Denied;
    }
    let Some(mut task) =
        shared_tasks(workspace, sessions, folder).find(|task| task.id == change.id)
    else {
        return ProjectTaskResult::Denied;
    };
    let Some(previous) = row(&task, Some(epoch)) else {
        return ProjectTaskResult::Denied;
    };
    if previous.revision.as_ref() != Some(&change.revision) {
        return ProjectTaskResult::Changed;
    }
    match change.edit {
        ProjectTaskEdit::Rename { title } => {
            let title = title.trim();
            if !change.revision.can_rename || redacted(title, 180) != title {
                return ProjectTaskResult::Invalid;
            }
            task.title = title.into();
        }
        // A plan that still runs says when its task is done.
        ProjectTaskEdit::SetDone { done } if task.done != done && planned(task.id) => {
            return ProjectTaskResult::Changed;
        }
        ProjectTaskEdit::SetDone { done } => task.done = done,
    }
    // The server dispatches all task and permission changes on a single actor.
    match workspace.save_task(
        Some(task.id),
        Some(task.version),
        task.title,
        task.notes,
        task.done,
    ) {
        Ok(_) => ProjectTaskResult::Saved,
        Err(_) => ProjectTaskResult::Unavailable,
    }
}
