//! Geni sessions in the window: their list, the page of one, New session and
//! the review before a message goes out. The host keeps them and enforces the
//! rules. This shows what it says and sends what someone did.
use super::{
    Launcher,
    computers::Place,
    refresh::{Pending, Query},
};
use eframe::egui::Context;
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};
use togle_native_terminal::{
    pages::team::{
        self as shown,
        reading::{key_of, key_text, state_of},
    },
    view::{self, State},
};
use togle_session::{Reply, team as wire};

mod command;
mod elsewhere;
mod far;
mod forms;
mod page;
mod review;

/// How often the list of Geni sessions is read again.
const LIST: Duration = Duration::from_secs(2);
/// And the one that shows.
const OPEN: Duration = Duration::from_secs(1);
/// And the lists of paired computers.
const FAR: Duration = Duration::from_secs(5);
/// How long a note about what happened stays.
const NOTE: Duration = view::note_stays(false);
/// How soon an answer that still waits is looked for again.
const SOON: Duration = Duration::from_millis(250);

/// The computer and the session that turns belong to, the turns, and whether
/// there are more before them.
type Earlier = ((Option<String>, u64), Vec<wire::Turn>, bool);

#[derive(Default)]
pub(super) struct Leading {
    leads: Vec<wire::Lead>,
    /// This device may change them.
    writes: bool,
    listed: Option<Instant>,
    reads: Pending,
    /// The Geni sessions of paired computers, by computer.
    away: BTreeMap<String, Vec<wire::Lead>>,
    away_listed: Option<Instant>,
    /// Where those computers can start a session.
    places: BTreeMap<String, far::Places>,
    /// Requests that wait for their answer.
    waiting: Vec<Waiting>,
    /// The session whose page shows, its computer unless that is this one,
    /// and what the host last said about it.
    open: Option<u64>,
    at: Option<String>,
    shown: Option<Instant>,
    /// Its width while it stands in the place of Ask Geni.
    pub(super) dock: Option<f32>,
    view: Option<Box<wire::View>>,
    viewed: Option<Instant>,
    /// Turns that its page has not taken yet.
    earlier: Option<Earlier>,
    /// Where someone left each page.
    kept: BTreeMap<(Option<String>, u64), page::Kept>,
    form: Option<forms::Form>,
    /// New session on a paired computer, in the place of the form.
    elsewhere: Option<elsewhere::Elsewhere>,
    /// The agents that the form can link, when another computer said them.
    found: Option<Result<Vec<wire::Agent>, String>>,
    /// What became of the form that is being saved.
    saved: Option<Result<u64, String>>,
    review: Option<review::Review>,
    command: Option<command::Waiting>,
    /// The decisions about commands that the host has yet to take.
    decisions: Vec<command::Decision>,
    note: Option<(String, Instant)>,
}

/// What happens with an answer.
enum Then {
    List(String),
    Places(String),
    View(Option<String>, u64),
    Earlier(Option<String>, u64),
    /// Says these words when it went well.
    Change(&'static str),
    /// The page shows the new state until the computer says what counts.
    Paused {
        lead: (Option<String>, u64),
        paused: bool,
    },
    Question {
        lead: (Option<String>, u64),
        draft: String,
    },
    Found,
    Saved,
    Prepared(Box<review::Review>),
    Sent {
        ticket: String,
        count: usize,
        /// The words in the field below the chat that the messages came from.
        draft: Option<review::Draft>,
    },
    Quiet,
}

struct Waiting {
    call: far::Call,
    then: Then,
}

impl Leading {
    fn say(&mut self, words: impl Into<String>) {
        self.note = Some((words.into(), Instant::now()));
    }

    /// Something changed, so the host is asked again at once. What it was
    /// asked before can come back as it was.
    fn again(&mut self) {
        let old = |then: &Then| matches!(then, Then::View(..) | Then::List(_));
        self.waiting.retain(|one| !old(&one.then));
        self.listed = None;
        self.away_listed = None;
        self.viewed = None;
    }

    /// What the page of a session says while its question or its messages wait.
    fn says(&self, session: u64) -> Option<&'static str> {
        let at = self.at.as_deref();
        self.waiting.iter().find_map(|one| match &one.then {
            Then::Question { lead, .. } if lead.0.as_deref() == at && lead.1 == session => {
                Some("Reading the latest reports…")
            }
            Then::Prepared(page) if page.is_of(at, session) => Some("Preparing the messages…"),
            _ => None,
        })
    }

    /// The state that someone chose for a session, while it is on its way.
    fn pausing(&self, device: Option<&str>, session: u64) -> Option<bool> {
        self.waiting.iter().find_map(|one| match &one.then {
            Then::Paused { lead, paused } => {
                let same = lead.0.as_deref() == device && lead.1 == session;
                same.then_some(*paused)
            }
            _ => None,
        })
    }

    fn set_paused(&mut self, device: Option<&str>, session: u64, paused: bool) {
        let leads = match device {
            None => Some(&mut self.leads),
            Some(device) => self.away.get_mut(device),
        };
        for lead in leads.into_iter().flatten() {
            if lead.session == session {
                lead.paused = paused;
            }
        }
        if self.at.as_deref() == device
            && self.open == Some(session)
            && let Some(view) = &mut self.view
        {
            view.lead.paused = paused;
        }
    }

    fn waits_for(&self, test: impl Fn(&Then) -> bool) -> bool {
        self.waiting.iter().any(|one| test(&one.then))
    }

    /// Whether this very request is on its way. A second press sends nothing.
    fn repeats(&mut self, device: Option<&str>, request: &wire::Request) -> bool {
        let repeats = self.waiting.iter().any(|one| one.call.is(device, request));
        if repeats {
            self.say("Togle is still working on this.");
        }
        repeats
    }
}

/// The answer of a host, with a refusal as words for a person.
fn heard(reply: std::io::Result<Reply>) -> far::Said {
    match reply {
        Ok(Reply::GeniSessions(wire::Response::Refused { text })) => Err(text),
        Ok(Reply::GeniSessions(wire::Response::Denied)) => {
            Err("This device may not see the Geni sessions there.".into())
        }
        Ok(Reply::GeniSessions(response)) => Ok(response),
        Ok(Reply::Error(error)) => Err(error.to_string()),
        Ok(_) => Err("Togle gave an unknown answer. Update it and try again.".into()),
        Err(error) => Err(error.to_string()),
    }
}

/// The computer and the number of a Geni session. None is this computer.
fn lead_key(place: &Place) -> Option<(Option<String>, u64)> {
    match place {
        Place::Local(lead) => Some((None, *lead)),
        Place::Paired { device, key } => Some((Some(device.clone()), key.parse().ok()?)),
    }
}

fn place_of(key: &wire::Key) -> Place {
    match &key.host {
        Some(device) => Place::Paired {
            device: device.clone(),
            key: key.session.to_string(),
        },
        None => Place::Local(key.session),
    }
}

impl Launcher {
    /// Every Geni session, for the lists and the sidebar.
    pub(super) fn leads(&self) -> Vec<shown::Lead> {
        let here = self.here();
        let row = |lead: &wire::Lead, place: Place, computer: &str| {
            let device = match &place {
                Place::Local(_) => None,
                Place::Paired { device, .. } => Some(device.as_str()),
            };
            let paused = self.leading.pausing(device, lead.session);
            let paused = paused.unwrap_or(lead.paused);
            shown::Lead {
                place,
                name: lead.name.clone(),
                purpose: lead.purpose.clone(),
                members: lead.members.iter().map(place_of).collect(),
                paused,
                state: if paused {
                    State::Paused
                } else {
                    state_of(lead.status)
                },
                account: lead.account.clone(),
                maker: lead.provider.label().to_owned(),
                computer: computer.to_owned(),
            }
        };
        let own = self.leading.leads.iter();
        let mut all: Vec<_> = own
            .map(|lead| row(lead, Place::Local(lead.session), &here))
            .collect();
        for (device, leads) in &self.leading.away {
            let computer = self.paired_name(device);
            all.extend(leads.iter().map(|lead| {
                let place = Place::Paired {
                    device: device.clone(),
                    key: lead.session.to_string(),
                };
                row(lead, place, &computer)
            }));
        }
        all
    }

    fn paired_name(&self, device: &str) -> String {
        let computers = self.paired.computers().into_iter();
        let mut named = computers.filter(|one| one.host.device == device);
        named
            .next()
            .map_or_else(|| "Computer".to_owned(), |one| one.host.name.clone())
    }

    /// The paired computers that have Geni sessions and answer now.
    fn geni_computers(&self) -> Vec<String> {
        let computers = self.paired.computers().into_iter();
        computers
            .filter(|one| {
                one.report
                    .as_ref()
                    .is_some_and(|report| report.geni_sessions)
            })
            .map(|one| one.host.device.clone())
            .collect()
    }

    /// Sends a request. `then` takes the answer, now or later.
    fn tell(&mut self, ctx: &Context, device: Option<String>, request: wire::Request, then: Then) {
        // A page that shows something already reads on beside the frame.
        let first = match then {
            Then::View(..) => self.leading.view.is_none(),
            Then::Quiet => false,
            _ => true,
        };
        self.tell_first(ctx, device, request, then, first);
    }

    /// `first` gives a quick host the time to answer in this frame.
    fn tell_first(
        &mut self,
        ctx: &Context,
        device: Option<String>,
        request: wire::Request,
        then: Then,
        first: bool,
    ) {
        match far::send(&mut self.client, device.as_deref(), request, first) {
            far::Sent::Now(said) => self.answered(ctx, then, said),
            far::Sent::Later(call) => self.leading.waiting.push(Waiting { call, then }),
        }
    }

    fn answered(&mut self, ctx: &Context, then: Then, said: far::Said) {
        ctx.request_repaint();
        match then {
            Then::List(device) => {
                // A computer that does not answer keeps what it listed.
                if let Ok(wire::Response::Leads { leads, .. }) = said {
                    self.leading.away.insert(device, leads);
                }
            }
            Then::Places(device) => {
                if let Ok(wire::Response::Places {
                    computer,
                    folders,
                    shared,
                    profiles,
                }) = said
                {
                    let places = far::Places {
                        computer,
                        shared,
                        folders,
                        profiles,
                    };
                    self.leading.places.insert(device, places);
                }
            }
            Then::View(device, lead) => {
                if self.leading.at == device && self.leading.open == Some(lead) {
                    let view = match said {
                        Ok(wire::Response::Open { view }) => Some(view),
                        _ => None,
                    };
                    if let (Some(last), Some(view)) = (&self.leading.view, &view)
                        && let Some(kept) = self.leading.kept.get_mut(&(device, lead))
                    {
                        kept.before.follow(last, view);
                    }
                    self.leading.view = view;
                }
            }
            Then::Earlier(device, lead) => match said {
                Ok(wire::Response::Earlier { turns, more }) => {
                    self.leading.earlier = Some(((device, lead), turns, more));
                }
                Ok(_) => {}
                Err(error) => self.leading.say(error),
            },
            Then::Change(words) => {
                match said {
                    Ok(_) if words.is_empty() => {}
                    Ok(_) => self.leading.say(words),
                    Err(error) => self.leading.say(error),
                }
                self.leading.again();
            }
            Then::Paused {
                lead: (device, session),
                paused,
            } => {
                match said {
                    Ok(_) => self.leading.set_paused(device.as_deref(), session, paused),
                    Err(error) => self.leading.say(error),
                }
                self.leading.again();
            }
            Then::Question { lead, draft } => {
                if let Err(error) = said {
                    self.leading.say(error);
                    if let Some(kept) = self.leading.kept.get_mut(&lead) {
                        kept.restore(draft);
                    }
                }
                self.leading.again();
            }
            Then::Found => {
                self.leading.found = match said {
                    Ok(wire::Response::Choices { agents, .. }) => Some(Ok(agents)),
                    Ok(_) => None,
                    Err(error) => Some(Err(error)),
                };
            }
            Then::Saved => {
                self.leading.saved = Some(match said {
                    Ok(wire::Response::Saved { lead }) => Ok(lead),
                    Ok(_) => Err("Togle gave an unknown answer. Update it and try again.".into()),
                    Err(error) => Err(error),
                });
            }
            Then::Prepared(page) => self.prepared_review(*page, said),
            Then::Sent {
                ticket,
                count,
                draft,
            } => self.sent_review(&ticket, count, draft, said),
            Then::Quiet => {}
        }
    }

    /// Takes the answers that arrived.
    fn follow_waiting(&mut self, ctx: &Context) {
        let mut waiting = std::mem::take(&mut self.leading.waiting);
        let mut arrived = Vec::new();
        waiting.retain_mut(|one| match one.call.poll(&mut self.client) {
            Some(said) => {
                let then = std::mem::replace(&mut one.then, Then::Quiet);
                arrived.push((then, said));
                false
            }
            None => true,
        });
        self.leading.waiting = waiting;
        for (then, said) in arrived {
            self.answered(ctx, then, said);
        }
        // The form closed in the meantime. What it saved counts all the same.
        let saves = self.leading.form.as_ref().is_some_and(forms::Form::saves);
        if !saves && let Some(saved) = self.leading.saved.take() {
            match saved {
                Ok(_) => self.leading.say("Geni session saved"),
                Err(error) => self.leading.say(error),
            }
            self.leading.again();
            self.list_again();
        }
        if !self.leading.waiting.is_empty() {
            ctx.request_repaint_after(SOON);
        }
    }

    /// Reads the lists of the paired computers again when they are due.
    fn follow_away(&mut self, ctx: &Context) {
        let due = self
            .leading
            .away_listed
            .is_none_or(|at| at.elapsed() >= FAR);
        if !due {
            return;
        }
        self.leading.away_listed = Some(Instant::now());
        let computers = self.geni_computers();
        let known = self.paired.computers();
        let paired: Vec<_> = known.iter().map(|one| one.host.device.clone()).collect();
        drop(known);
        self.leading
            .away
            .retain(|device, _| paired.contains(device));
        self.leading
            .places
            .retain(|device, _| paired.contains(device));
        for device in computers {
            let same = |then: &Then| matches!(then, Then::List(other) if *other == device);
            if !self.leading.waits_for(same) {
                let then = Then::List(device.clone());
                self.tell(ctx, Some(device), wire::Request::List, then);
            }
        }
        if self.leading.form.is_some() || self.leading.elsewhere.is_some() {
            self.read_missing_places(ctx);
        }
    }

    /// Reads the list and the page in view again when they are due.
    fn follow_leads(&mut self, ctx: &Context) {
        self.follow_waiting(ctx);
        if !self.client.supports_geni_sessions() {
            return;
        }
        let leading = &mut self.leading;
        let listed = leading.reads.renew(
            ctx,
            &mut self.client,
            &mut leading.listed,
            LIST,
            Query::Leads,
        );
        if let Some(Ok(wire::Response::Leads { leads, writes, .. })) = listed.map(heard) {
            if leading.leads != leads {
                ctx.request_repaint();
            }
            leading.leads = leads;
            leading.writes = writes;
        }
        self.follow_away(ctx);
        let due = |last: Option<Instant>, every| last.is_none_or(|at| at.elapsed() >= every);
        let on_screen = self.leading.shown.is_some_and(|at| at.elapsed() < LIST);
        if let Some(lead) = self.leading.open
            && on_screen
            && due(self.leading.viewed, OPEN)
        {
            self.read_view(ctx, lead);
        }
        let known = !self.leading.leads.is_empty() || !self.leading.away.is_empty();
        if known || self.leading.form.is_some() {
            ctx.request_repaint_after(if on_screen { OPEN } else { LIST });
        }
    }

    fn read_view(&mut self, ctx: &Context, lead: u64) {
        let same = |then: &Then| matches!(then, Then::View(_, other) if *other == lead);
        if self.leading.waits_for(same) {
            return;
        }
        self.leading.viewed = Some(Instant::now());
        let device = self.leading.at.clone();
        let then = Then::View(device.clone(), lead);
        self.tell(ctx, device, wire::Request::Open { lead }, then);
    }

    fn read_earlier(&mut self, ctx: &Context, lead: u64, before: String) {
        let same = |then: &Then| matches!(then, Then::Earlier(_, other) if *other == lead);
        if self.leading.waits_for(same) {
            return;
        }
        let device = self.leading.at.clone();
        let then = Then::Earlier(device.clone(), lead);
        self.tell(ctx, device, wire::Request::Earlier { lead, before }, then);
    }

    /// Opens a Geni session over the page in view.
    pub(super) fn open_lead(&mut self, ctx: &Context, place: Place) {
        self.lay_over(ctx, place);
    }

    /// Shows a Geni session: its chat or its terminal. `back` leads away from
    /// one that lies over another page.
    pub(super) fn show_lead(&mut self, ctx: &Context, place: &Place, back: Option<&str>) {
        let (device, lead) = match place {
            Place::Local(lead) => (None, *lead),
            Place::Paired { device, key } => {
                let listed = key.parse().ok().filter(|lead| {
                    let leads = self.leading.away.get(device).into_iter().flatten();
                    let open = self.leading.open == Some(*lead)
                        && self.leading.at.as_ref() == Some(device);
                    open || leads.into_iter().any(|one| one.session == *lead)
                });
                match listed {
                    Some(lead) => (Some(device.clone()), lead),
                    None if self.leading.dock.is_none() => return self.show_agent(ctx),
                    None => return self.show_no_session(ctx),
                }
            }
        };
        if self.leading.open != Some(lead) || self.leading.at != device {
            self.leading.open = Some(lead);
            self.leading.at = device;
            self.leading.view = None;
            self.leading.viewed = None;
        }
        self.leading.shown = Some(Instant::now());
        if self.leading.view.is_none() && self.leading.viewed.is_none() {
            self.read_view(ctx, lead);
        }
        self.show_session_page(ctx, lead, back);
    }

    /// Whether the session over a page shows its chat.
    pub(super) fn reads_chat(&self, place: &Place) -> bool {
        lead_key(place).is_some_and(|key| {
            let kept = self.leading.kept.get(&key);
            kept.is_none_or(|kept| kept.member.is_none() && !kept.terminal)
        })
    }

    /// The Geni session that Sessions had itself, while the terminal of a
    /// linked one is in its place.
    pub(super) fn leads_member(&self) -> Option<Place> {
        let place = self.over()?;
        let kept = self.leading.kept.get(&lead_key(place)?)?;
        (kept.from_page && kept.member.is_some()).then(|| place.clone())
    }

    /// Returns whether there was one.
    pub(super) fn leave_linked(&mut self, ctx: &Context) -> bool {
        let Some(lead) = self.leading.open else {
            return false;
        };
        let on_screen = self.leading.shown.is_some_and(|at| at.elapsed() < LIST);
        if !on_screen {
            return false;
        }
        let key = (self.leading.at.clone(), lead);
        let kept = self.leading.kept.entry(key).or_default();
        if kept.member.take().is_none() {
            return std::mem::take(&mut kept.list);
        }
        if std::mem::take(&mut kept.from_page) {
            self.error = self.front_lead(ctx, lead).err();
        }
        true
    }

    /// The dialogs of Geni sessions and the note about what happened.
    pub(super) fn show_leading(&mut self, ctx: &Context) {
        self.follow_leads(ctx);
        // One can open the other, which has the same place on the screen and
        // so comes with the next frame.
        if self.leading.elsewhere.is_some() {
            self.show_elsewhere(ctx);
        } else {
            self.show_form(ctx);
        }
        self.show_review(ctx);
        self.show_command(ctx);
        // The same for the agent of a paired computer.
        if let Some(words) = self.paired.show_review(ctx, &mut self.client) {
            self.leading.say(words);
        }
        let Some((words, at)) = &self.leading.note else {
            return;
        };
        let left = NOTE.saturating_sub(at.elapsed());
        if left.is_zero() {
            self.leading.note = None;
            return;
        }
        ctx.request_repaint_after(left);
        let seen = view::toast(ctx, view::narrow(ctx), words, None, ());
        if !seen.actions.is_empty() {
            self.leading.note = None;
        }
    }
}
