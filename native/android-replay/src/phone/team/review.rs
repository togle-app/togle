//! The review of messages before they go from a phone to linked agents.
use super::{Team, WORKING};
use eframe::egui::Context;
use togle_native_terminal::{
    pages::team::{
        editor,
        reading::{NOBODY, key_of, key_text},
        review::{self, ReviewAction},
    },
    ui::AgentMark,
};
use togle_session::team as wire;

struct Row {
    agent: wire::Agent,
    chosen: bool,
    /// What the host proposed, and what the field says now.
    proposed: String,
    text: String,
}

pub(super) struct Review {
    pub lead: u64,
    only: Option<wire::Key>,
    from: Option<wire::Key>,
    /// The words that it was made from.
    request: String,
    /// The words came from the field below the chat.
    drafted: bool,
    /// Empty until the proposal arrives.
    pub ticket: String,
    source: Option<wire::Agent>,
    rows: Vec<Row>,
    problem: Option<(String, bool)>,
    sending: bool,
    /// Someone closed it while its messages were on their way.
    hidden: bool,
}

impl Review {
    pub fn prepare(&self) -> wire::Request {
        wire::Request::Prepare {
            lead: self.lead,
            only: self.only.clone(),
            from: self.from.clone(),
            text: self.request.clone(),
        }
    }

    /// The words in the field that went out with this review.
    pub fn drafted(&self) -> Option<String> {
        self.drafted.then(|| self.request.clone())
    }

    /// It lies over the page now.
    pub fn shows(&self) -> bool {
        !self.ticket.is_empty() && !self.hidden
    }

    /// The messages come back to the page.
    pub fn refused(&mut self, text: String) {
        self.sending = false;
        self.hidden = false;
        self.problem = Some((text, true));
    }

    /// Nobody said whether the messages went out.
    pub fn lost(&mut self, words: &str) {
        if self.sending {
            self.refused(words.to_owned());
        }
    }

    /// Takes a new proposal. What someone typed stays where the proposal is
    /// the same as before.
    pub fn take(&mut self, review: wire::Review) {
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
        self.sending = false;
    }

    pub fn messages(&self) -> Vec<wire::Message> {
        let rows = self.rows.iter().filter(|row| row.chosen);
        rows.map(|row| wire::Message {
            key: row.agent.key.clone(),
            text: row.text.trim().to_owned(),
        })
        .collect()
    }

    /// The messages go out. They stay here until the computer has them.
    pub fn send(&mut self) -> wire::Request {
        self.sending = true;
        wire::Request::Send {
            ticket: self.ticket.clone(),
            messages: self.messages(),
        }
    }

    #[cfg(test)]
    pub fn write(&mut self, text: &str) {
        self.rows[0].text = text.to_owned();
    }

    #[cfg(test)]
    pub fn problem(&self) -> Option<(&str, bool)> {
        let problem = self.problem.as_ref();
        problem.map(|(words, renews)| (words.as_str(), *renews))
    }
}

fn named(agent: &wire::Agent) -> editor::Agent {
    editor::Agent {
        mark: AgentMark::from(agent.provider),
        title: agent.title.clone(),
        detail: [agent.provider.label(), &agent.computer, &agent.project].join(" · "),
    }
}

impl Team {
    /// Asks for a proposal. The review opens when that arrives.
    pub(super) fn review(
        &mut self,
        lead: u64,
        only: Option<wire::Key>,
        from: Option<wire::Key>,
        request: String,
        drafted: bool,
    ) {
        let last = self.kept(lead).review.as_ref();
        if last.is_some_and(|page| page.sending) {
            self.notice = Some((WORKING.to_owned(), false));
            return;
        }
        let page = Review {
            lead,
            only,
            from,
            request,
            drafted,
            ticket: String::new(),
            source: None,
            rows: Vec::new(),
            problem: None,
            sending: false,
            hidden: false,
        };
        self.notice = None;
        self.want(page.prepare());
        self.kept(lead).review = Some(page);
    }

    pub(super) fn show_review(&mut self, ctx: &Context) {
        let Some(lead) = self.session.as_ref().map(|one| one.lead) else {
            return;
        };
        let Some(mut page) = self.kept(lead).review.take_if(|page| page.shows()) else {
            return;
        };
        // A blank or too long message holds the whole batch back.
        let messages = page.messages();
        let words = wire::check_messages(messages.iter().map(|one| one.text.as_str()));
        let chosen = !messages.is_empty();
        let problem = page.problem.clone().or_else(|| match words {
            _ if !chosen => Some((NOBODY.to_owned(), false)),
            Err(words) => Some((words.to_owned(), false)),
            Ok(()) => None,
        });
        let mut shown = review::Review {
            from: page.source.as_ref().map(named),
            // A refusal stays on the page, and only a new review helps then.
            ready: problem.is_none() && chosen && !page.sending,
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
        let mut ask = None;
        for action in actions {
            ctx.request_repaint();
            match action {
                ReviewAction::Choose(key) => {
                    let Some(key) = key_of(&key) else { continue };
                    if let Some(row) = page.rows.iter_mut().find(|row| row.agent.key == key) {
                        row.chosen = !row.chosen && row.agent.closed.is_none();
                        page.problem = None;
                    }
                }
                ReviewAction::Refresh => {
                    page.problem = None;
                    ask = Some(page.prepare());
                }
                ReviewAction::Send if !page.sending => ask = Some(page.send()),
                ReviewAction::Send => {}
                // The words stay until the computer says what came of them.
                ReviewAction::Close if page.sending => page.hidden = true,
                ReviewAction::Close => {
                    let ticket = page.ticket.clone();
                    self.want(wire::Request::Discard { ticket });
                    return;
                }
            }
        }
        self.kept(lead).review = Some(page);
        if let Some(request) = ask {
            self.want(request);
        }
    }
}
