//! The remote access of an account whose relay keeps the devices itself. The
//! account service can't tell whether it is paused, so the account asks the
//! relay with its own sign-in.
use crate::relay::{RelayEndpoint, TIMEOUT, valid_access, valid_identifier};
use serde::Deserialize;
use serde_json::{Value, json};
use std::io::Read;

/// What such a relay says about the account.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupAccess {
    /// Changes with every change of the access.
    pub revision: String,
    /// In milliseconds, by the clock of the relay.
    pub expires_at: u64,
    /// The account or the service paused it. The relay doesn't tell which.
    pub paused: bool,
}

/// Why a relay told nothing about the access of an account.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoGroupAccess {
    /// This account can't do that.
    Refused,
    /// The access changed after the account last read it.
    Changed,
    /// There is no connection, or no answer that anyone can use.
    Unavailable,
}

impl RelayEndpoint {
    /// Reads the access. `token` is the sign-in of the account.
    pub fn group_access(&self, token: &str) -> Result<GroupAccess, NoGroupAccess> {
        self.ask_access(token, &json!({"operation": "status"}))
    }

    /// Ends a pause of the account itself, if the access is still the one that
    /// the person saw at `revision`. Send this only after a press.
    pub fn resume_group(&self, token: &str, revision: &str) -> Result<GroupAccess, NoGroupAccess> {
        self.ask_access(token, &json!({"operation": "resume", "revision": revision}))
    }

    fn ask_access(&self, token: &str, body: &Value) -> Result<GroupAccess, NoGroupAccess> {
        if !valid_access(token) {
            return Err(NoGroupAccess::Unavailable);
        }
        let request = crate::tls::agent(TIMEOUT)
            .post(format!("{}/v1/access", self.origin()))
            .header("Authorization", format!("Bearer {token}"))
            .config()
            .http_status_as_error(false)
            .build();
        let reply = request.send_json(body);
        let mut reply = reply.map_err(|_| NoGroupAccess::Unavailable)?;
        match reply.status().as_u16() {
            200 => {}
            403 => return Err(NoGroupAccess::Refused),
            409 => return Err(NoGroupAccess::Changed),
            _ => return Err(NoGroupAccess::Unavailable),
        }
        let body = reply.body_mut().as_reader().take(16 * 1024);
        let access: Option<GroupAccess> = serde_json::from_reader(body).ok();
        let access = access.filter(|access| valid_identifier(&access.revision, 1, 128));
        access.ok_or(NoGroupAccess::Unavailable)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stand_in;

    #[test]
    fn the_account_reads_its_access_and_ends_its_own_pause() {
        let paused = r#"{"revision":"one","expiresAt":9000,"paused":true}"#;
        let runs = r#"{"revision":"two","expiresAt":9000,"paused":false}"#;
        let (origin, served) = stand_in::serve(vec![(200, paused.into()), (200, runs.into())]);
        let relay = RelayEndpoint::on_this_computer(&origin);
        let seen = relay.group_access("token").unwrap();
        assert!(seen.paused && seen.expires_at == 9000);
        let now = relay.resume_group("token", &seen.revision).unwrap();
        assert!(!now.paused);
        let asked = served.join().unwrap();
        assert!(
            asked.iter().all(|text| {
                text.starts_with("POST /v1/access ") && text.contains("Bearer token")
            })
        );
        assert!(asked[0].ends_with(r#"{"operation":"status"}"#));
        assert!(asked[1].ends_with(r#"{"operation":"resume","revision":"one"}"#));
    }

    #[test]
    fn a_relay_that_tells_nothing_says_why() {
        use NoGroupAccess::*;
        let error = r#"{"error":"no"}"#;
        let replies = [
            (403, error, Refused),
            (409, error, Changed),
            (404, error, Unavailable),
            (503, error, Unavailable),
            (200, error, Unavailable),
            (
                200,
                r#"{"revision":"","expiresAt":1,"paused":false}"#,
                Unavailable,
            ),
            (
                200,
                r#"{"revision":"one","expiresAt":null,"paused":false}"#,
                Unavailable,
            ),
        ];
        let sent = replies
            .iter()
            .map(|(status, body, _)| (*status, (*body).into()));
        let (origin, served) = stand_in::serve(sent.collect());
        let relay = RelayEndpoint::on_this_computer(&origin);
        for (status, body, why) in replies {
            assert_eq!(relay.group_access("token"), Err(why), "{status} {body}");
        }
        served.join().unwrap();
        // Nobody listens there any more, and a broken sign-in goes nowhere.
        assert_eq!(relay.group_access("token"), Err(Unavailable));
        assert_eq!(relay.group_access("to ken"), Err(Unavailable));
    }
}
