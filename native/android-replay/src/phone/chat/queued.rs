//! Replies that wait on this phone while their computer is away. Each
//! computer gets them in their order and one at a time.
use super::{
    super::{ChatDraft, OutgoingReply, Phone, agents::Agents, chat_draft::QUEUED, now},
    contact::Contact,
    outbox::{Again, Press, Unsent},
};
use crate::foreground;
use anyhow::{Result, ensure};
use eframe::egui::Context;
use std::{
    collections::{BTreeMap, BTreeSet},
    time::{Duration, Instant},
};
use togle_native_reach::{DeviceAction, DeviceChat};
use togle_native_terminal::ui::{QueuedReply, QueuedState};
use togle_session::Quote;

/// A computer refuses a message whose first try is older.
const LASTS: u64 = 24 * 60 * 60 * 1000;
/// The time to the next try after one that did not get through.
const RESTS: Duration = Duration::from_secs(5);
/// A computer that replies wait for is asked this often on every page.
const ASKS: Duration = Duration::from_secs(30);
/// How long a conversation says that its reply went out.
const SAYS: Duration = Duration::from_secs(30);
/// The longest reason that a computer can give.
const REASON: usize = 240;

const LEFT: &str = "The device is no longer accepting replies for this session.";
const EXPIRED: &str =
    "Delivery could not be confirmed. Check the conversation before sending again.";
const FULL: &str = "The reply queue is full. Remove a queued reply first.";
const SENDING: &str = "Wait for the reply to finish sending.";
const KEPT: &str = "Could not remove the queued reply.";

/// What a session does with a reply right now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Takes {
    Now,
    /// Nobody knows until its computer answers.
    Later,
    Never,
}

#[derive(Default)]
pub(in crate::phone) struct Queue {
    /// The computers that get a pause after a failed try.
    rests: BTreeMap<String, Instant>,
    /// The last conversation whose reply went out.
    sent: Option<(String, String, Instant)>,
    problem: Option<&'static str>,
}

impl Queue {
    fn rest(&mut self, host: &str) {
        self.rests.insert(host.to_owned(), Instant::now() + RESTS);
    }

    fn rests(&self, host: &str, now: Instant) -> bool {
        self.rests.get(host).is_some_and(|until| now < *until)
    }

    /// Whether the last reply to this conversation just went out.
    pub fn says_sent(&self, host: &str, key: &str) -> bool {
        self.sent
            .as_ref()
            .is_some_and(|(to, of, at)| to == host && of == key && at.elapsed() < SAYS)
    }

    pub fn problem(&self) -> Option<&'static str> {
        self.problem
    }
}

/// The reply that goes out now, and whether the list changed. One that waits
/// for its computer holds up the later ones to the same computer.
fn next(
    replies: &mut [OutgoingReply],
    wall: u64,
    takes: impl Fn(&OutgoingReply) -> Takes,
) -> (Option<usize>, bool) {
    let mut held = BTreeSet::new();
    let mut changed = false;
    for (index, reply) in replies.iter_mut().enumerate() {
        if !reply.waits() || held.contains(&reply.host) {
            continue;
        }
        let expired = reply.at.is_some_and(|at| wall.saturating_sub(at) >= LASTS);
        let problem = if expired {
            EXPIRED
        } else {
            match takes(reply) {
                Takes::Now => return (Some(index), changed),
                Takes::Later => {
                    held.insert(reply.host.clone());
                    continue;
                }
                Takes::Never => LEFT,
            }
        };
        reply.failed = Some(problem.to_owned());
        changed = true;
    }
    (None, changed)
}

/// The open conversation knows best. For every other one the last list of
/// its computer decides.
fn takes(
    agents: &Agents,
    contact: &Contact,
    chat: Option<&DeviceChat>,
    reply: &OutgoingReply,
    now: Instant,
) -> Takes {
    let session = reply.session.as_deref().unwrap_or_default();
    if contact.is_with(&reply.host, session) {
        return match chat.and_then(|chat| chat.can_send) {
            _ if contact.is_unshared() => Takes::Never,
            Some(true) if contact.is_current() => Takes::Now,
            Some(false) if contact.is_current() => Takes::Never,
            _ => Takes::Later,
        };
    }
    let Some(report) = agents.report(&reply.host, now) else {
        return Takes::Later;
    };
    let row = report.tasks.iter().find(|row| row.key == session);
    if row.is_some_and(|row| row.accepts_replies()) {
        Takes::Now
    } else {
        Takes::Never
    }
}

/// A reply that its computer may have stands before the ones that never left
/// this phone for it.
fn move_up(replies: &mut Vec<OutgoingReply>, index: usize) {
    let reply = replies.remove(index);
    let first = replies
        .iter()
        .position(|other| other.waits() && other.host == reply.host && other.at.is_none());
    replies.insert(first.unwrap_or(index).min(index), reply);
}

/// A computer's reason, cut to what the card shows.
fn reason(problem: String) -> String {
    problem.chars().take(REASON).collect()
}

impl Phone {
    /// Whether a reply may wait here for this session. The computer let this
    /// phone write there the last time it answered.
    pub(in crate::phone) fn may_queue(&self, host: &str, session: &str) -> bool {
        let open = self.chat.as_ref();
        let open = open.filter(|_| self.contact.is_with(host, session));
        self.account.is_some()
            && self.agents.takes_replies(host, session)
            && open.is_none_or(|chat| chat.can_send != Some(false))
    }

    /// The draft leaves the box and waits on this phone.
    pub(super) fn queue_draft(&mut self, host: &str, session: &str) -> Result<()> {
        let task = match &self.chat {
            Some(chat) => chat.draft_key(),
            None => session.to_owned(),
        };
        let queued = self.outgoing.iter().filter(|reply| reply.queued).count();
        ensure!(queued < QUEUED, FULL);
        let key = (host.to_owned(), task.clone());
        let draft = self.drafts.get(&key).cloned().unwrap_or_default();
        let sent = ChatDraft {
            text: draft.text.trim().to_owned(),
            quote: draft.quote,
        };
        let action = DeviceAction::reply_with_quote(sent.text.clone(), sent.quote.clone())?;
        let DeviceAction::Send { id, .. } = action else {
            anyhow::bail!("This reply could not be queued.");
        };
        let draft = self.drafts.remove(&key);
        self.outgoing.push(OutgoingReply {
            host: host.to_owned(),
            task,
            id,
            session: Some(session.to_owned()),
            queued: true,
            draft: sent,
            ..OutgoingReply::default()
        });
        self.queue.problem = None;
        if !self.checkpoint_drafts() {
            self.outgoing.pop();
            self.drafts.extend(draft.map(|draft| (key, draft)));
            anyhow::bail!("Could not queue this reply.");
        }
        Ok(())
    }

    /// Sends the next reply whose computer is back. What someone does right
    /// now needs the connection first, and an open terminal or Ask Geni would
    /// lose its own.
    pub(in crate::phone) fn send_waiting(&mut self, ctx: &Context) {
        if !self.outgoing.iter().any(OutgoingReply::waits) {
            return;
        }
        ctx.request_repaint_after(Duration::from_secs(1));
        let touched = ctx.input(|input| input.pointer.any_down() || input.pointer.any_released());
        let busy = self.pending.is_some()
            || self.resume_view.is_some()
            || self.outbox.next().is_some()
            || self.terminal_visible
            || self.geni.open;
        let Some(wall) = now().ok().filter(|_| !busy && !touched) else {
            return;
        };
        let now = Instant::now();
        let (agents, contact, chat) = (&self.agents, &self.contact, self.chat.as_ref());
        let queue = &self.queue;
        let (index, changed) = next(&mut self.outgoing, wall, |reply| {
            if queue.rests(&reply.host, now) {
                return Takes::Later;
            }
            takes(agents, contact, chat, reply, now)
        });
        let Some(index) = index else {
            if changed {
                self.checkpoint_drafts();
            }
            self.ask_for_waiting(now);
            return;
        };
        let reply = &mut self.outgoing[index];
        let first = reply.at.is_none();
        reply.at = reply.at.or(Some(wall));
        reply.first_try |= first;
        let host = reply.host.clone();
        let press = Press::kept(reply, foreground::generation());
        // The time of the first try has to outlive the app. Without it a
        // restart could send the reply twice.
        if (first || changed) && !self.checkpoint_drafts() {
            if first {
                self.outgoing[index].at = None;
            }
            self.queue.rest(&host);
            return;
        }
        if let Some(press) = press {
            self.outbox.follow_up(press);
            self.next_request();
            ctx.request_repaint();
        }
    }

    /// Only the page with the agents reads every computer by itself. The open
    /// conversation reads its own.
    fn ask_for_waiting(&mut self, now: Instant) {
        let replies = self.outgoing.iter().filter(|reply| {
            let session = reply.session.as_deref().unwrap_or_default();
            reply.waits() && !self.contact.is_with(&reply.host, session)
        });
        let hosts: BTreeSet<_> = replies.map(|reply| reply.host.clone()).collect();
        let asked = hosts
            .iter()
            .find_map(|host| self.agents.ask(host, ASKS, now));
        if let Some(host) = asked {
            self.refresh_agent_report(host);
        }
    }

    /// What became of a reply that did not reach its computer.
    pub(in crate::phone) fn unsent(&mut self, unsent: impl IntoIterator<Item = Unsent>) {
        let mut changed = false;
        for Unsent { id, problem, again } in unsent {
            let Some(index) = self.outgoing.iter().position(|reply| reply.id == id) else {
                continue;
            };
            let reply = &self.outgoing[index];
            if reply.held {
                continue;
            }
            let session = reply.session.as_deref().unwrap_or_default();
            let host = reply.host.clone();
            let waits = reply.queued || self.may_queue(&host, session);
            let reply = &mut self.outgoing[index];
            changed = true;
            reply.first_try &= again == Again::Unsent;
            if again == Again::Never && reply.queued {
                reply.failed = Some(reason(problem));
            } else if again == Again::Never || !waits {
                reply.problem = Some(problem);
            } else {
                if reply.first_try && !reply.queued {
                    reply.at = None;
                }
                reply.queued = true;
                reply.problem = None;
                self.queue.rest(&host);
                if self.outgoing[index].at.is_some() {
                    move_up(&mut self.outgoing, index);
                }
            }
        }
        if changed {
            self.checkpoint_drafts();
        }
    }

    /// Its computer took the reply at this place, or said no.
    pub(super) fn queued_answered(&mut self, index: usize, problem: Option<String>) {
        let reply = &mut self.outgoing[index];
        if let Some(problem) = problem {
            reply.failed = Some(reason(problem));
        } else {
            let (host, key) = (reply.host.clone(), reply.task.clone());
            let open = reply.session.as_deref();
            if open.is_some_and(|session| self.contact.is_with(&host, session)) {
                // The next report has it in the conversation.
                reply.queued = false;
                reply.acknowledged = true;
                reply.taken = Some(Instant::now());
            } else {
                self.outgoing.remove(index);
            }
            self.queue.sent = Some((host, key, Instant::now()));
        }
        self.checkpoint_drafts();
    }

    /// Someone does not want to send it any more.
    pub(in crate::phone) fn remove_queued(&mut self, id: &str) {
        self.queue.problem = None;
        if self.outbox.sends(id) {
            self.queue.problem = Some(SENDING);
            return;
        }
        let Some(index) = self.outgoing.iter().position(|reply| reply.id == id) else {
            return;
        };
        let reply = self.outgoing.remove(index);
        if !self.checkpoint_drafts() {
            self.outgoing.insert(index, reply);
            self.queue.problem = Some(KEPT);
        }
    }

    /// Someone signed out, or joined the group of another computer. What
    /// still waits goes with the account.
    pub(in crate::phone) fn discard_queued(&mut self) {
        if self.outgoing.iter().any(|reply| reply.queued) {
            self.outgoing.retain(|reply| !reply.queued);
            self.checkpoint_drafts();
        }
        self.queue = Queue::default();
    }
}

/// How the card shows a reply. `device` is the name of its computer.
pub(in crate::phone) fn queued_card<'a>(
    reply: &'a OutgoingReply,
    device: &'a str,
    sends: bool,
) -> QueuedReply<'a> {
    let state = match &reply.failed {
        Some(problem) => QueuedState::Failed(problem),
        None if sends => QueuedState::Sending,
        None => QueuedState::Waiting(device),
    };
    let quote = reply.draft.quote.as_ref();
    QueuedReply {
        text: &reply.draft.text,
        quote: quote.map(Quote::as_str),
        state,
    }
}

#[cfg(test)]
#[path = "queued/tests.rs"]
mod tests;
