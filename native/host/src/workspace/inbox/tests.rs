use super::*;
use crate::services::{Check, Checked};
use togle_session::{AgentProfile, InboxUpdateRef, JobState, Provider};

const TIME: i64 = 1_797_811_200;

pub(crate) fn fixture() -> Result<(tempfile::TempDir, Workspace, u64)> {
    let root = tempfile::tempdir()?;
    let mut workspace = Workspace::open(root.path())?;
    let job = workspace.connect_service(
        AgentProfile {
            provider: Provider::Codex,
            id: "office".into(),
            name: "Office".into(),
        },
        Service::Email,
        root.path().to_owned(),
        false,
        TIME,
    )?;
    Ok((root, workspace, job.id))
}

pub(crate) fn publish(ws: &mut Workspace, job: u64, rows: &[(&str, &str)]) -> Result<()> {
    let version = ws
        .records
        .jobs
        .iter()
        .find(|row| row.id == job)
        .unwrap()
        .version;
    let (_, mut run) = ws.claim(job, version, TIME, false, None)?;
    run.state = JobState::Finished;
    let items = rows
        .iter()
        .map(|(id, next)| InboxItem {
            title: "Status".into(),
            next: (*next).into(),
            draft: Some(format!("Private initial draft for {next}")),
            thread: (!id.is_empty()).then(|| (*id).into()),
            link: (!id.is_empty()).then(|| format!("https://mail.google.com/mail/{id}")),
            ..InboxItem::default()
        })
        .collect();
    ws.publish_service_check(
        job,
        run,
        &Check::new(Service::Email, job, TIME)?,
        Checked {
            rows: ServiceRows::Inbox { items },
            binding: Some("tenant".into()),
        },
        TIME,
    )
}

pub(crate) fn target(ws: &Workspace, job: u64, index: Option<usize>) -> InboxTarget {
    let report = &ws.records.reports[&job];
    let ServiceRows::Inbox { items } = &report.rows else {
        panic!()
    };
    InboxTarget {
        job,
        version: ws
            .records
            .jobs
            .iter()
            .find(|row| row.id == job)
            .unwrap()
            .version,
        update: index.map(|index| InboxUpdateRef {
            job,
            checked_at: report.updated_at,
            published_run: report.published_run,
            index,
            version: items[index].state_version,
        }),
    }
}

#[test]
fn report_reordering_keeps_only_the_verified_threads_and_never_guesses() -> Result<()> {
    let (_root, mut ws, job) = fixture()?;
    publish(
        &mut ws,
        job,
        &[("a", "First"), ("b", "Second"), ("", "No ID")],
    )?;
    let before = target(&ws, job, Some(0));
    let first = ws.inbox_discussion(before)?;
    let no_id = ws.inbox_discussion(target(&ws, job, Some(2)))?;
    let source = ws.inbox_discussion(target(&ws, job, None))?;
    assert_eq!(source.turns.len(), 3);
    assert!(source.turns.iter().all(|row| row.role == InboxRole::Update));
    publish(
        &mut ws,
        job,
        &[("", "No ID"), ("b", "Second"), ("a", "First")],
    )?;
    assert!(ws.inbox_discussion(before).is_err());
    let after = ws.inbox_discussion(target(&ws, job, Some(2)))?;
    assert_eq!(first.channel, after.channel);
    assert_eq!(first.turns, after.turns);
    assert_ne!(first.revision, after.revision);
    assert_ne!(
        ws.inbox_discussion(target(&ws, job, Some(0)))?.channel,
        no_id.channel
    );
    publish(&mut ws, job, &[("a", "Later")])?;
    let changed = ws.inbox_discussion(target(&ws, job, Some(0)))?;
    assert_eq!(changed.turns.len(), 4);
    assert!(changed.turns[0].text.contains("First"));
    assert!(changed.turns[2].text.contains("Later"));
    Ok(())
}

#[test]
fn an_agent_whose_checks_end_stays_connected_with_its_report_and_chat() -> Result<()> {
    let (root, mut ws, job) = fixture()?;
    publish(&mut ws, job, &[("a", "First"), ("b", "Second")])?;
    let topic = target(&ws, job, Some(0));
    let turns = ws.inbox_discussion(topic)?.turns;
    let version = topic.version;
    let saved = |ws: &Workspace| {
        let report = ws.scheduled_jobs(TIME);
        let row = report.jobs.iter().find(|row| row.id == job).unwrap();
        (report.has_ended(job), row.enabled, row.version)
    };

    // A review of another version, or a check in progress, ends nothing.
    assert!(ws.end_checks(job, version + 1).is_err());
    let (_, mut run) = ws.claim(job, version, TIME, false, None)?;
    assert!(ws.end_checks(job, version + 1).is_err());
    run.state = JobState::Finished;
    ws.update_run(run)?;
    let on = ws.enable_job(job, version + 1, true, TIME)?;
    assert_eq!(saved(&ws), (false, true, on.version));
    ws.end_checks(job, on.version)?;

    let mut ws = Workspace::open(root.path())?;
    let (ended, enabled, now) = saved(&ws);
    assert!(ended && !enabled && now > on.version);
    assert!(ws.due(i64::MAX, &Default::default()).is_none());
    assert_eq!(ws.inbox_unread(), 2);
    assert_eq!(ws.inbox_discussion(target(&ws, job, Some(0)))?.turns, turns);

    // Checks that start again belong on the list again, also when they pause.
    let on = ws.enable_job(job, now, true, TIME)?;
    assert!(!saved(&ws).0);
    ws.enable_job(job, on.version, false, TIME)?;
    assert!(!saved(&ws).0);
    // Unassigning the agent leaves nothing behind.
    ws.end_checks(job, saved(&ws).2)?;
    ws.remove_job(job, saved(&ws).2)?;
    assert_eq!(ws.scheduled_jobs(TIME).ended, Some(Vec::new()));
    Ok(())
}

#[test]
fn a_removed_agent_takes_its_updates_and_chat_and_only_its_task_stays() -> Result<()> {
    let (root, mut ws, job) = fixture()?;
    publish(&mut ws, job, &[("a", "First"), ("b", "Second")])?;
    let topic = target(&ws, job, Some(0));
    let view = ws.inbox_discussion(topic)?;
    let task = ws
        .create_inbox_task(topic, &view.revision, None)?
        .task
        .expect("the update made a task");
    let version = topic.version;
    assert!(ws.scheduled_jobs(TIME).agent_removal);
    assert_eq!(ws.inbox_unread(), 2);

    // A reviewer who saw another version, or a check in progress, keeps it.
    assert!(ws.remove_job(job, version + 1).is_err());
    let (_, mut run) = ws.claim(job, version, TIME, false, None)?;
    assert!(ws.remove_job(job, version + 1).is_err());
    run.state = JobState::Finished;
    ws.update_run(run.clone())?;
    ws.remove_job(job, version + 1)?;

    let mut ws = Workspace::open(root.path())?;
    let report = ws.scheduled_jobs(TIME);
    assert!(report.jobs.is_empty() && report.history.is_empty() && report.past_jobs.is_empty());
    assert!(ws.service_report(job).is_empty());
    assert_eq!(ws.inbox_unread(), 0);
    assert!(ws.inbox_discussion(topic).is_err());
    let kept = serde_json::to_value(&ws.records.inbox)?;
    for part in ["channels", "links", "epochs"] {
        assert_eq!(kept[part], serde_json::json!({}), "{part}");
    }
    assert!(ws.records.tasks.iter().any(|row| row.id == task));

    // Neither the clock nor a late answer of the last check brings it back.
    assert!(ws.due(i64::MAX, &Default::default()).is_none());
    assert!(ws.update_run(run).is_err());
    let again = ws.connect_service(
        AgentProfile {
            provider: Provider::Codex,
            id: "office".into(),
            name: "Office".into(),
        },
        Service::Email,
        root.path().to_owned(),
        false,
        TIME,
    )?;
    assert!(again.id > job && again.latest.is_none());
    assert!(ws.service_report(again.id).is_empty());
    Ok(())
}

#[cfg(feature = "geni-api")]
#[test]
fn agent_history_is_private_across_restarts_and_stale_answers_are_rejected() -> Result<()> {
    let (root, mut ws, job) = fixture()?;
    publish(&mut ws, job, &[("a", "First"), ("b", "Unrelated request")])?;
    let topic = target(&ws, job, Some(0));
    let view = ws.inbox_discussion(topic)?;
    let question = ws.inbox_question(topic, view.revision.clone(), "Draft a reply".into(), true)?;
    assert!(
        question
            .messages
            .iter()
            .all(|row| !row.text.contains("Unrelated request"))
    );
    ws.finish_inbox_question(&question, "Private reply".into(), TIME + 1)?;
    let mut ws = Workspace::open(root.path())?;
    let revised = ws.inbox_discussion(topic)?;
    assert_eq!(revised.turns.last().unwrap().role, InboxRole::Draft);
    assert_eq!(revised.turns.last().unwrap().text, "Private reply");
    assert!(
        ws.finish_inbox_question(&question, "Duplicate reply".into(), TIME + 2)
            .is_err()
    );
    assert!(
        ws.inbox_question(topic, view.revision, "Retry".into(), false)
            .is_err()
    );
    for other in [None, Some(1)] {
        let other = target(&ws, job, other);
        let view = ws.inbox_discussion(other)?;
        assert!(view.turns.iter().all(|row| row.text != "Private reply"));
        let question = ws.inbox_question(other, view.revision, "What happened?".into(), false)?;
        assert!(
            question
                .messages
                .iter()
                .all(|row| !row.text.contains("Private reply"))
        );
    }
    let earlier = ws.inbox_question(topic, revised.revision, "Make it shorter".into(), true)?;
    publish(&mut ws, job, &[("a", "A new request")])?;
    assert!(
        ws.finish_inbox_question(&earlier, "Stale reply".into(), TIME + 3)
            .is_err()
    );
    let topic = target(&ws, job, Some(0));
    let after = ws.inbox_discussion(topic)?;
    assert!(after.turns.iter().any(|row| row.text == "Private reply"));
    let mut schedule = ws.records.jobs[0].schedule.clone();
    schedule.profile = "different-account".into();
    ws.save_job(Some(job), Some(topic.version), schedule, TIME)?;
    publish(&mut ws, job, &[("a", "First")])?;
    let other = ws.inbox_discussion(target(&ws, job, Some(0)))?;
    assert!(other.turns.iter().all(|row| row.text != "Private reply"));
    assert_ne!(other.channel, view.channel);
    Ok(())
}

#[test]
fn an_inbox_task_is_idempotent_and_never_includes_private_drafts() -> Result<()> {
    let (root, mut ws, job) = fixture()?;
    publish(&mut ws, job, &[("a", "First")])?;
    let topic = target(&ws, job, Some(0));
    let view = ws.inbox_discussion(topic)?;
    assert!(ws.create_inbox_task(topic, "invalid", None).is_err());
    let linked = ws.create_inbox_task(topic, &view.revision, None)?;
    let mut ws = Workspace::open(root.path())?;
    assert_eq!(
        ws.create_inbox_task(topic, &view.revision, Some("Another title"))?
            .task,
        linked.task
    );
    let tasks = ws.tasks();
    assert_eq!(tasks.len(), 1);
    assert_eq!((&*tasks[0].title, &*tasks[0].notes), ("Status", "First"));
    assert_eq!(linked.task, Some(tasks[0].id));
    ws.remove_task(tasks[0].id, tasks[0].version, None)?;
    assert_eq!(ws.inbox_discussion(topic)?.task, None);
    Ok(())
}

/// MCP-05. Every agent that takes over a source is a new assignment, also one
/// that had it before. Other edits of its schedule are not.
#[test]
fn a_source_counts_the_agents_that_took_it_over() -> Result<()> {
    let (root, mut ws, job) = fixture()?;
    publish(&mut ws, job, &[("one", "Reply")])?;
    assert_eq!(ws.assignment(job), 0);
    let mut save = |change: &dyn Fn(&mut togle_session::Schedule)| -> Result<u64> {
        let all = ws.scheduled_jobs(TIME).jobs;
        let row = all.into_iter().find(|row| row.id == job).unwrap();
        let mut schedule = row.schedule;
        change(&mut schedule);
        ws.save_job(Some(job), Some(row.version), schedule, TIME)?;
        Ok(ws.assignment(job))
    };
    assert_eq!(save(&|schedule| schedule.title = "Email · Work".into())?, 0);
    let first = std::cell::RefCell::new(String::new());
    let other = |schedule: &mut togle_session::Schedule| {
        first.replace(std::mem::replace(
            &mut schedule.profile,
            "claude:work".into(),
        ));
    };
    assert_eq!(save(&other)?, 1);
    assert_eq!(
        save(&|schedule| schedule.profile = first.borrow().clone())?,
        2
    );
    assert_eq!(Workspace::open(root.path())?.assignment(job), 2);
    Ok(())
}
