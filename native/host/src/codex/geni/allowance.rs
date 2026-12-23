//! A quota lookup on a managed subscription. No thread, prompt, tools,
//! token refresh, reset credits or fallback billing are requested.
use super::{AccountBinding, GeniProfile, Profiles, Server, connect, identify, request};
use crate::{geni::account::digest, local::Account};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::path::Path;
use std::{
    path::PathBuf,
    sync::{Arc, Mutex, Weak, mpsc},
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Allowance {
    pub remaining: u16,
    pub expires: u64,
}

pub(super) fn owner(home: &Path) -> Option<AccountBinding> {
    let path = home.join("togle-account.json");
    let meta = std::fs::symlink_metadata(&path).ok()?;
    if !meta.is_file() || meta.len() > 16_384 {
        return None;
    }
    let saved: AccountBinding = serde_json::from_reader(std::fs::File::open(path).ok()?).ok()?;
    saved.can_resume().then_some(saved)
}

pub(crate) fn allowance_key(account: &Account, worker: &str) -> Option<String> {
    if account.found() {
        // A new sign-in in the person's own folder replaces this file.
        let sign_in = std::fs::metadata(account.home.join("auth.json")).ok()?;
        let seen = (sign_in.len(), sign_in.modified().ok()?);
        return digest(("allowance-v1", worker, seen)).ok();
    }
    digest(("allowance-v1", worker, owner(&account.home)?)).ok()
}

pub(crate) struct Reading {
    rx: mpsc::Receiver<Option<Allowance>>,
    // Only release a helper created for this lookup. Another request may
    // have started using it, or sign-in may have replaced the entire server.
    owned: Option<(PathBuf, Weak<Mutex<Server>>)>,
}

impl Reading {
    pub(crate) fn poll(&mut self, profiles: &mut Profiles) -> Option<Option<Allowance>> {
        let result = match self.rx.try_recv() {
            Ok(value) => value,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => None,
        };
        self.release(profiles);
        Some(result)
    }

    fn release(&mut self, profiles: &mut Profiles) {
        if let Some((home, owned)) = self.owned.take()
            && profiles.servers.get(&home).is_some_and(|server| {
                Weak::ptr_eq(&owned, &Arc::downgrade(server)) && Arc::strong_count(server) == 1
            })
        {
            profiles.close_server(&home);
        }
    }
}

impl Profiles {
    pub(crate) fn read_allowance(&mut self, id: &str) -> Result<Reading> {
        let new = !self.servers.contains_key(&super::super::profile_home(id)?);
        let profile = self.account_client(id, |_| super::super::ControlSocket::temporary())?;
        let (tx, rx) = mpsc::sync_channel(1);
        let mut reading = Reading {
            rx,
            owned: new.then(|| {
                let home = profile.account.home.clone();
                (home, Arc::downgrade(&profile.server))
            }),
        };
        if let Err(error) = std::thread::Builder::new()
            .name("togle-allowance".into())
            .spawn(move || {
                let answer = profile.allowance().ok();
                drop(profile);
                let _ = tx.send(answer);
            })
        {
            reading.release(self);
            return Err(error.into());
        }
        Ok(reading)
    }
}

impl GeniProfile {
    fn allowance(&self) -> Result<Allowance> {
        let mut wire = connect(&self.socket, &self.server)?;
        let deadline = Instant::now() + Duration::from_secs(12);
        let (binding, account) = identify(&mut wire, deadline)?;
        let plan = subscription(&account).context("The profile has no eligible subscription")?;
        // Quota reads may verify a saved owner but cannot enroll a new one.
        // The person's own account has no owner but the person.
        let owned = || self.account.found() || owner(&self.account.home).as_ref() == Some(&binding);
        ensure!(owned(), "The saved owner changed");
        let report = request(
            &mut wire,
            deadline,
            3,
            "account/rateLimits/read",
            json!({"excludeResetCreditDetails":true}),
        )?;
        let again = request(
            &mut wire,
            deadline,
            4,
            "account/read",
            json!({"refreshToken":false}),
        )?;
        ensure!(
            owned()
                && AccountBinding::read(&again)?.as_ref() == Some(&binding)
                && subscription(&again) == Some(plan),
            "The account changed during the allowance check"
        );
        included(
            &report,
            binding.workspace.as_deref().context("Missing workspace")?,
            plan,
            crate::workspace::now().max(0) as u64,
        )
        .context("The provider did not confirm included usage")
    }
}

fn subscription(account: &Value) -> Option<&str> {
    account["account"]["planType"].as_str().filter(|plan| {
        matches!(
            *plan,
            "plus" | "pro" | "prolite" | "promax" | "team" | "business" | "enterprise" | "edu"
        )
    })
}

fn included(report: &Value, workspace: &str, plan: &str, now: u64) -> Option<Allowance> {
    // Percentages alone cannot establish that the account may use its
    // included quota. An unknown or blocked decision must stop the job.
    if report["ordinaryUsageAllowed"] != true
        || (!report["accountId"].is_null() && report["accountId"] != workspace)
    {
        return None;
    }
    let limits = if report["rateLimitsByLimitId"].is_null() {
        &report["rateLimits"]
    } else {
        report["rateLimitsByLimitId"].get("codex")?
    };
    if limits["limitId"] != "codex"
        || (!limits["planType"].is_null() && limits["planType"] != plan)
        || (!limits["spendControlReached"].is_null() && limits["spendControlReached"] != false)
        || !limits["rateLimitReachedType"].is_null()
    {
        return None;
    }
    let mut answer = None;
    for window in [&limits["primary"], &limits["secondary"]]
        .into_iter()
        .filter(|w| !w.is_null())
    {
        let used = window["usedPercent"].as_u64()?;
        let expires = window["resetsAt"].as_u64()?;
        if used > 100 || expires <= now {
            return None;
        }
        let value = answer.get_or_insert(Allowance {
            remaining: 100,
            expires,
        });
        value.expires = value.expires.min(expires);
        value.remaining = value.remaining.min(100 - used as u16);
    }
    answer
}

#[cfg(test)]
mod tests {
    use super::*;
    fn result() -> Value {
        json!({"ordinaryUsageAllowed":true, "accountId":"work",
            "rateLimitsByLimitId":{"codex":{"limitId":"codex","planType":"plus",
                "primary":{"usedPercent":70,"resetsAt":600},
                "secondary":{"usedPercent":86,"resetsAt":900}}}})
    }
    #[test]
    fn both_windows_and_the_account_must_allow_included_usage() {
        let read = |value: &Value| included(value, "work", "plus", 100);
        assert_eq!(
            read(&result()),
            Some(Allowance {
                remaining: 14,
                expires: 600
            })
        );
        for (path, replacement) in [
            ("/ordinaryUsageAllowed", Value::Null),
            ("/ordinaryUsageAllowed", json!(false)),
            ("/accountId", json!("other")),
            ("/rateLimitsByLimitId/codex/limitId", json!("agent")),
            ("/rateLimitsByLimitId/codex/planType", json!("free")),
            ("/rateLimitsByLimitId/codex/primary/usedPercent", json!(-1)),
            ("/rateLimitsByLimitId/codex/secondary/resetsAt", json!(100)),
            ("/rateLimitsByLimitId/codex/secondary", json!({})),
        ] {
            let mut value = result();
            *value.pointer_mut(path).unwrap() = replacement;
            assert_eq!(read(&value), None, "{path}");
        }
        for (key, value) in [
            ("spendControlReached", json!(true)),
            ("rateLimitReachedType", json!("limit")),
        ] {
            let mut report = result();
            report["rateLimitsByLimitId"]["codex"][key] = value;
            assert_eq!(read(&report), None);
        }
        let mut report = result();
        report["rateLimits"] = report["rateLimitsByLimitId"]["codex"].clone();
        report["rateLimitsByLimitId"] = json!({"another":{}});
        assert_eq!(read(&report), None);
        report["rateLimitsByLimitId"] = Value::Null;
        assert_eq!(
            read(&report),
            Some(Allowance {
                remaining: 14,
                expires: 600
            })
        );
        assert!(subscription(&json!({"account":{"planType":"free"}})).is_none());
    }
}
