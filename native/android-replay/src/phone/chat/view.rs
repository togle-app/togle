//! A conversation as a phone shows it: what its computer reports, what this
//! phone sent, and what stands at the foot of the page. It returns what
//! someone pressed and does nothing about it.
use super::{
    super::{ChatDraft, OutgoingReply, agents::Agents, attachment::Compose, device_channel},
    contact::Contact,
    history::History,
    outbox::{Presses, UNCONFIRMED},
    pictures::Pictures,
    queued::queued_card,
};
use eframe::egui::{Context, Id, Ui};
use std::borrow::Cow;
use togle_native_reach::{
    AppSignIn, ChatLine, DeviceAction, DeviceChat, DevicePrompt, DeviceReplyState, DeviceRequest,
    DeviceTask, rests,
};
use togle_native_terminal::{
    pages::tasks::{Conversation, Turn as Part},
    ui::{
        Asks, AttachedPicture, Background, ChatHost, Density, MessageAction, MessageQueue,
        PictureAction, QueueAction, Reopen, ReplyBox, ReplyNotice, Symbol, TerminalQuestion, Ticks,
        Turn, Waiting,
        answer::paired_answer,
        continue_session, host_symbol, provider_for, queued_replies,
        roster::UpdateHelp,
        terminal_need,
        thread::{
            ApprovalCard, Picture, QuestionCard, Reached, SignIn, SignInRequest, thread_status,
        },
    },
};
use togle_session::{CliContinuation, PairedQueue, Provider, TerminalNeed};

#[path = "view/page.rs"]
mod page;
pub(super) use page::On;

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

/// What someone answered to a question, before the conversation has it.
struct Answered<'a> {
    request: &'a str,
    words: &'a str,
    ticks: Ticks,
}

/// What stands for a conversation that its computer has not sent yet. Its only
/// choice, where it has one, asks for it again.
pub(super) fn unread(ctx: &Context, host: Host<'_>, contact: &Contact) -> Conversation<'static> {
    let patience = contact.patience();
    let failed = !(contact.is_reachable()
        || contact.is_unshared()
        || contact.is_offline()
        || contact.is_outdated());
    let words = if contact.is_unshared() {
        UNSHARED
    } else if failed {
        "Could not load the conversation."
    } else if !contact.is_reachable() {
        NOT_SAVED
    } else if patience.is_zero() {
        "Loading the conversation…"
    } else {
        ctx.request_repaint_after(patience);
        ""
    };
    let words = Some(words).filter(|words| !words.is_empty());
    let again = failed.then(|| "Try again".to_owned());
    Conversation {
        turns: words
            .map(|words| Part::Note(words.to_owned()))
            .into_iter()
            .collect(),
        choices: (again.into_iter().collect(), true),
        warning: host.silence(contact),
        ..Conversation::default()
    }
}

/// The box for a reply. A task and its session have the same one.
pub(super) fn field(host: &str, key: &str) -> Id {
    Id::new(("chat-reply", host, key))
}

impl<'a> ChatPane<'a> {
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
            && first.sender.is_none()
            && !first.queued;
        let brief = first.meta.brief(&first.text, !first.attachments.is_empty());
        brief.filter(|_| opens)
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
            } else if let Some(note) = reply.held_note() {
                Reached::Failed(note)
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
                    && (reply.held || reply.at.is_some())
                    && (quotes || reply.draft.quote.is_none()),
            })
        });
        lost.chain(sent).collect()
    }

    /// What someone chose, until the conversation has it.
    fn answers(&self) -> impl Iterator<Item = Answered<'a>> {
        self.listed().iter().filter_map(|request| {
            let DevicePrompt::Question { choices, .. } = &request.prompt else {
                return None;
            };
            let (words, taken) = self.presses.typed_answer(request).or_else(|| {
                let (index, taken) = self.presses.answer(&request.id)?;
                Some((choices.get(index)?.as_str(), taken))
            })?;
            Some(Answered {
                request: &request.id,
                words,
                ticks: if taken { Ticks::Sent } else { Ticks::Waiting },
            })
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
            note: review.note,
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

    /// What stands in the place of the box.
    fn instead(&self, ui: &mut Ui, foot: &Foot<'_>, task: bool, event: &mut Option<Event>) {
        let name = self.host.name;
        let server = self.host.server;
        let codex = self.row.and_then(|row| provider_for(&row.agent)) == Some(Provider::Codex);
        let trouble = self.presses.trouble(None);
        let (symbol, title, detail) = match foot {
            Foot::Nothing | Foot::Upload | Foot::Reply => return,
            Foot::Question(need) => return self.question(ui, *need, task, event),
            Foot::SignIn => return self.asks_for_sign_in(ui, task, event),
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
                let pressed = continue_session(ui, Some(host), reopen, trouble);
                if let Some(offer) = self.offer().filter(|_| pressed) {
                    *event = Some(Event::Act(DeviceAction::Continue(offer.clone())));
                }
                return;
            }
            Foot::Unavailable => (
                host_symbol(server),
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
                (Symbol::Lock, "Read-only conversation", detail)
            }
            Foot::RepliesOff => {
                let detail = if server {
                    format!(
                        "On the managing computer, open Settings → Devices & access. Under this phone, select {name} and turn on Reply in Chat."
                    )
                } else {
                    format!(
                        "On {name}, open Settings → Devices & access in Togle and turn on Reply in Chat for this phone."
                    )
                };
                (Symbol::Lock, "Phone replies are off", detail)
            }
        };
        let notice = ReplyNotice {
            symbol,
            title,
            detail: &detail,
            problem: trouble,
        };
        notice.show::<()>(ui, Vec::new());
    }

    fn asks_for_sign_in(&self, ui: &mut Ui, task: bool, event: &mut Option<Event>) {
        let Some((request, app)) = self.sign_in() else {
            return;
        };
        let yolo = self.row.and_then(|row| row.yolo);
        let ask = SignInRequest {
            app: &app.name,
            opened: self.signing == Some(request.id.as_str()),
            yolo: !task && yolo.is_some_and(|yolo| yolo.enabled),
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

    fn question(&self, ui: &mut Ui, need: TerminalNeed, task: bool, event: &mut Option<Event>) {
        let there = self.row.is_some_and(|row| row.remote_terminal);
        let (text, detail) = if there {
            (terminal_need(self.agent, need, false), String::new())
        } else if need == TerminalNeed::Approval {
            let pending = format!("A command decision is pending on {}.", self.host.name);
            (pending, String::new())
        } else {
            (
                format!("Continue on {}", self.host.name),
                format!("{} is waiting for an answer there.", self.agent),
            )
        };
        let refusal = self.chat.refusal.as_ref().filter(|_| self.mine());
        let asked = refusal.map(|refusal| refusal.request.as_str());
        let opens = match (refusal, task) {
            (Some(_), _) => "Open session",
            (None, true) => "Open agent",
            (None, false) => "Open Terminal",
        };
        let question = TerminalQuestion {
            text: &text,
            detail: refusal.map_or(&*detail, |refusal| refusal.why.words()),
            problem: self.presses.trouble(asked).unwrap_or_default(),
            opens: there.then_some(opens),
            refuse: asked.map(|request| self.presses.decision(request).is_some()),
            queue: None,
            stop: self.stop(),
        };
        match question.show(ui, TOUCH) {
            Some(Asks::Open) => *event = Some(Event::Terminal),
            Some(Asks::Refuse) => {
                *event = refusal.map(|refusal| {
                    Event::Act(DeviceAction::Decide {
                        request: refusal.request.clone(),
                        approval: refusal.token.0.clone(),
                        allow: false,
                    })
                });
            }
            Some(Asks::Stop) => *event = Some(Event::Act(self.chat.stop(self.row))),
            Some(Asks::Queue) | None => {}
        }
    }
}

#[cfg(test)]
#[path = "view/tests.rs"]
mod tests;
