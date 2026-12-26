//! What a question is about, before any model reads it. This only decides
//! which facts go along. It never picks an agent for a message or a change.
use super::question::Row;
use regex::Regex;
use std::sync::LazyLock;
use togle_session::{geni_work::Stage, geni_workspace::progress::folded, goals::GoalState};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Topic {
    /// Compares what agents did, or asks what to do next.
    pub analysis: bool,
    /// Asks how agents are doing.
    pub progress: bool,
    /// Asks for a change, so a review comes before the words.
    pub change: bool,
    /// Asks for a change after an analysis.
    pub follow_up: bool,
}

macro_rules! pattern {
    ($name:ident, $text:expr) => {
        static $name: LazyLock<Regex> =
            LazyLock::new(|| Regex::new($text).expect("a valid pattern"));
    };
}

pattern!(POLITE, r"^(?:(?:please|can you|could you|would you)\s+)+");
// Requests for other parts of Togle need no agent evidence.
pattern!(
    OTHER,
    r"\b(?:quota|tokens?|usage|limits?|subscription|accounts?|billing|calendar|recording|microphone|screen|meetings?|transcript|inbox|mailbox|app update|software|settings|system|version|connection|plan status|to-dos?|todos?)\b"
);
pattern!(AGENTS, r"\b(?:agents?|sessions?|workers?)\b");
pattern!(
    EDITS,
    r"\b(?:to|please|and|then|should)\s+update\s+(\w+)|^update\s+(\w+)"
);
pattern!(
    UPDATES,
    r"^(?:(?:any|latest|all|agent|session|work|project|new|my)\s+)*(?:updates?|progress|status)\b"
);
pattern!(
    ASKS,
    r"^(?:get|collect|request|show|gather|chase|check|compare|give me|read|refresh|ask|tell|send|ping|fetch|summarize|what|how)\b.*\b(?:updates?|progress|status|how (?:it|they).?s going|are .+ doing)\b"
);
pattern!(
    DOING,
    r"^(?:what (?:is|are) .+ doing|how (?:is|are) .+ (?:doing|going)|what changed|catch me up)\b"
);
// "Codex and Claude" is one list. "and tell Claude …" is a second request.
pattern!(
    SECOND,
    r"(?i)(?:\b(?:and|then|also|but|plus)\b|[,;.!?])\s*(?:(?:and|then|also|please)\s+)*(?:ask|tell|send|have|give|suggest|let|help|which|who|how|when|what|find|start|stop|run|schedule|flag|use|review|show|check|draft|open|pause|resume|turn|set|prioriti[sz]e|delegate|create|add|move|cancel|approve|reject|notify|remind|keep|report|fix|do|can|is|are|recommend|compare|summari[sz]e|rank|list|explain)\b"
);
pattern!(
    ANALYSIS,
    r"\b(?:summari[sz]e|summary|prioriti[sz]e|recommend|compare|explain|decide|why|since|yesterday|earlier|next steps?|urgent|blockers?|needs? (?:my|our) (?:attention|decision)|should|then)\b"
);
pattern!(
    DECISION,
    r"\b(?:what changed|catch me up|what (?:should|do) (?:i|we) (?:do|focus on|prioriti[sz]e)|which (?:agents?|sessions?) should|what needs my attention)\b"
);
pattern!(
    CHANGE,
    r"^(?:(?:can you|could you|please)\s+)*(delegate|schedule|run|start|stop|pause|resume|send|tell|approve|refuse|allow|enable|disable|set|change|remove|cancel|delete|create|add|invite|link|turn (?:on|off))\b\s*(\w+)?"
);
pattern!(
    THEN_CHANGE,
    r"\b(?:and|then|also)\s+(?:please\s+)?(tell|send|start|stop|pause|resume|schedule|delegate|run|create|turn (?:on|off))\b\s*(\w+)?"
);
pattern!(
    SCOPED,
    r"\b(?:updates?|progress|status)\s+(?:from|for|on|of|about)\s"
);
pattern!(SINCE, r"(?i)\bsince\b");
pattern!(
    STAFFING,
    r"(?i)\b(?:delegat\w*|schedul\w*|offload|assign|investigat\w*|release|workers?|capacity|allowance|limits?|usage|start|run|new agent|every (?:day|weekday|morning|evening))\b"
);

/// Whether it matters who can take new work. Finding out asks every computer.
pub(super) fn staffing(text: &str) -> bool {
    STAFFING.is_match(text)
}

/// "Tell me" and "tell us" ask for words, not for a change.
fn wants_change(pattern: &Regex, text: &str) -> bool {
    pattern.captures_iter(text).any(|found| {
        !(&found[1] == "tell"
            && found
                .get(2)
                .is_some_and(|to| matches!(to.as_str(), "me" | "us")))
    })
}

fn other(text: &str) -> bool {
    OTHER.is_match(text) && !AGENTS.is_match(text)
}

fn progress(text: &str) -> bool {
    let text = POLITE.replace(text, "");
    if other(&text) {
        return false;
    }
    let edits = EDITS.captures_iter(&text).any(|found| {
        let word = |index| found.get(index).map(|word| word.as_str());
        word(1).is_some_and(|word| !matches!(word, "me" | "us"))
            || word(2)
                .is_some_and(|word| !matches!(word, "me" | "us" | "from" | "on" | "for" | "about"))
    });
    !edits && (UPDATES.is_match(&text) || ASKS.is_match(&text) || DOING.is_match(&text))
}

/// The first request, without a second one or the time it looks back to.
fn first(text: &str) -> &str {
    let end = SECOND.find(text).map_or(text.len(), |found| found.start());
    &text[..end]
}

impl Topic {
    pub fn of(text: &str) -> Self {
        let text = text.trim().to_lowercase();
        let start = first(&text);
        let second = start.len() < text.len();
        let analysis = !other(start)
            && (DECISION.is_match(start)
                || progress(start) && (second || ANALYSIS.is_match(&text)));
        let follow_up = analysis && wants_change(&THEN_CHANGE, &text);
        Self {
            analysis,
            progress: !analysis && progress(&text),
            change: follow_up || wants_change(&CHANGE, &text),
            follow_up,
        }
    }

    /// Whether the last messages of agents belong to the first facts.
    pub fn evidence(self) -> bool {
        self.analysis || self.progress
    }

    pub fn stage(self) -> Stage {
        if self.analysis {
            Stage::Comparing
        } else if self.progress {
            Stage::Sessions
        } else {
            Stage::Answering
        }
    }
}

/// Every word has to occur, each in any column: a computer, an agent, a part
/// of the title or a state.
pub(super) fn matches(row: &Row, query: &str) -> bool {
    let text = folded(&format!(
        "{} {} {} {} {} {}",
        row.session.title,
        row.agent(),
        row.host,
        row.project,
        row.status(),
        row.session.state.label(),
    ));
    folded(query)
        .split_whitespace()
        .all(|word| text.contains(word))
}

fn plain(text: &str) -> String {
    let words: Vec<_> = folded(text)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect();
    format!(" {} ", words.join(" "))
}

fn state(words: &str) -> Option<GoalState> {
    let has = |names: &[&str]| {
        names
            .iter()
            .any(|name| words.contains(&format!(" {name} ")))
    };
    if has(&["running", "active", "working"]) {
        Some(GoalState::Working)
    } else if has(&["waiting", "blocked"]) {
        Some(GoalState::Waiting)
    } else if has(&["idle", "finished", "completed"]) {
        Some(GoalState::Idle)
    } else {
        None
    }
}

/// The agents that a question names, or all of them. Names of the same kind
/// add up: "Codex and Claude on VEGA" means both of them on that computer.
pub(super) fn scope(text: &str, rows: &[Row]) -> Vec<usize> {
    let all = || (0..rows.len()).collect::<Vec<_>>();
    let start = first(text);
    let start = SINCE.split(start).next().unwrap_or(start);
    let words = plain(start);
    if !SCOPED.is_match(words.trim_start()) {
        return all();
    }
    let columns: [fn(&Row) -> Vec<String>; 3] = [
        |row| {
            let label = row.session.agent.label().to_owned();
            let short = label.split_whitespace().next().unwrap_or("").to_owned();
            [Some(label), Some(short), row.marks.account.clone()]
                .into_iter()
                .flatten()
                .collect()
        },
        |row| vec![row.host.clone()],
        |row| vec![row.session.title.clone(), row.project.clone()],
    ];
    let mut kept = all();
    let mut named = false;
    for names in columns {
        let hit = |row: &Row| {
            names(row).iter().any(|name| {
                let name = plain(name);
                name.trim().len() > 1 && words.contains(&name)
            })
        };
        if rows.iter().any(hit) {
            named = true;
            kept.retain(|index| hit(&rows[*index]));
        }
    }
    if let Some(state) = state(&words) {
        named = true;
        kept.retain(|index| rows[*index].session.state == state);
    }
    if named { kept } else { all() }
}

#[cfg(test)]
mod tests {
    use super::super::tests::row;
    use super::*;
    use togle_session::Provider;

    #[test]
    fn a_question_brings_the_facts_it_needs() {
        for text in [
            "What should I do next?",
            "What needs my attention",
            "Catch me up",
            "Compare progress from Codex and Claude",
            "What changed since yesterday?",
            "Summarize updates from all agents",
        ] {
            assert!(Topic::of(text).analysis, "{text}");
        }
        for text in [
            "How are my agents doing?",
            "Get updates from Codex",
            "Any progress",
            "Can you check status of the menu work",
        ] {
            let topic = Topic::of(text);
            assert!(topic.progress && !topic.analysis, "{text}");
        }
        for text in [
            "How much quota is left?",
            "What meetings do I have today?",
            "Update the readme",
            "Please update my inbox settings",
            "Who are you?",
        ] {
            assert!(!Topic::of(text).evidence(), "{text}");
        }
    }

    #[test]
    fn only_a_request_for_a_change_asks_for_a_review_first() {
        for text in [
            "Tell Codex to add tests",
            "Please stop the menu agent",
            "Can you delegate a release check",
            "Turn on YOLO for the menu agent",
        ] {
            assert!(Topic::of(text).change, "{text}");
        }
        for text in [
            "Tell me what Codex did",
            "What is running?",
            "Should I stop it?",
            "tell us how it went",
        ] {
            assert!(!Topic::of(text).change, "{text}");
        }
        let both = Topic::of("What changed since yesterday, then tell Codex to continue");
        assert!(both.analysis && both.change && both.follow_up);
        let words = Topic::of("What changed since yesterday, and tell me why");
        assert!(words.analysis && !words.change);
    }

    #[test]
    fn names_of_one_kind_add_up_and_kinds_narrow_each_other() {
        let mut rows = [
            row(1, "Sort the list", "DESK", GoalState::Working),
            row(2, "Fix the filter", "VEGA", GoalState::Idle),
            row(3, "Write notes", "VEGA", GoalState::Waiting),
        ];
        rows[1].session.agent = Provider::Claude;
        let named = |text: &str| scope(text, &rows);
        assert_eq!(named("Summarize updates from Codex"), [0, 2]);
        assert_eq!(
            named("Compare updates from Codex and Claude on VEGA"),
            [1, 2]
        );
        assert_eq!(named("Get updates from waiting agents"), [2]);
        assert_eq!(named("Summarize updates for fix the filter"), [1]);
        assert_eq!(named("What should I do next?"), [0, 1, 2]);
        assert_eq!(named("Get progress of everything"), [0, 1, 2]);
        assert!(matches(&rows[1], "claude vega filter"));
        assert!(!matches(&rows[1], "codex filter"));
        assert!(matches(&rows[2], ""));
    }
}
