//! What the made-up computers say about the settings, and steps through it.
use super::{
    Tour,
    sample::{HERE, Work, read},
};
use crate::phone::{Operation, Update, look::AppChoice};
use anyhow::{Result, anyhow};
use eframe::egui::{
    Event, Modifiers, MouseWheelUnit,
    accesskit::{Node, Role, Toggled},
    pos2, vec2,
};
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use togle_native_terminal::pages::settings::Appearance;
use togle_session::account_plan::{self, PlanState, Standing};

/// How the first computer treats this phone.
#[derive(Default)]
pub struct Access {
    /// It took back terminal input and the calendar.
    pub withdrawn: bool,
    /// It answers nobody.
    pub away: bool,
}

/// Comes before the answers that all areas share. It hands back what it does
/// not answer.
pub fn answer(work: &mut Work, operation: Operation) -> Result<Result<Update>, Box<Operation>> {
    match &operation {
        Operation::Sessions(host)
        | Operation::Project(host, ..)
        | Operation::TaskFeed(host, ..)
        | Operation::Chat(host, ..)
            if work.access.away && host == HERE =>
        {
            Ok(Err(anyhow!("This computer is away.")))
        }
        Operation::PlanSetup(host) if host == HERE => {
            let said = read(json!({"result": "setup", "data": profiles()}));
            Ok(said.map(|setup| Update::PlanSetup(host.clone(), Box::new(setup))))
        }
        _ => Err(Box::new(operation)),
    }
}

/// The agents of the first computer and the accounts that they work with.
fn profiles() -> Value {
    let agent = |provider: &str| {
        json!({"provider": provider, "installed": true, "can_install": false,
            "installing": false})
    };
    let profile = |provider: &str, name: &str| {
        let id = name.to_lowercase();
        json!({"provider": provider, "id": id, "name": name})
    };
    json!({
        "folder": "storefront",
        "agents": [agent("codex"), agent("claude")],
        "profiles": [profile("codex", "Work"), profile("claude", "Work 2"),
            profile("claude", "Personal")],
        "hidden": [profile("codex", "Personal 2")],
        "profile_choices": true,
        "defaults": [],
    })
}

/// The look of the app and of its terminals is a choice of this phone. The
/// profiles, the usage and Ask Geni show what the computers say.
#[test]
#[ignore = "it draws pictures"]
fn tour_of_choices_on_the_phone() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.rest(2.);
    tour.press("Settings");
    tour.press("General");
    tour.see("Hide Togle in screen captures");
    tour.press("Light");
    let light = tour.phone.prefs.app;
    assert_eq!(light, AppChoice::read(&tour.store), "it is saved");
    assert_eq!(light.look, Appearance::Light);
    tour.press("Dark");
    assert_eq!(tour.phone.prefs.app.look, Appearance::Dark);
    tour.press("Hide Togle in screen captures");
    assert!(AppChoice::read(&tour.store).hidden);
    tour.press("System");
    let kept = AppChoice::read(&tour.store);
    assert_eq!((kept.look, kept.hidden), (Appearance::System, true));

    tour.press("All settings");
    tour.press("Tasks & terminal");
    tour.see("15 px");
    tour.press("Bigger text");
    tour.see("16 px");
    tour.press("Reset text size");
    tour.see("15 px");
    tour.picture("settings-terminal");

    tour.press("All settings");
    tour.press("Agent profiles");
    tour.see("Work 2");
    tour.see("Manage profiles from the desktop.");
    let asked = tour.asked("plan setup");
    tour.rest(3.);
    assert_eq!(tour.asked("plan setup"), asked, "it asks once");
    tour.press("connected tools");
    tour.see("Shared connections");

    tour.press("All settings");
    tour.press("Usage & reserve");
    tour.see("Keep in reserve");
    tour.press("All settings");
    tour.press("Ask Geni");
    // The phone knows two computers, and Ask Geni did not open yet.
    tour.see("Choose the computer that answers there.");
    tour.press("Open");
    // Only one of them lets it ask Geni.
    tour.see("Geni computer: Studio PC");
    tour.press("Close Ask Geni");
    tour.press("Settings");
    tour.press("Ask Geni");
    tour.see("Device access");
    tour.press("Device access");
    tour.see("Access for Pixel 9");
}

#[test]
#[ignore = "it draws pictures"]
fn tour_of_settings() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.rest(2.);
    let email = tour.phone.account.clone().unwrap();
    let free = PlanState {
        standing: Standing::Known(account_plan::Access::default()),
        ..PlanState::default()
    };
    tour.phone.plan.tell(&email, free);
    tour.press("Settings");
    tour.picture("settings");
    for (page, name) in [
        ("General", "settings-general"),
        ("Account & plan", "settings-account"),
        ("Connected tools", "settings-tools"),
        ("Devices & access", "settings-devices"),
        ("Ask Geni", "settings-geni"),
        ("Agent profiles", "settings-profiles"),
        ("Usage & reserve", "settings-usage"),
        ("Updates", "settings-updates"),
    ] {
        tour.press(page);
        if page == "Account & plan" {
            tour.see("Togle Free");
            tour.see("Manage on desktop");
        }
        tour.picture(name);
        tour.press("All settings");
    }
}

impl Tour {
    /// Moves what is under a finger in the middle of the page.
    pub(super) fn turn(&mut self, by: f32) {
        let wheel = Event::MouseWheel {
            unit: MouseWheelUnit::Point,
            delta: vec2(0., by),
            modifiers: Modifiers::NONE,
        };
        self.frame(vec![Event::PointerMoved(pos2(195., 600.)), wheel]);
        self.rest(0.6);
        self.frame(vec![Event::PointerGone]);
        self.rest(0.1);
    }
}

/// The rights of this phone on each computer. The phone only shows them, and
/// a server with an older Togle does not tell them.
#[test]
#[ignore = "it draws pictures"]
fn tour_of_devices_and_access() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.rest(2.);
    let email = tour.phone.account.clone().unwrap();
    tour.phone.plan.tell(&email, PlanState::default());
    tour.press("Settings");
    tour.press("Devices & access");
    tour.see("Access for Pixel 9");
    tour.rest(0.5);
    tour.picture("access-computer");
    tour.see("Change phone access on the managing computer.");
    let switch = |tour: &mut Tour, name: &str| {
        for step in 0.. {
            let mut nodes = tour.nodes.iter();
            let named = |node: &Node| node.label() == Some(name) && node.toggled().is_some();
            if let Some((_, node)) = nodes.find(|(_, node)| named(node)) {
                return (node.toggled() == Some(Toggled::True), node.is_disabled());
            }
            assert!(step < 12, "no switch “{name}”");
            // Down to the end, and then once more from the top.
            tour.turn(if step == 6 { 5000. } else { -300. });
        }
        unreachable!();
    };
    // Only a computer changes them.
    let changes = |tour: &Tour| {
        let mut nodes = tour.nodes.iter();
        nodes.any(|(_, node)| node.role() == Role::CheckBox && !node.is_disabled())
    };
    for (name, on) in [
        ("Allow Geni on phone", true),
        ("Share tasks with phone", true),
        ("Allow phone terminal input", true),
        ("Allow automatic tasks", false),
        ("Allow YOLO on phone", false),
    ] {
        assert_eq!(switch(&mut tour, name), (on, true), "{name}");
        assert!(!changes(&tour));
    }
    tour.picture("access-end");
    tour.press("More permissions");
    assert_eq!(switch(&mut tour, "Set up agents"), (true, true));
    assert!(!changes(&tour));
    tour.picture("access-more");

    // DEV-02 and DEV-04: a computer takes rights back while the page is open.
    tour.work.lock().unwrap().access.withdrawn = true;
    let end = Instant::now() + Duration::from_secs(20);
    while switch(&mut tour, "Allow phone terminal input").0 {
        assert!(Instant::now() < end, "the page keeps the old rights");
        tour.rest(0.2);
    }
    for (name, on) in [
        ("Share Calendar with phone", false),
        ("Share tasks with phone", true),
        ("Allow Geni on phone", true),
    ] {
        assert_eq!(switch(&mut tour, name), (on, true), "{name}");
    }
    tour.picture("access-withdrawn");
    // It goes away, and Reconnect asks it again.
    tour.work.lock().unwrap().access.away = true;
    tour.turn(5000.);
    let end = Instant::now() + Duration::from_secs(30);
    let offline = |tour: &Tour| tour.texts().iter().any(|text| text == "Reconnect");
    while !offline(&tour) {
        assert!(Instant::now() < end, "it still counts as online");
        tour.rest(0.2);
    }
    tour.see("This is what it last allowed.");
    tour.picture("access-offline");
    tour.work.lock().unwrap().access.away = false;
    tour.press("Reconnect");
    let end = Instant::now() + Duration::from_secs(20);
    while offline(&tour) {
        assert!(Instant::now() < end, "it stays offline");
        tour.rest(0.2);
    }
    tour.press("VEGA");
    tour.see("Update Togle on VEGA to see every permission here.");
    assert!(
        !tour
            .texts()
            .iter()
            .any(|text| text == "Allow YOLO on phone")
    );
    tour.picture("access-older");
    tour.press("Pixel 9");
    tour.see("Shared computers");
    tour.picture("access-phone");
    tour.press("Manage access on Studio PC");
    tour.see("Access for Pixel 9");
    tour.press("View sessions");
    tour.see("Storefront");
    assert!(!tour.texts().iter().any(|text| text == "Release notes"));
}
