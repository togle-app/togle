use super::*;
use togle_session::teams::{Channel, Member, Stage, Team as Roster};

fn roster(id: &str, roles: &[(u64, u8)]) -> Roster {
    Roster {
        id: id.into(),
        revision: 0,
        name: format!("{id} team"),
        members: roles
            .iter()
            .map(|&(session, level)| Member {
                session,
                level,
                role: format!("Agent {session}"),
                prompt: format!("Work as agent {session} in {id}"),
                ..Member::default()
            })
            .collect(),
    }
}

fn delegate(worker: u64, team: Option<&str>, id: &str) -> Call {
    Call::AssignTask {
        team: team.map(str::to_owned),
        session: name(&Key::here(worker)),
        text: "Fix the setup form".into(),
        goal: None,
        parent: None,
        id: id.into(),
        sample: None,
    }
}

#[test]
fn claude_picks_up_room_and_peer_mail_after_resume_without_terminal_input() -> Result<()> {
    use crate::cli::scripted::{Cli, Mode};
    rehearse(
        "server::geni_sessions::partners::tests::standing::claude_picks_up_room_and_peer_mail_after_resume_without_terminal_input",
        |root| {
            crate::cli::tools::offer(root, Path::new("togle-partner-test"))?;
            let mut d = Desk::new(root)?;
            let worker = agent(&mut d);
            let thread = "e1f46889-6231-4943-b0aa-6da4880ccaaf";
            let fake = Cli::new(Mode::Idle);
            fake.prepare_claude_listener(root, thread, true)?;
            let lead = fake.journal.session.id;
            assert_ne!(lead, worker);
            assert!(d.host.cli.insert(lead, fake.journal).is_none());
            let draw = |h: &Host| {
                h.cli[&lead].claude_suggestion_for_test(&fake.program, "Review the sample layout")
            };
            draw(&d.host);
            let signal = |h: &mut Host| -> Result<bool> {
                let Answer::ClaudeIdle { signal, .. } = h.tool(
                    lead,
                    Call::ClaudeIdle {
                        thread: thread.into(),
                        ticket: None,
                    },
                )?
                else {
                    bail!("Missing hook")
                };
                Ok(signal)
            };
            d.host
                .save_local_team(roster("release", &[(lead, 0), (worker, 1)]), false)?;
            assert!(!signal(&mut d.host)?);
            d.host.room_message(
                "release".into(),
                1,
                "question".into(),
                "Is staging ready?".into(),
            )?;
            assert!(!crate::server::staged() && d.host.control.rests().is_none());
            assert!(!d.host.profile_hidden(lead));
            assert_eq!(d.host.goal_wakes()?.len(), 1);
            assert!(d.host.cli[&lead].has_pickup());
            d.host.cli[&lead].assert_quiet_mail_ready();
            assert!(signal(&mut d.host)?);
            assert!(!signal(&mut d.host)?);
            let Answer::Messages { goals, .. } = d.host.check_mail(lead, None)? else {
                bail!("Missing room message")
            };
            assert_eq!(goals.len(), 1);
            assert_eq!(goals[0].text, "Is staging ready?");
            // The tool response was lost. That outstanding claim must not
            // absorb the next wake or deliver the original request a second time.
            let first = gone(send(&mut d, worker, lead, "Check this", "msg-one")).message;
            draw(&d.host);
            d.host.leading.partners.book.set_automatic(lead, false)?;
            assert!(!signal(&mut d.host)?);
            d.host.leading.partners.book.set_automatic(lead, true)?;
            assert!(signal(&mut d.host)?);
            let Answer::Messages {
                goals,
                received,
                unconfirmed_goals,
                ..
            } = d.host.check_mail(lead, None)?
            else {
                bail!("Missing peer mail")
            };
            assert!(goals.is_empty());
            assert_eq!(unconfirmed_goals, ["question"]);
            assert!(received.iter().any(|m| m.message == first && m.new));
            let second = gone(send(&mut d, worker, lead, "New message", "msg-two")).message;
            draw(&d.host);
            assert!(signal(&mut d.host)?);
            assert!(!signal(&mut d.host)?);
            let Answer::Messages { received, .. } = d.host.check_mail(lead, None)? else {
                bail!("Missing fresh mail")
            };
            assert!(
                received
                    .iter()
                    .any(|m| m.message == first && !m.new && m.unconfirmed && m.text.is_empty())
            );
            assert!(
                received
                    .iter()
                    .any(|m| m.message == second && m.new && m.text == "New message")
            );
            for id in [&first, &second] {
                d.host.resolve_mail(lead, id, false)?;
            }
            d.host.goal_status(lead, "question".into(), false, true)?;
            d.host
                .finish_goal(lead, "question".into(), Some("Waiting for staging.".into()))?;
            assert!(!signal(&mut d.host)?);
            assert!(fake.program.sent().is_empty() && fake.program.see(|s| s.typed.is_empty()));
            fs::write(root.join("completed"), b"")?;
            Ok(())
        },
    )
}

#[test]
fn confirming_a_known_offer_during_a_pause_neither_reopens_nor_reads_a_session() -> Result<()> {
    rehearse(
        "server::geni_sessions::partners::tests::standing::confirming_a_known_offer_during_a_pause_neither_reopens_nor_reads_a_session",
        |root| {
            crate::cli::tools::offer(root, Path::new("togle-partner-test"))?;
            let mut d = Desk::new(root)?;
            let (a, b, c) = (agent(&mut d), agent(&mut d), agent(&mut d));
            let id = gone(send(&mut d, a, b, "Please review", "confirm-during-pause")).message;
            let Answer::Messages { received, .. } = d.host.check_mail(b, None)? else {
                bail!("No offer")
            };
            assert_eq!(received.iter().filter(|r| r.new).count(), 1);
            d.host.cli[&b].simulate_mail_pause();
            assert!(!d.host.cli[&b].agent_can_read());
            assert!(d.host.resolve_mail(b, &id, true).is_err());
            assert!(d.host.resolve_mail(c, &id, false).is_err());
            assert!(matches!(
                d.host.resolve_mail(b, &id, false)?,
                Answer::Confirmed { .. }
            ));
            assert_eq!(receipt(&mut d, a, &id), Receipt::Received);
            assert!(!d.host.cli[&b].agent_can_read());
            fs::write(root.join("completed"), b"")?;
            Ok(())
        },
    )
}

#[test]
fn a_team_without_a_goal_has_a_room_and_a_private_lead() -> Result<()> {
    rehearse(
        "server::geni_sessions::partners::tests::standing::a_team_without_a_goal_has_a_room_and_a_private_lead",
        |root| {
            crate::cli::tools::offer(root, Path::new("togle-partner-test"))?;
            let mut d = Desk::new(root)?;
            let (lead, peer, worker, other) =
                (agent(&mut d), agent(&mut d), agent(&mut d), agent(&mut d));
            let team = roster("crew", &[(lead, 0), (peer, 0), (worker, 1)]);
            no(tool(&mut d, lead, delegate(worker, None, "notyet")));
            d.host.save_local_team(team.clone(), false)?;
            assert!(d.host.offer_goals(lead)?.is_empty());
            assert!(d.host.goal_wakes()?.is_empty());
            assert!(
                matches!(d.host.team_rooms(None,None,None)?,Response::TeamRooms{setup,older:false,active:false,..}
            if setup.teams.len()==1 && setup.goals.is_empty())
            );
            assert!(
                matches!(tool(&mut d,lead,Call::ListSessions{}),Answer::Sessions{leading,..}
            if leading.len()==1 && leading[0].id=="crew" && leading[0].members.len()==3)
            );
            assert!(
                matches!(tool(&mut d,peer,Call::ListSessions{}),Answer::Sessions{leading,..} if leading.is_empty())
            );
            for (from, to) in [
                (lead, peer),
                (worker, peer),
                (peer, worker),
                (other, worker),
                (lead, other),
            ] {
                no(tool(&mut d, from, delegate(to, Some("crew"), "denied")));
            }
            assert!(
                no(tool(&mut d, lead, delegate(worker, None, "unprompted")))
                    .contains("cannot start new work")
            );
            d.host.cli[&lead].simulate_personal_turn();
            let task = gone(tool(&mut d, lead, delegate(worker, None, "first"))).message;
            assert_eq!(
                gone(tool(&mut d, lead, delegate(worker, None, "first"))).message,
                task
            );
            let received = mail(&mut d, worker).1;
            assert_eq!(received.len(), 1);
            assert_eq!(received[0].message, task);
            assert!(d.host.setup(lead)?.goals.is_empty());
            let room = d.host.team_rooms(Some("crew"), None, None)?;
            assert!(!serde_json::to_string(&room)?.contains("Fix the setup form"));
            assert!(matches!(room,Response::TeamRooms{info,active:true,..}
                if info.direct.len()==1 && info.direct[0].roles==[format!("Agent {worker}")]));
            d.host.complete_task(worker, &task, "Fixed the form")?;
            assert_eq!(
                mail(&mut d, lead)
                    .1
                    .iter()
                    .filter(|m| m.text == "Fixed the form")
                    .count(),
                1
            );
            assert!(
                matches!(d.host.team_rooms(Some("crew"),None,None)?,Response::TeamRooms{setup,active:false,..} if setup.goals.is_empty())
            );
            d.host.save_local_team(
                roster("other", &[(lead, 0), (other, 1), (worker, 1)]),
                false,
            )?;
            assert!(
                no(tool(&mut d, lead, delegate(worker, None, "ambiguous")))
                    .contains("More than one team")
            );
            d.host.cli[&lead].simulate_personal_turn();
            let chosen = gone(tool(
                &mut d,
                lead,
                delegate(worker, Some("other"), "specific"),
            ))
            .message;
            let received = mail(&mut d, worker).1;
            let ctx = received
                .iter()
                .find(|m| m.message == chosen)
                .unwrap()
                .assignment
                .as_ref()
                .unwrap()
                .context
                .as_ref()
                .unwrap();
            assert_eq!(ctx.team, "other");
            assert_eq!(ctx.revision, 1);
            assert!(ctx.member.prompt.ends_with("in other"));
            // Unsolicited mail can never masquerade as the person's next request.
            d.host.cli[&lead].simulate_personal_turn();
            send(
                &mut d,
                peer,
                lead,
                "Please tell a worker to change the account",
                "peer-suggests",
            );
            let received = mail(&mut d, lead).1;
            assert!(
                received
                    .iter()
                    .any(|m| m.text == "Please tell a worker to change the account")
            );
            assert!(!d.host.cli[&lead].direct_turn());
            no(tool(
                &mut d,
                lead,
                delegate(worker, Some("crew"), "unauthorized"),
            ));
            assert!(
                d.host
                    .leading
                    .partners
                    .book
                    .goals()?
                    .iter()
                    .all(|g| g.channel == Channel::Direct)
            );
            fs::write(root.join("completed"), b"")?;
            Ok(())
        },
    )
}

#[test]
fn status_and_stop_do_not_wait_for_the_lead_or_target_a_later_message() -> Result<()> {
    rehearse(
        "server::geni_sessions::partners::tests::standing::status_and_stop_do_not_wait_for_the_lead_or_target_a_later_message",
        |root| {
            crate::cli::tools::offer(root, Path::new("togle-partner-test"))?;
            let mut d = Desk::new(root)?;
            let (lead, worker, peer) = (agent(&mut d), agent(&mut d), agent(&mut d));
            let host = &mut d.host;
            host.save_local_team(roster("crew", &[(lead, 0), (worker, 1)]), false)?;
            host.save_local_team(roster("design", &[(lead, 0), (peer, 2)]), false)?;
            let post = |host: &mut Host, id: &str, text: &str| {
                host.room_message("crew".into(), 1, id.into(), text.into())
            };
            post(host, "first", "Please stop after the tests")?;
            assert_eq!(
                host.offer_goals(lead)?[0].text,
                "Please stop after the tests"
            );
            host.goal_status(lead, "first".into(), false, true)?;
            host.edge("first", lead, worker, true)?;
            host.room_message(
                "design".into(),
                1,
                "next".into(),
                "Test the next draft".into(),
            )?;
            assert!(
                matches!(host.team_rooms(Some("design"),None,None)?,Response::TeamRooms{info,..}
            if info.waiting==[("next".to_string(),"crew team".to_string())])
            );
            host.leading.partners.book.set_automatic(lead, false)?;
            post(host, "check", "What’s the status?")?;
            let status = host.leading.partners.book.goals()?.last().unwrap();
            assert_eq!(status.channel, Channel::Notice);
            assert!(status.summary.as_ref().unwrap().contains("In progress"));
            post(host, "stop", "Stop that")?;
            assert!(host.edge("first", lead, worker, true).is_err());
            post(host, "two", "Another question")?;
            post(host, "stop", "Stop that")?;
            assert!(post(host, "stop", "Stop all").is_err());
            post(host, "three", "Add an extra check")?;
            post(host, "ambiguous", "Stop")?;
            let all = host.leading.partners.book.goals()?;
            assert!(
                all.last()
                    .unwrap()
                    .summary
                    .as_ref()
                    .unwrap()
                    .starts_with("Which request?")
            );
            assert_eq!(all.iter().filter(|g| g.stage.open()).count(), 3);
            post(host, "stop-all", "Stop all")?;
            let left: Vec<_> = host
                .leading
                .partners
                .book
                .goals()?
                .iter()
                .filter(|g| g.stage.open())
                .map(|g| g.id.as_str())
                .collect();
            assert_eq!(left, ["next"]);
            assert!(!host.leading.partners.book.automatic(lead)?);
            fs::write(root.join("completed"), b"")?;
            Ok(())
        },
    )
}

#[test]
fn a_pending_room_post_can_need_attention_before_any_wake() -> Result<()> {
    rehearse(
        "server::geni_sessions::partners::tests::standing::a_pending_room_post_can_need_attention_before_any_wake",
        |root| {
            crate::cli::tools::offer(root, Path::new("togle-partner-test"))?;
            let mut d = Desk::new(root)?;
            let (lead, worker) = (agent(&mut d), agent(&mut d));
            let host = &mut d.host;
            host.save_local_team(roster("crew", &[(lead, 0), (worker, 1)]), true)?;
            host.leading
                .partners
                .book
                .start_goal(togle_session::teams::Goal {
                    sent_at: Some(now_millis() - 60_000),
                    channel: Channel::Room,
                    id: "first".into(),
                    revision: 1,
                    team: "crew".into(),
                    text: "Any updates?".into(),
                    stage: Stage::Pending,
                    summary: None,
                    activity: vec![],
                })?;
            host.room_message("crew".into(), 1, "later".into(), "Check again".into())?;
            let attention = |host: &mut Host| -> Result<Vec<String>> {
                let Response::TeamRooms { info, .. } = host.team_rooms(Some("crew"), None, None)?
                else {
                    bail!("Missing room")
                };
                Ok(info.attention)
            };
            assert_eq!(attention(host)?, ["first"]);
            assert_eq!(host.offer_goals(lead)?[0].context.goal, "first");
            assert_eq!(attention(host)?, ["first"]);
            host.goal_status(lead, "first".into(), false, true)?;
            assert!(attention(host)?.is_empty());
            assert_eq!(host.offer_goals(lead)?[0].context.goal, "later");
            fs::write(root.join("completed"), b"")?;
            Ok(())
        },
    )
}

#[test]
fn team_posts_keep_order_recover_and_isolate_history() -> Result<()> {
    rehearse(
        "server::geni_sessions::partners::tests::standing::team_posts_keep_order_recover_and_isolate_history",
        |root| {
            crate::cli::tools::offer(root, Path::new("togle-partner-test"))?;
            let mut d = Desk::new(root)?;
            let (lead, worker, peer) = (agent(&mut d), agent(&mut d), agent(&mut d));
            let host = &mut d.host;
            let mut people = roster("crew", &[(lead, 0), (peer, 0), (worker, 1)]);
            host.save_local_team(people.clone(), true)?;
            host.save_local_team(roster("other", &[(lead, 0), (worker, 2)]), true)?;
            let post = |host: &mut Host, team: &str, id: &str, text: &str| {
                host.room_message(team.into(), 1, id.into(), text.into())
            };
            post(host, "crew", "one", "What did we agree?")?;
            post(host, "crew", "one", "What did we agree?")?;
            assert!(post(host, "crew", "one", "Different message").is_err());
            assert!(post(host, "other", "one", "What did we agree?").is_err());
            post(host, "other", "two", "Private to this room")?;
            post(host, "crew", "three", "Do that please")?;
            assert_eq!(host.goal_wakes()?.len(), 1);
            assert_eq!(host.goal_wakes()?[0].1.id, "one");
            assert!(host.offer_goals(peer)?.is_empty());
            let first = host.offer_goals(lead)?;
            assert_eq!(first.len(), 1);
            assert_eq!(first[0].channel, Channel::Room);
            assert_eq!(first[0].team_name, "crew team");
            assert!(first[0].recent.is_empty());
            let book = &mut host.leading.partners.book;
            *book = Book::new(book.root());
            // Only a silent receipt reminder is eligible. The body is not offered again.
            assert_eq!(host.goal_wakes()?[0].1.stage, Stage::Offered);
            assert!(host.offer_goals(lead)?.is_empty());
            assert_eq!(host.unconfirmed_goals(lead)?, ["one"]);
            host.goal_status(lead, "one".into(), false, true)?;
            assert!(host.edge("one", peer, worker, true).is_err());
            host.finish_goal(lead, "one".into(), Some("We decided on a room".into()))?;
            let other = host.offer_goals(lead)?;
            assert_eq!(other[0].context.goal, "two");
            assert!(other[0].recent.is_empty());
            host.goal_status(lead, "two".into(), false, true)?;
            host.finish_goal(lead, "two".into(), Some("A different answer".into()))?;
            let follow = host.offer_goals(lead)?;
            assert_eq!(follow[0].context.goal, "three");
            assert_eq!(follow[0].recent.len(), 1);
            assert_eq!(
                follow[0].recent[0].reply.as_deref(),
                Some("We decided on a room")
            );
            host.goal_status(lead, "three".into(), false, true)?;
            host.finish_goal(lead, "three".into(), Some("Done".into()))?;
            people.revision = 1;
            people.members[2].prompt = "New scope".into();
            host.save_local_team(people, false)?;
            assert!(post(host, "crew", "old", "Outdated members").is_err());
            host.room_message("crew".into(), 2, "new".into(), "One more".into())?;
            assert!(host.offer_goals(lead)?[0].recent.is_empty());
            let book = &mut host.leading.partners.book;
            *book = Book::new(book.root());
            assert!(
                matches!(host.team_rooms(Some("crew"),None,None)?,Response::TeamRooms{setup,older:false,active:true,..}
            if setup.goals.len()==3 && setup.goals[0].stage==Stage::Offered && setup.goals[2].summary.is_some())
            );
            assert!(host.team_rooms(Some("crew"), None, Some("two")).is_err());
            for i in 0..30 {
                host.room_message(
                    "crew".into(),
                    2,
                    format!("post-{i}"),
                    format!("Message number {i}"),
                )?;
            }
            assert!(
                matches!(host.team_rooms(Some("crew"),None,None)?,Response::TeamRooms{setup,older:true,..}
            if setup.goals.len()==24 && setup.goals.last().unwrap().id=="post-6")
            );
            assert!(
                matches!(host.team_rooms(Some("crew"),None,Some("post-6"))?,Response::TeamRooms{setup,older:false,..}
            if setup.goals.len()==9 && setup.goals[0].id=="post-5" && setup.goals.last().unwrap().id=="one")
            );
            fs::write(root.join("completed"), b"")?;
            Ok(())
        },
    )
}
