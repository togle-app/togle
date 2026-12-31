//! Sessions that work together on a real host, with a pretend agent in a real
//! terminal and an empty data folder. The tools are called as the server of
//! the tools calls them.
use super::{
    super::tests::{Desk, keys, rehearse},
    *,
};
use crate::{local, server::Host, workspace::Workspace};
mod standing;
use std::{
    fs,
    sync::atomic::{AtomicU32, Ordering},
    thread,
    time::{Duration, Instant},
};
use togle_session::{
    Action, GroupChange, Provider, Reply,
    collab::{EMPTY, TOO_LONG},
    team::{Child, Link, Request as Team, Response as Told, Settings},
};

const TEST: &str =
    "server::geni_sessions::partners::tests::workspace_messages_are_separate_from_private_progress";

#[test]
fn automatic_sample_edits_are_scoped_to_one_confirmed_attempt() -> Result<()> {
    rehearse(
        "server::geni_sessions::partners::tests::automatic_sample_edits_are_scoped_to_one_confirmed_attempt",
        |root| {
            use togle_session::{
                collab::Sample,
                teams::{Member, Team as Roster},
            };
            crate::cli::tools::offer(root, Path::new("togle-partner-test"))?;
            let mut d = Desk::new(root)?;
            let (lead, worker, other) = (agent(&mut d), agent(&mut d), agent(&mut d));
            let mut team = Roster {
                id: "inbox".into(),
                revision: 0,
                name: "Inbox".into(),
                members: [lead, worker, other]
                    .into_iter()
                    .enumerate()
                    .map(|(i, session)| Member {
                        session,
                        level: i as u8,
                        role: format!("Member {i}"),
                        prompt: "Propose a change".into(),
                        ..Default::default()
                    })
                    .collect(),
            };
            d.host.save_local_team(team.clone(), false)?;
            d.host
                .start_local_goal("inbox".into(), 1, "copy".into(), "Improve Inbox".into())?;
            d.host.offer_goals(lead)?;
            d.host.goal_status(lead, "copy".into(), false, true)?;
            let original = "const label = 'Inbox';\n";
            let sample = |id: &str, goal: &str, worker: u64| Call::AssignTask {
                team: None,
                session: name(&Key::here(worker)),
                text: "Suggest clearer copy".into(),
                goal: Some(goal.into()),
                parent: None,
                id: id.into(),
                sample: Some(Sample {
                    name: "inbox.js".into(),
                    source: original.into(),
                }),
            };
            let edit = |id: &str| Call::StageEdit {
                message: id.into(),
                find: "Inbox".into(),
                replace: "Unread".into(),
            };
            assert!(!d.host.cli[&lead].chat().yolo.enabled);
            assert!(!d.host.cli[&worker].chat().yolo.enabled);
            let id = gone(tool(&mut d, lead, sample("copy1", "copy", worker))).message;
            let second = gone(tool(&mut d, lead, sample("copy2", "copy", other))).message;
            mail(&mut d, other);
            assert!(matches!(
                tool(&mut d, other, edit(&id)),
                Answer::Refused { .. }
            ));
            assert!(matches!(
                tool(&mut d, worker, edit(&second)),
                Answer::Refused { .. }
            ));
            assert!(matches!(
                tool(&mut d, worker, edit(&id)),
                Answer::Refused { .. }
            ));
            let delivered = mail(&mut d, worker).1.remove(0);
            assert_eq!(
                delivered.assignment.unwrap().sample.unwrap().source,
                original
            );
            assert!(matches!(
                tool(&mut d, lead, edit(&id)),
                Answer::Refused { .. }
            ));
            let Answer::Task(task) = d.host.task_status(worker, &id, false)? else {
                bail!("Missing task")
            };
            assert_eq!(task.automatic_action.as_deref(), Some("stage_edit"));
            assert!(!task.leader_automatic && !task.effective_automatic);
            assert!(
                d.host
                    .stage_edit(worker, &id, "Missing", "Invalid")
                    .is_err()
            );
            for _ in 0..2 {
                assert!(matches!(
                    tool(&mut d, worker, edit(&id)),
                    Answer::Confirmed { .. }
                ));
            }
            assert!(d.host.stage_edit(worker, &id, "Inbox", "Changed").is_err());
            let g = d.host.setup(lead)?.goals.remove(0);
            let patch = g.activity[0].patch.as_deref().context("No patch")?;
            assert_eq!(
                patch,
                "--- a/inbox.js\n+++ b/inbox.js\n@@ -1,1 +1,1 @@\n-const label = 'Inbox';\n+const label = 'Unread';\n"
            );
            assert!(!d.host.cli[&worker].chat().yolo.enabled);
            // Repeating the human goal cannot reset its one-proposal limit.
            d.host
                .start_local_goal("inbox".into(), 1, "copy".into(), "Improve Inbox".into())?;
            assert_eq!(
                no(tool(&mut d, other, edit(&second))),
                "This goal already has a proposal."
            );
            let Answer::Task(next) = d.host.task_status(other, &second, false)? else {
                bail!("Missing second task")
            };
            assert!(next.automatic_action.is_none());
            d.host.complete_task(other, &second, "Reviewed")?;
            d.host.complete_task(worker, &id, "Proposed")?;
            d.host
                .finish_goal(lead, "copy".into(), Some("One proposal".into()))?;
            let Answer::GoalState { activity, .. } =
                d.host.goal_status(lead, "copy".into(), false, false)?
            else {
                bail!("Missing goal")
            };
            assert_eq!(activity[0].patch.as_deref(), Some(patch));
            assert!(activity[1].patch.is_none());
            assert!(
                d.host.leading.partners.book.goals()?[0]
                    .activity
                    .iter()
                    .all(|r| r.patch.is_none())
            );
            assert!(!d.host.cli[&lead].chat().yolo.enabled);
            d.host
                .start_local_goal("inbox".into(), 1, "guard".into(), "Check scope".into())?;
            d.host.offer_goals(lead)?;
            d.host.goal_status(lead, "guard".into(), false, true)?;
            let assign = |id: &str| sample(id, "guard", worker);
            let private = gone(tool(&mut d, lead, assign("private"))).message;
            let journal = &d.host.cli[&worker];
            let draft =
                journal.draft("Personal draft".into(), None, journal.chat().draft.version)?;
            let waiting = |goals: Vec<togle_session::teams::Goal>| {
                goals
                    .iter()
                    .flat_map(|g| &g.activity)
                    .any(|a| a.message == private && a.waiting_for_input)
            };
            assert!(waiting(d.host.setup(lead)?.goals));
            assert!(!waiting(d.host.setup(other)?.goals));
            assert!(!waiting(d.host.leading.partners.book.goals()?.to_vec()));
            let Answer::GoalState { activity, .. } =
                d.host.goal_status(lead, "guard".into(), false, false)?
            else {
                bail!("Missing activity")
            };
            assert!(activity[0].waiting_for_input);
            assert!(!serde_json::to_string(&activity)?.contains("Personal draft"));
            mail(&mut d, worker);
            assert!(!waiting(d.host.setup(lead)?.goals));
            assert!(matches!(
                tool(&mut d, worker, edit(&private)),
                Answer::Refused { .. }
            ));
            d.host.cli[&worker].draft(String::new(), None, draft.version)?;
            d.host.resolve_mail(worker, &private, false)?;
            let Answer::Task(blocked) = d.host.task_status(worker, &private, false)? else {
                bail!("Missing confirmed task")
            };
            assert!(
                blocked.active && blocked.sample.is_some() && blocked.automatic_action.is_none()
            );
            assert!(blocked.guidance.contains("revoke this task"));
            assert!(!blocked.guidance.contains("Personal draft"));
            assert!(matches!(
                tool(&mut d, worker, edit(&private)),
                Answer::Refused { .. }
            ));
            d.host.task_status(lead, &private, true)?;
            let replacement = gone(tool(&mut d, lead, assign("replacement"))).message;
            assert_ne!(replacement, private);
            mail(&mut d, worker);
            let Answer::Task(reissued) = d.host.task_status(worker, &replacement, false)? else {
                bail!("Missing replacement")
            };
            assert_eq!(reissued.automatic_action.as_deref(), Some("stage_edit"));
            assert!(
                d.host
                    .stage_edit(worker, &private, "Inbox", "Stale")
                    .is_err()
            );
            d.host.task_status(lead, &replacement, true)?;
            let stopped = gone(tool(&mut d, lead, assign("stop"))).message;
            mail(&mut d, worker);
            d.host.cli[&worker].simulate_task_stop();
            assert!(matches!(
                tool(&mut d, worker, edit(&stopped)),
                Answer::Refused { .. }
            ));
            let role = gone(tool(&mut d, lead, assign("role"))).message;
            let personal = gone(tool(&mut d, lead, assign("personal"))).message;
            mail(&mut d, worker);
            let question =
                d.host.cli[&worker].asks_for("Bash", serde_json::json!({"command":"unrelated"}));
            assert!(matches!(
                tool(&mut d, worker, edit(&personal)),
                Answer::Refused { .. }
            ));
            assert!(
                d.host.cli[&worker]
                    .chat()
                    .pending
                    .iter()
                    .any(|q| q.id == question)
            );
            d.host.cli[&worker].decide(question, false, false)?;
            team.revision = 1;
            team.members[1].role = "New role".into();
            d.host.save_local_team(team, false)?;
            assert!(matches!(
                tool(&mut d, worker, edit(&role)),
                Answer::Refused { .. }
            ));
            assert!(
                d.host.leading.partners.book.goals()?[1]
                    .activity
                    .iter()
                    .all(|r| r.patch.is_none())
            );
            // Simulate a fresh host. An identical old StartGoal cannot grant
            // a second proposal after the volatile state has disappeared.
            d.host.leading.partners.proposals.clear();
            d.host
                .start_local_goal("inbox".into(), 2, "restart".into(), "Restart".into())?;
            d.host.leading.partners.proposals.clear();
            d.host
                .start_local_goal("inbox".into(), 2, "restart".into(), "Restart".into())?;
            d.host.offer_goals(lead)?;
            d.host.goal_status(lead, "restart".into(), false, true)?;
            assert!(matches!(
                tool(&mut d, lead, sample("retry", "restart", worker)),
                Answer::Refused { .. }
            ));
            fs::write(root.join("completed"), b"")?;
            Ok(())
        },
    )
}

#[test]
fn inbox_goal_one_answer() -> Result<()> {
    rehearse(
        "server::geni_sessions::partners::tests::inbox_goal_one_answer",
        |root| {
            use togle_session::teams::{Member, Team as Roster};
            crate::cli::tools::offer(root, Path::new("togle-partner-test"))?;
            let mut d = Desk::new(root)?;
            let (lead, review, app, backend) =
                (agent(&mut d), agent(&mut d), agent(&mut d), agent(&mut d));
            let goal = "Improve the Inbox experience, discuss it with Design Reviewer, implement it with Opensource and Stu, and test everything.";
            d.host.save_local_team(
                Roster {
                    id: "desk".into(),
                    revision: 0,
                    name: "Inbox".into(),
                    members: [
                        (lead, 0, "Lead"),
                        (review, 0, "Design Reviewer"),
                        (app, 1, "Opensource"),
                        (backend, 1, "Stu"),
                    ]
                    .into_iter()
                    .map(|(session, level, role)| Member {
                        session,
                        level,
                        role: role.into(),
                        prompt: "Synthetic only".into(),
                        ..Default::default()
                    })
                    .collect(),
                },
                false,
            )?;
            d.host
                .start_local_goal("desk".into(), 1, "inbox".into(), goal.into())?;
            assert_eq!(d.host.offer_goals(lead)?[0].text, goal);
            d.host.goal_status(lead, "inbox".into(), false, true)?;
            assert!(
                d.host
                    .assign_task(
                        lead,
                        &name(&Key::here(review)),
                        "Review",
                        "peer",
                        None,
                        Some("inbox".into()),
                        None,
                        None
                    )
                    .is_err()
            );
            send(&mut d, lead, review, "Discuss Inbox", "discuss");
            let note = mail(&mut d, review).1.remove(0);
            d.host
                .reply_message(review, &note.message, "Show unread", "review", false)?;
            assert_eq!(mail(&mut d, lead).1[0].text, "Show unread");
            for (worker, id) in [(app, "app"), (backend, "backend")] {
                d.host.assign_task(
                    lead,
                    &name(&Key::here(worker)),
                    "Implement and test unread",
                    id,
                    None,
                    Some("inbox".into()),
                    None,
                    None,
                )?;
                let task = mail(&mut d, worker).1.remove(0);
                for _ in 0..2 {
                    d.host.complete_task(worker, &task.message, id)?;
                }
                assert_eq!(
                    mail(&mut d, lead).1.iter().filter(|g| g.text == id).count(),
                    1
                );
            }
            d.host
                .finish_goal(lead, "inbox".into(), Some("Both tested".into()))?;
            let book = &mut d.host.leading.partners.book;
            *book = Book::new(book.root());
            let g = &d.host.setup(lead)?.goals[0];
            assert_eq!(g.activity.len(), 2);
            assert!(g.activity.iter().all(|r| r.result.is_some()));
            assert_eq!(g.summary.as_deref(), Some("Both tested"));
            fs::write(root.join("completed"), b"")?;
            Ok(())
        },
    )
}

#[test]
fn one_designated_lead_with_two_level_zero_peers() -> Result<()> {
    let test =
        "server::geni_sessions::partners::tests::one_designated_lead_with_two_level_zero_peers";
    rehearse(test, |root| {
        use togle_session::teams::{Member, Stage, Team as Roster};
        crate::cli::tools::offer(root, Path::new("togle-partner-test"))?;
        let mut desk = Desk::new(root)?;
        let (lead, peer, worker) = (agent(&mut desk), agent(&mut desk), agent(&mut desk));
        let mut team = Roster {
            id: "review".into(),
            name: "Review".into(),
            revision: 0,
            members: [(lead, 0), (peer, 0), (worker, 2)]
                .into_iter()
                .map(|(session, level)| Member {
                    session,
                    level,
                    role: "Review".into(),
                    prompt: format!("Instructions for {session}"),
                    ..Default::default()
                })
                .collect(),
        };
        let host = &mut desk.host;
        host.save_local_team(team.clone(), true)?;
        assert!(host.save_local_team(team.clone(), false).is_err());
        let text = "review ".repeat(428) + "done";
        assert_eq!(text.len(), 3000);
        let start = |host: &mut Host| {
            host.start_local_goal("review".into(), 1, "unique".into(), text.clone())
        };
        start(host)?;
        start(host)?;
        assert!(host.offer_goals(peer)?.is_empty());
        let goals = host.offer_goals(lead)?;
        assert_eq!(goals.len(), 1);
        assert_eq!(goals[0].text, text);
        assert_eq!(goals[0].context.member.session, lead);
        let book = &mut host.leading.partners.book;
        *book = Book::new(book.root());
        start(host)?;
        assert!(host.offer_goals(lead)?.is_empty());
        assert_eq!(host.unconfirmed_goals(lead)?, ["unique"]);
        assert!(
            host.goal_status(peer, "unique".into(), true, false)
                .is_err()
        );
        assert!(host.edge("unique", lead, worker, true).is_err());
        host.goal_status(lead, "unique".into(), false, true)?;
        host.goal_status(lead, "unique".into(), false, true)?;
        assert!(host.edge("unique", lead, peer, true).is_err());
        assert!(host.edge("unique", peer, lead, true).is_err());
        assert!(host.edge("unique", worker, lead, false).is_err());
        host.edge("unique", lead, worker, true)?;
        host.edge("unique", peer, worker, true)?;
        assert!(
            host.finish_goal(peer, "unique".into(), Some("Summary".into()))
                .is_err()
        );
        host.finish_goal(lead, "unique".into(), Some("Summary".into()))?;
        start(host)?;
        assert_eq!(
            host.leading.partners.book.goals()?[0].stage,
            Stage::Finished
        );
        assert!(host.edge("unique", lead, worker, true).is_err());
        team.members.swap(0, 1);
        team.revision = 1;
        host.save_local_team(team, false)?;
        host.start_local_goal("review".into(), 2, "next".into(), "New review".into())?;
        assert!(host.offer_goals(lead)?.is_empty());
        assert_eq!(host.offer_goals(peer)?.len(), 1);
        fs::write(root.join("completed"), b"")?;
        Ok(())
    })
}

#[test]
fn assignments_keep_the_leader_and_never_switch_worker_permissions() -> Result<()> {
    let test = "server::geni_sessions::partners::tests::assignments_keep_the_leader_and_never_switch_worker_permissions";
    rehearse(test, |root| {
        crate::cli::tools::offer(root, Path::new("togle-partner-test"))?;
        let mut d = Desk::new(root)?;
        let (a, b, c) = (agent(&mut d), agent(&mut d), agent(&mut d));
        let set = |desk: &Desk, who: u64, on: bool| {
            let j = &desk.host.cli[&who];
            j.set_yolo(on, j.chat().yolo.version)
        };
        let assign = |to: u64, id: &str, parent: Option<&str>| Call::AssignTask {
            team: None,
            sample: None,
            goal: parent.is_none().then(|| "goal1".into()),
            session: name(&Key::here(to)),
            id: id.into(),
            text: "Review this patch".into(),
            parent: parent.map(str::to_owned),
        };
        let status = |id: &str, revoke| Call::TaskStatus {
            message: id.into(),
            revoke,
        };
        use togle_session::teams::{Member, Team as Roster};
        let mut team = Roster {
            id: "team1".into(),
            name: "Example".into(),
            revision: 0,
            members: [a, b, c]
                .into_iter()
                .enumerate()
                .map(|(i, session)| Member {
                    session,
                    role: format!("Role {i}"),
                    prompt: "Coordinate this change".into(),
                    level: i as u8,
                    ..Default::default()
                })
                .collect(),
        };
        assert!(matches!(
            tool(&mut d, a, assign(b, "no-goal", None)),
            Answer::Refused { .. }
        ));
        d.host.save_local_team(team.clone(), false)?;
        team.revision = 1;
        let mut duplicate = team.clone();
        duplicate.id = "other".into();
        duplicate.revision = 0;
        duplicate.members.reverse();
        assert!(d.host.save_local_team(duplicate, false).is_err());
        let start = |d: &mut Desk| {
            d.host
                .start_local_goal("team1".into(), 1, "goal1".into(), "Review the patch".into())
        };
        start(&mut d)?;
        assert!(d.host.offer_goals(b)?.is_empty());
        assert_eq!(d.host.offer_goals(a)?.len(), 1);
        start(&mut d)?;
        assert!(d.host.offer_goals(a)?.is_empty());
        assert!(
            d.host
                .finish_goal(b, "goal1".into(), Some("Summary".into()))
                .is_err()
        );
        assert!(d.host.goal_status(b, "goal1".into(), true, false).is_err());
        assert_eq!(d.host.unconfirmed_goals(a)?, ["goal1"]);
        assert!(matches!(
            d.host.goal_status(a, "goal1".into(), true, false)?,
            Answer::GoalState { entry: Some(_), .. }
        ));
        d.host.goal_status(a, "goal1".into(), false, true)?;
        assert!(d.host.goal_status(a, "goal1".into(), true, false).is_err());
        set(&d, b, true)?;
        assert!(no(tool(&mut d, a, assign(b, "reverse", None))).contains("automatic"));
        assert!(d.host.cli[&b].chat().yolo.enabled);
        set(&d, b, false)?;
        set(&d, a, true)?;
        let ab = gone(tool(&mut d, a, assign(b, "b", None))).message;
        let ac = gone(tool(&mut d, a, assign(c, "c", None))).message;
        assert_eq!(no(tool(&mut d, c, status(&ab, true))), UNKNOWN_MESSAGE);
        assert_eq!(
            no(tool(&mut d, c, assign(b, "forged", Some(&ab)))),
            UNKNOWN_MESSAGE
        );
        assert!(no(tool(&mut d, b, assign(c, "unconfirmed", Some(&ab)))).contains("Confirm"));
        let delivered = mail(&mut d, b).1;
        let row = delivered.iter().find(|got| got.message == ab).unwrap();
        let assignment = row.assignment.as_ref().unwrap();
        assert_eq!(row.text, "Review this patch");
        assert!(
            assignment.active && assignment.leader_automatic && !assignment.effective_automatic
        );
        assert_eq!(assignment.leader, name(&Key::here(a)));
        assert!(!d.host.cli[&b].chat().yolo.enabled);
        let bc = gone(tool(&mut d, b, assign(c, "bc", Some(&ab)))).message;
        let rows = mail(&mut d, c).1;
        let sub = rows
            .iter()
            .find(|got| got.message == bc)
            .unwrap()
            .assignment
            .as_ref()
            .unwrap();
        assert_eq!(sub.context.as_ref().unwrap().member.role, "Role 2");
        assert_eq!(sub.root, ab);
        assert!(matches!(
            tool(&mut d, c, assign(b, "up", Some(&bc))),
            Answer::Refused { .. }
        ));
        team.members[2].level = 5;
        d.host.save_local_team(team.clone(), false)?;
        assert!(d.host.active_task(&bc)?);
        d.host.goal_status(a, "goal1".into(), false, false)?;
        assert_eq!(sub.leader, assignment.leader);
        assert_eq!(sub.expires_at_ms, assignment.expires_at_ms);
        let blocked = gone(tool(
            &mut d,
            c,
            Call::EscalateTask {
                message: bc.clone(),
                text: "Need a decision".into(),
                id: "blocked".into(),
            },
        ));
        assert_eq!(blocked.to, name(&Key::here(a)));
        gone(reply(&mut d, b, &ab, "First review", "review-b"));
        gone(reply(&mut d, c, &ac, "Second review", "review-c"));
        let reports = mail(&mut d, a).1;
        for text in ["First review", "Second review", "Need a decision"] {
            assert!(
                reports
                    .iter()
                    .any(|got| got.text.contains(text) && got.assignment.is_none())
            );
        }
        let active = |answer| match answer {
            Answer::Task(task) => task.active,
            other => panic!("{other:?}"),
        };
        assert!(!active(tool(&mut d, a, status(&ab, true))));
        assert!(!active(tool(&mut d, c, status(&bc, false))));
        assert!(active(tool(&mut d, c, status(&ac, false))));
        assert_eq!(gone(tool(&mut d, a, assign(b, "b", None))).message, ab);
        assert!(!active(tool(&mut d, b, status(&ab, false))));
        set(&d, a, false)?;
        set(&d, a, true)?;
        assert!(!active(tool(&mut d, c, status(&ac, false))));
        set(&d, a, false)?;
        let manual = gone(tool(&mut d, a, assign(b, "manual", None))).message;
        set(&d, a, true)?;
        let waiting = mail(&mut d, b).1;
        let stale = waiting.iter().find(|got| got.message == manual).unwrap();
        assert!(!stale.assignment.as_ref().unwrap().active);
        assert!(!stale.text.contains("Review this patch"));
        let lost = gone(tool(&mut d, a, assign(b, "lost", None))).message;
        team.revision = 2;
        team.members[2].level = 1;
        d.host.save_local_team(team.clone(), false)?;
        assert!(!d.host.active_task(&lost)?);
        team.revision = 3;
        team.members[2].level = 2;
        d.host.save_local_team(team, false)?;
        assert!(!d.host.active_task(&lost)?);
        d.host.leading.partners.tasks.clear();
        let restarted = mail(&mut d, b).1;
        let reference = restarted.iter().find(|got| got.message == lost).unwrap();
        assert!(reference.assignment.is_none() && !reference.text.contains("Review this patch"));
        assert!(no(tool(&mut d, a, assign(b, "lost", None))).contains("expired"));
        fs::write(root.join("completed"), b"")?;
        Ok(())
    })
}

#[test]
fn only_the_recipient_can_answer_after_history_rolls_over() -> Result<()> {
    let test = "server::geni_sessions::partners::tests::only_the_recipient_can_answer_after_history_rolls_over";
    rehearse(test, |root| {
        crate::cli::tools::offer(root, Path::new("togle-partner-test"))?;
        let mut desk = Desk::new(root)?;
        let (one, two, other) = (agent(&mut desk), agent(&mut desk), agent(&mut desk));
        let first = gone(send(&mut desk, one, two, "Check once", "first"));
        until_received(&mut desk, one, &first.message);
        desk.rests(two);
        let second = gone(send(&mut desk, one, two, "Legacy message", "second"));
        until_received(&mut desk, one, &second.message);
        let book = &mut desk.host.leading.partners.book;
        book.edit(&second.message, |kept| {
            kept.letter.receipt = Receipt::Unknown
        })?;
        book.unrelated_deliveries()?;
        assert!(mail(&mut desk, two).1.is_empty());
        for (request, own) in [(&first.message, "first"), (&second.message, "second")] {
            assert_eq!(
                no(reply(&mut desk, other, request, "Forged", "wrong")),
                UNKNOWN_MESSAGE
            );
            let id = format!("reply-{own}");
            let answer = gone(reply(&mut desk, two, request, "Checked once", &id));
            assert!(
                desk.host
                    .leading
                    .partners
                    .book
                    .old_route(request)?
                    .unwrap()
                    .received
            );
            let retry = gone(reply(&mut desk, two, request, "Checked once", &id));
            assert_eq!(answer.message, retry.message);
            until_received(&mut desk, two, &answer.message);
            let received = mail(&mut desk, one).1;
            let got = received
                .iter()
                .find(|got| got.message == answer.message)
                .unwrap();
            assert_eq!(got.answers.as_deref(), Some(own));
            desk.rests(one);
        }
        desk.host
            .leading
            .partners
            .book
            .forget(&[one].into_iter().collect())?;
        assert_eq!(
            no(reply(&mut desk, two, &first.message, "Too late", "late")),
            UNKNOWN_MESSAGE
        );
        fs::write(root.join("completed"), b"")?;
        Ok(())
    })
}

#[test]
fn workspace_messages_are_separate_from_private_progress() -> Result<()> {
    rehearse(TEST, |root| {
        crate::cli::tools::offer(root, Path::new("togle-partner-test"))?;
        let mut desk = Desk::new(root)?;
        discovery_does_not_expose_private_progress(&mut desk);
        let (one, two) = progress_is_shared_separately(&mut desk);
        a_message_arrives_once(&mut desk, one, two);
        nothing_is_typed_that_is_not_noted(&mut desk, one, two);
        an_answer_goes_back_and_nowhere_else(&mut desk, one, two);
        ambiguous_delivery_can_be_answered_only_by_the_recipient(&mut desk, one, two);
        one_badge_counts_multiple_senders(&mut desk, one, two);
        ending_progress_keeps_the_conversation(&mut desk, one, two);
        worker_settings_do_not_block_agent_messages(&mut desk, one, two);
        geni_links_manage_work_and_progress_only(&mut desk, one);
        a_coordinator_link_and_an_independent_reverse_grant(&mut desk);
        long_exchanges_have_no_turn_limit(&mut desk, one, two);
        lost_tool_responses_are_recoverable(&mut desk, one, two)?;
        new_agents_start_without_the_tools(&mut desk, one, two);
        a_deleted_session_is_like_none(&mut desk, one, two)?;
        a_new_host_knows_what_was_sent(desk, root)?;
        fs::write(root.join("completed"), b"")?;
        Ok(())
    })
}

pub(super) fn tool(desk: &mut Desk, me: u64, call: Call) -> Answer {
    let answer = desk.host.tool(me, call);
    answer.unwrap_or_else(|error| Answer::Refused {
        text: error.to_string(),
    })
}

pub(super) fn send(desk: &mut Desk, me: u64, to: u64, text: &str, id: &str) -> Answer {
    let call = Call::SendMessage {
        session: name(&Key::here(to)),
        text: text.into(),
        id: id.into(),
    };
    tool(desk, me, call)
}

pub(super) fn reply(desk: &mut Desk, me: u64, message: &str, text: &str, id: &str) -> Answer {
    let call = Call::Reply {
        message: message.into(),
        text: text.into(),
        id: id.into(),
        only_receipt: false,
    };
    tool(desk, me, call)
}

pub(super) fn seen(desk: &mut Desk, me: u64) -> Vec<Seen> {
    match tool(desk, me, Call::ListSessions {}) {
        Answer::Sessions { sessions, .. } => sessions,
        other => panic!("Expected sessions, got {other:?}"),
    }
}

pub(super) fn no(answer: Answer) -> String {
    match answer {
        Answer::Refused { text } => text,
        other => panic!("Expected a refusal, got {other:?}"),
    }
}

pub(super) fn gone(answer: Answer) -> Sent {
    match answer {
        Answer::Sent(sent) => sent,
        other => panic!("Expected a message, got {other:?}"),
    }
}

pub(super) fn mail(desk: &mut Desk, me: u64) -> (Vec<Sent>, Vec<Got>) {
    // Simulate a client that actually received the response. Tests for
    // dropped responses call check_mail directly and skip this step.
    let check = Call::CheckMessages {
        cursor: None,
        confirm: None,
        recover: None,
    };
    match tool(desk, me, check) {
        Answer::Messages { sent, received, .. } => {
            for got in received.iter().filter(|got| got.new) {
                assert!(got.needs_confirmation);
                let answer = desk.host.resolve_mail(me, &got.message, false).unwrap();
                assert!(matches!(answer, Answer::Confirmed { message } if message == got.message));
            }
            (sent, received)
        }
        other => panic!("Expected messages, got {other:?}"),
    }
}

/// What became of a message, as its sender learns it.
pub(super) fn receipt(desk: &mut Desk, me: u64, message: &str) -> Receipt {
    let (sent, _) = mail(desk, me);
    let sent = sent.into_iter().find(|sent| sent.message == message);
    sent.expect("The message").receipt
}

/// The host asks every queue once a second to go on. A message that arrives
/// while a prompt is drawn again waits for that.
pub(super) fn queues_go_on(desk: &Desk) {
    for journal in desk.host.cli.values() {
        journal.pass_on();
    }
}

#[track_caller]
fn until_received(desk: &mut Desk, me: u64, message: &str) {
    let started = Instant::now();
    while receipt(desk, me, message) != Receipt::Received {
        assert!(started.elapsed() < Duration::from_secs(20), "Not received");
        queues_go_on(desk);
        let target = desk
            .host
            .leading
            .partners
            .book
            .letter(message)
            .unwrap()
            .unwrap()
            .letter
            .to
            .key
            .session;
        check_when_waiting(desk, target, message);
        thread::sleep(Duration::from_millis(40));
    }
}

/// A fake CLI cannot execute an MCP call. Make the same authenticated
/// pickup a real agent makes when it checks the mailbox.
pub(super) fn check_when_waiting(desk: &mut Desk, to: u64, id: &str) -> bool {
    desk.host.settle_letters().unwrap();
    let item = desk.host.leading.partners.book.letter(id).unwrap().cloned();
    let Some(item) = item else {
        return false;
    };
    if item.letter.receipt == Receipt::Received {
        return true;
    }
    if !matches!(item.wake, Wake::Quiet | Wake::Prompted) {
        return false;
    }
    assert_eq!(item.letter.receipt, Receipt::Waiting);
    let (_, got) = mail(desk, to);
    got.iter()
        .any(|msg| msg.message == id && msg.new && msg.text == item.letter.text)
}

fn allow(desk: &mut Desk, from: u64, to: u64, right: Option<Right>) -> Response {
    desk.host.session_partners(Request::Allow {
        from: Key::here(from),
        to: Key::here(to),
        right,
    })
}

fn open(desk: &mut Desk, session: u64) -> View {
    match desk.host.session_partners(Request::Open {
        session,
        browse: None,
    }) {
        Response::Open { view } => *view,
        other => panic!("Expected a view, got {other:?}"),
    }
}

/// What the agent wrote down: every whole line that came in. It can still be
/// about to write the next one, so a test that needs a line waits with `wrote`.
#[track_caller]
pub(super) fn log(desk: &Desk, id: u64) -> String {
    let row = desk.host.cli[&id].live();
    let home = local::home(Provider::Codex, &desk.work.id).unwrap();
    let path = home.join(format!("fixture-{}.txt", row.pid));
    // The PTY can be idle before the synthetic process opens its record.
    let started = Instant::now();
    loop {
        match fs::read_to_string(&path) {
            Ok(mut text) => {
                // The agent writes while the test reads.
                text.truncate(text.rfind('\n').map_or(0, |end| end + 1));
                return text;
            }
            Err(error)
                if error.kind() == std::io::ErrorKind::NotFound
                    && started.elapsed() < Duration::from_secs(15) =>
            {
                thread::sleep(Duration::from_millis(25));
            }
            Err(error) => panic!("Expected an agent record: {error}"),
        }
    }
}

/// Waits until the agent has written these words down. The host counts a
/// message as received when the terminal has it. The agent reads it and writes
/// it down a moment later.
#[track_caller]
pub(super) fn wrote(desk: &Desk, id: u64, words: &str) -> String {
    let started = Instant::now();
    loop {
        let text = log(desk, id);
        if text.contains(words) {
            return text;
        }
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "The agent never wrote “{words}”: {text}"
        );
        queues_go_on(desk);
        thread::sleep(Duration::from_millis(25));
    }
}

/// Everything that an agent got until now. Nothing waits in its queue, and all
/// that its terminal had before the last line is in the record before it.
#[track_caller]
pub(super) fn everything(desk: &mut Desk, id: u64) -> String {
    static LINE: AtomicU32 = AtomicU32::new(1);
    desk.rests(id);
    let queued = desk.host.cli[&id].chat().queued;
    assert!(queued.is_empty(), "Something still waits: {queued:?}");
    let line = format!("line {}.", LINE.fetch_add(1, Ordering::Relaxed));
    desk.types(id, &line);
    wrote(desk, id, &line)
}

fn agent(desk: &mut Desk) -> u64 {
    let work = desk.work.clone();
    let id = desk.agent(&work);
    desk.rests(id);
    id
}

fn discovery_does_not_expose_private_progress(desk: &mut Desk) {
    let (one, two) = (agent(desk), agent(desk));
    assert!(desk.host.cli[&one].accepts_agent_mail());
    let peers = seen(desk, one);
    assert_eq!(peers.len(), 1);
    assert_eq!(peers[0].id, name(&Key::here(two)));
    assert!(!peers[0].can_read_progress);
    assert_eq!(peers[0].may, Some(Right::Send));
    assert_eq!(no(send(desk, one, 9_999, "Hello", "a")), UNKNOWN);
    let progress = |to: u64| Call::ReadProgress {
        session: name(&Key::here(to)),
        cursor: None,
    };
    assert_eq!(no(tool(desk, one, progress(two))), UNKNOWN);
    assert_eq!(no(tool(desk, one, progress(9_999))), UNKNOWN);
    assert_eq!(no(send(desk, one, one, "Hello", "a")), SELF);
    // The progress-sharing UI still shows no shared history.
    let view = open(desk, one);
    assert!(view.tools && !view.no_tools && view.partners.is_empty());
    let others: Vec<_> = view
        .others
        .iter()
        .map(|row| row.party.key.session)
        .collect();
    assert_eq!(others, [two]);
    // A key that no running agent has opens nothing.
    let answer = desk
        .host
        .session_tool(&SecretText("0".repeat(64)), Call::ListSessions {}, true);
    assert_eq!(no(answer), NO_KEY);
    // An agent of another account is no different. The person sees whose it is.
    let personal = desk.personal.clone();
    let other = desk.agent(&personal);
    desk.rests(other);
    let asked = gone(send(desk, one, other, "Check this folder", "a"));
    until_received(desk, one, &asked.message);
    assert_eq!(no(tool(desk, one, progress(other))), UNKNOWN);
    assert_eq!(no(tool(desk, other, progress(one))), UNKNOWN);
    let view = open(desk, one);
    let mut accounts: Vec<_> = view.others.iter().map(|row| row.account.clone()).collect();
    accounts.sort();
    assert_eq!(accounts, [Some("Personal".into()), Some("Work".into())]);
    // Nothing that the window sends allows what is not there.
    for (from, to) in [(one, 9_999), (9_999, one), (one, one)] {
        let answer = allow(desk, from, to, Some(Right::Send));
        assert!(matches!(answer, Response::Refused { .. }), "{answer:?}");
    }
    assert!(desk.host.leading.partners.book.grants().unwrap().is_empty());
    for id in [one, two, other] {
        desk.host.cli.remove(&id);
    }
}

fn progress_is_shared_separately(desk: &mut Desk) -> (u64, u64) {
    let (one, two) = (agent(desk), agent(desk));
    assert_eq!(allow(desk, one, two, Some(Right::Read)), Response::Done);
    let sessions = seen(desk, one);
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].id, name(&Key::here(two)));
    assert_eq!(
        (sessions[0].may, sessions[0].can_reply),
        (Some(Right::Send), true)
    );
    assert!(sessions[0].can_read_progress && sessions[0].mailbox_only);
    assert!(
        !seen(desk, two)[0].can_read_progress,
        "Progress is directional."
    );
    desk.types(two, "The export works again");
    wrote(desk, two, "The export works again");
    let progress = Call::ReadProgress {
        session: name(&Key::here(two)),
        cursor: None,
    };
    assert!(matches!(tool(desk, one, progress), Answer::Progress(_)));
    let asked = gone(send(desk, one, two, "Hello", "a"));
    until_received(desk, one, &asked.message);
    assert_eq!(allow(desk, one, two, Some(Right::Send)), Response::Done);
    assert_eq!(seen(desk, one)[0].may, Some(Right::Send));
    let view = open(desk, two);
    assert_eq!(view.partners.len(), 1);
    assert_eq!(view.partners[0].lets, Some(Right::Send));
    assert_eq!(view.partners[0].may, None);
    (one, two)
}

fn a_message_arrives_once(desk: &mut Desk, one: u64, two: u64) {
    desk.rests(two);
    let first = gone(send(desk, one, two, "Is the export ready?", "export-1"));
    until_received(desk, one, &first.message);
    let again = gone(send(desk, one, two, "Is the export ready?", "export-1"));
    assert_eq!(again.message, first.message);
    assert_eq!(again.receipt, Receipt::Received);
    assert_eq!(no(send(desk, one, two, "Another one", "export-1")), USED);
    assert_eq!(no(send(desk, one, two, "Hello", "")), BAD_ID);
    assert_eq!(no(send(desk, one, two, "  ", "b")), EMPTY);
    assert_eq!(no(send(desk, one, two, &"a".repeat(3_001), "b")), TOO_LONG);
    let text = everything(desk, two);
    assert!(!text.contains(WAKE), "{text}");
    assert!(
        !text.contains("Is the export ready?") && !text.contains(&first.message),
        "{text}"
    );
    let (_, messages) = mail(desk, two);
    assert_eq!(
        messages
            .iter()
            .filter(|m| m.text == "Is the export ready?")
            .count(),
        1
    );
    assert!(messages.iter().all(|m| !m.new));
    // Only the two of them know about it.
    let three = agent(desk);
    let (sent, received) = mail(desk, three);
    assert!(sent.is_empty() && received.is_empty());
    assert_eq!(
        no(reply(desk, three, &first.message, "Me too", "c")),
        UNKNOWN_MESSAGE
    );
    desk.host.cli.remove(&three);
}

fn an_answer_goes_back_and_nowhere_else(desk: &mut Desk, one: u64, two: u64) {
    let asked = gone(send(desk, one, two, "Which tests failed?", "tests-1"));
    until_received(desk, one, &asked.message);
    // It may reply or start a new conversation, but only with its own identity.
    let direct = gone(send(desk, two, one, "Hello", "a"));
    until_received(desk, two, &direct.message);
    let answer = gone(reply(desk, two, &asked.message, "Two of them.", "r-1"));
    until_received(desk, two, &answer.message);
    let (_, received) = mail(desk, one);
    let got = received.last().unwrap();
    assert_eq!(got.answers.as_deref(), Some("tests-1"));
    assert!(!got.new && got.text == "Two of them.");
    let again = gone(reply(desk, two, &asked.message, "Two of them.", "r-1"));
    assert_eq!(again.message, answer.message);
    // A receipt wakes nobody. It is there when the other one looks.
    desk.rests(one);
    assert!(!log(desk, one).contains("Two of them."));
    let before = everything(desk, one);
    let thanks = gone(reply(desk, two, &asked.message, "Thanks!", "r-2"));
    assert_eq!(thanks.receipt, Receipt::Waiting);
    let (_, received) = mail(desk, one);
    let got = received.last().unwrap();
    assert!(got.new && got.only_receipt);
    assert_eq!(receipt(desk, two, &thanks.message), Receipt::Received);
    assert_eq!(
        no(reply(desk, one, &thanks.message, "Fine", "r")),
        NO_ANSWER
    );
    assert_eq!(log(desk, one), before);
    assert!(!everything(desk, one).contains("Thanks!"));
    let third = gone(reply(desk, two, &asked.message, "A third one.", "r-3"));
    until_received(desk, two, &third.message);
    let fourth = gone(reply(desk, two, &asked.message, "And more.", "r-4"));
    until_received(desk, two, &fourth.message);
    desk.rests(one);
}

fn ambiguous_delivery_can_be_answered_only_by_the_recipient(desk: &mut Desk, one: u64, two: u64) {
    let sent = gone(send(desk, one, two, "Read board", "lost-ack"));
    until_received(desk, one, &sent.message);
    // A legacy write that actually reached the agent lost its receipt.
    let book = &mut desk.host.leading.partners.book;
    book.edit(&sent.message, |kept| {
        kept.wake = Wake::Legacy;
        kept.letter.receipt = Receipt::Unknown;
    })
    .unwrap();
    let previous = everything(desk, two);
    let ambiguous = mail(desk, two)
        .1
        .into_iter()
        .find(|row| row.message == sent.message)
        .unwrap();
    assert!(!ambiguous.new && ambiguous.unconfirmed && ambiguous.text.is_empty());
    assert!(desk.host.resolve_mail(two, &sent.message, true).is_err());
    assert!(desk.host.resolve_mail(two, &sent.message, false).is_err());
    let other = agent(desk);
    assert_eq!(
        no(reply(
            desk,
            other,
            &sent.message,
            "Wrong recipient",
            "bad-id"
        )),
        UNKNOWN_MESSAGE
    );
    assert_eq!(receipt(desk, one, &sent.message), Receipt::Unknown);
    let answer = gone(reply(desk, two, &sent.message, "Board checked", "ack-ok"));
    let again = gone(reply(desk, two, &sent.message, "Board checked", "ack-ok"));
    assert_eq!(again.message, answer.message);
    assert_eq!(receipt(desk, one, &sent.message), Receipt::Received);
    until_received(desk, two, &answer.message);
    assert_eq!(previous, log(desk, two), "No repeat of the original");
    desk.host.cli.remove(&other);
}

fn one_badge_counts_multiple_senders(desk: &mut Desk, one: u64, two: u64) {
    let other = agent(desk);
    let before = everything(desk, two).matches(WAKE).count();
    let first = gone(send(desk, one, two, "First task", "queued-a"));
    assert!(desk.host.cli[&two].chat().queued.is_empty());
    let second = gone(send(desk, other, two, "Second task", "queued-b"));
    let third = gone(send(desk, one, two, "Third task", "queued-c"));
    assert!(second.note.as_deref().unwrap().contains("check_messages"));
    for _ in 0..2 {
        let Response::Held { unread, .. } = desk.host.session_partners(Request::Held) else {
            panic!("Missing unread counts")
        };
        assert_eq!(unread, [(two, 3)]);
        assert_eq!(receipt(desk, one, &first.message), Receipt::Waiting);
    }
    until_received(desk, one, &first.message);
    assert_eq!(receipt(desk, other, &second.message), Receipt::Received);
    assert_eq!(receipt(desk, one, &third.message), Receipt::Received);
    let text = everything(desk, two);
    assert_eq!(text.matches(WAKE).count(), before);
    assert!(desk.host.unread_mail(Some(two)).unwrap().is_empty());
    assert!(
        !text.contains("First task")
            && !text.contains("Second task")
            && !text.contains("Third task")
    );
    let msgs = mail(desk, two).1;
    let last: Vec<_> = msgs.iter().rev().take(3).map(|r| r.text.as_str()).collect();
    assert_eq!(last, ["Third task", "Second task", "First task"]);
    desk.host.cli.remove(&other);
}

/// The messages with their senders and counts cannot be saved meanwhile.
pub(super) fn unsaved<T>(desk: &mut Desk, exercise: impl FnOnce(&mut Desk) -> T) -> T {
    let file = desk.host.leading.partners.book.file();
    let aside = file.with_extension("aside");
    fs::rename(&file, &aside).unwrap();
    fs::create_dir(&file).unwrap();
    let result = exercise(desk);
    fs::remove_dir(&file).unwrap();
    fs::rename(&aside, &file).unwrap();
    result
}

/// The sender, the receipt and the count are on the disk before an agent gets
/// a word. A host that ends in between has counted the message.
fn nothing_is_typed_that_is_not_noted(desk: &mut Desk, one: u64, two: u64) {
    desk.rests(two);
    let counted = |desk: &mut Desk| {
        let book = &mut desk.host.leading.partners.book;
        book.next_step(&Key::here(one), &Key::here(two)).unwrap().0
    };
    let before = counted(desk);
    let refused = unsaved(desk, |desk| {
        no(send(desk, one, two, "Nobody noted this", "noted-1"))
    });
    assert!(!refused.is_empty());
    assert!(!everything(desk, two).contains("Nobody noted this"));
    assert_eq!(counted(desk), before);
    // It never went out, so the same id works now.
    let sent = gone(send(desk, one, two, "This one is noted", "noted-1"));
    until_received(desk, one, &sent.message);
    assert!(!log(desk, two).contains("This one is noted"));
    let saved = Book::new(desk.host.leading.partners.book.root())
        .next_step(&Key::here(one), &Key::here(two))
        .unwrap();
    assert_eq!(saved.0, before + 1);
}

fn lost_tool_responses_are_recoverable(desk: &mut Desk, one: u64, two: u64) -> Result<()> {
    let first = gone(send(desk, one, two, "One request", "lost-response"));
    let second = gone(send(desk, one, two, "Independent", "second-response"));
    let ids = [&first.message, &second.message];
    assert!(desk.host.resolve_mail(two, ids[0], false).is_err());
    assert!(unsaved(desk, |desk| desk.host.check_mail(two, None)).is_err());
    for id in ids {
        let kept = desk.host.leading.partners.book.letter(id)?.unwrap();
        assert!(!kept.offered && kept.letter.receipt == Receipt::Waiting);
    }
    // Drop a successful response before the CLI sees it. Reopen the on-disk
    // record with no in-memory knowledge of which letters were offered.
    let Answer::Messages {
        received, cursor, ..
    } = desk.host.check_mail(two, None)?
    else {
        bail!("No offers")
    };
    assert_eq!(received.iter().filter(|row| row.new).count(), 2);
    let root = desk.host.leading.partners.book.root().to_owned();
    desk.host.leading.partners.book = Book::new(&root);
    for id in ids {
        assert_eq!(receipt(desk, one, id), Receipt::Waiting);
        assert!(desk.host.resolve_mail(one, id, true).is_err());
        assert!(desk.host.resolve_mail(one, id, false).is_err());
    }
    let Answer::Messages { received, .. } = desk.host.check_mail(two, Some(cursor))? else {
        bail!("Lost pending IDs")
    };
    assert_eq!(received.len(), 2);
    assert!(
        received.iter().all(|row| !row.new
            && row.needs_confirmation
            && row.unconfirmed
            && row.text.is_empty())
    );
    for _ in 0..2 {
        let Answer::Recovered { entry } = desk.host.resolve_mail(two, ids[0], true)? else {
            bail!("Missing recovery")
        };
        assert!(!entry.new && entry.needs_confirmation && entry.text == "One request");
    }
    assert!(unsaved(desk, |desk| desk.host.resolve_mail(two, ids[0], false)).is_err());
    assert_eq!(receipt(desk, one, ids[0]), Receipt::Waiting);
    desk.host.resolve_mail(two, ids[0], false)?;
    desk.host.leading.partners.book = Book::new(&root);
    desk.host.resolve_mail(two, ids[0], false)?;
    assert!(desk.host.resolve_mail(two, ids[0], true).is_err());
    assert_eq!(receipt(desk, one, ids[0]), Receipt::Received);
    assert_eq!(receipt(desk, one, ids[1]), Receipt::Waiting);
    // A reply proves pickup. Losing its return value must not create another reply.
    let answer = gone(reply(desk, two, ids[1], "Done once", "ack-by-reply"));
    desk.host.leading.partners.book = Book::new(&root);
    let retry = gone(reply(desk, two, ids[1], "Done once", "ack-by-reply"));
    assert_eq!(answer.message, retry.message);
    assert!(desk.host.resolve_mail(two, ids[1], true).is_err());
    assert_eq!(receipt(desk, one, ids[1]), Receipt::Received);
    assert_eq!(receipt(desk, two, &answer.message), Receipt::Received);
    Ok(())
}

fn ending_progress_keeps_the_conversation(desk: &mut Desk, one: u64, two: u64) {
    desk.types(two, "trust");
    desk.asks(two);
    let waits = gone(send(desk, one, two, "Check the branch", "late-1"));
    assert_eq!(waits.receipt, Receipt::Waiting);
    assert!(waits.note.is_some());
    assert!(open(desk, one).waiting.contains_key(&waits.message));
    assert_eq!(allow(desk, one, two, None), Response::Done);
    assert!(!seen(desk, one)[0].can_read_progress);
    assert_eq!(receipt(desk, one, &waits.message), Receipt::Waiting);
    assert!(mail(desk, two).1.last().unwrap().new);
    assert!(!mail(desk, two).1.last().unwrap().new);
    assert_eq!(receipt(desk, one, &waits.message), Receipt::Received);
    desk.types(two, "yes");
    wrote(desk, two, "confirmation yes");
    assert!(!everything(desk, two).contains("Check the branch"));

    // The other session can also read its mail while it waits.
    assert_eq!(allow(desk, one, two, Some(Right::Send)), Response::Done);
    desk.types(two, "trust");
    desk.asks(two);
    let waits = gone(send(desk, one, two, "Read this first", "mail-1"));
    let (_, received) = mail(desk, two);
    let got = received.last().unwrap();
    assert!(got.new && got.text == "Read this first");
    assert_eq!(receipt(desk, one, &waits.message), Receipt::Received);
    desk.types(two, "yes");
    assert!(!everything(desk, two).contains("Read this first"));
}

fn worker_settings_do_not_block_agent_messages(desk: &mut Desk, one: u64, two: u64) {
    let workers = |desk: &mut Desk, read_only| {
        let request = Team::Workers {
            read_only: Some(read_only),
        };
        assert_eq!(desk.ask(request), Told::Workers { read_only });
    };
    desk.types(two, "trust");
    desk.asks(two);
    let pending = gone(send(desk, one, two, "Wait for approval", "ro-pending"));
    assert_eq!(pending.receipt, Receipt::Waiting);
    workers(desk, true);
    assert_eq!(receipt(desk, one, &pending.message), Receipt::Waiting);
    assert!(mail(desk, two).1.last().unwrap().new);
    let next = gone(send(desk, one, two, "Hello", "ro-1"));
    assert!(mail(desk, two).1.last().unwrap().new);
    assert_eq!(receipt(desk, one, &next.message), Receipt::Received);
    assert_eq!(seen(desk, one)[0].may, Some(Right::Send));
    assert!(!open(desk, one).read_only);
    workers(desk, false);
    desk.types(two, "yes");
    assert!(!everything(desk, two).contains("Wait for approval"));
}

fn geni_links_manage_work_and_progress_only(desk: &mut Desk, one: u64) {
    let children: Vec<Child> = vec![
        desk.child("Fix the export", false),
        desk.child("Review the export", true),
    ];
    let response = desk.create("Friday release", &[], children);
    let lead = desk.saved(response);
    let view = desk.view(lead);
    let [writes, reads] = keys(&view)[..] else {
        panic!("Expected two children");
    };
    for id in [lead, writes, reads] {
        desk.rests(id);
    }
    let sessions = seen(desk, lead);
    for id in [writes, reads, one] {
        let row = sessions
            .iter()
            .find(|r| r.id == name(&Key::here(id)))
            .unwrap();
        assert_eq!(row.may, Some(Right::Send));
        assert_eq!(row.can_read_progress, id != one);
    }
    let check = gone(send(desk, lead, reads, "How is the review?", "g-0"));
    until_received(desk, lead, &check.message);
    // A person can only change its links.
    let response = allow(desk, lead, one, Some(Right::Send));
    assert_eq!(
        response,
        Response::Refused {
            text: BY_LEAD.into()
        }
    );
    // The separate agent channel neither controls linked work nor reads
    // private history. Its messages need no input from the person.
    let request = gone(send(desk, lead, writes, "Run the checks", "g-1"));
    until_received(desk, lead, &request.message);
    let response = desk.host.session_partners(Request::Held);
    assert!(matches!(response, Response::Held { letters, unread }
        if letters.is_empty() && unread.is_empty()));
    let answer = gone(reply(desk, writes, &request.message, "All passed.", "g-3"));
    until_received(desk, writes, &answer.message);
    let follow = gone(reply(
        desk,
        lead,
        &answer.message,
        "Good. Check output.",
        "g-5",
    ));
    until_received(desk, lead, &follow.message);
    let revision = desk.view(lead).lead.revision;
    let pause = Team::Pause {
        lead,
        revision,
        paused: true,
    };
    assert_eq!(desk.ask(pause), Told::Done);
    assert!(seen(desk, lead).iter().all(|r| !r.can_read_progress));
    assert_eq!(
        no(tool(
            desk,
            lead,
            Call::ReadProgress {
                session: name(&Key::here(writes)),
                cursor: None,
            }
        )),
        UNKNOWN
    );
    let rows = open(desk, writes).partners;
    assert!(rows[0].by_lead && rows[0].lets == Some(Right::Send));
}

fn a_coordinator_link_and_an_independent_reverse_grant(desk: &mut Desk) {
    let lead = agent(desk);
    let child = agent(desk);
    for (from, to) in [(lead, child), (child, lead)] {
        assert_eq!(allow(desk, from, to, Some(Right::Send)), Response::Done);
    }
    let settings = Settings {
        name: "Export review".into(),
        purpose: "Check the export".into(),
        links: vec![Link {
            key: Key::here(child),
            read_only: true,
        }],
    };
    let converted = desk.ask(Team::Save {
        lead,
        revision: 0,
        settings,
        children: Vec::new(),
    });
    assert_eq!(desk.saved(converted), lead);
    let row = |desk: &mut Desk, id| {
        let rows = open(desk, id).partners;
        assert_eq!(rows.len(), 1);
        assert!(rows[0].by_lead);
        (rows[0].may, rows[0].lets)
    };
    let read = Some(Right::Read);
    let send = Some(Right::Send);
    assert_eq!(row(desk, lead), (read, send));
    assert_eq!(row(desk, child), (send, read));
    assert_eq!(allow(desk, child, lead, None), Response::Done);
    assert_eq!(row(desk, lead), (read, None));
    assert_eq!(row(desk, child), (None, read));
    assert!(seen(desk, child).iter().all(|r| !r.can_read_progress));
    let sessions = seen(desk, lead);
    let child = sessions
        .iter()
        .find(|r| r.id == name(&Key::here(child)))
        .unwrap();
    assert_eq!(child.may, Some(Right::Send));
    assert!(child.can_read_progress);
}

/// Both agents ask something, so no message comes into a chat. They read each
/// one with `check_messages` and write a new message instead of an answer.
fn long_exchanges_have_no_turn_limit(desk: &mut Desk, one: u64, two: u64) {
    for id in [one, two] {
        desk.rests(id);
        desk.types(id, "trust");
        desk.asks(id);
    }
    let (mut from, mut to) = (one, two);
    let mut previous: Option<String> = None;
    let mut first = String::new();
    for step in 1..=72 {
        let own = format!("poll-{step}");
        let sent = gone(match previous {
            None => send(desk, from, to, "And you?", &own),
            Some(id) => reply(desk, from, &id, "And you?", &own),
        });
        assert_eq!(sent.receipt, Receipt::Waiting, "Message {step}");
        let (_, received) = mail(desk, to);
        assert!(received.last().unwrap().new);
        if step == 1 {
            first = sent.message.clone();
        }
        previous = Some(sent.message);
        (from, to) = (to, from);
    }
    // A late, ambiguous result from an old CLI must not be hidden by an
    // otherwise healthy and busy conversation. It never repeats the text.
    desk.host
        .leading
        .partners
        .book
        .edit(&first, |kept| {
            kept.letter.receipt = Receipt::Unknown;
            kept.wake = Wake::Legacy;
        })
        .unwrap();
    assert!(
        mail(desk, two)
            .1
            .iter()
            .any(|m| m.message == first && !m.new && m.unconfirmed && m.text.is_empty())
    );
    assert_eq!(receipt(desk, one, &first), Receipt::Unknown);
    for id in [one, two] {
        desk.types(id, "yes");
        assert!(!everything(desk, id).contains("And you?"));
    }
}

/// The switch is for new agents. A session that runs keeps its tools.
fn new_agents_start_without_the_tools(desk: &mut Desk, one: u64, two: u64) {
    let tools = |desk: &mut Desk, on| desk.host.session_partners(Request::Tools { on });
    assert_eq!(tools(desk, None), Response::Tools { on: true });
    assert_eq!(tools(desk, Some(false)), Response::Tools { on: false });
    assert_eq!(tools(desk, None), Response::Tools { on: false });
    let late = agent(desk);
    assert!(!desk.host.cli[&late].accepts_agent_mail());
    assert!(!open(desk, late).tools);
    assert_eq!(
        no(send(desk, one, late, "Do not type this", "no-tool")),
        NO_INBOX
    );
    assert!(!everything(desk, late).contains("Do not type this"));
    desk.host.cli.remove(&late);
    assert!(open(desk, one).tools);
    assert_eq!(seen(desk, one)[0].id, name(&Key::here(two)));
    assert_eq!(tools(desk, Some(true)), Response::Tools { on: true });
}

fn a_deleted_session_is_like_none(desk: &mut Desk, one: u64, two: u64) -> Result<()> {
    desk.types(two, "trust");
    desk.asks(two);
    let waits = gone(send(desk, one, two, "Never read", "gone-1"));
    assert_eq!(waits.receipt, Receipt::Waiting);
    let asks = |desk: &mut Desk| match desk.host.request(0, Action::Attention) {
        Ok(Reply::Attention(rows)) => rows.iter().any(|row| row.id.session == two),
        other => panic!("Expected the questions, got {other:?}"),
    };
    assert!(asks(desk));
    let version = desk.host.groups.read()?.version;
    let change = GroupChange::Archive {
        session: two,
        archived: true,
    };
    let action = Action::ChangeAgentGroups { version, change };
    desk.host.request(0, action)?;
    assert!(!asks(desk), "An archived session asks for nothing.");
    assert_eq!(no(send(desk, one, two, "Hello", "gone-2")), UNKNOWN);
    desk.host.tick_partners();
    assert_eq!(receipt(desk, one, &waits.message), Receipt::Withdrawn);
    assert!(open(desk, one).partners.is_empty());
    Ok(())
}

fn a_new_host_knows_what_was_sent(mut desk: Desk, root: &Path) -> Result<()> {
    let (one, two) = (agent(&mut desk), agent(&mut desk));
    assert_eq!(
        allow(&mut desk, one, two, Some(Right::Send)),
        Response::Done
    );
    let read = gone(send(&mut desk, one, two, "Before the restart", "old-1"));
    until_received(&mut desk, one, &read.message);
    desk.types(two, "trust");
    desk.asks(two);
    let waits = gone(send(&mut desk, one, two, "It waited", "old-2"));
    assert_eq!(waits.receipt, Receipt::Waiting);
    let Desk { host, .. } = desk;
    drop(host);
    let mut host = Host::new(Workspace::open(root)?, root.to_owned())?;
    host.settle_letters()?;
    let letters = host.leading.partners.book.letters()?;
    let kept = |id: &str| {
        let kept = letters.iter().find(|kept| kept.letter.id == id).unwrap();
        kept.letter.receipt.clone()
    };
    assert_eq!(kept(&read.message), Receipt::Received);
    assert_eq!(kept(&waits.message), Receipt::Waiting);
    assert_eq!(host.unread_mail(Some(two))?, [(two, waits.message.clone())]);
    // A crash after writing the letter, before returning its receipt.
    host.leading.partners.book.edit(&waits.message, |kept| {
        kept.letter.receipt = Receipt::Sending;
    })?;
    drop(host);
    let mut host = Host::new(Workspace::open(root)?, root.to_owned())?;
    host.settle_letters()?;
    assert_eq!(host.unread_mail(Some(two))?, [(two, waits.message.clone())]);
    // The same id does not send it a second time.
    let call = |id: &str| Call::SendMessage {
        session: name(&Key::here(two)),
        text: "It waited".into(),
        id: id.into(),
    };
    let again = host.tool(one, call("old-2"))?;
    let again = gone(again);
    assert_eq!(again.message, waits.message);
    assert_eq!(again.receipt, Receipt::Waiting);
    let error = host.tool(one, call("new-1")).unwrap_err();
    assert_eq!(error.to_string(), STOPPED);
    Ok(())
}

#[test]
fn the_picker_finds_sessions_beyond_the_first_page_and_keeps_both_computers() {
    let mut found: Vec<_> = (1..=300)
        .rev()
        .map(|id| {
            (
                Party {
                    key: Key::here(id),
                    title: format!("Project {id:03}"),
                    provider: togle_session::Provider::Codex,
                    computer: "Desktop".into(),
                },
                "web".into(),
            )
        })
        .collect();
    let mut far = found[0].clone();
    far.0.key.host = Some("remote".into());
    far.0.computer = "Laptop".into();
    let remote = far.0.key.clone();
    found.extend([far.clone(), far]);
    let (first, more) = candidates(found.clone(), &[], &Browse::default());
    assert!(more);
    assert_eq!(first.len(), Browse::SIZE);
    assert_eq!(first[0].party.key, Key::here(1));

    let mut browse = Browse {
        page: 5,
        ..Browse::default()
    };
    let (last, more) = candidates(found.clone(), &[], &browse);
    assert!(!more);
    assert_eq!(last.len(), 1);
    assert_eq!(last[0].party.key, remote);

    browse.page = 0;
    browse.filter = " project 300 ".into();
    let (both, more) = candidates(found.clone(), &[], &browse);
    assert_eq!(both.len(), 2);
    assert!(!more);
    let (one, _) = candidates(found.clone(), &last, &browse);
    assert_eq!(one.len(), 1);
    assert_eq!(one[0].party.key, Key::here(300));
    browse.filter = "laptop".into();
    assert_eq!(candidates(found.clone(), &[], &browse).0, last);
    browse.filter = "old name".into();
    browse.page = u32::MAX;
    browse.selected = Some(remote);
    assert_eq!(candidates(found, &[], &browse).0, last);
}

#[test]
fn two_codex_starts_survive_stop_shutdown_and_another_update() -> Result<()> {
    use crate::cli::{self, scripted::Cli};
    use std::{env, process::Command};
    use togle_session::Delivery;

    // Isolate the host's profile lookup as well as its journals. No provider
    // executable, terminal, credentials, or running host is involved.
    const CHILD: &str = "TOGLE_TEST_EMPTY_CODEX";
    let Some(folder) = env::var_os(CHILD) else {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        fs::write(root.join("isolated"), b"")?;
        let status = Command::new(env::current_exe()?)
            .args(["--exact", "server::geni_sessions::partners::tests::two_codex_starts_survive_stop_shutdown_and_another_update", "--nocapture"])
            .env(CHILD, root)
            .env("TOGLE_NATIVE_DEV_DATA", root)
            .env("TOGLE_NATIVE_FIND_AGENTS", "0")
            .env("USERPROFILE", root)
            .env("HOME", root)
            .env("CODEX_HOME", root.join("home"))
            .env_remove("TOGLE_NATIVE_UPDATE_GATE")
            .status()?;
        ensure!(status.success() && root.join("done").exists());
        return Ok(());
    };
    let root = Path::new(&folder);
    ensure!(root.join("isolated").exists() && crate::dev_home()? == root);
    let home = root.join("home");
    let project = root.join("project");
    fs::create_dir(&home)?;
    fs::create_dir(&project)?;
    let profile = local::Account::note_for_test(root, Provider::Codex, "original", &home);
    let account = local::account(Provider::Codex, "original")?;
    let binding = cli::ProfileBinding::record(&account)?;
    let ids = [1125899906842625u64, 1125899906842626];
    let party = |session| Party {
        key: Key::here(session),
        title: "Same title".into(),
        provider: Provider::Codex,
        computer: "Fixture".into(),
    };
    let file = |id| root.join(format!("terminal-sessions/{id}.json"));
    fs::create_dir(root.join("terminal-sessions"))?;
    for (at, id) in ids.into_iter().enumerate() {
        let letter = Letter {
            id: format!("m-{id:016x}"),
            from: party(ids[1 - at]),
            to: party(id),
            text: format!("Private work {at}"),
            at: now_millis(),
            answers: None,
            step: 1,
            since: 0,
            only_receipt: false,
            receipt: Receipt::Waiting,
        };
        Book::new(root).add_for_tool(letter.clone(), "first", Wake::Queued)?;
        let old = serde_json::json!({
            "session": {"id":id, "pid": 23, "folder":project, "cli":profile,
                "label":"Same title", "updated_at":now_millis()},
            "binding":format!("12345678-abcd-4123-8012-{at:012x}"),
            "draft":{"text": if at == 0 {"private draft"} else {""}, "version":3,"images":[]},
            "messages":[], "next":1, "queue":[{
                "id":1, "state":"queued","text":WAKE,"images":[],
                "paired_reply":origin(&letter.id), "sender":letter.from
            }]
        });
        fs::write(file(id), serde_json::to_vec(&old)?)?;
    }
    let read =
        |id| -> Result<serde_json::Value> { Ok(serde_json::from_slice(&fs::read(file(id))?)?) };
    let original = [read(ids[0])?, read(ids[1])?];
    let open = || Host::new(Workspace::open(root)?, root.to_owned());
    for round in 0..2 {
        let mut host = open()?;
        for (at, session) in ids.into_iter().enumerate() {
            let row = host
                .saved
                .iter()
                .find(|s| s.id == session)
                .context("Missing row")?;
            assert!(row.ended && row.can_resume && row.queued_start);
            assert_eq!(row.label.as_deref(), Some("Same title"));
            let chat = cli::saved_chat(root, session)?;
            assert!(chat.disconnected && chat.can_resume && chat.messages.is_empty());
            assert_eq!(chat.queued[0].state, Delivery::Queued);
            let pid = 100 + round * 2 + at as u32;
            let cli = Cli::reopen_codex(root, session, pid)?;
            assert_eq!(cli.journal.session.folder, project);
            assert_eq!(cli.journal.session.cli.as_ref(), Some(&profile));
            assert_eq!(cli.journal.session.label, row.label);
            let process = cli.terminal();
            host.keep_journal(session, cli.journal);
            host.insert(process)?;
            // Repeated Continue returns the current process. The mock host
            // has no provider installed and cannot start a replacement.
            let Reply::Started(same) = host.request(1, Action::ResumeCli { session })? else {
                bail!("No process")
            };
            assert_eq!((same.id, same.pid), (session, pid));
            host.settle_letters()?;
            assert!(cli.program.sent().is_empty());
            // The host CLI's stop <id> path, with no intervening Chat/List.
            host.request(1, Action::Acquire { session })?;
            host.request(1, Action::Stop { session })?;
            cli.program.end();
        }
        host.request(1, Action::Shutdown)?;
        drop(host);
        for (at, id) in ids.into_iter().enumerate() {
            let saved = read(id)?;
            for field in ["binding", "queue", "draft"] {
                assert_eq!(saved[field], original[at][field], "{field}");
            }
            assert_eq!(saved["empty_start"]["asks"], true);
            assert!(saved["empty_start"]["pending"].is_null());
            assert!(cli::saved_chat(root, id)?.can_resume);
        }
    }
    // Losing the account between list and click cannot create a new one.
    let aside = root.join("aside");
    fs::rename(&home, &aside)?;
    assert!(!cli::saved_chat(root, ids[0])?.can_resume);
    assert!(!home.exists());
    fs::rename(&aside, &home)?;
    let mut host = open()?;
    for (at, id) in ids.into_iter().enumerate() {
        let cli = Cli::reopen_codex(root, id, 200 + at as u32)?;
        host.keep_journal(id, cli.journal);
        let journal = &host.cli[&id];
        journal.stays();
        journal.later(3);
        assert!(journal.chat().queue.paused && cli.program.sent().is_empty());
        host.settle_letters()?;
        let journal = &host.cli[&id];
        assert!(!journal.chat().queue.paused);
        journal.later(3);
        if at == 0 {
            assert_eq!(journal.chat().draft.text, "private draft");
        }
        assert!(cli.program.sent().is_empty());
        assert_eq!(host.unread_mail(Some(id))?.len(), 1);
        for new in [true, false] {
            let Answer::Messages { received, .. } = host.check_mail(id, None)? else {
                bail!("No mailbox")
            };
            assert_eq!(received.len(), 1);
            assert_eq!(received[0].text, format!("Private work {at}"));
            assert_eq!(received[0].new, new);
            if new {
                host.resolve_mail(id, &received[0].message, false)?;
            }
        }
        assert!(host.cli[&id].chat().queued.is_empty());
        assert!(cli.program.sent().is_empty());
        assert!(host.unread_mail(Some(id))?.is_empty());
    }
    drop(host);

    archived_codex(root, original[1].clone(), party(ids[0]), party(ids[1] + 1))?;

    // Real history never falls back to the welcome screen. Neither does
    // missing identity, an ambiguous delivery or a different sign-in.
    let id = ids[0];
    let save = |record: &serde_json::Value| -> Result<()> {
        fs::write(file(id), serde_json::to_vec(record)?)?;
        Ok(())
    };
    for case in [
        "sending",
        "unconfirmed",
        "delivered",
        "legacy",
        "withheld",
        "other",
        "binding",
        "folder",
        "resume",
        "missing",
        "prior",
    ] {
        let mut record = original[0].clone();
        match case {
            "sending" | "unconfirmed" => record["queue"][0]["state"] = case.into(),
            "withheld" => record["queue"][0]["withheld"] = true.into(),
            "legacy" => record["queue"][0]["legacy_receipt"] = "sending".into(),
            "other" => record["queue"][0]["text"] = "Unverified words".into(),
            "binding" => record["binding"] = "".into(),
            "folder" => record["session"]["folder"] = serde_json::json!(root.join("gone")),
            "missing" => record["session"]["cli"]["id"] = "gone".into(),
            "prior" => record["next"] = 2.into(),
            "delivered" => {
                record["delivered_replies"] = serde_json::json!([{"origin":record["queue"][0]["paired_reply"],"message":"tool-1"}])
            }
            "resume" => {
                record["resume"] = serde_json::json!({"thread":"12345678-abcd-4123-8012-000000000001","binding":binding, "folder":project.canonicalize()?})
            }
            _ => unreachable!(),
        }
        save(&record)?;
        assert!(!cli::saved_chat(root, id)?.can_resume, "{case}");
    }
    save(&original[0])?;
    assert!(
        cli::Journal::resume(root, id, vec![], |path, selected, thread| {
            assert_eq!(path, home);
            assert_eq!(selected, &profile);
            assert!(thread.is_none());
            bail!("Sign-in busy")
        })
        .is_err()
    );
    assert_eq!(read(id)?, original[0]);
    // A stale queue file cannot revive an already collected letter, even
    // if someone resumes the keyboard queue.
    let mut host = open()?;
    let stale = Cli::reopen_codex(root, id, 332)?;
    host.keep_journal(id, stale.journal);
    host.settle_letters()?;
    let journal = &host.cli[&id];
    journal.draft(String::new(), None, 3)?;
    journal.stays();
    assert!(journal.control(togle_session::TurnControl::Send).is_err());
    journal.later(3);
    assert!(stale.program.sent().is_empty());
    drop(host);
    save(&original[0])?;
    let stopped = Cli::reopen_codex(root, id, 333)?;
    stopped.escape_in_terminal();
    stopped.end();
    assert!(!stopped.journal.live().can_resume && !cli::saved_chat(root, id)?.can_resume);
    save(&original[0])?;
    thread::sleep(Duration::from_millis(20));
    cli::replace_generation(&account)?;
    assert!(!cli::saved_chat(root, id)?.can_resume);
    fs::remove_file(file(id))?;
    assert!(cli::saved_chat(root, id).is_err());
    fs::write(root.join("done"), b"")?;
    Ok(())
}

/// A stopped journal still has its queued reminder after the mailbox
/// withdraws its letters. Restoring the session doesn't restore those rights.
fn archived_codex(
    root: &Path,
    mut record: serde_json::Value,
    from: Party,
    to: Party,
) -> Result<()> {
    use crate::cli::scripted::Cli;
    let session = to.key.session;
    let letter = |n: u64| Letter {
        id: format!("m-{n:016x}"),
        from: from.clone(),
        to: to.clone(),
        text: format!("Work {n}"),
        at: now_millis(),
        answers: None,
        step: 1,
        since: 0,
        only_receipt: false,
        receipt: Receipt::Waiting,
    };
    let path = root.join(format!("terminal-sessions/{session}.json"));
    record["session"]["id"] = session.into();
    record["binding"] = "12345678-abcd-4123-8012-000000000099".into();
    record["queue"][0]["paired_reply"] = serde_json::json!(origin(&letter(1).id));
    let bytes = serde_json::to_vec(&record)?;
    fs::write(&path, &bytes)?;
    let open = || Host::new(Workspace::open(root)?, root.to_owned());
    let archive = |host: &mut Host, archived| -> Result<()> {
        let version = host.groups.read()?.version;
        let change = GroupChange::Archive { session, archived };
        host.request(0, Action::ChangeAgentGroups { version, change })?;
        host.tick_partners();
        Ok(())
    };
    let mut host = open()?;
    for n in 1..=5 {
        let wake = if n == 1 { Wake::Queued } else { Wake::Quiet };
        host.leading
            .partners
            .book
            .add_for_tool(letter(n), &format!("old-{n}"), wake)?;
    }
    archive(&mut host, true)?;
    drop(host);

    let mut host = open()?;
    host.tick_partners();
    assert!(host.groups.read()?.archived.contains(&session));
    assert!(
        host.record(session)
            .is_some_and(|(s, runs)| !runs && s.ended && s.can_resume)
    );
    for n in 1..=5 {
        let kept = host.leading.partners.book.letter(&letter(n).id)?.unwrap();
        assert_eq!(kept.letter.receipt, Receipt::Withdrawn);
        assert_eq!(kept.left, n == 1);
    }
    // A Continue click sent before the archive must fail on the host too.
    let stale = host.request(1, Action::ResumeCli { session }).unwrap_err();
    assert!(stale.to_string().contains("Restore the archived session"));
    assert!(!host.cli.contains_key(&session));
    archive(&mut host, false)?;
    assert!(!host.groups.read()?.archived.contains(&session));
    assert_eq!(fs::read(&path)?, bytes);
    let cli = Cli::reopen_codex(root, session, 401)?;
    let process = cli.terminal();
    host.keep_journal(session, cli.journal);
    host.insert(process)?;
    host.cli[&session].stays();
    host.cli[&session].later(3);
    host.settle_letters()?;
    let journal = &host.cli[&session];
    journal.later(3);
    assert_eq!(journal.session.id, session);
    assert!(journal.chat().queued.is_empty() && !journal.chat().queue.paused);
    let Answer::Messages { received, .. } = host.check_mail(session, None)? else {
        bail!("Missing restored mailbox")
    };
    assert!(received.is_empty() && cli.program.sent().is_empty());

    let mut fresh = letter(6);
    fresh.receipt = Receipt::Sending;
    let Answer::Sent(sent) = host.post(fresh, "new")? else {
        bail!("Missing receipt")
    };
    assert_eq!(sent.receipt, Receipt::Waiting);
    host.cli[&session].later(3);
    assert!(cli.program.sent().is_empty());
    let Answer::Messages { received, .. } = host.check_mail(session, None)? else {
        bail!("Missing new letter")
    };
    assert_eq!(received.len(), 1);
    assert!(received[0].new && received[0].text == "Work 6");
    host.resolve_mail(session, &sent.message, false)?;
    assert_eq!(
        host.leading
            .partners
            .book
            .letter(&sent.message)?
            .unwrap()
            .letter
            .receipt,
        Receipt::Received
    );
    cli.program.end();
    Ok(())
}
