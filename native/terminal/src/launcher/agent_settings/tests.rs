use super::*;
use crate::launcher::settings::Bench;

fn agent(id: &str, name: &str, description: &str, added: bool) -> TerminalAgent {
    TerminalAgent {
        id: id.into(),
        name: name.into(),
        description: description.into(),
        command: format!("{id} run"),
        added,
        installed: true,
    }
}

fn setup() -> LocalSetup {
    serde_json::from_value(serde_json::json!({
        "agents": [
            {"provider": "claude", "executable": "claude"},
            {"provider": "codex", "executable": "codex"},
        ],
        "profiles": [
            {"provider": "claude", "id": "b", "name": "Work"},
            {"provider": "claude", "id": "a", "name": "Personal"},
        ],
        "defaults": [],
        "hidden": [{"provider": "claude", "id": "c", "name": "Old"}],
    }))
    .unwrap()
}

/// The page with what a test puts on this computer.
struct Desk {
    bench: Bench,
    settings: AgentSettings,
    setup: LocalSetup,
    directory: AgentDirectory,
    choices: bool,
    safe_edits: bool,
}

impl Desk {
    fn new() -> Self {
        Self {
            bench: Bench::new(Section::Profiles),
            settings: AgentSettings::default(),
            setup: setup(),
            directory: AgentDirectory {
                programs: vec![
                    agent("term-aider", "Aider", "AI pair programming", false),
                    agent("term-mine", "Mine", "", true),
                ],
                others: vec![agent("term-goose", "goose", "A local agent", false)],
                removed: vec![Provider::Hermes],
            },
            choices: true,
            safe_edits: true,
        }
    }

    fn act(
        &mut self,
        act: impl FnOnce(&mut Bench, crate::launcher::settings::BenchFrame<'_>),
    ) -> Option<Wish> {
        let mut wish = None;
        let Self {
            bench,
            settings,
            setup,
            directory,
            ..
        } = self;
        let mut roster = Roster::here(setup, Some(directory));
        roster.choices = self.choices;
        roster.safe_edits = self.safe_edits;
        act(bench, &mut |ctx, place| {
            let page = settings.page(&[], Some(&roster), None);
            for press in show(ctx, place, page).0 {
                wish = settings.take(press, Some(&roster)).or(wish.take());
            }
        });
        wish
    }

    #[track_caller]
    fn press(&mut self, name: &str) -> Option<Wish> {
        self.act(|bench, frame| bench.press(name, frame))
    }

    #[track_caller]
    fn write(&mut self, name: &str, words: &str) {
        self.act(|bench, frame| bench.write(name, words, frame));
    }

    fn show(&mut self) {
        self.act(|bench, frame| bench.show(frame));
    }
}

fn change(change: Change) -> Option<Wish> {
    Some(Wish::Change(change))
}

fn profile(provider: Provider, id: &str, name: &str) -> AgentProfile {
    AgentProfile {
        provider,
        id: id.into(),
        name: name.into(),
    }
}

/// SET-06. Each account has a default of its own, whatever its agent.
#[test]
fn each_account_starts_with_the_profile_that_someone_chose_for_it() {
    let mut desk = Desk::new();
    let codex = profile(Provider::Codex, "w", "Work 2");
    desk.setup.profiles.push(codex.clone());
    let plain = ["one", "two"].map(|name| profile(Provider::Codex, name, name));
    desk.setup.profiles.extend(plain);
    desk.show();
    let texts = desk.bench.texts();
    let place = |words: &str| {
        texts
            .iter()
            .position(|text| text.starts_with(words))
            .unwrap()
    };
    // The accounts come first, and a name without one says nothing about it.
    assert!(place("Default Work profile") < place("Work 2"));
    assert!(place("Work 2") < place("Personal"));
    assert!(place("Personal") < place("Other profiles"));
    assert!(place("Other profiles") < place("Old") && place("Old") < place("one"));
    assert!(
        desk.bench
            .offers("Default Work profile: Claude Code · Work")
    );
    // Until someone chooses one, new Codex work starts with the first of all.
    assert!(desk.bench.offers("Default Codex profile: Work 2"));
    // Personal has only one.
    assert!(!desk.bench.says("Default Personal profile"));

    let pick = "Default Work profile: Claude Code · Work";
    assert!(desk.press(pick).is_none());
    let first = Change::Choose(Provider::Codex, "w".into(), ProfileChoice::First);
    assert_eq!(desk.press("Codex · Work 2"), change(first));
    desk.setup.defaults = Some(vec![codex.schedule_key()]);
    desk.show();
    assert!(desk.bench.offers("Default Work profile: Codex · Work 2"));
    assert!(desk.bench.offers("Default Codex profile: Work 2"));

    // Work can't start with an agent that isn't there.
    desk.setup.agents[1].executable = None;
    desk.show();
    assert!(!desk.bench.says("Default Work profile"));
}

/// The name of a new profile carries its account.
#[test]
fn a_new_profile_belongs_to_the_account_that_someone_chose() {
    let mut desk = Desk::new();
    desk.press("Add agent profile");
    desk.press("Account: Work");
    desk.press("Personal");
    desk.write("Profile name", "Studio");
    let add = |name: &str| change(Change::Save(Provider::Claude, None, name.into()));
    assert_eq!(desk.press("Add profile"), add("Personal · Studio"));
    desk.press("Cancel");

    desk.press("Add agent profile");
    desk.write("Profile name", "Personal 2");
    let words = "This name says Personal. Choose Personal as the account, or another name.";
    assert!(desk.bench.says(words));
    assert!(!desk.bench.offers("Add profile"));
    desk.press("Account: Work");
    desk.press("Personal");
    assert_eq!(desk.press("Add profile"), add("Personal 2"));
}

#[test]
fn new_work_starts_with_the_chosen_profile_and_a_removed_one_comes_back() {
    let mut desk = Desk::new();
    // An older computer keeps one default for each agent.
    desk.setup.defaults = None;
    desk.show();
    // Every profile keeps its place, whichever one comes first.
    let texts = desk.bench.texts();
    let place = |words: &str| texts.iter().position(|text| text == words).unwrap();
    assert!(place("Old") < place("Personal") && place("Personal") < place("Work"));
    assert!(desk.bench.says("Claude Code · Removed from launcher"));
    assert!(desk.bench.offers("Default Claude Code profile: Work"));

    assert!(desk.press("Default Claude Code profile: Work").is_none());
    let first = Change::Choose(Provider::Claude, "a".into(), ProfileChoice::First);
    assert_eq!(desk.press("Personal"), change(first));
    let hide = Change::Choose(Provider::Claude, "b".into(), ProfileChoice::Hide);
    assert_eq!(desk.press("Remove Claude Code · Work"), change(hide));
    let offer = Change::Choose(Provider::Claude, "c".into(), ProfileChoice::Offer);
    assert_eq!(desk.press("Restore Claude Code · Old"), change(offer));

    // An older host has neither.
    desk.choices = false;
    desk.show();
    assert!(!desk.bench.offers("Default Claude Code profile: Work"));
    assert!(!desk.bench.offers("Remove Claude Code · Work"));
    assert!(desk.bench.offers("Edit Claude Code · Work"));
}

#[test]
fn permanent_deletion_needs_a_local_removed_profile_and_a_second_press() {
    let mut desk = Desk::new();
    let delete = "Delete permanently Claude Code · Old";
    let confirm = "Confirm deletion of Claude Code · Old";
    desk.show();
    assert!(!desk.bench.offers(delete));
    desk.setup.can_delete_profiles = true;
    desk.show();
    assert!(!desk.bench.offers("Delete permanently Claude Code · Work"));
    assert!(desk.press(delete).is_none());
    assert!(desk.press("Keep Claude Code · Old").is_none());
    desk.show();
    assert!(!desk.bench.offers(confirm));
    assert!(desk.press(delete).is_none());
    let profile = desk.setup.hidden[0].clone();
    assert_eq!(desk.press(confirm), change(Change::Delete(profile.clone())));
    assert!(Change::Delete(profile.clone()).there().is_none());
    assert!(desk.press(delete).is_none());
    desk.setup.hidden.clear();
    let mut roster = Roster::here(&desk.setup, None);
    roster.choices = true;
    assert!(
        desk.settings
            .take(Press::ConfirmDelete(profile), Some(&roster))
            .is_none()
    );
}

#[test]
fn a_profile_needs_a_name_of_its_own() {
    let mut desk = Desk::new();
    assert!(desk.press("Add agent profile").is_none());
    assert!(!desk.bench.offers("Add profile"));
    // A removed profile keeps its name.
    desk.setup.hidden[0].name = "Work · Old".into();
    desk.write("Profile name", "OLD");
    assert!(desk.bench.says("That name is already in use."));
    assert!(!desk.bench.offers("Add profile") && desk.settings.has_unfinished_input());
    desk.write("Profile name", " 2");
    let add = Change::Save(Provider::Claude, None, "Work · OLD 2".into());
    assert_eq!(desk.press("Add profile"), change(add));
    assert!(desk.press("Cancel").is_none());
    assert!(!desk.settings.has_unfinished_input());

    assert!(desk.press("Edit Claude Code · Work").is_none());
    assert!(!desk.bench.offers("Save profile") && !desk.settings.has_unfinished_input());
    let sign_in = Change::SignIn(Provider::Claude, "b".into(), false);
    assert_eq!(desk.press("Sign in"), change(sign_in));
    desk.write("Profile name", " 3");
    let save = Change::Save(Provider::Claude, Some("b".into()), "Work 3".into());
    assert_eq!(desk.press("Save profile"), change(save));
}

#[test]
fn a_command_of_ones_own_needs_a_name_and_a_command() {
    let mut desk = Desk::new();
    desk.press("Add agent profile");
    desk.press("Agent: Claude Code");
    desk.press("Custom CLI");
    desk.write("Profile name", "mine");
    assert!(desk.bench.says("That name is already in use."));
    desk.write("Profile name", " two");
    assert!(!desk.bench.offers("Add profile"));
    desk.write("Launch command", "mine --fast {task} ");
    let add = Change::Command(None, "mine two".into(), "mine --fast {task}".into());
    assert_eq!(desk.press("Add profile"), change(add));
}

#[test]
fn an_agent_that_togle_found_or_that_was_removed_can_be_added() {
    let mut desk = Desk::new();
    desk.press("Add agent profile");
    desk.press("Agent: Claude Code");
    desk.press("goose");
    assert!(desk.bench.says("Starts with: term-goose run"));
    let found = ListedAgent::Program("term-goose".into());
    assert_eq!(desk.press("Add agent"), change(Change::List(found, true)));
    desk.press("Agent: goose");
    desk.press("Hermes");
    let back = change(Change::List(ListedAgent::Provider(Provider::Hermes), true));
    assert_eq!(desk.press("Add agent"), back);
    desk.press("Cancel");
    assert_eq!(desk.press("Restore Hermes"), back);
}

#[test]
fn removing_an_agent_always_asks_before_stopping_terminals() {
    let mut desk = Desk::new();
    for (name, agent) in [
        ("Mine", ListedAgent::Program("term-mine".into())),
        ("Aider", ListedAgent::Program("term-aider".into())),
        ("Claude Code", ListedAgent::Provider(Provider::Claude)),
    ] {
        let ask = format!("Remove {name} from Togle");
        assert!(desk.press(&ask).is_none());
        assert!(desk.bench.says(&format!("{ask}?")));
        assert!(desk.press(&format!("Keep {name}")).is_none());
        assert!(desk.settings.removing.is_none());
        assert!(desk.press(&ask).is_none());
        let removed = desk.press(&format!("Remove {name}"));
        assert_eq!(removed, change(Change::List(agent, false)));
        assert!(desk.settings.removing.is_none());
    }
}

#[test]
fn updates_apply_to_managed_programs_and_legacy_hosts_cannot_stop_a_running_command() {
    let mut desk = Desk::new();
    desk.show();
    assert!(!desk.bench.says("Update to"));
    desk.setup.agents[0].managed = Some(ManagedAgentVersion {
        installed: "2.0.0".into(),
        available: Some("2.1.0".into()),
    });
    desk.setup.agents[0].can_install = true;
    let update = desk.press("Update Claude Code to 2.1.0");
    assert_eq!(update, change(Change::Install(Provider::Claude)));
    desk.safe_edits = false;
    assert!(desk.press("Edit Mine").is_none());
    assert!(desk.settings.form.is_none() && desk.settings.error.is_some());
}

#[test]
fn a_command_is_saved_only_when_it_changed() {
    let mut desk = Desk::new();
    assert!(desk.press("Edit Mine").is_none());
    assert!(!desk.settings.has_unfinished_input());
    assert!(!desk.bench.offers("Save command"));
    desk.write("Launch command", " --fast");
    assert!(desk.settings.has_unfinished_input());
    let save = Change::Command(
        Some("term-mine".into()),
        "Mine".into(),
        "term-mine run --fast".into(),
    );
    assert_eq!(desk.press("Save command"), change(save));
    assert!(desk.press("Cancel").is_none());
    assert!(desk.settings.form.is_none());
}

#[test]
fn a_missing_agent_shows_how_to_install_it() {
    let mut desk = Desk::new();
    desk.setup.agents[0].executable = None;
    desk.show();
    assert!(desk.bench.says("Not found on this computer"));
    let Some(Wish::Clipboard(line)) = desk.press("Copy the line that installs Claude Code") else {
        panic!("the line is not copied");
    };
    assert!(line.contains("https://claude.ai/"));
    assert!(desk.bench.says("Copied"));
}

#[test]
fn a_paired_computer_gets_the_same_changes() {
    let there = |change: Change| serde_json::to_value(change.there()).unwrap();
    let added = there(Change::Save(Provider::Codex, None, "Work".into()));
    assert_eq!(added["operation"], "add_profile");
    let renamed = there(Change::Save(
        Provider::Codex,
        Some("a".into()),
        "Work".into(),
    ));
    assert_eq!(renamed["operation"], "rename_profile");
    let first = Change::Choose(Provider::Codex, "a".into(), ProfileChoice::First);
    assert_eq!(there(first)["choice"], "first");
    let code = there(Change::SignIn(Provider::Codex, "a".into(), true));
    assert_eq!(code["operation"], "sign_in");
    // Its other agents can only change over there.
    let own = Change::List(ListedAgent::Program("term-mine".into()), false);
    assert!(own.there().is_none());
    assert!(
        Change::SignIn(Provider::Claude, "a".into(), false)
            .there()
            .is_none()
    );
}
