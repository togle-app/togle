use anyhow::{Context, Result, anyhow, bail, ensure};
use serde::{Deserialize, Serialize};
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
            &serde_json::json!({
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
                &serde_json::json!({ "type": "email", "email": email, "token": code }),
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
            &serde_json::json!({ "refresh_token": previous.refresh.as_str() }),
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
            &serde_json::json!({}),
            Some(&previous.access),
        )
        .map_err(|_| anyhow!("Could not sign out of the Togle account service"))?;
        Ok(())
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
}
