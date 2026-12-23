use super::*;

fn sample(at: &str, text: &str) -> View {
    View {
        at: at.into(),
        enabled: true,
        notes: vec![Preference {
            id: "one".into(),
            area: Area::Agents,
            text: text.into(),
        }],
        habits: vec![],
        reviewable: vec![],
        suggestion: None,
    }
}

#[test]
fn recognized_preferences_open_the_editor_after_desktop_approval() {
    use togle_session::geni_workspace::{Target, commands::preference};
    let mut assistant = AssistantSettings::default();
    for command in [
        "/memory",
        "/remember test",
        "Remember my name",
        "Please remember that I like lists",
        "What do you know about me?",
        "Review preferences",
        "Show my habits",
        "/settings",
    ] {
        assert!(preference(command).is_some());
        assert!(
            assistant
                .open_requested(&Target::Preferences, command)
                .is_err()
        );
    }
    for text in [
        "Do you remember that?",
        "Remember that appointment?",
        "/remembering",
    ] {
        assert!(preference(text).is_none())
    }
    assistant.memory.configure(true);
    assistant
        .open_requested(
            &Target::Preferences,
            "  Please   REMEMBER that I like short meeting notes.",
        )
        .unwrap();
    assert!(assistant.shown() && assistant.dirty());
    let edit = assistant.memory.edit.as_ref().unwrap();
    assert!(edit.area == Area::Meeting);
    assert_eq!(edit.text, "I like short meeting notes.");
    assert!(matches!(
        assistant.memory.take_request(),
        Some(Command::Open)
    ));
    assistant.memory.receive(sample("start", "Test"));
    assert!(assistant.memory.take_request().is_none());
    assistant.memory.back();
    assert!(assistant.memory.confirm_discard && assistant.dirty());
    assistant.memory.back();
    assert!(!assistant.dirty());
}

#[test]
fn interrupted_saves_never_replay_or_replace_another_devices_edit() {
    let mut memory = Memory::default();
    memory.configure(true);
    memory.open(None);
    assert!(matches!(memory.take_request(), Some(Command::Open)));
    let first = sample("first", "Original");
    let mut edit = Edit::new(Some(first.notes[0].clone()), "");
    edit.text = "My edit".into();
    memory.receive(first);
    memory.queued = edit.update(memory.view.as_ref().unwrap());
    memory.edit = Some(edit);
    assert!(matches!(
        memory.take_request(),
        Some(Command::Preference { .. })
    ));
    memory.suspend();
    memory.receive(sample("stale", "My edit"));
    assert!(memory.view.is_none() && memory.dirty());
    assert!(matches!(memory.take_request(), Some(Command::Open)));
    memory.receive(sample("second", "Other edit"));
    assert!(memory.take_request().is_none());
    let edit = memory.edit.as_ref().unwrap();
    assert_eq!(edit.text, "My edit");
    assert!(edit.update(memory.view.as_ref().unwrap()).is_none());
    let previous = edit.id;
    memory.configure(false);
    assert!(!memory.shown() && !memory.dirty());
    memory.configure(true);
    memory.open(Some("Private"));
    assert_ne!(previous, memory.edit.as_ref().unwrap().id);
}

#[test]
fn a_save_waits_for_its_turn_while_the_editor_is_drawn() {
    let mut memory = Memory::default();
    memory.configure(true);
    memory.open(Some("Short notes"));
    memory.take_request();
    memory.receive(sample("1", "Now"));
    let edit = memory.edit.as_ref().unwrap();
    memory.queued = edit.update(memory.view.as_ref().unwrap());
    let ctx = egui::Context::default();
    crate::theme::apply(&ctx);
    for _ in 0..3 {
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let touch = crate::ui::Density::Touch;
                memory.show(ui, touch, ("Geni", "Studio PC"), true);
            });
        });
    }
    assert!(matches!(
        memory.take_request(),
        Some(Command::Preference { .. })
    ));
}

#[test]
fn only_saved_revision_completes_an_edit() {
    let mut memory = Memory::default();
    memory.configure(true);
    memory.open(Some("Always lead with risks"));
    memory.take_request();
    memory.receive(sample("1", "Now"));
    memory.queued = memory
        .edit
        .as_ref()
        .unwrap()
        .update(memory.view.as_ref().unwrap());
    assert!(matches!(memory.take_request(),Some(Command::Preference{at,..})if at=="1"));
    memory.failed(togle_session::memory::CHANGED.into());
    assert!(memory.dirty());
    memory.refresh();
    assert!(matches!(memory.take_request(), Some(Command::Open)));
    memory.receive(sample("2", "Updated"));
    assert!(memory.dirty() && memory.take_request().is_none());
    memory.queued = memory
        .edit
        .as_ref()
        .unwrap()
        .update(memory.view.as_ref().unwrap());
    assert!(matches!(memory.take_request(),Some(Command::Preference{at,..})if at=="2"));
    memory.receive(sample("3", "Updated"));
    assert!(!memory.dirty() && memory.edit.is_none());
}

#[test]
fn reviewed_skill_opens_a_dirty_editor_and_never_saves_automatically() {
    use togle_session::skills::SkillDraft;
    let mut assistant = AssistantSettings::default();
    let mut skills = super::super::Skills::default();
    skills.configure(true);
    assistant.memory.configure(true);
    assistant.memory.open(None);
    assert!(matches!(
        assistant.memory.take_request(),
        Some(Command::Open)
    ));
    let mut view = sample("at", "Short");
    view.suggestion = Some(SkillDraft {
        name: "Review report".into(),
        key: "review-report".into(),
        instructions: "Review report for {input}".into(),
    });
    // Merely reading preferences never opens an editor, even if a peer
    // supplied an unexpected draft on a background refresh.
    assistant.receive_memory(view.clone(), &mut skills);
    assert!(!skills.shown() && assistant.shown());
    assistant.memory.queued = Some(Command::ReviewSkill {
        at: "at".into(),
        id: "test".into(),
    });
    assert!(matches!(
        assistant.memory.take_request(),
        Some(Command::ReviewSkill { .. })
    ));
    assistant.receive_memory(view, &mut skills);
    assert!(!assistant.shown());
    assert!(skills.dirty() && skills.shown());
    assert!(skills.take_request().is_none());
}
