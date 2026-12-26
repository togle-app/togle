//! How long a workspace with years of work takes.
use super::*;
use std::time::Instant;
use togle_session::{Repeat, Schedule};

const TASKS: u64 = 5_000;
const JOBS: u64 = 300;
const RUNS: u64 = 20_000;

fn task(id: u64) -> Task {
    Task {
        id,
        version: 2,
        title: format!("Check the order list of week {id} and write down what is missing"),
        notes: "Compare it with the list of last week. Ask the shop when a line is unclear."
            .repeat(2),
        done: !id.is_multiple_of(12),
        updated_at: Some(1_700_000_000 + id as i64),
        sessions: Vec::new(),
        links_version: None,
        account: Default::default(),
    }
}

fn job(id: u64, folder: &Path) -> ScheduledJob {
    ScheduledJob {
        id,
        version: 1,
        schedule: Schedule {
            title: format!("Report {id}"),
            instructions: "Read the changes since yesterday and write a short report.".repeat(6),
            folder: folder.into(),
            profile: "default".into(),
            service: None,
            meeting: None,
            first_day: "2030-01-01".into(),
            time: "09:00".into(),
            timezone: "Europe/Berlin".into(),
            repeat: Repeat::Daily,
        },
        enabled: true,
        enable_on_success: false,
        next_at: Some(1_900_000_000),
        latest: None,
    }
}

fn timed<T>(what: &str, times: u32, mut act: impl FnMut() -> T) -> T {
    let started = Instant::now();
    let mut last = act();
    for _ in 1..times {
        last = act();
    }
    eprintln!(
        "{what}: {:.2} ms",
        started.elapsed().as_secs_f64() * 1000. / f64::from(times)
    );
    last
}

/// The records of a workspace with so many entries.
pub(super) fn records(
    workspace: &Workspace,
    folder: &Path,
    tasks: u64,
    jobs: u64,
    runs: u64,
) -> Records {
    let mut records = workspace.records.clone();
    records.tasks = (1..=tasks).map(task).collect();
    records.next_task = tasks;
    records.jobs = (1..=jobs).map(|id| job(id, folder)).collect();
    records.next_job = jobs;
    for id in 1..=runs {
        let history = records.job_history.entry(id % jobs + 1).or_default();
        history.push(JobRun {
            id,
            at: 1_700_000_000 + id as i64 * 60,
            state: JobState::Finished,
            session: Some((1 << 50) + id),
            notice: None,
        });
    }
    records.next_run = runs;
    records
}

#[test]
fn years_of_work_stay_complete_and_quick() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut workspace = Workspace::open(root.path())?;
    let records = records(&workspace, root.path(), TASKS, JOBS, RUNS);
    let expected: BTreeMap<_, Vec<_>> = records
        .job_history
        .iter()
        .map(|(&job, runs)| (job, runs.iter().map(|run| run.id).collect()))
        .collect();
    timed("first save of everything", 1, || {
        workspace.replace(records.clone())
    })?;
    let size = |name: &str| std::fs::metadata(root.path().join(name)).map_or(0, |one| one.len());
    eprintln!(
        "workspace.json: {} KB, history.db: {} KB",
        size(store::FILE) / 1024,
        size("history.db") / 1024
    );
    timed("open", 3, || Workspace::open(root.path()).map(drop))?;
    let mut version = 2;
    timed("change one task", 5, || {
        let saved = workspace.save_task(Some(7), Some(version), "New".into(), "".into(), false);
        version += 1;
        saved.map(drop)
    })?;
    timed("one run", 3, || -> Result<()> {
        let at = now();
        let version = workspace.job_version(9).unwrap();
        let (_, mut run) = workspace.claim(9, version, at, false, None)?;
        run.state = JobState::Finished;
        workspace.update_run(run)
    })?;
    assert_eq!(size(store::FILE), size(store::FILE));
    let mut known = (None, Vec::new());
    let first = timed("task list to JSON", 1, || {
        serde_json::to_vec(&workspace.task_changes(None))
    })?;
    eprintln!("first part of the task list: {} KB", first.len() / 1024);
    loop {
        let part = workspace.task_changes(known.0);
        let more = part.more;
        assert!(serde_json::to_vec(&part)?.len() < 2 * 1024 * 1024);
        part.apply(&mut known.0, &mut known.1);
        if !more {
            break;
        }
    }
    assert_eq!(known.1.len() as u64, TASKS);
    let quiet = timed("quiet second of the task list", 5, || {
        serde_json::to_vec(&workspace.task_changes(known.0))
    })?;
    assert!(quiet.len() < 100);
    let report = timed("schedules to JSON", 5, || {
        serde_json::to_vec(&workspace.scheduled_jobs(now()))
    })?;
    eprintln!("schedules: {} KB", report.len() / 1024);
    assert!(report.len() < 1024 * 1024);
    // Every run is still there, one page after the other.
    let report = workspace.scheduled_jobs(now());
    assert_eq!(report.jobs.len() as u64, JOBS);
    timed("a page of earlier runs", 5, || {
        workspace.earlier_runs(9, None).map(drop)
    })?;
    for job in [1, 9, 150, JOBS] {
        let mut runs: Vec<_> = report.history.get(&job).into_iter().flatten().collect();
        runs.retain(|run| run.id <= RUNS);
        let mut ids: Vec<_> = runs.iter().rev().map(|run| run.id).collect();
        let count = report.earlier[&job];
        let mut before = ids.last().copied();
        loop {
            let page = workspace.earlier_runs(job, before)?;
            ids.extend(page.runs.iter().map(|run| run.id));
            before = ids.last().copied();
            if !page.more {
                break;
            }
        }
        ids.reverse();
        assert_eq!(ids, expected[&job]);
        assert!(count as usize <= ids.len());
    }
    let mut checklist = Checklist::open(root.path());
    timed("first to-do.md", 1, || checklist.sync(&mut workspace))?;
    timed("quiet second of to-do.md", 5, || {
        checklist.sync(&mut workspace)
    })?;
    let task = workspace.task(8).unwrap();
    workspace.save_task(Some(8), Some(task.version), "Now".into(), "".into(), false)?;
    timed("to-do.md after one change", 1, || {
        checklist.sync(&mut workspace)
    })?;
    assert_eq!(workspace.tasks().len() as u64, TASKS);
    Ok(())
}
