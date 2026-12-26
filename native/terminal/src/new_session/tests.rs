use super::*;
use togle_session::{DeviceAgent, DeviceSignInState, SecretText, SharedFolders};

fn setup(profiles: &[(Provider, &str)]) -> DeviceAgentSetup {
    let agent = |provider, installed| DeviceAgent {
        provider,
        installed,
        can_install: true,
        installing: false,
        install_progress: None,
        install_error: None,
    };
    let profiles = profiles.iter().map(|(provider, name)| AgentProfile {
        provider: *provider,
        id: name.to_lowercase(),
        name: (*name).to_owned(),
    });
    DeviceAgentSetup {
        create_tasks: false,
        browse_folders: true,
        plans: false,
        folder: "Projects".into(),
        agents: vec![agent(Provider::Codex, true), agent(Provider::Claude, false)],
        profiles: profiles.collect(),
        hidden: Vec::new(),
        profile_choices: true,
        defaults: None,
        terminals: Some(true),
    }
}

fn folders(path: &str, names: &[&str], next: Option<usize>) -> Answer {
    Answer::Folders(SharedFolders {
        path: path.into(),
        names: names.iter().map(|name| (*name).to_owned()).collect(),
        next,
    })
}

fn others() -> Vec<String> {
    vec!["Server".into()]
}

fn around(others: &[String]) -> Around<'_> {
    Around {
        computer: "Desktop",
        server: false,
        asker: Asker::Phone,
        others,
        geni: false,
        closed: None,
        taken: &[],
    }
}

/// What it asks next, as the computer gets it.
fn asks(sheet: &mut NewSession) -> Option<String> {
    let ask = sheet.next(Instant::now())?;
    Some(serde_json::to_string(&ask).unwrap())
}

/// The sheet once the computer said what it has.
fn ready() -> NewSession {
    ready_with(Some(true))
}

/// The same, with what the computer says about its terminals.
fn ready_with(terminals: Option<bool>) -> NewSession {
    let mut sheet = NewSession::on("pc".into());
    said(&mut sheet, terminals);
    let asked = asks(&mut sheet).unwrap();
    assert_eq!(asked, r#"{"operation":"folders","folder":"","offset":0}"#);
    sheet.answered(folders("", &["storefront", "web"], None));
    assert!(asks(&mut sheet).is_none());
    sheet
}

/// The computer says what it has.
fn said(sheet: &mut NewSession, terminals: Option<bool>) {
    assert_eq!(asks(sheet).unwrap(), r#"{"operation":"inventory"}"#);
    let profiles = [(Provider::Codex, "Work"), (Provider::Codex, "Personal")];
    sheet.answered(Answer::Setup(DeviceAgentSetup {
        terminals,
        ..setup(&profiles)
    }));
}

/// The dialog of a folder that someone started from.
fn from(path: &str, account: &str) -> NewSession {
    NewSession::on("pc".into()).at(Fixed::Folder {
        path: path.into(),
        account: account.into(),
    })
}

#[test]
fn it_offers_what_the_computer_can_start_and_nothing_else() {
    let others = others();
    let mut around = around(&others);
    let page = NewSession::on("pc".into()).page(&around);
    assert_eq!((page.folders.value(), page.ready), ("Desktop", false));
    assert_eq!(page.agents.value(), READING);

    let sheet = ready();
    let page = sheet.page(&around);
    assert_eq!(page.kinds, [Kind::Terminal, Kind::Agent]);
    assert_eq!(
        (page.kind, page.name.as_deref()),
        (Kind::Agent, Some("Projects"))
    );
    let names = [
        "Desktop · Projects",
        "Desktop · storefront",
        "Desktop · web",
    ];
    assert_eq!(
        (page.folders.options, page.folders.at),
        (names.map(str::to_owned).into(), Some(0))
    );
    assert_eq!(page.folders.more, [CHOOSE, "On Server…"]);
    assert_eq!(page.agents.options, ["Codex · Work", "Codex · Personal"]);
    assert!(page.ready && page.warning.is_none());

    around.geni = true;
    assert_eq!(sheet.page(&around).kinds, Kind::ALL);
    around.closed = Some("Desktop is offline.".into());
    let page = sheet.page(&around);
    assert!(!page.ready && page.warning.unwrap() == "Desktop is offline.");
}

#[test]
fn an_agent_starts_in_the_chosen_folder_with_the_chosen_profile() {
    let (mut sheet, around) = (ready(), around(&[]));
    sheet.pressed(StartAction::Folder(Took::One(2)), &around);
    sheet.pressed(StartAction::Agent(Took::One(1)), &around);
    sheet.pressed(StartAction::Start, &around);
    assert!(sheet.page(&around).waits);
    // A second press starts no second agent.
    sheet.pressed(StartAction::Start, &around);
    let asked = asks(&mut sheet).unwrap();
    let start = r#"{"operation":"start","provider":"codex","profile":"personal","folder":"web","title":"web"}"#;
    assert_eq!(asked, start);
    assert!(asks(&mut sheet).is_none());
    assert_eq!(sheet.answered(Answer::Started("7".into())).unwrap(), "7");
}

#[test]
fn a_terminal_starts_with_a_title_and_without_an_agent() {
    let taken = ["Web".to_owned(), "web 2".to_owned()];
    let around = Around {
        taken: &taken,
        ..around(&[])
    };
    let mut sheet = ready();
    // Neither a profile nor its agent has to be there for a shell.
    sheet.setup.as_mut().unwrap().profiles.clear();
    assert!(!sheet.page(&around).ready);
    sheet.pressed(StartAction::Kind(Kind::Terminal), &around);
    sheet.pressed(StartAction::Folder(Took::One(2)), &around);
    let page = sheet.page(&around);
    assert_eq!(
        (page.kind, page.ready, page.note),
        (Kind::Terminal, true, None)
    );
    assert_eq!(
        page.name.as_deref(),
        Some("web 3"),
        "a name that no session has"
    );

    sheet.write(Some("  ".into()));
    assert!(!sheet.page(&around).ready, "a title of blanks");
    sheet.write(Some("x".repeat(121)));
    let page = sheet.page(&around);
    assert!(!page.ready && page.warning.unwrap().contains("120 characters"));
    sheet.write(Some(" Watch the build ".into()));
    // Another folder keeps the words of the person.
    sheet.pressed(StartAction::Folder(Took::One(1)), &around);
    sheet.pressed(StartAction::Start, &around);
    let start = r#"{"operation":"start_shell","folder":"storefront","title":"Watch the build"}"#;
    assert_eq!(asks(&mut sheet).unwrap(), start);
    // What is on its way can't change any more, and nothing starts twice.
    sheet.write(Some("Another".into()));
    sheet.pressed(StartAction::Kind(Kind::Agent), &around);
    sheet.pressed(StartAction::Start, &around);
    assert!(asks(&mut sheet).is_none());

    // The answer got lost, and everything that was chosen is still there.
    sheet.failed(None);
    let page = sheet.page(&around);
    assert_eq!(page.warning.as_deref(), Some(UNCLEAR));
    assert_eq!((page.kind, page.ready), (Kind::Terminal, true));
    assert_eq!(page.name.as_deref(), Some(" Watch the build "));
    assert_eq!(page.folders.value(), "Desktop · storefront");
    sheet.pressed(StartAction::Start, &around);
    assert_eq!(asks(&mut sheet).unwrap(), start);
    assert_eq!(sheet.answered(Answer::Started("9".into())).unwrap(), "9");
}

#[test]
fn a_computer_that_can_open_no_terminal_says_what_helps() {
    let around = around(&[]);
    // The right for terminals is off. An agent can start all the same.
    let mut sheet = ready_with(Some(false));
    sheet.pressed(StartAction::Kind(Kind::Terminal), &around);
    let page = sheet.page(&around);
    assert_eq!((page.kind, page.ready), (Kind::Terminal, false));
    let why = page.warning.unwrap();
    assert!(
        why.contains("Terminal input is off")
            && why.contains("On Desktop, turn on Allow phone terminal input")
    );
    sheet.pressed(StartAction::Kind(Kind::Agent), &around);
    let page = sheet.page(&around);
    assert!(page.ready && page.warning.is_none());

    // It ends after the sheet read it. The computer says so.
    let mut sheet = ready();
    sheet.pressed(StartAction::Kind(Kind::Terminal), &around);
    sheet.pressed(StartAction::Start, &around);
    asks(&mut sheet).unwrap();
    let words = "This computer doesn’t let this device use terminals.";
    assert!(sheet.answered(Answer::Error(words.into())).is_none());
    let page = sheet.page(&around);
    assert_eq!(page.warning.as_deref(), Some(words));
    assert_eq!(page.kind, Kind::Terminal);

    // An earlier version of Togle there takes neither a shell nor a title.
    let mut sheet = ready().moved("server".into());
    sheet.terminal = true;
    sheet.title = Some("Watch the build".into());
    asks(&mut sheet).unwrap();
    sheet.answered(Answer::Setup(DeviceAgentSetup {
        terminals: None,
        browse_folders: false,
        ..setup(&[(Provider::Codex, "Work")])
    }));
    let page = sheet.page(&around);
    assert_eq!((page.kinds, page.kind), (vec![Kind::Agent], Kind::Agent));
    assert!(page.name.is_none() && page.ready);
    assert!(page.note.unwrap().contains("Update Togle on Desktop"));
    sheet.pressed(StartAction::Start, &around);
    let start = r#"{"operation":"start","provider":"codex","profile":"work"}"#;
    assert_eq!(asks(&mut sheet).unwrap(), start);
}

#[test]
fn a_start_that_fails_keeps_what_someone_chose_and_says_why() {
    let around = around(&[]);
    let why = "The agent could not start here.";
    let lost = format!("Desktop is offline. {UNCLEAR}");
    type Fails = fn(&mut NewSession);
    let fails: [(Fails, &str); 3] = [
        (
            |sheet| {
                let answer = Answer::Error("The agent could not start here.".into());
                assert!(sheet.answered(answer).is_none());
            },
            why,
        ),
        // Nobody knows whether the computer got it.
        (
            |sheet| sheet.failed(Some("Desktop is offline.".into())),
            &lost,
        ),
        (|sheet| sheet.failed(None), UNCLEAR),
    ];
    for (fail, words) in fails {
        let mut sheet = ready();
        sheet.pressed(StartAction::Folder(Took::One(1)), &around);
        sheet.pressed(StartAction::Agent(Took::One(1)), &around);
        sheet.pressed(StartAction::Start, &around);
        let first = asks(&mut sheet).unwrap();
        fail(&mut sheet);
        let page = sheet.page(&around);
        assert_eq!(page.warning.as_deref(), Some(words));
        assert_eq!(page.folders.value(), "Desktop · storefront");
        assert_eq!(page.agents.value(), "Codex · Personal");
        assert!(page.ready && !page.waits);
        // The same again, without the words of before.
        sheet.pressed(StartAction::Start, &around);
        assert_eq!(asks(&mut sheet).unwrap(), first);
        assert!(sheet.page(&around).warning.is_none());
    }
    // The computer withdrew the right meanwhile.
    let mut sheet = ready();
    sheet.pressed(StartAction::Start, &around);
    asks(&mut sheet).unwrap();
    sheet.answered(Answer::Unavailable);
    let page = sheet.page(&around);
    assert!(!page.ready && page.warning.is_some());
    assert_eq!(page.agents.value(), "Codex · Work");
}

#[test]
fn another_computer_starts_with_the_profile_of_the_same_name() {
    let others = others();
    let around = around(&others);
    let mut sheet = ready();
    sheet.pressed(StartAction::Agent(Took::One(1)), &around);
    sheet.write(Some("Watch the build".into()));
    let done = sheet.pressed(StartAction::Folder(Took::More(1)), &around);
    assert_eq!(done, Some(Done::Computer(0)));
    let mut sheet = sheet.moved("server".into());
    asks(&mut sheet).unwrap();
    let mut there = setup(&[(Provider::Codex, "Work"), (Provider::Codex, "Personal")]);
    // It lists no folders, so work starts in the one that it shares.
    there.browse_folders = false;
    sheet.answered(Answer::Setup(there));
    assert!(asks(&mut sheet).is_none());
    let page = sheet.page(&around);
    assert_eq!(page.agents.value(), "Codex · Personal");
    assert_eq!(page.name.as_deref(), Some("Watch the build"));
    assert_eq!(page.folders.more, ["On Server…"]);
}

/// The dialog reads the profiles every few seconds. That never takes a choice
/// back, and a press meanwhile goes out next.
#[test]
fn a_quiet_reading_leaves_what_someone_chooses_alone() {
    let (mut sheet, around) = (ready(), around(&[]));
    let later = Instant::now() + AGAIN;
    assert!(matches!(sheet.next(later), Some(Ask::Inventory)));
    sheet.pressed(StartAction::Agent(Took::One(1)), &around);
    let page = sheet.page(&around);
    assert_eq!(
        (page.agents.value(), page.ready),
        ("Codex · Personal", true)
    );
    sheet.pressed(StartAction::Start, &around);
    assert!(sheet.asks() && sheet.changes(), "it waits for its turn");
    assert!(asks(&mut sheet).is_none());
    let profiles = [(Provider::Codex, "Work"), (Provider::Codex, "Personal")];
    sheet.answered(Answer::Setup(setup(&profiles)));
    let start = asks(&mut sheet).unwrap();
    assert!(start.contains(r#""profile":"personal""#), "{start}");

    // The computer has the chosen one no more. Nobody picks another unseen.
    sheet.failed(None);
    let later = later + AGAIN;
    assert!(matches!(sheet.next(later), Some(Ask::Inventory)));
    sheet.answered(Answer::Setup(setup(&profiles[..1])));
    let page = sheet.page(&around);
    assert_eq!((page.agents.at, page.ready), (None, false));
}

#[test]
fn a_computer_asks_for_the_same_and_opens_the_profiles_in_its_settings() {
    let around = Around {
        asker: Asker::Computer,
        ..around(&[])
    };
    let mut sheet = ready_with(Some(false));
    assert!(sheet.page(&around).agents.more.is_empty());
    sheet.pressed(StartAction::Kind(Kind::Terminal), &around);
    let why = sheet.page(&around).warning.unwrap();
    assert!(why.starts_with(
        "Terminal input is off for this computer. On Desktop, turn on Allow terminal input"
    ));
    sheet.pressed(StartAction::Kind(Kind::Agent), &around);
    sheet.setup.as_mut().unwrap().profiles.clear();
    let page = sheet.page(&around);
    assert!(page.agents.options.is_empty() && page.note.is_none() && !page.ready);
    let done = sheet.pressed(StartAction::AddAgent, &around);
    assert_eq!(done, Some(Done::Profiles));
    // Its rights went away while the dialog was open.
    let mut sheet = ready();
    sheet.pressed(StartAction::Start, &around);
    asks(&mut sheet).unwrap();
    sheet.answered(Answer::Unavailable);
    let why = sheet.page(&around).warning.unwrap();
    assert_eq!(
        why,
        "Desktop does not let this computer start an agent now."
    );
}

#[test]
fn a_folder_that_someone_started_from_needs_no_other_choice() {
    let around = Around {
        asker: Asker::Computer,
        server: true,
        ..around(&[])
    };
    let mut sheet = from("web/shop", "Personal");
    said(&mut sheet, Some(true));
    assert!(asks(&mut sheet).unwrap().contains(r#""folder":"""#));
    sheet.answered(folders("", &["storefront", "web"], None));
    // It asks whether the folder is still there.
    let asked = asks(&mut sheet).unwrap();
    assert_eq!(
        asked,
        r#"{"operation":"folders","folder":"web/shop","offset":0}"#
    );
    sheet.answered(folders("web/shop", &[], None));
    let page = sheet.page(&around);
    let place = page.place.unwrap();
    assert_eq!(
        (
            place.symbol,
            place.computer.as_str(),
            place.account.as_str()
        ),
        (Symbol::Server, "Desktop", "Personal")
    );
    assert_eq!(
        (place.folder.as_str(), place.path.as_str()),
        ("shop", "Projects/web/shop")
    );
    // The account of the folder chooses its profile.
    assert_eq!(page.agents.value(), "Codex · Personal");
    assert_eq!(page.name.as_deref(), Some("shop"));
    sheet.pressed(StartAction::Start, &around);
    let start = r#"{"operation":"start","provider":"codex","profile":"personal","folder":"web/shop","title":"shop"}"#;
    assert_eq!(asks(&mut sheet).unwrap(), start);
}

#[test]
fn a_folder_that_is_gone_makes_no_room_for_another_one_unseen() {
    let around = around(&[]);
    let mut sheet = from("web/shop", "");
    said(&mut sheet, Some(true));
    asks(&mut sheet).unwrap();
    sheet.answered(folders("", &["storefront", "web"], None));
    asks(&mut sheet).unwrap();
    let words = "That shared folder is unavailable. Choose another folder.";
    sheet.answered(Answer::Error(words.into()));
    let page = sheet.page(&around);
    assert_eq!((page.folders.at, page.ready), (None, false));
    assert!(page.place.is_none() && page.warning.unwrap() == words);
    sheet.pressed(StartAction::Start, &around);
    assert!(asks(&mut sheet).is_none());
    sheet.pressed(StartAction::Kind(Kind::Terminal), &around);
    assert_eq!(sheet.page(&around).warning.as_deref(), Some(NO_FOLDER));
    sheet.pressed(StartAction::Folder(Took::One(2)), &around);
    let page = sheet.page(&around);
    assert!(page.ready && page.warning.is_none());

    // Its lists call the shared folder itself by its name.
    let mut sheet = from("Projects", "");
    said(&mut sheet, Some(true));
    asks(&mut sheet).unwrap();
    sheet.answered(folders("", &["storefront", "web"], None));
    asks(&mut sheet).unwrap();
    sheet.answered(Answer::Error(words.into()));
    let page = sheet.page(&around);
    assert_eq!((sheet.folder(), page.ready), (Some(""), true));
    assert_eq!(page.place.unwrap().folder, "Projects");
    assert!(page.warning.is_none());

    // An earlier version starts in the shared folder only. It says so first.
    let mut sheet = from("web/shop", "");
    asks(&mut sheet).unwrap();
    sheet.answered(Answer::Setup(DeviceAgentSetup {
        browse_folders: false,
        ..setup(&[(Provider::Codex, "Work")])
    }));
    let page = sheet.page(&around);
    assert_eq!(page.folders.value(), "Desktop · Projects");
    assert_eq!(page.folders.options.len(), 1);
    assert_eq!(page.warning.as_deref(), Some(SHARED_ONLY));
}

/// The computer keeps its groups. It knows the folder and starts agents only.
#[test]
fn a_project_of_the_computer_takes_an_agent_with_the_latest_revision() {
    let around = Around {
        asker: Asker::Computer,
        geni: true,
        ..around(&[])
    };
    let mut sheet = NewSession::on("pc".into()).at(Fixed::Project {
        name: "Storefront".into(),
        member: 41,
        revision: "old".into(),
    });
    said(&mut sheet, Some(true));
    assert!(asks(&mut sheet).is_none(), "it needs no list of folders");
    let page = sheet.page(&around);
    assert_eq!(page.kinds, [Kind::Agent]);
    assert_eq!(page.place.unwrap().folder, "Storefront");
    assert!(page.name.is_none() && page.note.is_none() && page.ready);
    assert_eq!(sheet.project(), Some(41));
    sheet.renew("new".into());
    sheet.pressed(StartAction::Start, &around);
    assert!(sheet.page(&around).waits);
    let start = r#"{"operation":"organize","revision":"new","change":{"kind":"start","member":41,"provider":"codex","profile":"work"}}"#;
    assert_eq!(asks(&mut sheet).unwrap(), start);
    sheet.failed(None);
    assert_eq!(sheet.page(&around).warning.as_deref(), Some(UNCLEAR));
}

#[test]
fn a_folder_further_down_is_found_step_by_step_or_made() {
    let (mut sheet, around) = (ready(), around(&[]));
    sheet.pressed(StartAction::Folder(Took::One(2)), &around);
    sheet.pressed(StartAction::Folder(Took::More(0)), &around);
    let asked = asks(&mut sheet).unwrap();
    assert_eq!(
        asked,
        r#"{"operation":"folders","folder":"web","offset":0}"#
    );
    sheet.answered(folders("web", &["admin", "shop"], Some(32)));
    sheet.browsed(BrowseAction::More);
    let asked = asks(&mut sheet).unwrap();
    assert_eq!(
        asked,
        r#"{"operation":"folders","folder":"web","offset":32}"#
    );
    sheet.answered(folders("web", &["zoo"], None));
    assert_eq!(
        sheet.listing.as_ref().unwrap().names,
        ["admin", "shop", "zoo"]
    );
    sheet.browsed(BrowseAction::Open(1));
    asks(&mut sheet).unwrap();
    sheet.answered(folders("web/shop", &[], None));
    sheet.browsed(BrowseAction::Take);
    assert_eq!(sheet.page(&around).folders.value(), "Desktop · web/shop");

    sheet.pressed(StartAction::Folder(Took::More(0)), &around);
    asks(&mut sheet).unwrap();
    sheet.answered(folders("web/shop", &[], None));
    sheet.browsed(BrowseAction::Up);
    asks(&mut sheet).unwrap();
    sheet.answered(folders("web", &["admin", "shop"], None));
    sheet.browsed(BrowseAction::New);
    sheet.listing.as_mut().unwrap().name = Some(" landing ".into());
    sheet.browsed(BrowseAction::Make);
    let asked = asks(&mut sheet).unwrap();
    let made = r#"{"operation":"create_folder","parent":"web","name":"landing"}"#;
    assert_eq!(asked, made);
    // Its name stays when the computer does not take it.
    sheet.answered(Answer::Error("There is such a folder.".into()));
    let list = sheet.listing.as_ref().unwrap();
    assert_eq!(list.name.as_deref(), Some(" landing "));
    assert_eq!(list.problem.as_deref(), Some("There is such a folder."));
    sheet.browsed(BrowseAction::Make);
    asks(&mut sheet).unwrap();
    sheet.answered(Answer::FolderCreated("web/landing".into()));
    assert!(sheet.listing.is_none());
    assert_eq!(sheet.page(&around).folders.value(), "Desktop · web/landing");
}

#[test]
fn an_agent_is_installed_signed_in_and_named_from_the_sheet() {
    let (mut sheet, around) = (ready(), around(&[]));
    sheet.pressed(StartAction::AddAgent, &around);
    let page = sheet.profiles_page("Desktop").unwrap();
    let states: Vec<_> = page.agents.iter().map(|one| one.state.as_str()).collect();
    assert_eq!(states, ["Installed", "Not installed"]);
    assert_eq!(page.kinds.options, ["Codex"]);

    sheet.managed(ProfilesAction::Install(1));
    let asked = asks(&mut sheet).unwrap();
    assert_eq!(asked, r#"{"operation":"install","provider":"claude"}"#);
    let profiles = [(Provider::Codex, "Work"), (Provider::Codex, "Personal")];
    let mut installing = setup(&profiles);
    installing.agents[1].installing = true;
    sheet.answered(Answer::Setup(installing));
    // It looks again soon, and not at once.
    sheet.asked = Some(Instant::now());
    assert!(asks(&mut sheet).is_none());
    let soon = Instant::now() + SOON;
    assert!(matches!(sheet.next(soon), Some(Ask::Inventory)));
    sheet.answered(Answer::Setup(setup(&profiles)));

    sheet.managed(ProfilesAction::SignIn(0, 1));
    let asked = asks(&mut sheet).unwrap();
    assert_eq!(asked, r#"{"operation":"sign_in","profile":"personal"}"#);
    sheet.answered(Answer::SignIn(DeviceSignIn {
        profile: "personal".into(),
        state: DeviceSignInState::Waiting,
        code: Some(SecretText("SAMPLE-CODE".into())),
    }));
    let page = sheet.profiles_page("Desktop").unwrap();
    let sign_in = page.sign_in.unwrap();
    assert_eq!(sign_in.profile, "Codex · Personal");
    assert_eq!(sign_in.code.as_deref(), Some("SAMPLE-CODE"));
    let soon = Instant::now() + SOON;
    assert!(
        matches!(sheet.next(soon), Some(Ask::SignInStatus { profile }) if profile == "personal")
    );
    sheet.answered(Answer::SignIn(DeviceSignIn {
        profile: "personal".into(),
        state: DeviceSignInState::Connected,
        code: None,
    }));

    sheet.manage.as_mut().unwrap().name = "Work 2".into();
    sheet.managed(ProfilesAction::Add);
    let asked = asks(&mut sheet).unwrap();
    let added = r#"{"operation":"add_profile","provider":"codex","name":"Work 2"}"#;
    assert_eq!(asked, added);
    sheet.answered(Answer::Error("Choose another name.".into()));
    let page = sheet.profiles_page("Desktop").unwrap();
    assert_eq!(page.problem.as_deref(), Some("Choose another name."));
    assert_eq!(page.name, "Work 2");
    sheet.managed(ProfilesAction::Close);
    assert!(sheet.page(&around).ready);
}
