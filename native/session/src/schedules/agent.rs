//! "Ask Codex to review builds" names who does the work. The name only
//! filters a computer's own list of agents. A write still uses the key and
//! the grant from that list.
use super::chat::normalized;
use crate::geni_workspace::HostPreference;

/// The computer whose agents could do the work.
#[derive(Clone, Copy)]
pub struct Place<'a> {
    pub name: &'a str,
    pub server: bool,
    pub runs_geni: bool,
}

/// The task without its agent, and the positions of the agents it may use.
#[derive(Debug, PartialEq, Eq)]
pub struct Assignment {
    pub task: String,
    pub agents: Vec<usize>,
}

fn after_verb(text: &str) -> Option<&str> {
    let (verb, rest) = text.trim_start().split_once(char::is_whitespace)?;
    let asks = ["ask", "have", "use"];
    asks.iter()
        .any(|word| verb.eq_ignore_ascii_case(word))
        .then(|| {
            let rest = rest.trim_start();
            rest.split_once(char::is_whitespace)
                .filter(|(word, _)| word.eq_ignore_ascii_case("my"))
                .map_or(rest, |(_, rest)| rest)
        })
}

/// Whether the request says who should do the work.
pub fn is_named(text: &str) -> bool {
    after_verb(text).is_some()
}

/// Agent names look like "Team · Codex", with a third part for duplicates.
fn labels(agent: &str) -> Vec<String> {
    let Some((profile, rest)) = agent.split_once(" · ") else {
        return vec![agent.to_owned()];
    };
    let provider = rest.split_once(" · ").map_or(rest, |(name, _)| name);
    let mut labels = vec![
        profile.to_owned(),
        format!("{profile} profile"),
        provider.to_owned(),
        format!("{profile} {provider}"),
    ];
    if provider == "Claude Code" {
        labels.extend(["Claude".to_owned(), format!("{profile} Claude")]);
    }
    labels
}

/// How many words of `text` spell one of this agent's names.
fn spelled(text: &[&str], agent: &str) -> usize {
    let words = |label: &String| label.split_whitespace().count();
    labels(agent)
        .iter()
        .filter(|label| {
            let count = words(label);
            count < text.len() && normalized(&text[..count].join(" ")) == normalized(label)
        })
        .map(words)
        .max()
        .unwrap_or_default()
}

/// Absent when this computer has no such agent, or when the request names
/// another computer. Nothing falls back to an agent the person didn't name.
pub fn assign<'a>(
    text: &str,
    place: Place<'_>,
    agents: impl Iterator<Item = &'a str>,
) -> Option<Assignment> {
    let Some(named) = after_verb(text) else {
        return Some(Assignment {
            task: text.to_owned(),
            agents: agents.enumerate().map(|(index, _)| index).collect(),
        });
    };
    let words = named.split_whitespace().collect::<Vec<_>>();
    let mut longest = 0;
    let mut found = Vec::new();
    for (index, agent) in agents.enumerate() {
        let count = spelled(&words, agent);
        if count > longest {
            longest = count;
            found.clear();
        }
        if count == longest && count > 0 {
            found.push(index);
        }
    }
    let mut rest = &words[longest..];
    if found.is_empty() {
        return None;
    }
    // "Use Codex on Work PC to review builds" also names the computer.
    if rest.first()?.eq_ignore_ascii_case("on") {
        let end = rest
            .iter()
            .position(|word| word.eq_ignore_ascii_case("to"))?;
        let wanted = HostPreference::new(&rest[1..end].join(" "))?;
        if !wanted.matches(place.name, place.server, place.runs_geni) {
            return None;
        }
        rest = &rest[end..];
    }
    if rest.first()?.eq_ignore_ascii_case("to") {
        rest = &rest[1..];
    }
    // "Ask Team Codex …" where Team isn't a Codex profile names nobody.
    let first = normalized(rest.first()?);
    if ["claude", "codex", "hermes"].contains(&first.as_str()) {
        return None;
    }
    Some(Assignment {
        task: rest.join(" "),
        agents: found,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const AGENTS: [&str; 4] = [
        "Quality · Claude Code",
        "Team · Codex",
        "Team QA · Codex",
        "Planning",
    ];

    fn at<'a>(name: &'a str) -> Place<'a> {
        Place {
            name,
            server: name == "VEGA",
            runs_geni: name == "Laptop",
        }
    }

    fn read(text: &str, name: &str) -> Option<(String, Vec<usize>)> {
        assign(text, at(name), AGENTS.into_iter()).map(|work| (work.task, work.agents))
    }

    #[test]
    fn the_longest_name_wins_and_the_task_keeps_its_own_words() {
        let work = |text| read(text, "Laptop");
        for (text, task, agents) in [
            ("Review builds", "Review builds", vec![0, 1, 2, 3]),
            (
                "Ask my Team QA profile to check the queue",
                "check the queue",
                vec![2],
            ),
            ("Have Codex check tests", "check tests", vec![1, 2]),
            ("Use Claude Code to read tests", "read tests", vec![0]),
            ("ask claude to read tests", "read tests", vec![0]),
            ("Use Planning to list risks", "list risks", vec![3]),
        ] {
            assert_eq!(work(text), Some((task.into(), agents)), "{text}");
        }
        for text in [
            "Ask Unavailable to check tests",
            "Ask Quality Codex to check tests",
            "Use Team to",
            "Use Team",
            "Have lunch",
        ] {
            assert_eq!(work(text), None, "{text}");
        }
    }

    #[test]
    fn a_named_computer_is_never_replaced() {
        let text = "Use Codex on VEGA to check on staging";
        assert_eq!(
            read(text, "VEGA"),
            Some(("check on staging".into(), vec![1, 2]))
        );
        assert_eq!(read(text, "Laptop"), None);
        assert!(read("Use Codex on my VPS to check tests", "VEGA").is_some());
        assert!(read("Use Codex on this computer to check tests", "VEGA").is_none());
        assert!(read("Use Codex on this computer to check tests", "Laptop").is_some());
        // Without "to", the computer's name has no clear end.
        assert_eq!(read("Have Codex on Work PC read files", "Work PC"), None);
    }
}
