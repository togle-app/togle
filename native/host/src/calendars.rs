//! The Google and Outlook calendars that this computer signed in to.
//!
//! Signing in, checking and changing a calendar take seconds, so each runs on a thread of its own, one per calendar and
//! one change at a time. `take` hands the results to the host, which brings the saved meetings up to date.
use crate::vault::{Sealer, Vault};
use anyhow::{Context, Result, anyhow, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};
use togle_session::SecretText;
use togle_session::planner::direct::{DirectCalendar, DirectEvent, DirectState, DirectView};
use togle_session::planner::{Draft, Keeper};

mod events;
mod service;
mod sign_in;
use events::Stored;
use service::{Account, Client, Endpoints, Page};
use sign_in::SignIn;

#[cfg(test)]
pub(crate) mod tests;

const FILE: &str = "calendars.sealed";
const LARGEST: usize = 32 * 1024 * 1024;
const SIGN_IN_TIME: Duration = Duration::from_secs(180);
/// A connected calendar is looked at again after this long.
const SYNC_EVERY: Duration = Duration::from_secs(600);

const BUSY: &str = "Wait for the current calendar change to finish.";
pub(crate) const DISCONNECTED: &str = "Connect the calendar on this desktop first.";

/// What is saved about one calendar.
#[derive(Clone, Serialize, Deserialize)]
struct Saved {
    account: Account,
    /// A new one with each sign-in. What the person allowed for a calendar ends with it.
    binding: String,
    #[serde(default)]
    synced_at: Option<i64>,
    #[serde(default)]
    events: Vec<Stored>,
}

enum Work {
    SignIn {
        stop: Arc<AtomicBool>,
    },
    Sync,
    Save {
        ticket: u64,
        meeting: Option<u64>,
    },
    Remove {
        ticket: u64,
        meeting: u64,
        event: String,
    },
}

enum Answer {
    Listed(Page),
    Saved(Box<Stored>),
    Removed,
}

struct Running {
    work: Work,
    /// The client comes back with a fresh token.
    answer: Receiver<(Option<Client>, Result<Answer>)>,
}

#[derive(Default)]
struct Row {
    saved: Option<Saved>,
    client: Option<Client>,
    running: Option<Running>,
    problem: Option<String>,
}

/// What the host has to do with a result.
#[derive(Debug)]
pub(crate) enum Finished {
    /// The events are up to date. A range means that nothing is missing in it.
    Listed {
        keeper: Keeper,
        checked: Option<(i64, i64)>,
    },
    Saved {
        ticket: u64,
        meeting: Option<u64>,
        event: DirectEvent,
    },
    Removed {
        ticket: u64,
        meeting: u64,
    },
    Failed {
        ticket: u64,
        problem: String,
    },
}

pub(crate) struct Calendars {
    root: PathBuf,
    sealer: Option<Sealer>,
    loaded: bool,
    rows: BTreeMap<Keeper, Row>,
    endpoints: fn(Keeper, &str) -> Endpoints,
    /// Where the pretend services of a test listen.
    base: String,
    next_ticket: u64,
    next_sync: Option<Instant>,
}

/// The app that the organization registered, when this computer has one.
fn configured(keeper: Keeper) -> (String, Option<String>) {
    let read = |name: &str| {
        std::env::var(name)
            .ok()
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty())
    };
    match keeper {
        Keeper::Google => (
            read("TOGLE_GOOGLE_CALENDAR_CLIENT_ID").unwrap_or_default(),
            read("TOGLE_GOOGLE_CALENDAR_CLIENT_SECRET"),
        ),
        _ => (
            read("TOGLE_OUTLOOK_CALENDAR_CLIENT_ID").unwrap_or_default(),
            None,
        ),
    }
}

fn is_client(keeper: Keeper, id: &str) -> bool {
    if keeper == Keeper::Google {
        return id
            .strip_suffix(".apps.googleusercontent.com")
            .is_some_and(|name| {
                !name.is_empty()
                    && name
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
            });
    }
    let parts: Vec<_> = id.split('-').collect();
    parts.iter().map(|part| part.len()).eq([8, 4, 4, 4, 12])
        && parts
            .iter()
            .all(|part| part.bytes().all(|byte| byte.is_ascii_hexdigit()))
}

fn identifier() -> Result<String> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).map_err(|_| anyhow!("Couldn’t start the calendar request."))?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

impl Row {
    fn state(&self) -> DirectState {
        match (&self.saved, self.running.as_ref().map(|run| &run.work)) {
            (None, Some(Work::SignIn { .. })) => DirectState::SigningIn,
            (Some(_), Some(Work::Sync)) => DirectState::Syncing,
            (Some(_), _) => DirectState::Connected,
            (None, _) => DirectState::Off,
        }
    }

    /// Runs one request away from the host's lock. The client goes along and comes back.
    fn start(
        &mut self,
        work: Work,
        request: impl FnOnce(&mut Client) -> Result<Answer> + Send + 'static,
    ) -> Result<()> {
        ensure!(self.running.is_none(), BUSY);
        let mut client = self.client.take().context(DISCONNECTED)?;
        let (send, answer) = channel();
        std::thread::Builder::new()
            .name("calendar".into())
            .spawn(move || {
                let result = request(&mut client);
                let _ = send.send((Some(client), result));
            })?;
        self.running = Some(Running { work, answer });
        Ok(())
    }
}

impl Calendars {
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
            sealer: None,
            loaded: false,
            rows: Keeper::DIRECT
                .into_iter()
                .map(|keeper| (keeper, Row::default()))
                .collect(),
            endpoints: |keeper, _| Endpoints::of(keeper),
            base: String::new(),
            next_ticket: 0,
            next_sync: None,
        }
    }

    fn sealer(&mut self, create: bool) -> Result<&Sealer> {
        if self.sealer.is_none() {
            self.sealer = Some(Vault::new(&self.root)?.sealer(create)?);
        }
        self.sealer.as_ref().context("Missing device key")
    }

    fn row(&mut self, keeper: Keeper) -> &mut Row {
        self.rows.entry(keeper).or_default()
    }

    /// Reads the saved sign-ins once. Without any, the device key is not needed and not made.
    fn load(&mut self) {
        if self.loaded {
            return;
        }
        self.loaded = true;
        let path = self.root.join(FILE);
        if !path.exists() {
            return;
        }
        let read = self
            .sealer(false)
            .and_then(|sealer| sealer.read(&path, "calendars", LARGEST))
            .and_then(|text| {
                let text = text.context("Missing calendars")?;
                Ok(serde_json::from_slice::<BTreeMap<Keeper, Saved>>(&text)?)
            });
        match read {
            Ok(saved) => {
                for (keeper, saved) in saved {
                    let endpoints = (self.endpoints)(keeper, &self.base);
                    let client = Client::saved(keeper, endpoints, saved.account.clone());
                    let row = self.row(keeper);
                    row.client = Some(client);
                    row.saved = Some(saved);
                }
            }
            Err(_) => {
                for row in self.rows.values_mut() {
                    row.problem =
                        Some("Couldn’t unlock this calendar. Reconnect to continue.".into());
                }
            }
        }
    }

    fn save(&mut self) -> Result<()> {
        let saved: BTreeMap<Keeper, &Saved> = self
            .rows
            .iter()
            .filter_map(|(keeper, row)| Some((*keeper, row.saved.as_ref()?)))
            .collect();
        let path = self.root.join(FILE);
        if saved.is_empty() {
            return match std::fs::remove_file(path) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.into()),
                _ => Ok(()),
            };
        }
        let text = zeroize::Zeroizing::new(serde_json::to_vec(&saved)?);
        self.sealer(true)?.write(&path, "calendars", &text)
    }

    pub fn view(&mut self) -> DirectView {
        self.load();
        DirectView {
            calendars: self
                .rows
                .iter()
                .map(|(keeper, row)| DirectCalendar {
                    keeper: *keeper,
                    state: row.state(),
                    configured: !configured(*keeper).0.is_empty(),
                    account: row
                        .saved
                        .as_ref()
                        .and_then(|saved| saved.account.label.clone()),
                    synced_at: row.saved.as_ref().and_then(|saved| saved.synced_at),
                    problem: row.problem.clone(),
                })
                .collect(),
            events: self
                .rows
                .values()
                .filter_map(|row| row.saved.as_ref())
                .flat_map(|saved| saved.events.iter().map(|stored| stored.event.clone()))
                .collect(),
        }
    }

    pub fn event(&mut self, keeper: Keeper, id: &str) -> Option<DirectEvent> {
        self.load();
        self.stored(keeper, id).map(|stored| stored.event.clone())
    }

    pub fn events(&self, keeper: Keeper) -> Vec<DirectEvent> {
        self.rows
            .get(&keeper)
            .and_then(|row| row.saved.as_ref())
            .map(|saved| saved.events.iter().map(|row| row.event.clone()).collect())
            .unwrap_or_default()
    }

    fn stored(&self, keeper: Keeper, id: &str) -> Option<&Stored> {
        let saved = self.rows.get(&keeper)?.saved.as_ref()?;
        saved.events.iter().find(|stored| stored.event.id == id)
    }

    /// Whether this change still waits for its service.
    pub fn waiting(&self, ticket: u64) -> bool {
        self.rows.values().any(|row| {
            matches!(
                row.running.as_ref().map(|run| &run.work),
                Some(Work::Save { ticket: other, .. } | Work::Remove { ticket: other, .. })
                    if *other == ticket
            )
        })
    }

    /// Names this sign-in. Another account, or the same one after a new sign-in, has another name.
    pub fn binding(&mut self, keeper: Keeper) -> Option<String> {
        self.load();
        Some(self.rows.get(&keeper)?.saved.as_ref()?.binding.clone())
    }

    /// A calendar service is being asked, so the host must not stop now.
    pub fn busy(&self) -> bool {
        self.rows.values().any(|row| {
            row.running
                .as_ref()
                .is_some_and(|run| !matches!(run.work, Work::Sync))
        })
    }

    /// Starts the sign-in and returns the page that the window opens in the browser.
    pub fn connect(
        &mut self,
        keeper: Keeper,
        client_id: &str,
        client_secret: Option<SecretText>,
    ) -> Result<String> {
        ensure!(keeper != Keeper::Togle, "Choose Google or Outlook.");
        self.load();
        let row = self.row(keeper);
        ensure!(
            row.saved.is_none() && row.running.is_none(),
            "Disconnect the current calendar before connecting another."
        );
        let (own, own_secret) = configured(keeper);
        let typed = client_id.trim();
        let client = if typed.is_empty() { &own } else { typed }.to_owned();
        ensure!(
            is_client(keeper, &client),
            "Enter the desktop app’s registered client ID."
        );
        let secret = client_secret
            .map(|secret| secret.0.trim().to_owned())
            .filter(|secret| !secret.is_empty())
            .or_else(|| own_secret.filter(|_| client == own))
            .filter(|_| keeper == Keeper::Google);
        ensure!(
            client.len() <= 500 && secret.as_ref().is_none_or(|secret| secret.len() <= 500),
            "Enter the desktop app’s registered client ID."
        );
        // The key must be there before the browser opens. A sign-in that cannot be saved would be lost.
        self.sealer(true)?;
        let endpoints = (self.endpoints)(keeper, &self.base);
        let sign_in = SignIn::begin(&endpoints, keeper, &client)?;
        let url = sign_in.url.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let (send, answer) = channel();
        let stopped = Arc::clone(&stop);
        std::thread::Builder::new()
            .name("calendar-sign-in".into())
            .spawn(move || {
                let connect = || {
                    let grant = sign_in.wait(&stopped, SIGN_IN_TIME)?;
                    let mut service = Client::sign_in(keeper, endpoints, client, secret, &grant)?;
                    ensure!(!stopped.load(Ordering::Acquire), "Sign-in cancelled.");
                    let page = service.list(crate::workspace::now());
                    Ok((service, page))
                };
                let _ = send.send(match connect() {
                    // The sign-in holds even when the first look at the calendar fails.
                    Ok((service, page)) => (Some(service), page.map(Answer::Listed)),
                    Err(error) => (None, Err(error)),
                });
            })?;
        let row = self.row(keeper);
        row.problem = None;
        row.running = Some(Running {
            work: Work::SignIn { stop },
            answer,
        });
        Ok(url)
    }

    pub fn cancel_sign_in(&mut self, keeper: Keeper) {
        if let Some(Running {
            work: Work::SignIn { stop },
            ..
        }) = &self.row(keeper).running
        {
            stop.store(true, Ordering::Release);
        }
    }

    pub fn sync(&mut self, keeper: Keeper) -> Result<()> {
        self.load();
        self.row(keeper).start(Work::Sync, |client| {
            client.list(crate::workspace::now()).map(Answer::Listed)
        })
    }

    pub fn disconnect(&mut self, keeper: Keeper) -> Result<()> {
        self.load();
        self.cancel_sign_in(keeper);
        let row = self.row(keeper);
        ensure!(
            !matches!(
                row.running.as_ref().map(|run| &run.work),
                Some(Work::Save { .. } | Work::Remove { .. })
            ),
            BUSY
        );
        // An answer that is still on its way belongs to the old sign-in and is dropped.
        *row = Row::default();
        self.save()
    }

    fn ticket(&mut self) -> u64 {
        self.next_ticket += 1;
        self.next_ticket
    }

    /// Makes an event, or changes the one that `event` names. The person has reviewed the draft.
    pub fn write(
        &mut self,
        draft: Draft,
        event: Option<&str>,
        meeting: Option<u64>,
    ) -> Result<u64> {
        self.load();
        let keeper = draft.keeper;
        let seen = event
            .map(|id| {
                self.stored(keeper, id)
                    .cloned()
                    .context("Refresh the calendar before making changes.")
            })
            .transpose()?;
        ensure!(
            seen.as_ref().is_none_or(|seen| !seen.event.read_only),
            "Change this event in its original calendar."
        );
        let request = identifier()?;
        let ticket = self.ticket();
        self.row(keeper)
            .start(Work::Save { ticket, meeting }, move |client| {
                client
                    .save(&draft, seen.as_ref(), &request)
                    .map(|stored| Answer::Saved(Box::new(stored)))
            })?;
        Ok(ticket)
    }

    pub fn remove(&mut self, keeper: Keeper, event: &str, meeting: u64) -> Result<u64> {
        self.load();
        let seen = self
            .stored(keeper, event)
            .cloned()
            .context("Refresh the calendar before making changes.")?;
        ensure!(
            !seen.event.read_only,
            "Change this event in its original calendar."
        );
        let ticket = self.ticket();
        let work = Work::Remove {
            ticket,
            meeting,
            event: event.to_owned(),
        };
        self.row(keeper).start(work, move |client| {
            client.remove(&seen).map(|()| Answer::Removed)
        })?;
        Ok(ticket)
    }

    /// Looks at the connected calendars every ten minutes.
    pub fn tick(&mut self) {
        let now = Instant::now();
        if self.next_sync.is_some_and(|next| next > now) {
            return;
        }
        self.next_sync = Some(now + SYNC_EVERY);
        self.load();
        for keeper in Keeper::DIRECT {
            let row = self.row(keeper);
            if row.client.is_some() && row.running.is_none() {
                let _ = self.sync(keeper);
            }
        }
    }

    /// The requests that finished since the last look, saved here already.
    pub fn take(&mut self) -> Vec<Finished> {
        let mut finished = Vec::new();
        for keeper in Keeper::DIRECT {
            let row = self.row(keeper);
            let Some(running) = &row.running else {
                continue;
            };
            let (client, result) = match running.answer.try_recv() {
                Ok(answer) => answer,
                Err(TryRecvError::Empty) => continue,
                Err(TryRecvError::Disconnected) => (
                    None,
                    Err(anyhow!("The calendar request stopped. Try again.")),
                ),
            };
            let Some(Running { work, .. }) = row.running.take() else {
                continue;
            };
            match client {
                Some(client) => finished.extend(self.finish(keeper, client, work, result)),
                None => row.problem = result.err().map(|error| error.to_string()),
            }
        }
        finished
    }

    fn finish(
        &mut self,
        keeper: Keeper,
        client: Client,
        work: Work,
        result: Result<Answer>,
    ) -> Option<Finished> {
        let row = self.row(keeper);
        let mut changed = false;
        match (&mut row.saved, &work) {
            (None, Work::SignIn { .. }) => {
                let Ok(binding) = identifier() else {
                    row.problem = Some("Couldn’t save this calendar. Sign in again.".into());
                    return None;
                };
                row.saved = Some(Saved {
                    account: client.account.clone(),
                    binding,
                    synced_at: None,
                    events: Vec::new(),
                });
                changed = true;
            }
            (Some(saved), _) if saved.account != client.account => {
                // The provider gave a new refresh token. The old one may not work again.
                saved.account = client.account.clone();
                changed = true;
            }
            _ => {}
        }
        row.client = Some(client);
        let saved = row.saved.as_mut()?;
        let finished = match (work, result) {
            (_, Ok(Answer::Listed(page))) => {
                row.problem = None;
                saved.synced_at = Some(crate::workspace::now());
                saved.events = page.events;
                changed = true;
                Some(Finished::Listed {
                    keeper,
                    checked: page.complete.then_some((page.from, page.to)),
                })
            }
            (Work::Save { ticket, meeting }, Ok(Answer::Saved(stored))) => {
                saved
                    .events
                    .retain(|other| other.event.id != stored.event.id);
                saved.events.push((*stored).clone());
                changed = true;
                Some(Finished::Saved {
                    ticket,
                    meeting,
                    event: stored.event,
                })
            }
            (
                Work::Remove {
                    ticket,
                    meeting,
                    event,
                },
                Ok(Answer::Removed),
            ) => {
                saved.events.retain(|other| other.event.id != event);
                changed = true;
                Some(Finished::Removed { ticket, meeting })
            }
            (Work::Save { ticket, .. } | Work::Remove { ticket, .. }, result) => {
                let problem = result.err().map_or_else(
                    || "The calendar didn’t confirm the change.".into(),
                    |error| error.to_string(),
                );
                Some(Finished::Failed { ticket, problem })
            }
            (_, Err(error)) => {
                row.problem = Some(error.to_string());
                None
            }
            (_, Ok(_)) => None,
        };
        if changed && self.save().is_err() {
            self.row(keeper).problem =
                Some("Couldn’t save this calendar on this computer. Sign in again.".into());
        }
        finished
    }
}
