//! Earlier versions kept these records as plain files. A Dev window can still start such a host after this version has
//! sealed them. It finds nothing, starts again and writes plain files once more.
use super::*;
use crate::{
    geni::{Geni, account::account, goals, models},
    vault::Refused,
};
use serde_json::{Value, json};
use std::fs;
use togle_session::{
    assistant::Rename,
    checks::Frequency,
    memory::{Area, Command, MAX_NOTES},
    skills::{SKILL_LIMIT, SkillCommand, SkillDraft, SkillResult},
};

const KINDS: [Kind; 6] = [
    Kind::Name,
    Kind::Model,
    Kind::Memory,
    Kind::Skills,
    Kind::Goal,
    Kind::Checks,
];

struct Computer {
    root: tempfile::TempDir,
    owner: String,
}

impl Computer {
    fn new() -> Result<Self> {
        let root = tempfile::tempdir()?;
        let home = root.path().join("codex").join("work");
        fs::create_dir_all(&home)?;
        let profile = json!({"provider": "codex", "id": "work", "name": "Work"});
        fs::write(home.join("togle-profile.json"), profile.to_string())?;
        let geni = Geni::new(root.path().into());
        let owner = account(root.path(), &geni.use_profile("work".into())?)?;
        Ok(Self { root, owner })
    }

    fn record(&self, kind: Kind) -> Record {
        let owner = if kind == Kind::Skills {
            ""
        } else {
            &self.owner
        };
        Record::new(self.root.path(), kind, owner)
    }

    /// Writes a file the way an earlier version did.
    fn plain(&self, kind: Kind, text: &str) {
        let path = self.record(kind).plain_path().unwrap();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    /// Everything that this version saved, as an earlier version would have left it.
    fn undo_sealing(&self) {
        for kind in KINDS {
            let record = self.record(kind);
            self.plain(kind, &words(&record));
            fs::remove_file(record.path()).unwrap();
        }
    }

    fn plain_files(&self) -> Vec<PathBuf> {
        let paths = KINDS.map(|kind| self.record(kind).plain_path().unwrap());
        paths.into_iter().filter(|path| path.exists()).collect()
    }

    fn goal(&self) -> Value {
        serde_json::from_str(&words(&self.record(Kind::Goal))).unwrap()
    }

    fn geni(&self) -> Geni {
        Geni::new(self.root.path().into())
    }

    /// The name and the bytes of every file whose name ends like this.
    fn files(&self, end: &str) -> BTreeMap<PathBuf, Vec<u8>> {
        let mut files = BTreeMap::new();
        let mut folders = vec![self.root.path().to_owned()];
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(folder).unwrap().flatten() {
                let path = entry.path();
                let name = entry.file_name().into_string().unwrap();
                let ours = name.starts_with("geni-") || path.parent() != Some(self.root.path());
                if path.is_dir() && ours {
                    folders.push(path);
                } else if ours && name.ends_with(end) && name != "geni-connection.json" {
                    files.insert(path.clone(), fs::read(path).unwrap());
                }
            }
        }
        files
    }

    /// Everything a person can save, and how it looks to them.
    fn fill(&self) -> Result<(Value, Value)> {
        let geni = self.geni();
        let connection = geni.connection()?;
        let context = connection.context.clone().unwrap();
        let at = connection.assistant.clone().unwrap().at;
        let name = "Nora".into();
        geni.rename_assistant(&context, Rename { at, name }, false)?;
        models::set(self.root.path(), &connection, Some("gpt-5".into()))?;
        let at = geni.memory(&context, Command::Open)?.at;
        geni.memory(
            &context,
            Command::Preference {
                at,
                id: None,
                area: Area::All,
                text: "Prefer short answers".into(),
            },
        )?;
        geni.skills(SkillCommand::Save {
            at: None,
            skill: skill("report", "List the open risks"),
        })?;
        let mut checks = geni.check_store()?;
        checks.schedule(Frequency::Daily, 100);
        checks.save("", true)?;
        let goal = json!({"format": 1, "version": "one", "title": "Ship the release", "links": [
            {"session": 7, "key": "b".repeat(64), "folder": self.root.path()}]});
        self.record(Kind::Goal).write(&goal)?;
        let look = json!({
            "name": "Nora", "model": "gpt-5", "notes": ["Prefer short answers"],
            "skills": [["report", "List the open risks"]], "checks": "daily",
        });
        assert_eq!(seen(&geni)?, look);
        Ok((goal, look))
    }
}

/// The host's clock has gone round until nothing is left to take over.
fn settle(geni: &mut Geni) {
    for _ in 0..20 {
        geni.seal_older_files();
    }
}

fn skill(key: &str, instructions: &str) -> SkillDraft {
    SkillDraft {
        key: key.into(),
        name: key.into(),
        instructions: instructions.into(),
    }
}

/// What the person sees: the name, the model, the preferences, the skills and how often checks run.
fn seen(geni: &Geni) -> Result<Value> {
    let connection = geni.connection()?;
    let context = connection.context.clone().unwrap();
    let mut notes: Vec<_> = geni
        .memory(&context, Command::Open)?
        .notes
        .into_iter()
        .map(|note| note.text)
        .collect();
    notes.sort();
    let SkillResult::Catalog { mut skills } = geni.skills(SkillCommand::List)? else {
        anyhow::bail!("No catalog")
    };
    skills.sort_by(|a, b| a.key.cmp(&b.key));
    let skills: Vec<_> = skills
        .into_iter()
        .map(|skill| (skill.key, skill.summary))
        .collect();
    Ok(json!({
        "name": connection.assistant.unwrap().name,
        "model": connection.chat_model.unwrap().id,
        "notes": notes,
        "skills": skills,
        "checks": geni.check_store()?.plan.frequency,
    }))
}

#[test]
fn an_older_version_that_ran_once_more_loses_nothing() -> Result<()> {
    let computer = Computer::new()?;
    let (goal, first) = computer.fill()?;

    // This version starts for the first time on the files of an earlier one.
    computer.undo_sealing();
    assert_eq!(computer.plain_files().len(), KINDS.len());
    let geni = Geni::new(computer.root.path().into());
    assert_eq!(seen(&geni)?, first);
    goals::reopen(&geni)?;
    assert_eq!(computer.plain_files(), Vec::<PathBuf>::new());
    assert_eq!(computer.goal(), goal);

    // The update is rolled back. The earlier version still knows which account Geni uses.
    #[derive(serde::Deserialize)]
    struct Earlier {
        profile: Option<String>,
        context: String,
    }
    let selection = fs::read(computer.root.path().join("geni-connection.json"))?;
    let selection: Earlier = serde_json::from_slice(&selection)?;
    assert_eq!(selection.profile.as_deref(), Some("work"));
    assert_eq!(Some(selection.context), geni.connection()?.context);
    let sealed = computer.files(".sealed");
    assert_eq!(sealed.len(), KINDS.len());

    // It finds no files of its own and leaves the sealed ones alone. It starts its hourly checks by itself.
    let id = |letter: &str| letter.repeat(32);
    let entry =
        |id: String, skill: SkillDraft| json!({"at": {"id": id, "version": 1}, "skill": skill});
    computer.plain(
        Kind::Name,
        &json!({"version": id("c"), "name": "Mira"}).to_string(),
    );
    computer.plain(
        Kind::Memory,
        &json!({"generation": id("d"), "enabled": true, "rows": [], "notes": [
            {"id": id("e"), "area": "all", "text": "Use lists"},
            {"id": id("f"), "area": "all", "text": "prefer  short ANSWERS"}]})
        .to_string(),
    );
    computer.plain(
        Kind::Skills,
        &json!({"format": 1, "entries": [
            entry(id("a"), skill("report", "List what is done")),
            entry(id("b"), skill("standup", "Three lines per person"))]})
        .to_string(),
    );
    computer.plain(
        Kind::Checks,
        &json!({"format": 1, "version": "two", "frequency": "hourly", "next": 200, "queue": null, "note": ""})
            .to_string(),
    );

    assert_eq!(computer.files(".sealed"), sealed);

    // Every later start of this version shows both.
    let both = json!({
        "name": "Mira", "model": "gpt-5", "notes": ["Prefer short answers", "Use lists"],
        "skills": [["report", "List the open risks"], ["report-2", "List what is done"],
            ["standup", "Three lines per person"]],
        "checks": "daily",
    });
    for _ in 0..2 {
        let geni = Geni::new(computer.root.path().into());
        assert_eq!(seen(&geni)?, both);
        goals::reopen(&geni)?;
        assert_eq!(computer.plain_files(), Vec::<PathBuf>::new());
        assert_eq!(computer.goal(), goal);
    }

    // A goal set there replaces this one, as it would here.
    let later = json!({"format": 1, "version": "three", "title": "Plan the launch", "links": goal["links"]});
    computer.plain(Kind::Goal, &later.to_string());
    goals::reopen(&Geni::new(computer.root.path().into()))?;
    assert_eq!(computer.goal(), later);
    assert_eq!(computer.plain_files(), Vec::<PathBuf>::new());
    Ok(())
}

#[test]
fn a_full_key_store_leaves_every_plain_file_and_says_so() -> Result<()> {
    let computer = Computer::new()?;
    let (goal, look) = computer.fill()?;
    computer.undo_sealing();
    // An account that nobody uses now has files too.
    let owner = "9".repeat(64);
    let other = Record::new(computer.root.path(), Kind::Goal, &owner);
    let folder = computer.root.path();
    let unused = json!({"format": 1, "version": "x", "title": "Move the office", "links": [
        {"session": 8, "key": "c".repeat(64), "folder": folder}]});
    fs::write(other.plain_path().unwrap(), unused.to_string())?;
    let plain = computer.files(".json");
    assert_eq!(plain.len(), KINDS.len() + 1);

    forget_key(folder)?;
    refuse(folder, Some(Refused::NewKeys))?;
    let mut geni = computer.geni();
    settle(&mut geni);
    assert_eq!(seen(&geni)?, look);
    goals::reopen(&geni)?;
    assert_eq!(computer.files(".json"), plain);
    assert!(computer.files(".sealed").is_empty());
    let notice = geni
        .storage_notice()
        .expect("Geni says what it could not do");
    for kind in KINDS {
        assert!(notice.contains(kind.shape().words), "{notice}");
    }
    assert!(notice.contains("changes can’t be saved"), "{notice}");
    for private in [
        "Nora",
        "short answers",
        "release",
        "office",
        &computer.owner,
    ] {
        assert!(!notice.contains(private), "{notice}");
    }

    // A change is refused in so many words. It never writes over the old file.
    let connection = geni.connection()?;
    let context = connection.context.clone().unwrap();
    let rename = Rename {
        at: connection.assistant.unwrap().at,
        name: "Mira".into(),
    };
    let refused = geni.rename_assistant(&context, rename, false);
    assert_eq!(refused.unwrap_err().to_string(), LOCKED);
    let save = SkillCommand::Save {
        at: None,
        skill: skill("standup", "Three lines per person"),
    };
    assert_eq!(geni.skills(save).unwrap_err().to_string(), LOCKED);
    assert_eq!(computer.files(".json"), plain);

    // With room for the key the next start takes over all of them.
    refuse(folder, None)?;
    let mut geni = computer.geni();
    settle(&mut geni);
    assert!(computer.files(".json").is_empty());
    assert_eq!(computer.files(".sealed").len(), KINDS.len() + 1);
    assert_eq!(geni.storage_notice(), None);
    assert_eq!(seen(&geni)?, look);
    assert_eq!(computer.goal(), goal);
    assert_eq!(serde_json::from_str::<Value>(&words(&other))?, unused);
    Ok(())
}

#[test]
fn a_locked_key_store_changes_nothing_until_it_opens() -> Result<()> {
    let computer = Computer::new()?;
    let (goal, look) = computer.fill()?;
    // A plain file from an earlier version that ran once more waits beside the sealed ones.
    let later = json!({"version": "c".repeat(32), "name": "Mira"}).to_string();
    computer.plain(Kind::Name, &later);
    let sealed = computer.files(".sealed");
    let plain = computer.files(".json");

    refuse(computer.root.path(), Some(Refused::AllKeys))?;
    let mut geni = computer.geni();
    settle(&mut geni);
    assert_eq!(geni.connection().unwrap_err().to_string(), LOCKED);
    let refused = geni.skills(SkillCommand::List).unwrap_err().to_string();
    assert_eq!(refused, LOCKED);
    assert_eq!(computer.files(".sealed"), sealed);
    assert_eq!(computer.files(".json"), plain);

    refuse(computer.root.path(), None)?;
    let mut geni = computer.geni();
    settle(&mut geni);
    let mut joined = look;
    joined["name"] = "Mira".into();
    assert_eq!(seen(&geni)?, joined);
    assert_eq!(computer.goal(), goal);
    assert!(computer.files(".json").is_empty());
    Ok(())
}

#[test]
fn a_damaged_plain_file_stays_and_the_settings_name_it() -> Result<()> {
    let computer = Computer::new()?;
    computer.plain(Kind::Skills, "not a library");
    let mut geni = computer.geni();
    settle(&mut geni);
    assert!(geni.skills(SkillCommand::List).is_err());
    assert_eq!(computer.plain_files().len(), 1);
    let notice = geni.storage_notice().unwrap();
    assert!(notice.contains("Couldn’t read an older file with the skill library"));
    Ok(())
}

#[test]
fn without_room_for_both_neither_file_changes_until_there_is_room() -> Result<()> {
    let computer = Computer::new()?;
    let geni = computer.geni();
    let context = geni.connection()?.context.unwrap();
    for number in 0..MAX_NOTES {
        let at = geni.memory(&context, Command::Open)?.at;
        let text = format!("Preference {number}");
        geni.memory(
            &context,
            Command::Preference {
                at,
                id: None,
                area: Area::All,
                text,
            },
        )?;
    }
    for number in 0..SKILL_LIMIT {
        geni.skills(SkillCommand::Save {
            at: None,
            skill: skill(&format!("skill-{number}"), &format!("Do step {number}")),
        })?;
    }
    let id = |letter: &str| letter.repeat(32);
    computer.plain(
        Kind::Memory,
        &json!({"generation": id("d"), "enabled": true, "rows": [], "notes": [
            {"id": id("e"), "area": "all", "text": "Use lists"}]})
        .to_string(),
    );
    computer.plain(
        Kind::Skills,
        &json!({"format": 1, "entries": [
            {"at": {"id": id("a"), "version": 1}, "skill": skill("standup", "Three lines per person")}]})
        .to_string(),
    );
    let (sealed, plain) = (computer.files(".sealed"), computer.files(".json"));

    let mut geni = computer.geni();
    settle(&mut geni);
    let notes = geni.memory(&context, Command::Open)?.notes;
    assert_eq!(notes.len(), MAX_NOTES);
    assert!(notes.iter().all(|note| note.text != "Use lists"));
    assert_eq!(computer.files(".sealed"), sealed);
    assert_eq!(computer.files(".json"), plain);
    let notice = geni.storage_notice().unwrap();
    let both =
        "saved the assistant memory and the skill library again, and there is no room for both";
    assert!(notice.contains(both), "{notice}");

    // Someone forgets a preference and removes a skill. The next look joins both files.
    let view = geni.memory(&context, Command::Open)?;
    let forget = Command::Forget {
        at: view.at,
        id: view.notes[0].id.clone(),
    };
    geni.memory(&context, forget)?;
    let SkillResult::Catalog { skills } = geni.skills(SkillCommand::List)? else {
        anyhow::bail!("No catalog")
    };
    let at = skills[0].at.clone();
    geni.skills(SkillCommand::Delete { at })?;
    let notes = geni.memory(&context, Command::Open)?.notes;
    assert_eq!(notes.len(), MAX_NOTES);
    assert!(notes.iter().any(|note| note.text == "Use lists"));
    let SkillResult::Catalog { skills } = geni.skills(SkillCommand::List)? else {
        anyhow::bail!("No catalog")
    };
    assert_eq!(skills.len(), SKILL_LIMIT);
    assert!(skills.iter().any(|skill| skill.key == "standup"));
    assert!(computer.files(".json").is_empty());
    assert_eq!(geni.storage_notice(), None);
    Ok(())
}
