use crate::AccountReport;
use anyhow::{Context, Result, anyhow, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::io::Read;
use std::time::Duration;
use tungstenite::http::Uri;
use zeroize::Zeroizing;

const POST_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_REPLY: u64 = 128 * 1024;

/// Togle account authentication. App hosts own the tokens and persist them in
/// their channel's system keystore before replacing an existing session.
pub struct Account {
    origin: String,
    public_key: String,
    web: ureq::Agent,
}

pub struct AccountSession {
    access: Zeroizing<String>,
    refresh: Zeroizing<String>,
    expires_at: u64,
    email: String,
    user: String,
    origin: String,
}

#[derive(Serialize)]
struct Stored<'a> {
    access: &'a str,
    refresh: &'a str,
    expires_at: u64,
    email: &'a str,
    user: &'a str,
    origin: &'a str,
}

#[derive(Deserialize)]
struct StoredSession {
    access: String,
    refresh: String,
    expires_at: u64,
    email: String,
    user: String,
    origin: String,
}

#[derive(Deserialize)]
struct SessionReply {
    access_token: String,
    refresh_token: String,
    expires_in: Option<u64>,
    user: User,
}

#[derive(Deserialize)]
struct User {
    id: String,
    email: String,
}

/// The place of an account on the waitlist for Togle Pro.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Waitlist {
    Read,
    Join,
    Leave,
}

/// Why the account service told nothing. None of this says anything about the
/// plan of the account.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoAnswer {
    /// The service no longer takes this sign-in.
    SignIn,
    /// The service does not have the function.
    Missing,
    /// There is no connection, or no answer that anyone can use.
    Unavailable,
}

impl NoAnswer {
    /// Reads a refusal of the service by its status and its own code.
    fn of(status: u16, code: &str) -> Self {
        match (status, code) {
            (401, "42501") | (403, "28000") => Self::SignIn,
            (404, "PGRST202") => Self::Missing,
            _ => Self::Unavailable,
        }
    }
}

impl std::fmt::Display for NoAnswer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::SignIn => "Sign in to your Togle account again",
            Self::Missing => "The Togle account service can’t do this yet",
            Self::Unavailable => "The Togle account service did not answer",
        })
    }
}

impl std::error::Error for NoAnswer {}

impl Account {
    /// Supply the account service origin and public key from the Dev configuration.
    pub fn new(origin: &str, public_key: &str) -> Result<Self> {
        let origin = origin.trim_end_matches('/');
        let uri: Uri = origin.parse().context("Invalid Togle account origin")?;
        let authority = uri
            .authority()
            .context("The Togle account origin has no hostname")?;
        let local = cfg!(feature = "local-dev") && origin == "http://127.0.0.1:55431";
        ensure!(
            local
                || (uri.scheme_str() == Some("https")
                    && authority.host() == authority.as_str()
                    && uri.path() == "/"
                    && uri.query().is_none()
                    && (authority.host().ends_with(".supabase.co")
                        || authority.host().ends_with(".togle.app"))),
            "Configure the Togle account service for this Dev channel"
        );
        ensure!(
            valid_token(public_key),
            "The Togle account public key is unavailable"
        );
        let web = crate::tls::agent(POST_TIMEOUT);
        Ok(Self {
            origin: origin.into(),
            public_key: public_key.into(),
            web,
        })
    }

    pub fn send_code(&self, email: &str) -> Result<()> {
        ensure!(
            valid_email(email),
            "Enter the email address for your Togle account"
        );
        match self.post(
            "/auth/v1/otp?redirect_to=https%3A%2F%2Ftogle.app",
            &json!({
                "email": email, "create_user": true
            }),
            None,
        ) {
            Ok(_) => Ok(()),
            Err(ureq::Error::StatusCode(429)) => {
                bail!("Too many sign-in emails. Wait a minute and try again.")
            }
            Err(_) => bail!("Could not send the Togle sign-in code"),
        }
    }

    pub fn verify(&self, email: &str, code: &str, now: u64) -> Result<AccountSession> {
        ensure!(
            valid_email(email)
                && (6..=10).contains(&code.len())
                && code.bytes().all(|b| b.is_ascii_digit()),
            "Enter the code from the Togle sign-in email"
        );
        let reply = self
            .post(
                "/auth/v1/verify",
                &json!({ "type": "email", "email": email, "token": code }),
                None,
            )
            .map_err(|_| anyhow!("Could not verify the Togle sign-in code"))?;
        self.read_reply(reply, None, now)
    }

    /// Replaces the rotated credentials for the same user. An invalid refresh
    /// token returns None so the caller can clear the saved session.
    pub fn refresh(&self, previous: &AccountSession, now: u64) -> Result<Option<AccountSession>> {
        ensure!(
            previous.origin == self.origin,
            "The account session belongs to a different Dev service"
        );
        let reply = match self.post(
            "/auth/v1/token?grant_type=refresh_token",
            &json!({ "refresh_token": previous.refresh.as_str() }),
            None,
        ) {
            Ok(reply) => reply,
            Err(ureq::Error::StatusCode(400 | 401 | 403)) => return Ok(None),
            Err(_) => bail!("Could not renew the Togle account session"),
        };
        self.read_reply(reply, Some(&previous.user), now).map(Some)
    }

    pub fn sign_out(&self, previous: &AccountSession) -> Result<()> {
        ensure!(
            previous.origin == self.origin,
            "The account session belongs to a different Dev service"
        );
        self.post(
            "/auth/v1/logout?scope=local",
            &json!({}),
            Some(&previous.access),
        )
        .map_err(|_| anyhow!("Could not sign out of the Togle account service"))?;
        Ok(())
    }

    /// What the account includes, and whether it waits for Togle Pro.
    pub fn access(&self, session: &AccountSession, now: u64) -> Result<AccountReport, NoAnswer> {
        let answer = self.ask("my_access_v1", &json!({}), session, now)?;
        crate::access::read(answer, &session.user).map_err(|_| NoAnswer::Unavailable)
    }

    /// Publish this sign-in's display name and suggest other installations
    /// on the same account and service. No invitation or authority is exchanged.
    pub fn device_names(
        &self,
        session: &AccountSession,
        now: u64,
        service: &crate::Service,
        name: &str,
        phone: bool,
    ) -> Result<Vec<togle_session::AccountDevice>, NoAnswer> {
        let name = name
            .trim()
            .chars()
            .take(togle_session::DEVICE_NAME)
            .collect::<String>();
        if togle_session::device_name_problem(&name, []).is_some() {
            return Err(NoAnswer::Unavailable);
        }
        let reply = self.ask(
            "my_togle_devices_v1",
            &json!({
                "p_name": name, "p_phone": phone, "p_service": service.mark(),
            }),
            session,
            now,
        )?;
        let mut devices: Vec<togle_session::AccountDevice> =
            serde_json::from_value(reply).map_err(|_| NoAnswer::Unavailable)?;
        if devices.len() > 64 {
            return Err(NoAnswer::Unavailable);
        }
        devices.retain(|row| {
            row.name == row.name.trim()
                && togle_session::device_name_problem(&row.name, [name.as_str()]).is_none()
                && !row.name.chars().any(|c| matches!(c,
                    '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
        });
        Ok(devices)
    }

    /// Switches remote access on for an account that has it off. Send this
    /// only after a press. The account may still need Togle Pro.
    pub fn resume_remote(&self, session: &AccountSession, now: u64) -> Result<(), NoAnswer> {
        let off = self.ask("set_reach_off", &json!({"turn_off": false}), session, now)?;
        let done = off == Value::Bool(false);
        done.then_some(()).ok_or(NoAnswer::Unavailable)
    }

    /// Whether the account waits for Togle Pro, after the change if this asks
    /// for one.
    pub fn waitlist(
        &self,
        session: &AccountSession,
        now: u64,
        request: Waitlist,
    ) -> Result<bool, NoAnswer> {
        let function = match request {
            Waitlist::Read => "my_pro_waitlist",
            Waitlist::Join => "join_pro_waitlist",
            Waitlist::Leave => "leave_pro_waitlist",
        };
        let answer = self.ask(function, &json!({}), session, now)?;
        answer.as_bool().ok_or(NoAnswer::Unavailable)
    }

    /// Calls a function of the account service for the person who is signed in.
    fn ask(
        &self,
        function: &str,
        body: &Value,
        session: &AccountSession,
        now: u64,
    ) -> Result<Value, NoAnswer> {
        let own = session.origin == self.origin;
        let access = session.access(now).filter(|_| own);
        let access = access.ok_or(NoAnswer::SignIn)?;
        let request = self
            .web
            .post(format!("{}/rest/v1/rpc/{function}", self.origin))
            .header("apikey", &self.public_key)
            .header("Authorization", format!("Bearer {access}"))
            .config()
            .http_status_as_error(false)
            .build();
        let reply = request.send_json(body);
        let mut reply = reply.map_err(|_| NoAnswer::Unavailable)?;
        let status = reply.status();
        let body = reply.body_mut().as_reader().take(MAX_REPLY);
        let body: Option<Value> = serde_json::from_reader(body).ok();
        if status.is_success() {
            return body.ok_or(NoAnswer::Unavailable);
        }
        let code = body.as_ref().and_then(|body| body["code"].as_str());
        Err(NoAnswer::of(status.as_u16(), code.unwrap_or_default()))
    }

    pub fn restore(&self, data: &str) -> Result<AccountSession> {
        ensure!(
            data.len() as u64 <= MAX_REPLY,
            "The saved Togle account session is invalid"
        );
        let raw: StoredSession = serde_json::from_str(data)
            .map_err(|_| anyhow!("Sign in to the Togle account again"))?;
        let restored = AccountSession {
            access: Zeroizing::new(raw.access),
            refresh: Zeroizing::new(raw.refresh),
            expires_at: raw.expires_at,
            email: raw.email,
            user: raw.user,
            origin: raw.origin,
        };
        ensure!(
            restored.origin == self.origin && restored.valid(),
            "Sign in to the Togle account again"
        );
        Ok(restored)
    }

    fn post(
        &self,
        path: &str,
        body: &impl Serialize,
        token: Option<&str>,
    ) -> Result<ureq::http::Response<ureq::Body>, ureq::Error> {
        let request = self
            .web
            .post(format!("{}{path}", self.origin))
            .header("apikey", &self.public_key);
        let request = if let Some(token) = token {
            request.header("Authorization", format!("Bearer {token}"))
        } else {
            request
        };
        request.send_json(body)
    }

    fn read_reply(
        &self,
        mut reply: ureq::http::Response<ureq::Body>,
        user: Option<&str>,
        now: u64,
    ) -> Result<AccountSession> {
        let value: SessionReply =
            serde_json::from_reader(reply.body_mut().as_reader().take(MAX_REPLY))
                .map_err(|_| anyhow!("The Togle account service returned an invalid session"))?;
        let session = AccountSession {
            access: Zeroizing::new(value.access_token),
            refresh: Zeroizing::new(value.refresh_token),
            expires_at: now.saturating_add(value.expires_in.unwrap_or(3600).min(86_400) * 1000),
            email: value.user.email,
            user: value.user.id,
            origin: self.origin.clone(),
        };
        ensure!(
            session.valid()
                && user.is_none_or(|user| session.user == user)
                && session.expires_at > now,
            "The Togle account session did not match"
        );
        Ok(session)
    }
}

impl AccountSession {
    pub fn email(&self) -> &str {
        &self.email
    }

    pub fn user(&self) -> &str {
        &self.user
    }

    pub fn access(&self, now: u64) -> Option<&str> {
        (self.expires_at > now.saturating_add(60_000)).then_some(self.access.as_str())
    }

    pub fn store_payload(&self) -> Result<Zeroizing<String>> {
        Ok(Zeroizing::new(serde_json::to_string(&Stored {
            access: &self.access,
            refresh: &self.refresh,
            expires_at: self.expires_at,
            email: &self.email,
            user: &self.user,
            origin: &self.origin,
        })?))
    }

    fn valid(&self) -> bool {
        valid_token(&self.access)
            && valid_token(&self.refresh)
            && valid_email(&self.email)
            && (1..=128).contains(&self.user.len())
            && self
                .user
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
    }
}

fn valid_token(value: &str) -> bool {
    (1..=8192).contains(&value.len()) && value.bytes().all(|byte| byte.is_ascii_graphic())
}

fn valid_email(value: &str) -> bool {
    if value.len() > 254
        || value
            .chars()
            .any(|ch| ch.is_whitespace() || ch.is_control())
    {
        return false;
    }
    let Some((local, domain)) = value.split_once('@') else {
        return false;
    };
    !local.is_empty()
        && domain
            .split_once('.')
            .is_some_and(|(name, suffix)| !name.is_empty() && !suffix.is_empty())
        && !domain.contains('@')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_account_session_stays_bound_to_its_channel_origin() -> Result<()> {
        let dev = Account::new("https://example-dev.supabase.co", "test-public")?;
        let beta = Account::new("https://example-beta.supabase.co", "test-public")?;
        let saved = r#"{"access":"access","refresh":"refresh","expires_at":61001,"email":"fixture@example.com","user":"test-id","origin":"https://example-dev.supabase.co"}"#;
        let session = dev.restore(saved)?;
        assert_eq!(session.access(1000), Some("access"));
        assert_eq!(session.access(1001), None);
        assert!(beta.restore(&session.store_payload()?).is_err());
        assert!(
            Account::new(
                "https://example-dev.supabase.co@elsewhere.example",
                "test-public"
            )
            .is_err()
        );
        Ok(())
    }

    /// The account service that answers with these replies.
    fn stand_in(
        replies: Vec<(u16, String)>,
    ) -> Result<(Account, std::thread::JoinHandle<Vec<String>>)> {
        let (origin, served) = crate::stand_in::serve(replies);
        let account = Account {
            origin,
            public_key: "test-public".into(),
            web: crate::tls::agent(POST_TIMEOUT),
        };
        Ok((account, served))
    }

    fn signed_in(account: &Account, user: &str) -> Result<AccountSession> {
        let saved = json!({
            "access": "access", "refresh": "refresh", "expires_at": 61_000,
            "email": "fixture@example.com", "user": user, "origin": account.origin,
        });
        account.restore(&saved.to_string())
    }

    #[test]
    fn device_names_are_limited_to_the_service_and_never_replace_pairing() -> Result<()> {
        let rows = json!([
            {"name":"Desktop 2","phone":false},{"name":"Ari’s phone","phone":true},
            {"name":"desk","phone":false},{"name":" bad name","phone":false},
            {"name":"bad\nname","phone":true},{"name":"\u{202e}hidden","phone":false}
        ]);
        let (account, served) = stand_in(vec![
            (200, rows.to_string()),
            (404, json!({"code":"PGRST202"}).to_string()),
            (200, json!([{"name":"unverified"}]).to_string()),
        ])?;
        let session = signed_in(&account, "fixture")?;
        let service = crate::Service::new("fixture-scope", &account.origin);
        let list = |name: &str| account.device_names(&session, 0, &service, name, false);
        assert_eq!(list(" "), Err(NoAnswer::Unavailable));
        let devices = list("Desk").unwrap();
        assert_eq!(devices.len(), 2);
        assert_eq!(devices[0].name, "Desktop 2");
        assert!(!devices[0].phone && devices[1].phone);
        assert_eq!(list("Desk"), Err(NoAnswer::Missing));
        assert_eq!(list("Desk"), Err(NoAnswer::Unavailable));
        for asked in served.join().unwrap() {
            assert!(asked.starts_with("POST /rest/v1/rpc/my_togle_devices_v1 "));
            let body: Value = serde_json::from_str(asked.split("\r\n\r\n").nth(1).unwrap())?;
            assert_eq!(
                body,
                json!({"p_name":"Desk","p_phone":false,"p_service":service.mark()})
            );
        }
        Ok(())
    }

    #[test]
    fn the_plan_and_the_waitlist_come_from_their_own_functions() -> Result<()> {
        use crate::access::tests::{ACCOUNT, answer};
        let whole = answer(json!({"waitlisted": true})).to_string();
        let (account, served) = stand_in(vec![
            (200, whole.clone()),
            (200, format!("[{whole}]")),
            (200, whole.replace(ACCOUNT, "another")),
            (200, whole[..40].into()),
            (200, "true".into()),
            (200, "null".into()),
        ])?;
        let session = signed_in(&account, ACCOUNT)?;
        let report = account.access(&session, 0)?;
        assert!(report.waitlisted && !report.access.pro);
        for _ in 0..3 {
            assert_eq!(account.access(&session, 0), Err(NoAnswer::Unavailable));
        }
        assert_eq!(account.waitlist(&session, 0, Waitlist::Join), Ok(true));
        let nothing = account.waitlist(&session, 0, Waitlist::Leave);
        assert_eq!(nothing, Err(NoAnswer::Unavailable));
        // An expired sign-in asks nothing.
        assert_eq!(account.access(&session, 61_000), Err(NoAnswer::SignIn));
        let asked = served.join().unwrap();
        let functions: Vec<_> = asked
            .iter()
            .map(|text| text.split(' ').nth(1).unwrap())
            .collect();
        let function = |name| format!("/rest/v1/rpc/{name}");
        let plan = function("my_access_v1");
        assert!(functions[..4].iter().all(|path| **path == plan));
        let rest = ["join_pro_waitlist", "leave_pro_waitlist"];
        assert_eq!(functions[4..], rest.map(function));
        assert!(asked[0].contains("Bearer access"));
        Ok(())
    }

    #[test]
    fn remote_access_goes_on_only_when_the_service_says_so() -> Result<()> {
        let replies = ["false", "true", "null"].map(|body| (200, body.to_owned()));
        let (account, served) = stand_in(replies.to_vec())?;
        let session = signed_in(&account, "fixture")?;
        assert_eq!(account.resume_remote(&session, 0), Ok(()));
        for _ in 0..2 {
            let still = account.resume_remote(&session, 0);
            assert_eq!(still, Err(NoAnswer::Unavailable));
        }
        for asked in served.join().unwrap() {
            assert!(asked.starts_with("POST /rest/v1/rpc/set_reach_off "));
            assert!(asked.ends_with(r#"{"turn_off":false}"#));
        }
        Ok(())
    }

    #[test]
    fn each_refusal_of_the_service_has_its_own_meaning() -> Result<()> {
        let refusals = [
            (401, "42501", NoAnswer::SignIn),
            (403, "28000", NoAnswer::SignIn),
            (500, "55000", NoAnswer::Unavailable),
            (404, "PGRST202", NoAnswer::Missing),
            // Something between here and the service answered.
            (404, "", NoAnswer::Unavailable),
            (401, "PGRST303", NoAnswer::Unavailable),
            (503, "", NoAnswer::Unavailable),
        ];
        let replies = refusals.map(|(status, code, _)| {
            let body = match code {
                "" => "<html></html>".to_owned(),
                code => format!(r#"{{"code":"{code}","message":"no"}}"#),
            };
            (status, body)
        });
        let (account, served) = stand_in([replies.to_vec(), replies.to_vec()].concat())?;
        let session = signed_in(&account, "fixture")?;
        for (status, code, meaning) in refusals {
            let plan = account.access(&session, 0);
            assert_eq!(plan, Err(meaning), "{status} {code}");
        }
        for (status, code, meaning) in refusals {
            let waits = account.waitlist(&session, 0, Waitlist::Read);
            assert_eq!(waits, Err(meaning), "{status} {code}");
        }
        served.join().unwrap();
        // Nobody listens there any more.
        let gone = account.access(&session, 0);
        assert_eq!(gone, Err(NoAnswer::Unavailable));
        Ok(())
    }
}
