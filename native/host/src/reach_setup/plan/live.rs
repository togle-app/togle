//! A check against the account service of a Dev setup that runs on this
//! computer. It signs in, reads what the account includes and signs out.
use super::*;
use crate::reach_setup::{Operation, SecretText, Setup, execute, vault::Record};
use anyhow::{Context, ensure};
use serde_json::Value;
use togle_session::account_plan::{Answer, Feature, Subscription};

/// The service without anything that changes the account.
struct OnlyAccess(Account);

impl Service for OnlyAccess {
    fn access(&self, session: &AccountSession, at: u64) -> Result<AccountReport, NoAnswer> {
        self.0.access(session, at)
    }

    fn resume(&self, _: &AccountSession, _: u64) -> Result<(), NoAnswer> {
        Err(NoAnswer::Unavailable)
    }

    fn group(&self, _: &AccountSession, _: u64) -> Result<GroupAccess, NoGroupAccess> {
        Err(NoGroupAccess::Unavailable)
    }

    fn resume_group(
        &self,
        _: &AccountSession,
        _: u64,
        _: &str,
    ) -> Result<GroupAccess, NoGroupAccess> {
        Err(NoGroupAccess::Unavailable)
    }

    fn waitlist(&self, _: &AccountSession, _: u64, _: Waitlist) -> Result<bool, NoAnswer> {
        Err(NoAnswer::Unavailable)
    }
}

/// The mail that the Dev setup keeps instead of sending it.
struct Mailbox {
    origin: String,
    address: String,
}

impl Mailbox {
    fn get(&self, path: &str) -> Result<Value> {
        let mut reply = ureq::get(format!("{}/api/v1/{path}", self.origin)).call()?;
        Ok(serde_json::from_reader(reply.body_mut().as_reader())?)
    }

    /// The newest mail to the address of this check. No other mail is opened.
    fn newest(&self) -> Result<Option<String>> {
        let list = self.get("messages?limit=50")?;
        let messages = list["messages"].as_array().context("No list of mails")?;
        let own = messages.iter().find(|mail| {
            let to = mail["To"].as_array().into_iter().flatten();
            let mut to = to.filter_map(|to| to["Address"].as_str());
            to.any(|to| to.eq_ignore_ascii_case(&self.address))
        });
        Ok(own.and_then(|mail| mail["ID"].as_str()).map(str::to_owned))
    }

    fn code(&self, earlier: Option<String>) -> Result<SecretText> {
        for _ in 0..40 {
            let newest = self.newest()?.filter(|id| Some(id) != earlier.as_ref());
            if let Some(id) = newest {
                let mail = self.get(&format!("message/{id}"))?;
                let text = mail["Text"].as_str().context("The mail has no text")?;
                let mut words = text.split(|c: char| !c.is_ascii_alphanumeric());
                let code = words.find(|word| {
                    (6..=10).contains(&word.len()) && word.bytes().all(|b| b.is_ascii_digit())
                });
                return Ok(SecretText(code.context("The mail has no code")?.into()));
            }
            std::thread::sleep(Duration::from_millis(500));
        }
        anyhow::bail!("No mail with a code came")
    }
}

#[test]
#[ignore = "it needs the account service of a Dev setup and an account with Pro"]
fn an_account_with_pro_has_all_functions_until_it_signs_out() -> Result<()> {
    let setting = |name| std::env::var(name).with_context(|| format!("Set {name}"));
    let service = setting("TOGLE_CHECK_ACCOUNT_URL")?;
    let key = setting("TOGLE_CHECK_ACCOUNT_KEY")?;
    let mailbox = Mailbox {
        origin: setting("TOGLE_CHECK_MAILBOX")?,
        address: setting("TOGLE_CHECK_EMAIL")?,
    };
    for origin in [&service, &mailbox.origin] {
        let here = origin.starts_with("http://127.0.0.1:");
        ensure!(here, "This check only talks to services on this computer");
    }
    let connection = || Connection {
        account_origin: service.clone(),
        public_key: key.clone(),
        relay: "ws://127.0.0.1:9/v1".into(),
    };
    let home = tempfile::tempdir()?;
    let setup = Setup::new(home.path().to_owned());
    let run = |operation| execute(home.path(), connection(), operation, &setup.signal);
    let earlier = mailbox.newest()?;
    run(Operation::SendCode(mailbox.address.clone()))?;
    run(Operation::Verify {
        code: mailbox.code(earlier)?,
        email: mailbox.address.clone(),
    })?;
    let vault = Vault::new(home.path())?;
    let read = || -> Result<PlanState> {
        let account = OnlyAccess(Account::new(&service, &key)?);
        let at = now()?;
        let session = signed_in(&vault, &account.0, at)?;
        let due = setup
            .plans
            .due(session.user(), PlanRequest::Read, at, renewals());
        let told = ask(
            &account,
            &session,
            at,
            PlanRequest::Read,
            &setup.plans.seen(),
        );
        if std::env::var_os("TOGLE_CHECK_ACCOUNT_DETAILS").is_some() {
            let report = told.as_ref().map_err(|why| *why)?;
            let access = report.access.as_ref().map_err(|why| *why)?;
            ensure!(access.price == Some(800), "Missing proposed monthly price");
            ensure!(access.blocked.is_none(), "Unexpected remote access block");
            ensure!(
                report.fresh == access.holds().unwrap_or(u64::MAX).min(300_000),
                "Missing account refresh interval"
            );
        }
        let turn = due.context("The question was not due")?;
        setup.plans.receive(turn, told, renewals());
        setup.plan_at(connection(), PlanRequest::Show)
    };
    let state = read();
    // The sign-out comes first, so a failed check leaves no session behind.
    let left = run(Operation::SignOut)?;
    let state = state?;
    assert!(state.pro(), "{:?}", state.standing);
    for feature in Feature::ALL {
        assert_eq!(state.has(feature), Answer::Yes, "{feature:?}");
    }
    let access = state.access().context("The plan is known")?;
    assert!(
        access.features.hosted_monitoring,
        "Reserved flag is preserved"
    );
    assert_eq!(access.subscription, Subscription::Active);
    assert!(access.holds().is_some_and(|left| left > 0));

    assert_eq!(left, "Signed out of your Togle account");
    let state = setup.plan_at(connection(), PlanRequest::Show)?;
    assert_eq!(state, PlanState::default());
    for feature in Feature::ALL {
        assert_eq!(state.has(feature), Answer::Unknown, "{feature:?}");
    }
    assert!(vault.read(Record::Account)?.is_none());
    let known = setup.plans.0.lock().unwrap();
    assert!(known.told.is_none() && known.user.is_empty());
    vault.remove_test_key()
}
