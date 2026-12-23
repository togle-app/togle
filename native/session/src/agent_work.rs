//! What an agent's own record tells about its work: the steps behind
//! "Activity", its checklist, its model and what runs next to its turns.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepKind {
    /// In a shell.
    Command,
    /// A program that the agent wrote and ran at once.
    Code,
    Change,
    Read,
    Search,
    Web,
    Helper,
    Plan,
    Thought,
    Tool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepState {
    /// Its result is not in the record yet.
    Running,
    #[default]
    Done,
    Failed,
    Refused,
    Stopped,
}

/// The only information a tool can contribute to the live line. The host
/// uses the same plain text for new and older clients, with no command,
/// filename, argument, output, provider term or private note.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LiveStep {
    pub kind: StepKind,
    pub state: StepState,
}

impl LiveStep {
    pub fn label(self) -> &'static str {
        if self.state != StepState::Running {
            return "Checking the results";
        }
        match self.kind {
            StepKind::Command => "Running a command",
            StepKind::Code => "Running code",
            StepKind::Change => "Editing files",
            StepKind::Read => "Reading files",
            StepKind::Search => "Searching the project",
            StepKind::Web => "Searching the web",
            StepKind::Helper => "Working with another agent",
            StepKind::Plan => "Updating the plan",
            StepKind::Tool => "Using a tool",
            StepKind::Thought => "Working",
        }
    }
}

/// One typing indicator for desktop and phone. A slow working flag should
/// not revive a generic indicator under a finished answer.
pub fn progress(working: bool, words: Option<&str>, answered: bool) -> Option<&str> {
    let words = words.filter(|words| !words.trim().is_empty());
    (working && (words.is_some() || !answered)).then(|| words.unwrap_or("Working"))
}

/// Older hosts may supply only a state or a line. Both readers should
/// discard that line as soon as the agent stops or asks for an answer.
pub fn reported_working(working: Option<bool>, state: Option<&str>, words: Option<&str>) -> bool {
    working.unwrap_or_else(|| match state {
        Some("working") => true,
        None | Some("") => words.is_some_and(|s| !s.trim().is_empty()),
        _ => false,
    })
}

/// One thing that an agent did.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkStep {
    /// Stays the same while the step goes on.
    pub id: u64,
    pub kind: StepKind,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
    #[serde(default)]
    pub state: StepState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<u64>,
    /// Milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub took: Option<u64>,
    /// Asks the host for what it printed, how a file changed or what the
    /// agent thought.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub more: Option<String>,
}

/// The steps before one answer, or of the turn at hand.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatWork {
    pub steps: Vec<WorkStep>,
    /// A long turn has this many steps before the first one here.
    #[serde(default)]
    pub earlier: u32,
}

/// What a step holds. The host reads it from the agent's record on request.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StepDetail {
    pub text: String,
    /// The record has more of it. Of an output this is the end, of a change
    /// the start.
    #[serde(default)]
    pub cut: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanState {
    Done,
    Doing,
    #[default]
    Todo,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanItem {
    pub text: String,
    pub state: PlanState,
}

/// The agent's checklist in the turn at hand.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentPlan {
    /// Tells one turn from another.
    pub turn: u64,
    pub items: Vec<PlanItem>,
}

impl AgentPlan {
    pub fn done(&self) -> usize {
        let done = |item: &&PlanItem| item.state == PlanState::Done;
        self.items.iter().filter(done).count()
    }

    pub fn finished(&self) -> bool {
        self.done() == self.items.len()
    }

    /// The item that is being done, else the next one, else the last.
    pub fn current(&self) -> usize {
        let first = |state| self.items.iter().position(|item| item.state == state);
        first(PlanState::Doing)
            .or_else(|| first(PlanState::Todo))
            .unwrap_or(self.items.len().saturating_sub(1))
    }
}

/// What an agent works with, as its record names it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentModel {
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fast: bool,
}

impl AgentModel {
    fn effort(&self) -> Option<String> {
        let effort = self.effort.as_deref()?.trim().to_lowercase();
        (!effort.is_empty()).then_some(effort)
    }

    /// "Opus 5.5 · max · Fast"
    pub fn line(&self) -> String {
        let model = Some(model_words(&self.model)).filter(|words| !words.is_empty());
        let fast = self.fast.then(|| "Fast".to_owned());
        let parts: Vec<_> = [model, self.effort(), fast].into_iter().flatten().collect();
        parts.join(" · ")
    }

    /// "Model: Opus 5.5 (claude-opus-5-5). Effort: max. Fast mode."
    pub fn title(&self) -> String {
        let words = model_words(&self.model);
        let model = match words.as_str() {
            "" => None,
            words if words == self.model => Some(format!("Model: {words}.")),
            words => Some(format!("Model: {words} ({}).", self.model)),
        };
        let effort = self.effort().map(|effort| format!("Effort: {effort}."));
        let fast = self.fast.then(|| "Fast mode.".to_owned());
        let parts: Vec<_> = [model, effort, fast].into_iter().flatten().collect();
        parts.join(" ")
    }
}

fn capital(word: &str) -> String {
    let mut letters = word.chars();
    let first = letters.next().map(|first| first.to_uppercase().to_string());
    first.unwrap_or_default() + letters.as_str()
}

/// A model as a person says it: "claude-opus-5-5" is "Opus 5.5" and
/// "gpt-6.2-sol" is "GPT 6.2 Sol". Any other name stays as it is.
fn model_words(id: &str) -> String {
    let raw = id.trim();
    let bracket = raw.strip_suffix(']').and_then(|rest| rest.rsplit_once('['));
    let (base, window) = bracket.unwrap_or((raw, ""));
    let size = window.strip_suffix(['k', 'K', 'm', 'M']).unwrap_or("");
    let window = if !size.is_empty() && size.bytes().all(|digit| digit.is_ascii_digit()) {
        format!(" ({})", window.to_uppercase())
    } else {
        String::new()
    };
    let base = base.trim().to_lowercase();
    let claude = base
        .strip_prefix("claude")
        .and_then(|rest| rest.strip_prefix(['-', '_']));
    if let Some(name) = claude {
        let digits = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
        let name = match name.rsplit_once('-') {
            Some((name, date)) if date.len() == 8 && digits(date) => name,
            _ => name,
        };
        let name = name.strip_suffix("-latest").unwrap_or(name);
        let parts: Vec<_> = name.split('-').collect();
        let families = ["opus", "sonnet", "haiku", "fable"];
        if let Some(family) = parts.iter().find(|part| families.contains(part)) {
            let version: Vec<_> = parts.iter().copied().filter(|part| digits(part)).collect();
            let space = if version.is_empty() { "" } else { " " };
            return capital(family) + space + &version.join(".") + &window;
        }
    }
    if let Some(name) = base.strip_prefix("gpt") {
        let parts = name.split(['-', '_', ' ']).filter(|part| !part.is_empty());
        let parts = std::iter::once("GPT".to_owned()).chain(parts.map(capital));
        return parts.collect::<Vec<_>>().join(" ") + &window;
    }
    raw.to_owned()
}

/// What an agent started that goes on after its turn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Background {
    #[serde(default)]
    pub monitors: u16,
    #[serde(default)]
    pub shells: u16,
}

impl Background {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// "1 monitor and 2 shells"
    pub fn text(&self) -> String {
        let parts = [
            counted(self.monitors.into(), "monitor"),
            counted(self.shells.into(), "shell"),
        ];
        let parts: Vec<_> = parts.into_iter().flatten().collect();
        parts.join(" and ")
    }
}

/// "1 shell", "2 shells", or nothing without any.
pub fn counted(count: usize, noun: &str) -> Option<String> {
    match count {
        0 => None,
        1 => Some(format!("1 {noun}")),
        _ => Some(format!("{count} {noun}s")),
    }
}

/// What the record of an agent tells next to its words. A host that sends it
/// can also list the steps.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatFacts {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<AgentModel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<AgentPlan>,
    /// Steps of the turn at hand, until its answer is there.
    #[serde(default)]
    pub steps: u32,
    /// What runs next to its turns, each in its own words.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub monitors: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shells: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_and_phone_clear_the_status_when_an_answer_arrives() {
        let read = LiveStep {
            kind: StepKind::Read,
            state: StepState::Running,
        };
        assert_eq!(progress(true, None, false), Some("Working"));
        assert_eq!(
            progress(true, Some(read.label()), false),
            Some("Reading files")
        );
        assert_eq!(
            progress(true, Some("I checked the layout."), true),
            Some("I checked the layout.")
        );
        assert_eq!(progress(true, Some("  "), true), None);
        assert_eq!(progress(false, Some(read.label()), false), None);
        assert_eq!(progress(true, None, true), None);
    }

    #[test]
    fn a_model_reads_as_a_person_says_it() {
        for (id, words) in [
            ("claude-opus-5-5", "Opus 5.5"),
            ("claude-opus-5-5[1m]", "Opus 5.5 (1M)"),
            ("claude-3-5-sonnet-20241022", "Sonnet 3.5"),
            ("claude-haiku-latest", "Haiku"),
            ("gpt-6.2-sol", "GPT 6.2 Sol"),
            ("Fable 5.2", "Fable 5.2"),
            ("claude-next", "claude-next"),
            ("glm-5[beta]", "glm-5[beta]"),
            (" ", ""),
        ] {
            assert_eq!(model_words(id), words);
        }
        let model = AgentModel {
            model: "claude-opus-5-5".into(),
            effort: Some("Max".into()),
            fast: true,
        };
        assert_eq!(model.line(), "Opus 5.5 · max · Fast");
        assert_eq!(
            model.title(),
            "Model: Opus 5.5 (claude-opus-5-5). Effort: max. Fast mode."
        );
        let plain = AgentModel {
            model: "Fable 5.2".into(),
            ..AgentModel::default()
        };
        assert_eq!(plain.title(), "Model: Fable 5.2.");
        assert_eq!(AgentModel::default().line(), "");
    }

    #[test]
    fn background_work_is_counted_in_words() {
        let work = |monitors, shells| Background { monitors, shells }.text();
        assert_eq!(work(1, 2), "1 monitor and 2 shells");
        assert_eq!(work(0, 1), "1 shell");
        assert_eq!(work(3, 0), "3 monitors");
        assert!(work(0, 0).is_empty() && Background::default().is_empty());
    }

    #[test]
    fn a_checklist_points_at_what_is_done_now() {
        use PlanState::{Doing, Done, Todo};
        let plan = |states: &[PlanState]| AgentPlan {
            turn: 1,
            items: states
                .iter()
                .map(|state| PlanItem {
                    text: "Step".into(),
                    state: *state,
                })
                .collect(),
        };
        assert_eq!(plan(&[Done, Todo, Doing]).current(), 2);
        assert_eq!(plan(&[Done, Todo, Todo]).current(), 1);
        let all = plan(&[Done, Done]);
        assert!(all.finished() && all.done() == 2 && all.current() == 1);
        assert_eq!(plan(&[]).current(), 0);
    }

    #[test]
    fn an_older_window_or_host_leaves_out_what_it_does_not_know() {
        let step: WorkStep = serde_json::from_str(r#"{"id":4,"kind":"command"}"#).unwrap();
        assert_eq!(step.state, StepState::Done);
        assert!(step.more.is_none() && step.files.is_empty());
        assert_eq!(
            serde_json::to_string(&step).unwrap(),
            r#"{"id":4,"kind":"command","state":"done"}"#
        );
        let facts: ChatFacts = serde_json::from_str("{}").unwrap();
        assert_eq!(facts, ChatFacts::default());
    }
}
