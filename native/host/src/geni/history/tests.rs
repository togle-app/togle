use super::super::storage::{self, Kind};
use super::*;
use std::fs;

fn profile(root: &std::path::Path, id: &str) -> Result<()> {
    let home = root.join("codex").join(id);
    fs::create_dir_all(&home)?;
    fs::write(
        home.join("togle-profile.json"),
        serde_json::to_vec(&serde_json::json!({"provider":"codex","id":id,"name":id}))?,
    )?;
    Ok(())
}

fn open(geni: &Geni, context: &str) -> Result<View> {
    geni.history(context, Command::Open { known: None })
}

#[test]
fn account_bound_history_survives_host_restart_and_clears_without_replaying_pending_turns()
-> Result<()> {
    let temp = tempfile::tempdir()?;
    for name in ["work", "personal"] {
        profile(temp.path(), name)?;
    }
    let vault = Vault::new(temp.path())?;
    let result = (|| -> Result<()> {
        let geni = Geni::new(temp.path().into());
        let context = geni.use_profile("work".into())?.context.unwrap();
        let empty = open(&geni, &context)?;
        let first = Pending::prepare(&geni, &context, &empty.at, "PRIVATE-QUESTION", None)?.0;
        let other = Pending::prepare(&geni, &context, &empty.at, "PRIVATE-QUESTION", None)?.0;
        assert!(open(&geni, &context)?.turns.unwrap().is_empty());
        let single = first.record(&geni, "PRIVATE-ANSWER")?.unwrap();
        assert!(single.revision.is_some());
        assert!(first.record(&geni, "duplicate").is_err());
        let second = other.record(&geni, "Another answer.")?.unwrap();
        assert_ne!(single.id, second.id);
        assert!(second.revision.is_none(), "another client appended first");
        drop(geni);
        let restarted = Geni::new(temp.path().into());
        let both = open(&restarted, &context)?;
        let turns = both.turns.as_ref().unwrap();
        assert_eq!(turns.len(), 2);
        assert_eq!(turns[0].question, "PRIVATE-QUESTION");
        assert_eq!(turns[0].answer, "PRIVATE-ANSWER");
        assert!(!format!("{both:?}").contains("PRIVATE"));
        let file = fs::read_dir(temp.path())?
            .flatten()
            .find(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with("geni-history-")
            })
            .unwrap()
            .path();
        assert!(!String::from_utf8_lossy(&fs::read(file)?).contains("PRIVATE"));
        let personal = restarted.use_profile("personal".into())?.context.unwrap();
        assert!(open(&restarted, &context).is_err());
        assert!(open(&restarted, &personal)?.turns.unwrap().is_empty());
        let back = restarted.use_profile("work".into())?.context.unwrap();
        let restored = open(&restarted, &back)?;
        assert_ne!(restored.at, both.at);
        assert_eq!(restored.turns.unwrap()[1].id, second.id);
        assert!(
            restarted
                .history(&back, Command::Clear { at: both.at })
                .is_err()
        );
        let late = Pending::prepare(&restarted, &back, &restored.at, "late", None)?.0;
        let cleared = restarted.history(&back, Command::Clear { at: restored.at })?;
        assert!(cleared.turns.unwrap().is_empty());
        assert!(late.record(&restarted, "already cleared").is_err());
        assert!(open(&restarted, &back)?.turns.unwrap().is_empty());
        Ok(())
    })();
    result.and(vault.remove_test_key())
}

/// CHT-05. Taking a profile off the launchers stops its chat and nothing else.
#[test]
fn a_hidden_profile_keeps_its_history_and_no_other_account_gets_a_question() -> Result<()> {
    use crate::{geni::*, local::offers::Offers};
    use togle_session::{AgentProfile, Provider, geni_manage::MISSING, launch::ProfileChoice};
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    for name in ["work", "personal"] {
        profile(root, name)?;
    }
    let offers = Offers::new(root);
    let own = |id: &str| AgentProfile {
        provider: Provider::Codex,
        id: id.into(),
        name: id.into(),
    };
    let vault = Vault::new(root)?;
    let result = (|| -> Result<()> {
        let mut geni = Geni::new(root.into());
        geni.pretend = Some(std::sync::Arc::new(|_: &mut work::Turn<'_>| {
            Ok("Yes.".into())
        }));
        let context = geni.use_profile("work".into())?.context.unwrap();
        let at = open(&geni, &context)?.at;
        Pending::prepare(&geni, &context, &at, "What changed?", None)?
            .0
            .record(&geni, "The export.")?;
        let ask = |geni: &Geni, context: &str| {
            let question = GeniChatMessage {
                user: true,
                text: "And now?".into(),
            };
            let options = ChatOptions::default();
            let profiles = &mut crate::codex::Profiles::default();
            let mode = AskMode::Desktop;
            geni.begin_chat(vec![question], mode, Some(context), options, profiles)
                .map(|_| ())
        };
        ask(&geni, &context)?;
        assert!(!geni.connection()?.unavailable);

        offers.choose(&own("work"), ProfileChoice::Hide)?;
        let hidden = geni.connection()?;
        assert!(hidden.unavailable, "the window says so");
        assert_eq!(hidden.profile.as_deref(), Some("work"));
        assert_eq!(hidden.context.as_deref(), Some(&*context));
        let refused = ask(&geni, &context).unwrap_err();
        assert_eq!(refused.to_string(), MISSING);
        assert_eq!(open(&geni, &context)?.turns.unwrap().len(), 1);
        assert!(geni.use_profile("work".into()).is_err());

        // Someone chooses another one. It starts with its own history.
        let personal = geni.use_profile("personal".into())?;
        assert!(!personal.unavailable);
        let other = personal.context.unwrap();
        assert!(open(&geni, &other)?.turns.unwrap().is_empty());
        ask(&geni, &other)?;

        offers.choose(&own("work"), ProfileChoice::Offer)?;
        let back = geni.use_profile("work".into())?.context.unwrap();
        let turns = open(&geni, &back)?.turns.unwrap();
        assert_eq!(turns[0].question, "What changed?");
        ask(&geni, &back)?;

        // A profile that is gone says the same.
        fs::remove_dir_all(root.join("codex").join("work"))?;
        let gone = geni.connection()?;
        assert!(gone.unavailable && gone.assistant.is_none());
        assert_eq!(gone.context.as_deref(), Some(&*back));
        Ok(())
    })();
    result.and(vault.remove_test_key())
}

#[test]
fn retention_keeps_the_latest_complete_turns_in_an_encrypted_device_view() -> Result<()> {
    let temp = tempfile::tempdir()?;
    profile(temp.path(), "test")?;
    let vault = Vault::new(temp.path())?;
    let result = (|| -> Result<()> {
        let geni = Geni::new(temp.path().into());
        let context = geni.use_profile("test".into())?.context.unwrap();
        let (mut store, _) = Store::open(&geni, &context, None)?;
        store.book.turns = (0..65)
            .map(|n| Entry {
                id: n.to_string(),
                at: n,
                question: "What changed?".into(),
                answer: "Short report.".into(),
                model: None,
            })
            .collect();
        store.save()?;
        let saved = open(&geni, &context)?.turns.unwrap();
        assert_eq!(saved.len(), TURN_LIMIT);
        assert_eq!(saved.first().unwrap().at, 65 - TURN_LIMIT as u64);
        for turn in &mut store.book.turns {
            turn.answer = "\"".repeat(16_000);
        }
        store.save()?;
        let view = open(&geni, &context)?;
        assert!(serde_json::to_vec(&view)?.len() < 160_000);
        let rows = view.turns.unwrap();
        assert_eq!(rows.last().unwrap().at, 64);
        assert!(rows.len() < TURN_LIMIT && rows.iter().all(|row| row.answer.len() == 16_000));
        assert!(view.earlier);
        Ok(())
    })();
    result.and(vault.remove_test_key())
}

// Simulate the timestamps of previously delivered turns. No test clock
// or fixture options are exposed in the production host.
#[test]
fn repeated_reports_require_actual_history_two_days_and_a_new_review() -> Result<()> {
    use togle_session::{
        memory::Command as Memory,
        skills::{SkillCommand, SkillResult},
    };
    let temp = tempfile::tempdir()?;
    profile(temp.path(), "team")?;
    let vault = Vault::new(temp.path())?;
    let result = (|| -> Result<()> {
        let geni = Geni::new(temp.path().into());
        let context = geni.use_profile("team".into())?.context.unwrap();
        let ask = |question: &str, days: u64| -> Result<()> {
            let mut request =
                Pending::prepare(&geni, &context, &open(&geni, &context)?.at, question, None)?.0;
            request.started -= days * 86_400_000;
            assert!(
                request
                    .record(&geni, "A report from the fixture.")?
                    .is_some()
            );
            Ok(())
        };
        let memory = |command| geni.memory(&context, command);
        let review = |at: &str, id: &str| Memory::ReviewSkill {
            at: at.into(),
            id: id.into(),
        };
        ask("List open decisions for ‘Pricing’", 4)?;
        ask("List open decisions for ‘Pricing’", 4)?;
        assert!(memory(Memory::Open)?.habits.is_empty());
        ask("List open decisions for ‘Mobile’", 4)?;
        let repeated = memory(Memory::Open)?;
        assert_eq!(repeated.habits.len(), 1);
        assert!(repeated.reviewable.is_empty(), "one day is too soon");
        let id = repeated.habits[0].id.clone();
        assert!(memory(review(&repeated.at, &id)).is_err());
        ask("List open decisions for 'Finance'", 1)?;
        let offered = memory(Memory::Open)?;
        assert_eq!(offered.reviewable, vec![id.clone()]);
        assert!(offered.suggestion.is_none());
        assert_eq!(offered.habits[0].count, 4);
        assert!(!offered.habits[0].detail.contains("Finance"));
        assert!(
            geni.memory_for(&context, Memory::Open, false)?
                .habits
                .is_empty()
        );
        assert!(
            geni.memory_for(&context, review(&offered.at, &id), false)
                .is_err()
        );
        let muted = memory(Memory::Mute {
            at: offered.at.clone(),
            id: id.clone(),
            muted: true,
        })?;
        assert!(muted.reviewable.is_empty());
        assert!(memory(review(&offered.at, &id)).is_err());
        assert!(memory(review(&muted.at, &id)).is_err());
        ask("List open decisions for 'Support'", 0)?;
        let available = memory(Memory::Mute {
            at: muted.at,
            id: id.clone(),
            muted: false,
        })?;
        assert_eq!(available.habits[0].count, 4);
        let off = memory(Memory::Learn {
            at: available.at,
            enabled: false,
        })?;
        ask("List open decisions for 'Design'", 0)?;
        assert!(memory(review(&off.at, &id)).is_err());
        let on = memory(Memory::Learn {
            at: off.at,
            enabled: true,
        })?;
        let draft = memory(review(&on.at, &id))?.suggestion.unwrap();
        assert_eq!(draft.instructions, "List open decisions for {input}");
        assert_eq!(draft.name, "List open decisions");
        assert_eq!(draft.key, "list-open-decisions");
        assert!(
            matches!(geni.skills(SkillCommand::List)?,SkillResult::Catalog{skills} if skills.is_empty())
        );
        let owner = storage::owners(temp.path(), Kind::Memory).pop_first();
        let saved = storage::Record::new(temp.path(), Kind::Memory, &owner.unwrap());
        let stored = storage::words(&saved);
        for word in [
            "List open decisions",
            "Pricing",
            "Mobile",
            "Finance",
            "fixture",
        ] {
            assert!(!stored.contains(word));
        }
        let SkillResult::Catalog { skills } = geni.skills(SkillCommand::Save {
            skill: draft,
            at: None,
        })?
        else {
            unreachable!()
        };
        assert!(memory(Memory::Open)?.reviewable.is_empty());
        assert!(memory(review(&on.at, &id)).is_err());
        geni.skills(SkillCommand::Delete {
            at: skills[0].at.clone(),
        })?;
        let again = memory(Memory::Open)?;
        assert_eq!(again.reviewable.len(), 1);
        geni.history(
            &context,
            Command::Clear {
                at: open(&geni, &context)?.at,
            },
        )?;
        assert!(memory(Memory::Open)?.habits.is_empty());
        assert!(memory(review(&again.at, &id)).is_err());
        assert!(!storage::words(&saved).contains("fingerprint"));
        Ok(())
    })();
    result.and(vault.remove_test_key())
}

#[test]
fn a_correction_belongs_to_one_successful_shortcut_answer_and_version() -> Result<()> {
    use super::super::{AskMode, memory};
    use togle_session::{
        GeniChatMessage,
        memory::Command as Memory,
        skills::{SkillCommand, SkillDraft, SkillResult, SkillRevision},
    };
    let temp = tempfile::tempdir()?;
    profile(temp.path(), "work")?;
    let vault = Vault::new(temp.path())?;
    let result = (|| -> Result<()> {
        let geni = Geni::new(temp.path().into());
        let active = geni.use_profile("work".into())?;
        let context = active.context.clone().unwrap();
        let edit = |at| -> Result<SkillRevision> {
            let SkillResult::Catalog { skills } = geni.skills(SkillCommand::Save {
                at,
                skill: SkillDraft {
                    name: "Report".into(),
                    key: "report".into(),
                    instructions: "Private report for {input}".into(),
                },
            })?
            else {
                unreachable!()
            };
            Ok(skills[0].at.clone())
        };
        let run = |question: &str, skill: Option<&SkillRevision>, age: u64| -> Result<String> {
            let mut pending =
                Pending::prepare(&geni, &context, &open(&geni, &context)?.at, question, None)?.0;
            pending.started -= age;
            let mut messages = [GeniChatMessage {
                user: true,
                text: question.into(),
            }];
            let mode = if let Some(revision) = skill {
                geni.expand_skill(revision, &mut messages)?;
                AskMode::Skill
            } else {
                AskMode::Desktop
            };
            let observation = memory::prepare(
                temp.path(),
                &active,
                mode,
                &mut messages,
                memory::Source {
                    skill,
                    pending: Some(&pending),
                },
            )?;
            assert!(pending.record(&geni, "Delivered.")?.is_some());
            if let Some(signal) = observation {
                signal.record(&geni)?;
            }
            Ok(messages[0].text.clone())
        };
        let summary = || geni.memory(&context, Memory::Open);
        let first = edit(None)?;
        run("/report original", Some(&first), 0)?;
        run("Use bullet points", None, 0)?;
        run("Use bullets", None, 0)?;
        let view = summary()?;
        assert_eq!(view.habits.len(), 2);
        assert!(
            view.habits
                .iter()
                .all(|item| item.title.starts_with("/report") && item.count == 1)
        );
        assert_eq!(
            run("/report second", Some(&first), 0)?,
            "Private report for second"
        );
        run("Use bullets", None, 0)?;
        assert_eq!(
            run("An ordinary question", None, 0)?,
            "An ordinary question"
        );
        let adapted = run("/report third", Some(&first), 0)?;
        assert!(
            adapted.contains("Use bullet points for summaries.")
                && adapted.ends_with("Private report for third")
        );
        let stored = open(&geni, &context)?.turns.unwrap();
        assert_eq!(stored.last().unwrap().question, "/report third");
        assert!(
            stored
                .iter()
                .all(|t| !t.question.contains("Private report"))
        );
        run("Use paragraphs", None, 0)?;
        assert_eq!(
            run("/report late", Some(&first), 600_001)?,
            "Private report for late"
        );
        run("Shorter", None, 0)?;
        assert!(!summary()?.habits.iter().any(|h| h.title.contains("length")));
        let second = edit(Some(first))?;
        assert!(summary()?.habits.is_empty());
        run("Shorter", None, 0)?;
        assert!(summary()?.habits.is_empty());
        assert_eq!(
            run("/report after-edit", Some(&second), 0)?,
            "Private report for after-edit"
        );
        Ok(())
    })();
    result.and(vault.remove_test_key())
}

fn turn(n: u64) -> Entry {
    Entry {
        id: format!("{n:032x}"),
        at: 1_700_000_000_000 + n,
        question: format!("PRIVATE question {n}"),
        answer: "PRIVATE answer. ".repeat(40),
        model: None,
    }
}

/// Every turn, one page after the other.
fn all(geni: &Geni, context: &str) -> Result<Vec<Entry>> {
    let mut view = open(geni, context)?;
    let mut turns = view.turns.take().unwrap();
    while view.earlier {
        let before = turns[0].id.clone();
        view = geni.history(context, Command::Earlier { before })?;
        assert!(serde_json::to_vec(&view)?.len() < 160_000);
        let mut page = view.turns.take().unwrap();
        assert!(!page.is_empty());
        page.append(&mut turns);
        turns = page;
    }
    Ok(turns)
}

#[test]
fn a_conversation_of_thousands_of_turns_stays_complete_and_quick() -> Result<()> {
    let temp = tempfile::tempdir()?;
    profile(temp.path(), "work")?;
    let vault = Vault::new(temp.path())?;
    let result = (|| -> Result<()> {
        let geni = Geni::new(temp.path().into());
        let context = geni.use_profile("work".into())?.context.unwrap();
        let (mut store, _) = Store::open(&geni, &context, None)?;
        store.book.turns = (0..5_000).map(turn).collect();
        store.save()?;
        let started = std::time::Instant::now();
        let ask = |question: &str| -> Result<Vec<GeniChatMessage>> {
            let at = open(&geni, &context)?.at;
            let (request, prompt) = Pending::prepare(&geni, &context, &at, question, None)?;
            assert!(request.record(&geni, "One more.")?.is_some());
            Ok(prompt)
        };
        // The model reads the last ones only.
        assert_eq!(ask("What now?")?.len(), 13);
        eprintln!("one question after 5,000 turns: {:?}", started.elapsed());
        let started = std::time::Instant::now();
        let turns = all(&geni, &context)?;
        eprintln!("all turns in pages: {:?}", started.elapsed());
        assert_eq!(turns.len(), 5_001);
        assert!(
            turns
                .iter()
                .take(5_000)
                .enumerate()
                .all(|(n, row)| row.id == turn(n as u64).id)
        );
        for entry in fs::read_dir(temp.path())?.flatten() {
            if entry.file_type()?.is_file() {
                let bytes = fs::read(entry.path())?;
                assert!(!String::from_utf8_lossy(&bytes).contains("PRIVATE"));
            }
        }
        // An unknown turn is no place to go on from.
        let before = "f".repeat(32);
        assert!(geni.history(&context, Command::Earlier { before }).is_err());
        let at = open(&geni, &context)?.at;
        geni.history(&context, Command::Clear { at })?;
        assert!(all(&geni, &context)?.is_empty());
        assert!(!open(&geni, &context)?.earlier);
        ask("A new start")?;
        assert_eq!(all(&geni, &context)?.len(), 1);
        Ok(())
    })();
    result.and(vault.remove_test_key())
}
