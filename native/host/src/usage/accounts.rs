//! Which readings belong to the same account. Two computers can use one
//! account, and its limits then count once. Each makes the same mark from
//! what the provider calls the person and the plan, and the mark says nothing
//! else about them. It never contains a name, an address or a sign-in.
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{fs::File, io::Read, path::Path};
use togle_session::Provider;

const MOST: u64 = 1024 * 1024;

fn mark(provider: Provider, person: &str, plan: &str) -> Option<String> {
    let (person, plan) = (person.trim(), plan.trim());
    if person.is_empty() || plan.is_empty() {
        return None;
    }
    let parts = ["togle.usage-account.v1", provider.key(), person, plan];
    let input = serde_json::to_vec(&parts).ok()?;
    Some(format!("{:x}", Sha256::digest(input))[..32].to_owned())
}

/// The account that Codex is signed in with in this folder. An API key has
/// no plan.
pub(super) fn codex(home: &Path) -> Option<String> {
    let mut text = Vec::new();
    let file = File::open(home.join("auth.json")).ok()?;
    file.take(MOST).read_to_end(&mut text).ok()?;
    let saved: Value = serde_json::from_slice(&text).ok()?;
    let tokens = &saved["tokens"];
    let claims = tokens["id_token"].as_str()?.split('.').nth(1)?;
    let claims = URL_SAFE_NO_PAD.decode(claims.trim_end_matches('=')).ok()?;
    let claims: Value = serde_json::from_slice(&claims).ok()?;
    let account = &claims["https://api.openai.com/auth"];
    let person = account["chatgpt_user_id"]
        .as_str()
        .or_else(|| account["user_id"].as_str())?;
    let plan = account["chatgpt_account_id"]
        .as_str()
        .or_else(|| tokens["account_id"].as_str())?;
    mark(Provider::Codex, person, plan)
}

/// The same from what `claude auth status --json` says.
pub(super) fn claude(status: &Value) -> Option<String> {
    let first = |names: &[&str]| {
        let mut found = names.iter().filter_map(|name| status[name].as_str());
        found.find(|text| !text.trim().is_empty())
    };
    let person = first(&["accountUuid", "accountId", "userUuid", "userId", "email"])?;
    let plan = first(&["orgId", "organizationId", "workspaceId"])?;
    mark(Provider::Claude, &person.to_lowercase(), plan)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sign_in(home: &Path, account: &Value) {
        let claims = json!({"email": "sam@example.test", "https://api.openai.com/auth": account});
        let claims = URL_SAFE_NO_PAD.encode(claims.to_string());
        let saved = json!({"tokens": {"id_token": format!("head.{claims}.end"),
            "account_id": "plan-1"}});
        std::fs::write(home.join("auth.json"), saved.to_string()).unwrap();
    }

    #[test]
    fn two_computers_make_the_same_mark_for_one_account_only() {
        let (one, two) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let account = json!({"chatgpt_user_id": "user-1", "chatgpt_account_id": "plan-1"});
        assert!(codex(one.path()).is_none());
        sign_in(one.path(), &account);
        sign_in(two.path(), &json!({"user_id": "user-1"}));
        let here = codex(one.path()).unwrap();
        assert_eq!(codex(two.path()).as_ref(), Some(&here));
        assert!(here.len() == 32 && !here.contains("user") && !here.contains("plan"));
        // Someone else in the same company has limits of their own.
        sign_in(two.path(), &json!({"chatgpt_user_id": "user-2"}));
        assert_ne!(codex(two.path()).unwrap(), here);
        std::fs::write(two.path().join("auth.json"), r#"{"OPENAI_API_KEY": "x"}"#).unwrap();
        assert!(codex(two.path()).is_none());
    }

    #[test]
    fn claude_needs_a_person_and_an_organization() {
        let status = |person: &str, plan: &str| json!({"email": person, "orgId": plan});
        let mine = claude(&status("Sam@example.test", "org-1"));
        assert!(mine.is_some());
        assert_eq!(claude(&status("sam@example.test", "org-1")), mine);
        assert_ne!(claude(&status("sam@example.test", "org-2")), mine);
        assert!(claude(&status("sam@example.test", "")).is_none());
        assert!(claude(&json!({"loggedIn": true})).is_none());
    }
}
