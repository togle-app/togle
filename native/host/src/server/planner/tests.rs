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

/// The window asks once and gets one answer, however long the meeting was.
#[cfg(feature = "voice")]
#[test]
fn a_recap_of_a_whole_day_reads_all_of_it() -> Result<()> {
    use std::sync::{Arc, Mutex};
    use togle_session::Action;
    isolated("a_recap_of_a_whole_day_reads_all_of_it", |root| {
        let home = root.join("codex").join("work");
        std::fs::create_dir_all(&home)?;
        let profile = json!({"provider": "codex", "id": "work", "name": "work"});
        std::fs::write(home.join("togle-profile.json"), profile.to_string())?;
        let mut host = Host::new(Workspace::open(root)?, root.to_owned())?;
        let heard = Arc::new(Mutex::new(Vec::<String>::new()));
        let seen = heard.clone();
        host.geni.pretend = Some(Arc::new(move |turn: &mut crate::geni::work::Turn<'_>| {
            let texts: Vec<_> = turn.messages.iter().map(|one| one.text.as_str()).collect();
            let mut all = seen.lock().unwrap();
            all.push(texts.join("\n"));
            Ok(format!("Answer {}.", all.len()))
        }));
        host.geni.use_profile("work".into())?;
        let meeting = host
            .workspace
            .save_meeting(None, None, "Workshop".into(), None, None)?;
        // Six hours of a hundred phrases for each file, and nothing in one.
        let said: Vec<_> = (0..180)
            .map(|file| match file {
                90 => String::new(),
                _ => (0..100)
                    .map(|line| format!("Phrase {file}-{line} is here.\n"))
                    .collect(),
            })
            .collect();
        let clip = host.voice.pretend_recording(meeting.id, &said)?;
        let ask = |text: &str, apart: bool, said_after, transcript| Action::AskMeetingGeni {
            id: meeting.id,
            text: text.into(),
            include_sources: false,
            transcript,
            live_transcript: false,
            result: None,
            apart,
            said_after,
        };
        let ticket = |host: &mut Host, action| match host.request(WINDOW, action)? {
            Reply::GeniTicket(ticket) => Ok(ticket),
            other => anyhow::bail!("no ticket: {other:?}"),
        };
        let wait = |host: &mut Host, ticket| loop {
            match host.request(WINDOW, Action::GeniAnswer { ticket })? {
                Reply::GeniPending => std::thread::sleep(std::time::Duration::from_millis(5)),
                Reply::GeniAnswer(answer) => return Ok::<_, anyhow::Error>(answer.text),
                other => anyhow::bail!("no answer: {other:?}"),
            }
        };

        let recap = ticket(&mut host, ask("Write a recap", true, Some(0), None))?;
        // One meeting has one question at a time, also between two steps.
        assert!(ticket(&mut host, ask("And now?", false, Some(0), None)).is_err());
        let answer = wait(&mut host, recap)?;
        let steps = std::mem::take(&mut *heard.lock().unwrap());
        assert_eq!(answer, format!("Answer {}.", steps.len()));
        let (last, parts) = steps.split_last().unwrap();
        assert!(parts.len() > 3 && last.contains("Write a recap"));
        assert!((1..=parts.len()).all(|nth| last.contains(&format!("Answer {nth}."))));
        let all = parts.join("\n");
        let phrases = all.lines().filter(|line| line.starts_with("Phrase"));
        let whole = said.iter().flat_map(|text| text.lines());
        assert!(phrases.eq(whole), "every phrase once, in its order");
        let kept = host.workspace.meeting(meeting.id)?;
        assert_eq!(kept.geni_history.len(), 2);
        assert_eq!(kept.geni_history[1].text, answer);

        // Another question about it says what it had to leave out.
        let question = ticket(&mut host, ask("Who checks?", false, None, Some(clip)))?;
        let answer = wait(&mut host, question)?;
        assert!(answer.starts_with("This meeting is too long for one question. The first "));
        assert!(answer.ends_with("isn’t part of this answer.\n\nAnswer 1."));
        let asked = std::mem::take(&mut *heard.lock().unwrap());
        assert!(asked[0].contains("Phrase 179-99 is here.") && !asked[0].contains("Phrase 0-0 "));

        // Someone stops in the middle. Nothing is asked after that.
        let recap = ticket(&mut host, ask("Write a recap", true, Some(0), None))?;
        while heard.lock().unwrap().len() < 2 {
            host.request(WINDOW, Action::GeniAnswer { ticket: recap })?;
        }
        host.request(WINDOW, Action::GeniCancel { ticket: recap })?;
        assert!(
            host.request(WINDOW, Action::GeniAnswer { ticket: recap })
                .is_err()
        );
        assert!(host.meeting_questions.is_empty());
        // The question that was on its way may still arrive, and no other one.
        let asked = heard.lock().unwrap().len();
        std::thread::sleep(std::time::Duration::from_millis(50));
        let after = heard.lock().unwrap().len();
        assert!(
            after <= asked + 1 && after < steps.len(),
            "{asked}, {after}"
        );
        assert_eq!(host.workspace.meeting(meeting.id)?.geni_history.len(), 4);
        Ok(())
    })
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
                ..Draft::default()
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

/// Someone recorded a meeting and wrote nothing down. The recording is
/// reached through the meeting alone.
#[test]
fn a_recorded_meeting_stays_when_its_calendar_lets_go_of_it() -> Result<()> {
    isolated(
        "a_recorded_meeting_stays_when_its_calendar_lets_go_of_it",
        |root| {
            let pretend = Pretend::start();
            let events = ["gone", "gone and recorded", "left", "left and recorded"];
            let event = |id: &&str| event(Keeper::Google, id, id, soon(), &[]);
            pretend.service(Keeper::Google).events = events.iter().map(event).collect();
            let mut host = Host::new(Workspace::open(root)?, root.to_owned())?;
            host.planning.calendars = Calendars::fixture(root, &pretend.base);
            host.planning.calendars.sign_in(Keeper::Google);
            let PlannerResult::Calendars(view) = take(&mut host, PlannerCommand::Calendars)? else {
                anyhow::bail!("no calendars");
            };
            assert_eq!(view.events.len(), events.len());
            for event in view.events {
                let recorded = event.title.ends_with("recorded");
                let event = DirectLink {
                    keeper: Keeper::Google,
                    event: event.id,
                };
                let record = meeting(take(&mut host, PlannerCommand::Open { event })?);
                if recorded {
                    let folder = root.join("meeting-audio").join(record.id.to_string());
                    std::fs::create_dir_all(&folder)?;
                    std::fs::write(folder.join("1.tma"), "sound")?;
                }
            }
            let titles = |host: &Host| {
                let mut titles: Vec<_> = host
                    .workspace
                    .meetings()
                    .into_iter()
                    .map(|row| (row.title, row.cancelled))
                    .collect();
                titles.sort();
                titles
            };
            let row = |title: &str, cancelled| (title.to_owned(), cancelled);

            // The organizer deletes two of them.
            pretend.service(Keeper::Google).events.drain(..2);
            let sync = DirectCommand::Sync {
                keeper: Keeper::Google,
            };
            take(&mut host, PlannerCommand::Direct(sync))?;
            let until = Instant::now() + Duration::from_secs(20);
            while titles(&host).len() == events.len() {
                ensure!(Instant::now() < until, "the calendar never answered");
                std::thread::sleep(Duration::from_millis(5));
                host.tick_planning();
            }
            let stay = [
                row("gone and recorded", true),
                row("left", false),
                row("left and recorded", false),
            ];
            assert_eq!(titles(&host), stay);

            let disconnect = DirectCommand::Disconnect {
                keeper: Keeper::Google,
            };
            take(&mut host, PlannerCommand::Direct(disconnect))?;
            let stay = [
                row("gone and recorded", true),
                row("left and recorded", true),
            ];
            assert_eq!(titles(&host), stay);
            Ok(())
        },
    )
}

#[test]
fn a_message_gets_one_meeting_whichever_way_it_is_answered() -> Result<()> {
    isolated(
        "a_message_gets_one_meeting_whichever_way_it_is_answered",
        |root| {
            let pretend = Pretend::start();
            let start = soon() + 7_200;
            let mut host = Host::new(Workspace::open(root)?, root.to_owned())?;
            host.planning.calendars = Calendars::fixture(root, &pretend.base);
            host.planning.calendars.sign_in(Keeper::Google);
            let create = |keeper| PlannerCommand::Change {
                change: Change::Create {
                    draft: Draft {
                        title: "Kick-off".into(),
                        keeper,
                        start: Some(start),
                        minutes: 30,
                        agenda: Some("Bring the numbers".into()),
                        request: Some("message-1".into()),
                        ..Draft::default()
                    },
                },
                notify: true,
            };
            let asked = take(&mut host, create(Keeper::Google))?;
            // Not even while the calendar is still asked.
            let refused = take(&mut host, create(Keeper::Togle));
            assert!(words(refused.unwrap_err()).contains("has a meeting already"));
            let made = meeting(outcome(&mut host, asked)?);
            assert_eq!(made.agenda, "Bring the numbers");
            assert_eq!(made.request.as_deref(), Some("message-1"));
            let sent = pretend.asked(Keeper::Google, "POST").pop().unwrap();
            assert_eq!(sent.body["description"], "Bring the numbers");
            assert!(take(&mut host, create(Keeper::Google)).is_err());

            // A change that says nothing about them keeps both.
            let edit = PlannerCommand::Change {
                change: Change::Edit {
                    id: made.id,
                    version: made.version,
                    draft: Draft {
                        title: "Start".into(),
                        agenda: None,
                        request: None,
                        ..made.draft()
                    },
                },
                notify: false,
            };
            let asked = take(&mut host, edit)?;
            let edited = meeting(outcome(&mut host, asked)?);
            assert_eq!(edited.agenda, "Bring the numbers");
            assert_eq!(edited.request.as_deref(), Some("message-1"));
            let sent = pretend.asked(Keeper::Google, "PATCH").pop().unwrap();
            assert!(sent.body.get("description").is_none());

            // Off the calendar, the message can have another.
            let cancel = PlannerCommand::Change {
                change: Change::Cancel {
                    id: made.id,
                    version: edited.version,
                },
                notify: false,
            };
            let asked = take(&mut host, cancel)?;
            outcome(&mut host, asked)?;
            let again = meeting(take(&mut host, create(Keeper::Togle))?);
            assert_eq!(again.agenda, "Bring the numbers");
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
                left_out: None,
                steps: None,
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
fn a_private_question_gets_the_shared_result_as_it_is_now() -> Result<()> {
    isolated(
        "a_private_question_gets_the_shared_result_as_it_is_now",
        |root| {
            let [work, home] = ["Work", "Home"]
                .map(|name| crate::local::save(Provider::Codex, None, name).unwrap());
            let project = root.join("Project");
            std::fs::create_dir(&project)?;
            std::fs::write(
                root.join("workspace.json"),
                json!({"format": 1, "next_task": 0, "tasks": [], "next_job": 1, "jobs": [
                    job(1, "Calendar", &work.schedule_key(), "calendar", &project)],
                    "reports": {"1": planned(1, "event", "Release review", soon())}})
                .to_string(),
            )?;
            let says = |words: &str| {
                let folder = root.join("terminal-sessions");
                std::fs::create_dir_all(&folder).unwrap();
                let record = json!({
                    "session": {"id": 7, "pid": 0, "folder": project, "label": "Friday release",
                        "cli": {"provider": "codex", "id": work.id, "name": "Work"}},
                    "draft": {"text": "", "version": 0},
                    "messages": [
                        {"id": "1", "user": true, "text": "Run the release checks."},
                        {"id": "2", "user": false, "text": words}],
                    "queue": [], "next": 3});
                std::fs::write(folder.join("7.json"), record.to_string()).unwrap();
            };
            says("47 of 48 checks passed.");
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
            let source = MeetingSourceId::Agent(7);
            let ask = |host: &mut Host| -> Result<Vec<String>> {
                let question = "Can we ship?".to_owned();
                let mut messages = host.workspace.meeting_question(
                    invited.id,
                    question,
                    false,
                    None,
                    Vec::new(),
                )?;
                host.include_result(invited.id, &source, &mut messages)?;
                Ok(messages.into_iter().map(|message| message.text).collect())
            };
            let allow = |host: &mut Host, account: String| -> Result<()> {
                let PlannerResult::Access(rows) = take(host, PlannerCommand::Access)? else {
                    anyhow::bail!("no access");
                };
                take(
                    host,
                    PlannerCommand::Allow {
                        calendar: CalendarScope::Agent(1),
                        revision: rows[0].revision.clone(),
                        accounts: vec![account],
                    },
                )?;
                Ok(())
            };
            let result = |asked: &[String]| asked[asked.len() - 2].clone();

            // Nobody allowed this account for the calendar.
            let refused = ask(&mut host)?;
            assert!(result(&refused).contains("access to it changed"));
            assert!(!refused.iter().any(|text| text.contains("47 of 48")));

            allow(&mut host, work.schedule_key())?;
            let asked = ask(&mut host)?;
            assert_eq!(asked.last().unwrap(), "Can we ship?");
            assert!(result(&asked).contains("“Friday release”"));
            assert!(result(&asked).contains("47 of 48 checks passed."));

            // Each question reads it again, and the saved meeting keeps none of it.
            says("All 48 checks passed.");
            assert!(result(&ask(&mut host)?).contains("All 48 checks passed."));
            let saved = serde_json::to_string(&host.workspace.meeting(invited.id)?)?;
            assert!(!saved.contains("checks passed"));

            allow(&mut host, home.schedule_key())?;
            let gone = ask(&mut host)?;
            assert!(!gone.iter().any(|text| text.contains("checks passed")));

            // A recap that others read leaves the private questions out.
            let (question, answer) = ("Is it safe?", "One check is open.");
            host.workspace.add_meeting_exchange(
                invited.id,
                question.into(),
                answer.into(),
                "key".into(),
                false,
            )?;
            let with = |earlier: Option<&str>| {
                let words = "Write a recap.".to_owned();
                let asked =
                    host.workspace
                        .meeting_question(invited.id, words, false, earlier, Vec::new());
                let asked = asked.unwrap().into_iter();
                asked.filter(|message| message.text == answer).count()
            };
            assert_eq!((with(Some("key")), with(None)), (1, 0));
            Ok(())
        },
    )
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
                let asked = host.workspace.meeting_question(
                    made.id,
                    text.into(),
                    false,
                    Some("key"),
                    closing,
                )?;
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
            // All questions stay, and an answer reads the last ones only.
            let saved = host.workspace.meeting(made.id)?;
            assert_eq!((saved.geni_history.len(), saved.geni_after), (18, Some(2)));
            Ok(())
        },
    )
}
