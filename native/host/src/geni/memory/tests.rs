use super::*;

fn fixture() -> Result<(tempfile::TempDir, Geni, String)> {
    let temp = tempfile::tempdir()?;
    let geni = Geni::new(temp.path().into());
    for id in ["provider-one", "provider-two"] {
        let home = temp.path().join("codex").join(id);
        std::fs::create_dir_all(&home)?;
        std::fs::write(
            home.join("togle-profile.json"),
            serde_json::to_vec(&serde_json::json!({"provider":"codex","id":id,"name":id}))?,
        )?;
    }
    let context = geni.use_profile("provider-one".into())?.context.unwrap();
    Ok((temp, geni, context))
}

fn add(geni: &Geni, context: &str, view: &View, area: Area, text: &str) -> Result<View> {
    geni.memory(
        context,
        Command::Preference {
            at: view.at.clone(),
            id: None,
            area,
            text: text.into(),
        },
    )
}

fn question(geni: &Geni, mode: AskMode, value: &str) -> Result<(String, Option<Observation>)> {
    let mut items = [GeniChatMessage {
        user: true,
        text: value.into(),
    }];
    let observation = prepare(
        &geni.root,
        &geni.connection()?,
        mode,
        &mut items,
        Source::default(),
    )?;
    Ok((items[0].text.clone(), observation))
}

#[test]
fn changes_are_account_bound_and_never_overwrite_another_editor() -> Result<()> {
    let (_temp, geni, first) = fixture()?;
    let empty = geni.memory(&first, Command::Open)?;
    let created = add(
        &geni,
        &first,
        &empty,
        Area::All,
        "  Prioritize milestones.   ",
    )?;
    assert!(!format!("{created:?}").contains("milestones"));
    assert!(add(&geni, &first, &empty, Area::Agents, "Stale").is_err());
    assert!(
        add(
            &geni,
            &first,
            &created,
            Area::All,
            "Prioritize   MILESTONES."
        )
        .is_err()
    );
    let id = created.notes[0].id.clone();
    let second = geni.use_profile("provider-two".into())?.context.unwrap();
    assert!(geni.memory(&first, Command::Open).is_err());
    assert!(geni.memory(&second, Command::Open)?.notes.is_empty());
    assert!(
        geni.memory(
            &second,
            Command::Reset {
                at: created.at.clone()
            }
        )
        .is_err()
    );
    let current = geni.use_profile("provider-one".into())?.context.unwrap();
    let view = geni.memory(&current, Command::Open)?;
    assert_ne!(view.at, created.at);
    assert_eq!(view.notes[0].text, "Prioritize milestones.");
    assert!(
        geni.memory(
            &current,
            Command::Forget {
                at: created.at,
                id: id.clone()
            }
        )
        .is_err()
    );
    let view = geni.memory(
        &current,
        Command::Preference {
            at: view.at,
            id: Some(id.clone()),
            area: Area::Meeting,
            text: "Look for dates".into(),
        },
    )?;
    assert_eq!(view.notes.len(), 1);
    assert!(
        geni.memory(&current, Command::Forget { at: view.at, id })?
            .notes
            .is_empty()
    );
    Ok(())
}

#[test]
fn no_private_notes_and_exact_limits() -> Result<()> {
    let (_temp, geni, context) = fixture()?;
    let mut view = geni.memory(&context, Command::Open)?;
    for text in [
        " \t ",
        "sys\0tem",
        "https://example.com",
        "test@example.org",
        "my Password",
        "use the Api-key",
        "sk-123456789012",
        "Bearer aabbccddeeff00112233",
        &"💙".repeat(121),
    ] {
        assert!(add(&geni, &context, &view, Area::All, text).is_err());
    }
    view = add(&geni, &context, &view, Area::All, &"💙".repeat(120))?;
    for i in 1..MAX_NOTES {
        view = add(&geni, &context, &view, Area::All, &format!("Note {i}"))?;
    }
    assert!(add(&geni, &context, &view, Area::Meeting, "Other").is_err());
    assert_eq!(geni.memory(&context, Command::Open)?.notes.len(), MAX_NOTES);
    Ok(())
}

#[test]
fn five_relevant_hints_are_advisory_and_private_to_their_area() -> Result<()> {
    let (_temp, geni, context) = fixture()?;
    let mut view = geni.memory(&context, Command::Open)?;
    view = add(&geni, &context, &view, Area::All, "Review résumé first.")?;
    view = add(
        &geni,
        &context,
        &view,
        Area::Meeting,
        "Mention call duration.",
    )?;
    for n in 0..6 {
        view = add(
            &geni,
            &context,
            &view,
            Area::Agents,
            &format!("Agent rule {n}"),
        )?;
    }
    let request = "My RÉSUMÉ résumé";
    let result = question(&geni, AskMode::Desktop, request)?.0;
    assert!(result.contains("[\"Review résumé first.\",\"Agent rule 5\",\"Agent rule 4\",\"Agent rule 3\",\"Agent rule 2\"]"));
    assert!(result.ends_with(request));
    assert!(!result.contains("duration"));
    let meeting = question(&geni, AskMode::Meeting, request)?.0;
    assert!(meeting.contains("duration") && !meeting.contains("Agent rule"));
    for mode in [AskMode::Skill, AskMode::Goal] {
        assert_eq!(question(&geni, mode, request)?.0, request);
    }
    let paused = geni.memory(
        &context,
        Command::Learn {
            at: view.at,
            enabled: false,
        },
    )?;
    assert_eq!(question(&geni, AskMode::Desktop, request)?.0, request);
    assert!(question(&geni, AskMode::Meeting, "Shorter")?.1.is_none());
    let reset = geni.memory(&context, Command::Reset { at: paused.at })?;
    assert!(!reset.enabled && reset.notes.is_empty());
    Ok(())
}

#[test]
fn only_delivered_explicit_corrections_count_and_a_contrary_choice_suspends_the_hint() -> Result<()>
{
    let (root, geni, context) = fixture()?;
    let mode = AskMode::Desktop;
    let hint = || question(&geni, mode, "What next?").unwrap().0;
    for ordinary in [
        "Quoted user wants shorter",
        "Use bullet points for this report",
        "my name",
        "/brief",
    ] {
        assert!(question(&geni, mode, ordinary)?.1.is_none());
    }
    let first = question(&geni, mode, "Please, keep this brief.")?
        .1
        .unwrap();
    let second = question(&geni, mode, "Would you please make it more concise?")?
        .1
        .unwrap();
    assert!(geni.memory(&context, Command::Open)?.habits.is_empty());
    first.record(&geni)?;
    assert_eq!(hint(), "What next?");
    second.record(&geni)?;
    assert!(hint().contains("Use brief answers."));
    assert_eq!(
        question(&geni, AskMode::Meeting, "What next?")?.0,
        "What next?"
    );
    let view = geni.memory(&context, Command::Open)?;
    let id = view.habits[0].id.clone();
    let ignored = geni.memory(
        &context,
        Command::Mute {
            at: view.at,
            id: id.clone(),
            muted: true,
        },
    )?;
    assert_eq!(hint(), "What next?");
    let contrary = || {
        question(&geni, mode, "Explain this in more detail, please.")
            .unwrap()
            .1
            .unwrap()
    };
    contrary().record(&geni)?;
    let unmuted = geni.memory(
        &context,
        Command::Mute {
            at: ignored.at,
            id: id.clone(),
            muted: false,
        },
    )?;
    assert_eq!(unmuted.habits[0].count, 2);
    assert!(hint().contains("Use brief answers."));
    contrary().record(&geni)?;
    assert_eq!(hint(), "What next?");
    let delayed = contrary();
    let view = geni.memory(&context, Command::Open)?;
    let forgotten = geni.memory(&context, Command::Forget { at: view.at, id })?;
    delayed.record(&geni)?;
    assert_eq!(geni.memory(&context, Command::Open)?.at, forgotten.at);
    let active = geni.connection()?;
    let path = Store::open(root.path(), &active)?.path;
    let text = std::fs::read_to_string(path)?;
    assert!(!text.contains("Explain") && !text.contains("What next"));
    Ok(())
}

#[test]
fn pause_reset_and_profile_changes_drop_old_samples_and_expired_rows_are_purged() -> Result<()> {
    let (root, geni, context) = fixture()?;
    let signal = || {
        question(&geni, AskMode::Meeting, "Use bullet points.")
            .unwrap()
            .1
            .unwrap()
    };
    let old = signal();
    let open = geni.memory(&context, Command::Open)?;
    let paused = geni.memory(
        &context,
        Command::Learn {
            at: open.at,
            enabled: false,
        },
    )?;
    let enabled = geni.memory(
        &context,
        Command::Learn {
            at: paused.at,
            enabled: true,
        },
    )?;
    old.record(&geni)?;
    let dropped = signal();
    let reset = geni.memory(&context, Command::Reset { at: enabled.at })?;
    dropped.record(&geni)?;
    assert_eq!(geni.memory(&context, Command::Open)?.at, reset.at);
    let mut expired = signal();
    expired.at = now() - learning::WINDOW;
    expired.record(&geni)?;
    assert!(geni.memory(&context, Command::Open)?.habits.is_empty());
    let stored = Store::open(root.path(), &geni.connection()?)?;
    assert!(!std::fs::read_to_string(stored.path)?.contains("bullets"));
    let switched = signal();
    let other = geni.use_profile("provider-two".into())?.context.unwrap();
    switched.record(&geni)?;
    assert!(geni.memory(&other, Command::Open)?.habits.is_empty());
    Ok(())
}

#[test]
fn an_inactive_accounts_expired_samples_are_retired_without_losing_its_notes() -> Result<()> {
    let (root, mut geni, context) = fixture()?;
    let view = geni.memory(&context, Command::Open)?;
    add(&geni, &context, &view, Area::All, "Start with blockers")?;
    let path = Store::open(root.path(), &geni.connection()?)?.path;
    let mut expired = question(&geni, AskMode::Desktop, "Shorter")?.1.unwrap();
    expired.at = now() - learning::WINDOW;
    expired.record(&geni)?;
    assert!(std::fs::read_to_string(&path)?.contains("short"));
    geni.use_profile("provider-two".into())?;
    let outside = path.with_file_name("unrelated.json");
    std::fs::copy(&path, &outside)?;
    for _ in 0..4 {
        geni.expire_habits();
    }
    let stored: Book = serde_json::from_slice(&std::fs::read(&path)?)?;
    assert!(stored.rows.is_empty());
    assert_eq!(stored.notes[0].text, "Start with blockers");
    assert!(std::fs::read_to_string(outside)?.contains("short"));
    Ok(())
}

#[test]
fn shortcut_ranking_tracks_delivered_uses_on_one_profile_and_never_its_input() -> Result<()> {
    use togle_session::skills::{SkillCommand, SkillDraft, SkillResult, SkillSummary};
    let (temp, geni, context) = fixture()?;
    let list = |command| -> Result<Vec<SkillSummary>> {
        let SkillResult::Catalog { skills } = geni.skills(command)? else {
            unreachable!()
        };
        Ok(skills)
    };
    let mut library = vec![];
    for index in 1..=4 {
        library = list(SkillCommand::Save {
            at: None,
            skill: SkillDraft {
                key: format!("custom-{index}"),
                name: format!("Only {index}"),
                instructions: "Private {input}".into(),
            },
        })?;
    }
    let use_skill = |skill: &SkillSummary| -> Result<Observation> {
        let mut items = [GeniChatMessage {
            user: true,
            text: format!("/{} TEST-INPUT", skill.key),
        }];
        geni.expand_skill(&skill.at, &mut items)?;
        prepare(
            &geni.root,
            &geni.connection()?,
            AskMode::Skill,
            &mut items,
            Source {
                skill: Some(&skill.at),
                pending: None,
            },
        )?
        .context("usage")
    };
    let ranks = || -> Result<Vec<Option<u8>>> {
        Ok(list(SkillCommand::List)?
            .into_iter()
            .map(|s| s.favorite_rank)
            .collect())
    };
    let baseline = now() - 1_000;
    for (index, skill) in library.iter().enumerate() {
        let mut first = use_skill(skill)?;
        first.at = baseline + index as u64 * 10;
        first.record(&geni)?;
        first.record(&geni)?;
        drop(use_skill(skill)?);
        assert!(ranks()?[index].is_none());
        let mut next = use_skill(skill)?;
        next.at = first.at + 1;
        next.record(&geni)?;
    }
    assert_eq!(ranks()?, vec![None, Some(3), Some(2), Some(1)]);
    let view = geni.memory(&context, Command::Open)?;
    assert_eq!(view.habits.len(), 4);
    let current = &view.habits[0];
    assert_eq!(current.title, format!("/{}", library[3].key));
    assert_eq!(current.count, 2);
    let muted = geni.memory(
        &context,
        Command::Mute {
            at: view.at,
            id: current.id.clone(),
            muted: true,
        },
    )?;
    assert_eq!(ranks()?, vec![Some(3), Some(2), Some(1), None]);
    let delayed = use_skill(&library[1])?;
    let paused = geni.memory(
        &context,
        Command::Learn {
            at: muted.at,
            enabled: false,
        },
    )?;
    assert_eq!(ranks()?, vec![None; 4]);
    let on = geni.memory(
        &context,
        Command::Learn {
            at: paused.at,
            enabled: true,
        },
    )?;
    delayed.record(&geni)?;
    assert_eq!(geni.memory(&context, Command::Open)?.at, on.at);
    let path = Store::open(temp.path(), &geni.connection()?)?.path;
    let json = std::fs::read_to_string(path)?;
    for text in ["TEST-INPUT", "Private", "custom-", "Only "] {
        assert!(!json.contains(text));
    }
    let stale = use_skill(&library[2])?;
    geni.skills(SkillCommand::Delete {
        at: library[2].at.clone(),
    })?;
    stale.record(&geni)?;
    assert_eq!(geni.memory(&context, Command::Open)?.habits.len(), 3);
    let other = geni.use_profile("provider-two".into())?.context.unwrap();
    assert_eq!(ranks()?, vec![None; 3]);
    assert!(geni.memory(&other, Command::Open)?.habits.is_empty());
    Ok(())
}
