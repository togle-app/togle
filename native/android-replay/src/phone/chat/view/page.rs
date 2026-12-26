//! The conversation of an agent on the page of its session and on the page of
//! its task. The rules of the phone's chat say what can be done; this file
//! puts it where the page has it.
use super::*;
use std::cell::RefCell;
use togle_native_terminal::{
    pages::{
        choices::{About, Choice, choose},
        tasks::{self as page, Conversation, Remark, Spoken, TasksAction},
    },
    ui::{
        Earlier, Symbol, Ticks,
        thread::{attachments, attachments_width},
    },
    view,
};
use togle_session::ChatMeta;

/// The hint of the reply box under a task.
const HINT: &str = "Reply to task…";
const COPIED: &str = "Reply copied";

/// The page that a conversation shows on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::phone::chat) enum On {
    /// The page of its session.
    Session,
    /// The page of a task, and whether that is done.
    Task { done: bool },
}

/// What someone does with one message.
enum Act {
    Copy,
    Quote,
    Close,
}

/// The key of a message. An older host sends no cursor.
fn key(index: usize, row: &ChatLine) -> String {
    row.cursor
        .clone()
        .unwrap_or_else(|| format!("message {index}"))
}

/// What a message that did not arrive says below itself.
fn remark(own: &Own<'_>) -> Option<Remark> {
    let (words, buttons) = match own.reached {
        Reached::Unconfirmed => (
            "Delivery unconfirmed. Open the agent on a computer with access. If this exact reply is still in its draft, press Enter once.",
            vec!["Dismiss"],
        ),
        Reached::Failed(problem) if own.again => (problem, vec!["Try again", "Remove"]),
        Reached::Failed(problem) => (problem, vec!["Remove"]),
        _ => return None,
    };
    Some(Remark {
        words: words.to_owned(),
        buttons: buttons.into_iter().map(str::to_owned).collect(),
    })
}

fn ticks(reached: Reached<'_>) -> Ticks {
    match reached {
        Reached::Ticks(ticks) => ticks,
        Reached::Queued => Ticks::Queued,
        Reached::Unconfirmed | Reached::Failed(_) => Ticks::Unconfirmed,
    }
}

/// How far a message in the record of the agent got. An older host does not
/// say it, and what is in the record arrived.
fn recorded(row: &ChatLine) -> Ticks {
    if row.queued {
        Ticks::Queued
    } else if row.meta.delivery.is_none() {
        Ticks::Taken
    } else {
        row.meta.into()
    }
}

impl<'a> ChatPane<'a> {
    /// The question that stands in the conversation with its answers below it.
    /// Questions that need typing or a current token keep their own card.
    fn asked_in_words(&self) -> Option<(&'a DeviceRequest, &'a str, &'a [String])> {
        if self.sign_in().is_some() {
            return None;
        }
        self.requests().iter().find_map(|request| {
            let DevicePrompt::Question {
                question, choices, ..
            } = &request.prompt
            else {
                return None;
            };
            let answers = &choices[..choices.len().min(ANSWERS)];
            let open = !answers.is_empty()
                && request.answer_token().is_none()
                && self.presses.answer(&request.id).is_none()
                && self.presses.typed_answer(request).is_none();
            open.then_some((request, question.as_str(), answers))
        })
    }

    /// Why nothing that someone writes can go out, in the words of the design.
    fn unreachable_words(&self, foot: &Foot<'_>, task: bool) -> Option<String> {
        let name = self.host.name;
        match foot {
            Foot::Unavailable if self.contact.is_offline() => Some(format!(
                "{name} is offline. Your draft stays here until it reconnects."
            )),
            Foot::ReadOnly | Foot::RepliesOff => {
                let page = if task { "task" } else { "session" };
                Some(format!(
                    "This {page} is read only on this device. Your draft stays here."
                ))
            }
            _ => None,
        }
    }

    /// Hands the conversation to `draw`, which puts it on its page and returns
    /// what someone pressed there. Returns what the chat has to do and the
    /// presses that belong to the page.
    pub(in crate::phone::chat) fn on_page(
        &self,
        ui: &mut Ui,
        mut draft: Option<&mut ChatDraft>,
        on: On,
        draw: impl FnOnce(&mut Ui, Conversation<'_>) -> Vec<TasksAction>,
    ) -> (Shown, Vec<TasksAction>) {
        let task = on != On::Session;
        let done = on == On::Task { done: true };
        let field = field(self.host.id, self.key);
        let written = draft.as_ref().is_some_and(|draft| !draft.is_empty());
        let foot = if done {
            Foot::Nothing
        } else {
            self.foot(written || ui.memory(|memory| memory.has_focus(field)))
        };
        let can_quote = foot == Foot::Reply && self.chat.supports_quotes();
        let event = RefCell::new(None::<Event>);
        let own = self.own();
        // The request stands in the heading of a task. A session has none.
        let brief = self.brief().filter(|_| task);
        let earlier = self.history.state(self.chat);
        let unshared = self.contact.is_unshared();

        let first = match earlier {
            _ if unshared => Earlier::Complete,
            // The computer says itself why nothing came.
            Earlier::Failed => Earlier::Offered,
            earlier => earlier,
        };
        let mut thread = page::Thread::new(first, None, can_quote, true);
        if earlier == Earlier::Failed
            && let Some(problem) = self.history.problem().filter(|_| !unshared)
        {
            thread.note(problem);
        }
        if let Some(notice) = &self.chat.history_notice {
            thread.note(notice.clone());
        }
        let upgrade = self.row.and_then(DeviceTask::upgrade);
        if let Some(upgrade) = &upgrade {
            let host = self.host.name;
            thread.note(format!(
                "{upgrade} Open this session on your managing computer to update the agent on {host}. Your message hasn’t been resent."
            ));
        }
        // What its agent said last, while it shares nothing else.
        let words = self.chat.progress.as_deref().unwrap_or_default();
        let quiet = words.trim().is_empty() && self.rows().next().is_none();
        let last = self.row.and_then(DeviceTask::line);
        let last = last.filter(|_| quiet && upgrade.is_none() && !unshared);
        if let Some(last) = last {
            thread.note(last);
        }
        let opening = self.chat.opening().filter(|_| own.is_empty());
        let rows = self.rows().skip(usize::from(brief.is_some()));
        let rows = opening.into_iter().chain(rows).enumerate();
        for (index, row) in rows.filter(|_| !unshared) {
            let text = row.text.as_str();
            let blank = text.trim().is_empty();
            let me = match row.kind.as_str() {
                "you" if !blank || !row.attachments.is_empty() => true,
                "agent" if !blank || !row.meta.steps.is_empty() => false,
                "work" if !blank => {
                    thread.note(text);
                    continue;
                }
                _ => continue,
            };
            let pictures = (!row.attachments.is_empty()).then(|| {
                let event = &event;
                let id = Id::new(("task-pictures", index));
                let shown: Vec<_> = row
                    .attachments
                    .iter()
                    .map(|picture| Picture {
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
                    })
                    .collect();
                let wide = attachments_width(ui, &shown);
                let draw = move |ui: &mut Ui| {
                    if let Some(picture) = attachments(ui, id, &shown) {
                        *event.borrow_mut() = Some(Event::Picture {
                            name: picture.name.to_owned(),
                            id: picture.id.unwrap_or_default().to_owned(),
                        });
                    }
                };
                (wide, Box::new(draw) as page::Slot<'_>)
            });
            thread.add(
                ui,
                Spoken {
                    key: key(index, row),
                    me,
                    sender: row.sender.as_deref(),
                    text,
                    meta: row.meta,
                    ticks: recorded(row),
                    pictures,
                    remark: None,
                },
            );
        }
        for own in own.iter().filter(|_| !unshared) {
            thread.add(
                ui,
                Spoken {
                    key: own.id.to_owned(),
                    me: true,
                    sender: None,
                    text: &own.words,
                    meta: ChatMeta {
                        at: own.at,
                        ..ChatMeta::default()
                    },
                    ticks: ticks(own.reached),
                    pictures: None,
                    remark: remark(own),
                },
            );
        }
        for answer in self.answers() {
            thread.add(
                ui,
                Spoken {
                    key: format!("answer {}", answer.request),
                    me: true,
                    sender: None,
                    text: answer.words,
                    meta: ChatMeta::default(),
                    ticks: answer.ticks,
                    pictures: None,
                    remark: None,
                },
            );
        }
        let asked = self.asked_in_words();
        if let Some((request, question, _)) = asked {
            thread.add(
                ui,
                Spoken {
                    key: format!("question {}", request.id),
                    me: false,
                    sender: None,
                    text: question,
                    meta: ChatMeta::default(),
                    ticks: Ticks::Taken,
                    pictures: None,
                    remark: None,
                },
            );
        }
        let setup = self.row.and_then(DeviceTask::setup);
        if let Some(setup) = setup.filter(|_| self.contact.is_reachable()) {
            let host = self.host.name;
            thread.note(if setup == "model-provider" {
                format!(
                    "Run hermes model on {host} to connect a model provider, then send your request again."
                )
            } else {
                format!(
                    "Hermes could not build its terminal on {host}. Install Hermes with a prebuilt terminal, then start a new task."
                )
            });
        }
        let said = !thread.is_empty() || brief.is_some() || last.is_some();
        let progress = self.progress(!own.is_empty(), said).filter(|_| !done);
        let silent = !said
            && setup.is_none()
            && progress.is_none()
            && self.requests().is_empty()
            && self.chat.queue.is_none()
            && self.asks().is_none();
        if unshared {
            thread.note(UNSHARED);
        } else if silent && (self.contact.is_offline() || self.contact.is_outdated()) {
            thread.note(NOT_SAVED);
        } else if silent && self.contact.is_current() {
            thread.note("This agent hasn’t shared messages from this session.");
        }

        let choices = asked.map(|(_, _, answers)| (answers.to_vec(), self.mine()));
        // Someone who can't send may still write under a task. The draft stays
        // here. A session that only reads keeps the box for a draft.
        let writes = draft.is_some()
            && match foot {
                Foot::Reply => true,
                Foot::Unavailable | Foot::ReadOnly | Foot::RepliesOff => task || written,
                _ => false,
            };
        let warning = self.unreachable_words(&foot, task);
        let warning = warning.filter(|_| task || writes);
        let quotes = self.chat.supports_quotes();
        let queues = self.queues();
        let full = !queues && self.chat.queue.as_ref().is_some_and(PairedQueue::is_full);
        let before = draft.as_ref().map(|draft| draft.text.clone());
        let mut text = before.clone().unwrap_or_default();
        let quoting = draft.as_ref().and_then(|draft| draft.quote.clone());
        // Words that nobody said any more never go out.
        let stale = quoting.as_ref().is_some_and(|quote| {
            earlier == togle_native_terminal::ui::Earlier::Complete
                && !self.rows().any(|row| {
                    row.kind == "agent" && page::quote(ui, &row.text).as_ref() == Some(quote)
                })
        });
        let (mut reply, means, problem) = if writes {
            let quoted = quoting.is_some();
            let words = !text.trim().is_empty();
            let takes = if foot != Foot::Reply {
                false
            } else if queues {
                // Only words wait on this phone.
                self.image.is_none()
            } else {
                self.can_send() && !full && (self.image.is_none() || self.chat.native_image_upload)
            };
            let ready = takes && !stale && !self.presses.attaches() && (!quoted || quotes && words);
            let attaches = foot == Foot::Reply && self.can_attach && self.can_send() && !queues;
            let rules = ReplyBox {
                agent: self.agent,
                can_attach: attaches && self.chat.native_image_upload,
                attached: self.image.is_some() && foot == Foot::Reply,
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
            let hint = match on {
                On::Task { .. } => HINT.to_owned(),
                On::Session if rules.waits => "Queue a message".to_owned(),
                On::Session => format!("Message {}", self.agent),
            };
            let (reply, means, problem) = page::reply(ui, field, &hint, rules, &mut text);
            (Some(reply), means, problem)
        } else {
            Default::default()
        };
        if let Some(reply) = &mut reply {
            reply.length = page::length(reply.text, quoting.is_some());
            reply.quote = quoting.as_ref().map(|quote| page::Quoted {
                words: quote.as_str().to_owned(),
                stale,
            });
        }

        let others = self
            .requests()
            .iter()
            .filter(|request| asked.is_none_or(|(asks, _, _)| asks.id != request.id));
        let others: Vec<_> = others.collect();
        let trouble = self.presses.trouble(None);
        let note = (foot == Foot::Reply)
            .then(|| {
                let host = self.host.name;
                let silence = self.host.silence(self.contact).filter(|_| !queues);
                if let Some(silence) = silence {
                    Some(silence)
                } else if queues && self.image.is_some() {
                    Some("Remove the image to queue this reply.".to_owned())
                } else if quoting.is_some() && !quotes {
                    Some(format!(
                        "Update Togle on {host} or remove the quote to send."
                    ))
                } else if full {
                    Some(PairedQueue::FULL.to_owned())
                } else {
                    None
                }
            })
            .flatten();
        let room = draft.is_none() && foot == Foot::Reply;
        let needed = foot != Foot::Nothing
            && (foot != Foot::Reply
                || self.image.is_some()
                || trouble.is_some()
                || note.is_some()
                || room)
            || !others.is_empty()
            || self.queued().next().is_some()
            || self.went_out
            || self.chat.queue.is_some();
        let above = needed.then(|| {
            let (event, foot, note) = (&event, &foot, note.as_deref());
            Box::new(move |ui: &mut Ui| {
                let mut pressed = None;
                for request in others {
                    let token = request.answer_token().map(|token| &token.0);
                    ui.push_id((&request.id, token), |ui| {
                        self.request(ui, request, &mut pressed)
                    });
                }
                self.waiting(ui, &mut pressed);
                self.queue(ui, &mut pressed);
                if foot != &Foot::Nothing {
                    self.image(ui, &mut pressed);
                    if foot != &Foot::Reply {
                        self.instead(ui, foot, task, &mut pressed);
                    }
                }
                if let Some(trouble) = trouble.filter(|_| foot == &Foot::Reply) {
                    togle_native_terminal::ui::foot_problem(ui, trouble);
                }
                if let Some(note) = note {
                    togle_native_terminal::ui::foot_note(ui, note);
                }
                if room {
                    let full = "Send or clear a saved draft to make space.";
                    togle_native_terminal::ui::foot_note(ui, full);
                }
                if pressed.is_some() {
                    *event.borrow_mut() = pressed;
                }
            }) as page::Slot<'_>
        });
        let shown = Conversation {
            text: brief.unwrap_or_default().trim().to_owned(),
            turns: thread.turns(),
            choices: choices.unwrap_or_default(),
            progress: progress
                .filter(|(working, _)| *working)
                .map(|(_, words)| words.to_owned()),
            warning,
            foot: (above.is_some() || reply.is_some()).then_some(page::Foot {
                above,
                reply,
                problem,
            }),
        };
        let actions = draw(ui, shown);

        let mut result = Shown::default();
        if let (Some(draft), Some(before)) = (draft.as_deref_mut(), &before)
            && &text != before
        {
            draft.text = text;
            result.edited = true;
        }
        let mut event = event.into_inner();
        let options = Id::new(("task-message-options", self.host.id, self.key));
        let said = |name: &str| {
            let rows = self.rows().skip(usize::from(brief.is_some()));
            let opening = self.chat.opening().filter(|_| own.is_empty());
            let mut rows = opening.into_iter().chain(rows).enumerate();
            rows.find(|(index, row)| key(*index, row) == name)
                .map(|(_, row)| row)
        };
        let question =
            asked.map(|(request, question, _)| (format!("question {}", request.id), question));
        let written = means.of(&actions);
        let mut rest = Vec::new();
        for action in actions {
            if page::unfold(ui.ctx(), &action) {
                continue;
            }
            match action {
                TasksAction::Options(key) => {
                    ui.ctx().data_mut(|data| data.insert_temp(options, key));
                }
                TasksAction::Unquote => {
                    if let Some(draft) = draft.as_deref_mut() {
                        draft.quote = None;
                        result.edited = true;
                    }
                }
                TasksAction::Choose(index) => {
                    if let Some((request, _, _)) = asked {
                        event = Some(Event::Act(DeviceAction::Choice {
                            request: request.id.clone(),
                            index,
                        }));
                    }
                }
                TasksAction::Earlier => event = Some(Event::Earlier),
                TasksAction::Remark(key, index) => {
                    if let Some(own) = own.iter().find(|own| own.id == key) {
                        let again = own.again && matches!(own.reached, Reached::Failed(_));
                        event = Some(if again && index == 0 {
                            Event::Again(key)
                        } else {
                            Event::Forget(key)
                        });
                    }
                }
                TasksAction::Send | TasksAction::Stop | TasksAction::Tool(_) => {}
                other => rest.push(other),
            }
        }
        match written {
            Some(MessageAction::Attach) => event = Some(Event::Image(Compose::Pick)),
            Some(MessageAction::Send) if queues => event = Some(Event::Queue),
            Some(MessageAction::Send) if !stale => event = Some(Event::Send),
            Some(MessageAction::Stop) => event = Some(Event::Act(self.chat.stop(self.row))),
            _ => {}
        }
        if matches!(event, Some(Event::Send | Event::Queue)) {
            // What someone sent comes into view.
            rest.push(TasksAction::Latest);
        }

        // What someone can do with one message: copy it, and quote it while
        // this phone may send a reply.
        if let Some(chosen) = ui.ctx().data(|data| data.get_temp::<String>(options)) {
            let row = said(&chosen).filter(|row| row.kind == "agent");
            let words = row.map(|row| row.text.clone()).or_else(|| {
                let question = question.as_ref().filter(|(key, _)| *key == chosen);
                question.map(|(_, words)| (*words).to_owned())
            });
            let mut choices = vec![Choice::new(Symbol::Copy, "Copy", Act::Copy)];
            if can_quote && row.is_some() {
                choices.push(Choice::new(Symbol::Quote, "Quote", Act::Quote));
            }
            let about = About {
                title: "Message options",
                ..About::default()
            };
            let chosen = match &words {
                Some(_) => choose(ui.ctx(), options, about, choices, Act::Close),
                // The message is gone.
                None => Some(Act::Close),
            };
            let words = words.unwrap_or_default();
            match &chosen {
                Some(Act::Copy) => {
                    ui.ctx().copy_text(words);
                    let now = ui.input(|input| input.time);
                    ui.ctx()
                        .data_mut(|data| data.insert_temp(options.with("copied"), now));
                }
                Some(Act::Quote) => {
                    if let (Some(draft), Some(quote)) = (draft, page::quote(ui, &words)) {
                        draft.quote = Some(quote);
                        result.edited = true;
                        // The words that go with it come next.
                        ui.memory_mut(|memory| memory.request_focus(field));
                    }
                }
                Some(Act::Close) | None => {}
            }
            if chosen.is_some() {
                ui.ctx().data_mut(|data| data.remove::<String>(options));
                ui.ctx().request_repaint();
            }
        }
        let copied = options.with("copied");
        if let Some(at) = ui.ctx().data(|data| data.get_temp::<f64>(copied)) {
            if ui.input(|input| input.time) - at < 2.5 {
                view::toast(ui.ctx(), true, COPIED, None, ());
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(500));
            } else {
                ui.ctx().data_mut(|data| data.remove::<f64>(copied));
            }
        }
        result.event = event;
        (result, rest)
    }
}
