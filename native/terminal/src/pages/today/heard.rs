//! What an agent asks or how its last reply starts, and the answers it takes.
//! The window and the phone read it in ways of their own.
use crate::ui::plain;
use togle_session::{
    collab::visible,
    connector_title,
    whole::{self, Asked, Unseen},
};

/// More of a reply than this is for the page of its task.
const LONGEST: usize = 320;
/// Nobody should approve words that they can't see, so a longer command has
/// to be read in the session of its agent.
const LONGEST_COMMAND: usize = 400;

/// What the page knows about the agent of a request.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Heard {
    /// Its question, or how its last reply starts.
    pub text: String,
    /// Why it can do harm.
    pub danger: Option<String>,
    pub ask: Option<Ask>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Ask {
    /// Its name for this request.
    pub request: String,
    pub wants: Wants,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Wants {
    /// One of these answers.
    Choice(Vec<String>),
    /// A yes or a no.
    Decision,
    /// A no. Only its session shows all of it, so a yes is given there.
    Refusal,
    /// Something that only its own window can take.
    Window,
}

/// What someone answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Said {
    Choice(usize),
    Approve,
    Deny,
}

/// Something that an agent does only after a yes.
#[derive(Clone, Copy, Default)]
pub struct Wish<'a> {
    pub asks: Asked<'a>,
    /// Why the agent wants it, in its own words.
    pub reason: &'a str,
    /// Why nobody can say yes to it from here, as far as its computer knows.
    pub unseen: Option<Unseen>,
    /// The agent takes a no.
    pub deny: bool,
}

impl Heard {
    /// Without `choices` the answer needs a field, so it goes to the agent. So
    /// does the answer to a question that doesn't fit on the page.
    pub fn question(request: String, text: &str, choices: Option<Vec<String>>) -> Self {
        let shown = plain(&visible(text), LONGEST);
        let choices = choices.filter(|choices| all_of_it(text, &shown, choices));
        Self {
            text: shown,
            danger: None,
            ask: Some(Ask {
                request,
                wants: choices.map_or(Wants::Window, Wants::Choice),
            }),
        }
    }

    pub fn wish(request: String, wish: &Wish<'_>) -> Self {
        let mut heard = match wish.words() {
            Ok(text) => Self {
                text,
                danger: None,
                ask: Some(Ask {
                    request,
                    wants: Wants::Decision,
                }),
            },
            Err(why) => Self::part(request, wish.kind(), why, wish.deny),
        };
        let reason = plain(&visible(wish.reason), LONGEST);
        if !reason.is_empty() {
            heard.text = format!("{reason}\n{}", heard.text);
        }
        heard.danger = wish.asks.danger.map(visible);
        heard
    }

    /// Only the session shows all of what the agent wants. With `deny` it
    /// takes a no from here.
    pub fn part(request: String, what: &str, why: Unseen, deny: bool) -> Self {
        Self {
            text: format!("{what}\n{}", why.words()),
            danger: None,
            ask: Some(Ask {
                request,
                wants: if deny { Wants::Refusal } else { Wants::Window },
            }),
        }
    }

    /// How its last reply starts. Each message says first whether a person
    /// wrote it. `asks` is for a question that Togle can't read.
    pub fn reply<'a>(
        messages: impl DoubleEndedIterator<Item = (bool, &'a str)>,
        asks: bool,
    ) -> Self {
        let replies = messages.rev().filter(|(user, _)| !user);
        let mut texts = replies.map(|(_, text)| plain(text, LONGEST));
        Self {
            text: texts.find(|text| !text.is_empty()).unwrap_or_default(),
            danger: None,
            ask: asks.then(|| Ask {
                request: String::new(),
                wants: Wants::Window,
            }),
        }
    }
}

impl Ask {
    /// The chosen words, or an empty text for a decision. None when the agent
    /// doesn't take this answer.
    pub fn takes(&self, said: Said) -> Option<&str> {
        match (&self.wants, said) {
            (Wants::Choice(choices), Said::Choice(index)) => choices.get(index).map(String::as_str),
            (Wants::Decision, Said::Approve | Said::Deny) | (Wants::Refusal, Said::Deny) => {
                Some("")
            }
            _ => None,
        }
    }
}

/// Whether the page shows this question and every answer with all their words.
/// It drops the marks of a style, and it can drop more than those.
fn all_of_it(text: &str, shown: &str, choices: &[String]) -> bool {
    let kept = |text: &str| -> String { text.chars().filter(|ch| ch.is_alphanumeric()).collect() };
    let choice = |choice: &String| whole::words(choice, whole::OPTION, false).is_ok();
    whole::words(text, whole::QUESTION, true).is_ok()
        && kept(text) == kept(shown)
        && (1..=whole::OPTIONS).contains(&choices.len())
        && choices.iter().all(choice)
}

impl Wish<'_> {
    /// Everything that the agent wants to do, or why the page can't show it.
    fn words(&self) -> Result<String, Unseen> {
        if let Some(why) = self.unseen {
            return Err(why);
        }
        self.asks.whole()?;
        let Asked {
            command,
            folder,
            files,
            connector,
            note,
            ..
        } = self.asks;
        let whole = if !files.is_empty() {
            format!("In {folder} it wants to change {}.", files.join(", "))
        } else if let Some(tool) = connector {
            // The tool stands before what it gets.
            let sends = command.strip_prefix(tool).unwrap_or(command).trim();
            let name = connector_title(tool);
            let name = name.as_deref().unwrap_or(tool);
            format!("In {folder} it wants to use {name} with\n{sends}")
        } else {
            format!("In {folder} it wants to run\n{}", command.trim())
        };
        let whole = match note {
            Some(note) => format!("{note}\n{whole}"),
            None => whole,
        };
        if whole.chars().count() > LONGEST_COMMAND {
            return Err(Unseen::Long);
        }
        Ok(whole)
    }

    fn kind(&self) -> &'static str {
        if !self.asks.files.is_empty() {
            "It wants to change files."
        } else if self.asks.connector.is_some() {
            "It wants to use a connected app."
        } else {
            "It wants to run a command."
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asks(command: &str) -> Asked<'_> {
        Asked {
            command,
            folder: "/work/shop",
            ..Asked::default()
        }
    }

    fn wish(asks: Asked<'_>) -> Wish<'_> {
        Wish {
            asks,
            deny: true,
            ..Wish::default()
        }
    }

    #[test]
    fn an_agent_takes_only_what_it_asked_for() {
        let choices = vec!["New".to_owned(), "Current".to_owned()];
        let heard = Heard::question("7".into(), "**Which** screen?", Some(choices));
        assert_eq!(heard.text, "Which screen?");
        let ask = heard.ask.unwrap();
        assert_eq!(ask.takes(Said::Choice(1)), Some("Current"));
        assert!(ask.takes(Said::Choice(2)).is_none() && ask.takes(Said::Approve).is_none());
        let open = Heard::question("7".into(), "Which one?", Some(Vec::new()));
        assert_eq!(open.ask.unwrap().wants, Wants::Window);
        let both = Heard::wish("8".into(), &wish(asks("ls"))).ask.unwrap();
        assert!(both.takes(Said::Approve).is_some() && both.takes(Said::Deny).is_some());
        let only_no = Heard::part("8".into(), "It asks.", Unseen::Here, true);
        let ask = only_no.ask.unwrap();
        assert!(ask.takes(Said::Approve).is_none() && ask.takes(Said::Deny).is_some());
        assert!(ask.takes(Said::Choice(0)).is_none());
        let neither = Heard::part("8".into(), "It asks.", Unseen::Here, false);
        assert!(neither.ask.unwrap().takes(Said::Deny).is_none());
    }

    /// The agent goes on with an answer, so nobody picks one after a part of
    /// the question.
    #[test]
    fn a_question_that_shows_only_in_part_opens_the_agent() {
        let wants = |text: &str, choice: &str| {
            let choices = Some(vec![choice.to_owned(), "No".into()]);
            Heard::question("7".into(), text, choices)
                .ask
                .unwrap()
                .wants
        };
        for text in ["**Run** the `tests`?", "Which one? 💡", "Mehr *Größe*?"] {
            assert!(matches!(wants(text, "Yes"), Wants::Choice(_)), "{text}");
        }
        for text in [
            "Run this?\n```\nrm -rf build\n```".to_owned(),
            "See [the plan](https://example.com/plan).".into(),
            format!("{} Start?", "word ".repeat(80)),
            "Start?\u{202e}".into(),
        ] {
            assert_eq!(wants(&text, "Yes"), Wants::Window, "{text}");
        }
        assert_eq!(wants("Which one?", "Yes\u{200b}"), Wants::Window);
    }

    #[test]
    fn an_approval_shows_everything_that_it_allows() {
        let risky = Wish {
            reason: "The tests need it.",
            ..wish(Asked {
                danger: Some("It deletes files."),
                ..asks(" rm -r build ")
            })
        };
        let heard = Heard::wish("8".into(), &risky);
        let words = "The tests need it.\nIn /work/shop it wants to run\nrm -r build";
        assert_eq!(heard.text, words);
        assert_eq!(heard.danger.as_deref(), Some("It deletes files."));
        let apart = wish(Asked {
            note: Some("Runs in the background."),
            ..asks("npm start")
        });
        assert_eq!(
            Heard::wish("8".into(), &apart).text,
            "Runs in the background.\nIn /work/shop it wants to run\nnpm start"
        );

        let files = ["src/a.rs".to_owned(), "src/b.rs".to_owned()];
        let edit = wish(Asked {
            files: &files,
            ..asks("")
        });
        assert_eq!(
            Heard::wish("8".into(), &edit).text,
            "In /work/shop it wants to change src/a.rs, src/b.rs."
        );
    }

    /// Someone who can't see all of it can only refuse it here.
    #[test]
    fn an_approval_that_does_not_show_whole_takes_only_a_no() {
        let long = "x".repeat(LONGEST_COMMAND);
        let files = ["src/a\u{200b}.rs".to_owned()];
        let tool = "mcp__calendar__create_event";
        let app = Asked {
            connector: Some(tool),
            ..asks(tool)
        };
        let edit = Asked {
            files: &files,
            ..asks("")
        };
        let place = Asked {
            folder: "/work/sh\u{3164}op",
            ..asks("ls")
        };
        let (run, change) = ("It wants to run a command.", "It wants to change files.");
        for (asks, what, why) in [
            (asks(&long), run, Unseen::Long),
            (asks("rm a\u{202e}txt.exe"), run, Unseen::Hidden),
            (asks("export KEY=••••"), run, Unseen::Private),
            (place, run, Unseen::Hidden),
            (edit, change, Unseen::Hidden),
            (app, "It wants to use a connected app.", Unseen::Here),
        ] {
            let heard = Heard::wish("8".into(), &wish(asks));
            assert_eq!(heard.text, format!("{what}\n{}", why.words()));
            let ask = heard.ask.unwrap();
            assert_eq!(ask.wants, Wants::Refusal);
            assert!(ask.takes(Said::Approve).is_none() && ask.takes(Said::Deny).is_some());
        }
        // Its computer knows more about it than this page.
        let there = Wish {
            unseen: Some(Unseen::Here),
            reason: "It is safe.\u{202e}",
            ..wish(asks("ls"))
        };
        let heard = Heard::wish("8".into(), &there);
        let words = format!("It is safe.\n{run}\n{}", Unseen::Here.words());
        assert_eq!(heard.text, words);
        assert_eq!(heard.ask.unwrap().wants, Wants::Refusal);
    }

    #[test]
    fn a_tool_of_an_app_is_named_before_what_it_gets() {
        let tool = "mcp__calendar__create_event";
        let name = connector_title(tool).unwrap();
        let command = format!("{tool}\n{{\"day\":1}}");
        let wish = wish(Asked {
            connector: Some(tool),
            ..asks(&command)
        });
        assert_eq!(
            Heard::wish("8".into(), &wish).text,
            format!("In /work/shop it wants to use {name} with\n{{\"day\":1}}")
        );
    }

    #[test]
    fn the_last_reply_is_the_one_of_the_agent() {
        let messages = [
            (false, "First"),
            (false, "## Done\n\nAll **four** checks passed."),
            (true, "Thanks"),
            (false, "  "),
        ];
        let heard = Heard::reply(messages.into_iter(), false);
        assert!(heard.text.contains("Done") && heard.text.contains("All four checks passed."));
        assert!(heard.ask.is_none());
        let heard = Heard::reply([(true, "Hello")].into_iter(), true);
        assert_eq!(heard.text, "");
        assert_eq!(heard.ask.unwrap().wants, Wants::Window);
    }
}
