//! What the agent of the open request asks, and the way back for the answer.
//! It works the same for an agent here and for one on a paired computer.
use crate::launcher::refresh;
use crate::{chat::refresh::Reader, launcher::computers::Place};
use eframe::egui::Context;
use std::{
    collections::BTreeMap,
    path::Path,
    time::{Duration, Instant},
};
use togle_native_host::Client;
use togle_native_terminal::pages::today::{
    attention::Ears,
    heard::{Ask, Heard, Said, Wish},
};
use togle_session::{
    Action, Chat, ChatRequest, PairedChat, PairedChatAction, PairedChatPrompt, PairedChatRequest,
    Prompt, QuestionAnswer, Reply, SecretText, Session,
    whole::{self, Asked},
};

/// How often the open request is read again.
const EVERY: Duration = Duration::from_millis(1_200);
/// A paired computer has further to go.
const EVERY_PAIRED: Duration = Duration::from_secs(4);
const POLL: Duration = Duration::from_millis(200);
/// A computer that takes longer gets asked again.
const PATIENCE: Duration = Duration::from_secs(15);
/// How long an answered request stays away while the agent takes it in.
const SETTLES: Duration = Duration::from_secs(5);

/// What it takes to send an answer.
enum Way {
    Local {
        request: u64,
        question: Option<String>,
        /// Stands for the command that the page shows.
        mark: Option<String>,
    },
    /// With the proof that the other computer gave with this request.
    Paired(Option<SecretText>),
}

struct Sent {
    place: Place,
    request: String,
    at: Instant,
    /// A paired computer has not confirmed it yet.
    ticket: Option<u64>,
}

#[derive(Default)]
pub(super) struct Listener {
    place: Option<Place>,
    reader: Reader,
    /// The outstanding read of a paired computer.
    ticket: Option<(u64, Instant)>,
    rests: Option<Instant>,
    heard: BTreeMap<Place, (Heard, Option<Way>)>,
    sent: Option<Sent>,
    /// Why the last answer to this agent did not arrive.
    failed: Option<(Place, String)>,
}

impl Ears for Listener {
    fn heard(&self, place: &Place) -> Option<&Heard> {
        self.heard.get(place).map(|(heard, _)| heard)
    }

    fn trouble(&self, place: &Place) -> Option<&str> {
        let (failed, words) = self.failed.as_ref()?;
        (failed == place).then_some(words.as_str())
    }

    fn answered(&self, place: &Place) -> bool {
        self.sent.as_ref().is_some_and(|sent| {
            let ask = self.heard(place).and_then(|heard| heard.ask.as_ref());
            sent.place == *place
                && (sent.ticket.is_some() || sent.at.elapsed() < SETTLES)
                && ask.is_none_or(|ask| ask.request == sent.request)
        })
    }
}

impl Listener {
    /// Forgets agents that no request is about anymore.
    pub fn keep(&mut self, places: &[&Place]) {
        self.heard.retain(|place, _| places.contains(&place));
        if (self.failed.as_ref()).is_some_and(|(place, _)| !places.contains(&place)) {
            self.failed = None;
        }
    }

    fn take(&mut self, place: Place, news: (Heard, Option<Way>)) {
        let request = |heard: &Heard| heard.ask.as_ref().map(|ask| ask.request.clone());
        // What went wrong before says nothing about the next question.
        if self.heard(&place).map(request) != Some(request(&news.0))
            && self.trouble(&place).is_some()
        {
            self.failed = None;
        }
        self.heard.insert(place, news);
    }

    /// Reads what this agent says. The last words stay until there are new
    /// ones, and one that was just answered is read first.
    pub fn listen(
        &mut self,
        ctx: &Context,
        client: &mut Client,
        endpoint: &Path,
        sessions: &[Session],
        open: Option<&Place>,
    ) {
        let settling = self
            .sent
            .as_ref()
            .filter(|sent| sent.at.elapsed() < SETTLES);
        let place = settling.map(|sent| &sent.place).or(open).cloned();
        if self.place != place {
            self.ticket = None;
            self.rests = None;
            self.place.clone_from(&place);
        }
        let Some(place) = place else { return };
        if let Some(left) = self
            .rests
            .and_then(|until| until.checked_duration_since(Instant::now()))
        {
            ctx.request_repaint_after(left);
            return;
        }
        match &place {
            Place::Local(id) => {
                let row = sessions.iter().find(|row| row.id == *id && row.has_chat());
                let Some(row) = row else { return };
                self.reader.select(endpoint, client.generation(), row);
                if let Some(read) = self.reader.poll(ctx, 0) {
                    if let Ok(chat) = read {
                        self.take(place, local(&chat));
                    }
                    self.rests = Some(Instant::now() + EVERY);
                }
            }
            Place::Paired { device, key } => {
                if let Some(chat) = self.read_paired(ctx, client, device, key) {
                    self.take(place, paired(&chat));
                }
            }
        }
    }

    fn read_paired(
        &mut self,
        ctx: &Context,
        client: &mut Client,
        device: &str,
        key: &str,
    ) -> Option<Box<PairedChat>> {
        ctx.request_repaint_after(POLL);
        let now = Instant::now();
        let Some((ticket, asked)) = self.ticket else {
            let read = Action::StartDeviceRead {
                device: device.into(),
                task: Some(key.into()),
                include_setup: true,
                rich_chat: true,
            };
            self.ticket = match refresh::call(client, read) {
                Ok(Reply::DeviceReadTicket(ticket)) => Some((ticket, now)),
                _ => None,
            };
            if self.ticket.is_none() {
                self.rests = Some(now + EVERY_PAIRED);
            }
            return None;
        };
        let reply = refresh::call(client, Action::DeviceRead { ticket });
        if matches!(reply, Ok(Reply::DeviceReadPending)) && asked.elapsed() < PATIENCE {
            return None;
        }
        self.ticket = None;
        self.rests = Some(now + EVERY_PAIRED);
        match reply {
            Ok(Reply::PairedChat(chat)) => Some(chat),
            _ => None,
        }
    }

    /// Sends an answer. The request leaves the page at once.
    pub fn answer(&mut self, client: &mut Client, place: &Place, said: Said) {
        let sent = self.send(client, place, said);
        self.failed = sent.err().map(|words| (place.clone(), words));
    }

    fn send(&mut self, client: &mut Client, place: &Place, said: Said) -> Result<(), String> {
        let gone = || "The agent no longer asks this.".to_owned();
        let (heard, way) = self.heard.get(place).ok_or_else(gone)?;
        let (ask, way) = heard.ask.as_ref().zip(way.as_ref()).ok_or_else(gone)?;
        let action = action(place, ask, way, said).ok_or_else(gone)?;
        let request = ask.request.clone();
        let ticket = match client.call(action) {
            Ok(Reply::Ok | Reply::Queued) => None,
            Ok(Reply::DeviceChatTicket { ticket, .. }) => Some(ticket),
            Ok(Reply::Error(error)) => return Err(error),
            _ => return Err("Togle could not send the answer. Open the agent to check.".into()),
        };
        self.sent = Some(Sent {
            place: place.clone(),
            request,
            at: Instant::now(),
            ticket,
        });
        self.rests = None;
        self.ticket = None;
        Ok(())
    }

    /// Follows the last answer on its way to a paired computer.
    pub fn settle(&mut self, ctx: &Context, client: &mut Client) {
        let Some(sent) = &mut self.sent else { return };
        ctx.request_repaint_after(POLL);
        let Some(ticket) = sent.ticket else {
            if sent.at.elapsed() >= SETTLES {
                self.sent = None;
            }
            return;
        };
        let words = match client.call(Action::DeviceRead { ticket }) {
            Ok(Reply::DeviceReadPending) if sent.at.elapsed() < PATIENCE => return,
            Ok(Reply::Ok | Reply::Queued) => {
                sent.ticket = None;
                sent.at = Instant::now();
                return;
            }
            Ok(Reply::Error(error)) => error,
            _ => "The computer did not confirm the answer. Open the agent to check.".into(),
        };
        self.failed = self.sent.take().map(|sent| (sent.place, words));
    }
}

fn action(place: &Place, ask: &Ask, way: &Way, said: Said) -> Option<Action> {
    let words = ask.takes(said)?.to_owned();
    let allow = said == Said::Approve;
    match (place, way) {
        (
            &Place::Local(session),
            Way::Local {
                request,
                question,
                mark,
            },
        ) => Some(match said {
            Said::Choice(_) => Action::CodexAnswer {
                session,
                request: *request,
                answers: vec![(question.clone()?, words)],
            },
            Said::Approve | Said::Deny => Action::CodexDecide {
                session,
                request: *request,
                allow,
                always: false,
                mark: mark.clone(),
            },
        }),
        (Place::Paired { device, key }, Way::Paired(token)) => {
            let request = ask.request.clone();
            let request = match (said, token.clone()) {
                (Said::Choice(_), Some(token)) => PairedChatAction::Answer(QuestionAnswer {
                    request,
                    token,
                    text: words,
                }),
                (Said::Choice(index), None) => PairedChatAction::Choice { request, index },
                (Said::Approve | Said::Deny, token) => PairedChatAction::Decide {
                    request,
                    approval: token?,
                    allow,
                },
            };
            Some(Action::StartDeviceChatAction {
                device: device.clone(),
                task: key.clone(),
                request,
            })
        }
        _ => None,
    }
}

fn local(chat: &Chat) -> (Heard, Option<Way>) {
    if let Some(request) = chat.pending.first() {
        return local_request(request);
    }
    let messages = chat.messages.iter();
    let messages = messages.map(|message| (message.user, message.text.as_str()));
    (Heard::reply(messages, chat.asks.is_some()), None)
}

fn paired(chat: &PairedChat) -> (Heard, Option<Way>) {
    if let Some(request) = chat.pending.first() {
        return paired_request(request);
    }
    if let Some(refusal) = &chat.refusal {
        let request = refusal.request.clone();
        let heard = Heard::part(request, "It waits for an approval.", refusal.why, true);
        return (heard, Some(Way::Paired(Some(refusal.token.clone()))));
    }
    let messages = chat.messages.iter();
    let messages = messages.map(|message| (message.user, message.text.as_str()));
    (Heard::reply(messages, chat.asks.is_some()), None)
}

fn local_request(request: &ChatRequest) -> (Heard, Option<Way>) {
    let name = request.id.to_string();
    let (heard, question, mark) = match &request.prompt {
        Prompt::Questions { questions } => {
            let first = questions.first();
            let text = first.map_or("", |first| first.text.as_str());
            // Several questions go out together, and a secret has its field.
            let listed = match questions.as_slice() {
                [only] if !only.secret && !only.options.is_empty() => Some(only),
                _ => None,
            };
            let choices = listed.map(|only| only.options.clone());
            let heard = Heard::question(name, text, choices);
            (heard, listed.map(|only| only.id.clone()), None)
        }
        Prompt::Command { deny, details, .. } => {
            let wish = Wish {
                asks: Asked::of(&request.prompt).unwrap_or_default(),
                reason: details.reason.as_deref().unwrap_or_default(),
                unseen: whole::command(&request.prompt).err(),
                deny: *deny,
            };
            (Heard::wish(name, &wish), None, details.mark.clone())
        }
    };
    let way = Way::Local {
        request: request.id,
        question,
        mark,
    };
    (heard, Some(way))
}

fn paired_request(request: &PairedChatRequest) -> (Heard, Option<Way>) {
    let name = request.id.clone();
    let (asks, approval) = match &request.prompt {
        PairedChatPrompt::Question {
            question,
            choices,
            answer,
        } => {
            let token = answer.as_ref();
            let token = token.filter(|token| QuestionAnswer::offered(&request.id, token));
            let heard = Heard::question(name, question, Some(choices.clone()));
            return (heard, Some(Way::Paired(token.cloned())));
        }
        PairedChatPrompt::Command {
            command,
            folder,
            approval,
            danger,
            connector,
            note,
        } => {
            let asks = Asked {
                command,
                folder,
                files: &[],
                connector: connector.as_deref(),
                danger: danger.as_deref(),
                note: note.as_deref(),
            };
            (asks, approval)
        }
        PairedChatPrompt::Edit {
            files,
            folder,
            approval,
            danger,
        } => {
            let asks = Asked {
                folder,
                files,
                danger: danger.as_deref(),
                ..Asked::default()
            };
            (asks, approval)
        }
    };
    let wish = Wish {
        asks,
        deny: true,
        ..Wish::default()
    };
    let way = Way::Paired(Some(approval.clone()));
    (Heard::wish(name, &wish), Some(way))
}

#[cfg(test)]
mod tests;
