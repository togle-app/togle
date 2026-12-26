//! Togle Free and Togle Pro: the dialog that compares them or offers one
//! function of Pro, and the rows about the plan in the settings. They say what
//! the account service said and nothing more.
use super::settings::{Block, Button, End, Line, Mark, Row};
use crate::{theme::Palette, ui::Symbol, view::*};
use taffy::prelude::{AlignItems, fr, length, minmax};
pub use togle_session::account_plan::Feature;
use togle_session::account_plan::{
    Access, Answer, Obstacle, PlanState, Relay, Standing, Subscription,
};

/// The proposed price of a month of Pro in cents, until the account service
/// says another one.
const PROPOSED: u32 = 800;

const fn title(feature: Feature) -> &'static str {
    match feature {
        Feature::LiveAssistance => "Ask privately during a call",
        Feature::Studio => "Use Togle Microphone",
        Feature::RemoteAccess => "Reach your agents remotely",
        Feature::HistorySync => "Back up scheduled reports",
    }
}

const fn about(feature: Feature) -> &'static str {
    match feature {
        Feature::LiveAssistance => {
            "Pro can answer questions using the meeting and project details you select. Togle hears only this computer’s microphone, and live answers need a separate AI connection. You can keep taking notes for free."
        }
        Feature::Studio => {
            "Pro includes microphone cleanup in Togle Studio, a separate app that is still in testing. You can keep using your physical microphone with Free."
        }
        Feature::RemoteAccess => {
            "Pro connects your devices through Togle. Each computer must be online and you choose what to share. Local work stays free."
        }
        Feature::HistorySync => {
            "With Pro, you’ll be able to opt in to backup and sync for scheduled reports. Your local history stays on this computer on either plan."
        }
    }
}

/// The button that goes on without it.
const fn without(feature: Feature) -> &'static str {
    match feature {
        Feature::RemoteAccess => "Continue locally",
        Feature::LiveAssistance => "Back to meeting",
        Feature::Studio => "Keep current input",
        Feature::HistorySync => "Keep history local",
    }
}

/// What an account that includes the function has to know.
const fn included(feature: Feature) -> &'static str {
    match feature {
        Feature::HistorySync => {
            "Your account includes scheduled report sync. It isn’t available yet. Your reports stay on this computer."
        }
        Feature::LiveAssistance => {
            "Your account includes live answers. Go back to the meeting to start live support."
        }
        Feature::Studio => {
            "Your account includes Togle Studio, a separate app that is still in testing. If you have it, choose Togle Microphone as the input of your call app."
        }
        Feature::RemoteAccess => {
            "Your account includes remote access. Add a phone or another computer in Devices & access."
        }
    }
}

/// What the dialog shows.
#[derive(Clone, Debug, Default)]
pub struct Offer {
    /// The function that it is about. Without one it compares the plans.
    pub feature: Option<Feature>,
    pub plan: PlanState,
    /// The host can't tell the plan before an update.
    pub outdated: bool,
    /// What the last press did.
    pub message: Option<String>,
    pub narrow: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OfferAction {
    Close,
    SignIn,
    Join,
    Leave,
    /// Switches remote access on for the account.
    Resume,
    /// Asks the account service again.
    Again,
    /// Sets up a server that the person runs.
    Server,
}

const FREE: [&str; 4] = [
    "Local sessions, chat and terminal",
    "Geni coordination and local schedules",
    "Inbox, calendar and meeting prep",
    "Transcripts, recaps and local history",
];
const PRO: [&str; 4] = [
    "Remote access to online devices",
    "Private live answers",
    "Togle Studio",
    "Back up and sync scheduled reports · planned",
];

/// "March 3, 2027" for a time in milliseconds.
fn day(at: u64) -> String {
    let at = i64::try_from(at).ok();
    let at = at.and_then(chrono::DateTime::from_timestamp_millis);
    let at = at.map(|at| at.with_timezone(&chrono::Local));
    at.map_or_else(String::new, |at| at.format("%B %-d, %Y").to_string())
}

/// "$8" or "$8.50".
fn dollars(cents: u32) -> String {
    match (cents / 100, cents % 100) {
        (whole, 0) => format!("${whole}"),
        (whole, rest) => format!("${whole}.{rest:02}"),
    }
}

/// What a month of Pro is proposed to cost.
fn price(plan: &PlanState) -> String {
    let said = plan.access().and_then(|access| access.price);
    dollars(said.unwrap_or(PROPOSED))
}

/// One of the two plans side by side. `price` belongs to Pro, and Free has
/// none.
fn card<'a>(
    p: &'static Palette,
    price: Option<String>,
    current: bool,
    narrow: bool,
) -> El<'a, OfferAction> {
    let pro = price.is_some();
    let price = price.unwrap_or_else(|| dollars(0));
    let (name, per, about, points) = if pro {
        (
            "Togle Pro",
            " / month · proposed",
            "Everything in Free, plus",
            PRO,
        )
    } else {
        ("Togle Free", " / month", "On your computer or server", FREE)
    };
    let point = |words: &'static str| {
        flex()
            .align(AlignItems::START)
            .gap(8.)
            .kid(icon(Symbol::Check, 14.).ink(p.accent).mt(2.))
            .kid(text(words).min_w(0.))
    };
    col()
        .align(AlignItems::STRETCH)
        .gap(12.)
        .pad(if narrow { 14. } else { 17. })
        .border(1., if pro { p.accent_line } else { p.line })
        .radius(14.)
        .when(pro, |el| {
            el.wash(Wash::Linear {
                degrees: 140.,
                from: p.tint,
                to: p.tint.gamma_multiply(0.),
            })
        })
        .kid(
            row()
                .wrap()
                .gap(6.)
                .kid(strong(p, name).px(17.).grow())
                .kid_if(current, || {
                    small(p, "Current plan")
                        .line(1.55)
                        .weight(600)
                        .ink(p.accent)
                }),
        )
        .kid(
            row()
                .align(AlignItems::BASELINE)
                .gap(0.)
                .px(13.)
                .ink(p.muted)
                .kid(
                    text(price)
                        .font(36., 650)
                        .face(Face::Head)
                        .line(1.)
                        .spacing(-1.26)
                        .ink(p.ink),
                )
                .kid(text(per)),
        )
        .kid(text(about).px(13.).line(1.6).ink(p.muted))
        .kid(
            col()
                .align(AlignItems::STRETCH)
                .gap(9.)
                .pad((12., 0., 0., 0.))
                .border_t(1., p.line)
                .px(13.)
                .kids(points.map(point)),
        )
}

/// What the account has beside the plan, and until when.
fn standing(access: &Access) -> Option<String> {
    let until = access.paid_until.map(day);
    Some(match (access.subscription, until) {
        (Subscription::Ending, Some(end)) => {
            format!("Renewal is off. Pro stays available until {end}.")
        }
        (Subscription::Active, Some(end)) => format!("Pro is active until {end}."),
        (Subscription::Active | Subscription::Ending, None) => "Pro is active.".into(),
        (Subscription::Expired, end) => {
            let on = end.map(|end| format!(" on {end}")).unwrap_or_default();
            format!("Pro ended{on}. Your local history is still here.")
        }
        (Subscription::None, _) => return extra(access),
    })
}

/// The trial or the beta of an account, and what comes with it.
fn extra(access: &Access) -> Option<String> {
    let named = [
        (Feature::Studio, "Togle Studio"),
        (Feature::RemoteAccess, "remote access"),
        (Feature::LiveAssistance, "private live answers"),
    ];
    let named = named.into_iter().filter(|(one, _)| access.includes(*one));
    let named: Vec<_> = named.map(|(_, name)| name).collect();
    Some(if let Some(end) = access.trial() {
        let with = match named.as_slice() {
            [] => String::new(),
            [one] => format!(" It includes {one}."),
            [rest @ .., last] => format!(" It includes {} and {last}.", rest.join(", ")),
        };
        format!("Your trial runs until {}.{with}", day(end))
    } else if access.studio_beta {
        "The Studio beta is on for this account.".into()
    } else if access.reach_beta {
        "The remote access beta is on for this account.".into()
    } else {
        return None;
    })
}

const UPDATE: &str = "Update Togle on this computer to see your plan here. Free works as before.";
const READING: &str = "Reading your plan…";
const EXPIRED: &str = "Your sign-in ran out. Sign out in Account & plan, then sign in again. Local sessions, drafts and schedules keep working.";
const SILENT: &str =
    "Togle can’t check your account right now. Keep using local sessions, drafts and schedules.";
const UNSAID: &str = "Remote access is unavailable. Check your account and device setup.";
const NEEDS: &str = "Remote access through Togle needs Pro, an active trial or an invitation.";

/// What stands between this account and its devices, in place of an offer. A
/// refusal can concern one device alone, and a subscription can't fix that.
/// Nothing for someone without a sign-in and for an account that says itself
/// that it needs Pro: only these two get to the plans.
struct Blocker {
    title: &'static str,
    words: String,
    /// The button beside "Continue locally".
    next: Option<(&'static str, OfferAction)>,
}

fn blocker(page: &Offer) -> Option<Blocker> {
    let plan = &page.plan;
    let again = Some(("Try again", OfferAction::Again));
    let check = |words: &str, next| Blocker {
        title: "Check remote access",
        words: words.to_owned(),
        next,
    };
    if page.outdated {
        return Some(check(UPDATE, None));
    }
    let words = match plan.obstacle() {
        Some(Obstacle::NeedsPro) => return None,
        Some(Obstacle::Paused) => {
            let entitled = plan
                .access()
                .is_some_and(|access| access.pro || access.trial().is_some() || access.reach_beta);
            let words = "Remote access is paused for this Togle account. Resume it to let your paired devices connect again with the permissions they have.";
            let more = if entitled {
                ""
            } else {
                " Remote access also needs Pro, an active trial or an invitation."
            };
            return Some(Blocker {
                title: "Remote access is paused",
                words: format!("{words}{more}"),
                next: Some(("Resume remote access", OfferAction::Resume)),
            });
        }
        Some(Obstacle::Held) => {
            "The Togle service paused remote access for this account, so you can’t resume it here."
        }
        Some(Obstacle::BetaEnded) => "The remote access beta of this account ended.",
        // The managing computer hands out no pass alone. A device whose pass
        // ran out comes back with a new invitation.
        Some(Obstacle::PassExpired) => {
            "This computer’s access expired. Check its date and time, then try again. If they’re right, open Devices & access on the managing computer. Remove this computer there, choose Add device, then use the new invitation here."
        }
        Some(Obstacle::GroupChanged) => {
            "Another computer manages this device group now. Open Devices & access there and choose Add device, then use the new invitation here."
        }
        Some(Obstacle::Unverified) => "Togle couldn’t check the relay right now.",
        Some(Obstacle::Unsaid) => UNSAID,
        None => match &plan.standing {
            Standing::SignedOut => return None,
            Standing::Reading => return Some(check(READING, None)),
            Standing::SignInAgain => {
                return Some(check(
                    EXPIRED,
                    Some(("Open Account & plan", OfferAction::SignIn)),
                ));
            }
            Standing::Unavailable => return Some(check(SILENT, again)),
            Standing::Known(access) => {
                let words = if access.features.remote_access {
                    included(Feature::RemoteAccess)
                } else {
                    "Togle connects your devices now. Add a phone or another computer in Devices & access."
                };
                return Some(Blocker {
                    title: "Remote access",
                    ..check(words, None)
                });
            }
        },
    };
    Some(check(&format!("{words} Local work continues."), again))
}

/// What the dialog says about the account below the plans.
fn words<'a>(p: &'static Palette, page: &Offer) -> Option<El<'a, OfferAction>> {
    let plan = &page.plan;
    if page.outdated {
        return Some(text(UPDATE));
    }
    let access = match &plan.standing {
        // Someone with a trial, a beta or Pro may only have to sign in.
        Standing::SignedOut => {
            let words = "Sign in to see what your account includes or to join the Pro waitlist. Use Free without signing in.";
            return Some(text(words));
        }
        Standing::Reading => return Some(text(READING)),
        Standing::SignInAgain => return Some(super::route::warning(p, EXPIRED).m(0.)),
        Standing::Unavailable => return Some(super::route::warning(p, SILENT).m(0.)),
        Standing::Known(access) => access,
    };
    let mut parts = Vec::new();
    match page.feature {
        Some(Feature::RemoteAccess) => parts.push(NEEDS.to_owned()),
        Some(feature) if access.includes(feature) => {
            parts.push(included(feature).to_owned());
            if let Some(end) = access.trial() {
                parts.push(format!("Your trial runs until {}.", day(end)));
            }
            return Some(text(parts.join(" ")));
        }
        Some(_) if access.trial().is_some() => {
            parts.push("Your trial doesn’t include this.".into());
        }
        Some(_) if access.extra() => {
            parts.push("The beta of this account doesn’t include this.".into());
        }
        _ => parts.extend(standing(access)),
    }
    if plan.takes_waitlist() && page.message.is_none() {
        let words = match (plan.waitlisted == Some(true), access.extra()) {
            (true, false) => "You’re on the Pro waitlist. Your plan is still Free.",
            (true, true) => "You’re on the Pro waitlist. Your access stays as it is.",
            (false, false) => "Join the waitlist for a launch email. Your plan stays Free.",
            (false, true) => "Join the waitlist for a launch email. Your access stays as it is.",
        };
        parts.push(words.into());
    }
    (!parts.is_empty()).then(|| text(parts.join(" ")))
}

/// The dialog. An account that waits for an answer can't press twice.
pub fn offer<'a>(p: &'static Palette, page: &Offer) -> Dialog<'a, OfferAction> {
    let plan = &page.plan;
    let remote = page.feature == Some(Feature::RemoteAccess);
    let result = page.message.as_ref().map(|words| {
        text(words.clone())
            .border_l(2., p.accent)
            .fill(p.tint)
            .pad((9., 12.))
            .alert()
    });
    if remote && let Some(blocker) = blocker(page) {
        let close = btn(p, Look::Plain, without(Feature::RemoteAccess)).on(OfferAction::Close);
        let next = blocker
            .next
            .map(|(words, action)| btn(p, Look::Primary, words).on(action).disabled(plan.busy));
        return Dialog {
            title: blocker.title.into(),
            width: 478.,
            body: col()
                .align(AlignItems::STRETCH)
                .gap(14.)
                .kid(text(blocker.words).line(1.6))
                .maybe(result),
            footer: std::iter::once(close).chain(next).collect(),
            close: OfferAction::Close,
        };
    }
    let needs = remote && plan.obstacle() == Some(Obstacle::NeedsPro);
    let single = page.feature.filter(|_| !needs);
    let title = match single {
        Some(feature) => title(feature),
        None if plan.pro() => "Manage plan",
        None => "Compare plans",
    };
    let offered = format!("Togle Pro · {} USD / month proposed", price(plan));
    let mut top = match single {
        Some(feature) => vec![
            row()
                .when(page.narrow, El::wrap)
                .kid(orb(22.))
                .kid(strong(p, offered).min_w(0.)),
            text(about(feature)).line(1.6),
        ],
        None => {
            let known = plan.access().is_some() || !plan.signed_in();
            let free = card(p, None, known && !plan.pro(), page.narrow);
            let pro = card(p, Some(price(plan)), plan.pro(), page.narrow);
            let part = || minmax(length(0.), fr(1.));
            let columns = if page.narrow {
                vec![part()]
            } else {
                vec![part(), part()]
            };
            vec![grid(columns).gap(12.).kids([free, pro])]
        }
    };
    // When adding a device led here, explain the refusal before the cards.
    let mut account = words(p, page).map(|el| el.line(1.6));
    if needs && let Some(reason) = account.take() {
        top.insert(0, reason);
        // The refusal of the device stands on its own. No plan has to end it.
        if plan.relay == Relay::Refused {
            let words = format!("{UNSAID} A plan may not fix a problem with this device.");
            top.insert(0, text(words).line(1.6));
        }
    }
    let server = remote.then(|| {
        row()
            .wrap()
            .kid(
                small(p, "A server that you run stays yours on either plan.")
                    .line(1.55)
                    .grow(),
            )
            .kid(btn(p, Look::Text, "Set up a server").on(OfferAction::Server))
    });
    let body = col()
        .align(AlignItems::STRETCH)
        .gap(14.)
        .px(14.)
        .line(1.5)
        .kids(top)
        .maybe(server)
        .maybe(account)
        .maybe(result)
        .kid(
            small(
                p,
                "Prices in USD. Both plans use your own AI accounts. Provider charges may apply.",
            )
            .line(1.55),
        );
    let close = page.feature.map_or("Done", without);
    let mut footer = vec![btn(p, Look::Plain, close).on(OfferAction::Close)];
    let mut add = |look, words: &str, action| {
        footer.push(btn(p, look, words).on(action).disabled(plan.busy));
    };
    if page.outdated {
        // There is nothing to press before the update.
    } else if !plan.signed_in() {
        add(Look::Primary, "Sign in", OfferAction::SignIn);
    } else if plan.standing == Standing::SignInAgain {
        add(Look::Primary, "Open Account & plan", OfferAction::SignIn);
    } else {
        // The account may well have Pro while nobody can tell.
        let silent = plan.standing == Standing::Unavailable;
        // Who has the function already needs no list for it.
        let has = single.is_some_and(|feature| plan.has(feature) == Answer::Yes);
        match plan.waitlisted.filter(|_| plan.takes_waitlist() && !has) {
            Some(true) => add(Look::Outline, "Leave waitlist", OfferAction::Leave),
            Some(false) => {
                let look = if silent { Look::Outline } else { Look::Primary };
                add(look, "Join Pro waitlist", OfferAction::Join);
            }
            None => {}
        }
        if silent {
            add(Look::Primary, "Try again", OfferAction::Again);
        }
    }
    Dialog {
        title: title.to_owned(),
        width: if single.is_some() { 478. } else { 797. },
        body,
        footer,
        close: OfferAction::Close,
    }
}

/// What someone presses at the plan in the settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlanPress {
    /// Opens the dialog about one function, or the comparison of the plans.
    Offer(Option<Feature>),
    /// Asks the account service again.
    Again,
}

/// What the row of the plan says below its name.
fn summary(plan: &PlanState) -> String {
    const LOCAL: &str = "Local workspace · $0";
    let access = match &plan.standing {
        Standing::SignedOut => return LOCAL.into(),
        Standing::Reading => return "Reading your plan…".into(),
        Standing::SignInAgain => return "Sign out, then sign in again to see your plan".into(),
        Standing::Unavailable => {
            return "Not available right now · Local work continues".into();
        }
        Standing::Known(access) => access,
    };
    match (access.subscription, access.paid_until.map(day)) {
        (Subscription::Active, Some(until)) => return format!("Active until {until}"),
        (Subscription::Active, None) => return "Active".into(),
        (Subscription::Ending, Some(until)) => {
            return format!("Renewal off · Pro until {until}");
        }
        (Subscription::Ending, None) => return "Renewal off".into(),
        (Subscription::None | Subscription::Expired, _) => {}
    }
    let mut parts = Vec::new();
    parts.extend(
        access
            .trial()
            .map(|end| format!("Trial until {}", day(end))),
    );
    if access.studio_beta {
        parts.push("Studio beta".into());
    }
    if access.reach_beta {
        parts.push("Remote access beta".into());
    }
    if plan.waitlisted == Some(true) {
        parts.push("On the Pro waitlist".into());
    }
    if !parts.is_empty() {
        parts.join(" · ")
    } else if access.subscription == Subscription::Expired {
        "Pro ended · Local history retained".into()
    } else {
        LOCAL.into()
    }
}

/// The plan of the account in the settings, and what happens to its history.
/// The phone only reads: it passes no `press`.
pub fn account<'a, K: Clone + 'a>(
    plan: &PlanState,
    press: Option<&dyn Fn(PlanPress) -> K>,
) -> Block<'a, K> {
    let name = match &plan.standing {
        Standing::Reading | Standing::SignInAgain | Standing::Unavailable => "Togle plan",
        _ if plan.pro() => "Togle Pro",
        _ => "Togle Free",
    };
    let row = Row::new(name).note(summary(plan)).mark(Mark::Orb);
    let Some(press) = press else {
        return Block::default().line(row.end(End::Small("Manage on desktop".into())));
    };
    let words = if plan.pro() {
        "Manage plan"
    } else {
        "Compare plans"
    };
    let open = Button::new(Look::Soft, words, press(PlanPress::Offer(None)));
    let row = if plan.standing == Standing::Unavailable {
        let again = Button::new(Look::Text, "Try again", press(PlanPress::Again));
        row.end(End::Group(vec![End::Button(again), End::Button(open)]))
    } else {
        row.button(open)
    };
    let history = Row::new("Scheduled report backup & sync");
    let history = if plan.has(Feature::HistorySync) == Answer::Yes {
        history.note("Not available yet · Your reports stay on this computer.")
    } else {
        let options = press(PlanPress::Offer(Some(Feature::HistorySync)));
        history
            .note("Local history stays on this computer.")
            .button(Button::new(Look::Text, "See options", options))
    };
    Block::default().line(row).line(Line::from(history))
}

#[cfg(test)]
mod tests;
