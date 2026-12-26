//! What the account service says that an account includes, in version 1 of its
//! answer. Anything that does not fit is no answer.
use anyhow::{Result, ensure};
use serde::Deserialize;
use serde::de::{Deserializer, Error};
use serde_json::Value;
use togle_session::account_plan::{Access, Features, Obstacle, Subscription};

const VERSION: u64 = 1;
/// The version of the details that explain the answer.
const DETAILS: u64 = 1;

/// What the account service says about an account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountReport {
    pub access: Access,
    /// Whether the account waits for Togle Pro.
    pub waitlisted: bool,
    /// How soon to ask again, in milliseconds, when the service says so.
    pub again: Option<u64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Plan {
    Free,
    Pro,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Authority {
    Standard,
    Worker,
}

#[derive(Deserialize)]
struct Answer {
    plan: Plan,
    subscription: Subscription,
    #[serde(deserialize_with = "moment")]
    as_of: u64,
    #[serde(deserialize_with = "deadline")]
    paid_until: Option<u64>,
    #[serde(deserialize_with = "deadline")]
    trial_until: Option<u64>,
    waitlisted: bool,
    studio_beta: bool,
    reach_beta: bool,
    relay_authority: Authority,
    features: Features,
}

fn millis<E: Error>(words: &str) -> Result<u64, E> {
    let at = chrono::DateTime::parse_from_rfc3339(words).map_err(E::custom)?;
    at.timestamp_millis().try_into().map_err(E::custom)
}

fn moment<'de, D: Deserializer<'de>>(from: D) -> Result<u64, D::Error> {
    millis(&String::deserialize(from)?)
}

fn deadline<'de, D: Deserializer<'de>>(from: D) -> Result<Option<u64>, D::Error> {
    let words = Option::<String>::deserialize(from)?;
    words.map(|words| millis(&words)).transpose()
}

/// What the service adds to explain the answer.
#[derive(Default)]
struct Details {
    blocked: Option<Obstacle>,
    price: Option<u32>,
    again: Option<u64>,
}

impl Details {
    /// A part that does not fit is left out. The answer counts without it.
    fn read(details: &Value, as_of: u64) -> Self {
        if details["version"].as_u64() != Some(DETAILS) {
            return Self::default();
        }
        let remote = &details["remote_access"];
        let remote = ["state", "reason", "action"].map(|name| remote[name].as_str());
        let blocked = match remote {
            [Some("blocked"), Some("account_paused"), Some("resume")] => Some(Obstacle::Paused),
            [Some("blocked"), Some("pro_required"), Some("view_plans")] => Some(Obstacle::NeedsPro),
            // The relay of the account knows more, and the host asks it.
            _ => None,
        };
        let offer = &details["offer"];
        let proposed = offer["status"] == "waitlist"
            && offer["proposed"] == true
            && offer["currency"] == "USD"
            && offer["interval"] == "month";
        let cents = offer["amount_minor"].as_u64().filter(|_| proposed);
        let refresh = &details["refresh"];
        let soon = refresh["after_seconds"].as_u64();
        let soon = soon.map(|seconds| seconds.clamp(60, 3600) * 1000);
        let change = refresh["next_change_at"].as_str();
        let change = change.and_then(|words| millis::<serde_json::Error>(words).ok());
        let change = change.and_then(|at| at.checked_sub(as_of));
        Self {
            blocked,
            price: cents.and_then(|cents| cents.try_into().ok()),
            again: soon
                .into_iter()
                .chain(change.filter(|left| *left > 0))
                .min(),
        }
    }
}

/// Reads the answer for this account.
pub(crate) fn read(value: Value, account: &str) -> Result<AccountReport> {
    ensure!(value.is_object(), "it is not one object");
    ensure!(
        value["version"].as_u64() == Some(VERSION),
        "it has another version"
    );
    ensure!(
        value["account_id"].as_str() == Some(account),
        "it is about another account"
    );
    let answer = Answer::deserialize(&value)?;
    let details = Details::read(&value["details"], answer.as_of);
    let access = Access {
        pro: matches!(answer.plan, Plan::Pro),
        subscription: answer.subscription,
        as_of: answer.as_of,
        paid_until: answer.paid_until,
        trial_until: answer.trial_until,
        studio_beta: answer.studio_beta,
        reach_beta: answer.reach_beta,
        worker: matches!(answer.relay_authority, Authority::Worker),
        features: answer.features,
        blocked: details.blocked,
        price: details.price,
    };
    Ok(AccountReport {
        access,
        waitlisted: answer.waitlisted,
        again: details.again,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::{Value, json};
    use togle_session::account_plan::{Feature, PlanState, Relay, Standing};

    pub const ACCOUNT: &str = "account-of-the-test";
    const TODAY: &str = "2030-05-01T00:00:00+00:00";
    const LATER: &str = "2030-06-01T00:00:00+00:00";

    /// A free account with the documented fields, and what is different.
    pub fn answer(changes: Value) -> Value {
        let mut answer = json!({
            "version": 1, "account_id": ACCOUNT, "plan": "free", "subscription": "none",
            "as_of": TODAY, "paid_until": null, "trial_until": null, "waitlisted": false,
            "studio_beta": false, "reach_beta": false, "relay_authority": "standard",
            "features": {
                "studio": false, "remote_access": false, "hosted_monitoring": false,
                "live_assistance": false, "history_sync": false,
            },
        });
        for (name, value) in changes.as_object().unwrap() {
            if name == "features" {
                for feature in value.as_array().unwrap() {
                    answer["features"][feature.as_str().unwrap()] = json!(true);
                }
            } else {
                answer[name] = value.clone();
            }
        }
        answer
    }

    const PAID: [&str; 4] = [
        "studio",
        "hosted_monitoring",
        "live_assistance",
        "history_sync",
    ];

    /// The ten accounts that the contract describes.
    fn accounts() -> [(&'static str, Value); 10] {
        let paid = |subscription| {
            let mut features = PAID.to_vec();
            features.push("remote_access");
            json!({"plan": "pro", "subscription": subscription, "paid_until": LATER, "features": features})
        };
        [
            ("free", json!({})),
            ("beta", json!({"studio_beta": true, "features": ["studio"]})),
            ("waitlist", json!({"waitlisted": true})),
            ("active", paid("active")),
            ("ending", paid("ending")),
            (
                "expired",
                json!({"subscription": "expired", "paid_until": TODAY}),
            ),
            (
                "trial",
                json!({"trial_until": LATER, "features": ["studio", "remote_access"]}),
            ),
            (
                "reach_beta",
                json!({"reach_beta": true, "features": ["remote_access"]}),
            ),
            (
                "disabled",
                json!({"plan": "pro", "subscription": "active", "paid_until": LATER, "features": PAID}),
            ),
            (
                "transferred",
                json!({"reach_beta": true, "relay_authority": "worker", "features": ["remote_access"]}),
            ),
        ]
    }

    #[test]
    fn the_ten_accounts_include_what_the_service_says() -> Result<()> {
        use Feature::*;
        use Subscription::{Active, Ending, Expired};
        let none = Subscription::None;
        let every = [Studio, RemoteAccess, LiveAssistance, HistorySync];
        let shut = [Studio, LiveAssistance, HistorySync];
        let wanted: [(&str, bool, Subscription, &[Feature]); 10] = [
            ("free", false, none, &[]),
            ("beta", false, none, &[Studio]),
            ("waitlist", false, none, &[]),
            ("active", true, Active, &every),
            ("ending", true, Ending, &every),
            ("expired", false, Expired, &[]),
            ("trial", false, none, &[Studio, RemoteAccess]),
            ("reach_beta", false, none, &[RemoteAccess]),
            ("disabled", true, Active, &shut),
            ("transferred", false, none, &[RemoteAccess]),
        ];
        for ((name, changes), (same, pro, subscription, features)) in
            accounts().into_iter().zip(wanted)
        {
            assert_eq!(name, same);
            let report = read(answer(changes), ACCOUNT)?;
            let (access, waits) = (report.access, report.waitlisted);
            assert_eq!(
                (access.blocked, access.price, report.again),
                (None, None, None)
            );
            assert_eq!((access.pro, access.subscription), (pro, subscription));
            let has: Vec<_> = Feature::ALL
                .into_iter()
                .filter(|feature| access.includes(*feature))
                .collect();
            assert_eq!(has, features, "{name}");
            // The reserved flag still round-trips with every v1 response.
            assert_eq!(access.features.hosted_monitoring, pro, "{name}");
            assert_eq!(waits, name == "waitlist");
            assert_eq!(access.worker, name == "transferred");
            assert_eq!(access.trial().is_some(), name == "trial");
            let runs = pro || name == "trial";
            assert_eq!(access.holds().is_some(), runs, "{name}");
        }
        Ok(())
    }

    /// The details of a paid account that has remote access off, and what is
    /// different.
    pub fn details(changes: Value) -> Value {
        let mut details = json!({
            "version": 1,
            "remote_access": {
                "state": "blocked", "reason": "account_paused", "action": "resume",
            },
            "refresh": {"revision": "one", "after_seconds": 300, "next_change_at": LATER},
            "offer": {
                "status": "waitlist", "currency": "USD", "amount_minor": 800,
                "interval": "month", "proposed": true, "checkout_url": null, "manage_url": null,
            },
        });
        for (part, fields) in changes.as_object().unwrap() {
            match fields.as_object() {
                Some(fields) => {
                    for (name, value) in fields {
                        details[part][name] = value.clone();
                    }
                }
                None => details[part] = fields.clone(),
            }
        }
        details
    }

    fn explained(changes: Value) -> AccountReport {
        read(answer(json!({"details": details(changes)})), ACCOUNT).unwrap()
    }

    #[test]
    fn the_details_explain_the_account_and_grant_nothing() {
        let paused = explained(json!({}));
        assert_eq!(paused.access.blocked, Some(Obstacle::Paused));
        assert_eq!(
            (paused.access.price, paused.again),
            (Some(800), Some(300_000))
        );
        let remote = |state: Option<&str>, reason: Option<&str>, action: Option<&str>| {
            let remote = json!({"state": state, "reason": reason, "action": action});
            explained(json!({ "remote_access": remote })).access
        };
        let free = remote(Some("blocked"), Some("pro_required"), Some("view_plans"));
        assert_eq!(free.blocked, Some(Obstacle::NeedsPro));
        for (state, reason, action) in [
            (Some("allowed"), None, None),
            (
                Some("unknown"),
                Some("worker_status_required"),
                Some("check_worker"),
            ),
            (Some("blocked"), Some("something_new"), Some("resume")),
            (Some("blocked"), Some("account_paused"), None),
            (Some("allowed"), Some("account_paused"), Some("resume")),
        ] {
            let access = remote(state, reason, action);
            assert_eq!(access.blocked, None, "{state:?} {reason:?}");
            assert!(!access.features.remote_access && !access.pro);
        }
    }

    /// Each of the ten accounts with the details that its state has. They add
    /// the reason and the next question, and nothing else changes.
    #[test]
    fn the_details_of_the_ten_accounts_say_what_each_can_do() {
        let allowed = json!({"state": "allowed", "reason": null, "action": null});
        let blocked =
            |reason, action| json!({"state": "blocked", "reason": reason, "action": action});
        let needs = blocked("pro_required", "view_plans");
        let paused = blocked("account_paused", "resume");
        let check = json!({
            "state": "unknown", "reason": "worker_status_required", "action": "check_worker",
        });
        let wanted = [
            ("free", &needs, Some(Obstacle::NeedsPro)),
            ("beta", &needs, Some(Obstacle::NeedsPro)),
            ("waitlist", &needs, Some(Obstacle::NeedsPro)),
            ("active", &allowed, None),
            ("ending", &allowed, None),
            ("expired", &needs, Some(Obstacle::NeedsPro)),
            ("trial", &allowed, None),
            ("reach_beta", &allowed, None),
            ("disabled", &paused, Some(Obstacle::Paused)),
            // The host asks the relay of this one.
            ("transferred", &check, None),
        ];
        for ((name, changes), (same, remote, why)) in accounts().into_iter().zip(wanted) {
            assert_eq!(name, same);
            let base = answer(changes);
            let next = [&base["paid_until"], &base["trial_until"]];
            let next = next.into_iter().find(|at| **at == LATER);
            let mut whole = base.clone();
            whole["details"] = details(json!({
                "remote_access": remote, "refresh": {"next_change_at": next},
            }));
            let plain = read(base, ACCOUNT).unwrap();
            let told = read(whole, ACCOUNT).unwrap();
            assert_eq!(
                (told.access.blocked, told.access.price),
                (why, Some(800)),
                "{name}"
            );
            assert_eq!(told.again, Some(300_000), "{name}");
            let blank = AccountReport {
                access: Access {
                    blocked: None,
                    price: None,
                    ..told.access
                },
                again: None,
                ..told
            };
            assert_eq!(blank, plain, "{name}");
        }
    }

    /// A device that the relay turns away without a known code, for each of
    /// the ten accounts. Only the account's own reason leads to a plan or to a
    /// resume. A paused Pro account without details, `disabled`, is one of
    /// those that nothing explains.
    #[test]
    fn a_refusal_without_a_code_takes_its_reason_only_from_the_details() {
        let blocked =
            |reason, action| json!({"state": "blocked", "reason": reason, "action": action});
        let needs = blocked("pro_required", "view_plans");
        let paused = blocked("account_paused", "resume");
        let obstacle = |answer: Value, relay| {
            let access = read(answer, ACCOUNT).unwrap().access;
            let standing = Standing::Known(access);
            let state = PlanState {
                standing,
                relay,
                ..PlanState::default()
            };
            state.obstacle()
        };
        for (name, changes) in accounts() {
            let base = answer(changes);
            let on = base["features"]["remote_access"] == true;
            let with = |details: Value| {
                let mut whole = base.clone();
                whole["details"] = details;
                whole
            };
            for silent in [
                base.clone(),
                with(details(json!({"version": 2, "remote_access": needs}))),
                with(details(json!({"remote_access": null}))),
                with(details(
                    json!({"remote_access": blocked("other", "view_plans")}),
                )),
            ] {
                let refused = obstacle(silent.clone(), Relay::Refused);
                assert_eq!(refused, Some(Obstacle::Unsaid), "{name}");
                let before = obstacle(silent, Relay::Unknown);
                assert_eq!(before, (!on).then_some(Obstacle::Unsaid), "{name}");
            }
            // The relay of a transferred account has the last word, and the
            // host asks it.
            let own = name != "transferred";
            for (remote, why) in [(&needs, Obstacle::NeedsPro), (&paused, Obstacle::Paused)]
                .into_iter()
                .filter(|_| own)
            {
                let told = with(details(json!({"remote_access": remote})));
                assert_eq!(obstacle(told, Relay::Refused), Some(why), "{name}");
            }
        }
        let disabled = accounts().into_iter().find(|(name, _)| *name == "disabled");
        let disabled = read(answer(disabled.unwrap().1), ACCOUNT).unwrap().access;
        assert!(disabled.pro && !disabled.features.remote_access);
        // Without one of the functions there is no answer, so nothing is known.
        let mut short = answer(json!({}));
        short["features"]
            .as_object_mut()
            .unwrap()
            .remove("remote_access");
        assert!(read(short, ACCOUNT).is_err());
    }

    #[test]
    fn details_that_nobody_knows_leave_the_answer_as_it_was() {
        let plain = read(answer(json!({})), ACCOUNT).unwrap();
        for wrong in [
            json!(null),
            json!("new"),
            json!([]),
            details(json!({"version": 2})),
            details(json!({"version": "1"})),
        ] {
            let read = read(answer(json!({"details": wrong})), ACCOUNT).unwrap();
            assert_eq!(read, plain);
        }
        // One part that does not fit takes no other part with it.
        let odd = explained(json!({"offer": null, "remote_access": 5}));
        assert_eq!((odd.access.blocked, odd.access.price), (None, None));
        assert_eq!(odd.again, Some(300_000));
    }

    #[test]
    fn only_a_proposed_price_in_dollars_shows() {
        for (field, value) in [
            ("proposed", json!(false)),
            ("status", json!("on_sale")),
            ("currency", json!("EUR")),
            ("interval", json!("year")),
            ("amount_minor", json!("800")),
            ("amount_minor", json!(-800)),
        ] {
            let read = explained(json!({"offer": {field: value}}));
            assert_eq!(read.access.price, None, "{field}");
        }
        let more = explained(json!({"offer": {"amount_minor": 1250}}));
        assert_eq!(more.access.price, Some(1250));
    }

    #[test]
    fn the_next_question_comes_at_the_first_of_both_times() {
        let again = |after: Value, at: Value| {
            explained(json!({"refresh": {"after_seconds": after, "next_change_at": at}})).again
        };
        assert_eq!(again(json!(300), json!(null)), Some(300_000));
        assert_eq!(
            again(json!(300), json!("2030-05-01T00:00:20+00:00")),
            Some(20_000)
        );
        // A time that is over says nothing, and nobody asks without a pause.
        assert_eq!(again(json!(300), json!(TODAY)), Some(300_000));
        assert_eq!(again(json!(0), json!(null)), Some(60_000));
        assert_eq!(again(json!(1_000_000), json!("soon")), Some(3_600_000));
        assert_eq!(again(json!(null), json!(null)), None);
    }

    #[test]
    fn an_answer_that_does_not_fit_is_none() {
        let wrong = [
            json!({"version": 2}),
            json!({"version": "1"}),
            json!({"account_id": "somebody-else"}),
            json!({"account_id": null}),
            json!({"plan": "trial"}),
            json!({"subscription": "paused"}),
            json!({"as_of": null}),
            json!({"as_of": "today"}),
            json!({"paid_until": "infinity"}),
            json!({"waitlisted": null}),
            json!({"relay_authority": "elsewhere"}),
        ];
        for changes in wrong {
            assert!(read(answer(changes.clone()), ACCOUNT).is_err(), "{changes}");
        }
        let whole = answer(json!({}));
        assert!(read(json!([whole]), ACCOUNT).is_err());
        assert!(read(Value::Null, ACCOUNT).is_err());
        for name in ["version", "paid_until", "waitlisted", "features"] {
            let mut part = whole.clone();
            part.as_object_mut().unwrap().remove(name);
            assert!(read(part, ACCOUNT).is_err(), "{name}");
        }
        let mut part = whole;
        let features = part["features"].as_object_mut().unwrap();
        features.remove("live_assistance");
        assert!(read(part, ACCOUNT).is_err());
        // A field that comes later does no harm.
        assert!(read(answer(json!({"region": "eu"})), ACCOUNT).is_ok());
    }
}
