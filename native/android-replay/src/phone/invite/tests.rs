use super::*;
use eframe::egui::{self, Event, accesskit};
use std::collections::VecDeque;
use togle_native_reach::DeviceKind;

/// An invitation that answers with the given steps, one for each poll. It
/// adds the device only after someone said yes.
struct Script {
    steps: VecDeque<Option<InviteStep>>,
    approved: bool,
    canceled: Arc<Mutex<bool>>,
    /// What happens on the screen before a poll, by its number.
    screen: Box<dyn FnMut(usize)>,
    polls: usize,
}

impl Held for Script {
    fn poll(&mut self) -> Result<Option<InviteStep>> {
        (self.screen)(self.polls);
        self.polls += 1;
        assert!(self.polls < 50, "The invitation never ends");
        if matches!(self.steps.front(), Some(Some(InviteStep::Added))) && !self.approved {
            return Ok(None);
        }
        Ok(self.steps.pop_front().flatten())
    }

    fn approve(&mut self) -> Result<()> {
        assert!(!self.approved, "Asked twice");
        self.approved = true;
        Ok(())
    }

    fn cancel(self) {
        *self.canceled.lock().unwrap() = true;
    }
}

fn script(steps: Vec<InviteStep>, screen: impl FnMut(usize) + 'static) -> Script {
    Script {
        steps: steps.into_iter().map(Some).collect(),
        approved: false,
        canceled: Default::default(),
        screen: Box::new(screen),
        polls: 0,
    }
}

fn review(name: &str) -> InviteStep {
    InviteStep::Review {
        name: name.into(),
        kind: DeviceKind::Computer,
    }
}

/// Draws the dialog and returns its words, and what a press on `label` asks for.
fn draw(stage: &Stage, label: &str) -> (Vec<String>, Option<Press>) {
    let ctx = egui::Context::default();
    togle_native_terminal::theme::apply(&ctx);
    ctx.enable_accesskit();
    let mut press = None;
    let mut frame = |events: Vec<Event>| {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(360., 720.),
            )),
            events,
            ..Default::default()
        };
        ctx.run(input, |ctx| {
            let mut computers = Computers::default();
            let shown = dialog(Fields::new(ctx), stage, None, &mut computers);
            let seen = view::dialog(ctx, Id::new("add-device"), true, shown);
            press = press.or(seen.actions.into_iter().next());
        })
    };
    let mut words = Vec::new();
    let mut target = None;
    // A new dialog only finds its size in the first frame.
    frame(Vec::new());
    let output = frame(Vec::new());
    for (id, node) in output.platform_output.accesskit_update.unwrap().nodes {
        if node.role() == accesskit::Role::TextRun {
            continue;
        }
        let text = node.label().or(node.value()).unwrap_or_default().to_owned();
        if text == label && node.role() == accesskit::Role::Button {
            target = Some(id);
        }
        words.push(text);
    }
    if let Some(target) = target {
        frame(vec![Event::AccessKitActionRequest(
            accesskit::ActionRequest {
                action: accesskit::Action::Click,
                target,
                data: None,
            },
        )]);
    }
    (words, press)
}

fn says(words: &[String], text: &str) -> bool {
    words.iter().any(|word| word == text)
}

#[test]
fn the_device_joins_only_after_a_yes_and_keeps_its_name() {
    let invite = Invitation::new("Studio PC");
    let screen = invite.clone();
    let steps = vec![InviteStep::Joined, review("Laptop"), InviteStep::Added];
    let held = script(steps, move |poll| match poll {
        1 => assert!(matches!(screen.progress().stage, Stage::Checking)),
        5 => {
            // Nothing happened during three more polls. Now someone agrees.
            assert!(matches!(&screen.progress().stage, Stage::Review(name) if name == "Laptop"));
            screen.add();
            assert!(matches!(&screen.progress().stage, Stage::Adding(name) if name == "Laptop"));
        }
        _ => {}
    });
    assert!(invite.hold(held).unwrap());
    let stage = invite.progress().stage.clone();
    let (words, press) = draw(&stage, "Done");
    assert!(says(&words, "Device added") && says(&words, "Laptop was added."));
    assert_eq!(press, Some(Press::Close));
}

#[test]
fn cancel_reaches_the_other_device_and_later_steps_change_nothing() {
    let invite = Invitation::new("Studio PC");
    let screen = invite.clone();
    let held = script(vec![InviteStep::Joined, review("Laptop")], move |poll| {
        if poll == 1 {
            screen.fail("This invitation expired. Create a new one.");
        }
    });
    let canceled = held.canceled.clone();
    assert!(!invite.hold(held).unwrap());
    assert!(*canceled.lock().unwrap());
    let stage = invite.progress().stage.clone();
    let (words, press) = draw(&stage, "Done");
    let expired = "This invitation expired. Create a new one.";
    assert!(says(&words, expired) && !says(&words, "Add Laptop?"));
    assert_eq!(press, Some(Press::Close));
}

#[test]
fn each_step_offers_the_answers_of_the_original() {
    let open = Stage::Open {
        code: Zeroizing::new("togle-pair:v2:fixture".into()),
        expires: u64::MAX,
    };
    let (words, press) = draw(&open, "Share invitation");
    assert_eq!(press, Some(Press::Share));
    assert!(says(&words, "Cancel invitation"));
    assert!(!words.iter().any(|word| word.contains("togle-pair")));

    let (words, press) = draw(&Stage::Review("Laptop".into()), "Add device");
    assert_eq!(press, Some(Press::Add));
    assert!(says(&words, "Add Laptop?"));
    assert!(says(
        &words,
        "It will share this phone’s access to your devices."
    ));

    // The computer decides now, so neither button works.
    for label in ["Adding…", "Cancel invitation"] {
        assert_eq!(draw(&Stage::Adding("Laptop".into()), label).1, None);
    }
    for stage in [Stage::Creating, Stage::Checking] {
        let (words, press) = draw(&stage, "Cancel invitation");
        assert_eq!(press, Some(Press::Close));
        assert!(!says(&words, "Share invitation"));
    }
}

#[test]
fn problems_name_the_managing_computer() {
    let invite = Invitation::new("Studio PC");
    let words = |text: &str| invite.words(&anyhow::anyhow!("{text}"));
    let closed = "Open Togle on Studio PC to add a device.";
    assert_eq!(words("This host is offline"), closed);
    assert_eq!(words("The host did not reply"), closed);
    assert_eq!(words("Anything else"), "Anything else");
    assert!(!invite.run(Err(anyhow::anyhow!("This host is offline"))));
    assert!(matches!(&invite.progress().stage, Stage::Failed(why) if why == closed));
    assert!(!invite.is_running());
}

#[test]
fn only_other_computers_are_suggested_and_a_mismatch_cannot_join() {
    let invite = Invitation::new("Home PC");
    {
        let mut progress = invite.progress();
        let picker = &mut progress.computers;
        picker.options(
            ["Home PC", "Office PC", "office pc", "bad\nname"]
                .map(str::to_owned)
                .to_vec(),
            &[("owner".into(), "Home PC".into())],
        );
        assert_eq!(picker.names, ["Office PC"]);
        picker.chosen = Some(picker.names[0].clone());
    }
    for reply in [
        review("Other PC"),
        InviteStep::Review {
            name: "Office PC".into(),
            kind: DeviceKind::Phone,
        },
    ] {
        let selected = Invitation::new("Home PC");
        selected.progress().computers.chosen = invite.progress().computers.chosen.clone();
        let held = script(vec![InviteStep::Joined, reply], |_| {});
        let canceled = held.canceled.clone();
        assert!(!selected.hold(held).unwrap());
        assert!(*canceled.lock().unwrap());
        assert!(
            matches!(&selected.progress().stage, Stage::Failed(why) if why.contains("Office PC"))
        );
    }
    let screen = invite.clone();
    let held = script(vec![review("Office PC"), InviteStep::Added], move |turn| {
        if turn == 2 {
            assert!(matches!(&screen.progress().stage, Stage::Review(_)));
            screen.add();
        }
    });
    assert!(invite.hold(held).unwrap());
}

#[test]
fn the_phone_can_filter_and_pick_a_computer_without_sharing_the_invitation() {
    let ctx = Context::default();
    togle_native_terminal::theme::apply(&ctx);
    ctx.enable_accesskit();
    let stage = Stage::Open {
        code: Zeroizing::new("togle-pair:v2:fixture".into()),
        expires: u64::MAX,
    };
    let mut computers = Computers::default();
    computers.options(vec!["Office PC".into(), "Studio Mac".into()], &[]);
    let mut frame = |events: Vec<Event>| {
        let mut rect = None;
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(360., 720.),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                let shown = dialog(Fields::new(ctx), &stage, None, &mut computers);
                let seen = view::dialog(ctx, Id::new("add-device"), true, shown);
                rect = seen.place("computer");
                computers.pick(ctx, rect);
                assert!(seen.actions.is_empty());
            },
        );
        (
            rect.unwrap(),
            out.platform_output.accesskit_update.unwrap().nodes,
        )
    };
    frame(vec![]);
    let (field, _) = frame(vec![]);
    let click = |pos| {
        vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
            Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ]
    };
    frame(click(field.center()));
    frame(vec![Event::Text("studio".into())]);
    let (_, nodes) = frame(vec![]);
    let option = nodes.iter().find(|(_, n)| n.label() == Some("Studio Mac"));
    assert!(!nodes.iter().any(|(_, n)| n.label() == Some("Office PC")));
    let (target, _) = option.expect("matching computer in the list");
    frame(vec![Event::AccessKitActionRequest(
        accesskit::ActionRequest {
            action: accesskit::Action::Click,
            target: *target,
            data: None,
        },
    )]);
    assert_eq!(computers.chosen.as_deref(), Some("Studio Mac"));
    assert_eq!(computers.query, "Studio Mac");
}
