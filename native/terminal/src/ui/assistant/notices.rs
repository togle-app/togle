//! Live agent and work alerts above the Geni composer. They are never
//! part of the conversation or a model request.

pub struct Notice {
    pub title: String,
    pub detail: String,
    pub action: &'static str,
}

impl Notice {
    /// `agent` is the CLI that waits, such as Claude Code.
    pub fn waiting(agent: &str, detail: String, question: bool) -> Self {
        let verb = if question {
            "needs an answer"
        } else {
            "is waiting"
        };
        Self {
            title: format!("{agent} {verb}"),
            detail,
            action: if question { "Answer" } else { "Review" },
        }
    }
}

#[cfg(all(test, feature = "window"))]
mod tests {
    use super::*;

    #[test]
    fn a_question_asks_for_an_answer_and_a_finished_turn_for_a_review() {
        let notice = Notice::waiting("Claude Code", "Invoice import · VEGA".into(), true);
        assert_eq!(notice.title, "Claude Code needs an answer");
        assert_eq!(notice.action, "Answer");
        let notice = Notice::waiting("Codex", "Pricing · VEGA".into(), false);
        assert_eq!(notice.title, "Codex is waiting");
        assert_eq!(notice.action, "Review");
    }
}
