//! The steps of one turn. A call and its result are two records, and several
//! reads or thoughts in a row are one step.
use togle_session::{ChatWork, StepKind, StepState, WorkStep};

/// Steps that a window gets of one turn, the newest ones.
const MOST: usize = 1000;
/// Files that one step of reads names.
const READS: usize = 60;
const NAME: usize = 300;
const COMMAND: usize = 2000;
/// A thought without words shows when it took this long.
const THOUGHT: u64 = 1000;

#[derive(Clone)]
struct Step {
    /// Joins a call and its result.
    call: Option<String>,
    shown: WorkStep,
}

/// What a record says about a step at its start.
pub(super) struct Call<'a> {
    /// Where its record begins, and which part of it this is.
    pub id: u64,
    pub call: Option<&'a str>,
    pub at: Option<u64>,
}

#[derive(Clone, Default)]
pub(super) struct Turn {
    steps: Vec<Step>,
    earlier: u32,
    /// Where the record of its answer begins. A step after it belongs to the
    /// next answer.
    answer: Option<u64>,
    /// The agent spoke after the last step.
    apart: bool,
    /// The records that were read reach back to its start.
    pub whole: bool,
}

/// Text for one step, without anything that a screen takes for a key.
pub(super) fn name(kind: StepKind, text: &str) -> String {
    let most = match kind {
        StepKind::Command | StepKind::Code => COMMAND,
        _ => NAME,
    };
    let cut = &text[..text.floor_char_boundary(most * 4)];
    let clean = super::secrets::without(&super::detail::clean(cut));
    clean.trim().chars().take(most).collect()
}

impl Turn {
    /// A person asked for something.
    pub fn asked(&mut self) {
        *self = Self {
            whole: true,
            ..Self::default()
        };
    }

    /// The agent gave its answer in the record at this place.
    pub fn answered(&mut self, place: u64) {
        if self.answer.is_some() {
            self.asked();
        }
        self.answer = Some(place);
    }

    /// The agent said something between two steps.
    pub fn spoke(&mut self) {
        self.apart = true;
    }

    pub fn answer(&self) -> Option<u64> {
        self.answer
    }

    /// Steps that no answer follows yet.
    pub fn open(&self) -> u32 {
        if self.answer.is_some() {
            return 0;
        }
        self.earlier + u32::try_from(self.steps.len()).unwrap_or(u32::MAX)
    }

    pub fn work(&self) -> ChatWork {
        ChatWork {
            steps: self.steps.iter().map(|step| step.shown.clone()).collect(),
            earlier: self.earlier,
        }
    }

    fn push(&mut self, call: Option<&str>, shown: WorkStep) {
        if self.answer.is_some() {
            self.asked();
        }
        self.apart = false;
        if self.steps.len() >= MOST {
            // A few at once, so a long turn doesn't move the list each time.
            let over = MOST / 10;
            self.steps.drain(..over);
            self.earlier = self.earlier.saturating_add(over as u32);
        }
        self.steps.push(Step {
            call: call.map(str::to_owned),
            shown,
        });
    }

    /// A step begins. The same call can stand in two records.
    pub fn begin(&mut self, call: &Call<'_>, kind: StepKind, text: &str) -> Option<&mut WorkStep> {
        let text = name(kind, text);
        if text.is_empty() || call.call.is_some_and(|id| self.has(id)) {
            return None;
        }
        self.push(
            call.call,
            WorkStep {
                id: call.id,
                kind,
                text,
                files: Vec::new(),
                state: StepState::Running,
                at: call.at,
                took: None,
                more: None,
            },
        );
        self.steps.last_mut().map(|step| &mut step.shown)
    }

    /// The agent changes these files.
    pub fn change(&mut self, call: &Call<'_>, files: Vec<String>) -> Option<&mut WorkStep> {
        let first = files.first()?.clone();
        let step = self.begin(call, StepKind::Change, &first)?;
        step.text = String::new();
        step.files = files;
        Some(step)
    }

    fn has(&self, call: &str) -> bool {
        self.steps
            .iter()
            .any(|step| step.call.as_deref() == Some(call))
    }

    /// The step that this call began.
    pub fn of(&mut self, call: &str) -> Option<&mut WorkStep> {
        let mut steps = self.steps.iter_mut().rev();
        let step = steps.find(|step| step.call.as_deref() == Some(call))?;
        Some(&mut step.shown)
    }

    /// The last step, when a new one of this kind can join it.
    fn last(&mut self, kind: StepKind) -> Option<&mut WorkStep> {
        if self.answer.is_some() || self.apart {
            return None;
        }
        let last = self.steps.last_mut().map(|step| &mut step.shown);
        last.filter(|step| step.kind == kind)
    }

    /// The agent read a file. Several in a row are one step.
    pub fn read(&mut self, call: &Call<'_>, file: &str) {
        let file = name(StepKind::Read, file);
        if file.is_empty() || call.call.is_some_and(|id| self.has(id)) {
            return;
        }
        if let Some(last) = self.last(StepKind::Read).filter(|s| s.files.len() < READS) {
            if !last.files.contains(&file) {
                last.files.push(file);
            }
            return;
        }
        if let Some(step) = self.begin(call, StepKind::Read, &file) {
            step.state = StepState::Done;
            step.text = String::new();
            step.files = vec![file];
        }
    }

    /// The agent thought for this long. `more` leads to its words. Thoughts in
    /// a row are one step, unless both have words.
    pub fn thought(&mut self, call: &Call<'_>, took: Option<u64>, more: Option<String>) {
        let took = took.filter(|took| *took > 0);
        let joins = |last: &&mut WorkStep| more.is_none() || last.more.is_none();
        if let Some(last) = self.last(StepKind::Thought).filter(joins) {
            if let Some(took) = took {
                last.took = Some(last.took.unwrap_or(0) + took);
            }
            if more.is_some() {
                last.more = more;
            }
            return;
        }
        if more.is_none() && took.unwrap_or(0) < THOUGHT {
            return;
        }
        self.push(
            call.call,
            WorkStep {
                id: call.id,
                kind: StepKind::Thought,
                text: String::new(),
                files: Vec::new(),
                state: StepState::Done,
                at: call.at,
                took,
                more,
            },
        );
    }
}

/// From a call to its result, when both have a time and they are in order.
pub(super) fn span(from: Option<u64>, to: Option<u64>) -> Option<u64> {
    to?.checked_sub(from?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(id: u64) -> Call<'static> {
        Call {
            id,
            call: None,
            at: Some(id),
        }
    }

    #[test]
    fn reads_and_thoughts_in_a_row_are_one_step() {
        let mut turn = Turn::default();
        turn.asked();
        for (id, file) in [(1, "a.rs"), (2, "b.rs"), (3, "a.rs")] {
            turn.read(&call(id), file);
        }
        turn.spoke();
        turn.read(&call(4), "c.rs");
        let work = turn.work();
        assert_eq!(work.steps.len(), 2);
        assert_eq!(work.steps[0].files, ["a.rs", "b.rs"]);
        assert_eq!(work.steps[1].files, ["c.rs"]);

        turn.thought(&call(5), Some(400), None);
        assert_eq!(turn.work().steps.len(), 2, "a short thought without words");
        turn.thought(&call(6), Some(1500), None);
        turn.thought(&call(7), Some(500), Some("t7.0".into()));
        turn.thought(&call(8), None, Some("t8.0".into()));
        let work = turn.work();
        assert_eq!(work.steps.len(), 4);
        assert_eq!(work.steps[2].took, Some(2000));
        assert_eq!(work.steps[2].more.as_deref(), Some("t7.0"));
        assert_eq!(work.steps[3].more.as_deref(), Some("t8.0"));
    }

    #[test]
    fn each_answer_has_the_steps_that_led_to_it() {
        let mut turn = Turn::default();
        turn.begin(&call(1), StepKind::Command, "ls");
        assert!(!turn.whole && turn.open() == 1);
        turn.answered(5);
        assert_eq!(turn.answer(), Some(5));
        assert_eq!((turn.work().steps.len(), turn.open()), (1, 0));
        // An answer right after it had no steps.
        turn.answered(6);
        assert!(turn.whole && turn.work().steps.is_empty());
        turn.begin(&call(7), StepKind::Command, "pwd");
        assert_eq!((turn.answer(), turn.open()), (None, 1));
        turn.asked();
        assert_eq!(turn.open(), 0);
    }

    #[test]
    fn a_call_in_two_records_is_one_step() {
        let mut turn = Turn::default();
        let twice = Call {
            id: 1,
            call: Some("c1"),
            at: None,
        };
        assert!(turn.begin(&twice, StepKind::Command, "ls").is_some());
        assert!(turn.begin(&twice, StepKind::Command, "ls").is_none());
        turn.of("c1").unwrap().state = StepState::Done;
        assert!(turn.of("c2").is_none());
        assert_eq!(turn.work().steps.len(), 1);
        assert_eq!(turn.work().steps[0].state, StepState::Done);
    }

    #[test]
    fn a_very_long_turn_keeps_its_newest_steps() {
        let mut turn = Turn::default();
        for id in 0..1500 {
            turn.begin(&call(id), StepKind::Command, "ls");
        }
        let work = turn.work();
        assert!(work.steps.len() <= MOST);
        assert_eq!(work.earlier as usize + work.steps.len(), 1500);
        assert_eq!(work.steps.last().unwrap().id, 1499);
        assert_eq!(turn.open(), 1500);
    }

    #[test]
    fn a_step_shows_no_key_and_no_color_code() {
        let command = "\u{1b}[31mcurl\u{1b}[0m -H 'Authorization: Bearer abcdefghijklmnopqrstuvwx'";
        let shown = name(StepKind::Command, command);
        assert_eq!(
            shown,
            "curl -H 'Authorization: Bearer [secret removed]'"
        );
        assert_eq!(name(StepKind::Tool, &"é".repeat(5000)).chars().count(), 300);
    }
}
