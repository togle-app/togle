//! A conversation as a phone shows it: what its computer reports, what this
//! phone sent, and what stands at the foot of the page. It returns what
//! someone pressed and does nothing about it.
use super::{
    super::{
        ChatDraft, OutgoingReply, agents::Agents, attachment::Compose, device_channel,
        task_review::ReviewPane,
    },
    contact::Contact,
    history::History,
    outbox::{Presses, UNCONFIRMED},
    pictures::Pictures,
    queued::queued_card,
};
use eframe::egui::{
    Frame, Id, Margin, Rect, Sense, Spinner, Ui, Vec2, WidgetInfo, WidgetType, vec2,
};
use std::borrow::Cow;
use togle_native_reach::{
    AppSignIn, ChatLine, DeviceAction, DeviceChat, DevicePrompt, DeviceReplyState, DeviceRequest,
    DeviceTask, rests,
};
use togle_native_terminal::ui::{
    Asks, AttachedPicture, Background, ChatHost, Density, Icon, MessageAction, MessageQueue,
    PictureAction, QueueAction, Reopen, ReplyBox, ReplyDock, ReplyNotice, TerminalQuestion, Ticks,
    Turn, Waiting,
    answer::paired_answer,
    continue_session,
    page::Words,
    provider_for, queued_replies, quote_bar,
    roster::UpdateHelp,
    terminal_need,
    thread::{
        ApprovalCard, Line, Picture, QuestionCard, Reached, Reply, SignIn, SignInRequest, Thread,
        ThreadAction, Yours, thread_card, thread_foot, thread_line, thread_note, thread_side,
        thread_status,
    },
};
use togle_session::{CliContinuation, PairedQueue, Provider, Quote, TerminalNeed};

const TOUCH: Density = Density::Touch;
/// A card has room for this many answers.
const ANSWERS: usize = 10;
const UNSHARED: &str = "This session is no longer shared.";
const UNAVAILABLE: &str = "Sending unavailable";
const NOT_SAVED: &str = "No conversation was saved on this phone before the device went offline.";

/// The computer that the agent works on.
#[derive(Clone, Copy)]
pub(in crate::phone) struct Host<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub server: bool,
}

impl<'a> Host<'a> {
    pub fn of(devices: &'a [(String, String)], agents: &Agents, id: &'a str) -> Self {
        let device = devices.iter().find(|(device, _)| device == id);
        Self {
            id,
            name: device.map_or("the computer", |(_, name)| name),
            server: agents.is_server(id),
        }
    }

    /// Why nothing goes out to it right now.
    pub(super) fn silence(&self, contact: &Contact) -> Option<String> {
        if contact.is_outdated() {
            let help = UpdateHelp::of(device_channel());
            return Some(help.text(self.server).to_owned());
        }
        contact.problem(self.name)
    }
}

/// How far the picture for a message got.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Upload {
    /// It waits for the message that someone writes.
    Draft,
    Running,
    /// It arrived, and nobody can take it back any more.
    Committing,
    Queued,
    Unconfirmed,
}

#[derive(Clone, Copy)]
pub(super) struct Image<'a> {
    pub name: &'a str,
    pub upload: Upload,
}

pub(super) struct ChatPane<'a> {
    pub host: Host<'a>,
    /// The name of the program, such as "Claude Code".
    pub agent: &'a str,
    pub chat: &'a DeviceChat,
    /// Names this conversation on this phone.
    pub key: &'a str,
    pub row: Option<&'a DeviceTask>,
    pub history: &'a History,
    pub outgoing: &'a [OutgoingReply],
    pub dismissed: &'a [String],
    pub presses: Presses<'a>,
    pub contact: &'a Contact,
    pub pictures: &'a Pictures,
    /// The request whose app someone opened to sign in.
    pub signing: Option<&'a str>,
    pub image: Option<Image<'a>>,
    /// This phone can keep a picture and none is being picked.
    pub can_attach: bool,
    /// A reply can wait on this phone until the computer is back.
    pub may_queue: bool,
    /// Such a reply just went out.
    pub went_out: bool,
    /// Why a reply that waits here did not go away.
    pub queue_problem: Option<&'a str>,
}

pub(super) enum Event {
    Act(DeviceAction),
    Send,
    /// The draft waits on this phone for its computer.
    Queue,
    /// Take back a reply that waits on this phone.
    Unqueue(String),
    Quote(Quote),
    Earlier,
    /// Send this message once more.
    Again(String),
    /// Take this message off the screen for good.
    Forget(String),
    Picture {
        name: String,
        id: String,
    },
    Image(Compose),
    Terminal,
    /// Someone signs in to an app that this request needs.
    SignIn {
        request: String,
        page: String,
    },
}

#[derive(Default)]
pub(super) struct Shown {
    pub edited: bool,
    pub event: Option<Event>,
}

/// What stands below the conversation.
#[derive(Debug, PartialEq, Eq)]
enum Foot<'a> {
    Nothing,
    /// A picture is on its way, so its message cannot change.
    Upload,
    Question(TerminalNeed),
    /// An app needs a sign-in on its own page.
    SignIn,
    Reply,
    Unavailable,
    Saved(&'a str),
    ReadOnly,
    RepliesOff,
}

/// A message from this phone that the conversation does not have yet.
struct Own<'a> {
    id: &'a str,
    words: Cow<'a, str>,
    at: Option<u64>,
    reached: Reached<'a>,
    again: bool,
}

/// Where a conversation keeps its place on the page.
pub(super) fn place(host: &str, key: &str, task: bool) -> Id {
    Id::new(("phone-chat", host, key, task))
}

/// The page of a conversation that its computer has not sent yet. Returns
/// whether someone wants to load it again.
pub(in crate::phone) fn unread(
    ui: &mut Ui,
    host: Host<'_>,
    contact: &Contact,
    mut review: Option<&mut ReviewPane>,
) -> bool {
    let side = thread_side(ui.available_width());
    ui.spacing_mut().item_spacing.y = 0.;
    let task = review.is_some();
    let dock = ReplyDock::new(ui, place(host.id, "", task), 0.);
    let transcript = dock.transcript().show(ui, |ui| {
        let frame = Frame::NONE.inner_margin(Margin::symmetric(side as i8, 12));
        let shown = frame.show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            if let Some(pane) = &review {
                pane.heading(ui, None);
            }
            let again = match &review {
                Some(pane) if !pane.is_readable() => {
                    let text = "Open the agent to use its terminal.";
                    thread_note(ui, text, None)
                }
                _ => missing(ui, contact),
            };
            if let Some(pane) = &mut review {
                pane.actions(ui);
            }
            again
        });
        shown.inner
    });
    dock.show(ui, |ui| {
        if let Some(problem) = host.silence(contact) {
            thread_foot(ui, side, |ui| {
                let notice = ReplyNotice {
                    icon: Icon::host(host.server),
                    title: UNAVAILABLE,
                    detail: &problem,
                };
                notice.show(ui, TOUCH, |_| ());
            });
        }
    });
    transcript.inner
}

/// Says why there is nothing to read yet.
fn missing(ui: &mut Ui, contact: &Contact) -> bool {
    if contact.is_unshared() {
        return thread_note(ui, UNSHARED, None);
    }
    if contact.is_offline() || contact.is_outdated() {
        return thread_note(ui, NOT_SAVED, None);
    }
    if !contact.is_reachable() {
        let text = "Could not load the conversation.";
        return thread_note(ui, text, Some("Try again"));
    }
    let patience = contact.patience();
    if !patience.is_zero() {
        ui.ctx().request_repaint_after(patience);
        return false;
    }
    ui.add_space(18.);
    let size = vec2(ui.available_width(), 22.);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    response.widget_info(|| {
        WidgetInfo::labeled(
            WidgetType::ProgressIndicator,
            true,
            "Loading the conversation",
        )
    });
    Spinner::new().paint_at(ui, Rect::from_center_size(rect.center(), Vec2::splat(22.)));
    false
}

/// What [`Thread::go_to_end`] needs to know about it.
pub(super) fn scope(host: &str, key: &str, task: bool) -> Id {
    place(host, key, task).with("thread")
}

/// The box for a reply. A task and its session have the same one.
pub(super) fn field(host: &str, key: &str) -> Id {
    Id::new(("chat-reply", host, key))
}

impl<'a> ChatPane<'a> {
    /// `draft` is missing when this phone has no room for another one.
    pub fn show(
        &self,
        ui: &mut Ui,
        draft: Option<&mut ChatDraft>,
        mut review: Option<&mut ReviewPane>,
    ) -> Shown {
        let task = review.is_some();
        let done = review.as_ref().is_some_and(|pane| pane.done());
        let field = field(self.host.id, self.key);
        let written = draft.as_ref().is_some_and(|draft| !draft.is_empty());
        let foot = if done {
            Foot::Nothing
        } else {
            self.foot(written || ui.memory(|memory| memory.has_focus(field)))
        };
        let side = thread_side(ui.available_width());
        ui.spacing_mut().item_spacing.y = 0.;
        let estimate = if foot == Foot::Nothing { 0. } else { 75. };
        let page = place(self.host.id, self.key, task);
        let dock = ReplyDock::new(ui, page, estimate);
        let mut shown = Shown::default();
        let own = self.own();
        let can_quote = foot == Foot::Reply && self.chat.supports_quotes();
        let scope = scope(self.host.id, self.key, task);
        let thread = Thread::new(ui.ctx(), scope, !task, can_quote);
        let pressed = thread.show(ui, dock.transcript(), side, |ui, thread| {
            let pane = review.as_deref_mut();
            self.thread(ui, thread, &own, pane, &mut shown.event);
        });
        if let Some(pressed) = pressed {
            shown.event = Some(pressed.into());
        }
        dock.show(ui, |ui| {
            if foot == Foot::Nothing {
                return;
            }
            thread_foot(ui, side, |ui| match (&foot, draft) {
                (Foot::Reply, Some(draft)) => self.compose(ui, field, draft, task, &mut shown),
                (Foot::Reply, None) => {
                    let full = "Send or clear a saved draft to make space.";
                    Words::Note.show(ui, TOUCH, full);
                }
                _ => {
                    self.image(ui, &mut shown.event);
                    self.instead(ui, &foot, review, &mut shown.event);
                }
            });
        });
        shown
    }

    /// How the agent stands, in the words of its computer.
    fn state(&self) -> &'a str {
        let state = self.chat.state.as_deref();
        let state = state.or(self.row.map(|row| row.state.as_str()));
        let state = state.unwrap_or_default();
        if !self.requests().is_empty() {
            togle_session::AgentStatus::from_report(state, true).as_str()
        } else {
            state
        }
    }

    fn listed(&self) -> &'a [DeviceRequest] {
        let listed = self.chat.pending.as_deref();
        let listed = listed.or(self.row.map(|row| row.pending.as_slice()));
        listed.unwrap_or_default()
    }

    /// What the agent asks for right now.
    fn requests(&self) -> &'a [DeviceRequest] {
        if self.contact.is_reachable() {
            self.listed()
        } else {
            &[]
        }
    }

    fn mine(&self) -> bool {
        self.row.is_some_and(|row| row.mine && !row.elsewhere)
    }

    /// Someone runs this agent in a program of their own and answers it there.
    fn elsewhere(&self) -> bool {
        self.row.is_some_and(|row| row.elsewhere)
    }

    fn may_send(&self) -> bool {
        let row = || self.row.is_some_and(|row| row.can_send);
        self.chat.can_send.unwrap_or_else(row) && !self.elsewhere()
    }

    fn can_send(&self) -> bool {
        self.contact.is_reachable() && self.may_send()
    }

    /// Only a current Chat report grants a direct answer on this phone.
    fn answer_token(&self, request: &'a DeviceRequest) -> Option<&'a togle_session::SecretText> {
        if !self.mine() || !self.contact.is_current() || self.chat.can_send != Some(true) {
            return None;
        }
        self.chat.pending.as_ref()?;
        request.answer_token()
    }

    /// The replies that wait on this phone for this conversation.
    fn queued(&self) -> impl Iterator<Item = &'a OutgoingReply> {
        let replies = self.outgoing.iter();
        replies.filter(|reply| reply.queued && reply.belongs_to(self.host.id, self.key))
    }

    /// The next reply waits on this phone. That keeps the order, so it also
    /// waits for the ones before it.
    fn queues(&self) -> bool {
        self.may_queue && (!self.can_send() || self.queued().any(OutgoingReply::waits))
    }

    /// The app that needs a sign-in now. Someone who may answer here can do
    /// that on this phone.
    fn sign_in(&self) -> Option<(&'a DeviceRequest, AppSignIn<'a>)> {
        if !self.mine() || self.state() != "waiting" {
            return None;
        }
        self.requests().iter().find_map(|request| {
            let answered = self.presses.answer(&request.id).is_some();
            let app = request.app_sign_in().filter(|_| !answered)?;
            Some((request, app))
        })
    }

    fn stop(&self) -> Option<bool> {
        let can_stop = self.contact.is_reachable() && self.chat.can_stop(self.row);
        can_stop.then(|| self.chat.stopping || self.presses.stopping())
    }

    /// Only the agent's own screen can answer this.
    fn asks(&self) -> Option<TerminalNeed> {
        // Nobody opens the window of another program from here.
        if !self.contact.is_reachable() || self.elsewhere() {
            return None;
        }
        let mut requests = self.requests().iter();
        let unknown = requests.find_map(|request| match &request.prompt {
            DevicePrompt::Question { choices, .. } => (choices.is_empty()
                && self.answer_token(request).is_none())
            .then_some(TerminalNeed::Answer),
            DevicePrompt::Command(_) | DevicePrompt::Edit(_) => {
                let review = request.review();
                review.is_none().then_some(TerminalNeed::Approval)
            }
            DevicePrompt::Other => Some(TerminalNeed::Input),
        });
        unknown.or_else(|| self.chat.asks(self.row))
    }

    /// `writing` keeps the box while its computer does not answer.
    fn foot(&self, writing: bool) -> Foot<'a> {
        let reachable = self.contact.is_reachable();
        if self.contact.is_unshared() {
            return Foot::Nothing;
        }
        if self
            .image
            .is_some_and(|image| image.upload != Upload::Draft)
        {
            return Foot::Upload;
        }
        // An agent without a window asks on its own screen, so that opens first.
        if let Some(offer) = self.offer() {
            return Foot::Saved(&offer.conversation);
        }
        if let Some(need) = self.asks() {
            return Foot::Question(need);
        }
        if self.sign_in().is_some() {
            return Foot::SignIn;
        }
        if self.may_queue || (reachable || writing) && self.may_send() {
            return Foot::Reply;
        }
        if !reachable {
            return Foot::Unavailable;
        }
        match self.row {
            None => Foot::Nothing,
            Some(_) if self.mine() => Foot::RepliesOff,
            Some(_) => Foot::ReadOnly,
        }
    }

    /// Opens the conversation in Togle on its computer.
    fn offer(&self) -> Option<&'a CliContinuation> {
        let free = self.chat.background || self.row.is_some_and(DeviceTask::is_saved);
        let offer = self.chat.continue_offer();
        offer.filter(|_| free && self.contact.is_current())
    }

    fn rows(&self) -> impl Iterator<Item = &'a ChatLine> {
        self.history.lines().iter().chain(&self.chat.activity)
    }

    /// The request that a task began with, when it can stand in its heading.
    fn brief(&self) -> Option<&'a str> {
        let first = self.rows().next()?;
        let opens = self.chat.history_allowed
            && self.history.before(self.chat).is_none()
            && first.kind == "you"
            && !first.queued;
        let brief = first.meta.brief(&first.text, !first.attachments.is_empty());
        brief.filter(|_| opens)
    }

    fn thread<'t>(
        &'t self,
        ui: &mut Ui,
        thread: &mut Thread<'t>,
        own: &'t [Own<'a>],
        mut review: Option<&mut ReviewPane>,
        event: &mut Option<Event>,
    ) {
        let done = review.as_ref().is_some_and(|pane| pane.done());
        let brief = review.as_ref().and_then(|_| self.brief());
        if let Some(pane) = &mut review {
            pane.heading(ui, brief);
        }
        if self.contact.is_unshared() {
            thread_note(ui, UNSHARED, None);
            return;
        }
        thread.earlier(ui, self.history.state(self.chat), self.history.problem());
        if let Some(notice) = &self.chat.history_notice {
            thread_status(ui, notice);
        }
        let progress_words = self.chat.progress.as_deref();
        let quiet = progress_words.is_none_or(|words| words.trim().is_empty());
        let empty = self.rows().next().is_none();
        let upgrade = self.row.and_then(DeviceTask::upgrade);
        if let Some(upgrade) = &upgrade {
            let host = self.host.name;
            let text = format!(
                "{upgrade} Open this session on your managing computer to update the agent on {host}. Your message hasn’t been resent."
            );
            thread_status(ui, &text);
        }
        let last = self.row.and_then(DeviceTask::line);
        let last = last.filter(|_| upgrade.is_none() && quiet && empty);
        let last = last.filter(|_| review.is_none() || !self.mine());
        if let Some(last) = last {
            thread_line(ui, last);
        }
        let opening = self.chat.opening().filter(|_| own.is_empty());
        let rows = self.rows().skip(usize::from(brief.is_some()));
        let rows = opening.into_iter().chain(rows);
        let mut lines: Vec<_> = rows.filter_map(|row| self.line(row)).collect();
        lines.extend(own.iter().map(Own::line));
        lines.extend(self.answers());
        thread.lines(ui, &lines);
        let said = brief.is_some() || last.is_some() || !lines.is_empty();
        let progress = self.progress(!own.is_empty(), said).filter(|_| !done);
        if let Some((working, text)) = progress {
            thread.progress(ui, review.is_some(), working, text);
        }
        self.waiting(ui, event);
        for request in self.requests() {
            let token = request.answer_token().map(|token| &token.0);
            ui.push_id((&request.id, token), |ui| self.request(ui, request, event));
        }
        let setup = self.row.and_then(DeviceTask::setup);
        if let Some(setup) = setup.filter(|_| self.contact.is_reachable()) {
            let host = self.host.name;
            let text = if setup == "model-provider" {
                format!(
                    "Run hermes model on {host} to connect a model provider, then send your request again."
                )
            } else {
                format!(
                    "Hermes could not build its terminal on {host}. Install Hermes with a prebuilt terminal, then start a new task."
                )
            };
            thread_card(ui, "Agent setup needed", &text);
        }
        self.queue(ui, event);
        let silent = !said
            && setup.is_none()
            && progress.is_none()
            && self.requests().is_empty()
            && self.chat.queue.is_none()
            && self.asks().is_none();
        if silent && (self.contact.is_offline() || self.contact.is_outdated()) {
            thread_note(ui, NOT_SAVED, None);
        } else if silent && self.contact.is_current() {
            let text = "This agent hasn’t shared messages from this session.";
            thread_note(ui, text, None);
        }
        if let Some(pane) = review {
            pane.actions(ui);
        }
    }

    /// The messages from this phone, the ones that a computer still lists
    /// after this phone forgot them first.
    fn own(&self) -> Vec<Own<'a>> {
        let sent = || {
            let sent = self.outgoing.iter();
            sent.filter(|reply| reply.belongs_to(self.host.id, self.key))
        };
        // The card shows those that wait on this phone.
        let receipts = self.chat.receipts.as_deref().unwrap_or_default();
        let lost = receipts.iter().filter_map(|receipt| {
            let reached = match receipt.state {
                DeviceReplyState::Queued => Reached::Ticks(Ticks::Sent),
                DeviceReplyState::Unconfirmed => Reached::Unconfirmed,
                DeviceReplyState::Delivered => return None,
            };
            let known =
                self.dismissed.contains(&receipt.id) || sent().any(|reply| reply.id == receipt.id);
            let words = receipt.text.as_deref();
            let words = words.filter(|words| !known && !words.trim().is_empty())?;
            Some(Own {
                id: &receipt.id,
                words: words.into(),
                at: None,
                reached,
                again: false,
            })
        });
        let quotes = self.chat.supports_quotes();
        let sent = sent().filter(|reply| !reply.queued).filter_map(|reply| {
            let receipt = receipts.iter().find(|receipt| receipt.id == reply.id);
            let reached = if self.presses.sends(&reply.id) {
                Reached::Ticks(Ticks::Waiting)
            } else if receipt.is_some_and(|r| r.state == DeviceReplyState::Unconfirmed) {
                Reached::Unconfirmed
            } else if reply.acknowledged {
                // Its words stand with the others that wait for the agent.
                let waits = receipt.is_some_and(|receipt| receipt.text.is_none());
                if waits && self.chat.queue.is_some() {
                    return None;
                }
                Reached::Ticks(Ticks::Sent)
            } else {
                Reached::Failed(reply.problem.as_deref().unwrap_or(UNCONFIRMED))
            };
            Some(Own {
                id: &reply.id,
                words: reply.draft.words().into(),
                at: reply.at,
                reached,
                again: self.can_send()
                    && reply.at.is_some()
                    && (quotes || reply.draft.quote.is_none()),
            })
        });
        lost.chain(sent).collect()
    }

    /// What someone chose, until the conversation has it.
    fn answers(&self) -> impl Iterator<Item = Line<'a>> {
        self.listed().iter().filter_map(|request| {
            let DevicePrompt::Question { choices, .. } = &request.prompt else {
                return None;
            };
            let (text, taken) = self.presses.typed_answer(request).or_else(|| {
                let (index, taken) = self.presses.answer(&request.id)?;
                Some((choices.get(index)?.as_str(), taken))
            })?;
            let ticks = if taken { Ticks::Sent } else { Ticks::Waiting };
            Some(Line::You(Yours {
                key: &request.id,
                text,
                reached: Reached::Ticks(ticks),
                ..Yours::default()
            }))
        })
    }

    /// What the agent does. `waits` says that a message from this phone is
    /// newer than its last answer.
    fn progress(&self, waits: bool, said: bool) -> Option<(bool, &'a str)> {
        if !self.contact.is_reachable() {
            return None;
        }
        let words = self.chat.progress.as_deref();
        let words = words.filter(|words| !words.trim().is_empty());
        let asks = !self.requests().is_empty() || self.asks().is_some();
        if words.is_none() && (asks || !said) {
            return None;
        }
        let state = self.state();
        if state == "waiting" {
            return Some((false, words.unwrap_or("Waiting for you")));
        }
        // An older host may send a line before the next session list. A
        // state sent with the line is newer than the list in either case.
        let reported = if words.is_some() {
            self.chat.state.as_deref()
        } else {
            Some(state)
        };
        let working =
            togle_session::agent_work::reported_working(self.chat.working, reported, words);
        let last = self.chat.activity.last();
        let answered = !waits && last.is_some_and(|row| row.kind == "agent");
        togle_session::agent_work::progress(working, words, answered).map(|words| (true, words))
    }

    /// Something that this phone can answer in place of the agent's screen.
    fn request(&self, ui: &mut Ui, request: &'a DeviceRequest, event: &mut Option<Event>) {
        if self
            .sign_in()
            .is_some_and(|(asks, _)| asks.id == request.id)
        {
            // It stands at the foot of the page.
            return;
        }
        let host = self.host.name;
        let problem = self.presses.trouble(Some(&request.id));
        if let DevicePrompt::Question {
            question, choices, ..
        } = &request.prompt
        {
            let answers = &choices[..choices.len().min(ANSWERS)];
            let blank = question.trim().is_empty() && answers.is_empty();
            // An answer stands with the messages.
            if blank
                || self.presses.answer(&request.id).is_some()
                || self.presses.typed_answer(request).is_some()
            {
                return;
            }
            let token = self.answer_token(request);
            let card = QuestionCard {
                host,
                question,
                answers,
                can_answer: token.is_some()
                    || request.answer_token().is_none() && self.mine() && !answers.is_empty(),
                leads: answers.is_empty(),
                busy: false,
                problem,
            };
            if let Some(token) = token {
                let mut typed = None;
                let picked = card.show_with(ui, |ui| {
                    typed = paired_answer(ui, TOUCH, &request.id, token, true);
                });
                let picked = picked.map(|index| togle_session::QuestionAnswer {
                    request: request.id.clone(),
                    token: token.clone(),
                    text: answers[index].clone(),
                });
                if let Some(answer) = typed.or(picked) {
                    *event = Some(Event::Act(DeviceAction::Answer(answer)));
                }
            } else if let Some(index) = card.show(ui) {
                let request = request.id.clone();
                *event = Some(Event::Act(DeviceAction::Choice { request, index }));
            }
            return;
        }
        let Some(review) = request.review().filter(|_| self.mine()) else {
            return;
        };
        let decision = self.presses.decision(&request.id);
        if let Some((allow, true)) = decision {
            let sent = if allow { "Approval" } else { "Refusal" };
            thread_status(ui, &format!("{sent} sent to {host}."));
            return;
        }
        let card = ApprovalCard {
            host,
            server: self.host.server,
            title: &review.title,
            folder: review.folder,
            action: &review.action,
            danger: review.danger,
            sending: decision.map(|(allow, _)| allow),
            problem,
        };
        if let Some(allow) = card.show(ui) {
            *event = Some(Event::Act(DeviceAction::Decide {
                request: request.id.clone(),
                approval: review.approval.to_owned(),
                allow,
            }));
        }
    }

    /// The replies that wait on this phone, and the word that they went out.
    fn waiting(&self, ui: &mut Ui, event: &mut Option<Event>) {
        let replies: Vec<_> = self.queued().collect();
        if !replies.is_empty() {
            let cards = replies.iter().map(|reply| {
                let sends = self.presses.sends(&reply.id);
                queued_card(reply, self.host.name, sends)
            });
            ui.add_space(10.);
            let pressed = queued_replies(ui, &cards.collect::<Vec<_>>(), self.queue_problem);
            if let Some(reply) = pressed.and_then(|index| replies.get(index)) {
                *event = Some(Event::Unqueue(reply.id.clone()));
            }
        } else if self.went_out {
            let text = format!("Queued reply sent to {}.", self.host.name);
            thread_status(ui, &text);
        }
    }

    /// The messages that wait on that computer.
    fn queue(&self, ui: &mut Ui, event: &mut Option<Event>) {
        let Some(queue) = &self.chat.queue else {
            return;
        };
        let busy = self.presses.queue().and_then(|change| match change {
            (_, None) => Some(QueueAction::Send),
            (revision, Some(index)) if revision == queue.revision => {
                Some(QueueAction::Remove(index as u64))
            }
            _ => None,
        });
        let held = queue.messages.iter().enumerate();
        let held = held.map(|(index, text)| Waiting {
            id: index as u64,
            text,
            pictures: 0,
        });
        let release = queue.can_send && self.can_send();
        let card = MessageQueue {
            name: self.host.name,
            taken: Vec::new(),
            held: held.collect(),
            paused: queue.can_send,
            note: queue.note.as_deref(),
            release: release.then_some(QueueAction::Send),
            busy,
            editable: false,
            removable: self.can_send(),
            clearable: false,
        };
        let revision = || queue.revision.clone();
        let action = match card.show(ui, TOUCH) {
            Some(QueueAction::Send) => DeviceAction::SendQueued {
                revision: revision(),
            },
            Some(QueueAction::Remove(index)) => DeviceAction::RemoveQueued {
                revision: revision(),
                index: index as usize,
            },
            _ => return,
        };
        *event = Some(Event::Act(action));
    }

    /// The picture that goes with the next message.
    fn image(&self, ui: &mut Ui, event: &mut Option<Event>) {
        let Some(image) = &self.image else {
            return;
        };
        let discard = Some("Discard local image");
        let (state, drop, dropped) = match image.upload {
            Upload::Draft => ("", None, Compose::Remove),
            Upload::Running => ("Uploading image…", Some("Cancel upload"), Compose::Cancel),
            Upload::Committing => ("Sending image…", None, Compose::Cancel),
            Upload::Queued => ("Queued", discard, Compose::Remove),
            Upload::Unconfirmed => ("Delivery unconfirmed", discard, Compose::Remove),
        };
        let chip = AttachedPicture {
            name: image.name,
            state,
            drop,
        };
        let action = match chip.show(ui) {
            Some(PictureAction::Open) => Compose::Preview,
            Some(PictureAction::Drop) => dropped,
            None => return,
        };
        *event = Some(Event::Image(action));
    }

    fn compose(
        &self,
        ui: &mut Ui,
        field: Id,
        draft: &mut ChatDraft,
        task: bool,
        shown: &mut Shown,
    ) {
        let quotes = self.chat.supports_quotes();
        if let Some(quote) = &draft.quote
            && quote_bar(ui, TOUCH, quote)
        {
            draft.quote = None;
            shown.edited = true;
        }
        let quoted = draft.quote.is_some();
        let words = !draft.text.trim().is_empty();
        let queues = self.queues();
        let full = !queues && self.chat.queue.as_ref().is_some_and(PairedQueue::is_full);
        let takes = if queues {
            // Only words wait on this phone.
            self.image.is_none()
        } else {
            self.can_send() && !full && (self.image.is_none() || self.chat.native_image_upload)
        };
        let ready = takes && !self.presses.attaches() && (!quoted || quotes && words);
        let attaches = self.can_attach && self.can_send() && !queues;
        let reply = ReplyBox {
            agent: self.agent,
            can_attach: attaches && self.chat.native_image_upload,
            attached: self.image.is_some(),
            can_send: ready,
            waits: queues
                || self.chat.holds
                || (self.state() == "waiting"
                    && !self
                        .requests()
                        .iter()
                        .any(|request| self.answer_token(request).is_some())),
            turn: self.stop().map(|stopping| Turn {
                stopping,
                interrupts: false,
            }),
            task,
            talk: None,
        };
        let output = reply.show(ui, TOUCH, field, &mut draft.text, |ui| {
            if self.image.is_some() {
                self.image(ui, &mut shown.event);
                ui.add_space(6.);
            }
        });
        shown.edited |= output.changed;
        match output.action {
            Some(MessageAction::Attach) => shown.event = Some(Event::Image(Compose::Pick)),
            Some(MessageAction::Send) if queues => shown.event = Some(Event::Queue),
            Some(MessageAction::Send) => shown.event = Some(Event::Send),
            Some(MessageAction::Stop) => shown.event = Some(Event::Act(DeviceAction::Stop)),
            _ => {}
        }
        if let Some(problem) = self.presses.trouble(None) {
            Words::Problem.show(ui, TOUCH, problem);
        }
        let host = self.host.name;
        let silence = self.host.silence(self.contact).filter(|_| !queues);
        let note = if let Some(silence) = silence {
            silence
        } else if queues && self.image.is_some() {
            "Remove the image to queue this reply.".to_owned()
        } else if quoted && !quotes {
            format!("Update Togle on {host} or remove the quote to send.")
        } else if full {
            PairedQueue::FULL.to_owned()
        } else {
            return;
        };
        Words::Note.show(ui, TOUCH, note);
    }

    /// What stands in the place of the box.
    fn instead(
        &self,
        ui: &mut Ui,
        foot: &Foot<'_>,
        review: Option<&mut ReviewPane>,
        event: &mut Option<Event>,
    ) {
        let name = self.host.name;
        let server = self.host.server;
        let codex = self.row.and_then(|row| provider_for(&row.agent)) == Some(Provider::Codex);
        let trouble = self.presses.trouble(None);
        let (icon, title, detail) = match foot {
            Foot::Nothing | Foot::Upload | Foot::Reply => return,
            Foot::Question(need) => return self.question(ui, *need, review, event),
            Foot::SignIn => return self.asks_for_sign_in(ui, review.is_some(), event),
            Foot::Saved(_) => {
                let waits = self.state() == "waiting";
                let background = self.chat.background.then_some(match waits {
                    true => Background::Waits,
                    false => Background::Runs,
                });
                let host = ChatHost {
                    name,
                    server,
                    codex,
                    background,
                };
                let reopen = if self.presses.opening() {
                    Reopen::Running
                } else {
                    Reopen::Offered
                };
                let pressed = continue_session(ui, TOUCH, Some(host), reopen, trouble);
                if let Some(offer) = self.offer().filter(|_| pressed) {
                    *event = Some(Event::Act(DeviceAction::Continue(offer.clone())));
                }
                return;
            }
            Foot::Unavailable => (
                Icon::host(server),
                UNAVAILABLE,
                self.host.silence(self.contact).unwrap_or_default(),
            ),
            Foot::ReadOnly => {
                let detail = match self.state() {
                    _ if self.elsewhere() => {
                        format!("It runs in its own window on {name}, where it is answered.")
                    }
                    "working" | "waiting" => {
                        format!("This session is still open on {name}. Reply there.")
                    }
                    state if server && codex && rests(state) => format!(
                        "On the managing computer, check this phone’s Chat and Terminal access to {name} and the Codex sign-in."
                    ),
                    _ => format!(
                        "Togle is showing the saved history. Continue this session on {name}."
                    ),
                };
                (Icon::Lock, "Read-only conversation", detail)
            }
            Foot::RepliesOff => {
                let detail = if server {
                    format!(
                        "On the managing computer, open Settings → Devices. Under this phone, select {name} and turn on Allow control."
                    )
                } else {
                    format!(
                        "On {name}, open Togle → Settings → Devices and turn on Allow control for this phone."
                    )
                };
                (Icon::Lock, "Phone replies are off", detail)
            }
        };
        let notice = ReplyNotice {
            icon,
            title,
            detail: &detail,
        };
        notice.show(ui, TOUCH, |ui| {
            if let Some(trouble) = trouble {
                Words::Problem.show(ui, TOUCH, trouble);
            }
        });
    }

    fn asks_for_sign_in(&self, ui: &mut Ui, review: bool, event: &mut Option<Event>) {
        let Some((request, app)) = self.sign_in() else {
            return;
        };
        let yolo = self.row.and_then(|row| row.yolo);
        let ask = SignInRequest {
            app: &app.name,
            opened: self.signing == Some(request.id.as_str()),
            yolo: !review && yolo.is_some_and(|yolo| yolo.enabled),
            answers: AppSignIn::ANSWERS,
            busy: false,
            problem: self.presses.trouble(Some(&request.id)),
        };
        let request = request.id.clone();
        *event = Some(match ask.show(ui) {
            Some(SignIn::Open) => Event::SignIn {
                request,
                page: app.page.to_owned(),
            },
            Some(SignIn::Answer(index)) => Event::Act(DeviceAction::Choice { request, index }),
            None => return,
        });
    }

    /// A line that its computer shares.
    fn line<'t>(&self, row: &'t ChatLine) -> Option<Line<'t>> {
        let key = row.cursor.as_deref().unwrap_or_default();
        let text = row.text.as_str();
        let blank = text.trim().is_empty();
        match row.kind.as_str() {
            "you" if !blank || !row.attachments.is_empty() => {
                let pictures = row.attachments.iter().map(|picture| Picture {
                    name: if picture.name.trim().is_empty() {
                        "Image"
                    } else {
                        &picture.name
                    },
                    id: picture.picture.as_deref(),
                    loaded: picture
                        .picture
                        .as_deref()
                        .and_then(|id| self.pictures.get(id)),
                });
                Some(Line::You(Yours {
                    key,
                    text,
                    at: row.meta.at,
                    reached: if row.queued {
                        Reached::Queued
                    } else {
                        Reached::Ticks(row.meta.into())
                    },
                    pictures: pictures.collect(),
                    again: false,
                }))
            }
            "agent" if !blank || !row.meta.steps.is_empty() => Some(Line::Agent(Reply {
                key,
                text,
                at: row.meta.at,
                steps: row.meta.steps,
            })),
            "work" if !blank => Some(Line::Work { key, text }),
            _ => None,
        }
    }

    fn question(
        &self,
        ui: &mut Ui,
        need: TerminalNeed,
        review: Option<&mut ReviewPane>,
        event: &mut Option<Event>,
    ) {
        let there = self.row.is_some_and(|row| row.remote_terminal);
        let (text, detail) = if there {
            (terminal_need(self.agent, need, false), String::new())
        } else {
            (
                format!("Continue on {}", self.host.name),
                format!("{} is waiting for an answer there.", self.agent),
            )
        };
        let opens = if review.is_some() {
            "Open agent"
        } else {
            "Open Terminal"
        };
        let question = TerminalQuestion {
            text: &text,
            detail: &detail,
            problem: self.presses.trouble(None).unwrap_or_default(),
            opens: there.then_some(opens),
            queue: None,
            stop: self.stop(),
        };
        match question.show(ui, TOUCH) {
            Some(Asks::Open) => match review {
                Some(pane) => pane.open_agent(),
                None => *event = Some(Event::Terminal),
            },
            Some(Asks::Stop) => *event = Some(Event::Act(DeviceAction::Stop)),
            Some(Asks::Queue) | None => {}
        }
    }
}

impl<'a> Own<'a> {
    fn line<'t>(&'t self) -> Line<'t>
    where
        'a: 't,
    {
        Line::You(Yours {
            key: self.id,
            text: &self.words,
            at: self.at,
            reached: self.reached,
            pictures: Vec::new(),
            again: self.again,
        })
    }
}

impl From<ThreadAction<'_>> for Event {
    fn from(action: ThreadAction<'_>) -> Self {
        match action {
            ThreadAction::Earlier => Self::Earlier,
            ThreadAction::Quote(quote) => Self::Quote(quote),
            ThreadAction::Again(id) => Self::Again(id.to_owned()),
            ThreadAction::Forget(id) => Self::Forget(id.to_owned()),
            ThreadAction::Picture(picture) => Self::Picture {
                name: picture.name.to_owned(),
                id: picture.id.unwrap_or_default().to_owned(),
            },
        }
    }
}

#[cfg(test)]
#[path = "view/tests.rs"]
mod tests;
