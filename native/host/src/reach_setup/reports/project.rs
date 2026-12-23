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

pub(super) fn shared_tasks<'a>(
    workspace: &Workspace,
    sessions: &'a [Session],
    folder: &'a Path,
) -> impl Iterator<Item = Task> + 'a {
    workspace
        .tasks()
        .into_iter()
        .filter(move |task| {
            !task.sessions.is_empty()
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
    folder: &Path,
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

pub(crate) fn shared_schedule(job: &togle_session::ScheduledJob, folder: &Path) -> bool {
    job.schedule.service.is_none()
        && job.schedule.meeting.is_none()
        && shares(folder, &job.schedule.folder)
}

pub fn project_report(
    workspace: &crate::workspace::Workspace,
    folder: &Path,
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
        return Ok(Inbox::shared(workspace, folder).report(base, grant.edit_epoch.as_deref()));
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
    use togle_session::schedules::{Details, HISTORY_LIMIT, JOB_LIMIT, RunSummary, ScheduleRef};
    let scheduled = workspace.scheduled_jobs((now / 1000) as i64);
    let jobs=scheduled.jobs.iter().filter(|job|shared_schedule(job,folder)).take(JOB_LIMIT)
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
                let previous=scheduled.history.get(&job.id).into_iter().flatten().rev();
                let history=job.latest.iter().chain(previous)
                    .take(HISTORY_LIMIT).map(|run|RunSummary{at:run.at,state:run.state}).collect();
                let details=Details{
                    target:ScheduleRef{id:job.id,version:job.version,grant:epoch.clone()},
                    time:chrono::NaiveTime::parse_from_str(&job.schedule.time,"%H:%M")
                        .map_or_else(|_|String::new(),|time|time.format("%H:%M").to_string()),
                    repeat:job.schedule.repeat,
                    timezone:job.schedule.timezone.clone(),
                    history,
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
    folder: &Path,
    epoch: Option<&str>,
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
            save(workspace, sessions, folder, epoch, change)
        }
        _ => ProjectTaskResult::Invalid,
    };
    Ok(json!({"kind":"native-task-change-report", "n":id, "response":result}))
}

fn save(
    workspace: &mut Workspace,
    sessions: &[Session],
    folder: &Path,
    epoch: &str,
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
