//! What an Inbox agent of this computer reported and what people asked it
//! before. Its host keeps that by schedule, and one agent can have several of
//! them. The window reads it in parts.
use crate::pages::accounts::panel as direct;
use std::collections::BTreeMap;
use togle_session::{InboxDiscussion, InboxRole, InboxTurn, planner::agenda::Clock};

/// "Yesterday, 9:14 AM"
pub(super) fn when(clock: &Clock, at: i64) -> String {
    format!("{}, {}", clock.day_name(clock.day(at)), clock.time(at))
}

/// A turn with its time, such as "Update · Yesterday, 9:14 AM".
pub(super) fn turn(turn: &InboxTurn, when: String) -> direct::PastTurn {
    let name = match turn.role {
        InboxRole::Question => None,
        InboxRole::Update => Some("Update"),
        InboxRole::Answer => Some("Answer"),
        InboxRole::Draft => Some("Draft"),
    };
    direct::PastTurn {
        role: turn.role,
        text: turn.text.clone(),
        when: match name {
            Some(name) => format!("{name} · {when}"),
            None => when,
        },
    }
}

/// The parts of one schedule.
#[derive(Default)]
struct Job {
    /// The oldest first.
    turns: Vec<InboxTurn>,
    read: bool,
    /// Names the part before these.
    before: Option<String>,
}

#[derive(Default)]
pub struct Past {
    /// The agent as it is now, by its ticket. Another one starts with nothing.
    agent: String,
    jobs: BTreeMap<u64, Job>,
    pub reading: bool,
}

/// The next part of a schedule. None is the newest one.
pub type Part = (u64, Option<String>);

impl Past {
    /// The agent whose chat shows.
    pub(super) fn turn_to(&mut self, agent: &str) {
        if self.agent != agent {
            *self = Self {
                agent: agent.to_owned(),
                ..Self::default()
            };
        }
    }

    /// Takes the parts that came for this agent.
    pub fn take(
        &mut self,
        agent: &str,
        parts: impl IntoIterator<Item = (u64, Option<InboxDiscussion>)>,
    ) {
        if self.agent == agent {
            self.reading = false;
            for (job, view) in parts {
                self.add(job, view);
            }
        }
    }

    /// What to read for these schedules when someone wants to see more.
    pub(super) fn next(&self, jobs: &[u64]) -> Vec<Part> {
        let parts = jobs.iter().filter_map(|job| match self.jobs.get(job) {
            Some(known) if known.read => Some((*job, Some(known.before.clone()?))),
            _ => Some((*job, None)),
        });
        parts.collect()
    }

    /// Adds a part. None is one that could not be read, and someone can ask
    /// for it again.
    fn add(&mut self, job: u64, view: Option<InboxDiscussion>) {
        let Some(view) = view else { return };
        let known = self.jobs.entry(job).or_default();
        known.read = true;
        known.before = view.earlier;
        known.turns.splice(..0, view.turns);
    }

    /// The messages of these schedules in one list, the oldest first. `when`
    /// writes the time.
    pub(super) fn show(&self, jobs: &[u64], when: impl Fn(i64) -> String) -> direct::Past {
        let known: Vec<_> = jobs.iter().filter_map(|job| self.jobs.get(job)).collect();
        // A schedule can have more from this time on, so nothing before it
        // shows yet.
        let open = known.iter().filter(|job| job.before.is_some());
        let from = open.filter_map(|job| Some(job.turns.first()?.at)).max();
        let turns = known.iter().flat_map(|job| &job.turns);
        let mut turns: Vec<_> = turns
            .filter(|turn| from.is_none_or(|from| turn.at >= from))
            .collect();
        turns.sort_by_key(|turn| turn.at);
        let turns: Vec<_> = turns
            .into_iter()
            .map(|one| turn(one, when(one.at)))
            .collect();
        direct::Past {
            none: turns.is_empty() && self.next(jobs).is_empty(),
            turns,
            more: !self.next(jobs).is_empty(),
            reading: self.reading,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(turns: &[(i64, &str)], earlier: Option<&str>) -> Option<InboxDiscussion> {
        let turn = |(at, text): &(i64, &str)| InboxTurn {
            role: match text.ends_with('?') {
                true => InboxRole::Question,
                false => InboxRole::Update,
            },
            text: (*text).into(),
            at: *at,
            run: None,
        };
        Some(InboxDiscussion {
            turns: turns.iter().map(turn).collect(),
            earlier: earlier.map(Into::into),
            ..InboxDiscussion::default()
        })
    }

    #[test]
    fn parts_of_two_schedules_make_one_list_without_gaps() {
        let mut past = Past::default();
        let texts = |past: &Past| -> Vec<String> {
            let shown = past.show(&[1, 2], |at| at.to_string());
            shown.turns.into_iter().map(|turn| turn.text).collect()
        };
        assert_eq!(past.next(&[1, 2]), [(1, None), (2, None)]);
        assert!(past.show(&[1, 2], |at| at.to_string()).more);
        past.add(1, part(&[(50, "Invoice"), (70, "Who sent it?")], Some("9")));
        past.add(2, part(&[(10, "Old"), (60, "Release")], None));
        // The first schedule can have something from between 10 and 50.
        assert_eq!(texts(&past), ["Invoice", "Release", "Who sent it?"]);
        assert_eq!(past.next(&[1, 2]), [(1, Some("9".into()))]);
        // A part that did not come can be asked for again.
        past.add(1, None);
        assert_eq!(past.next(&[1, 2]), [(1, Some("9".into()))]);
        past.add(1, part(&[(5, "Oldest"), (20, "Contract")], None));
        let all = [
            "Oldest",
            "Old",
            "Contract",
            "Invoice",
            "Release",
            "Who sent it?",
        ];
        assert_eq!(texts(&past), all);
        let shown = past.show(&[1, 2], |at| at.to_string());
        assert!(!shown.more && !shown.none);
        assert_eq!(shown.turns[5].role, InboxRole::Question);
        assert_eq!(shown.turns[5].when, "70");
        assert_eq!(shown.turns[0].when, "Update · 5");
        // Another agent has nothing yet.
        assert!(past.show(&[3], |at| at.to_string()).more);
    }

    #[test]
    fn another_agent_starts_with_nothing() {
        let mut past = Past::default();
        past.turn_to("codex");
        past.reading = true;
        past.take("codex", [(1, part(&[(5, "Invoice")], None))]);
        assert!(!past.reading);
        past.turn_to("codex");
        assert!(past.next(&[1]).is_empty());
        past.turn_to("claude");
        // The answer for the one before comes late.
        past.take("codex", [(1, part(&[(5, "Invoice")], None))]);
        assert_eq!(past.next(&[1]), [(1, None)]);
    }

    #[test]
    fn an_agent_without_messages_says_so() {
        let mut past = Past::default();
        past.add(1, part(&[], None));
        let shown = past.show(&[1], |at| at.to_string());
        assert!(shown.none && !shown.more);
    }
}
