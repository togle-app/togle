//! The order in which a phone shows a conversation. Everything the agent did
//! in one turn stands in a single place, before its first answer.
use super::{person::Yours, reply::Reply};
use togle_session::ChatSteps;

/// One line of a conversation, as its computer shares it.
#[derive(Clone, Debug)]
pub enum Line<'a> {
    You(Yours<'a>),
    Agent(Reply<'a>),
    /// Work in the words of a computer that shares it on its own line.
    Work {
        key: &'a str,
        text: &'a str,
    },
}

impl Line<'_> {
    pub(super) fn key(&self) -> &str {
        match self {
            Self::You(yours) => yours.key,
            Self::Agent(reply) => reply.key,
            Self::Work { key, .. } => key,
        }
    }

    /// Goes on with the answer of the line before.
    fn goes_on(&self) -> bool {
        matches!(self, Self::Agent(reply) if reply.steps.is_empty() && reply.says())
    }
}

/// What stands one below the other.
#[derive(Debug)]
pub(super) enum Part<'l, 'a> {
    /// What the agent did in one turn. `first` is the line it began with.
    Work {
        first: usize,
        steps: ChatSteps,
        lines: Vec<&'a str>,
    },
    You(usize, &'l Yours<'a>),
    /// The first part of an answer has all of it, for its options.
    Agent(usize, &'l Reply<'a>, Option<&'l [Line<'a>]>),
}

pub(super) fn parts<'l, 'a>(lines: &'l [Line<'a>]) -> Vec<Part<'l, 'a>> {
    let mut parts = Vec::new();
    // Where the work of this turn stands.
    let mut work = None;
    let mut answering = false;
    for (index, line) in lines.iter().enumerate() {
        let (did, text) = match line {
            Line::You(_) => (ChatSteps::default(), None),
            Line::Agent(reply) => (reply.steps, None),
            Line::Work { text, .. } => (ChatSteps::default(), Some(*text)),
        };
        if !did.is_empty() || text.is_some() {
            let place = *work.get_or_insert_with(|| {
                parts.push(Part::Work {
                    first: index,
                    steps: ChatSteps::default(),
                    lines: Vec::new(),
                });
                parts.len() - 1
            });
            if let Part::Work { steps, lines, .. } = &mut parts[place] {
                steps.add(did);
                lines.extend(text);
            }
        }
        match line {
            Line::You(yours) => {
                work = None;
                parts.push(Part::You(index, yours));
            }
            Line::Agent(reply) if reply.says() => {
                let begins = !answering || !line.goes_on();
                let whole = begins.then(|| {
                    let more = lines[index + 1..].iter().take_while(|line| line.goes_on());
                    &lines[index..=index + more.count()]
                });
                parts.push(Part::Agent(index, reply, whole));
            }
            _ => (),
        }
        answering = matches!(line, Line::Agent(reply) if reply.says());
    }
    parts
}

/// All of an answer, as the agent wrote it.
pub(super) fn words(lines: &[Line<'_>]) -> String {
    let said = lines.iter().filter_map(|line| match line {
        Line::Agent(reply) => Some(reply.text),
        _ => None,
    });
    said.collect::<Vec<_>>().join("\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn you(key: &str) -> Line<'_> {
        Line::You(Yours {
            key,
            text: "Please",
            ..Yours::default()
        })
    }

    fn agent(text: &str, reads: u16) -> Line<'_> {
        Line::Agent(Reply {
            text,
            steps: ChatSteps {
                reads,
                ..ChatSteps::default()
            },
            ..Reply::default()
        })
    }

    fn work(text: &str) -> Line<'_> {
        Line::Work { key: "", text }
    }

    /// One word for every part: how much work, who, and what can be copied.
    fn shown(lines: &[Line<'_>]) -> Vec<String> {
        let parts = parts(lines).into_iter();
        parts
            .map(|part| match part {
                Part::Work {
                    first,
                    steps,
                    lines,
                } => format!("{first}: {} reads, {lines:?}", steps.reads),
                Part::You(index, _) => format!("{index}: you"),
                Part::Agent(index, _, None) => format!("{index}: goes on"),
                Part::Agent(index, _, Some(whole)) => {
                    format!("{index}: {}", words(whole).replace("\n\n", " + "))
                }
            })
            .collect()
    }

    #[test]
    fn a_turn_shows_its_work_once_before_the_first_answer() {
        let lines = [
            you("1"),
            agent("I look first.", 2),
            agent("", 3),
            agent("Done.", 1),
            you("2"),
            agent("Sure.", 0),
        ];
        assert_eq!(
            shown(&lines),
            [
                "0: you",
                "1: 6 reads, []",
                "1: I look first.",
                "3: Done.",
                "4: you",
                "5: Sure."
            ]
        );
    }

    #[test]
    fn work_that_starts_after_an_answer_stands_below_it() {
        let lines = [
            you("1"),
            agent("One moment.", 0),
            work("2 steps: Read"),
            work("Ran the tests"),
            agent("Done.", 0),
        ];
        assert_eq!(
            shown(&lines),
            [
                "0: you",
                "1: One moment.",
                "2: 0 reads, [\"2 steps: Read\", \"Ran the tests\"]",
                "4: Done."
            ]
        );
    }

    #[test]
    fn one_menu_copies_an_answer_that_came_in_parts() {
        let lines = [
            agent("First", 0),
            agent("second", 0),
            agent("third", 4),
            agent("fourth", 0),
            you("1"),
            agent("fifth", 0),
        ];
        assert_eq!(
            shown(&lines),
            [
                "0: First + second",
                "1: goes on",
                "2: 4 reads, []",
                "2: third + fourth",
                "3: goes on",
                "4: you",
                "5: fifth"
            ]
        );
    }
}
