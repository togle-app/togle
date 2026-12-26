//! The dialogs about Togle Pro and the plan in the settings.
use crate::{Shot, Studio, desk, sample, sized};
use eframe::egui::{Context, Id};
use togle_native_terminal::{
    pages::{
        plans::{Feature, Offer, account, offer},
        settings::{self, Block, Button, Frame, Mark, Place, Row, Section},
    },
    theme,
    view::{self, Look},
};
use togle_session::account_plan::{
    Access, Features, Obstacle, PlanState, Relay, Standing, Subscription,
};

const NARROW: [f32; 2] = [700., 900.];

/// Noon of January 25, 2027.
const END: u64 = 1_800_878_400_000;

fn known(access: Access) -> PlanState {
    PlanState {
        standing: Standing::Known(Access {
            as_of: END - 31 * 86_400_000,
            ..access
        }),
        waitlisted: Some(false),
        ..PlanState::default()
    }
}

/// A free account that is signed in.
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

/// The accounts that have no picture in the design, with a name for each.
fn others() -> [(&'static str, &'static str, PlanState); 9] {
    let features = |studio, remote_access| Features {
        studio,
        remote_access,
        ..Features::default()
    };
    [
        ("plan-pro", "plan-pro-row", paid(Subscription::Active)),
        ("plan-ending", "plan-ending-row", paid(Subscription::Ending)),
        (
            "plan-ended",
            "plan-ended-row",
            known(Access {
                subscription: Subscription::Expired,
                paid_until: Some(END - 40 * 86_400_000),
                ..Access::default()
            }),
        ),
        (
            "plan-trial",
            "plan-trial-row",
            known(Access {
                trial_until: Some(END),
                features: features(true, true),
                ..Access::default()
            }),
        ),
        (
            "plan-studio",
            "plan-studio-row",
            known(Access {
                studio_beta: true,
                features: features(true, false),
                ..Access::default()
            }),
        ),
        (
            "plan-devices",
            "plan-devices-row",
            known(Access {
                reach_beta: true,
                features: features(false, true),
                ..Access::default()
            }),
        ),
        (
            "plan-unavailable",
            "plan-unavailable-row",
            PlanState {
                standing: Standing::Unavailable,
                waitlisted: Some(false),
                relay: Relay::Unknown,
                ..PlanState::default()
            },
        ),
        ("plan-free", "plan-free-row", free()),
        (
            "plan-again",
            "plan-again-row",
            PlanState {
                standing: Standing::SignInAgain,
                ..PlanState::default()
            },
        ),
    ]
}

/// Why devices don't connect, with a name for each picture.
fn stopped() -> [(&'static str, PlanState); 7] {
    let refused = |plan| PlanState {
        relay: Relay::Refused,
        ..plan
    };
    let known = |why, access: Access| {
        known(Access {
            blocked: Some(why),
            ..access
        })
    };
    let beta = || Access {
        reach_beta: true,
        worker: true,
        ..Access::default()
    };
    let paid = paid(Subscription::Active);
    let paid = paid.access().cloned().unwrap_or_default();
    [
        ("remote-paused", known(Obstacle::Paused, paid)),
        (
            "remote-paused-free",
            known(Obstacle::Paused, Access::default()),
        ),
        ("remote-held", known(Obstacle::Held, beta())),
        ("remote-beta-ended", known(Obstacle::BetaEnded, beta())),
        ("remote-refused", refused(free())),
        (
            "remote-refused-pro",
            refused(known(Obstacle::NeedsPro, Access::default())),
        ),
        (
            "remote-expired",
            refused(known(Obstacle::PassExpired, Access::default())),
        ),
    ]
}

fn dialog(studio: &Studio, shot: Shot, page: &Offer) {
    studio.shot(shot, |ctx| {
        let p = theme::palette(&ctx.style().visuals);
        let narrow = view::narrow(ctx);
        let page = Offer {
            narrow,
            ..page.clone()
        };
        let form = view::Form {
            shares: true,
            ..view::Form::default()
        };
        view::dialog_as(ctx, Id::new("offer"), narrow, offer(p, &page), form);
    });
}

fn settings_page(ctx: &Context, plan: &PlanState) {
    let row = Row::new("Alex Morgan").mark(Mark::Face("AM".into(), sample::tone("AM")));
    let row = if plan.signed_in() {
        row.note("alex@northstar.example · Togle account")
            .button(Button::new(Look::Text, "Sign out", ()))
    } else {
        row.note("Signed out in preview")
            .button(Button::new(Look::Soft, "Sign in", ()))
    };
    let words = "Your sessions, schedules and history work without signing in.";
    let person = Block::default()
        .line(row)
        .line(settings::Line::Small(words.into()));
    let page = vec![person.into(), account(plan, Some(&|_| ())).into()];
    let frame = Frame {
        narrow: view::narrow(ctx),
        ..Frame::default()
    };
    let mut place = Place::new(Section::Account, false);
    settings::show(ctx, &mut place, frame, page);
}

pub fn draw(studio: &Studio) {
    let about = |feature, plan| Offer {
        feature: Some(feature),
        plan,
        ..Offer::default()
    };
    for (name, small, page) in [
        (
            "desk-plans-compare",
            "desk-plans-compare-700",
            Offer::default(),
        ),
        (
            "desk-offer-live",
            "desk-offer-live-700",
            about(Feature::LiveAssistance, PlanState::default()),
        ),
        (
            "desk-offer-studio",
            "desk-offer-studio-700",
            about(Feature::Studio, free()),
        ),
        (
            "desk-offer-remote",
            "desk-offer-remote-700",
            about(Feature::RemoteAccess, PlanState::default()),
        ),
        (
            "desk-offer-history",
            "desk-offer-history-700",
            about(Feature::HistorySync, PlanState::default()),
        ),
    ] {
        dialog(studio, desk(name), &page);
        dialog(studio, sized(small, NARROW), &page);
    }
    for (name, plan) in stopped() {
        let page = about(Feature::RemoteAccess, plan);
        dialog(studio, desk(name), &page);
        if name == "remote-paused-free" {
            dialog(studio, sized("remote-paused-free-700", NARROW), &page);
        }
    }
    let waits = PlanState {
        waitlisted: Some(true),
        ..free()
    };
    for (shot, plan) in [
        (desk("desk-plans-account"), PlanState::default()),
        (desk("desk-plans-account-wait"), waits.clone()),
        (
            sized("desk-plans-account-700", NARROW),
            PlanState::default(),
        ),
        (sized("desk-plans-account-wait-700", NARROW), waits),
    ] {
        studio.shot(shot, |ctx| settings_page(ctx, &plan));
    }
    for (name, row, plan) in others() {
        let page = Offer {
            plan: plan.clone(),
            ..Offer::default()
        };
        dialog(studio, desk(name), &page);
        studio.shot(desk(row), |ctx| settings_page(ctx, &plan));
        // Three buttons share the row there.
        if name == "plan-unavailable" {
            dialog(studio, sized("plan-unavailable-700", NARROW), &page);
            let row = sized("plan-unavailable-row-700", NARROW);
            studio.shot(row, |ctx| settings_page(ctx, &plan));
        }
    }
}
