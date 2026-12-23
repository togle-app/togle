//! What stands next to the words of an agent: its model, its checklist and
//! what it left running next to its turns.
use super::turn::name;
use serde_json::Value;
use std::cmp::Reverse;
use togle_session::{AgentModel, AgentPlan, PlanItem, PlanState, StepKind};

/// A longer checklist lets go of what was finished long ago.
const FINISHED: usize = 50;
const OPEN: usize = 100;
/// What one agent runs at the same time, and its calls without a result.
const RUNS: usize = 50;
const CALLS: usize = 200;
/// Claude Code says a little later that a watch ran out.
const GRACE: u64 = 5_000;

#[derive(Clone)]
struct Listed {
    number: String,
    item: PlanItem,
    /// Its place among the finished ones.
    finished: u64,
}

#[derive(Clone)]
struct Runs {
    id: String,
    label: String,
    monitor: bool,
    since: u64,
    until: Option<u64>,
}

/// A call whose result says what became of it.
#[derive(Clone)]
pub(super) enum Waits {
    /// A new item of the checklist, which gets its number then.
    Item(String),
    /// The whole checklist.
    Plan(Vec<PlanItem>),
    /// A command or a watch that can go on after the turn.
    Runs { label: String, monitor: bool },
    /// Ends the one with this ID.
    Ends(String),
}

#[derive(Clone, Default)]
pub(super) struct Facts {
    pub model: Option<AgentModel>,
    list: Vec<Listed>,
    finished: u64,
    /// The agent changed its checklist in this turn.
    changed: bool,
    /// Where the turn at hand begins.
    turn: u64,
    runs: Vec<Runs>,
    calls: Vec<(String, Waits)>,
}

fn state(status: &Value) -> Option<PlanState> {
    match status.as_str()? {
        "completed" => Some(PlanState::Done),
        "in_progress" => Some(PlanState::Doing),
        "pending" => Some(PlanState::Todo),
        _ => None,
    }
}

/// A checklist that an agent gives as a whole. What it called off is left out.
pub(super) fn items(list: &Value, words: &str) -> Vec<PlanItem> {
    let rows = list.as_array().into_iter().flatten();
    rows.filter(|row| !matches!(row["status"].as_str(), Some("cancelled" | "deleted")))
        .filter_map(|row| {
            let text = name(StepKind::Tool, row[words].as_str()?);
            (!text.is_empty()).then(|| PlanItem {
                text,
                state: state(&row["status"]).unwrap_or_default(),
            })
        })
        .collect()
}

impl Facts {
    /// A person asked for something in the record at this place.
    pub fn asked(&mut self, place: u64) {
        self.turn = place;
        self.changed = false;
    }

    pub fn wait(&mut self, call: Option<&str>, waits: Waits) {
        let Some(call) = call else { return };
        if self.calls.iter().any(|(id, _)| id == call) {
            return;
        }
        if self.calls.len() >= CALLS {
            self.calls.remove(0);
        }
        self.calls.push((call.to_owned(), waits));
    }

    /// What this call waited for. Its result is there.
    pub fn result(&mut self, call: &str) -> Option<Waits> {
        let index = self.calls.iter().position(|(id, _)| id == call)?;
        Some(self.calls.remove(index).1)
    }

    /// The agent wrote its whole checklist again.
    pub fn listed(&mut self, items: Vec<PlanItem>) {
        self.changed = true;
        let listed = items.into_iter().enumerate().map(|(index, item)| Listed {
            number: (index + 1).to_string(),
            item,
            finished: index as u64,
        });
        self.list = listed.collect();
        self.tidy();
    }

    pub fn add(&mut self, number: String, text: String) {
        self.changed = true;
        self.list.retain(|listed| listed.number != number);
        self.list.push(Listed {
            number,
            item: PlanItem {
                text,
                state: PlanState::Todo,
            },
            finished: 0,
        });
        self.tidy();
    }

    pub fn update(&mut self, number: &str, status: &Value, text: Option<&str>) {
        let found = self.list.iter().position(|listed| listed.number == number);
        let Some(index) = found else { return };
        self.changed = true;
        if status == "deleted" {
            self.list.remove(index);
            return;
        }
        let listed = &mut self.list[index];
        if let Some(state) = state(status) {
            if state == PlanState::Done && listed.item.state != state {
                self.finished += 1;
                listed.finished = self.finished;
            }
            listed.item.state = state;
        }
        if let Some(text) = text
            .map(|text| name(StepKind::Tool, text))
            .filter(|text| !text.is_empty())
        {
            listed.item.text = text;
        }
        self.tidy();
    }

    /// A session of several days adds to its checklist and rarely clears it.
    fn tidy(&mut self) {
        if self.list.len() <= FINISHED + OPEN {
            return;
        }
        let of = |state| {
            let rows = self.list.iter().enumerate();
            rows.filter(move |(_, listed)| listed.item.state == state)
                .map(|(index, _)| index)
        };
        let mut done: Vec<_> = of(PlanState::Done).collect();
        done.sort_by_key(|index| Reverse((self.list[*index].finished, *index)));
        done.truncate(FINISHED);
        let open: Vec<_> = of(PlanState::Todo).collect();
        let open = &open[open.len().saturating_sub(OPEN)..];
        let kept: Vec<_> = done
            .iter()
            .chain(open)
            .copied()
            .chain(of(PlanState::Doing))
            .collect();
        let mut index = 0;
        self.list.retain(|_| {
            index += 1;
            kept.contains(&(index - 1))
        });
    }

    /// The checklist, when the agent worked on it since the last request.
    pub fn plan(&self) -> Option<AgentPlan> {
        (self.changed && !self.list.is_empty()).then(|| AgentPlan {
            turn: self.turn,
            items: self.list.iter().map(|listed| listed.item.clone()).collect(),
        })
    }

    pub fn began(
        &mut self,
        id: &str,
        (label, monitor): (String, bool),
        since: u64,
        until: Option<u64>,
    ) {
        self.ended(id);
        if self.runs.len() >= RUNS {
            self.runs.remove(0);
        }
        self.runs.push(Runs {
            id: id.to_owned(),
            label,
            monitor,
            since,
            until: until.map(|until| until + GRACE),
        });
    }

    pub fn ended(&mut self, id: &str) {
        self.runs.retain(|run| run.id != id);
    }

    /// Claude Code tells its agent that something ended. A watch that only has
    /// news goes on.
    pub fn notice(&mut self, text: &str) {
        for block in text.split("<task-notification>").skip(1) {
            let block = block.split("</task-notification>").next().unwrap_or(block);
            let inside = |tag: &str| {
                let (_, rest) = block.split_once(&format!("<{tag}>"))?;
                Some(rest.split_once(&format!("</{tag}>"))?.0.trim())
            };
            if let (Some(id), Some(_)) = (inside("task-id"), inside("status")) {
                self.ended(id);
            }
        }
    }

    /// What runs now of the things that began after `since`, as the watches
    /// and the commands.
    pub fn running(&self, since: u64, now: u64) -> [Vec<String>; 2] {
        let runs = |monitor| {
            let runs = self.runs.iter();
            runs.filter(|run| run.monitor == monitor && run.since >= since)
                .filter(|run| run.until.is_none_or(|until| until > now))
                .map(|run| run.label.clone())
                .collect()
        };
        [runs(true), runs(false)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn texts(facts: &Facts) -> Vec<String> {
        let plan = facts.plan().unwrap_or_default();
        plan.items.into_iter().map(|item| item.text).collect()
    }

    #[test]
    fn a_checklist_shows_in_the_turn_that_changed_it() {
        let mut facts = Facts::default();
        facts.asked(10);
        assert!(facts.plan().is_none());
        facts.add("1".into(), "Look".into());
        facts.add("2".into(), "Write".into());
        facts.update("1", &json!("completed"), None);
        facts.update("2", &json!("in_progress"), Some("Write it"));
        facts.update("9", &json!("completed"), None);
        let plan = facts.plan().unwrap();
        assert_eq!((plan.turn, plan.done(), plan.current()), (10, 1, 1));
        assert_eq!(plan.items[1].text, "Write it");
        facts.asked(90);
        assert!(facts.plan().is_none(), "the next turn starts without it");
        facts.update("2", &json!("deleted"), None);
        assert_eq!(texts(&facts), ["Look"]);
        assert_eq!(facts.plan().unwrap().turn, 90);
        facts.listed(items(
            &json!([
                {"content":"A","status":"completed"},
                {"content":"B","status":"cancelled"},
                {"content":" ","status":"pending"},
                {"content":"C"},
                {"status":"pending"}
            ]),
            "content",
        ));
        assert_eq!(texts(&facts), ["A", "C"]);
        facts.listed(Vec::new());
        assert!(facts.plan().is_none());
    }

    #[test]
    fn a_long_checklist_lets_go_of_what_was_done_first() {
        let mut facts = Facts::default();
        for number in 1..=200 {
            facts.add(number.to_string(), format!("Item {number}"));
            facts.update(&number.to_string(), &json!("completed"), None);
        }
        facts.add("201".into(), "Now".into());
        facts.update("201", &json!("in_progress"), None);
        let shown = texts(&facts);
        assert!(shown.len() <= FINISHED + OPEN);
        assert!(shown.contains(&"Item 200".into()) && shown.contains(&"Now".into()));
        assert!(!shown.contains(&"Item 1".into()));
        // The order stays.
        assert_eq!(shown.last().unwrap(), "Now");
    }

    #[test]
    fn background_work_ends_with_its_notice() {
        let mut facts = Facts::default();
        let label = |text: &str, monitor| (text.to_owned(), monitor);
        facts.began("old", label("before", false), 5, None);
        facts.began("b1", label("npm run dev", false), 20, None);
        facts.began("m1", label("CI runs", true), 20, Some(1_000));
        facts.began("m2", label("Log", true), 21, None);
        let [monitors, shells] = facts.running(10, 100);
        assert_eq!((monitors.len(), shells), (2, vec!["npm run dev".into()]));
        // News of a watch has no status.
        facts.notice("<task-notification>\n<task-id>m2</task-id>\n<event>x</event>\n</task-notification>");
        assert_eq!(facts.running(10, 100)[0].len(), 2);
        facts.notice(
            "<task-notification>\n<task-id>m2</task-id>\n<status>completed</status>\n</task-notification>\n\
             <task-notification><task-id>b1</task-id><status>killed</status></task-notification>",
        );
        assert_eq!(facts.running(10, 100), [vec!["CI runs".to_owned()], vec![]]);
        assert_eq!(facts.running(10, 1_000 + GRACE), [vec![], vec![]] as [Vec<String>; 2]);
    }

    #[test]
    fn a_call_waits_once_for_its_result() {
        let mut facts = Facts::default();
        facts.wait(Some("a"), Waits::Item("One".into()));
        facts.wait(Some("a"), Waits::Item("Two".into()));
        facts.wait(None, Waits::Item("Three".into()));
        assert!(matches!(facts.result("a"), Some(Waits::Item(text)) if text == "One"));
        assert!(facts.result("a").is_none());
        for call in 0..500 {
            facts.wait(Some(&call.to_string()), Waits::Ends("x".into()));
        }
        assert_eq!(facts.calls.len(), CALLS);
    }
}
