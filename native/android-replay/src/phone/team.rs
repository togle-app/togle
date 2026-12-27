//! Geni sessions on a phone. The computer of Ask Geni keeps them. This phone
//! reads and changes them with the permission that Ask Geni has there.
mod choice;
mod form;
mod review;
#[cfg(test)]
mod tests;

use super::{
    focus::Focus, live_terminal::permission, navigation::Tab, session_bar::OverGeni,
    task_feeds::Led, task_list::Review,
};
use eframe::egui::{self, Id, Ui};
use std::{
    collections::{BTreeMap, VecDeque},
    time::{Duration, Instant},
};
use togle_native_terminal::{
    pages::{
        session::{Press, Waits},
        team::{
            self as shown, TeamAction,
            reading::{self, CHOOSE_AGAIN, EVERYONE, allowed, asks_for_work, closed, selected},
        },
    },
    theme::palette,
    ui::take_back,
    view,
};
use togle_session::{
    DeviceGeniRequest as Call, DeviceGeniResult as Answer, DeviceGeniScope, team as wire,
};

/// How often the phone reads the list, the open session, and whether agents on
/// other computers started.
const LIST: Duration = Duration::from_secs(10);
const OPEN: Duration = Duration::from_secs(3);
const WAITS: Duration = Duration::from_millis(700);

const UNCONFIRMED: &str = "Could not confirm that. Check the computer before you try again.";
const WORKING: &str = "Togle is still working on this.";
const UNSENT: &str = "The change was not sent. Check the connection and try again.";
const UNPREPARED: &str = "Could not prepare the review. Try again.";
const UNAVAILABLE: &str = "The Geni session is unavailable.";

/// What the phone opens for this page.
#[derive(Debug, PartialEq)]
pub(super) enum Go {
    /// The terminal of a session, by its computer and its ID.
    Terminal(String, u64),
    /// The same one with the whole screen.
    Focus(String, u64),
    /// Its chat, where the card of a command that waits is.
    Chat(String, u64),
    /// The sheet for an agent on this computer.
    NewSession(String),
    /// Ask Geni.
    Geni,
    /// The task that the session was opened from.
    Task(Review),
}

#[derive(Default)]
pub(super) struct Team {
    /// The computer that answers.
    host: Option<String>,
    /// The grant of this phone there, while that computer has Geni sessions.
    scope: Option<DeviceGeniScope>,
    leads: Vec<wire::Lead>,
    /// This phone may change them.
    writes: bool,
    looked: Option<Instant>,
    listed: Option<Instant>,
    /// What someone asked for, in their order. Nothing here goes out twice.
    wanted: VecDeque<wire::Request>,
    /// The request that runs now.
    pub(super) flight: Option<Flight>,
    session: Option<Session>,
    /// By the computer and the Geni session. It stays when the page closes.
    kept: BTreeMap<(String, u64), Kept>,
    form: Option<form::Form>,
    /// Someone chooses one of the Geni sessions that lead the agent of a task.
    choice: Option<choice::Choice>,
    /// The list of Geni sessions covers Ask Geni.
    shelf: Option<choice::Shelf>,
    /// What came of the last press, and whether it is a problem.
    notice: Option<(String, bool)>,
}

impl super::Phone {
    /// Keeps up with the Geni sessions of the Ask Geni computer while the list
    /// of sessions or one of them shows.
    pub(super) fn follow_geni_sessions(&mut self) {
        // The computer of Ask Geni, or the only one there is.
        let desktop = self.geni.computer();
        let desktop = desktop.or_else(|| self.agents.only_computer());
        self.team.follow(desktop);
        self.task_feeds.set_geni(desktop);
        self.agents.tag(self.team.tagged());
        self.task_feeds.set_led(self.team.led());
        if self.pending.is_some() {
            return;
        }
        // Nothing runs, so nothing of this page does either.
        self.team.failed();
        // A task says whether a Geni session leads its agent, so Tasks and
        // its pages read the list as well.
        let tasks = self.project == Some(super::ProjectPage::Tasks) && !self.team.shown();
        let list = self.project.is_none() && !self.contact.is_open();
        let listed = (list || tasks)
            && !self.geni.open
            && self.new_session.is_none()
            && !self.terminal_visible;
        let browsing = self.geni.open && self.team.shelf.is_some();
        if (listed || browsing)
            && let Some((host, call)) = self.team.next()
        {
            self.run_quietly(super::Operation::Geni(host, call));
        }
    }

    /// A Geni session or its form is in the place of the list of sessions.
    pub(super) fn shows_geni_session(&self) -> bool {
        self.project.is_none()
            && self.team.shown()
            && self.new_session.is_none()
            && !self.contact.is_open()
    }

    pub(super) fn show_geni_session(&mut self, ui: &mut Ui) {
        ui.ctx().request_repaint_after(WAITS);
        // The list has the requests that wait, for a phone that may decide them.
        let row = self.team.on_page().and_then(|(host, lead)| {
            let lead = lead.to_string();
            self.agents.session(host, &lead)
        });
        let waits = row.and_then(permission);
        let go = self.team.show(ui, waits);
        if let Some(Go::Focus(device, session)) = &go {
            self.focus = Some(Focus::after_chat(device.clone(), *session));
        }
        match go {
            Some(Go::Terminal(device, session) | Go::Focus(device, session)) => {
                if let Some(device) = self.agents.open_master(device, session, true) {
                    self.refresh_agent_report(device);
                }
            }
            Some(Go::Chat(device, session)) => {
                if let Some(device) = self.agents.open_master(device, session, false) {
                    self.refresh_agent_report(device);
                }
            }
            Some(Go::Task(task)) => self.open_task(ui.ctx(), task),
            Some(Go::Geni) => self.select_tab(ui.ctx(), Tab::Geni),
            Some(Go::NewSession(host)) => self.start_session(host),
            None => {}
        }
        // A terminal that was asked for opens once its computer says so.
        if ui.is_enabled() {
            self.open_chosen(ui.ctx());
        }
    }
}

/// What the phone asked the computer and waits for.
#[derive(Clone)]
pub(super) enum Flight {
    Status,
    Team(wire::Request),
}

/// The Geni session on the page.
#[derive(Default)]
struct Session {
    lead: u64,
    /// The task that it was opened from. The way back leads there.
    task: Option<Review>,
    view: Option<Box<wire::View>>,
    before: reading::Before,
    read: Option<Instant>,
    /// Why this phone can't see it.
    gone: Option<String>,
    list: bool,
    inspect: Option<String>,
    origin: bool,
}

/// What someone wrote for a Geni session and no computer confirmed yet.
#[derive(Default)]
struct Kept {
    draft: String,
    /// The one agent that the words are for.
    scope: Option<wire::Key>,
    review: Option<review::Review>,
}

impl Kept {
    /// The computer has these words. Newer ones stay in the field.
    fn sent(&mut self, words: &str) {
        if self.draft.trim() == words {
            self.draft.clear();
        }
    }
}

impl Session {
    /// What its way back leads to.
    fn place(&self) -> &'static str {
        match self.task {
            Some(_) => "task",
            None => "list",
        }
    }
}

fn due(at: Option<Instant>, after: Duration) -> bool {
    at.is_none_or(|at| at.elapsed() >= after)
}

impl Team {
    /// Follows the computer of Ask Geni. Nothing that another one said stays.
    /// What someone wrote for its sessions waits until it answers here again.
    pub(super) fn follow(&mut self, host: Option<&str>) {
        if self.host.as_deref() != host {
            let mut kept = std::mem::take(&mut self.kept);
            for one in kept.values_mut() {
                if let Some(page) = &mut one.review {
                    page.lost(UNCONFIRMED);
                }
                one.review.take_if(|page| page.ticket.is_empty());
            }
            *self = Self {
                host: host.map(str::to_owned),
                kept,
                ..Self::default()
            };
        }
    }

    fn kept(&mut self, lead: u64) -> &mut Kept {
        let host = self.host.clone().unwrap_or_default();
        self.kept.entry((host, lead)).or_default()
    }

    /// A Geni session or its form is on the page.
    pub(super) fn shown(&self) -> bool {
        self.session.is_some() || self.form.is_some()
    }

    /// Whether this phone can start a Geni session on this computer.
    pub(super) fn starts_on(&self, host: Option<&str>) -> bool {
        self.scope.is_some() && self.writes && host.is_some() && self.host.as_deref() == host
    }

    /// The sessions that carry the Geni tag, by computer and session.
    pub(super) fn tagged(&self) -> impl Iterator<Item = (&str, u64)> {
        let host = self.host.as_deref();
        let leads = self.leads.iter();
        leads.filter_map(move |lead| Some((host?, lead.session)))
    }

    /// The Geni sessions and every agent that one of them leads.
    pub(super) fn led(&self) -> Vec<Led> {
        let Some(host) = self.host.as_deref() else {
            return Vec::new();
        };
        let of = |at: &str, session: u64, lead: u64, own: bool| Led {
            device: at.to_owned(),
            agent: session.to_string(),
            lead,
            own,
        };
        let own = self.leads.iter();
        let own = own.map(|lead| of(host, lead.session, lead.session, true));
        let members = self.leads.iter().flat_map(|lead| {
            let members = lead.members.iter();
            members.map(move |member| {
                let at = member.host.as_deref().unwrap_or(host);
                of(at, member.session, lead.session, false)
            })
        });
        own.chain(members).collect()
    }

    pub(super) fn open(&mut self, lead: u64) {
        self.notice = None;
        self.form = None;
        self.session = Some(Session {
            lead,
            ..Session::default()
        });
    }

    /// Opens the form of a new Geni session.
    pub(super) fn start(&mut self) {
        self.notice = None;
        self.session = None;
        self.form = Some(form::Form::new());
        self.fill_form();
    }

    /// Asks the computer for what the form shows.
    fn fill_form(&mut self) {
        let asks = self.form.as_ref().map(form::Form::asks);
        for request in asks.into_iter().flatten() {
            self.want(request);
        }
    }

    fn want(&mut self, request: wire::Request) {
        let runs = matches!(&self.flight, Some(Flight::Team(running)) if *running == request);
        let again = runs || self.wanted.contains(&request);
        if request.writes() {
            self.notice = again.then(|| (WORKING.to_owned(), false));
        }
        if !again {
            self.wanted.push_back(request);
        }
    }

    /// The next request that the page needs now.
    pub(super) fn next(&mut self) -> Option<(String, Call)> {
        if self.flight.is_some() {
            return None;
        }
        let host = self.host.clone()?;
        let call = match self.scope.clone() {
            None => {
                if !due(self.looked, LIST) {
                    return None;
                }
                self.looked = Some(Instant::now());
                self.flight = Some(Flight::Status);
                Call::Status
            }
            Some(scope) => {
                let request = self.next_request()?;
                self.flight = Some(Flight::Team(request.clone()));
                Call::Team { scope, request }
            }
        };
        Some((host, call))
    }

    fn next_request(&mut self) -> Option<wire::Request> {
        if let Some(asked) = self.wanted.pop_front() {
            return Some(asked);
        }
        if let Some(ticket) = self.form.as_mut().and_then(|form| form.ask_again(WAITS)) {
            return Some(wire::Request::Finish { ticket });
        }
        if let Some(session) = &mut self.session
            && due(session.read, OPEN)
        {
            session.read = Some(Instant::now());
            return Some(wire::Request::Open { lead: session.lead });
        }
        if due(self.listed, LIST) {
            self.listed = Some(Instant::now());
            return Some(wire::Request::List);
        }
        None
    }

    /// The running request is one of this page. Its answer comes here.
    pub(super) fn flies(&self) -> bool {
        self.flight.is_some()
    }

    /// The computer did not answer. A change is never sent again by itself.
    pub(super) fn failed(&mut self) {
        if let Some(Flight::Team(request)) = self.flight.take() {
            self.lost(&request, UNCONFIRMED);
        }
    }

    /// Nobody said what came of this. What someone wrote for it stays, and
    /// `words` say what to do about a change.
    fn lost(&mut self, request: &wire::Request, words: &str) {
        use wire::Request as Asked;
        match request {
            Asked::Prepare { .. } => return self.unprepared(request, UNPREPARED.to_owned()),
            // The form asks again what became of it.
            Asked::Finish { .. } => return,
            request if !request.writes() => return,
            Asked::Create { .. } | Asked::Save { .. } => {
                if let Some(form) = &mut self.form {
                    form.answered_with(None);
                }
            }
            Asked::Send { ticket, .. } => {
                let kept = self.kept.values_mut();
                let page = kept
                    .filter_map(|one| one.review.as_mut())
                    .find(|page| page.ticket == *ticket);
                if let Some(page) = page {
                    page.lost(words);
                    // The open page says it itself.
                    if self
                        .session
                        .as_ref()
                        .is_some_and(|one| one.lead == page.lead)
                    {
                        return;
                    }
                }
            }
            _ => {}
        }
        self.notice = Some((words.to_owned(), true));
        if let Some(session) = &mut self.session {
            session.read = None;
        }
    }

    /// There is no new proposal. A review that is open keeps its messages.
    fn unprepared(&mut self, request: &wire::Request, words: String) {
        let held = self.kept.values_mut().find(|one| {
            let page = one.review.as_ref();
            page.is_some_and(|page| page.prepare() == *request)
        });
        // Someone may have asked for another review since then.
        let Some(held) = held else {
            return;
        };
        match held.review.as_mut().filter(|page| !page.ticket.is_empty()) {
            Some(page) => page.refused(words),
            None => {
                held.review = None;
                self.notice = Some((words, true));
            }
        }
    }

    pub(super) fn received(&mut self, answer: Answer) {
        let Some(flight) = self.flight.take() else {
            return;
        };
        match (flight, answer) {
            (
                Flight::Status,
                Answer::Ready {
                    scope, team: true, ..
                },
            ) => {
                self.scope = Some(scope);
                // What the form asked may have gone with the last connection.
                self.fill_form();
            }
            (Flight::Team(request), Answer::Team { data }) => self.answered(request, *data),
            // It has no Geni sessions for this phone now. What someone wrote
            // stays, because a new connection can have them again.
            (flight, _) => {
                self.scope = None;
                self.leads.clear();
                self.listed = None;
                if let Some(session) = &mut self.session {
                    session.view = None;
                    session.gone = Some(UNAVAILABLE.to_owned());
                }
                for request in std::mem::take(&mut self.wanted) {
                    self.lost(&request, UNSENT);
                }
                if let Flight::Team(request) = flight {
                    self.lost(&request, UNCONFIRMED);
                }
            }
        }
    }

    fn answered(&mut self, request: wire::Request, response: wire::Response) {
        use wire::{Request as Asked, Response as Said};
        if !response.valid() {
            return self.lost(&request, UNCONFIRMED);
        }
        let wrote = request.writes();
        match (request, response) {
            (Asked::List, Said::Leads { leads, writes, .. }) => {
                self.leads = leads;
                self.writes = writes;
            }
            (Asked::Open { lead }, said) => {
                let Some(session) = self.session.as_mut().filter(|one| one.lead == lead) else {
                    return;
                };
                match said {
                    Said::Open { view } => {
                        if let Some(last) = &session.view {
                            session.before.follow(last, &view);
                        }
                        session.view = Some(view);
                        session.gone = None;
                    }
                    Said::Refused { text } => {
                        session.view = None;
                        session.gone = Some(text);
                    }
                    _ => {
                        session.view = None;
                        session.gone = Some(UNAVAILABLE.to_owned());
                    }
                }
            }
            (Asked::Earlier { lead, .. }, Said::Earlier { turns, more }) => {
                if let Some(session) = self.session.as_mut().filter(|one| one.lead == lead) {
                    session.before.receive(turns, more);
                }
            }
            (Asked::Places, said @ Said::Places { .. }) => {
                let account = self.form.as_mut().and_then(|form| form.places(said));
                if let Some(account) = account {
                    self.want(account);
                }
            }
            (Asked::Choices { lead, .. }, Said::Choices { agents, .. }) => {
                if let Some(form) = &mut self.form {
                    form.choices(lead, agents);
                }
            }
            (Asked::Create { .. } | Asked::Save { .. } | Asked::Finish { .. }, said) => {
                self.saved(said);
            }
            (request @ Asked::Prepare { .. }, said) => match said {
                Said::Review { review } => {
                    let kept = self.kept.values_mut();
                    let page = kept
                        .filter_map(|one| one.review.as_mut())
                        .find(|page| page.prepare() == request);
                    if let Some(page) = page {
                        page.take(*review);
                    }
                }
                Said::Refused { text } => self.unprepared(&request, text),
                _ => self.unprepared(&request, UNPREPARED.to_owned()),
            },
            (Asked::Send { ticket, messages }, said) => {
                let held = self.kept.values_mut().find(|one| {
                    let page = one.review.as_ref();
                    page.is_some_and(|page| page.ticket == ticket)
                });
                match said {
                    Said::Sent { waits, open, .. } => {
                        if let Some(held) = held {
                            let page = held.review.take();
                            if let Some(words) = page.and_then(|page| page.drafted()) {
                                held.sent(&words);
                            }
                        }
                        let words = wire::sent_words(waits, open, messages.len());
                        self.notice = Some((words, false));
                    }
                    Said::Refused { text } => match held.and_then(|one| one.review.as_mut()) {
                        Some(page) => page.refused(text),
                        None => self.notice = Some((text, true)),
                    },
                    _ => self.lost(&Asked::Send { ticket, messages }, UNCONFIRMED),
                }
            }
            // Done says that the session has the question. Its answer arrives
            // in the chat.
            (Asked::Ask { lead, text, .. }, Said::Done) => self.kept(lead).sent(&text),
            (_, Said::Refused { text }) => self.notice = Some((text, true)),
            (Asked::Return { .. }, Said::Done) => {
                self.notice = Some(("Returned to a regular agent".to_owned(), false));
            }
            _ => {}
        }
        // What changed shows at once.
        if wrote {
            self.listed = None;
            if let Some(session) = &mut self.session {
                session.read = None;
            }
        }
    }

    /// What became of a form that went out.
    fn saved(&mut self, said: wire::Response) {
        let Some(form) = &mut self.form else {
            return;
        };
        match said {
            wire::Response::Saved { lead } => {
                let words = form.done();
                self.listed = None;
                let same = self.session.as_ref().is_some_and(|one| one.lead == lead);
                if same {
                    self.form = None;
                    if let Some(session) = &mut self.session {
                        session.read = None;
                    }
                } else {
                    self.open(lead);
                }
                self.notice = Some((words.to_owned(), false));
            }
            wire::Response::Waits { ticket } => form.ticket = Some(ticket),
            wire::Response::Refused { text } => form.answered_with(Some(text)),
            _ => form.answered_with(None),
        }
    }

    /// The session on the page, by computer and session.
    fn on_page(&self) -> Option<(&str, u64)> {
        Some((self.host.as_deref()?, self.session.as_ref()?.lead))
    }

    /// The Geni session on the page, if this is its own session or one that
    /// it leads.
    pub(super) fn over(&self, device: &str, session: &str) -> Option<OverGeni> {
        let (host, lead) = self.on_page()?;
        let page = self.session.as_ref()?;
        let view = page.view.as_deref()?;
        let is = |at: &str, key: u64| at == device && key.to_string() == session;
        let own = is(host, lead);
        let member = view.members.iter().any(|member| {
            let key = &member.agent.key;
            is(key.host.as_deref().unwrap_or(host), key.session)
        });
        (own || member).then(|| OverGeni {
            name: view.lead.name.clone(),
            back: page.place(),
            linked: own.then_some(view.members.len()),
        })
    }

    /// Someone left the terminal over this page with a button of its header.
    pub(super) fn after_terminal(&mut self, press: Press) -> Option<Go> {
        let session = self.session.as_mut()?;
        match press {
            Press::Linked => session.list = true,
            Press::Manage => {
                let view = session.view.clone()?;
                return self.pressed(&view, TeamAction::Manage);
            }
            Press::Back | Press::Close => return self.session.take()?.task.map(Go::Task),
            _ => {}
        }
        None
    }

    /// Draws the open session or its form. `waits` is what its agent asks and
    /// this phone may decide. Returns what the phone opens.
    pub(super) fn show(&mut self, ui: &mut Ui, waits: Option<Waits>) -> Option<Go> {
        // A form lies over the page and takes the Back of the system first.
        let form = self.show_form(ui.ctx());
        let task = self.session.as_ref().and_then(|one| one.task.clone());
        let session = self.show_session(ui, waits);
        // Its way back closed it.
        let closed = self.session.is_none().then_some(task).flatten();
        form.or(session).or(closed.map(Go::Task))
    }

    /// Says at the bottom of the screen what came of the last press. A problem
    /// stays until someone presses.
    pub(super) fn show_notice(&mut self, ctx: &egui::Context) {
        let Some((words, problem)) = &self.notice else {
            return;
        };
        let seen = if *problem {
            view::toast(ctx, true, words, None, ())
        } else {
            view::passing(ctx, true, words, None, || ())
        };
        if !seen.actions.is_empty() {
            self.notice = None;
        }
    }

    fn show_form(&mut self, ctx: &egui::Context) -> Option<Go> {
        let form = self.form.as_mut()?;
        let session = self.session.as_ref();
        let view = session.and_then(|one| one.view.as_deref());
        match form.show(ctx, view, self.writes) {
            form::Done::Stays => {}
            form::Done::Closed => self.form = None,
            form::Done::Other => {
                self.form = None;
                return self.host.clone().map(Go::NewSession);
            }
            form::Done::Ask(request) => self.want(request),
            form::Done::Return(request) => {
                self.want(request);
                self.form = None;
                self.session = None;
            }
        }
        None
    }

    fn show_session(&mut self, ui: &mut Ui, waits: Option<Waits>) -> Option<Go> {
        let session = self.session.as_mut()?;
        let host = self.host.clone().unwrap_or_default();
        let kept = self.kept.entry((host, session.lead)).or_default();
        let ctx = ui.ctx().clone();
        let p = palette(&ctx.style().visuals);
        let rect = ui.available_rect_before_wrap();
        let review = kept.review.as_ref();
        let covered = session.view.is_some() && review.is_some_and(review::Review::shows);
        let back = self.form.is_none() && !covered && take_back(&ctx);
        let place = session.place();
        let Some(view) = session.view.clone() else {
            let words = session.gone.clone();
            let words = words.unwrap_or_else(|| "Waiting for its computer.".to_owned());
            let leave = view::btn(p, view::Look::Soft, format!("Back to {place}")).on(());
            let page = view::col()
                .gap(10.)
                .pad(24.)
                .fill(p.paper)
                .kids([view::h2(p, "Geni session")])
                .kid(view::para(words))
                .kid(view::flex().kid(leave));
            let seen = view::show(ui, rect, page);
            if back || !seen.actions.is_empty() {
                self.session = None;
            }
            return None;
        };
        let left = reading::Left {
            list: session.list,
            inspect: session.inspect.as_deref(),
            origin: session.origin,
        };
        let mut chat = reading::chat(&view, &left, &|_| false);
        session.before.show(&view, &mut chat);
        let account = view.lead.account.as_deref();
        let bar = shown::Bar {
            way: Some(shown::Way::Back(place.to_owned())),
            name: view.lead.name.clone(),
            view: shown::View::Chat,
            linked: view.members.len(),
            open: session.list,
            task: shown::Task::None(false),
            focus: Some(false),
            closes: false,
            home: Some(shown::Home {
                server: false,
                computer: view.computer.clone(),
                account: account.unwrap_or(view.lead.provider.label()).to_owned(),
                state: reading::state_of(view.lead.status),
                phone: true,
            }),
        };
        let chosen = selected(&view, &kept.scope);
        let asks = allowed(&view) && !chosen.is_empty();
        let messages = view.writes && chosen.iter().any(|one| closed(&view, one).is_none());
        let to = match &kept.scope {
            Some(_) => chosen.first().map(|one| one.agent.title.clone()),
            None => Some(EVERYONE.to_owned()),
        }
        .unwrap_or_else(|| CHOOSE_AGAIN.to_owned());
        let id = Id::new(("team-composer", view.lead.session));
        let composer = shown::Composer {
            id,
            focused: ctx.memory(|memory| memory.has_focus(id)),
            asks,
            messages,
            work: asks_for_work(&kept.draft),
            to,
            one: kept.scope.is_some(),
            alone: view.members.is_empty(),
            text: &mut kept.draft,
        };
        let room = shown::Room::new(&ctx, rect.width());
        let body = shown::Body::Chat(Box::new(chat), composer);
        let mut seen = view::show(
            ui,
            rect,
            shown::session(p, shown::Session { bar, waits, body }, room),
        );
        let names: Vec<_> = std::iter::once(EVERYONE.to_owned())
            .chain(
                view.members
                    .iter()
                    .map(|one| format!("{} · {}", one.agent.title, one.agent.computer)),
            )
            .collect();
        let at = match &kept.scope {
            Some(key) => view
                .members
                .iter()
                .position(|one| one.agent.key == *key)
                .map(|at| at + 1),
            None => Some(0),
        };
        if let Some(index) = view::pick(seen.answer(shown::TO), &names, at) {
            let member = index
                .checked_sub(1)
                .and_then(|index| view.members.get(index));
            kept.scope = member.map(|one| one.agent.key.clone());
        }
        if back {
            seen.actions.push(TeamAction::Back);
        }
        let mut go = None;
        for action in seen.actions {
            ctx.request_repaint();
            go = self.pressed(&view, action).or(go);
        }
        self.show_review(&ctx);
        go
    }

    /// What someone did in the open session.
    fn pressed(&mut self, view: &wire::View, action: TeamAction) -> Option<Go> {
        let lead = view.lead.session;
        let host = self.host.clone()?;
        let session = self.session.as_mut()?;
        let kept = self.kept.entry((host.clone(), lead)).or_default();
        let title = |key: &wire::Key| {
            let member = view.members.iter().find(|one| one.agent.key == *key);
            member.map_or_else(|| "this session".to_owned(), |one| one.agent.title.clone())
        };
        let ask = |text: String, only: Option<wire::Key>, answer: bool| wire::Request::Ask {
            lead,
            text,
            only,
            answer,
        };
        match action {
            TeamAction::Back => self.session = None,
            TeamAction::Geni => return Some(Go::Geni),
            TeamAction::View(shown::View::Terminal) | TeamAction::History => {
                return Some(Go::Terminal(host, lead));
            }
            TeamAction::Focus => return Some(Go::Focus(host, lead)),
            TeamAction::ReviewCommand => return Some(Go::Chat(host, lead)),
            TeamAction::Linked => session.list = !session.list,
            TeamAction::Earlier => {
                let before = session.before.next(view);
                self.want(wire::Request::Earlier { lead, before });
            }
            TeamAction::Origin => session.origin = !session.origin,
            TeamAction::Inspect(key) => {
                session.inspect = (session.inspect.as_ref() != Some(&key)).then_some(key);
            }
            TeamAction::Terminal(key) => {
                let key = reading::key_of(&key)?;
                return Some(Go::Terminal(key.host.unwrap_or(host), key.session));
            }
            TeamAction::Manage => {
                self.notice = None;
                self.form = Some(form::Form::manage(view));
                self.fill_form();
            }
            TeamAction::Pause | TeamAction::Resume => {
                let request = wire::Request::Pause {
                    lead,
                    revision: view.lead.revision,
                    paused: action == TeamAction::Pause,
                };
                self.want(request);
            }
            TeamAction::Read(key) => {
                let key = reading::key_of(&key)?;
                let words = format!("Check {}", title(&key));
                self.want(ask(words, Some(key), false));
            }
            TeamAction::Check => {
                let words = match &kept.scope {
                    Some(key) => format!("Check {}", title(key)),
                    None => "What is the latest from each agent?".to_owned(),
                };
                let only = kept.scope.clone();
                self.want(ask(words, only, false));
            }
            TeamAction::Ask => {
                let text = kept.draft.trim().to_owned();
                let chosen = selected(view, &kept.scope);
                if text.is_empty() || !allowed(view) || chosen.is_empty() {
                    return None;
                }
                let only = kept.scope.clone();
                if !asks_for_work(&text) {
                    self.want(ask(text, only, true));
                } else if view.writes && chosen.iter().any(|one| closed(view, one).is_none()) {
                    self.review(lead, only, None, text, true);
                }
            }
            TeamAction::Assign | TeamAction::Review => {
                let text = kept.draft.trim().to_owned();
                let only = kept.scope.clone();
                self.review(lead, only, None, text, true);
            }
            TeamAction::Message(key) => {
                let key = reading::key_of(&key)?;
                // A draft for another agent never moves to this one.
                let own = kept.scope.as_ref().is_none_or(|scope| *scope == key);
                let text = if own {
                    kept.draft.trim().to_owned()
                } else {
                    String::new()
                };
                self.review(lead, Some(key), None, text, own);
            }
            TeamAction::HandOff(key) => {
                let key = reading::key_of(&key)?;
                self.review(lead, None, Some(key), String::new(), false);
            }
            TeamAction::Dismiss(turn, key) => {
                let key = reading::key_of(&key)?;
                self.want(wire::Request::Dismiss { lead, turn, key });
            }
            // Tasks and the sidebar are not on this page.
            _ => {}
        }
        None
    }
}
