use super::*;
use crate::geni::api::wire::tests::server;
use serde_json::json;
use std::{fs, time::Duration};
use togle_session::geni_connections::Check;

const KEY: &str = "fixture-key-0000000000";

#[test]
fn captions_cannot_switch_accounts_after_review() -> Result<()> {
    use togle_session::geni_connections::CaptionReview;
    let slot = |id: &str| {
        Slot::Known(Box::new(Entry {
            id: id.into(),
            name: "Work".into(),
            credential: Credential {
                service: Service::OpenAi,
                address: String::new(),
                model: "fixture".into(),
                key: SecretText(KEY.into()),
                context: format!("caption-fixture-{id}"),
            },
        }))
    };
    let mut book = Book {
        format: FORMAT,
        revision: "first".into(),
        entries: vec![slot("a"), slot("b")],
        routes: BTreeMap::new(),
        taken: None,
    };
    let mut selection = super::super::Selection {
        profile: None,
        context: "fixture".into(),
        connection: Some("b".into()),
    };
    let mut review = CaptionReview {
        connection: "b".into(),
        at: digest((&book.revision, &selection))?,
    };
    let key = caption_key(&book, &selection, Some(&review))?.unwrap();
    assert_eq!(key.context, "caption-fixture-b");
    review.connection = "a".into();
    assert!(caption_key(&book, &selection, Some(&review)).is_err());
    review.connection = "b".into();
    selection.connection = Some("a".into());
    assert!(caption_key(&book, &selection, Some(&review)).is_err());
    selection.connection = Some("b".into());
    // Replacing a key can keep both its name and ID.
    book.revision = "second".into();
    assert!(caption_key(&book, &selection, Some(&review)).is_err());
    book.entries.pop();
    assert!(caption_key(&book, &selection, Some(&review)).is_err());
    // Older clients still use their single key.
    assert_eq!(
        caption_key(&book, &selection, None)?.unwrap().context,
        "caption-fixture-a"
    );
    Ok(())
}

struct Desktop {
    root: tempfile::TempDir,
    geni: Geni,
    profiles: Profiles,
}

impl Desktop {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        Self {
            geni: Geni::new(root.path().into()),
            root,
            profiles: Profiles::default(),
        }
    }

    fn send(&mut self, command: Command) -> Result<View> {
        self.geni
            .connections(command, false, &[], &mut self.profiles)
    }

    /// Waits until the pretend service has answered.
    fn view(&mut self) -> View {
        for _ in 0..1_000 {
            let view = self.send(Command::List).unwrap();
            if !view.checking() {
                return view;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("The check never ended");
    }

    fn add(&mut self, name: &str, address: &str) -> View {
        let view = self
            .send(adding(Service::Other, name, address, KEY))
            .unwrap();
        assert!(view.checking());
        self.view()
    }

    fn id(&mut self, name: &str) -> String {
        let view = self.view();
        let row = view.rows.into_iter().find(|row| row.name == name).unwrap();
        match row.source {
            Source::Connection(id) => id,
            Source::Profile(_) => panic!("{name} is a profile"),
        }
    }

    fn at(&mut self) -> String {
        self.view().at
    }

    fn context(&self) -> String {
        self.geni.connection().unwrap().context.unwrap()
    }
}

fn adding(service: Service, name: &str, address: &str, key: &str) -> Command {
    Command::Add {
        service,
        name: name.into(),
        address: address.into(),
        key: SecretText(key.into()),
        default: false,
        instead_of: None,
    }
}

fn list(ids: &[&str]) -> (u16, String) {
    let rows: Vec<_> = ids.iter().map(|id| json!({"id": id})).collect();
    (200, json!({"data": rows}).to_string())
}

#[test]
fn the_single_key_of_earlier_versions_moves_once_and_keeps_its_workspace() -> Result<()> {
    let mut desktop = Desktop::new();
    let old = old::store::path(desktop.root.path());
    let saved = json!({"model": "gpt-5-mini", "key": KEY, "context": "earlier"});
    fs::write(&old, saved.to_string())?;
    let connection = desktop.geni.connection()?;
    assert_eq!(connection.context.as_deref(), Some("earlier"));
    assert_eq!(connection.model.as_deref(), Some("gpt-5-mini"));
    let sealed = fs::read(Book::record(desktop.root.path()).path())?;
    assert!(!String::from_utf8_lossy(&sealed).contains(KEY));
    let view = desktop.view();
    assert_eq!(view.default_row().unwrap().name, "OpenAI");
    assert!(!serde_json::to_string(&view)?.contains(KEY));

    // The earlier version still finds its key when the update is rolled back. That copy never undoes a later choice.
    assert_eq!(fs::read_to_string(&old)?, saved.to_string());
    let mut book = Book::load(desktop.root.path())?;
    book.entry_mut(FIRST)?.credential.model = "gpt-5".into();
    book.save(desktop.root.path())?;
    for _ in 0..2 {
        old::restart(desktop.root.path());
        assert_eq!(desktop.geni.connection()?.model.as_deref(), Some("gpt-5"));
    }

    // A key that the person removes is gone everywhere.
    let at = desktop.at();
    desktop.send(Command::Remove {
        at,
        id: FIRST.into(),
        then: None,
    })?;
    old::restart(desktop.root.path());
    assert!(!old.exists() && !desktop.geni.connection()?.connected());

    // Without a device key the old place keeps working.
    let locked = Desktop::new();
    fs::write(locked.root.path().join("geni-goal.sealed"), b"unreadable")?;
    let old = old::store::path(locked.root.path());
    fs::write(&old, saved.to_string())?;
    for _ in 0..2 {
        assert!(locked.geni.connection()?.connected());
    }
    assert_eq!(fs::read_to_string(&old)?, saved.to_string());
    let notice = locked.geni.storage_notice().unwrap();
    assert!(notice.contains("the AI connections"), "{notice}");
    assert!(!notice.contains(KEY));
    Ok(())
}

#[test]
fn a_key_is_saved_only_after_its_service_listed_a_model() -> Result<()> {
    let refused = json!({"error": {"message": "bad key"}}).to_string();
    let (address, seen) = server(vec![
        (401, refused),
        list(&["text-embedding-3"]),
        list(&["big-model", "small-flash"]),
    ]);
    let mut desktop = Desktop::new();
    assert!(!desktop.geni.connection()?.connected());
    let view = desktop.add("Work", &address);
    let Some(Check::Refused { name, reason }) = view.check else {
        panic!("{:?}", view.check)
    };
    assert_eq!(name, "Work");
    assert!(
        reason.starts_with("The service did not take this key: "),
        "{reason}"
    );
    assert!(view.rows.is_empty() && !desktop.geni.connection()?.connected());
    let view = desktop.add("Work", &address);
    assert!(
        matches!(&view.check, Some(Check::Refused { reason, .. }) if reason.contains("lists no model"))
    );
    let view = desktop.add("Work", &format!("{address}/"));
    assert!(matches!(view.check, Some(Check::Added { .. })));
    let row = view.default_row().unwrap();
    assert_eq!(row.model.as_deref(), Some("small-flash"));
    assert!(row.local && row.state == State::Connected);
    // It is there after a restart, and the check is not.
    desktop.geni = Geni::new(desktop.root.path().into());
    let view = desktop.view();
    assert!(view.check.is_none() && view.rows.len() == 1);
    assert_eq!(
        desktop.geni.connection()?.model.as_deref(),
        Some("small-flash")
    );
    assert!(seen.lock().unwrap()[2].line.starts_with("GET /v1/models "));
    Ok(())
}

#[test]
fn what_a_person_typed_is_checked_before_anything_leaves() {
    let mut desktop = Desktop::new();
    let mut add = |service, name: &str, address: &str, key: &str| {
        let command = adding(service, name, address, key);
        desktop.send(command).unwrap_err().to_string()
    };
    assert!(add(Service::Kimi, " ", "", KEY).contains("enter a name"));
    assert!(add(Service::Kimi, &"n".repeat(61), "", KEY).contains("enter a name"));
    assert!(add(Service::Claude, "Work", "", "").contains("Anthropic API key"));
    assert!(add(Service::Grok, "Work", "", "two words").contains("Enter an API key"));
    for address in ["", "openrouter.ai", "ftp://openrouter.ai", "https://"] {
        let error = add(Service::Other, "Work", address, KEY);
        assert!(error.starts_with("Enter a valid server URL"), "{error}");
    }
    for address in [
        "https://name:word@openrouter.ai/v1",
        "https://openrouter.ai/v1?key=1",
        "https://openrouter.ai/v1#here",
        "https://openrouter.ai/a b",
    ] {
        let error = add(Service::Other, "Work", address, KEY);
        assert!(error.contains("API key field"), "{error}");
    }
}

#[test]
fn each_account_keeps_its_own_workspace_and_an_old_list_changes_nothing() -> Result<()> {
    let (address, _) = server(vec![
        list(&["one", "other"]),
        list(&["two"]),
        list(&["one", "other"]),
        list(&["other"]),
    ]);
    let mut desktop = Desktop::new();
    desktop.add("Work", &address);
    let first = desktop.context();
    desktop.add("Home", &address);
    assert_eq!(
        desktop.context(),
        first,
        "the default stays until it is switched"
    );
    let (work, home) = (desktop.id("Work"), desktop.id("Home"));
    let source = |id: &String| Source::Connection(id.clone());
    let old = desktop.at();
    desktop.send(Command::Use {
        at: old.clone(),
        source: source(&home),
    })?;
    assert_ne!(desktop.context(), first);
    let late = desktop.send(Command::Use {
        at: old,
        source: source(&work),
    });
    assert_eq!(late.unwrap_err().to_string(), CHANGED);
    let at = desktop.at();
    desktop.send(Command::Use {
        at,
        source: source(&work),
    })?;
    assert_eq!(desktop.context(), first);

    // A model that was never listed is refused. Another model keeps the workspace.
    let at = desktop.at();
    let model = |at: String, model: &str| Command::Model {
        at,
        id: work.clone(),
        model: model.into(),
    };
    assert!(desktop.send(model(at.clone(), "other")).is_err());
    desktop.send(Command::Models {
        source: source(&work),
        refresh: false,
    })?;
    assert_eq!(desktop.view().models.unwrap().rows.len(), 2);
    assert!(desktop.send(model(at.clone(), "missing")).is_err());
    desktop.send(model(at, "other"))?;
    assert_eq!(desktop.geni.connection()?.model.as_deref(), Some("other"));
    assert_eq!(desktop.context(), first);

    // Another key can belong to another account.
    let at = desktop.at();
    desktop.send(Command::Replace {
        at,
        id: work.clone(),
        key: SecretText("another-key-1111111111".into()),
    })?;
    desktop.view();
    assert_ne!(desktop.context(), first);
    assert_eq!(desktop.geni.connection()?.model.as_deref(), Some("other"));
    Ok(())
}

#[test]
fn work_can_run_on_a_model_of_its_own_until_its_connection_goes() -> Result<()> {
    let (address, _) = server(vec![
        list(&["main"]),
        list(&["cheap-mini"]),
        list(&["cheap-mini", "cheap-large"]),
    ]);
    let mut desktop = Desktop::new();
    desktop.add("Work", &address);
    desktop.add("Local", &address);
    let (work, cheap) = (desktop.id("Work"), desktop.id("Local"));
    let runs_on = |desktop: &Desktop, job| {
        let (active, credential) = desktop.geni.active().unwrap();
        let engine = desktop.geni.engine(job, &active, credential).unwrap();
        (engine.credential.unwrap().model, engine.model)
    };
    assert_eq!(runs_on(&desktop, Job::Suggestions), ("main".into(), None));
    let to = |id: &str, model: Option<&str>| Choice {
        source: Source::Connection(id.into()),
        model: model.map(str::to_owned),
    };
    desktop.send(Command::Models {
        source: Source::Connection(cheap.clone()),
        refresh: false,
    })?;
    desktop.view();
    let at = desktop.at();
    let route = |at, job, to| Command::Route { at, job, to };
    let wrong = to(&work, Some("cheap-large"));
    assert!(
        desktop
            .send(route(at.clone(), Job::Suggestions, Some(wrong)))
            .is_err()
    );
    let view = desktop.send(route(
        at,
        Job::Suggestions,
        Some(to(&cheap, Some("cheap-large"))),
    ))?;
    let routes: Vec<_> = view.routes.iter().map(Route::label).collect();
    assert_eq!(
        routes,
        [
            "Work · main",
            "Work · main",
            "Work · main",
            "Local · cheap-large"
        ]
    );
    assert!(view.routes[1].follows && !view.routes[3].follows);
    assert_eq!(
        runs_on(&desktop, Job::Suggestions),
        ("cheap-mini".into(), Some("cheap-large".into()))
    );
    assert_eq!(runs_on(&desktop, Job::Replies), ("main".into(), None));

    // Without its connection the work follows chat and planning again.
    let at = desktop.at();
    let (id, then) = (cheap, None);
    let view = desktop.send(Command::Remove { at, id, then })?;
    assert!(view.rows.len() == 1 && view.routes[3].follows);
    assert_eq!(runs_on(&desktop, Job::Suggestions), ("main".into(), None));

    // Chat and planning follow a choice for them and switch the default.
    let at = desktop.at();
    assert!(desktop.send(route(at, Job::Planning, None)).is_err());
    Ok(())
}

#[test]
fn another_account_takes_over_when_the_one_in_use_goes() -> Result<()> {
    let answers = ["one", "two", "three"].map(|model| list(&[model]));
    let (address, _) = server(answers.to_vec());
    let mut desktop = Desktop::new();
    desktop.add("Work", &address);
    desktop.add("Home", &address);
    let (work, home) = (desktop.id("Work"), desktop.id("Home"));
    let model = |desktop: &Desktop| desktop.geni.connection().unwrap().model;
    let remove = |at, id: &str, then| Command::Remove {
        at,
        id: id.into(),
        then,
    };
    let itself = Some(Source::Connection(work.clone()));
    let at = desktop.at();
    assert!(desktop.send(remove(at.clone(), &work, itself)).is_err());
    desktop.send(remove(at, &work, Some(Source::Connection(home.clone()))))?;
    assert_eq!(model(&desktop).as_deref(), Some("two"));

    // Another service takes the place of this one. A question that runs keeps its account until it ends.
    let mut other = adding(Service::Other, "Home", &address, KEY);
    if let Command::Add {
        default,
        instead_of,
        ..
    } = &mut other
    {
        (*default, *instead_of) = (true, Some(home.clone()));
    }
    desktop.send(other)?;
    std::thread::sleep(Duration::from_millis(200));
    let (geni, profiles) = (&mut desktop.geni, &mut desktop.profiles);
    let view = geni.connections(Command::List, true, &[], profiles)?;
    assert!(view.checking() && view.default_row().unwrap().model.as_deref() == Some("two"));
    let view = desktop.view();
    assert_eq!(view.rows.len(), 1);
    assert_eq!(model(&desktop).as_deref(), Some("three"));

    // Nothing answers once the last one is gone.
    let last = desktop.id("Home");
    let at = desktop.at();
    let view = desktop.send(remove(at, &last, None))?;
    assert!(view.rows.is_empty() && view.routes.is_empty());
    assert!(!desktop.geni.connection()?.connected());
    Ok(())
}

#[test]
fn an_entry_of_a_newer_version_survives_an_edit() -> Result<()> {
    let desktop = Desktop::new();
    let root = desktop.root.path();
    let newer = json!({"id": "b", "name": "Future", "credential": {"service": "future"}});
    Book::record(root).write(&json!({"format": 1, "revision": "x", "entries": [
        {"id": "a", "name": "Work", "credential": {"service": "kimi", "address": "https://x.test",
            "model": "k", "key": KEY, "context": "c"}}, newer]}))?;
    let mut book = Book::load(root)?;
    assert_eq!(book.entries().count(), 1);
    assert!(book.name("work", None).is_err() && book.name("work", Some("a")).is_ok());
    book.save(root)?;
    let saved: serde_json::Value = serde_json::from_str(&storage::words(&Book::record(root)))?;
    assert_eq!(saved["entries"][1], newer);
    Ok(())
}

#[test]
fn a_key_that_an_older_version_saved_once_more_joins_the_others() -> Result<()> {
    let desktop = Desktop::new();
    let root = desktop.root.path();
    let typed = |key: &str, context: &str| {
        let saved = json!({"model": "gpt-5-mini", "key": key, "context": context});
        fs::write(old::store::path(root), saved.to_string()).unwrap();
        old::restart(root);
    };
    let name = |context: &str| {
        let owner = digest(("workspace", context)).unwrap();
        root.join("geni-assistants").join(format!("{owner}.json"))
    };
    typed(KEY, "first");
    assert_eq!(desktop.context(), "first");

    // The same key is the same account, although the older version began a new workspace with it.
    typed(KEY, "again");
    fs::create_dir(root.join("geni-assistants"))?;
    let renamed = json!({"version": "a".repeat(32), "name": "Nora"});
    fs::write(name("again"), renamed.to_string())?;
    let connection = desktop.geni.connection()?;
    assert_eq!(connection.context.as_deref(), Some("first"));
    assert_eq!(connection.assistant.unwrap().name, "Nora");
    assert!(!name("again").exists());
    assert_eq!(Book::load(root)?.entries().count(), 1);

    // Another key can belong to another account. Both stay, each with its own workspace.
    typed("another-key-1111111111", "second");
    assert_eq!(desktop.context(), "second");
    let book = Book::load(root)?;
    let saved: Vec<_> = book
        .entries()
        .map(|entry| (entry.name.as_str(), entry.credential.context.as_str()))
        .collect();
    assert_eq!(
        saved,
        [("OpenAI (earlier key)", "first"), ("OpenAI", "second")]
    );
    Ok(())
}
