//! Private workspace turns and verified controls stay out of shared history.
//! The host returns either a complete snapshot or an unchanged revision.
use super::{Known, TodoAnswer, work::Below};
use crate::ui::markdown::{self, Prose};
#[path = "schedule_chat.rs"]
mod scheduling;
use egui::{Id, Ui};
pub use scheduling::ScheduleReview;
use std::time::{Duration, Instant};
use togle_session::{
    geni_history::{self as wire, Command, Receipt, View},
    geni_work::Outcome,
};

/// The turns that a window has at once, unless someone reads back.
const MOST: usize = 200;

#[derive(Default)]
struct History {
    enabled: bool,
    revision: Option<String>,
    checked: Option<Instant>,
    /// Someone wants to clear the turns of this revision.
    clear: Option<String>,
    problem: Option<String>,
    /// The computer has turns from before the first one here.
    earlier: bool,
    /// The computer answers a request for them.
    pages: bool,
    /// Someone wants to see them.
    wanted: bool,
}

impl Conversation {
    pub fn configure(&mut self, enabled: bool) {
        if enabled != self.history.enabled {
            self.history = History {
                enabled,
                ..Default::default()
            };
            self.turns.clear();
            self.cancel_schedule();
        }
    }

    pub fn suspend(&mut self) {
        self.cancel_schedule();
        self.history.clear = None;
        self.history.checked = None;
    }

    pub fn revision(&self) -> Result<Option<String>, &'static str> {
        if self.history.enabled && self.history.revision.is_none() {
            return Err(if self.history.problem.is_some() {
                wire::UNAVAILABLE
            } else {
                "Loading saved messages. Review them before sending."
            });
        }
        Ok(self.history.revision.clone())
    }

    pub fn refresh(&mut self) {
        self.history.checked = None;
    }

    pub fn take_request(&mut self) -> Option<Command> {
        let h = &mut self.history;
        if !h.enabled {
            return None;
        }
        if let Some(at) = h.clear.take() {
            return Some(Command::Clear { at });
        }
        if std::mem::take(&mut h.wanted) {
            let first = self.turns.iter().find_map(|turn| turn.id.clone());
            return first.map(|before| Command::Earlier { before });
        }
        if h.checked
            .is_some_and(|time| time.elapsed() < Duration::from_secs(10))
        {
            return None;
        }
        h.checked = Some(Instant::now());
        Some(Command::Open {
            known: h.revision.clone(),
        })
    }

    /// Whether the computer has turns from before the ones here.
    pub fn has_earlier(&self) -> bool {
        self.history.enabled && self.history.earlier
    }

    /// The next request reads some of them.
    pub fn want_earlier(&mut self) {
        self.history.wanted = self.has_earlier();
    }

    /// Puts older turns before the ones here.
    pub fn receive_earlier(&mut self, view: View) {
        let known: std::collections::BTreeSet<_> = self
            .turns
            .iter()
            .filter_map(|turn| turn.id.clone())
            .collect();
        let older = view.turns.unwrap_or_default().into_iter();
        let older = older.filter(|entry| !known.contains(&entry.id));
        let older: Vec<_> = older.map(Turn::saved).collect();
        self.turns.splice(..0, older);
        self.history.earlier = view.earlier;
    }

    pub fn receive(&mut self, view: View, cleared: bool) {
        if !self.history.enabled {
            return;
        }
        if cleared {
            // A second press meant the same turns.
            self.history.clear = None;
            // The turns that no computer keeps go with the others.
            self.cancel_schedule();
            self.turns.clear();
        }
        if let Some(saved) = view.turns {
            self.cancel_schedule();
            // Keep local operations beside the turn they followed if that
            // turn still exists. Never carry a stale answer over a clear.
            let mut old = std::mem::take(&mut self.turns);
            // What someone read from before stays above the turns that it
            // leads to.
            let first = saved.first().map(|entry| entry.id.as_str());
            let place = old.iter().position(|turn| turn.id.as_deref() == first);
            let above = place.filter(|_| first.is_some() && !cleared).unwrap_or(0);
            let above: Vec<_> = old.drain(..above).collect();
            if above.is_empty() {
                self.history.earlier = view.earlier;
            }
            self.history.pages |= view.earlier;
            let mut offers = std::collections::BTreeMap::new();
            let mut locals = std::collections::BTreeMap::<Option<String>, Vec<Turn>>::new();
            let mut anchor = None;
            for turn in old {
                if let Some(id) = turn.id {
                    if !cleared && let Some(below) = turn.below {
                        offers.insert(id.clone(), below);
                    }
                    anchor = Some(id);
                } else {
                    locals.entry(anchor.clone()).or_default().push(turn);
                }
            }
            if !cleared
                && (self.history.revision.is_none()
                    || saved.iter().any(|s| Some(&s.id) == anchor.as_ref()))
            {
                self.turns = locals.remove(&None).unwrap_or_default();
            }
            self.turns.splice(..0, above);
            for entry in saved {
                let id = Some(entry.id.clone());
                let after = locals.remove(&id);
                self.push(Turn {
                    below: id.as_ref().and_then(|id| offers.remove(id)),
                    ..Turn::saved(entry)
                });
                for local in after.into_iter().flatten() {
                    self.push(local);
                }
            }
        } else if self.history.revision.as_ref() != Some(&view.at) {
            self.failed(wire::CHANGED.to_owned());
            return;
        }
        self.history.checked = Some(Instant::now());
        self.history.revision = Some(view.at);
        self.history.problem = None;
    }

    pub fn failed(&mut self, message: String) {
        self.history.checked = (message != wire::CHANGED).then(Instant::now);
        self.history.problem = Some(message);
    }

    pub fn delivered(
        &mut self,
        question: String,
        answer: String,
        model: Option<String>,
        receipt: Option<Receipt>,
        work: Option<Box<Outcome>>,
    ) {
        let below = work.and_then(|answer| Below::new(*answer));
        if !self.history.enabled {
            self.push(Turn {
                below,
                question,
                answer,
                model: model_label(model),
                ..Turn::default()
            });
            return;
        }
        if let Some(saved) = receipt {
            self.push(Turn {
                below,
                id: Some(saved.id),
                question,
                answer,
                model: model_label(model),
                ..Turn::default()
            });
            self.history.checked = saved.revision.is_some().then(Instant::now);
            self.history.revision = saved.revision;
            self.history.problem = None;
        } else {
            // A failed or superseded write must not enter later model context.
            self.push(Turn {
                below,
                question,
                answer,
                model: model_label(model),
                ..Turn::default()
            });
            self.history.problem = Some(wire::NOT_SAVED.to_owned());
            self.history.checked = None;
        }
    }
}

#[derive(Default)]
pub struct Conversation {
    schedule: Option<scheduling::Pending>,
    turns: Vec<Turn>,
    history: History,
    /// How many turns this client added.
    added: u64,
}

#[derive(Default)]
struct Turn {
    /// These stay in the client that received the answer and expire with it.
    below: Option<Box<Below>>,
    id: Option<String>,
    /// Counts the turns that no computer saved.
    own: u64,
    question: String,
    answer: String,
    model: String,
    status: Option<String>,
    /// The client answers it from what it knows now.
    known: Option<Known>,
    /// The task that a phone can open below this answer about the to-dos,
    /// and whether it can stop the next one.
    todo: Option<(Option<u64>, bool)>,
}

impl Turn {
    fn saved(entry: wire::Entry) -> Self {
        Self {
            id: Some(entry.id),
            question: entry.question,
            answer: entry.answer,
            model: model_label(entry.model),
            ..Self::default()
        }
    }
}

/// A turn, for a page that draws the conversation itself.
pub struct Past<'a> {
    /// It stays the same while other turns come and go.
    pub key: Id,
    pub question: &'a str,
    pub answer: &'a str,
    pub model: &'a str,
    /// What the host confirmed about a schedule.
    pub status: Option<&'a str>,
    /// The answer is not saved, because it changes with what it tells.
    pub known: Option<&'a Known>,
    /// The task that a phone can open below this answer about the to-dos, and
    /// whether it can stop the next one.
    pub todo: Option<(Option<u64>, bool)>,
    /// What came with the answer, and whether its reviews can still be used.
    pub outcome: Option<(&'a Outcome, bool)>,
}

impl Conversation {
    pub fn clear(&mut self) {
        *self = Self::default();
    }
    pub fn is_empty(&self) -> bool {
        self.turns.is_empty()
    }

    pub fn disconnect(&mut self) {
        self.clear();
    }

    /// Names the turns that are there now. Another turn changes it, and so
    /// does a clear on another device.
    pub fn seen(&self) -> Option<String> {
        let last = self.turns.last()?;
        let (saved, count) = (self.history.revision.as_deref(), self.turns.len());
        let id = last.id.as_deref().unwrap_or_default();
        let saved = saved.unwrap_or_default();
        Some(format!("{saved}/{count}/{id}/{}", last.own))
    }

    /// Whether a computer keeps the turns, for other devices too.
    pub fn is_saved(&self) -> bool {
        self.history.enabled
    }

    /// Clears the turns that someone saw in this state. When a computer keeps
    /// them, the next request asks it to.
    pub fn clear_seen(&mut self, seen: &str) -> bool {
        if self.seen().as_deref() != Some(seen) {
            return false;
        }
        if self.history.enabled {
            let revision = self.history.revision.clone();
            self.history.clear = Some(revision.unwrap_or_default());
        } else {
            self.clear();
        }
        true
    }

    /// The turns, the oldest one first.
    pub fn past(&self) -> impl DoubleEndedIterator<Item = Past<'_>> + ExactSizeIterator {
        self.turns.iter().map(|turn| Past {
            key: match &turn.id {
                Some(id) => Id::new(id),
                None => Id::new(("own", turn.own)),
            },
            question: &turn.question,
            answer: &turn.answer,
            model: &turn.model,
            status: turn.status.as_deref(),
            known: turn.known.as_ref(),
            todo: turn.todo,
            outcome: turn.below.as_ref().map(|below| below.outcome()),
        })
    }

    /// Forgets all but the last turns.
    pub fn keep_last(&mut self, count: usize) {
        let extra = self.turns.len().saturating_sub(count);
        self.turns.drain(..extra);
    }

    /// Why the saved conversation can't be read or continued.
    pub fn problem(&self) -> Option<&str> {
        self.history.problem.as_deref()
    }

    /// Adds a question that this client answers by itself.
    pub fn known(&mut self, question: String, known: Known) {
        self.push(Turn {
            question,
            known: Some(known),
            ..Turn::default()
        });
    }

    /// Writes what became of the request about the to-dos with this number.
    pub fn todos(&mut self, ask: u32, answer: &TodoAnswer) {
        let turn = self
            .turns
            .iter_mut()
            .rev()
            .find(|turn| matches!(turn.known, Some(Known::Todos { ask: at, .. }) if at == ask));
        if let Some(turn) = turn {
            turn.answer = answer.lines.join("\n\n");
            turn.todo = Some((answer.open, answer.stops));
        }
    }

    pub(super) fn workspace_turn(
        &mut self,
        question: String,
        answer: String,
        model: Option<String>,
        status: Option<String>,
    ) {
        self.push(Turn {
            question,
            answer,
            model: model_label(model),
            status,
            ..Turn::default()
        });
    }

    /// Even an interrupted change must never be offered for a second tap.
    pub fn settle(&mut self, tickets: &[String]) {
        if !tickets.is_empty() {
            for turn in &mut self.turns {
                if let Some(below) = &mut turn.below {
                    below.settle(tickets);
                }
            }
        }
    }

    pub fn forget_offers(&mut self) {
        for turn in &mut self.turns {
            turn.below = None;
        }
    }

    fn push(&mut self, mut turn: Turn) {
        self.cancel_schedule();
        if self.turns.len() >= MOST {
            // The computer still has a saved one.
            let first = self.turns.remove(0);
            self.history.earlier |= self.history.pages && first.id.is_some();
        }
        if turn.id.is_none() && turn.own == 0 {
            self.added += 1;
            turn.own = self.added;
        }
        self.turns.push(turn);
    }
}

/// The words of an answer, for a page that draws the conversation itself.
pub fn answer(ui: &mut Ui, text: &str) {
    markdown::show(ui, Prose::Geni, text.trim());
}

fn model_label(model: Option<String>) -> String {
    model
        .filter(|m| !m.trim().is_empty())
        .unwrap_or_else(|| "Connected model".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(at: &str, ids: std::ops::Range<u32>, earlier: bool) -> View {
        let turns = ids.map(|id| wire::Entry {
            id: id.to_string(),
            at: id.into(),
            question: format!("Question {id}"),
            answer: format!("Answer {id}"),
            model: None,
        });
        View {
            at: at.into(),
            turns: Some(turns.collect()),
            earlier,
        }
    }

    fn ids(conversation: &Conversation) -> Vec<u32> {
        let ids = conversation
            .turns
            .iter()
            .filter_map(|turn| turn.id.as_ref());
        ids.map(|id| id.parse().unwrap()).collect()
    }

    #[test]
    fn earlier_messages_come_when_someone_asks_and_stay_above_new_ones() {
        let mut conversation = Conversation::default();
        conversation.configure(true);
        conversation.receive(part("a", 40..60, true), false);
        assert!(conversation.has_earlier());

        conversation.want_earlier();
        let asked = conversation.take_request();
        assert!(matches!(asked, Some(Command::Earlier { before }) if before == "40"));
        conversation.receive_earlier(part("a", 20..41, true));
        assert_eq!(ids(&conversation), (20..60).collect::<Vec<_>>());

        // A new message brings the newest part again.
        conversation.receive(part("b", 41..61, true), false);
        assert_eq!(ids(&conversation), (20..61).collect::<Vec<_>>());
        conversation.receive_earlier(part("b", 0..20, false));
        assert_eq!(ids(&conversation), (0..61).collect::<Vec<_>>());
        assert!(!conversation.has_earlier());

        conversation.receive(part("c", 0..0, false), true);
        assert!(ids(&conversation).is_empty() && !conversation.has_earlier());
    }
}
