use super::*;
use crate::{
    launcher::settings::Bench,
    made_up_host::{Held, MadeUpHost},
};
use serde_json::json;
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};
use togle_session::{
    assistant::Identity,
    geni_connections::{Row as Saved, State, View},
    geni_manage::Suggestions,
    memory::View as Known,
    skills::{SkillDraft, SkillResult, SkillSummary},
};

fn accounts() -> Connections {
    let row = |id: &str, name: &str, default: bool| Saved {
        source: Source::Profile(id.into()),
        name: name.into(),
        service: None,
        local: false,
        address: None,
        model: None,
        state: State::Connected,
        default,
        spaces: Vec::new(),
    };
    let mut accounts = Connections::default();
    accounts.receive(View {
        at: "1".into(),
        rows: vec![row("work", "Work", true), row("home", "Personal", false)],
        routes: Vec::new(),
        check: None,
        models: None,
        space: None,
    });
    accounts
}

fn brief() -> SkillSummary {
    let skill = json!({"at": {"id": "s1", "version": 1}, "key": "brief", "name": "Brief",
        "needs_input": false, "summary": "Summarize my open tasks"});
    serde_json::from_value(skill).unwrap()
}

/// What the computer remembers, with a habit that suggests a skill.
fn known() -> Known {
    let known = json!({"at": "1", "enabled": true, "reviewable": ["h1"],
        "habits": [{"id": "h1", "title": "Release notes", "count": 3, "muted": false,
            "at": 1_700_000_000_000_u64, "detail": "You asked for these often."}],
        "notes": [{"id": "n1", "area": "agents", "text": "Show blockers first"}]});
    serde_json::from_value(known).unwrap()
}

fn state() -> Assistant {
    let mut state = Assistant {
        context: Some("work".into()),
        ..Assistant::default()
    };
    state.memory.receive(known(), false);
    let skills = vec![brief()];
    state.skills.receive(SkillResult::Catalog { skills }, false);
    state.name.follow(&Identity {
        name: "Geni".into(),
        at: "1".into(),
    });
    state
}

/// Draws the page and returns what someone pressed since the last time.
fn draw(
    state: &mut Assistant,
    accounts: &Connections,
    control: &Control,
    bench: Step,
) -> Vec<Press> {
    let (bench, act) = bench;
    let mut pressed = Vec::new();
    let mut frame = |ctx: &Context, place: &mut super::super::Place| {
        let around = Around {
            accounts: Ok(accounts),
            hidden: &[],
            control: Some(control),
            problem: None,
            spaces: "Work and Personal".into(),
        };
        if let Some(details) = state.unfolds.take() {
            place.unfold(details);
        }
        pressed.extend(show(ctx, place, page(state, &around)).0);
    };
    match act {
        None => bench.show(&mut frame),
        Some(Act::Press(name)) => bench.press(name, &mut frame),
        Some(Act::Lowest(name)) => bench.press_lowest(name, &mut frame),
        Some(Act::Write(name, words)) => bench.write(name, words, &mut frame),
    }
    pressed
}

type Step<'a> = (&'a mut Bench, Option<Act<'a>>);

enum Act<'a> {
    Press(&'a str),
    Lowest(&'a str),
    Write(&'a str, &'a str),
}

#[test]
fn the_page_offers_what_the_computer_can_change() {
    let control = Control {
        suggestions: Suggestions::Ready,
        ..Control::default()
    };
    let (mut state, accounts) = (state(), accounts());
    let mut bench = Bench::new(Section::Geni);
    draw(&mut state, &accounts, &control, (&mut bench, None));
    for words in [
        "Used in your conversation.",
        "Codex · Work",
        "Show blockers first",
        "Managing agents",
        "/brief",
        "Summarize my open tasks",
        "Work and Personal",
        "Controls Geni assignments. Agents can still message each other.",
    ] {
        assert!(bench.says(words), "{words}: {:#?}", bench.texts());
    }
    assert!(bench.is_on("Geni on this desktop") && bench.is_on("AI suggestions"));
    assert!(bench.is_on("Remember preferences"));

    let mut press = |name: &str| {
        let step = (&mut bench, Some(Act::Press(name)));
        draw(&mut state, &accounts, &control, step)
    };
    let off = Press::Control(Command::Enable { on: false });
    assert_eq!(press("Geni on this desktop"), [off]);
    let pause = Press::Memory(memory::Press::Learn(false));
    assert_eq!(press("Remember preferences"), [pause]);
    let forget = Press::Memory(memory::Press::Forget("n1".into()));
    assert_eq!(press("Forget Show blockers first"), [forget]);
    let step = (&mut bench, Some(Act::Lowest("Connected tools")));
    let pressed = draw(&mut state, &accounts, &control, step);
    assert_eq!(pressed, [Press::Go(Section::Tools)]);
}

#[test]
fn choices_that_the_host_cannot_read_show_why_and_can_be_read_again() {
    let why = "Togle could not read the saved settings of Geni.";
    let control = Control {
        enabled: false,
        unread: Some(why.into()),
        ..Control::default()
    };
    let (mut state, accounts) = (state(), accounts());
    let mut bench = Bench::new(Section::Geni);
    draw(&mut state, &accounts, &control, (&mut bench, None));
    assert!(bench.says(why) && !bench.is_on("Geni on this desktop"));
    let mut press = |name: &str| {
        let step = (&mut bench, Some(Act::Press(name)));
        draw(&mut state, &accounts, &control, step)
    };
    assert_eq!(press("Try again"), [Press::Control(Command::Status)]);
    let on = Press::Control(Command::Enable { on: true });
    assert_eq!(press("Geni on this desktop"), [on]);
}

/// CHT-05. The hidden profile is not offered, and nothing takes its place.
#[test]
fn a_hidden_cli_shows_as_unavailable() {
    let (mut state, accounts, control) = (state(), accounts(), Control::default());
    let mut bench = Bench::new(Section::Geni);
    let mut look = |provider: Provider| {
        let hidden = [AgentProfile {
            provider,
            id: "work".into(),
            name: "Work".into(),
        }];
        bench.show(&mut |ctx: &Context, place: &mut super::super::Place| {
            let around = Around {
                accounts: Ok(&accounts),
                hidden: &hidden,
                control: Some(&control),
                problem: None,
                spaces: "Work and Personal".into(),
            };
            show(ctx, place, page(&mut state, &around));
        });
        (bench.says("Unavailable"), bench.says("Codex · Work"))
    };
    assert_eq!(look(Provider::Codex), (true, false));
    // A Claude profile with the same name is another one.
    assert_eq!(look(Provider::Claude), (false, true));
}

/// Forms and habits stay folded until someone opens them. A draft shows again
/// when an update waits for it.
#[test]
fn a_preference_is_written_changed_and_reviewed_on_this_page() {
    let (mut state, accounts, control) = (state(), accounts(), Control::default());
    let mut bench = Bench::new(Section::Geni);
    let mut act = |state: &mut Assistant, act: Option<Act>| {
        let pressed = draw(state, &accounts, &control, (&mut bench, act));
        (pressed, bench.texts())
    };
    act(&mut state, Some(Act::Press("Edit Show blockers first")));
    state.memory.act(memory::Press::Edit("n1".into()));
    let (pressed, _) = act(
        &mut state,
        Some(Act::Write(memory::FIELD, "Show risks first")),
    );
    assert!(pressed.is_empty() && state.edited());
    let (pressed, _) = act(&mut state, Some(Act::Press("Save preference")));
    assert_eq!(pressed, [Press::Memory(memory::Press::Save)]);
    state.memory.act(memory::Press::Close { sure: true });
    assert!(!state.edited());

    let (_, before) = act(&mut state, None);
    let habit = "Release notes";
    assert!(!before.iter().any(|text| text.contains(habit)));
    state.show_habits();
    let (_, after) = act(&mut state, None);
    assert!(after.iter().any(|text| text.contains(habit)), "{after:#?}");
    let (pressed, _) = act(&mut state, Some(Act::Press("Review skill Release notes")));
    assert_eq!(pressed, [Press::Memory(memory::Press::Review("h1".into()))]);
}

/// The suggestion of a habit becomes an unsaved skill, and only after someone
/// asked for it.
#[test]
fn a_suggested_skill_opens_only_when_someone_reviews_it() {
    let host = MadeUpHost::start(|_, action| {
        let Action::GeniMemory { .. } = action else {
            panic!("another request: {action:?}")
        };
        Some(Reply::GeniMemory(Known {
            suggestion: Some(SkillDraft {
                key: "release-notes".into(),
                name: "Release notes".into(),
                instructions: "Summarize the release notes.".into(),
            }),
            ..known()
        }))
    });
    let mut client = Client::connect(&host.endpoint).unwrap();
    let mut state = state();
    state.read_memory(&mut client);
    assert!(!state.edited() && state.unfolds.is_none());
    let review = Press::Memory(memory::Press::Review("h1".into()));
    state.take(&mut client, review.clone());
    assert!(state.skills.edited() && state.unfolds == Some(skills::NEW));
    assert!(state.problem.is_none());
    state.take(&mut client, review);
    assert!(
        state.problem.is_some(),
        "the first one waits for a decision"
    );
}

/// Takes frames until the host answered every press.
fn settled(state: &mut Assistant, client: &Client) {
    Held::until(|| {
        state.settle(client);
        let waits = state.memory_sent.is_some() || state.skill_sent.is_some();
        (!waits).then_some(())
    });
}

/// A host that pauses the memory, forgets nothing and suggests a skill.
fn held() -> Held {
    counting(Arc::default())
}

/// The same one. `writes` says how many changes of the memory it got.
fn counting(writes: Arc<AtomicUsize>) -> Held {
    let learns = AtomicBool::new(true);
    Held::start(move |action| {
        let command = match action {
            Action::GeniMemory { command, .. } => command,
            Action::GeniSkills { .. } => return None,
            _ => panic!("another request: {action:?}"),
        };
        let view = match command {
            Change::Learn { enabled, .. } => {
                writes.fetch_add(1, Ordering::Relaxed);
                learns.store(enabled, Ordering::Relaxed);
                Known {
                    at: "2".into(),
                    ..known()
                }
            }
            Change::Forget { .. } => {
                writes.fetch_add(1, Ordering::Relaxed);
                return Some(Reply::Error("Not now.".into()));
            }
            Change::ReviewSkill { .. } => Known {
                suggestion: Some(SkillDraft {
                    key: "release-notes".into(),
                    name: "Release notes".into(),
                    instructions: "Summarize the release notes.".into(),
                }),
                ..known()
            },
            _ => known(),
        };
        Some(Reply::GeniMemory(Known {
            enabled: learns.load(Ordering::Relaxed),
            ..view
        }))
    })
}

#[test]
fn a_change_of_the_memory_holds_no_frame_and_an_older_read_never_replaces_it() {
    let writes = Arc::<AtomicUsize>::default();
    let host = counting(writes.clone());
    let (mut client, _window) = host.client();
    let (accounts, control) = (accounts(), Control::default());
    let mut bench = Bench::new(Section::Geni);
    let mut learns = |state: &mut Assistant| {
        draw(state, &accounts, &control, (&mut bench, None));
        bench.is_on("Remember preferences")
    };
    let mut state = state();
    // This one is on its way when someone presses the switch twice.
    state.read_memory(&mut client);
    for _ in 0..2 {
        state.take(&mut client, Press::Memory(memory::Press::Learn(false)));
        assert!(!learns(&mut state));
    }
    host.hold(false);
    settled(&mut state, &client);
    Held::until(|| (host.asked().len() >= 2).then_some(()));
    for _ in 0..5 {
        state.read_memory(&mut client);
        assert!(!learns(&mut state) && state.problem.is_none());
    }
    state.take(&mut client, Press::Memory(memory::Press::Learn(true)));
    settled(&mut state, &client);
    assert!(learns(&mut state));

    // A refusal leaves everything as it was.
    let forget = Press::Memory(memory::Press::Forget("n1".into()));
    state.take(&mut client, forget);
    settled(&mut state, &client);
    assert_eq!(state.problem.as_deref(), Some("Not now."));
    assert!(learns(&mut state) && bench.says("Show blockers first"));
    // Two presses in a row went out once.
    assert_eq!(writes.load(Ordering::Relaxed), 3);
}

#[test]
fn a_suggestion_opens_only_while_its_press_is_the_last_one() {
    let host = held();
    let (mut client, _window) = host.client();
    for counts in [true, false] {
        let mut state = state();
        host.hold(true);
        let review = Press::Memory(memory::Press::Review("h1".into()));
        state.take(&mut client, review.clone());
        state.take(&mut client, review);
        if !counts {
            state.take(&mut client, Press::Skill(skills::Press::Ask(None)));
        }
        host.hold(false);
        settled(&mut state, &client);
        assert_eq!(state.skills.edited(), counts);
        assert_eq!(state.unfolds.is_some(), counts);
        assert!(state.problem.is_none());
    }
    assert_eq!(host.asked(), ["GeniMemory"; 2]);
}

#[test]
fn a_lost_answer_says_so_and_keeps_the_words() {
    let host = held();
    let (mut client, _window) = host.client();
    let mut state = state();
    let suggested = SkillDraft {
        key: "release-notes".into(),
        name: "Release notes".into(),
        instructions: "Summarize the release notes.".into(),
    };
    state.skills.review(suggested).unwrap();
    for _ in 0..2 {
        state.take(&mut client, Press::Skill(skills::Press::Save));
    }
    assert!(!state.skills_changed);
    host.hold(false);
    settled(&mut state, &client);
    assert_eq!(state.problem.as_deref(), Some(UNCLEAR));
    assert!(state.skills.edited() && state.skills_changed);
    assert_eq!(host.asked(), ["GeniSkills"]);
}

#[test]
fn another_account_drops_what_is_on_its_way() {
    let host = held();
    let (mut client, _window) = host.client();
    let mut state = Assistant {
        generation: client.generation(),
        ..state()
    };
    state.take(&mut client, Press::Memory(memory::Press::Learn(false)));
    assert!(state.memory_sent.is_some());
    let saved = GeniConnection {
        profile: Some("home".into()),
        context: Some("home".into()),
        available: true,
        memory: false,
        history: true,
        model: None,
        chat_model: None,
        assistant: None,
        storage: None,
        unavailable: false,
    };
    state.refresh(&Context::default(), &mut client, &saved);
    assert!(state.memory_sent.is_none());
    assert_eq!(state.problem.as_deref(), Some(UNCLEAR));
    host.hold(false);
}
