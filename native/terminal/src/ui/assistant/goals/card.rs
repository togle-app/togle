//! The current goal. It keeps its own place above the conversation, which
//! follows the newest message and would carry the goal's actions away.
use super::{Goals, Request, Screen};
use togle_session::{
    AttentionId,
    goals::{GoalSession, GoalView},
};

/// The current goal, for a page that draws it itself.
pub struct GoalSummary<'a> {
    pub title: Option<&'a str>,
    /// How far it is, and what is missing.
    pub facts: Vec<String>,
    pub problem: Option<&'a str>,
    /// What someone can do now.
    pub steps: Vec<(String, GoalStep)>,
}

/// One thing to do about the current goal.
#[derive(Clone, Debug, PartialEq)]
pub struct GoalStep(Step);

/// What a press on the card asks for.
#[derive(Clone, Debug, PartialEq)]
enum Step {
    Refresh,
    Edit,
    Sessions,
    /// Asks about the session that waits for a decision.
    Decide(AttentionId),
    /// Finds the session that waits on its own computer first.
    Locate(Request),
    Plan,
    /// Shows the plan, or the edits that outlived it.
    Review,
}

impl Goals {
    /// There is no goal, and nothing went wrong with one.
    fn quiet(&self) -> bool {
        let named = self.view.as_ref().is_some_and(|view| view.title.is_some());
        !self.available
            || self.shown()
            || self.problem.is_none() && self.recovered.is_empty() && !named
    }

    /// What someone should know about the current goal. While `enabled` is
    /// not set, it only says how far the goal is.
    pub fn summary(&self, enabled: bool) -> Option<GoalSummary<'_>> {
        if self.quiet() {
            return None;
        }
        let mut facts = Vec::new();
        let mut steps = Vec::new();
        if self.problem.is_some() {
            steps.push(("Refresh goal".to_owned(), Step::Refresh));
        }
        if !self.recovered.is_empty() {
            steps.push(("Review edits".to_owned(), Step::Review));
        }
        let view = self.view.as_ref().filter(|view| view.title.is_some());
        if let Some(view) = view {
            facts.push(view.progress());
            if view.missing > 0 {
                facts.push(format!("{} unavailable", view.missing));
            }
            steps.extend(self.steps(view));
        }
        if !enabled || self.writing() {
            steps.clear();
        }
        Some(GoalSummary {
            title: view.and_then(|view| view.title.as_deref()),
            facts,
            problem: self.problem.as_deref(),
            steps: steps
                .into_iter()
                .map(|(words, step)| (words, GoalStep(step)))
                .collect(),
        })
    }

    fn steps(&self, view: &GoalView) -> Vec<(String, Step)> {
        let mut steps = Vec::new();
        let planning = self
            .plan
            .as_ref()
            .is_some_and(|plan| plan.summary.is_none());
        if let Some(row) = view.blocker() {
            steps.push(("Review blocker".to_owned(), decide(view, row)));
        }
        if self.plan.is_some() {
            let words = if planning {
                "Planning…"
            } else {
                "Review plan"
            };
            steps.push((words.to_owned(), Step::Review));
        }
        if !view.linked.is_empty() && view.can_plan && !planning && !self.review_blocked() {
            steps.push(("Plan next steps".to_owned(), Step::Plan));
        }
        match view.linked.len() {
            0 => {}
            1 => steps.push(("1 session".to_owned(), Step::Sessions)),
            count => steps.push((format!("{count} sessions"), Step::Sessions)),
        }
        if !planning {
            steps.push(("Edit goal".to_owned(), Step::Edit));
        }
        steps
    }

    /// Takes one of the steps of the summary. Returns the question that the
    /// blocked agent asks here.
    pub fn step(&mut self, step: GoalStep) -> Option<AttentionId> {
        self.follow(step.0)
    }

    fn follow(&mut self, step: Step) -> Option<AttentionId> {
        match step {
            Step::Refresh => {
                self.problem = None;
                self.checked = None;
            }
            Step::Edit => self.open(""),
            Step::Sessions => self.list_sessions(),
            Step::Decide(id) => return Some(id),
            Step::Locate(request) => {
                self.list_sessions();
                self.queued = Some(request);
                self.problem = None;
            }
            Step::Plan => self.start_plan(),
            Step::Review => self.screen = Screen::Plan,
        }
        None
    }
}

/// The number of a question means nothing on another computer. The exact
/// session has to be found there first.
fn decide(view: &GoalView, row: &GoalSession) -> Step {
    row.review.map_or_else(
        || {
            Step::Locate(Request::Open {
                at: Some(view.at.clone()),
                target: row.target.clone(),
            })
        },
        Step::Decide,
    )
}
