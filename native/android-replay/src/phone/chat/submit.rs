//! What happens after a press in a conversation. A press goes out as soon as
//! no other request runs, and before anything that this phone reads by itself.
use super::{
    super::{ChatDraft, DRAFT_LIMIT, Operation, OutgoingReply, Phone, chat_draft, picture::Viewer},
    outbox::{Go, Job, Press},
    view::Event,
};
use crate::foreground;
use anyhow::{Context as _, Result, ensure};
use eframe::egui::{Context, OpenUrl};
use std::time::{Duration, Instant};
use togle_native_reach::{DeviceAction, DeviceChat};

impl Phone {
    /// Does what someone pressed.
    pub(super) fn chat_pressed(&mut self, ctx: &Context, frame: &eframe::Frame, event: Event) {
        let open = self.contact.of();
        let Some((host, session)) = open.map(|(host, task)| (host.to_owned(), task.to_owned()))
        else {
            return;
        };
        self.error = None;
        // A reply can wait here before this phone read the conversation once.
        match event {
            Event::Send => {
                if let Err(error) = self.send_draft(&host) {
                    self.error = Some(error.to_string());
                }
            }
            Event::Queue => {
                if let Err(error) = self.queue_draft(&host, &session) {
                    self.outbox.complain(&host, &session, error.to_string());
                }
            }
            Event::Unqueue(id) => self.remove_queued(&id),
            Event::SignIn { request, page } => {
                ctx.open_url(OpenUrl::new_tab(page));
                self.signing = Some(request);
            }
            event => self.pressed_in(ctx, frame, event, host),
        }
        if self.outbox.next().is_some() || self.picture.is_some() {
            self.pictures.give_way();
        }
        self.next_request();
        ctx.request_repaint();
    }

    /// The presses that need the conversation itself.
    fn pressed_in(&mut self, ctx: &Context, frame: &eframe::Frame, event: Event, host: String) {
        let Some(chat) = self.chat.as_ref() else {
            return;
        };
        match event {
            Event::Send | Event::Queue | Event::Unqueue(_) | Event::SignIn { .. } => {}
            Event::Act(action) => {
                let press = Press::new(host, chat, Job::Act(action), foreground::generation());
                self.outbox.add(press);
            }
            Event::Again(id) => self.send_again(host, &id),
            Event::Forget(id) => self.forget_reply(&id),
            Event::Earlier => self.history.want(),
            Event::Picture { name, id } => self.picture = Some(Viewer::new(host, chat, name, id)),
            Event::Image(action) => {
                self.outbox.calm();
                let task = chat.task.clone();
                if let Err(error) = self.compose_picture(ctx, frame, host, task, action) {
                    self.error = Some(error.to_string());
                }
            }
            Event::Terminal => {
                self.open_after_chat = Some((host, chat.task.clone(), Instant::now()));
            }
        }
    }

    /// Saves the draft a moment after the last change.
    pub(super) fn draft_edited(&mut self, ctx: &Context) {
        self.drafts_changed = Some(Instant::now());
        ctx.request_repaint_after(Duration::from_millis(300));
    }

    /// The draft leaves the box and stands in the conversation from now on.
    fn send_draft(&mut self, host: &str) -> Result<()> {
        let chat = self.chat.as_ref().context("Open the conversation first.")?;
        let task = chat.draft_key();
        let key = (host.to_owned(), task.clone());
        let draft = self.drafts.get(&key).cloned().unwrap_or_default();
        let press = |job| Press::new(host.to_owned(), chat, job, foreground::generation());
        let pictures = self.picture_drafts.as_ref();
        if let Some(picture) = pictures.and_then(|pictures| pictures.get(host, &task)) {
            // Its message stays in the box until the picture is there.
            let instance = picture.instance.clone();
            self.outbox.add(press(Job::Picture { draft, instance }));
            return Ok(());
        }
        let open = self.outgoing.iter();
        let open = open.filter(|reply| !reply.queued && !reply.held).count();
        ensure!(
            open < DRAFT_LIMIT,
            "Review an earlier reply before sending again."
        );
        let sent = ChatDraft {
            text: draft.text.trim().to_owned(),
            quote: draft.quote,
        };
        let action = DeviceAction::reply_with_quote(sent.text.clone(), sent.quote.clone())?;
        let mut reply = OutgoingReply {
            host: host.to_owned(),
            task,
            session: Some(chat.task.clone()),
            known: chat_draft::same_words(&chat.activity, &sent.words()).collect(),
            draft: sent,
            ..OutgoingReply::default()
        };
        if let DeviceAction::Send { id, at, .. } = &action {
            reply.id.clone_from(id);
            reply.at = Some(*at);
            reply.first_try = true;
        }
        let press = press(Job::Act(action));
        let draft = self.drafts.remove(&key);
        self.outgoing.push(reply);
        if !self.checkpoint_drafts() {
            self.outgoing.pop();
            self.drafts.extend(draft.map(|draft| (key, draft)));
            anyhow::bail!("Could not save this reply on the phone. The draft is still open.");
        }
        self.outbox.add(press);
        Ok(())
    }

    /// Someone wants a message to go out once more.
    fn send_again(&mut self, host: String, id: &str) {
        let Some(chat) = self.chat.as_ref().filter(|_| !self.outbox.sends(id)) else {
            return;
        };
        let key = chat.draft_key();
        let mut sent = self.outgoing.iter();
        let index = sent.position(|reply| reply.belongs_to(&host, &key) && reply.id == id);
        let Some(index) = index else {
            return;
        };
        let before = self.outgoing[index].clone();
        let Some(action) = self.outgoing[index].again(chat) else {
            return;
        };
        let press = Press::new(host, chat, Job::Act(action), foreground::generation());
        // Its new ID has to outlive the app. Without it a restart would offer
        // to send the reply a second time.
        if before.held && !self.checkpoint_drafts() {
            self.outgoing[index] = before;
            return;
        }
        self.outbox.add(press);
    }

    /// Takes a message off the screen for good.
    fn forget_reply(&mut self, id: &str) {
        self.outgoing.retain(|reply| reply.id != id);
        let mut receipts = self.chat.iter().flat_map(|chat| &chat.receipts).flatten();
        if receipts.any(|receipt| receipt.id == id) {
            chat_draft::dismiss(&mut self.dismissed, id);
        }
        self.checkpoint_drafts();
    }

    /// The press that waits longest goes first.
    pub(in crate::phone) fn next_request(&mut self) {
        if self.resume_view.is_some() {
            return;
        }
        if let Some(press) = self.outbox.next() {
            self.needs_connection(&press.host);
        }
        while self.pending.is_none()
            && let Some(press) = self.outbox.next()
        {
            let here = self.active.as_ref() == Some(&press.host);
            let open = self.chat.as_ref();
            let open = open.filter(|chat| here && chat.task == press.task);
            let settled = !self.needs_refresh;
            match press.may_go(open, settled, foreground::generation()) {
                Go::Now => self.start_press(open.is_some()),
                Go::Never(problem) => {
                    let unsent = self.outbox.refuse_next(problem);
                    self.unsent(unsent);
                }
                Go::Later => break,
            }
        }
        if self.pending.is_none()
            && let Some((host, chat)) = self.active.as_ref().zip(self.chat.as_ref())
            && let Some(cursor) = self.history.next(chat)
        {
            let task = chat.task.clone();
            self.run_quietly(Operation::EarlierChat(host.clone(), task, cursor));
        }
    }

    /// Answers what an agent asks from a page that lists it.
    pub(in crate::phone) fn answer_listed(
        &mut self,
        host: String,
        task: String,
        action: DeviceAction,
    ) {
        let press = Press::listed(host, task, action, foreground::generation());
        self.outbox.add(press);
        self.next_request();
    }

    fn start_press(&mut self, open: bool) {
        let Some(press) = self.outbox.start() else {
            return;
        };
        let (host, task) = (press.host.clone(), press.task.clone());
        match &press.job {
            Job::Act(action) => {
                let conversation = press.conversation.clone();
                let action = action.clone();
                self.needs_refresh |= open;
                self.run_quietly(Operation::Act(host.clone(), task, conversation, action));
                if self.pending.is_none() {
                    let unsent = self.outbox.lost(&host);
                    self.unsent(unsent);
                }
                if !open {
                    // Coming back to the app does not reopen what someone left.
                    self.view_request = None;
                }
            }
            Job::Picture { .. } => {
                let press = self.outbox.uploads();
                let Some(Job::Picture { draft, instance }) = press.map(|press| press.job) else {
                    return;
                };
                if let Err(error) = self.submit_picture(&host, &task, draft, &instance) {
                    self.outbox.complain(&host, &task, error.to_string());
                }
            }
        }
    }

    /// A request of the conversation on the screen. The page stays as it is
    /// meanwhile, with what it said about an earlier problem.
    pub(in crate::phone) fn run_quietly(&mut self, operation: Operation) {
        let error = self.error.take();
        self.run(operation);
        self.refresh_in_background = self.pending.is_some();
        if self.error.is_none() {
            self.error = error;
        }
    }

    /// The computer took the press that ran, or said no with a `problem`.
    pub(in crate::phone) fn press_answered(&mut self, problem: Option<String>) {
        // The next report shows what became of it.
        self.last_chat_check = None;
        let Some((id, problem)) = self.outbox.answered(problem) else {
            return;
        };
        let Some(index) = self.outgoing.iter().position(|reply| reply.id == id) else {
            return;
        };
        if self.outgoing[index].queued {
            self.queued_answered(index, problem);
            return;
        }
        let reply = &mut self.outgoing[index];
        reply.acknowledged = problem.is_none();
        reply.taken = reply.acknowledged.then(Instant::now);
        reply.problem = problem;
        self.checkpoint_drafts();
    }

    /// A report of the conversation that is open, or that opens now.
    pub(in crate::phone) fn receive_chat(&mut self, host: &str, chat: DeviceChat) {
        self.open_conversation(host, &chat.task);
        self.last_chat_check = Some(Instant::now());
        self.bind_chat_drafts(&chat);
        self.reconcile_outgoing(host, &chat);
        self.reconcile_picture(&chat);
        self.outbox.follow(host, &chat);
        self.contact.answered();
        self.agents.answered(host);
        match &mut self.chat {
            Some(last) => self.history.follow(last, &chat),
            None => self.history = Default::default(),
        }
        chat.update_session(&mut self.tasks);
        let lines = self.history.lines().iter().chain(&chat.activity);
        self.pictures.follow(host, &chat, lines);
        self.chat = Some(chat);
        self.needs_refresh = false;
    }
}
