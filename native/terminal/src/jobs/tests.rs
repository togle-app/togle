use super::*;
use serde_json::json;

fn job(id: u64, title: &str, next_at: Option<i64>, latest: Option<JobState>) -> ScheduledJob {
    serde_json::from_value(json!({
        "id": id, "version": 1, "enabled": true, "next_at": next_at,
        "latest": latest.map(|state| json!({
            "id": 1, "at": 60, "state": state, "session": null, "notice": null
        })),
        "schedule": {
            "title": title, "instructions": "Look at it", "profile": "one",
            "folder": "project", "first_day": "2026-12-21", "time": "09:30",
            "timezone": "UTC", "repeat": "daily"
        }
    }))
    .unwrap()
}

fn agent(id: u64, service: &str) -> ScheduledJob {
    let mut job = job(id, service, Some(90), None);
    job.schedule.service = serde_json::from_value(json!(service)).unwrap();
    job
}

fn panel(jobs: Vec<ScheduledJob>) -> JobPanel {
    let mut panel = JobPanel::default();
    panel.take(
        serde_json::from_value(json!({
            "jobs": jobs, "today": "2026-12-21", "timezone": "UTC",
            "calendar_disconnect": true, "schedule_removal": true, "agent_removal": true,
            "past_jobs": { "9": "Old check" },
            "history": { "9": [
                { "id": 2, "at": 30, "state": "finished", "session": 4, "notice": null }
            ] }
        }))
        .unwrap(),
    );
    panel
}

const NOBODY: Workers<'_> = Workers {
    profiles: &[],
    folder: "",
};

fn titles(panel: &JobPanel, group: Group) -> Vec<String> {
    let rows = panel.rows(NOBODY);
    let rows = rows.iter().filter(|row| row.group == group);
    rows.map(|row| row.title.to_owned()).collect()
}

#[test]
fn schedules_agents_and_earlier_runs_have_their_own_groups() {
    let mut panel = panel(vec![
        job(1, "Later", Some(500), None),
        job(2, "Sooner", Some(80), Some(JobState::Failed)),
        job(3, "Once", None, Some(JobState::Finished)),
        agent(4, "email"),
        agent(5, "calendar"),
    ]);
    assert_eq!(titles(&panel, Group::Schedules), ["Sooner", "Later"]);
    assert_eq!(titles(&panel, Group::Agents), ["email", "calendar"]);
    assert_eq!(titles(&panel, Group::Recent), ["Once", "Old check"]);
    // Every agent has a way out.
    let removals: Vec<_> = panel
        .rows(NOBODY)
        .iter()
        .filter(|row| row.group == Group::Agents)
        .map(|row| row.can.remove)
        .collect();
    assert_eq!(removals, [Some(("Remove agent", true)); 2]);
    panel.enabled = Some(false);
    assert!(panel.rows(NOBODY).is_empty());
    panel.enabled = None;
    panel.search = ListSearch::of("old");
    assert_eq!(titles(&panel, Group::Recent), ["Old check"]);
    assert!(titles(&panel, Group::Schedules).is_empty());
}

#[test]
fn a_removed_agent_leaves_no_page_and_no_form_behind() {
    let mut panel = panel(vec![agent(4, "email"), job(1, "Check", Some(80), None)]);
    panel.select(Target::Here(4));
    panel.editor = Some(form::Editor::change(panel.job(4).unwrap()));
    assert!(panel.reads());
    panel.removed(4);
    assert!(panel.selected.is_none() && panel.editor.is_none() && !panel.reads());
    assert!(titles(&panel, Group::Agents).is_empty());
    assert_eq!(titles(&panel, Group::Schedules), ["Check"]);
}

#[test]
fn a_job_that_ends_elsewhere_closes_its_page_and_keeps_an_open_form() {
    let mut panel = panel(vec![job(1, "Check", Some(80), None)]);
    panel.select(Target::Here(1));
    let mut report = panel.report.take().unwrap();
    report.jobs.clear();
    let copy = |report: &ScheduledJobs| {
        serde_json::from_value::<ScheduledJobs>(serde_json::to_value(report).unwrap()).unwrap()
    };
    panel.take(copy(&report));
    assert_eq!(panel.selected, None);

    let saved = job(1, "Check", Some(80), None);
    let mut editor = form::Editor::change(&saved);
    editor.draft.title = "Check twice".into();
    panel.editor = Some(editor);
    panel.select(Target::Here(1));
    panel.take(copy(&report));
    assert_eq!(panel.selected, Some(Target::Here(1)));
    assert!(panel.has_unfinished_input());
    // A removed schedule that still has its results stays open.
    panel.editor = None;
    panel.select(Target::Here(9));
    panel.take(report);
    assert_eq!(panel.selected, Some(Target::Here(9)));
}

#[test]
fn a_form_waits_while_someone_looks_at_another_schedule() {
    let mut panel = panel(vec![
        job(1, "Check", Some(80), None),
        job(2, "Report", Some(90), None),
    ]);
    // Nothing typed yet, so nothing stays behind.
    panel.choose(Target::Here(1), Choice::Edit);
    panel.select(Target::Here(2));
    assert!(panel.editor.is_none());

    panel.choose(Target::Here(1), Choice::Edit);
    panel.editor.as_mut().unwrap().draft.time = "11:00".into();
    panel.select(Target::Here(2));
    assert!(panel.has_unfinished_input());
    // Only one form is open at a time. The open one comes back.
    panel.choose(Target::Here(2), Choice::Edit);
    assert_eq!(panel.error.as_deref(), Some(BUSY));
    assert_eq!(panel.selected, Some(Target::Here(1)));
    assert_eq!(panel.editor.as_ref().unwrap().draft.time, "11:00");
}

#[test]
fn a_new_form_that_gives_way_to_a_proposal_leaves_no_empty_page() {
    let mut panel = panel(vec![job(1, "Check", Some(80), None)]);
    let report = panel.report.as_ref().unwrap();
    panel.editor = Some(form::Editor::new(report, NOBODY, String::new(), "Desk"));
    panel.select(Target::New);
    panel.leave_empty_page();
    assert!(panel.reads() && panel.shown() == Some(&Target::New));
    panel.propose("Check the builds".into(), false);
    panel.leave_empty_page();
    assert!(!panel.reads() && panel.shown().is_none());
}

#[test]
fn choices_ask_for_the_version_on_the_screen() {
    let mut panel = panel(vec![job(1, "Check", Some(80), None)]);
    panel.choose(Target::Here(1), Choice::Turn(false));
    assert!(matches!(
        panel.asked.take(),
        Some(Action::SetScheduleEnabled {
            id: 1,
            version: 1,
            enabled: false
        })
    ));
    panel.choose(Target::Here(1), Choice::Run);
    assert!(matches!(
        panel.asked.take(),
        Some(Action::RunScheduledJob { id: 1, version: 1 })
    ));
    panel.choose(Target::Here(1), Choice::Remove);
    assert_eq!(panel.removing.map(removal::Question::job), Some(1));
    assert!(panel.asked.is_none());
}

#[test]
fn an_agent_offers_to_go_on_only_when_its_account_can_check_alone() {
    let report = |job: &ScheduledJob| {
        let panel = panel(vec![job.clone()]);
        panel.report.unwrap()
    };
    let turn = |job: &ScheduledJob| menu::Can::of(&report(job), job, true).turn;
    let mut email = agent(4, "email");
    assert_eq!(
        turn(&email),
        Some((false, true)),
        "it runs, so it can pause"
    );
    email.enabled = false;
    assert_eq!(turn(&email), Some((true, true)));
    // It goes on by itself after its first check, so someone can stop that.
    email.enable_on_success = true;
    assert_eq!(turn(&email), Some((false, true)));
    assert_ne!(standing(&email), Some(Standing::Paused));
    email.enable_on_success = false;
    email.schedule.profile = "claude:one".into();
    assert_eq!(turn(&email), None, "the host would refuse it");
    // A schedule without a service runs with every account.
    let mut brief = job(5, "Brief", None, None);
    brief.enabled = false;
    brief.schedule.profile = "claude:one".into();
    assert_eq!(turn(&brief), Some((true, true)));
}

#[test]
fn a_run_in_the_next_half_hour_has_a_time_and_any_other_a_day() {
    let at = local_stamp(1_766_323_800, "UTC").unwrap();
    let today = Some(at.date_naive());
    let every = Repeat::Every30Minutes;
    assert_eq!(soon(at, every, today), "1:30 PM");
    assert_eq!(soon(at, Repeat::Daily, today), "today");
    let before = at.date_naive().pred_opt();
    assert_eq!(soon(at, every, before), "tomorrow");
    assert_eq!(soon(at, Repeat::Daily, None), "Dec 21");
}
