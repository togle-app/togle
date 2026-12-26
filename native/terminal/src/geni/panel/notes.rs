//! What Geni says between the conversation and the box: the goal, and what
//! did or didn't work. What waits for someone is behind "Decisions".
use super::{Act, Alert, Drawing, Geni, Line, Surroundings};
use crate::geni::{Client, Destination, Errand};
use assistant::Known;
use togle_native_terminal::{
    pages::geni::{Button, Notice, Piece, Review, card, notice},
    ui::{Symbol, assistant},
    view::Look,
};
use togle_session::{Action, Reply};

impl Geni {
    pub(super) fn notes<'a>(&self, draw: &Drawing<'_>) -> Vec<Piece<'a, Act>> {
        let p = draw.p;
        let mut notes = Vec::new();
        if let Some(goal) = self.goals.summary(self.pending.is_none()) {
            let buttons = goal.steps.into_iter().enumerate();
            let buttons = buttons.map(|(index, (words, step))| {
                let look = if index == 0 { Look::Soft } else { Look::Text };
                Button::new(look, words, Act::Goal(step))
            });
            let mut facts = goal.facts;
            facts.extend(goal.problem.map(str::to_owned));
            let review = Review {
                title: goal.title.unwrap_or("Current goal").to_owned(),
                facts,
                choices: Vec::new(),
                buttons: buttons.collect(),
            };
            notes.push(card(p, review).m((0., 14., 8.)));
        }
        if !self.connected() && self.connection.is_some() {
            let host = self.connection.as_ref().is_some_and(|one| one.available);
            let words = if host {
                "Connect your ChatGPT account or add an API key to ask in your own words."
            } else {
                "This build of Togle can’t connect an AI model."
            };
            let press = host.then(|| ("Set up AI".to_owned(), Act::go(Destination::AiConnection)));
            let one = Notice {
                symbol: Symbol::Plug,
                ink: p.muted,
                words: words.to_owned(),
                press,
                close: None,
            };
            notes.push(notice(p, one));
        }
        if let Some(words) = &self.completed {
            let one = Notice {
                symbol: Symbol::Check,
                ink: p.ok,
                words: words.clone(),
                press: None,
                close: Some(Act::Close(Line::Done)),
            };
            notes.push(notice(p, one));
        }
        #[cfg(windows)]
        let earlier = self.earlier.problem();
        #[cfg(not(windows))]
        let earlier = None;
        let problem = self.prompt_error.as_deref().or(self.error.as_deref());
        let closes = problem.is_some();
        if let Some(words) = problem.or_else(|| self.messages.problem()).or(earlier) {
            let one = Notice {
                symbol: Symbol::Info,
                ink: p.warn,
                words: words.to_owned(),
                press: None,
                close: closes.then_some(Act::Close(Line::Problem)),
            };
            notes.push(notice(p, one));
        }
        notes
    }

    /// The alerts that still count on the badge.
    fn unseen(&self, around: &Surroundings<'_>) -> Vec<(Alert, assistant::Notice)> {
        let mut rows = self.alerts(around.names, around.paired.computer());
        rows.retain(|(alert, _)| match alert {
            Alert::Agent(id) => self.attention.iter().any(|row| row.id == *id && row.unread),
            Alert::Work(id) => self
                .work_notices()
                .iter()
                .any(|row| row.id == *id && row.unread),
        });
        rows
    }

    /// The conversation lists everything that waits now.
    fn attention_in_view(&self) -> bool {
        let last = self.messages.past().next_back();
        self.pending.is_none() && last.is_some_and(|turn| turn.known == Some(&Known::Attention))
    }

    /// What the last answer lists counts as seen.
    pub(super) fn read_alerts_in_view(&mut self, client: &mut Client, around: &Surroundings<'_>) {
        if self.attention_in_view() {
            let seen = self.unseen(around);
            let agents = seen.into_iter().map(|(alert, _)| alert);
            // What the host did not note goes out again only with a press.
            let fresh = |alert: &Alert| match alert {
                Alert::Agent(id) => !self.seen_lost.contains(id),
                Alert::Work(_) => false,
            };
            let fresh = agents.filter(fresh).collect();
            self.mark_read(client, fresh);
        }
    }

    /// Marks them as seen, at once. They stay until someone answers them.
    pub(super) fn mark_read(&mut self, client: &mut Client, seen: Vec<Alert>) {
        let ids = self.read_alerts(seen);
        if ids.is_empty() {
            return;
        }
        let action = Action::ReadAttention { ids: ids.clone() };
        self.seen_sent.push((Errand::start(client, action), ids));
        self.attention_read.cancel();
        self.show_seen();
    }

    /// A list from before the host noted them can still call them new.
    pub(in crate::geni) fn show_seen(&mut self) {
        let sent = &self.seen_sent;
        for alert in &mut self.attention {
            alert.unread &= !sent.iter().any(|(_, ids)| ids.contains(&alert.id));
        }
    }

    pub(in crate::geni) fn seen_answer(&mut self, client: &Client) {
        let mut sent = std::mem::take(&mut self.seen_sent);
        sent.retain(|(errand, ids)| {
            let Some(reply) = errand.ready(client) else {
                return true;
            };
            self.attention_read.cancel();
            if !matches!(reply, Ok(Reply::Ok)) {
                self.seen_lost.extend(ids);
                for alert in &mut self.attention {
                    alert.unread |= ids.contains(&alert.id);
                }
            }
            false
        });
        self.seen_sent = sent;
    }
}
