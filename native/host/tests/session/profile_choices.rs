//! The default profile of an agent, and the ones that the launchers leave out.
use super::{Running, endpoint, fixture_host, until};
use std::process::Stdio;
use togle_native_host::Client;
use togle_session::{Action, AgentProfile, LocalSetup, Provider, Reply, launch::ProfileChoice};

fn setup(client: &mut Client, action: Action) -> LocalSetup {
    match client.call(action).unwrap() {
        Reply::LocalSetup(setup) => setup,
        reply => panic!("Expected the setup, got {reply:?}"),
    }
}

fn choose(client: &mut Client, profile: &AgentProfile, choice: ProfileChoice) -> LocalSetup {
    let action = Action::ChooseProfile {
        provider: profile.provider,
        id: profile.id.clone(),
        choice,
    };
    setup(client, action)
}

fn names(profiles: &[AgentProfile]) -> Vec<&str> {
    let own = profiles
        .iter()
        .filter(|row| row.provider == Provider::Claude);
    own.map(|row| row.name.as_str()).collect()
}

#[test]
fn a_default_profile_and_a_hidden_one_outlive_the_host() {
    let dir = tempfile::tempdir().unwrap();
    let start = |instance: &str| {
        // Each restart has a fresh socket and the same saved profiles.
        let instance = dir.path().join(instance);
        std::fs::create_dir(&instance).unwrap();
        let endpoint = endpoint(&instance);
        let host = fixture_host()
            .arg(&endpoint)
            .arg("serve")
            .env("TOGLE_NATIVE_DEV_DATA", dir.path().join("native-data"))
            .env("TOGLE_NATIVE_TEST_FIXTURE", "1")
            .stdin(Stdio::null())
            .spawn()
            .unwrap();
        let host = Running(host);
        let mut client = until(|| Client::connect(&endpoint).ok());
        client.call(Action::HostInfo).unwrap();
        assert!(client.supports_profile_choices());
        (host, client)
    };
    let (host, mut client) = start("first");
    let mut add = |name: &str| {
        let action = Action::SaveProfile {
            provider: Provider::Claude,
            id: None,
            name: name.into(),
        };
        client.call(action).unwrap()
    };
    let (Reply::Profile(home), Reply::Profile(work)) = (add("Home"), add("Work")) else {
        panic!("Expected two profiles");
    };
    assert_eq!(
        names(&setup(&mut client, Action::LocalSetup).profiles),
        ["Home", "Work"]
    );

    // The name of one of them carries an account.
    let first = choose(&mut client, &home, ProfileChoice::First);
    assert_eq!(first.defaults, Some(vec![]));
    let chosen = Some(vec![work.schedule_key()]);
    let first = choose(&mut client, &work, ProfileChoice::First);
    assert_eq!(names(&first.profiles), ["Home", "Work"]);
    assert_eq!(first.defaults, chosen);
    let hidden = choose(&mut client, &home, ProfileChoice::Hide);
    assert_eq!(names(&hidden.profiles), ["Work"]);
    assert_eq!(names(&hidden.hidden), ["Home"]);

    // Its name stays taken, and nobody can choose a profile that isn't there.
    let again = Action::SaveProfile {
        provider: Provider::Claude,
        id: None,
        name: "home".into(),
    };
    assert!(matches!(client.call(again).unwrap(), Reply::Error(_)));
    let unknown = Action::ChooseProfile {
        provider: Provider::Claude,
        id: "nobody".into(),
        choice: ProfileChoice::First,
    };
    assert!(matches!(client.call(unknown).unwrap(), Reply::Error(_)));

    drop((client, host));
    let (host, mut client) = start("second");
    let kept = setup(&mut client, Action::LocalSetup);
    assert_eq!(names(&kept.profiles), ["Work"]);
    assert_eq!(names(&kept.hidden), ["Home"]);
    assert_eq!(kept.defaults, chosen);
    let back = choose(&mut client, &home, ProfileChoice::Offer);
    assert_eq!(names(&back.profiles), ["Home", "Work"]);
    assert!(back.hidden.is_empty());
    assert!(back.can_delete_profiles);
    let delete = || Action::DeleteProfile {
        profile: home.clone(),
    };
    assert!(matches!(client.call(delete()).unwrap(), Reply::Error(_)));
    choose(&mut client, &home, ProfileChoice::Hide);
    let after = setup(&mut client, delete());
    assert_eq!(names(&after.profiles), ["Work"]);
    assert!(after.hidden.is_empty());
    assert_eq!(after.defaults, chosen);

    drop((client, host));
    let (_host, mut client) = start("third");
    let kept = setup(&mut client, Action::LocalSetup);
    assert!(kept.hidden.is_empty());
    assert_eq!(names(&kept.profiles), ["Work"]);
    let restore = Action::ChooseProfile {
        provider: home.provider,
        id: home.id.clone(),
        choice: ProfileChoice::Offer,
    };
    assert!(matches!(client.call(restore).unwrap(), Reply::Error(_)));
    let reuse = Action::SaveProfile {
        provider: home.provider,
        id: None,
        name: home.name,
    };
    let Reply::Profile(new) = client.call(reuse).unwrap() else {
        panic!("Expected to reuse the deleted name");
    };
    assert_ne!(new.id, home.id);
}
