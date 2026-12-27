//! The conversation with an agent of a paired computer on the page of its
//! task. The page draws it, and here stands what its parts mean over there.
use super::{ChatPane, Pressed, Report, again};
use crate::tasks::{About, Answered, REPLY_HINT};
use eframe::egui::{Id, Ui};
use togle_native_terminal::{
    lend,
    pages::tasks::{self as page, Conversation, Foot, Remark, Spoken, TasksAction},
    ui::{
        Earlier, MessageAction, Ticks, foot_note, foot_problem,
        typing::{press_talk, talk},
    },
};
use togle_session::{ChatMeta, PairedChatAction, PairedChatMessage, PairedChatPrompt, PairedQueue};

/// The key of a message. An older host sends no cursor, so its rows are known
/// by their place.
fn key(index: usize, row: &PairedChatMessage) -> String {
    row.cursor
        .clone()
        .unwrap_or_else(|| format!("message {index}"))
}

/// A reply that left this computer, with words of its own.
struct Sent {
    key: String,
    text: String,
    ticks: Ticks,
    /// The last one. Someone can say that they read about it.
    dismiss: bool,
}

/// What was said so far.
struct Past<'a> {
    earlier: Earlier,
    /// What someone asked for. The device doesn't send it all the time.
    older: &'a [PairedChatMessage],
    latest: &'a [PairedChatMessage],
}

/// A question goes into the conversation, with its answers below it.
struct Asked {
    request: String,
    question: String,
    choices: Vec<String>,
}

impl ChatPane<'_> {
    /// Hands the conversation to `draw`, which puts it on the page of its task
    /// and returns what someone pressed there.
    pub fn on_page(
        mut self,
        ui: &mut Ui,
        field: Id,
        about: About<'_>,
        draw: impl FnOnce(&mut Ui, Conversation<'_>) -> Vec<TasksAction>,
    ) -> (Pressed, Answered) {
        let earlier = self.chat.history.state(&self.chat.view);
        // The parts of the page borrow these while the foot changes the rest.
        lend::part(
            &mut self,
            |pane| &mut pane.chat.history,
            |pane, history| {
                lend::part(
                    pane,
                    |pane| &mut pane.chat.view.messages,
                    |pane, messages| {
                        let past = Past {
                            earlier,
                            older: history.messages(),
                            latest: messages,
                        };
                        pane.draw_page(ui, field, about, past, draw)
                    },
                )
            },
        )
    }

    fn draw_page(
        &mut self,
        ui: &mut Ui,
        field: Id,
        about: About<'_>,
        past: Past<'_>,
        draw: impl FnOnce(&mut Ui, Conversation<'_>) -> Vec<TasksAction>,
    ) -> (Pressed, Answered) {
        let mut pressed = Pressed::default();
        let fresh = self.fresh();
        let asked = self.asked();
        let Past {
            earlier,
            older,
            latest,
        } = past;
        let sent = self.sent();
        let rows = || older.iter().chain(latest).enumerate();

        let mut thread = page::Thread::new(earlier, about.first, self.can_quote(), about.small);
        let opening = rows().next().map(|(_, row)| row);
        let brief = opening
            .filter(|row| row.user && row.sender.is_none() && earlier == Earlier::Complete)
            .and_then(|row| row.meta.brief(&row.text, false));
        for (index, row) in rows().skip(usize::from(brief.is_some())) {
            thread.add(
                ui,
                Spoken {
                    key: key(index, row),
                    me: row.user,
                    sender: row.sender.as_deref(),
                    text: &row.text,
                    meta: row.meta,
                    ticks: row.meta.into(),
                    pictures: None,
                    remark: None,
                },
            );
        }
        for row in &sent {
            thread.add(
                ui,
                Spoken {
                    key: row.key.clone(),
                    me: true,
                    sender: None,
                    text: &row.text,
                    meta: ChatMeta::default(),
                    ticks: row.ticks,
                    pictures: None,
                    remark: self.remark(row),
                },
            );
        }
        let last = latest.last().filter(|row| !row.user);
        let repeats = |asked: &Asked| {
            last.is_some_and(|row| row.text.trim().ends_with(asked.question.trim()))
        };
        if let Some(asked) = asked.as_ref().filter(|asked| !repeats(asked)) {
            thread.add(
                ui,
                Spoken {
                    key: format!("question {}", asked.request),
                    me: false,
                    sender: None,
                    text: &asked.question,
                    meta: ChatMeta::default(),
                    ticks: Ticks::Taken,
                    pictures: None,
                    remark: None,
                },
            );
        }
        let view = &self.chat.view;
        let silent = thread.is_empty() && brief.is_none() && view.pending.is_empty();
        match self.report {
            Report::Reading if silent => thread.note("Reading the conversation…"),
            Report::Current if silent && !view.working => thread.note("Nothing yet."),
            _ => {}
        }

        let working = fresh && view.working && !about.done;
        let answered = sent.is_empty() && last.is_some();
        let sends = sent.iter().any(|row| row.ticks == Ticks::Waiting);
        let progress = page::work(working, view.progress.as_deref(), answered)
            .or_else(|| (fresh && sends).then(|| "Sending…".to_owned()));
        let sending = self.chat.sending;
        let choices = asked
            .as_ref()
            .map(|asked| (asked.choices.clone(), !sending));

        let writes = !self.reopens() && (self.writes() || !fresh && self.keeps());
        if writes && (about.focus || std::mem::take(&mut self.chat.focus_reply)) {
            ui.memory_mut(|memory| memory.request_focus(field));
        }
        let before = self.chat.local.draft.clone();
        let mut text = before.clone();
        let voice = talk(ui.ctx());
        let quoting = self.chat.local.quote.clone().filter(|_| writes);
        let dropped = quoting.is_some() && page::unquotes(ui, field);
        let quoting = quoting.filter(|_| !dropped);
        let stale = quoting.as_ref().is_some_and(|quote| {
            let said = rows().map(|(_, row)| row).filter(|row| !row.user);
            let more = earlier != Earlier::Complete;
            !page::still_said(ui, said.map(|row| row.text.as_str()), more, quote)
        });
        let (mut reply, means, problem) = if writes {
            let rules = self.rules(true, voice.as_ref());
            let (reply, means, problem) = page::reply(ui, field, REPLY_HINT, rules, &mut text);
            (Some(reply), means, problem)
        } else {
            Default::default()
        };
        if let Some(reply) = &mut reply {
            page::answers_to(reply, quoting.as_ref(), stale);
        }
        let warning = match self.report {
            Report::Unavailable(problem) => Some(problem.to_owned()),
            _ => None,
        };
        let needed = self.has_above(asked.is_some(), writes);
        let above = needed.then(|| {
            let (pane, pressed) = (&mut *self, &mut pressed);
            let skips = usize::from(asked.is_some());
            Box::new(move |ui: &mut Ui| pane.above(ui, skips, writes, pressed)) as page::Slot<'_>
        });
        let shown = Conversation {
            text: match about.notes.trim() {
                "" => brief.unwrap_or_default().trim().to_owned(),
                notes => notes.to_owned(),
            },
            turns: thread.turns(),
            choices: choices.unwrap_or_default(),
            progress,
            warning,
            foot: (above.is_some() || reply.is_some()).then_some(Foot {
                above,
                reply,
                problem,
            }),
        };
        let actions = draw(ui, shown);

        let written = means.of(&actions);
        let written = written.filter(|&action| !(stale && action == MessageAction::Send));
        if dropped {
            self.chat.local.quote = None;
        }
        let mut rest = Vec::new();
        for action in actions {
            if page::unfold(ui.ctx(), &action) {
                continue;
            }
            let said = |name: &str| rows().find(|(index, row)| key(*index, row) == name);
            match action {
                TasksAction::Copy(key) => {
                    if let Some((_, row)) = said(&key) {
                        ui.ctx().copy_text(row.text.clone());
                    }
                }
                TasksAction::Unquote => self.chat.local.quote = None,
                TasksAction::Quote(key) => {
                    let quote = said(&key).and_then(|(_, row)| page::quote(ui, &row.text));
                    if let Some(quote) = quote {
                        self.chat.local.quote = Some(quote);
                        self.chat.focus_reply = true;
                    }
                }
                TasksAction::Choose(index) => {
                    pressed.action = asked.as_ref().map(|asked| PairedChatAction::Choice {
                        request: asked.request.clone(),
                        index,
                    });
                }
                TasksAction::Earlier => pressed.earlier = true,
                TasksAction::Remark(key, index) => {
                    let row = sent.iter().find(|row| row.key == key);
                    match (index, self.terminal) {
                        (0, true) => pressed.terminal = true,
                        _ => pressed.forget = row.is_some_and(|row| row.dismiss),
                    }
                }
                TasksAction::Send | TasksAction::Stop | TasksAction::Tool(_) => {}
                other => rest.push(other),
            }
        }
        // A press can have put the saved draft back.
        if text != before {
            self.chat.local.draft = text;
        }
        match written {
            Some(MessageAction::Send) => {
                pressed.action = Some(PairedChatAction::Send {
                    text: self.chat.local.draft.clone(),
                    quote: self.chat.local.quote.clone(),
                });
            }
            Some(MessageAction::Stop) => pressed.action = Some(self.stop()),
            Some(MessageAction::Talk) => press_talk(ui.ctx(), field),
            _ => {}
        }
        if pressed.forget {
            self.forget();
        }
        let answered = Answered {
            actions: rest,
            sent: matches!(
                pressed.action,
                Some(
                    PairedChatAction::Send { .. }
                        | PairedChatAction::Choice { .. }
                        | PairedChatAction::Answer(_)
                )
            ),
            terminal: pressed.terminal,
            focused: writes && about.focus,
        };
        (pressed, answered)
    }

    /// A question that holds the turn. The agent works on beside any other,
    /// which has a card with a field of its own over the reply box.
    fn asked(&self) -> Option<Asked> {
        let first = self.chat.view.pending.first().filter(|_| self.fresh())?;
        match &first.prompt {
            PairedChatPrompt::Question {
                question,
                choices,
                answer: None,
            } => Some(Asked {
                request: first.id.clone(),
                question: question.clone(),
                choices: choices.clone(),
            }),
            _ => None,
        }
    }

    fn sent(&self) -> Vec<Sent> {
        let rows = self.outgoing().map(|row| Sent {
            key: format!("outgoing {}", row.id),
            text: row.text.to_owned(),
            ticks: row.ticks,
            dismiss: row.last && !self.chat.sending && !self.chat.check_send,
        });
        rows.collect()
    }

    /// What to know about a reply that may not have arrived.
    fn remark(&self, row: &Sent) -> Option<Remark> {
        if row.ticks != Ticks::Unconfirmed {
            return None;
        }
        let words = if self.terminal {
            "Delivery unconfirmed. Open the agent. If this exact reply is still in its draft, press Enter once."
        } else {
            "Delivery unconfirmed. Open the agent on a computer with access. If this exact reply is still in its draft, press Enter once."
        };
        let open = self.terminal.then_some("Open agent");
        let dismiss = row.dismiss.then_some("Dismiss");
        let buttons = open.into_iter().chain(dismiss);
        Some(Remark {
            words: words.to_owned(),
            buttons: buttons.map(str::to_owned).collect(),
        })
    }

    /// While its computer doesn't answer, this one keeps what someone writes.
    fn keeps(&self) -> bool {
        let view = &self.chat.view;
        view.can_send || view.conversation.is_none()
    }

    /// Nobody can write to it from here, and nothing else says why.
    fn only_reads(&self) -> bool {
        let view = &self.chat.view;
        self.fresh() && !self.reopens() && !view.can_send && view.asks.is_none()
    }

    /// Whether anything stands over the reply box.
    fn has_above(&self, asks: bool, writes: bool) -> bool {
        let chat = &self.chat;
        let view = &chat.view;
        let cards = view.pending.len() > usize::from(asks);
        let held = view.queue.as_ref().is_some_and(|q| !q.messages.is_empty());
        self.fresh() && (cards || view.asks.is_some() || held || !view.taken.is_empty())
            || self.reopens()
            || matches!(self.report, Report::Unavailable(_))
            || chat.notice.is_some()
            || view.draft_error.is_some()
            || chat.local.changed_scope
            || chat.draft_unsaved()
            || self.may_write() && self.is_full()
            || !writes && self.only_reads()
    }

    /// What stands over the reply box. `skips` leaves out the question that is
    /// a part of the conversation.
    fn above(&mut self, ui: &mut Ui, skips: usize, writes: bool, pressed: &mut Pressed) {
        ui.spacing_mut().item_spacing.y = 8.;
        if matches!(self.report, Report::Unavailable(_)) {
            pressed.refresh = again(ui);
        }
        if self.fresh() {
            lend::part(
                self,
                |pane| &mut pane.chat.local.answers,
                |pane, answers| {
                    for request in pane.chat.view.pending.iter().skip(skips) {
                        pane.request(ui, request, answers, pressed);
                    }
                },
            );
        }
        let reopens = self.reopens();
        if reopens {
            self.reopen(ui, pressed);
        }
        let problems = [&self.chat.notice, &self.chat.view.draft_error];
        for problem in problems.into_iter().flatten() {
            foot_problem(ui, problem);
        }
        self.recovery(ui);
        if self.fresh() {
            if !reopens {
                self.question(ui, pressed);
            }
            self.queue(ui, pressed);
        }
        if writes {
            if self.may_write() && self.is_full() {
                foot_note(ui, PairedQueue::FULL);
            }
        } else if self.only_reads() {
            self.read_only(ui);
        }
    }
}
