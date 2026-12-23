//! Meetings through the host with made-up data in a folder of its own and a pretend Google. The host reads its data folder
//! from the environment, so the test runs in a process of its own.
use super::*;
use crate::calendars::tests::{Pretend, event, soon};
use crate::workspace::Workspace;
use serde_json::json;
use std::path::Path;
use std::process::Command;
use togle_session::planner::Draft;
use togle_session::{GeniResponse, MeetingCalendar, Provider};

const CHILD: &str = "TOGLE_TEST_PLANNER_CHILD";
const WINDOW: u64 = 1;

/// Runs the named test again in a process whose data folder is empty and temporary.
fn isolated(name: &str, exercise: impl FnOnce(&Path) -> Result<()>) -> Result<()> {
    if let Some(root) = std::env::var_os(CHILD) {
        ensure!(std::env::var_os("TOGLE_NATIVE_DEV_DATA").as_ref() == Some(&root));
        let root = std::path::PathBuf::from(root);
        ensure!(root.join("isolated-test").is_file());
        return exercise(&root);
    }
    let folder = tempfile::tempdir()?;
    let root = folder.path().join("data");
    std::fs::create_dir(&root)?;
    std::fs::write(root.join("isolated-test"), b"")?;
    let output = Command::new(std::env::current_exe()?)
        .args([
            "--exact",
            &format!("server::planner::tests::{name}"),
            "--nocapture",
        ])
        .env(CHILD, &root)
        .env("TOGLE_NATIVE_DEV_DATA", &root)
        .env("TOGLE_NATIVE_FIND_AGENTS", "0")
        .env("TOGLE_NATIVE_SHARE_ALL", "0")
        .env_remove("TOGLE_NATIVE_UPDATE_GATE")
        .output()?;
    let text = String::from_utf8_lossy(&output.stdout);
    ensure!(
        output.status.success() && text.contains("1 passed"),
        "{text}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(())
}

fn job(id: u64, title: &str, account: &str, service: &str, folder: &Path) -> serde_json::Value {
    json!({"id": id, "version": 1, "enabled": false, "next_at": null, "latest": null, "schedule": {
        "title": title, "instructions": "Look", "profile": account, "folder": folder, "first_day": "2026-12-23",
        "time": "09:00", "timezone": "UTC", "repeat": "once", "service": service}})
}

fn found(job: u64, title: &str) -> serde_json::Value {
    json!({"job": job, "updated_at": 1_798_000_000_i64, "rows": {"kind": "inbox", "items": [
        {"title": title, "sender": null, "due": null, "urgent": false, "next": "Answer today", "draft": "Private draft"}]}})
}

fn planned(job: u64, event: &str, title: &str, start: i64) -> serde_json::Value {
    json!({"job": job, "updated_at": 1_798_000_000_i64, "rows": {"kind": "calendar", "complete": true, "events": [
        {"remote": event, "title": title, "start": start, "end": start + 2_700}]}})
}

fn take(host: &mut Host, command: PlannerCommand) -> Result<PlannerResult> {
    match host.plan(WINDOW, command)? {
        Reply::Planner(result) => Ok(result),
        other => anyhow::bail!("unexpected {other:?}"),
    }
}

fn meeting(result: PlannerResult) -> Meeting {
    match result {
        PlannerResult::Saved(Some(meeting)) => *meeting,
        other => panic!("not saved: {other:?}"),
    }
}

/// Asks again until the calendar service has answered, as a window does.
fn outcome(host: &mut Host, result: PlannerResult) -> Result<PlannerResult> {
    let PlannerResult::Working { ticket } = result else {
        panic!("nothing is asked: {result:?}");
    };
    let until = Instant::now() + Duration::from_secs(20);
    loop {
        match take(host, PlannerCommand::Outcome { ticket })? {
            PlannerResult::Pending => {
                ensure!(Instant::now() < until, "the calendar never answered");
                std::thread::sleep(Duration::from_millis(5));
            }
            done => return Ok(done),
        }
    }
}

fn words(error: anyhow::Error) -> String {
    format!("{error:#}")
}

#[test]
fn a_calendars_owner_decides_whose_agents_supply_sources() -> Result<()> {
    isolated(
        "a_calendars_owner_decides_whose_agents_supply_sources",
        |root| {
            let [work, home] = ["Work", "Home"]
                .map(|name| crate::local::save(Provider::Codex, None, name).unwrap());
            let project = root.join("Project");
            std::fs::create_dir(&project)?;
            let (work, home) = (work.schedule_key(), home.schedule_key());
            std::fs::write(
                root.join("workspace.json"),
                json!({"format": 1, "next_task": 0, "tasks": [], "next_job": 3, "jobs": [
                    job(1, "Calendar", &work, "calendar", &project),
                    job(2, "Mail at work", &work, "email", &project),
                    job(3, "Mail at home", &home, "email", &project)],
                    "reports": {"1": planned(1, "event", "Prices", soon()), "2": found(2, "Prices"),
                        "3": found(3, "Holiday")}})
                .to_string(),
            )?;
            let mut host = Host::new(Workspace::open(root)?, root.to_owned())?;
            let invited = host.workspace.save_meeting(
                None,
                None,
                String::new(),
                None,
                Some(MeetingCalendar {
                    job: 1,
                    event: "event".into(),
                }),
            )?;
            assert_eq!((invited.title.as_str(), invited.length()), ("Prices", 45));
            let sources = |host: &mut Host, id| -> Result<SourceList> {
                match take(host, PlannerCommand::Sources { id })? {
                    PlannerResult::Sources(list) => Ok(list),
                    other => anyhow::bail!("unexpected {other:?}"),
                }
            };
            let access = |host: &mut Host| -> Result<CalendarAccess> {
                match take(host, PlannerCommand::Access)? {
                    PlannerResult::Access(rows) if rows.len() == 1 => Ok(rows[0].clone()),
                    other => anyhow::bail!("unexpected {other:?}"),
                }
            };
            // Nothing is offered until the person allows an account for this calendar.
            assert!(sources(&mut host, 1)?.choices.is_empty());
            let row = access(&mut host)?;
            assert_eq!(row.calendar, CalendarScope::Agent(1));
            let allow = |revision: &str, account: &str| PlannerCommand::Allow {
                calendar: CalendarScope::Agent(1),
                revision: revision.into(),
                accounts: vec![account.into()],
            };
            assert!(take(&mut host, allow("another", &work)).is_err());
            assert!(take(&mut host, allow(&row.revision, "claude:unknown")).is_err());
            take(&mut host, allow(&row.revision, &work))?;
            assert!(
                take(&mut host, allow(&row.revision, &home)).is_err(),
                "a second window changed it"
            );
            let list = sources(&mut host, 1)?;
            assert_eq!(list.choices.len(), 1);
            let choice = &list.choices[0];
            assert_eq!(
                (choice.title.as_str(), choice.kind, choice.detail.as_str()),
                ("Mail at work", SourceKind::Email, "Project")
            );
            assert_eq!(choice.summary, "Prices — Answer today");

            // A meeting that stays in Togle can use every account.
            let own = meeting(take(
                &mut host,
                PlannerCommand::Change {
                    change: Change::Create {
                        draft: Draft {
                            title: "Private".into(),
                            minutes: 30,
                            ..Default::default()
                        },
                    },
                    notify: false,
                },
            )?);
            assert_eq!(sources(&mut host, own.id)?.choices.len(), 2);

            let select = |version, seen: &str| PlannerCommand::Select {
                id: 1,
                version,
                sources: vec![ReviewedSource {
                    id: choice.id.clone(),
                    version: seen.into(),
                }],
            };
            let refused = take(&mut host, select(list.version, "older"));
            assert!(words(refused.unwrap_err()).contains("A source changed"));
            let chosen = meeting(take(&mut host, select(list.version, &choice.version))?);
            assert_eq!(chosen.sources.len(), 1);
            host.check_sources(&chosen)?;
            host.workspace.save_brief(1, chosen.version, "The brief")?;
            let look = |host: &mut Host| -> Result<bool> {
                let mut meeting = host.workspace.meeting(1)?;
                host.note_outdated(std::slice::from_mut(&mut meeting), true);
                Ok(meeting.brief_outdated)
            };
            assert!(!look(&mut host)?);

            // Without the account, the selected source is neither used nor trusted.
            let row = access(&mut host)?;
            take(&mut host, allow(&row.revision, &home))?;
            let current = host.workspace.meeting(1)?;
            assert!(words(host.check_sources(&current).unwrap_err()).contains("doesn’t allow"));
            assert!(look(&mut host)?);
            Ok(())
        },
    )
}

#[test]
fn a_connected_calendar_confirms_each_change_before_togle_keeps_it() -> Result<()> {
    isolated(
        "a_connected_calendar_confirms_each_change_before_togle_keeps_it",
        |root| {
            let pretend = Pretend::start();
            let start = soon();
            pretend.service(Keeper::Google).events = vec![event(
                Keeper::Google,
                "first",
                "Review",
                start,
                &["dana@example.com"],
            )];
            let mut host = Host::new(Workspace::open(root)?, root.to_owned())?;
            host.planning.calendars = Calendars::fixture(root, &pretend.base);
            let draft = |title: &str, guests: &[&str]| Draft {
                title: title.into(),
                keeper: Keeper::Google,
                start: Some(start + 7_200),
                minutes: 45,
                guests: guests.iter().map(|&guest| guest.to_owned()).collect(),
            };
            let create = |notify| PlannerCommand::Change {
                change: Change::Create {
                    draft: draft("Kick-off", &["lee@example.com"]),
                },
                notify,
            };
            let refused = take(&mut host, create(true));
            assert!(words(refused.unwrap_err()).contains("Connect the calendar"));
            host.planning.calendars.sign_in(Keeper::Google);
            let refused = take(&mut host, create(false));
            assert!(words(refused.unwrap_err()).contains("guest notifications"));
            assert!(pretend.asked(Keeper::Google, "POST").is_empty());
            let asked = take(&mut host, create(true))?;
            let made = meeting(outcome(&mut host, asked)?);
            assert_eq!((made.title.as_str(), made.length()), ("Kick-off", 45));
            assert_eq!(made.guests, ["lee@example.com"]);
            let link = made.direct.clone().context("not linked")?;

            // The event of someone else's app is opened as a private record once.
            let PlannerResult::Calendars(view) = take(&mut host, PlannerCommand::Calendars)? else {
                anyhow::bail!("no calendars");
            };
            let first = view.events.iter().find(|row| row.id != link.event).unwrap();
            let open = || PlannerCommand::Open {
                event: DirectLink {
                    keeper: Keeper::Google,
                    event: first.id.clone(),
                },
            };
            let record = meeting(take(&mut host, open())?);
            assert_eq!(meeting(take(&mut host, open())?).id, record.id);

            let edit = |version, notify| PlannerCommand::Change {
                change: Change::Edit {
                    id: made.id,
                    version,
                    draft: draft("Start", &["lee@example.com"]),
                },
                notify,
            };
            assert!(take(&mut host, edit(made.version + 1, true)).is_err());
            assert!(take(&mut host, edit(made.version, false)).is_err());
            let asked = take(&mut host, edit(made.version, true))?;
            let edited = meeting(outcome(&mut host, asked)?);
            assert_eq!((edited.id, edited.title.as_str()), (made.id, "Start"));
            let sent = pretend.asked(Keeper::Google, "PATCH").pop().unwrap();
            assert!(sent.query.contains("sendUpdates=all"));
            assert!(sent.body.get("attendees").is_none());

            // The service refuses, so nothing changes here either.
            pretend.service(Keeper::Google).refuse = Some(412);
            let asked = take(&mut host, edit(edited.version, true))?;
            assert!(words(outcome(&mut host, asked).unwrap_err()).contains("Refresh and review"));
            assert_eq!(host.workspace.meeting(made.id)?.version, edited.version);

            let cancel = PlannerCommand::Change {
                change: Change::Cancel {
                    id: made.id,
                    version: edited.version,
                },
                notify: true,
            };
            let asked = take(&mut host, cancel)?;
            let left = meeting(outcome(&mut host, asked)?);
            assert!(left.cancelled && left.direct.is_none() && left.guests.is_empty());
            assert_eq!(pretend.service(Keeper::Google).events.len(), 1);

            host.workspace
                .save_brief(record.id, record.version, "What to ask")?;
            take(
                &mut host,
                PlannerCommand::Direct(DirectCommand::Disconnect {
                    keeper: Keeper::Google,
                }),
            )?;
            let kept = host.workspace.meeting(record.id)?;
            assert!(kept.cancelled && kept.direct.is_none());
            assert_eq!(kept.preparation.as_deref(), Some("What to ask"));
            assert_eq!(pretend.service(Keeper::Google).events.len(), 1);
            Ok(())
        },
    )
}

#[test]
fn a_deleted_meeting_takes_its_recordings_along() -> Result<()> {
    isolated("a_deleted_meeting_takes_its_recordings_along", |root| {
        let mut host = Host::new(Workspace::open(root)?, root.to_owned())?;
        let made = host.workspace.plan_meeting(
            None,
            Draft {
                title: "Review".into(),
                start: Some(soon()),
                minutes: 30,
                ..Default::default()
            },
            None,
            now(),
        )?;
        let folder = root.join("meeting-audio").join(made.id.to_string());
        std::fs::create_dir_all(&folder)?;
        std::fs::write(folder.join("1.tma"), "sound")?;
        host.meeting_questions.insert(
            7,
            MeetingQuestion {
                owner: WINDOW,
                meeting: made.id,
                text: BRIEF.into(),
                connection: "key".into(),
                after: false,
                brief: Some(made.version),
            },
        );
        let delete = |version| PlannerCommand::Delete {
            id: made.id,
            version,
        };
        let refused = take(&mut host, delete(made.version));
        assert!(words(refused.unwrap_err()).contains("still answering"));
        // The answer becomes the brief, not a part of the private chat.
        host.finish_meeting_answer(
            WINDOW,
            7,
            Ok(Reply::GeniAnswer(GeniResponse {
                text: " Decide on the price. ".into(),
                screen: None,
                work: None,
            })),
        )?;
        let written = host.workspace.meeting(made.id)?;
        assert_eq!(written.preparation.as_deref(), Some("Decide on the price."));
        assert!(written.preparation_current && written.geni_history.is_empty());

        assert!(take(&mut host, delete(made.version)).is_err());
        assert!(folder.exists());
        take(&mut host, delete(written.version))?;
        assert!(!folder.exists());
        assert!(host.workspace.meeting(made.id).is_err());
        Ok(())
    })
}

#[test]
fn after_the_call_geni_gets_the_notes_and_marks_what_was_asked_then() -> Result<()> {
    isolated(
        "after_the_call_geni_gets_the_notes_and_marks_what_was_asked_then",
        |root| {
            let mut host = Host::new(Workspace::open(root)?, root.to_owned())?;
            let made = host.workspace.plan_meeting(
                None,
                Draft {
                    title: "Review".into(),
                    start: Some(soon()),
                    minutes: 30,
                    ..Default::default()
                },
                None,
                now(),
            )?;
            let ask = |host: &mut Host, text: &str| -> Result<Vec<String>> {
                let closing = host.closing_words(made.id)?;
                let after = !closing.is_empty();
                let asked =
                    host.workspace
                        .meeting_question(made.id, text.into(), false, "key", closing)?;
                host.workspace.add_meeting_exchange(
                    made.id,
                    text.into(),
                    "Noted.".into(),
                    "key".into(),
                    after,
                )?;
                Ok(asked.into_iter().map(|message| message.text).collect())
            };
            let before = ask(&mut host, "What do I ask?")?;
            assert!(!before.iter().any(|text| text.contains("has ended")));
            assert_eq!(host.workspace.meeting(made.id)?.geni_after, None);

            let start = crate::calls::now();
            let belongs = togle_session::calls::CallMeeting {
                id: made.id,
                title: made.title.clone(),
            };
            let store = &mut host.calls.store;
            let call = store.begin(Some(belongs), String::new(), start)?;
            for (index, text) in ["The price stays at nine dollars", "Fine with me"]
                .into_iter()
                .enumerate()
            {
                let at = start + index as i64 * 5_000;
                store.heard(
                    call,
                    togle_session::calls::CallLine {
                        id: index as u64 + 1,
                        speaker: togle_session::calls::Speaker::Me,
                        text: text.into(),
                        at,
                        end: at + 1_000,
                        voice: None,
                    },
                )?;
            }
            // Nothing is over while the call runs.
            assert!(host.closing_words(made.id)?.is_empty());
            host.calls.store.finish(call, start + 60_000)?;
            host.calls.store.change(call, |call| {
                call.notes = Some(togle_session::calls::CallNotes {
                    text: "## Decisions\nThe price stays.".into(),
                    state: togle_session::calls::NotesState::Ready,
                    ..Default::default()
                });
                Ok(())
            })?;
            let after = ask(&mut host, "What did we decide?")?;
            assert!(
                after[1].contains("Work from the saved notes")
                    && after[1].contains("The price stays.")
            );
            assert!(after[2].contains("You: The price stays at nine dollars"));
            assert_eq!(after[3], "What do I ask?");
            assert_eq!(after.last().unwrap(), "What did we decide?");
            let saved = host.workspace.meeting(made.id)?;
            assert_eq!((saved.geni_history.len(), saved.geni_after), (4, Some(2)));
            for turn in 0..7 {
                assert!(ask(&mut host, &format!("Question {turn}"))?.len() <= 12);
            }
            // The oldest questions leave, and the mark moves with them.
            let saved = host.workspace.meeting(made.id)?;
            assert_eq!((saved.geni_history.len(), saved.geni_after), (16, Some(0)));
            Ok(())
        },
    )
}
