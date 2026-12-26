//! The plan of the account that the made-up host tells, and the steps to the
//! dialogs about Pro.
use super::{Tour, sample::Work, sample::reply};
use crate::{launcher::Page, plans::Feature};
use serde_json::{Value, json};
use togle_session::account_plan::Answer;

/// What the account service of this host says. None is a free account.
#[derive(Default)]
pub struct State {
    plan: Option<Value>,
    /// The service does not answer.
    down: bool,
}

impl State {
    /// What the account says about private answers. None is no answer.
    pub(super) fn answers(&mut self, includes: Option<bool>) {
        self.down = includes.is_none();
        let live: &[&str] = match includes {
            Some(true) => &["live_assistance"],
            _ => &[],
        };
        self.plan = Some(known(&json!({}), live));
    }
}

/// An account that the service knows, with these functions.
pub(super) fn known(changes: &Value, features: &[&str]) -> Value {
    let mut access = json!({
        "pro": false, "subscription": "none", "as_of": 1_798_200_000_000_u64, "paid_until": null,
        "trial_until": null, "studio_beta": false, "reach_beta": false, "worker": false,
        "features": {
            "studio": false, "remote_access": false, "hosted_monitoring": false,
            "live_assistance": false, "history_sync": false,
        },
    });
    for (name, value) in changes.as_object().unwrap() {
        access[name] = value.clone();
    }
    for feature in features {
        access["features"][*feature] = json!(true);
    }
    json!({"standing": {"known": access}, "waitlisted": false})
}

pub fn answer(work: &mut Work, name: &str, action: &Value) -> Option<Value> {
    if name != "account_plan" {
        return None;
    }
    let State { plan, down } = &mut work.plan;
    // The relay connects the devices of this group already.
    let plan = plan.get_or_insert_with(|| {
        let mut plan = known(&json!({}), &[]);
        plan["relay"] = json!("connected");
        plan
    });
    let request = action["request"].as_str()?;
    if request != "show" {
        plan["problem"] = Value::Null;
    }
    if *down {
        plan["standing"] = json!("unavailable");
    }
    if request == "resume_remote" && !*down {
        let access = &mut plan["standing"]["known"];
        access["blocked"] = Value::Null;
        access["features"]["remote_access"] = json!(true);
        plan["relay"] = json!("connected");
    }
    let joins = request == "join_waitlist";
    if (joins || request == "leave_waitlist") && !*down {
        plan["waitlisted"] = json!(joins);
    }
    if *down && !["show", "read"].contains(&request) {
        plan["problem"] = json!("The Togle account service did not answer. Try again.");
    }
    reply("account_plan", plan.clone())
}

impl Tour {
    pub(super) fn has(&mut self, plan: Value) {
        self.host.work.lock().unwrap().plan.plan = Some(plan);
        self.window.plans.account_changed();
        self.rest(0.6);
    }

    /// The account says this about private answers, and the window knows it.
    pub(super) fn account_says(&mut self, includes: Option<bool>) {
        self.host.work.lock().unwrap().plan.answers(includes);
        self.window.plans.account_changed();
        let known = match includes {
            Some(true) => Answer::Yes,
            Some(false) => Answer::No,
            None => Answer::Unknown,
        };
        self.until("the plan of the account", |tour| {
            tour.window.plan().has(Feature::LiveAssistance) == known
        });
        self.rest(0.2);
    }

    fn account(&mut self) {
        self.open(Page::AiConnection);
        self.press("Account & plan");
    }
}

/// PLN free and waitlist. Someone compares the plans, joins the waitlist and
/// leaves it. The plan stays Free, and only a press asks the service.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_plans_joins_the_waitlist_and_leaves_it() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.rest(1.);
    tour.account();
    tour.see("Local workspace · $0");
    tour.picture("plans-account-free");
    tour.press("Compare plans");
    tour.see("Join the waitlist for a launch email. Your plan stays Free.");
    tour.picture("plans-compare");
    assert!(!asked(&tour, "waitlist"));
    tour.press("Join Pro waitlist");
    tour.see("You’re on the waitlist. Togle Free is still active.");
    tour.press("Leave waitlist");
    tour.see("Removed from the waitlist.");
    tour.press("Join Pro waitlist");
    tour.see("You’re on the waitlist. Togle Free is still active.");
    tour.press("Done");
    tour.see("On the Pro waitlist");
    tour.press("See options");
    tour.see("Back up scheduled reports");
    tour.press("Keep history local");
    tour.see("On the Pro waitlist");
}

fn asked(tour: &Tour, words: &str) -> bool {
    let sent = tour.host.asked("account_plan");
    sent.iter().any(|sent| sent.contains(words))
}

/// PLN outage and restore. An outage after Pro is unknown: no cancellation and
/// no Pro. "Try again" asks the service, and Pro is back.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_plans_says_that_the_account_is_not_available() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    let every = [
        "studio",
        "remote_access",
        "hosted_monitoring",
        "live_assistance",
        "history_sync",
    ];
    let paid = json!({
        "pro": true, "subscription": "active", "paid_until": 1_800_878_400_000_u64,
    });
    tour.rest(1.);
    tour.has(known(&paid, &every));
    tour.account();
    tour.see("Active until January 25, 2027");
    tour.picture("plans-account-pro");
    tour.host.work.lock().unwrap().plan.down = true;
    tour.see("Not available right now · Local work continues");
    assert_eq!(tour.count("Togle Pro"), 0, "{:#?}", tour.texts());
    tour.press("Compare plans");
    tour.see("Togle can’t check your account right now.");
    tour.picture("plans-outage");
    {
        let mut work = tour.host.work.lock().unwrap();
        work.plan.down = false;
        work.plan.plan = Some(known(&paid, &every));
    }
    tour.press("Try again");
    tour.see("Pro is active until January 25, 2027.");
    assert!(asked(&tour, "read"));
    tour.press("Done");
}

/// PLN remote. The relay refuses a free account: its other devices show as
/// paused, "Add device" says what that needs, and a right can only end.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_plans_pauses_remote_access_only_when_the_relay_refuses() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.rest(1.);
    tour.open(Page::Devices);
    assert_eq!(tour.count("Access paused"), 0, "{:#?}", tour.texts());
    let mut status = super::settings::group();
    status["manager"] = json!({"online": false, "invite": null});
    status["phones"][0]["online"] = json!(false);
    tour.host.work.lock().unwrap().settings.set_devices(status);
    let mut plan = known(&json!({}), &[]);
    plan["relay"] = json!("refused");
    tour.has(plan);
    tour.rest(1.5);
    tour.see("Remote access is paused. Sessions keep running on their own computers.");
    tour.see("Access paused");
    tour.picture("plans-devices-paused");
    // Nobody said why, so nothing is for sale here.
    tour.press("Add device");
    tour.see("Remote access is unavailable. Check your account and device setup.");
    tour.see("Local work continues.");
    assert_eq!(tour.count("Join Pro waitlist"), 0, "{:#?}", tour.texts());
    tour.picture("plans-refused");
    tour.press("Continue locally");
    // The account says itself what it needs. The refusal stands apart.
    let mut plan = known(&json!({"blocked": "needs_pro"}), &[]);
    plan["relay"] = json!("refused");
    tour.has(plan);
    tour.rest(1.);
    tour.press("Add device");
    tour.see("A plan may not fix a problem with this device.");
    tour.see("Remote access through Togle needs Pro, an active trial or an invitation.");
    tour.see("A server that you run stays yours on either plan.");
    tour.picture("plans-offer-remote");
    tour.press("Continue locally");
    // Work on this computer goes on.
    tour.open(Page::Tasks);
    tour.see("Storefront");
    tour.open(Page::Devices);
    tour.press("Manage Pixel");
    tour.see("Remote access is paused. Work stays on each computer.");
    tour.press("Manage access on My computer");
    tour.see("Sharing is paused. You can still turn off permissions or remove the phone.");
    tour.picture("plans-access-paused");
    // Names and rights stay on this computer, so they need no relay.
    tour.see("Rename");
    tour.press("Allow Geni on phone");
    tour.rest(0.6);
    let sent = tour.host.asked("set_device_geni");
    assert!(sent.len() == 1 && sent[0].contains("false"), "{sent:?}");
    // It is off, so it stays off.
    tour.scroll(700.);
    let off = tour
        .nodes
        .iter()
        .any(|(_, node)| node.label() == Some("Share agent usage") && node.is_disabled());
    assert!(off, "{:#?}", tour.texts());
    // This computer takes the phone out of its group without the relay.
    tour.scroll(-4000.);
    tour.press("Pixel");
    tour.scroll(4000.);
    tour.press("Review the removal of Pixel");
    tour.scroll(4000.);
    tour.picture("plans-remove-paused");
    tour.press("Remove phone");
    let sent = tour.host.asked("manage_devices");
    assert!(sent.len() == 1 && sent[0].contains("remove"), "{sent:?}");
    tour.scroll(4000.);
    tour.see("Phone removed");
}

/// PLN paused. The account has remote access off. The offer says so, and only
/// a press switches it on.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_plans_resumes_remote_access_after_a_press() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    tour.rest(1.);
    let paid = json!({
        "pro": true, "subscription": "active", "paid_until": 1_800_878_400_000_u64,
        "blocked": "paused", "price": 950,
    });
    let mut plan = known(&paid, &["studio", "live_assistance"]);
    plan["relay"] = json!("refused");
    tour.has(plan);
    tour.open(Page::Devices);
    tour.rest(1.);
    tour.press("Add device");
    tour.see("Remote access is paused for this Togle account.");
    assert_eq!(tour.count("Join Pro waitlist"), 0, "{:#?}", tour.texts());
    tour.picture("plans-remote-paused");
    assert!(!asked(&tour, "resume_remote"));
    tour.host.work.lock().unwrap().plan.down = true;
    tour.press("Resume remote access");
    tour.see("The Togle account service did not answer. Try again.");
    tour.see("Remote access is unavailable. Check your account and device setup.");
    {
        let mut work = tour.host.work.lock().unwrap();
        work.plan.down = false;
        let mut plan = known(&paid, &["studio", "live_assistance"]);
        plan["relay"] = json!("refused");
        work.plan.plan = Some(plan);
    }
    tour.press("Try again");
    tour.see("Remote access is paused for this Togle account.");
    tour.press("Resume remote access");
    tour.see("Remote access is on again.");
    tour.see("Your account includes remote access.");
    tour.picture("plans-remote-resumed");
    tour.press("Continue locally");
    tour.rest(1.);
    assert_eq!(tour.count("Access paused"), 0, "{:#?}", tour.texts());
}

/// DEV-06 and BND-01. The access of this linked computer ended, so it joins
/// its group again with a new invitation. A computer that managed the group
/// until another one took over does the same.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_plans_pairs_this_computer_again() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    let mut status = super::settings::group();
    status["manager"] = Value::Null;
    status["paired"] = json!(false);
    status["phones"] = json!([]);
    status["notice"] = json!("This device needs to pair again.");
    tour.host.work.lock().unwrap().settings.set_devices(status);
    tour.rest(1.);
    let joins = |tour: &mut Tour| {
        tour.press("Pair this computer again");
        tour.scroll(4000.);
        tour.see("remove this computer if it’s still listed, choose Add device");
        tour.fill("Name for this computer", "Laptop");
        tour.fill("Invitation", "togle://pair?made-up");
    };
    tour.open(Page::AiConnection);
    tour.press("Devices & access");
    tour.see("This device needs to pair again.");
    tour.scroll(4000.);
    joins(&mut tour);
    tour.picture("plans-pair-again");
    tour.press("Pair again");
    let sent = tour.host.asked("join_device_group");
    assert!(
        sent.len() == 1 && sent[0].contains(r#""replace":true"#),
        "{sent:?}"
    );
    // This one manages its group, and nothing says that it lost it.
    let status = super::settings::group();
    tour.host.work.lock().unwrap().settings.set_devices(status);
    tour.rest(1.2);
    assert_eq!(tour.count("Pair this computer again"), 0);
    let mut plan = known(&json!({"blocked": "group_changed"}), &["remote_access"]);
    plan["relay"] = json!("refused");
    tour.has(plan);
    tour.rest(1.2);
    tour.scroll(4000.);
    tour.see("Pair this computer again");
}

/// PLN guest. Without an account every offer leads to the sign-in, and a
/// server of one's own needs none.
#[test]
#[ignore = "it needs a home of its own"]
fn tour_plans_offers_a_guest_the_sign_in() {
    let Some(mut tour) = Tour::begin() else {
        return;
    };
    let mut status = super::settings::alone();
    status["email"] = Value::Null;
    tour.host.work.lock().unwrap().settings.set_devices(status);
    tour.rest(1.);
    tour.has(json!({}));
    for feature in Feature::ALL {
        tour.window.offer(Some(feature));
        tour.rest(0.4);
        tour.see("Sign in to see what your account includes or to join the Pro waitlist.");
        tour.press("Close dialog");
    }
    tour.open(Page::Devices);
    tour.press("Add device");
    tour.press("Sign in");
    tour.see("Your sessions, schedules and history work without signing in.");
    tour.see("Send sign-in code");
    tour.press("Close dialog");
    tour.press("Add device");
    tour.press("Set up a server");
    tour.rest(0.6);
    assert!(tour.window.geni.open);
    assert!(!asked(&tour, "waitlist"));
}
