//! Route plain agent status checks to the existing read-only browser.
//! This module only filters already authorized rows. It never chooses a
//! destination for a message, a command or a new session.
use crate::goals::{GoalSession, GoalState};
use unicode_normalization::UnicodeNormalization;

pub fn folded(s: &str) -> String {
    s.nfkc().flat_map(char::to_lowercase).collect()
}

fn words(s: &str) -> Vec<String> {
    folded(s)
        .split(|ch: char| !ch.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

fn strip_polite<'a>(mut raw: &'a [&'a str]) -> &'a [&'a str] {
    while let ["please", tail @ ..] | ["can" | "could" | "would", "you", tail @ ..] = raw {
        raw = tail;
    }
    raw
}

const OTHER_TOPICS: &[&str] = &[
    "account",
    "accounts",
    "billing",
    "usage",
    "quota",
    "token",
    "tokens",
    "limit",
    "limits",
    "subscription",
    "calendar",
    "meeting",
    "meetings",
    "mailbox",
    "inbox",
    "transcript",
    "microphone",
    "screen",
    "recording",
    "settings",
    "software",
    "version",
    "system",
    "connection",
    "todos",
    "todo",
];
const ANALYSIS_OR_ACTION: &[&str] = &[
    "summarize",
    "summarise",
    "summary",
    "prioritize",
    "prioritise",
    "recommend",
    "compare",
    "explain",
    "decide",
    "why",
    "since",
    "yesterday",
    "earlier",
    "next",
    "urgent",
    "blocker",
    "blockers",
    "should",
    "then",
    "attention",
    "decision",
    "schedule",
    "draft",
    "approve",
    "reject",
    "run",
    "start",
    "stop",
    "fix",
    "create",
    "remove",
    "write",
    "change",
    "delegate",
];
const REQUEST_VERBS: &[&str] = &[
    "get", "collect", "request", "show", "gather", "chase", "check", "read", "refresh", "ask",
    "tell", "send", "ping", "fetch", "what", "how",
];
const GENERIC: &[&str] = &[
    "the",
    "my",
    "our",
    "any",
    "an",
    "a",
    "their",
    "all",
    "each",
    "both",
    "shared",
    "working",
    "active",
    "running",
    "waiting",
    "idle",
    "finished",
    "completed",
    "failed",
    "stopped",
    "offline",
    "online",
    "new",
    "latest",
    "tasks",
    "task",
    "work",
    "progress",
    "update",
    "updates",
    "status",
    "everyone",
    "doing",
    "going",
    "me",
    "us",
    "please",
    "now",
    "and",
    "or",
    "from",
    "about",
    "for",
    "on",
    "in",
    "of",
    "at",
    "with",
    "is",
    "are",
    "has",
    "been",
    "devices",
    "device",
    "projects",
    "project",
    "give",
    "can",
    "you",
    "could",
    "would",
    "right",
];

fn agent_noun(token: &str) -> bool {
    matches!(
        token,
        "agent" | "agents" | "session" | "sessions" | "worker" | "workers"
    )
}

fn other_topic(input: &[&str]) -> bool {
    !input.iter().any(|token| agent_noun(token))
        && (input.iter().any(|token| OTHER_TOPICS.contains(token))
            || input.windows(2).any(|part| {
                matches!(
                    part,
                    ["to", "do" | "dos"] | ["plan", "status"] | ["app", "update" | "updates"]
                )
            }))
}

fn follow_up(word: &str) -> bool {
    matches!(
        word,
        "ask"
            | "tell"
            | "send"
            | "have"
            | "give"
            | "suggest"
            | "let"
            | "help"
            | "which"
            | "who"
            | "how"
            | "when"
            | "what"
            | "find"
            | "flag"
            | "use"
            | "review"
            | "show"
            | "check"
            | "open"
            | "pause"
            | "resume"
            | "turn"
            | "set"
            | "add"
            | "move"
            | "cancel"
            | "notify"
            | "remind"
            | "keep"
            | "report"
            | "do"
            | "can"
            | "is"
            | "are"
            | "rank"
            | "list"
            | "ping"
            | "please"
    )
}

fn simple_request(text: &str) -> bool {
    if text.is_empty()
        || text.starts_with('/')
        || text.chars().count() > 240
        || text.contains(['\r', '\n'])
    {
        return false;
    }
    let input = words(text);
    let input = input.iter().map(String::as_str).collect::<Vec<_>>();
    let input = strip_polite(&input);
    let Some(&start) = input.first() else {
        return false;
    };
    if other_topic(input)
        || matches!(
            input,
            ["what", "are", "you", "doing", ..] | ["what", "changed", ..]
        )
    {
        return false;
    }
    // Never consume an analysis, an edit or a second instruction as a filter.
    if input.iter().any(|word| ANALYSIS_OR_ACTION.contains(word))
        || input
            .windows(2)
            .any(|pair| matches!(pair, ["and"|"also"|"plus"|"but",word] if follow_up(word)))
        || text
            .split([',', ';', '.', '!', '?'])
            .skip(1)
            .any(|tail| words(tail).first().is_some_and(|word| follow_up(word)))
    {
        return false;
    }
    if let ["update", word, ..] = input
        && !matches!(*word, "me" | "us" | "from" | "on" | "for" | "about")
    {
        return false;
    }
    if input.windows(3).any(
        |part| matches!(part,["and"|"please"|"to","update",word] if !matches!(*word,"me"|"us")),
    ) {
        return false;
    }
    let noun = |word: &str| matches!(word, "update" | "updates" | "progress" | "status");
    let prefix = input.iter().copied().find(|token| {
        !matches!(
            *token,
            "any" | "latest" | "all" | "agent" | "session" | "work" | "project" | "new" | "my"
        )
    });
    if prefix.is_some_and(noun) {
        return true;
    }
    if REQUEST_VERBS.contains(&start) || input.starts_with(&["give", "me"]) {
        return input.iter().any(|word| noun(word))
            || matches!(
                input,
                ["what", "are" | "is", .., "doing"] | ["how", "are" | "is", .., "doing" | "going"]
            );
    }
    false
}

pub fn updates_command(text: &str) -> Option<&str> {
    let text = text.trim();
    let prefix = "/updates";
    if text
        .get(..prefix.len())
        .is_some_and(|s| s.eq_ignore_ascii_case(prefix))
    {
        let tail = &text[prefix.len()..];
        return (tail.is_empty() || tail.starts_with(char::is_whitespace)).then(|| tail.trim());
    }
    if matches!(
        text.trim_end_matches('?')
            .trim_end()
            .to_ascii_lowercase()
            .as_str(),
        "show agent updates" | "show updates" | "agent updates" | "latest updates"
    ) {
        return Some("");
    }
    simple_request(text).then_some(text)
}

fn common(token: &str) -> bool {
    agent_noun(token) || GENERIC.contains(&token) || REQUEST_VERBS.contains(&token)
}

/// The other words for this state of a session. None for any other word.
fn state(word: &str) -> Option<&'static [&'static str]> {
    Some(match word {
        "working" | "waiting" | "offline" => &[],
        "active" | "running" => &["working"],
        "idle" => &["done"],
        "finished" | "completed" | "stopped" => &["idle", "done"],
        _ => return None,
    })
}

/// What a request for updates names, for [`fits`]. One word of each group has
/// to fit: "Codex and Claude on VEGA" asks for either agent on that computer.
pub fn wanted(request: &str) -> Vec<Vec<String>> {
    // Outside a sentence every word is a part of a name.
    let sentence = simple_request(request);
    let said = match sentence {
        true => words(request),
        false => folded(request)
            .split_whitespace()
            .map(str::to_owned)
            .collect(),
    };
    let mut groups: Vec<Vec<String>> = Vec::new();
    let mut or = false;
    for word in said {
        let others = state(&word);
        if sentence {
            match word.as_str() {
                "and" | "or" => {
                    or = !groups.is_empty();
                    continue;
                }
                "from" | "on" | "in" | "at" | "for" | "about" | "with" => {
                    or = false;
                    continue;
                }
                // "Claude Code" is one agent.
                "code"
                    if groups
                        .last()
                        .is_some_and(|last| last.ends_with(&["claude".into()])) =>
                {
                    continue;
                }
                word if others.is_none() && common(word) => continue,
                _ => {}
            }
        }
        let mut names = vec![word];
        names.extend(
            others
                .into_iter()
                .flatten()
                .map(|other| (*other).to_owned()),
        );
        match groups.last_mut() {
            Some(last) if or => last.append(&mut names),
            _ => groups.push(names),
        }
        or = false;
    }
    groups
}

/// Whether a session with these names fits what someone asked for.
pub fn fits(wanted: &[Vec<String>], named: &str) -> bool {
    let named = folded(named);
    let has = |word: &String| named.contains(word.as_str());
    wanted.iter().all(|group| group.iter().any(has))
}

#[derive(Clone, Copy)]
enum Column {
    Provider,
    Device,
    Task,
}

fn labels<'a>(row: &'a GoalSession, host: &'a str, dimension: Column) -> [&'a str; 2] {
    let (device, project) = if row.target.host.is_some() {
        row.project
            .split_once(" · ")
            .unwrap_or(("", row.project.as_str()))
    } else {
        (host, row.project.as_str())
    };
    match dimension {
        Column::Provider => [
            row.agent.label(),
            row.agent.label().split_whitespace().next().unwrap_or(""),
        ],
        Column::Device => [device, ""],
        Column::Task => [&row.title, project],
    }
}

/// Intersect device, provider, project/title and state. Within one column a
/// request for "Codex and Claude" means either provider. Unknown names must
/// leave an empty list, even when the other half of the scope is familiar.
pub fn select<'a>(
    query: &str,
    host: &str,
    rows: impl Iterator<Item = &'a GoalSession>,
) -> Option<Vec<bool>> {
    if query.trim().is_empty() {
        return None;
    }
    let mut tokens = words(query);
    if tokens.len() > 120 {
        return None;
    }
    if !simple_request(query)
        && !tokens.iter().any(|word| {
            matches!(
                word.as_str(),
                "and"
                    | "or"
                    | "from"
                    | "for"
                    | "on"
                    | "about"
                    | "waiting"
                    | "running"
                    | "active"
                    | "finished"
                    | "completed"
                    | "offline"
                    | "failed"
                    | "stopped"
            )
        })
    {
        return None;
    }
    let has = |names: &[&str]| tokens.iter().any(|s| names.contains(&s.as_str()));
    let state = if has(&["working", "active", "running"]) {
        Some(GoalState::Working)
    } else if has(&["waiting"]) {
        Some(GoalState::Waiting)
    } else if has(&["idle", "finished", "completed"]) {
        Some(GoalState::Idle)
    } else {
        None
    };
    let unavailable = has(&["offline", "failed", "stopped"]);
    let rows = rows.collect::<Vec<_>>();
    let mut selected = rows
        .iter()
        .map(|row| !unavailable && state.is_none_or(|value| value == row.state))
        .collect::<Vec<_>>();
    for dimension in [Column::Provider, Column::Device, Column::Task] {
        let mut found = vec![false; rows.len()];
        let mut remove = vec![false; tokens.len()];
        for (index, row) in rows.iter().enumerate() {
            for label in labels(row, host, dimension) {
                let name = words(label);
                if name.is_empty()
                    || (name.len() == 1 && (common(&name[0]) || name[0].chars().count() < 2))
                {
                    continue;
                }
                for (i, part) in tokens.windows(name.len()).enumerate() {
                    if part == name {
                        found[index] = true;
                        remove[i..i + part.len()].fill(true);
                    }
                }
            }
        }
        if remove.iter().any(|matched| *matched) {
            for (keep, matched) in selected.iter_mut().zip(found) {
                *keep &= matched;
            }
            for (token, used) in tokens.iter_mut().zip(remove) {
                if used {
                    token.clear();
                }
            }
        }
    }
    if tokens
        .iter()
        .any(|token| !token.is_empty() && !common(token))
    {
        selected.fill(false);
    }
    Some(selected)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Provider, goals::GoalTarget};

    fn sample(
        id: u64,
        title: &str,
        agent: Provider,
        paired: bool,
        state: GoalState,
    ) -> GoalSession {
        GoalSession {
            target: GoalTarget {
                host: paired.then(|| "not-a-label".into()),
                session: id,
                version: "never-match-this".into(),
            },
            title: title.into(),
            project: if paired {
                "Work laptop · Preview app"
            } else {
                "Store"
            }
            .into(),
            agent,
            state,
            review: None,
            can_send: false,
        }
    }

    #[test]
    fn names_intersect_by_column_without_using_hidden_ids() {
        use GoalState::{Idle, Waiting, Working};
        use Provider::{Claude, Codex};
        let rows = [
            sample(1, "Export", Codex, false, Working),
            sample(2, "Pricing", Claude, true, Working),
            sample(3, "Preview", Codex, true, Idle),
            sample(4, "Settings", Claude, false, Waiting),
        ];
        for (query, expected) in [
            ("Get updates from Claude on Work laptop", vec![2]),
            (
                "Get updates from Codex and Claude on Work laptop",
                vec![2, 3],
            ),
            ("Get updates on Work laptop from working agents", vec![2]),
            ("Get updates from Claude on Missing laptop", vec![]),
            ("Get updates from Claude Code", vec![2, 4]),
            ("Ask all agents for an update", vec![1, 2, 3, 4]),
            ("What are waiting agents doing?", vec![4]),
            ("Please check the status of Pricing", vec![2]),
            ("Ask Claude for a status update", vec![2, 4]),
            ("How are my idle agents doing?", vec![3]),
            ("Get updates on preview app", vec![2, 3]),
            ("Get updates from Ｃｏｄｅｘ", vec![1, 3]),
            ("Show progress on not-a-label", vec![]),
            ("Get updates on never-match-this", vec![]),
            ("Get updates from Export and missing", vec![]),
            ("Show updates for offline agents", vec![]),
        ] {
            let raw =
                updates_command(query).unwrap_or_else(|| panic!("Expected progress for {query}"));
            let selected = select(raw, "This computer", rows.iter()).expect("a plain status check");
            let actual: Vec<_> = rows
                .iter()
                .zip(selected)
                .filter_map(|(row, yes)| yes.then_some(row.target.session))
                .collect();
            assert_eq!(actual, expected, "{query}");
        }
    }

    #[test]
    fn a_request_finds_the_sessions_that_it_names() {
        let rows = [
            "Export Store Codex Studio PC working",
            "Pricing Preview app Claude Code Work laptop working",
            "Preview Preview app Codex Work laptop idle",
            "Settings Store Claude Code Studio PC waiting needs input",
        ];
        for (request, expected) in [
            ("", vec![0, 1, 2, 3]),
            ("Codex", vec![0, 2]),
            ("store claude", vec![3]),
            ("active", vec![0, 1]),
            ("claude vega", vec![]),
            ("Get updates from Claude on Work laptop", vec![1]),
            (
                "Get updates from Codex and Claude Code on Work laptop",
                vec![1, 2],
            ),
            ("Get updates from Claude on Missing laptop", vec![]),
            ("Ask all agents for an update", vec![0, 1, 2, 3]),
            ("What are waiting agents doing?", vec![3]),
            ("Please check the status of Pricing", vec![1]),
            ("How are my idle agents doing?", vec![2]),
            ("Show updates for finished agents", vec![2]),
            ("Show updates for offline agents", vec![]),
            ("Get updates from Ｃｏｄｅｘ", vec![0, 2]),
        ] {
            let asked = wanted(request);
            let found: Vec<_> = (0..rows.len())
                .filter(|at| fits(&asked, rows[*at]))
                .collect();
            assert_eq!(found, expected, "{request}");
        }
    }

    #[test]
    fn preserve_personal_activity_skills_edits_and_follow_ups() {
        for query in [
            "Check my account status",
            "Get the meeting status",
            "Update the app",
            "Ask Claude to update the file",
            "Who is working?",
            "What are you doing right now?",
            "What changed?",
            "Compare progress on Export",
            "What is the status since yesterday?",
            "Get updates from Claude and tell Codex to run tests",
            "Status and then explain next steps",
            "Check software updates",
            "Check to-do status",
            "/progress",
            "/updates2",
            "/updates🚀",
            "Get updates from Claude. Send me a message",
            "Get updates from Claude and pause the session",
            "Check agent status, can you help me?",
            "Check progress and list open issues",
        ] {
            assert_eq!(updates_command(query), None, "{query}");
        }
    }
}
