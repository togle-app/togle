use super::super::history::Pending;
use super::*;
use std::fs;
use togle_session::{Service, geni_history::Command as Main};

fn profile(root: &std::path::Path, id: &str) -> Result<()> {
    let home = root.join("codex").join(id);
    fs::create_dir_all(&home)?;
    fs::write(
        home.join("togle-profile.json"),
        serde_json::to_vec(&serde_json::json!({"provider":"codex","id":id,"name":id}))?,
    )?;
    Ok(())
}

fn topic(id: &str) -> Topic {
    Topic {
        id: id.into(),
        service: Some(Service::Email),
        account: "Work".into(),
        title: format!("Letter {id}"),
    }
}

/// What a window without agents gets.
fn threads(geni: &Geni, context: &str, command: Command) -> Result<Answer> {
    geni.threads(context, command, &Assignments::default())
}

fn open(geni: &Geni, context: &str, topic: &Topic) -> Result<View> {
    let command = Command::Open {
        topic: topic.clone(),
        known: None,
    };
    match threads(geni, context, command)? {
        Answer::Turns { view } => Ok(view),
        Answer::List { .. } => anyhow::bail!("a list came back"),
    }
}

fn rows(answer: Answer) -> Vec<Row> {
    match answer {
        Answer::List { rows, .. } => rows.unwrap(),
        Answer::Turns { .. } => panic!("turns came back"),
    }
}

fn list(geni: &Geni, context: &str) -> Result<Vec<Row>> {
    Ok(rows(threads(geni, context, Command::List { known: None })?))
}

fn say(geni: &Geni, context: &str, topic: &Topic, words: &str) -> Result<()> {
    let at = open(geni, context, topic)?.at;
    let (pending, _) = Pending::prepare(geni, context, &at, words, Some(topic))?;
    assert!(pending.record(geni, "An answer.")?.is_some());
    Ok(())
}

/// A home with these profiles. The first one answers.
fn with(names: &[&str], test: impl FnOnce(&Geni, String) -> Result<()>) -> Result<()> {
    let temp = tempfile::tempdir()?;
    for name in names {
        profile(temp.path(), name)?;
    }
    let vault = Vault::new(temp.path())?;
    let geni = Geni::new(temp.path().into());
    let result = geni
        .use_profile(names[0].into())
        .and_then(|active| test(&geni, active.context.unwrap()));
    result.and(vault.remove_test_key())
}

#[test]
fn each_item_has_its_own_turns_and_the_main_conversation_has_none_of_them() -> Result<()> {
    with(&["work", "personal"], |geni, context| {
        let (first, second) = (topic("a"), topic("b"));
        say(geni, &context, &first, "Summarize this email")?;
        say(geni, &context, &second, "Draft a\n reply")?;
        assert_eq!(open(geni, &context, &first)?.turns.unwrap().len(), 1);
        let main = geni.history(&context, Main::Open { known: None })?;
        assert!(main.turns.unwrap().is_empty());
        let all = list(geni, &context)?;
        let names: Vec<_> = all.iter().map(|row| row.topic.id.as_str()).collect();
        assert_eq!(names, ["b", "a"], "the newest one comes first");
        assert_eq!(all[0].last.as_deref(), Some("Draft a reply"));
        assert!(!format!("{all:?}").contains("Letter"));

        // Another account has its own, and the first one finds them again.
        let other = geni.use_profile("personal".into())?.context.unwrap();
        assert!(open(geni, &context, &first).is_err());
        assert!(list(geni, &other)?.is_empty());
        assert!(open(geni, &other, &first)?.turns.unwrap().is_empty());
        let back = geni.use_profile("work".into())?.context.unwrap();
        assert_eq!(list(geni, &back)?.len(), 2);
        assert_eq!(open(geni, &back, &first)?.turns.unwrap().len(), 1);
        Ok(())
    })
}

#[test]
fn the_model_reads_what_the_item_is_and_the_conversation_leaves_it_out() -> Result<()> {
    with(&["work"], |geni, context| {
        let topic = topic("a");
        let at = open(geni, &context, &topic)?.at;
        let (pending, mut messages) =
            Pending::prepare(geni, &context, &at, "Draft a reply", Some(&topic))?;
        name(&mut messages, "This is about the email “Launch”.");
        let sent = &messages.last().unwrap().text;
        assert_eq!(sent, "Draft a reply\n\nThis is about the email “Launch”.");
        pending.record(geni, "Hello Maya")?;
        let turns = open(geni, &context, &topic)?.turns.unwrap();
        assert_eq!(turns[0].question, "Draft a reply");
        Ok(())
    })
}

#[test]
fn a_pin_and_what_happened_stay_with_the_item() -> Result<()> {
    with(&["work"], |geni, context| {
        let topic = topic("a");
        let pin = |pinned| Command::Pin {
            topic: topic.clone(),
            pinned,
        };
        assert!(rows(threads(geni, &context, pin(true))?)[0].pinned);
        assert!(
            rows(threads(geni, &context, pin(false))?).is_empty(),
            "nothing is left of an empty conversation"
        );
        for step in 0..NOTES + 2 {
            for _ in 0..2 {
                let text = format!("Reply {step} sent");
                let topic = topic.clone();
                threads(geni, &context, Command::Note { topic, text })?;
            }
        }
        let notes = &list(geni, &context)?[0].notes;
        assert_eq!(notes.len(), NOTES, "the same thing counts once");
        assert_eq!(
            notes.last().unwrap().text,
            format!("Reply {} sent", NOTES + 1)
        );
        let at = open(geni, &context, &topic)?.at;
        say(geni, &context, &topic, "What did I send?")?;
        let clear = |at| Command::Clear {
            topic: topic.clone(),
            at,
        };
        assert!(threads(geni, &context, clear(at)).is_err(), "it changed");
        let at = open(geni, &context, &topic)?.at;
        threads(geni, &context, clear(at))?;
        assert!(open(geni, &context, &topic)?.turns.unwrap().is_empty());
        assert_eq!(list(geni, &context)?[0].notes.len(), NOTES);
        Ok(())
    })
}

#[test]
fn an_unchanged_list_and_conversation_are_not_sent_again() -> Result<()> {
    with(&["work"], |geni, context| {
        let topic = topic("a");
        say(geni, &context, &topic, "Summarize this email")?;
        let known = Some(open(geni, &context, &topic)?.at);
        let again = Command::Open { topic, known };
        let Answer::Turns { view } = threads(geni, &context, again)? else {
            panic!("a list came back");
        };
        assert!(view.turns.is_none());
        let Answer::List { at, .. } = threads(geni, &context, Command::List { known: None })?
        else {
            panic!("turns came back");
        };
        let known = Some(at);
        let same = threads(geni, &context, Command::List { known })?;
        assert!(matches!(same, Answer::List { rows: None, .. }));
        Ok(())
    })
}

#[test]
fn the_oldest_conversation_without_a_pin_leaves_the_list_and_stays() -> Result<()> {
    with(&["work"], |geni, context| {
        let active = geni.connection()?;
        let account = super::super::account::account(&geni.root, &active)?;
        say(geni, &context, &topic("pinned"), "Keep this")?;
        say(geni, &context, &topic("oldest"), "Forget this")?;
        let mut shelf = Shelf::open(geni, &account)?;
        shelf.row(&topic("pinned")).pinned = true;
        for at in 0..LIMIT - 2 {
            let row = shelf.row(&topic(&at.to_string()));
            row.at = u64::MAX - at as u64;
        }
        shelf.save()?;
        say(geni, &context, &topic("new"), "And this")?;
        let all = list(geni, &context)?;
        let has = |id: &str| all.iter().any(|row| row.topic.id == id);
        assert_eq!(all.len(), LIMIT);
        assert!(has("pinned") && has("new") && !has("oldest"));
        let turns = open(geni, &context, &topic("oldest"))?.turns.unwrap();
        assert_eq!(turns[0].question, "Forget this");
        let older = |after| match threads(geni, &context, Command::Older { after })? {
            Answer::List { rows, older, .. } => Ok((rows.unwrap(), older)),
            Answer::Turns { .. } => anyhow::bail!("turns came back"),
        };
        let (rows, more) = older(None)?;
        assert_eq!((rows.len(), more), (1, 0));
        assert_eq!(rows[0].last.as_deref(), Some("Forget this"));
        assert!(older(Some("oldest".into()))?.0.is_empty());
        // The next question brings it back with everything it had.
        say(geni, &context, &topic("oldest"), "Go on")?;
        let all = list(geni, &context)?;
        let back = all.iter().find(|row| row.topic.id == "oldest");
        assert_eq!(back.map(|row| row.turns), Some(2));
        let (rows, _) = older(None)?;
        assert_eq!(rows.len(), 1);
        assert_ne!(rows[0].topic.id, "oldest");
        Ok(())
    })
}

#[test]
fn a_name_that_can_not_be_one_is_refused() -> Result<()> {
    with(&["work"], |geni, context| {
        for bad in [topic(" "), topic("a\nb"), topic(&"a".repeat(1_001))] {
            assert!(open(geni, &context, &bad).is_err());
        }
        Ok(())
    })
}

/// What an earlier agent found stays away from the next one, also after it
/// left the list. The window still gets everything that comes behind it.
#[test]
fn older_conversations_of_an_earlier_agent_stay_away() -> Result<()> {
    with(&["work"], |geni, context| {
        let active = geni.connection()?;
        let account = super::super::account::account(&geni.root, &active)?;
        let mut shelf = Shelf::open(geni, &account)?;
        // The oldest ones leave the list: one that any agent may see, and
        // more than a part of what the earlier agent of job 21 found.
        let count = LIMIT + PART + 1;
        for at in 0..count {
            let id = match at {
                0 => "a page".to_owned(),
                at if at <= PART => format!("21/{at}"),
                at => format!("other {at}"),
            };
            let row = shelf.row(&topic(&id));
            row.at = at as u64 + 1;
            row.turns = 1;
        }
        shelf.save()?;
        let older = |times, after| {
            let jobs = Assignments([(21, times)].into_iter().collect());
            let Answer::List { at: revision, .. } =
                geni.threads(&context, Command::List { known: None }, &jobs)?
            else {
                anyhow::bail!("expected the list");
            };
            match geni.threads(&context, Command::Older { after }, &jobs)? {
                Answer::List {
                    at, rows, older, ..
                } => {
                    assert_eq!(at, revision);
                    Ok((rows.unwrap(), older))
                }
                Answer::Turns { .. } => anyhow::bail!("turns came back"),
            }
        };
        let (rows, more) = older(0, None)?;
        assert_eq!((rows.len(), more), (PART, 1));
        assert_eq!(rows[0].topic.id, format!("21/{PART}"));
        let (rows, more) = older(1, None)?;
        assert_eq!((rows.len(), more), (1, 0));
        assert_eq!(rows[0].topic.id, "a page");
        Ok(())
    })
}

/// The window asks for the conversation of an open letter without reading all
/// earlier pages.
#[test]
fn one_conversation_is_found_wherever_it_is_kept() -> Result<()> {
    with(&["work"], |geni, context| {
        let active = geni.connection()?;
        let account = super::super::account::account(&geni.root, &active)?;
        let mut shelf = Shelf::open(geni, &account)?;
        for at in 0..LIMIT + 2 {
            let row = shelf.row(&topic(&format!("21/{at}")));
            row.at = at as u64 + 1;
            row.turns = 1;
        }
        shelf.save()?;
        let find = |id: &str, times| {
            let jobs = Assignments([(21, times)].into_iter().collect());
            let found = geni.threads(&context, Command::Find { id: id.into() }, &jobs)?;
            Ok::<_, anyhow::Error>(rows(found))
        };
        let listed = list(geni, &context)?;
        assert!(!listed.iter().any(|row| row.topic.id == "21/0"));
        for id in ["21/0", "21/30"] {
            let found = find(id, 0)?;
            assert_eq!(found.len(), 1);
            assert_eq!(found[0].topic.id, id);
        }
        assert!(find("21/none", 0)?.is_empty());
        // Another agent has the source now, and it starts with nothing.
        assert!(find("21/0", 1)?.is_empty());
        assert!(find("21/30", 1)?.is_empty());
        Ok(())
    })
}

/// MCP-05. Another agent of the same source starts without the turns and the
/// pins of the one before it, and so does an agent that comes back.
#[test]
fn another_agent_of_a_source_starts_with_no_conversation() -> Result<()> {
    with(&["work"], |geni, context| {
        let jobs = |all: &[(u64, u64)]| Assignments(all.iter().copied().collect());
        let names = |jobs: &Assignments| -> Result<Vec<String>> {
            let all = geni.threads(&context, Command::List { known: None }, jobs)?;
            Ok(rows(all).into_iter().map(|row| row.topic.id).collect())
        };
        let turns = |id: &str, jobs: &Assignments| -> Result<usize> {
            let command = Command::Open {
                topic: topic(id),
                known: None,
            };
            match geni.threads(&context, command, jobs)? {
                Answer::Turns { view } => Ok(view.turns.unwrap().len()),
                Answer::List { .. } => anyhow::bail!("a list came back"),
            }
        };
        let pin = |id: &str, jobs: &Assignments| {
            let pin = Command::Pin {
                topic: topic(id),
                pinned: true,
            };
            geni.threads(&context, pin, jobs)
        };
        let first = jobs(&[(21, 0), (22, 0)]);
        for id in [
            "21/letter",
            "22/letter",
            "agent/21/event",
            "meeting/21",
            "pc/Email/x",
        ] {
            say(geni, &context, &first.keep(topic(id)), "Draft a reply")?;
            pin(id, &first)?;
        }
        assert_eq!(names(&first)?.len(), 5);
        assert_eq!(turns("21/letter", &first)?, 1);

        // Another agent has the first source now.
        let second = jobs(&[(21, 1), (22, 0)]);
        assert_eq!(names(&second)?, ["pc/Email/x", "meeting/21", "22/letter"]);
        assert_eq!(turns("21/letter", &second)?, 0);
        assert_eq!(turns("agent/21/event", &second)?, 0);
        assert_eq!(turns("22/letter", &second)?, 1);
        say(geni, &context, &second.keep(topic("21/letter")), "And now?")?;
        assert_eq!(turns("21/letter", &second)?, 1);
        assert_eq!(names(&second)?[0], "21/letter");
        let all = rows(geni.threads(&context, Command::List { known: None }, &second)?);
        assert!(
            !all[0].pinned,
            "the pin belongs to the earlier conversation"
        );

        // The first agent comes back, and gets neither of the two.
        let third = jobs(&[(21, 2), (22, 0)]);
        assert_eq!(turns("21/letter", &third)?, 0);
        assert_eq!(names(&third)?.len(), 3);
        // Without its agent a source has no conversations at all.
        assert_eq!(names(&jobs(&[(22, 0)]))?.len(), 3);
        // An answer that comes late stays with the agent that was asked.
        say(geni, &context, &second.keep(topic("21/letter")), "Late")?;
        assert_eq!(turns("21/letter", &third)?, 0);
        assert_eq!(names(&third)?.len(), 3);
        Ok(())
    })
}
