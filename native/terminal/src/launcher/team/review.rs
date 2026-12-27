//! The review of messages before they go to linked agents, or of one agent's
//! result before it goes to another.
use super::{Launcher, Then, Waiting, far, heard, key_of, key_text};
use crate::launcher::refresh::Watch;
use eframe::egui::Context;
use std::time::Duration;
use togle_native_terminal::{
    lend,
    pages::team::{
        editor,
        review::{self, ReviewAction},
    },
    ui::AgentMark,
};
use togle_session::{Action, team as wire};

/// How often the review is checked against what happened since it opened.
const CHECK: Duration = Duration::from_secs(1);

const NOBODY: &str = "Select at least one agent.";

/// The Geni session and the words that wait in the field below its chat.
pub(super) type Draft = ((Option<String>, u64), String);

struct Row {
    agent: wire::Agent,
    chosen: bool,
    /// What the host proposed, and what the field says now.
    proposed: String,
    text: String,
}

pub(super) struct Review {
    /// The computer that keeps the session, unless that is this one.
    device: Option<String>,
    lead: u64,
    only: Option<wire::Key>,
    from: Option<wire::Key>,
    /// The words that the review was made from.
    request: String,
    /// The words came from the field below the chat.
    drafted: bool,
    ticket: String,
    source: Option<wire::Agent>,
    rows: Vec<Row>,
    /// Why it can't go out, and whether a new review helps.
    problem: Option<(String, bool)>,
    checks: Watch,
    /// The messages are on their way.
    sending: bool,
    /// Someone closed the dialog meanwhile. It shows again when they did not
    /// go out.
    closed: bool,
}

impl super::Leading {
    /// Shows the review again whose messages are still on their way, so that
    /// nobody sends them twice. Returns whether there is one.
    fn sends_again(&mut self, device: Option<&str>, lead: u64) -> bool {
        let sends = |page: &&mut Review| page.sending && page.is_of(device, lead);
        let page = self.review.as_mut().filter(sends);
        page.map(|page| page.closed = false).is_some()
    }

    /// The messages of a review did not go out. It says why and has the words.
    fn refuse_review(&mut self, ticket: &str, error: Option<String>) {
        let page = self.review.as_mut();
        match page.filter(|page| page.ticket == ticket) {
            Some(page) => {
                page.sending = false;
                page.closed = false;
                page.checks.again();
                page.problem = error.map(|error| (error, true)).or(page.problem.take());
            }
            None => {
                if let Some(error) = error {
                    self.say(error);
                }
            }
        }
    }
}

impl Review {
    /// Whether it is about this session, on the computer that keeps it.
    pub(super) fn is_of(&self, device: Option<&str>, lead: u64) -> bool {
        self.device.as_deref() == device && self.lead == lead
    }

    fn draft(&self) -> Option<Draft> {
        let lead = (self.device.clone(), self.lead);
        self.drafted.then(|| (lead, self.request.clone()))
    }

    fn chosen(&self) -> Vec<wire::Key> {
        let rows = self.rows.iter().filter(|row| row.chosen);
        rows.map(|row| row.agent.key.clone()).collect()
    }

    /// Takes a new proposal. What someone typed stays where the proposal is
    /// the same as before.
    fn take(&mut self, review: wire::Review) {
        let before = std::mem::take(&mut self.rows);
        let again = !self.ticket.is_empty();
        self.ticket = review.ticket;
        self.source = review.from;
        self.rows = review
            .agents
            .into_iter()
            .map(|one| {
                let old = before.iter().find(|row| row.agent.key == one.agent.key);
                let kept = old.filter(|row| row.proposed == one.text);
                let chosen = match old {
                    Some(row) if again => row.chosen && one.agent.closed.is_none(),
                    _ => one.chosen,
                };
                Row {
                    chosen,
                    text: kept.map_or_else(|| one.text.clone(), |row| row.text.clone()),
                    proposed: one.text,
                    agent: one.agent,
                }
            })
            .collect();
        self.problem = None;
        self.checks.again();
    }
}

fn named(agent: &wire::Agent) -> editor::Agent {
    editor::Agent {
        mark: AgentMark::from(agent.provider),
        title: agent.title.clone(),
        detail: format!(
            "{} · {} · {}",
            agent.provider.label(),
            agent.computer,
            agent.project
        ),
    }
}

impl Launcher {
    /// Opens a review. `from` passes the result of one agent on.
    pub(super) fn review_messages(
        &mut self,
        ctx: &Context,
        lead: u64,
        only: Option<wire::Key>,
        from: Option<wire::Key>,
        request: String,
        drafted: bool,
    ) {
        let at = self.leading.at.clone();
        if self.leading.sends_again(at.as_deref(), lead) {
            ctx.request_repaint();
            return;
        }
        // One review at a time is on its way.
        if self
            .leading
            .waits_for(|then| matches!(then, Then::Prepared(_)))
        {
            return;
        }
        let page = Review {
            device: at,
            lead,
            only,
            from,
            request,
            drafted,
            ticket: String::new(),
            source: None,
            rows: Vec::new(),
            problem: None,
            checks: Watch::default(),
            sending: false,
            closed: false,
        };
        self.prepare(ctx, page);
    }

    /// Asks for the proposal of a review. It opens when that arrives.
    fn prepare(&mut self, ctx: &Context, page: Review) {
        let request = wire::Request::Prepare {
            lead: page.lead,
            only: page.only.clone(),
            from: page.from.clone(),
            text: page.request.clone(),
        };
        let device = page.device.clone();
        self.tell(ctx, device, request, Then::Prepared(Box::new(page)));
    }

    pub(super) fn prepared_review(&mut self, mut page: Review, said: far::Said) {
        match said {
            Ok(wire::Response::Review { review }) => {
                page.take(*review);
                self.leading.review = Some(page);
            }
            Ok(_) => {}
            Err(error) if page.ticket.is_empty() => self.leading.say(error),
            Err(error) => {
                page.problem = Some((error, false));
                self.leading.review = Some(page);
            }
        }
    }

    fn discard(&mut self, ctx: &Context, device: &Option<String>, ticket: &str) {
        let ticket = ticket.to_owned();
        let request = wire::Request::Discard { ticket };
        self.tell(ctx, device.clone(), request, Then::Quiet);
    }

    fn check(&mut self, page: &mut Review) {
        let chosen = page.chosen();
        if chosen.is_empty() {
            page.problem = Some((NOBODY.into(), false));
            return;
        }
        // Another computer checks when the messages arrive.
        if page.device.is_some() {
            if page
                .problem
                .as_ref()
                .is_some_and(|(words, _)| words == NOBODY)
            {
                page.problem = None;
            }
            return;
        }
        let ticket = page.ticket.clone();
        let ask = || Action::GeniSessions {
            request: wire::Request::Check { ticket, chosen },
        };
        let Some(reply) = page.checks.look(&mut self.client, CHECK, ask) else {
            return;
        };
        page.problem = match heard(reply) {
            Ok(wire::Response::Checked { problem }) => {
                problem.map(|problem| (problem.text, problem.refresh))
            }
            Ok(_) => page.problem.take(),
            Err(error) => Some((error, false)),
        };
    }

    pub(super) fn show_review(&mut self, ctx: &Context) {
        if self.leading.review.as_ref().is_none_or(|page| page.closed) {
            return;
        }
        let mut again = false;
        let closed = lend::open(
            self,
            |window| &mut window.leading.review,
            |window, page| window.draw_review(ctx, page, &mut again),
        );
        if let Some(page) = closed.filter(|_| again) {
            self.prepare(ctx, page);
        }
    }

    /// Returns whether the review stays. `again` tells whether another one
    /// takes its place.
    fn draw_review(&mut self, ctx: &Context, page: &mut Review, again: &mut bool) -> bool {
        if !page.sending {
            self.check(page);
        }
        ctx.request_repaint_after(CHECK);
        // A blank or too long message holds the whole batch back.
        let words = page.rows.iter().filter(|row| row.chosen);
        let words = wire::check_messages(words.map(|row| row.text.as_str()));
        let problem = page.problem.clone();
        let problem = problem.or_else(|| words.err().map(|words| (words.to_owned(), false)));
        let mut shown = review::Review {
            from: page.source.as_ref().map(named),
            ready: problem.is_none() && !page.chosen().is_empty() && !page.sending,
            problem,
            waits: page.sending,
            agents: page
                .rows
                .iter_mut()
                .map(|row| review::Recipient {
                    key: key_text(&row.agent.key),
                    agent: named(&row.agent),
                    chosen: row.chosen,
                    closed: row.agent.closed.map(|closed| closed.words().to_owned()),
                    text: &mut row.text,
                })
                .collect(),
        };
        let actions = review::show(ctx, &mut shown);
        drop(shown);
        for action in actions {
            ctx.request_repaint();
            match action {
                ReviewAction::Choose(key) => {
                    let Some(key) = key_of(&key) else { continue };
                    if let Some(row) = page.rows.iter_mut().find(|row| row.agent.key == key) {
                        row.chosen = !row.chosen && row.agent.closed.is_none();
                    }
                    page.checks.again();
                }
                ReviewAction::Refresh if page.sending => {}
                ReviewAction::Refresh => {
                    self.discard(ctx, &page.device, &page.ticket);
                    *again = true;
                    return false;
                }
                ReviewAction::Send => {
                    if self.send(page) {
                        return false;
                    }
                }
                // Messages that are on their way still need it.
                ReviewAction::Close if page.sending => page.closed = true,
                ReviewAction::Close => {
                    self.discard(ctx, &page.device, &page.ticket);
                    return false;
                }
            }
        }
        true
    }

    /// Returns whether the messages went out.
    fn send(&mut self, page: &mut Review) -> bool {
        let messages: Vec<_> = page
            .rows
            .iter()
            .filter(|row| row.chosen)
            .map(|row| wire::Message {
                key: row.agent.key.clone(),
                text: row.text.trim().to_owned(),
            })
            .collect();
        if let Err(words) = wire::check_messages(messages.iter().map(|one| one.text.as_str())) {
            page.problem = Some((words.into(), false));
            return false;
        }
        let count = messages.len();
        let request = wire::Request::Send {
            ticket: page.ticket.clone(),
            messages,
        };
        match far::send(&mut self.client, page.device.as_deref(), request, true) {
            far::Sent::Now(Ok(wire::Response::Sent { waits, open, .. })) => {
                self.say_sent(page.draft(), wire::sent_words(waits, open, count));
                true
            }
            far::Sent::Now(Ok(_)) => false,
            far::Sent::Now(Err(error)) => {
                page.problem = Some((error, true));
                false
            }
            far::Sent::Later(call) => {
                page.sending = true;
                let ticket = page.ticket.clone();
                let draft = page.draft();
                let then = Then::Sent {
                    ticket,
                    count,
                    draft,
                };
                self.leading.waiting.push(Waiting { call, then });
                false
            }
        }
    }

    fn say_sent(&mut self, draft: Option<Draft>, words: String) {
        self.leading.say(words);
        self.leading.again();
        if let Some((lead, words)) = draft {
            self.sent_draft(lead, &words);
        }
    }

    /// The answer to the messages of a review. They count as well when the
    /// dialog closed in the meantime.
    pub(super) fn sent_review(
        &mut self,
        ticket: &str,
        count: usize,
        draft: Option<Draft>,
        said: far::Said,
    ) {
        match said {
            Ok(wire::Response::Sent { waits, open, .. }) => {
                self.leading.review.take_if(|page| page.ticket == ticket);
                self.say_sent(draft, wire::sent_words(waits, open, count));
            }
            said => self.leading.refuse_review(ticket, said.err()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::launcher::team::Leading;

    /// Someone closes the review while its messages are on their way.
    #[test]
    fn a_closed_review_is_there_again_when_its_messages_did_not_go_out() {
        let mut leading = Leading {
            review: Some(Review {
                device: None,
                lead: 7,
                only: None,
                from: None,
                request: "Ask everyone for a report".into(),
                drafted: true,
                ticket: "one".into(),
                source: None,
                rows: Vec::new(),
                problem: None,
                checks: Watch::default(),
                sending: true,
                closed: true,
            }),
            ..Leading::default()
        };
        // The same press shows it, and makes no second review.
        assert!(!leading.sends_again(None, 8));
        assert!(leading.review.as_ref().is_some_and(|page| page.closed));
        assert!(leading.sends_again(None, 7));
        assert!(leading.review.as_ref().is_some_and(|page| !page.closed));

        leading.review.as_mut().unwrap().closed = true;
        leading.refuse_review("one", Some("The agent ended.".into()));
        let page = leading.review.as_ref().unwrap();
        assert!(!page.closed && !page.sending);
        assert_eq!(page.request, "Ask everyone for a report");
        assert_eq!(page.problem, Some(("The agent ended.".into(), true)));
        assert!(leading.note.is_none());
        assert!(!leading.sends_again(None, 7));

        // Another review took its place, so a note says it.
        leading.refuse_review("two", Some("The agent ended.".into()));
        assert!(leading.note.is_some());
    }
}
