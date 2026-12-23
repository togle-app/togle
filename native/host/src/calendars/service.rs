//! The requests to Google and Outlook. A refresh token is sealed on this disk, an access token stays in memory, and
//! neither ever leaves for another address than its provider's.
use super::events::{GOOGLE_FIELDS, OUTLOOK_FIELDS, Stored, payload, read};
use super::sign_in::{Grant, encode, query};
use anyhow::{Result, anyhow, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::io::Read;
use std::time::{Duration, Instant};
use togle_session::planner::{Draft, Keeper};
use zeroize::Zeroizing;

const DAY: i64 = 86_400;
/// From yesterday to two months ahead, in pages.
const AHEAD: i64 = 60 * DAY;
const PAGES: usize = 5;
const LARGEST: u64 = 16 * 1024 * 1024;

const CHANGED: &str = "The event changed in your calendar. Refresh and review it again.";
const CHANGED_THERE: &str =
    "The meeting changed in its original calendar. Refresh and review it again.";
const UNREACHABLE: &str = "Couldn’t reach the calendar. Check your connection and try again.";
const UNCONFIRMED: &str = "Couldn’t confirm the change. Refresh the calendar before retrying.";

#[derive(Clone)]
pub(super) struct Endpoints {
    pub authorize: String,
    pub token: String,
    pub profile: String,
    /// Events are made, changed and removed here.
    pub events: String,
    /// The list of a time range.
    pub view: String,
    pub scope: &'static str,
    /// The name of this computer in the address that the browser comes back to, as each provider wants it.
    pub callback: &'static str,
}

impl Endpoints {
    pub fn of(keeper: Keeper) -> Self {
        if keeper == Keeper::Google {
            let events = "https://www.googleapis.com/calendar/v3/calendars/primary/events";
            Self {
                authorize: "https://accounts.google.com/o/oauth2/v2/auth".into(),
                token: "https://oauth2.googleapis.com/token".into(),
                profile: "https://openidconnect.googleapis.com/v1/userinfo".into(),
                events: events.into(),
                view: events.into(),
                scope: "openid email https://www.googleapis.com/auth/calendar.events",
                callback: "127.0.0.1",
            }
        } else {
            let sign_in = "https://login.microsoftonline.com/common/oauth2/v2.0";
            let me = "https://graph.microsoft.com/v1.0/me";
            Self {
                authorize: format!("{sign_in}/authorize"),
                token: format!("{sign_in}/token"),
                profile: format!("{me}?$select=id,mail,userPrincipalName"),
                events: format!("{me}/events"),
                view: format!("{me}/calendar/calendarView"),
                scope: "offline_access https://graph.microsoft.com/Calendars.ReadWrite https://graph.microsoft.com/User.Read",
                callback: "localhost",
            }
        }
    }
}

/// The saved sign-in of one calendar.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Account {
    pub client_id: String,
    #[serde(default)]
    pub client_secret: Option<String>,
    pub refresh_token: String,
    /// The same person, as a digest. Another account in the same calendar needs a new sign-in.
    pub subject: String,
    #[serde(default)]
    pub label: Option<String>,
}

struct Token {
    access: Zeroizing<String>,
    until: Instant,
}

pub(super) struct Page {
    pub events: Vec<Stored>,
    pub from: i64,
    pub to: i64,
    /// Nothing is missing, so an event that is not here is gone.
    pub complete: bool,
}

pub(super) struct Client {
    pub keeper: Keeper,
    pub endpoints: Endpoints,
    pub account: Account,
    token: Option<Token>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Method {
    Get,
    Post,
    Patch,
    Delete,
}

fn failure(error: ureq::Error) -> anyhow::Error {
    match error {
        ureq::Error::StatusCode(status) => Refused(status).into(),
        _ => anyhow!(UNREACHABLE),
    }
}

/// The provider answered with this status.
#[derive(Debug)]
struct Refused(u16);

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self.0 {
            404 | 409 | 412 => CHANGED,
            403 => "Allow access to this calendar and check the app’s calendar permissions.",
            _ => "The calendar didn’t confirm this request. Refresh your calendar before retrying.",
        })
    }
}

impl std::error::Error for Refused {}

fn body(mut reply: ureq::http::Response<ureq::Body>) -> Result<Value> {
    serde_json::from_reader(reply.body_mut().as_reader().take(LARGEST))
        .map_err(|_| anyhow!("Couldn’t read the calendar. Refresh to try again."))
}

impl Client {
    /// Turns what the browser brought back into a saved sign-in, after looking up whose calendar it is.
    pub fn sign_in(
        keeper: Keeper,
        endpoints: Endpoints,
        client_id: String,
        client_secret: Option<String>,
        grant: &Grant,
    ) -> Result<Self> {
        let mut client = Self {
            keeper,
            endpoints,
            account: Account {
                client_id,
                client_secret,
                refresh_token: String::new(),
                subject: String::new(),
                label: None,
            },
            token: None,
        };
        client.exchange(Some(grant))?;
        Ok(client)
    }

    pub fn saved(keeper: Keeper, endpoints: Endpoints, account: Account) -> Self {
        Self {
            keeper,
            endpoints,
            account,
            token: None,
        }
    }

    fn exchange(&mut self, grant: Option<&Grant>) -> Result<Zeroizing<String>> {
        let account = &self.account;
        let mut form = vec![("client_id", account.client_id.as_str())];
        if let Some(secret) = &account.client_secret {
            form.push(("client_secret", secret));
        }
        match grant {
            Some(grant) => form.extend([
                ("grant_type", "authorization_code"),
                ("code", grant.code.as_str()),
                ("code_verifier", grant.verifier.as_str()),
                ("redirect_uri", grant.redirect.as_str()),
            ]),
            None => form.extend([
                ("grant_type", "refresh_token"),
                ("refresh_token", account.refresh_token.as_str()),
            ]),
        }
        if self.keeper == Keeper::Outlook {
            form.push(("scope", self.endpoints.scope));
        }
        let reply = crate::network::agent(Duration::from_secs(20))
            .post(&self.endpoints.token)
            .header("Content-Type", "application/x-www-form-urlencoded")
            .header("Accept", "application/json")
            .send(query(&form))
            .map_err(|error| match error {
                ureq::Error::StatusCode(_) if grant.is_some() => anyhow!(
                    "Calendar sign-in failed. Check the desktop app registration and requested permissions."
                ),
                ureq::Error::StatusCode(_) => anyhow!(
                    "The calendar could not refresh access. Disconnect and sign in again."
                ),
                _ => anyhow!(UNREACHABLE),
            })?;
        let data = body(reply)?;
        let text = |key: &str| data[key].as_str().unwrap_or_default().to_owned();
        let access = Zeroizing::new(text("access_token"));
        let mut refresh = text("refresh_token");
        if refresh.is_empty() {
            refresh.clone_from(&account.refresh_token);
        }
        ensure!(
            !access.is_empty() && !refresh.is_empty(),
            "The calendar didn’t grant ongoing access. Sign in again."
        );
        let (subject, label) = self.identity(&access)?;
        ensure!(
            grant.is_some() || subject == account.subject,
            "Calendar account changed. Disconnect it and sign in again."
        );
        self.account.refresh_token = refresh;
        self.account.subject = subject;
        self.account.label = label;
        let seconds = data["expires_in"].as_u64().unwrap_or(3_600).min(86_400);
        self.token = Some(Token {
            access: access.clone(),
            until: Instant::now() + Duration::from_secs(seconds),
        });
        Ok(access)
    }

    fn identity(&self, access: &str) -> Result<(String, Option<String>)> {
        const UNKNOWN: &str = "Couldn’t verify the calendar account. Sign in again.";
        let google = self.keeper == Keeper::Google;
        let reply = crate::network::agent(Duration::from_secs(20))
            .get(&self.endpoints.profile)
            .header("Authorization", format!("Bearer {access}"))
            .call()
            .map_err(|error| match error {
                ureq::Error::StatusCode(_) => anyhow!(UNKNOWN),
                _ => anyhow!(UNREACHABLE),
            })?;
        let profile = body(reply)?;
        let subject = profile[if google { "sub" } else { "id" }]
            .as_str()
            .unwrap_or_default()
            .trim();
        ensure!(!subject.is_empty() && subject.len() <= 512, UNKNOWN);
        let label = if google {
            profile["email"]
                .as_str()
                .filter(|_| profile["email_verified"] == true)
        } else {
            profile["mail"]
                .as_str()
                .or_else(|| profile["userPrincipalName"].as_str())
        };
        Ok((
            format!(
                "{:x}",
                Sha256::digest(format!(
                    "{:?}\n{}\n{subject}",
                    self.keeper, self.account.client_id
                ))
            ),
            label
                .filter(|label| togle_session::planner::is_address(label))
                .map(str::to_owned),
        ))
    }

    fn request(
        &mut self,
        method: Method,
        url: &str,
        data: Option<&Value>,
        revision: Option<&str>,
    ) -> Result<Value> {
        self.check_address(url)?;
        for attempt in 0..2 {
            let cached = self
                .token
                .as_ref()
                .filter(|token| token.until > Instant::now() + Duration::from_secs(60))
                .map(|token| token.access.clone());
            let access = match cached {
                Some(access) if attempt == 0 => access,
                _ => self.exchange(None)?,
            };
            let agent = crate::network::agent(Duration::from_secs(25));
            let mut headers = vec![
                ("Authorization", format!("Bearer {}", *access)),
                ("Accept", "application/json".into()),
            ];
            if self.keeper == Keeper::Outlook {
                headers.push(("Prefer", "outlook.timezone=\"UTC\"".into()));
            }
            if let Some(revision) = revision {
                headers.push(("If-Match", revision.into()));
            }
            let result = match (method, data) {
                (Method::Get | Method::Delete, _) => {
                    let mut request = if method == Method::Get {
                        agent.get(url)
                    } else {
                        agent.delete(url)
                    };
                    for (name, value) in &headers {
                        request = request.header(*name, value);
                    }
                    request.call()
                }
                (Method::Post | Method::Patch, data) => {
                    let mut request = if method == Method::Post {
                        agent.post(url)
                    } else {
                        agent.patch(url)
                    };
                    for (name, value) in &headers {
                        request = request.header(*name, value);
                    }
                    request.send_json(data.unwrap_or(&Value::Null))
                }
            };
            return match result {
                Err(ureq::Error::StatusCode(401)) if attempt == 0 => continue,
                Err(error) => Err(failure(error)),
                // Without redirects every other answer than a success is one that Togle does not follow.
                Ok(reply) if !reply.status().is_success() => {
                    Err(Refused(reply.status().as_u16()).into())
                }
                Ok(reply) if method == Method::Delete || reply.status().as_u16() == 204 => {
                    drop(reply);
                    Ok(Value::Null)
                }
                Ok(reply) => body(reply),
            };
        }
        bail!("Reconnect this calendar.")
    }

    /// The next page comes as an address from the provider. It must be one of the calendar's own.
    fn check_address(&self, url: &str) -> Result<()> {
        let path = url.split(['?', '#']).next().unwrap_or_default();
        let inside = |root: &str| {
            path.eq_ignore_ascii_case(root)
                || path
                    .get(..root.len())
                    .is_some_and(|start| start.eq_ignore_ascii_case(root))
                    && path[root.len()..].starts_with('/')
                    && !path[root.len() + 1..].contains(['/', '\\'])
                    && !path[root.len()..].contains("..")
        };
        let short_view = self.endpoints.view.replace("/calendar/", "/");
        ensure!(
            inside(&self.endpoints.events)
                || inside(&self.endpoints.view)
                || path.eq_ignore_ascii_case(&short_view),
            "The calendar returned an invalid page."
        );
        Ok(())
    }

    pub fn list(&mut self, now: i64) -> Result<Page> {
        let google = self.keeper == Keeper::Google;
        let (from, to) = (now - DAY, now + AHEAD);
        let at = |seconds: i64| {
            chrono::DateTime::from_timestamp(seconds, 0)
                .map(|at| at.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
                .unwrap_or_default()
        };
        let (start, end) = (at(from), at(to));
        let fields = format!("nextPageToken,items({GOOGLE_FIELDS})");
        let first = format!(
            "{}?{}",
            self.endpoints.view,
            query(&if google {
                vec![
                    ("timeMin", start.as_str()),
                    ("timeMax", end.as_str()),
                    ("singleEvents", "true"),
                    ("orderBy", "startTime"),
                    ("maxResults", "150"),
                    ("fields", fields.as_str()),
                ]
            } else {
                vec![
                    ("startDateTime", start.as_str()),
                    ("endDateTime", end.as_str()),
                    ("$top", "150"),
                    ("$select", OUTLOOK_FIELDS),
                ]
            })
        );
        let mut url = first.clone();
        let mut events: Vec<Stored> = Vec::new();
        let mut complete = false;
        for _ in 0..PAGES {
            let page = self.request(Method::Get, &url, None, None)?;
            let rows = match &page[if google { "items" } else { "value" }] {
                Value::Array(rows) => rows.as_slice(),
                Value::Null if google => &[],
                _ => bail!("Couldn’t read the calendar. Refresh to try again."),
            };
            for row in rows {
                if let Some(event) = read(self.keeper, row)
                    && !events.iter().any(|other| other.event.id == event.event.id)
                {
                    events.push(event);
                }
            }
            let next = page[if google {
                "nextPageToken"
            } else {
                "@odata.nextLink"
            }]
            .as_str()
            .filter(|next| !next.is_empty());
            let Some(next) = next else {
                complete = true;
                break;
            };
            url = if google {
                format!("{first}&pageToken={}", encode(next))
            } else {
                next.to_owned()
            };
        }
        Ok(Page {
            events,
            from,
            to,
            complete,
        })
    }

    fn event_url(&self, remote: &str) -> String {
        format!("{}/{}", self.endpoints.events, encode(remote))
    }

    /// The event as it is there now. A change is only sent when that is what the person reviewed.
    fn latest(&mut self, seen: &Stored) -> Result<Stored> {
        let fields = if self.keeper == Keeper::Google {
            query(&[("fields", GOOGLE_FIELDS)])
        } else {
            query(&[("$select", OUTLOOK_FIELDS)])
        };
        let url = format!("{}?{fields}", self.event_url(&seen.remote));
        let row = self.request(Method::Get, &url, None, None)?;
        read(self.keeper, &row)
            .filter(|event| {
                !event.event.read_only
                    && event.event.revision == seen.event.revision
                    && event.remote == seen.remote
            })
            .ok_or_else(|| anyhow!(CHANGED_THERE))
    }

    /// Makes the event, or changes the one that the person saw. `request` makes a repeated request the same one.
    pub fn save(&mut self, draft: &Draft, seen: Option<&Stored>, request: &str) -> Result<Stored> {
        let before = seen.map(|seen| self.latest(seen)).transpose()?;
        let data = payload(draft, request, before.as_ref().map(|stored| &stored.event))?;
        let mut url = match &before {
            Some(before) => self.event_url(&before.remote),
            None => self.endpoints.events.clone(),
        };
        if self.keeper == Keeper::Google {
            let guests = !draft.guests.is_empty()
                || before
                    .as_ref()
                    .is_some_and(|before| !before.event.guests.is_empty());
            let updates = if guests { "all" } else { "none" };
            url = format!(
                "{url}?{}",
                query(&[("fields", GOOGLE_FIELDS), ("sendUpdates", updates)])
            );
        }
        let method = if before.is_some() {
            Method::Patch
        } else {
            Method::Post
        };
        let revision = seen.map(|seen| seen.event.revision.as_str());
        let row = self
            .request(method, &url, Some(&data), revision)
            .map_err(unconfirmed)?;
        read(self.keeper, &row).ok_or_else(|| {
            anyhow!("Check your calendar before trying again. The response was incomplete.")
        })
    }

    pub fn remove(&mut self, seen: &Stored) -> Result<()> {
        let current = self.latest(seen)?;
        let mut url = self.event_url(&seen.remote);
        if self.keeper == Keeper::Google {
            let guests = !current.event.guests.is_empty();
            let updates = if guests { "all" } else { "none" };
            url = format!("{url}?{}", query(&[("sendUpdates", updates)]));
        }
        self.request(Method::Delete, &url, None, Some(&seen.event.revision))
            .map(|_| ())
            .map_err(unconfirmed)
    }
}

/// Without an answer nobody knows whether the provider made the change.
fn unconfirmed(error: anyhow::Error) -> anyhow::Error {
    if error.is::<Refused>() || error.to_string() != UNREACHABLE {
        error
    } else {
        anyhow!(UNCONFIRMED)
    }
}
