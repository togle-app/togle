use super::*;
use crate::{
    pages::settings,
    ui::{Density, probe::Probe},
};
use egui::{Id, Ui};
use togle_session::account_plan::Features;

/// Noon of January 25, 2027, so that it is the same day in most places.
const END: u64 = 1_800_878_400_000;
const DAY: u64 = 86_400_000;

fn known(access: Access) -> PlanState {
    PlanState {
        standing: Standing::Known(Access {
            as_of: END - 31 * DAY,
            ..access
        }),
        waitlisted: Some(false),
        ..PlanState::default()
    }
}

fn free() -> PlanState {
    known(Access::default())
}

fn paid(subscription: Subscription) -> PlanState {
    known(Access {
        pro: true,
        subscription,
        paid_until: Some(END),
        features: Features {
            studio: true,
            remote_access: true,
            hosted_monitoring: true,
            live_assistance: true,
            history_sync: true,
        },
        ..Access::default()
    })
}

fn unavailable() -> PlanState {
    PlanState {
        standing: Standing::Unavailable,
        ..PlanState::default()
    }
}

#[test]
fn a_time_shows_its_date() {
    assert_eq!(day(END), "January 25, 2027");
}

/// The dialog as someone finds it.
struct Shown {
    probe: Probe,
    page: Offer,
}

impl Shown {
    fn new(page: Offer) -> Self {
        let mut shown = Self {
            probe: Probe::new(Density::Touch),
            page,
        };
        shown.pressed(None);
        shown
    }

    fn pressed(&mut self, label: Option<&str>) -> Vec<OfferAction> {
        let (mut done, page) = (Vec::new(), &self.page);
        let mut draw = |ui: &mut Ui| {
            let shown = offer(colors(ui), page);
            done.extend(dialog(ui.ctx(), Id::new("offer"), page.narrow, shown).actions);
        };
        match label {
            Some(label) => self.probe.press(label, draw),
            None => self.probe.show(&mut draw),
        }
        done
    }

    fn offers(&self, name: &str) -> bool {
        self.probe.offers(name)
    }
}

#[test]
fn every_offer_keeps_a_way_without_pro() {
    for feature in Feature::ALL {
        let mut shown = Shown::new(Offer {
            feature: Some(feature),
            ..Offer::default()
        });
        assert!(shown.offers("Sign in"));
        assert_eq!(
            shown.pressed(Some(without(feature))),
            [OfferAction::Close],
            "{feature:?}"
        );
    }
}

fn with(plan: PlanState) -> Shown {
    Shown::new(Offer {
        plan,
        ..Offer::default()
    })
}

#[test]
fn the_waitlist_needs_an_answer_of_the_service() {
    let mut shown = with(free());
    assert_eq!(
        shown.pressed(Some("Join Pro waitlist")),
        [OfferAction::Join]
    );
    let mut waits = with(PlanState {
        waitlisted: Some(true),
        ..free()
    });
    assert_eq!(waits.pressed(Some("Leave waitlist")), [OfferAction::Leave]);
    let mut silent = with(unavailable());
    assert!(!silent.offers("Join Pro waitlist"));
    assert_eq!(silent.pressed(Some("Try again")), [OfferAction::Again]);
    // The waitlist can answer while the plan can't.
    let mut half = with(PlanState {
        waitlisted: Some(false),
        ..unavailable()
    });
    assert!(half.offers("Try again"));
    assert_eq!(half.pressed(Some("Join Pro waitlist")), [OfferAction::Join]);
    let pro = with(paid(Subscription::Active));
    assert!(pro.offers("Done") && !pro.offers("Join Pro waitlist"));
}

#[test]
fn an_unknown_plan_is_neither_pro_nor_a_cancellation() {
    for standing in [Standing::Reading, Standing::Unavailable] {
        let plan = PlanState {
            standing,
            ..PlanState::default()
        };
        let row = summary(&plan);
        assert!(!row.contains("Pro") && !row.contains("ended") && !row.contains("$0"));
        let shown = with(plan);
        assert!(!shown.probe.says("Current plan") && !shown.probe.says("Pro is active"));
    }
}

#[test]
fn the_row_tells_each_plan_apart() {
    let row = |access| summary(&known(access));
    let waits = PlanState {
        waitlisted: Some(true),
        ..free()
    };
    assert_eq!(summary(&PlanState::default()), "Local workspace · $0");
    assert_eq!(summary(&free()), "Local workspace · $0");
    assert_eq!(summary(&waits), "On the Pro waitlist");
    let active = summary(&paid(Subscription::Active));
    assert_eq!(active, "Active until January 25, 2027");
    let ending = summary(&paid(Subscription::Ending));
    assert_eq!(ending, "Renewal off · Pro until January 25, 2027");
    for (subscription, words) in [
        (Subscription::Active, "Active"),
        (Subscription::Ending, "Renewal off"),
    ] {
        let endless = Access {
            pro: true,
            subscription,
            ..Access::default()
        };
        assert_eq!(row(endless), words);
    }
    let ended = Access {
        subscription: Subscription::Expired,
        paid_until: Some(END - 40 * DAY),
        ..Access::default()
    };
    assert_eq!(row(ended), "Pro ended · Local history retained");
    let trial = Access {
        trial_until: Some(END),
        ..Access::default()
    };
    assert_eq!(row(trial), "Trial until January 25, 2027");
    let studio = Access {
        studio_beta: true,
        ..Access::default()
    };
    assert_eq!(row(studio), "Studio beta");
    let devices = Access {
        reach_beta: true,
        ..Access::default()
    };
    assert_eq!(row(devices), "Remote access beta");
}

#[test]
fn scheduled_report_sync_is_planned_even_for_paid_accounts() {
    let shown = Shown::new(Offer {
        feature: Some(Feature::HistorySync),
        plan: paid(Subscription::Active),
        ..Offer::default()
    });
    assert!(shown.probe.says("It isn’t available yet."));
    assert!(!shown.offers("Join Pro waitlist"));
}

#[test]
fn studio_is_in_testing_on_either_plan() {
    for plan in [free(), paid(Subscription::Active)] {
        let shown = Shown::new(Offer {
            feature: Some(Feature::Studio),
            plan,
            ..Offer::default()
        });
        assert!(shown.probe.says("a separate app that is still in testing"));
    }
}

#[test]
fn private_answers_say_what_togle_hears() {
    let shown = Shown::new(Offer {
        feature: Some(Feature::LiveAssistance),
        plan: free(),
        ..Offer::default()
    });
    assert!(shown.probe.says("only this computer’s microphone"));
    assert!(shown.probe.says("a separate AI connection"));
}

/// Watches on a server of Togle are paused, also for an account that has the
/// reserved flag. No offer, neither plan and no row of the settings names them.
#[test]
fn nothing_offers_checks_away_from_this_computer() {
    let mut plans = vec![PlanState::default(), free(), unavailable()];
    plans.extend(
        [
            Subscription::Active,
            Subscription::Ending,
            Subscription::Expired,
        ]
        .map(paid),
    );
    plans.extend(
        [Standing::Reading, Standing::SignInAgain].map(|standing| PlanState {
            standing,
            ..PlanState::default()
        }),
    );
    let quiet = |probe: &Probe, place: &str| {
        for words in ["onitor", "osted", "while you’re away", "eployment"] {
            assert!(!probe.says(words), "{place}: {words}");
        }
    };
    for plan in &plans {
        let both = with(plan.clone());
        for words in ["Togle Free", "Togle Pro"].into_iter().chain(PRO) {
            assert!(both.probe.says(words), "{words}");
        }
        assert!(both.probe.says("$8") && both.probe.says("proposed"));
        quiet(&both.probe, "the comparison");
        for feature in Feature::ALL {
            let shown = Shown::new(Offer {
                feature: Some(feature),
                plan: plan.clone(),
                ..Offer::default()
            });
            // Without a reason of the account the dialog about remote access
            // offers no plan.
            if feature == Feature::RemoteAccess && plan.signed_in() {
                assert!(!shown.probe.says("Togle Pro") && !shown.probe.says("$8"));
            } else {
                assert!(shown.probe.says(title(feature)));
                assert!(shown.probe.says("$8 USD / month proposed"));
            }
            quiet(&shown.probe, title(feature));
        }
        let mut rows = Probe::new(Density::Touch);
        rows.show(&mut |ui: &mut Ui| {
            let page = vec![account(plan, Some(&|_| ())).into()];
            let mut place = settings::Place::new(settings::Section::Account, false);
            let frame = settings::Frame {
                narrow: true,
                ..settings::Frame::default()
            };
            settings::show(ui.ctx(), &mut place, frame, page);
        });
        let shown = rows.says("Scheduled report backup & sync");
        assert!(shown, "{:?}", rows.texts());
        quiet(&rows, "the rows of the settings");
    }
}

fn remote(plan: PlanState) -> Shown {
    Shown::new(Offer {
        feature: Some(Feature::RemoteAccess),
        plan,
        ..Offer::default()
    })
}

fn stopped_by(why: Obstacle, access: Access) -> PlanState {
    known(Access {
        blocked: Some(why),
        ..access
    })
}

#[test]
fn a_pause_can_end_and_a_free_account_hears_what_else_it_needs() {
    let paid = |why| {
        let plan = paid(Subscription::Active);
        stopped_by(why, plan.access().unwrap().clone())
    };
    let mut paused = remote(paid(Obstacle::Paused));
    assert!(
        paused
            .probe
            .says("Remote access is paused for this Togle account.")
    );
    assert!(!paused.probe.says("also needs Pro") && !paused.probe.says("Togle Pro"));
    let pressed = paused.pressed(Some("Resume remote access"));
    assert_eq!(pressed, [OfferAction::Resume]);
    let free = remote(stopped_by(Obstacle::Paused, Access::default()));
    assert!(
        free.probe
            .says("also needs Pro, an active trial or an invitation.")
    );
    assert!(free.offers("Resume remote access") && !free.offers("Join Pro waitlist"));
    // The other functions have nothing to do with it.
    let compared = with(paid(Obstacle::Paused));
    assert!(!compared.offers("Resume remote access"));
}

#[test]
fn a_pause_of_the_service_has_no_button_that_can_not_work() {
    let beta = Access {
        reach_beta: true,
        worker: true,
        features: Features {
            remote_access: true,
            ..Features::default()
        },
        ..Access::default()
    };
    for (why, words) in [
        (Obstacle::Held, "The Togle service paused remote access"),
        (
            Obstacle::BetaEnded,
            "The remote access beta of this account ended.",
        ),
    ] {
        let shown = remote(stopped_by(why, beta.clone()));
        assert!(shown.probe.says(words), "{why:?}");
        assert!(!shown.offers("Resume remote access") && shown.offers("Continue locally"));
        assert!(!shown.probe.says("Your account includes remote access"));
        assert!(!shown.probe.says("Togle Pro") && !shown.offers("Join Pro waitlist"));
    }
}

fn refused(plan: PlanState) -> PlanState {
    PlanState {
        relay: Relay::Refused,
        ..plan
    }
}

/// The five cases of the contract for a device that the relay turned away.
/// Only the account's own `pro_required` shows the plans, and local work goes
/// on in each of them.
#[test]
fn a_refused_device_sees_plans_only_when_the_account_names_them() {
    let mut paused = paid(Subscription::Active);
    if let Standing::Known(access) = &mut paused.standing {
        access.features.remote_access = false;
    }
    let neutral = [
        // The relay gave no known code, whatever the account includes.
        paid(Subscription::Active),
        // A paused Pro account and a free one, both without details.
        paused,
        free(),
        // The question to the account service failed, or it is on its way.
        unavailable(),
        PlanState {
            standing: Standing::Reading,
            ..PlanState::default()
        },
    ];
    for plan in neutral {
        let mut shown = remote(refused(plan));
        assert!(
            shown
                .probe
                .says("Remote access is unavailable. Check your account and device setup."),
            "{:?}",
            shown.probe.texts()
        );
        assert!(shown.probe.says("Local work continues."));
        assert!(!shown.probe.says("Togle Pro") && !shown.probe.says("$8"));
        assert!(!shown.offers("Join Pro waitlist") && !shown.offers("Resume remote access"));
        assert_eq!(shown.pressed(Some("Try again")), [OfferAction::Again]);
        assert_eq!(
            shown.pressed(Some("Continue locally")),
            [OfferAction::Close]
        );
    }
    let mut needs = remote(refused(stopped_by(Obstacle::NeedsPro, Access::default())));
    for words in [
        "Remote access is unavailable. Check your account and device setup. A plan may not fix a problem with this device.",
        "Remote access through Togle needs Pro, an active trial or an invitation.",
        "Local sessions, chat and terminal",
        "Togle Pro",
    ] {
        assert!(needs.probe.says(words), "{words}");
    }
    assert!(needs.offers("Join Pro waitlist") && !needs.offers("Resume remote access"));
    assert_eq!(
        needs.pressed(Some("Continue locally")),
        [OfferAction::Close]
    );
}

#[test]
fn a_question_that_failed_offers_no_plan_for_remote_access() {
    let silent = remote(PlanState {
        waitlisted: Some(false),
        ..unavailable()
    });
    assert!(silent.probe.says("Togle can’t check your account"));
    assert!(silent.offers("Try again") && !silent.offers("Join Pro waitlist"));
    assert!(!silent.probe.says("Togle Pro"));
    let mut again = remote(PlanState {
        standing: Standing::SignInAgain,
        ..PlanState::default()
    });
    assert!(again.probe.says("Your sign-in ran out."));
    assert_eq!(
        again.pressed(Some("Open Account & plan")),
        [OfferAction::SignIn]
    );
}

/// A trial or a beta gives more than Free. An offer says whether that covers
/// the function, and that the waitlist changes nothing about it.
#[test]
fn a_trial_or_a_beta_reads_what_it_does_not_include() {
    let trial = Access {
        trial_until: Some(END),
        features: Features {
            studio: true,
            remote_access: true,
            ..Features::default()
        },
        ..Access::default()
    };
    let beta = Access {
        reach_beta: true,
        features: Features {
            remote_access: true,
            ..Features::default()
        },
        ..Access::default()
    };
    let about = |feature, access: &Access| {
        Shown::new(Offer {
            feature,
            plan: known(access.clone()),
            ..Offer::default()
        })
    };
    for (access, words) in [
        (&trial, "Your trial doesn’t include this."),
        (&beta, "The beta of this account doesn’t include this."),
    ] {
        for feature in [Feature::LiveAssistance, Feature::HistorySync] {
            let shown = about(Some(feature), access);
            assert!(shown.probe.says(words), "{:?}", shown.probe.texts());
            assert!(shown.probe.says("Your access stays as it is."));
            assert!(!shown.probe.says("Your trial runs until"));
            assert!(!shown.probe.says("Your plan stays Free."));
        }
    }
    let compared = about(None, &trial);
    let words =
        "Your trial runs until January 25, 2027. It includes Togle Studio and remote access.";
    assert!(compared.probe.says(words), "{:?}", compared.probe.texts());
    let studio = about(Some(Feature::Studio), &trial);
    assert!(studio.probe.says("Your account includes Togle Studio"));
    assert!(studio.probe.says("Your trial runs until January 25, 2027."));
    assert!(!studio.offers("Join Pro waitlist"));
}

#[test]
fn admission_reasons_offer_only_the_recovery_that_can_help() {
    for (why, words) in [
        (
            Obstacle::PassExpired,
            "choose Add device, then use the new invitation here",
        ),
        (
            Obstacle::GroupChanged,
            "Another computer manages this device group now.",
        ),
        (Obstacle::Unverified, "check the relay"),
        (Obstacle::Unsaid, "Check your account and device setup."),
    ] {
        let mut shown = remote(stopped_by(why, Access::default()));
        assert!(shown.probe.says(words), "{why:?}");
        assert!(!shown.probe.says("Togle Pro") && !shown.probe.says("new pass"));
        assert!(!shown.offers("Resume remote access"));
        assert!(!shown.offers("Join Pro waitlist"));
        assert_eq!(shown.pressed(Some("Try again")), [OfferAction::Again]);
    }
    for narrow in [false, true] {
        let pro = Shown::new(Offer {
            feature: Some(Feature::RemoteAccess),
            plan: stopped_by(Obstacle::NeedsPro, Access::default()),
            narrow,
            ..Offer::default()
        });
        assert!(pro.probe.says("Togle Free") && pro.probe.says("Togle Pro"));
        assert!(
            pro.probe.says("an active trial or an invitation"),
            "{:?}",
            pro.probe.texts()
        );
        assert!(pro.offers("Continue locally") && pro.offers("Join Pro waitlist"));
    }
}

#[test]
fn the_price_comes_from_the_service_and_stays_proposed() {
    let costs = |price| {
        known(Access {
            price,
            ..Access::default()
        })
    };
    for (price, words) in [
        (None, "$8"),
        (Some(800), "$8"),
        (Some(1250), "$12.50"),
        (Some(905), "$9.05"),
    ] {
        let cards = with(costs(price));
        assert!(cards.probe.says(words) && cards.probe.says("/ month · proposed"));
        let one = Shown::new(Offer {
            feature: Some(Feature::Studio),
            plan: costs(price),
            ..Offer::default()
        });
        let words = format!("Togle Pro · {words} USD / month proposed");
        assert!(one.probe.says(&words), "{words}");
    }
}

#[test]
fn a_server_of_ones_own_needs_no_plan() {
    let mut remote = Shown::new(Offer {
        feature: Some(Feature::RemoteAccess),
        ..Offer::default()
    });
    let pressed = remote.pressed(Some("Set up a server"));
    assert_eq!(pressed, [OfferAction::Server]);
}
