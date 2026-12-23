//! The person's own words: how names are spelled, and phrases that stand for
//! a saved text.
use serde::{Deserialize, Serialize};
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

const MAX_WORDS: usize = 100;
const MAX_SNIPPETS: usize = 50;
const MAX_PHRASE: usize = 80;
const MAX_SNIPPET: usize = 4_000;

/// A name or term, spelled as it should appear.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Word {
    pub id: u64,
    pub word: String,
    /// What the recognizer writes instead. Empty when it only needs the hint.
    #[serde(default)]
    pub heard_as: String,
}

/// A phrase that becomes a saved text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snippet {
    pub id: u64,
    pub phrase: String,
    pub text: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Vocabulary {
    pub words: Vec<Word>,
    pub snippets: Vec<Snippet>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum VocabularyEdit {
    /// Without an ID this adds a new entry.
    Word {
        id: Option<u64>,
        word: String,
        heard_as: String,
    },
    Snippet {
        id: Option<u64>,
        phrase: String,
        text: String,
    },
    Remove {
        id: u64,
    },
}

/// Two spellings of the same phrase compare equal.
fn key(value: &str) -> String {
    squeeze(value).to_lowercase()
}

fn squeeze(value: &str) -> String {
    value
        .nfc()
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn phrase(value: &str) -> Result<String, String> {
    let usable = value.chars().count() <= MAX_PHRASE
        && value.chars().any(char::is_alphanumeric)
        && !value.chars().any(char::is_control);
    if usable {
        Ok(squeeze(value))
    } else {
        Err("Use a word or phrase of up to 80 characters.".into())
    }
}

impl Vocabulary {
    pub fn is_empty(&self) -> bool {
        self.words.is_empty() && self.snippets.is_empty()
    }

    pub fn len(&self) -> usize {
        self.words.len() + self.snippets.len()
    }

    /// The vocabulary with one change, or why the change is refused.
    pub fn edited(&self, edit: VocabularyEdit) -> Result<Self, String> {
        let mut next = self.clone();
        let known = |id: u64| {
            self.words.iter().any(|item| item.id == id)
                || self.snippets.iter().any(|item| item.id == id)
        };
        let removed = "This entry was removed. Reopen the list.";
        let free = 1 + self
            .words
            .iter()
            .map(|item| item.id)
            .chain(self.snippets.iter().map(|item| item.id))
            .max()
            .unwrap_or_default();
        match edit {
            VocabularyEdit::Remove { id } => {
                if !known(id) {
                    return Err(removed.into());
                }
                next.words.retain(|item| item.id != id);
                next.snippets.retain(|item| item.id != id);
            }
            VocabularyEdit::Word { id, word, heard_as } => {
                let word = phrase(&word)?;
                let heard_as = if heard_as.trim().is_empty() {
                    String::new()
                } else {
                    phrase(&heard_as)?
                };
                self.check_unused(id, &[&word, &heard_as])?;
                if let Some(id) = id {
                    let entry = next.words.iter_mut().find(|item| item.id == id);
                    *entry.ok_or(removed)? = Word { id, word, heard_as };
                } else {
                    if next.words.len() >= MAX_WORDS {
                        return Err("You can save up to 100 words.".into());
                    }
                    next.words.push(Word {
                        id: free,
                        word,
                        heard_as,
                    });
                }
            }
            VocabularyEdit::Snippet {
                id,
                phrase: said,
                text,
            } => {
                let said = phrase(&said)?;
                self.check_unused(id, &[&said])?;
                let printable = |c: char| !c.is_control() || matches!(c, '\n' | '\t' | '\r');
                if text.trim().is_empty()
                    || text.chars().count() > MAX_SNIPPET
                    || !text.chars().all(printable)
                {
                    return Err("Enter the text, up to 4,000 characters.".into());
                }
                if let Some(id) = id {
                    let entry = next.snippets.iter_mut().find(|item| item.id == id);
                    *entry.ok_or(removed)? = Snippet {
                        id,
                        phrase: said,
                        text,
                    };
                } else {
                    if next.snippets.len() >= MAX_SNIPPETS {
                        return Err("You can save up to 50 snippets.".into());
                    }
                    next.snippets.push(Snippet {
                        id: free,
                        phrase: said,
                        text,
                    });
                }
            }
        }
        Ok(next)
    }

    fn check_unused(&self, id: Option<u64>, terms: &[&str]) -> Result<(), String> {
        let others = self
            .words
            .iter()
            .filter(|item| Some(item.id) != id)
            .flat_map(|item| [&item.word, &item.heard_as])
            .chain(
                self.snippets
                    .iter()
                    .filter(|item| Some(item.id) != id)
                    .map(|item| &item.phrase),
            )
            .filter(|term| !term.is_empty())
            .map(|term| key(term))
            .collect::<Vec<_>>();
        if terms
            .iter()
            .any(|term| !term.is_empty() && others.contains(&key(term)))
        {
            return Err("That word or phrase already exists. Edit its existing entry.".into());
        }
        Ok(())
    }
}

/// Dictated text with the person's spellings in it, and a token wherever a
/// saved text belongs. Saved texts never go to the model that cleans up.
#[derive(Debug)]
pub struct Prepared {
    pub text: String,
    /// The whole dictation was one phrase: there is nothing to clean up.
    pub only_snippet: bool,
    prefix: String,
    snippets: Vec<(String, String)>,
}

struct Rule<'a> {
    phrase: Vec<char>,
    text: &'a str,
    snippet: bool,
}

/// Replaces whole words only, the longest phrase first. `nonce` keeps a token
/// from being something the person could have said.
pub fn prepare(raw: &str, vocabulary: &Vocabulary, nonce: u64) -> Prepared {
    let prefix = format!("TOGLE_SNIPPET_{nonce:016x}_");
    let mut rules: Vec<Rule<'_>> = vocabulary
        .snippets
        .iter()
        .map(|item| (item.phrase.as_str(), item.text.as_str(), true))
        .chain(vocabulary.words.iter().flat_map(|item| {
            [item.word.as_str(), item.heard_as.as_str()]
                .into_iter()
                .filter(|phrase| !phrase.is_empty())
                .map(|phrase| (phrase, item.word.as_str(), false))
        }))
        .map(|(phrase, text, snippet)| Rule {
            phrase: key(phrase).chars().collect(),
            text,
            snippet,
        })
        .collect();
    rules.sort_by_key(|rule| std::cmp::Reverse(rule.phrase.len()));

    let mut prepared = Prepared {
        text: String::new(),
        only_snippet: false,
        prefix,
        snippets: Vec::new(),
    };
    let edge = |c: char| c.is_whitespace() || ".,!?;:".contains(c);
    let said = key(raw.trim_matches(edge));
    if let Some(item) = vocabulary
        .snippets
        .iter()
        .find(|item| key(&item.phrase) == said)
    {
        prepared.only_snippet = true;
        prepared.text = prepared.token(&item.text);
        return prepared;
    }
    if rules.is_empty() {
        prepared.text = raw.into();
        return prepared;
    }
    let source: Vec<char> = raw.nfc().collect();
    let mut at = 0;
    let mut text = String::with_capacity(raw.len());
    while at < source.len() {
        let starts = at == 0 || !in_word(source[at - 1]);
        let found = starts
            .then(|| {
                rules.iter().find_map(|rule| {
                    let end = matches(&source, at, &rule.phrase)?;
                    Some((rule, end))
                })
            })
            .flatten();
        if let Some((rule, end)) = found {
            if rule.snippet {
                text.push_str(&prepared.token(rule.text));
            } else {
                text.push_str(rule.text);
            }
            at = end;
        } else {
            text.push(source[at]);
            at += 1;
        }
    }
    prepared.text = text;
    prepared
}

fn in_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || is_combining_mark(c)
}

/// Where the phrase ends if it stands at `at` as whole words. Any run of
/// spaces matches one space.
fn matches(source: &[char], at: usize, phrase: &[char]) -> Option<usize> {
    let mut position = at;
    let mut wanted = phrase.iter().copied().peekable();
    while let Some(next) = wanted.peek().copied() {
        let c = *source.get(position)?;
        if next == ' ' {
            if !c.is_whitespace() {
                return None;
            }
            while source.get(position).is_some_and(|c| c.is_whitespace()) {
                position += 1;
            }
            wanted.next();
            continue;
        }
        for lower in c.to_lowercase() {
            if wanted.next()? != lower {
                return None;
            }
        }
        position += 1;
    }
    let ends = source.get(position).is_none_or(|c| !in_word(*c));
    ends.then_some(position)
}

impl Prepared {
    fn token(&mut self, text: &str) -> String {
        let token = format!("{}{}_END", self.prefix, self.snippets.len());
        self.snippets.push((token.clone(), text.to_owned()));
        token
    }

    /// Puts the saved texts back. A model that dropped, repeated or invented a
    /// token cannot change them: the text before the cleanup is used instead.
    pub fn restore(&self, candidate: &str) -> String {
        let intact = self
            .snippets
            .iter()
            .all(|(token, _)| candidate.matches(token.as_str()).count() == 1)
            && candidate.matches(self.prefix.as_str()).count() == self.snippets.len();
        let mut result = if intact {
            candidate.to_owned()
        } else {
            self.text.clone()
        };
        for (token, text) in &self.snippets {
            result = result.replacen(token.as_str(), text, 1);
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Vocabulary {
        [
            VocabularyEdit::Word {
                id: None,
                word: "Debezium".into(),
                heard_as: "the bees iam".into(),
            },
            VocabularyEdit::Word {
                id: None,
                word: "Ana  Kovač".into(),
                heard_as: String::new(),
            },
            VocabularyEdit::Snippet {
                id: None,
                phrase: "my work email".into(),
                text: "studio@example.com\nMon to Fri".into(),
            },
        ]
        .into_iter()
        .fold(Vocabulary::default(), |list, edit| {
            list.edited(edit).unwrap()
        })
    }

    #[test]
    fn names_get_their_spelling_as_whole_words_only() {
        let list = sample();
        let said = prepare(
            "Ask ana   kovač about THE BEES IAM, not the bees iams.",
            &list,
            7,
        );
        assert_eq!(
            said.text,
            "Ask Ana Kovač about Debezium, not the bees iams."
        );
        assert_eq!(
            said.restore("Ask Ana Kovač about Debezium."),
            "Ask Ana Kovač about Debezium."
        );
    }

    #[test]
    fn a_saved_text_never_reaches_the_model_and_survives_it() {
        let list = sample();
        let said = prepare("Write to my work email today", &list, 7);
        assert!(!said.text.contains("studio@example.com"));
        let edited = said.text.replace("today", "today.");
        assert_eq!(
            said.restore(&edited),
            "Write to studio@example.com\nMon to Fri today."
        );
        for broken in ["Write today.", &format!("{0} {0}", said.text)] {
            assert_eq!(
                said.restore(broken),
                "Write to studio@example.com\nMon to Fri today"
            );
        }
        let alone = prepare(" My work email. ", &list, 7);
        assert!(alone.only_snippet);
        assert_eq!(alone.restore(&alone.text), "studio@example.com\nMon to Fri");
    }

    #[test]
    fn a_phrase_belongs_to_one_entry() {
        let list = sample();
        let taken = VocabularyEdit::Word {
            id: None,
            word: "My  Work Email".into(),
            heard_as: String::new(),
        };
        assert!(list.edited(taken).unwrap_err().contains("already exists"));
        let id = list.words[0].id;
        let same = VocabularyEdit::Word {
            id: Some(id),
            word: "Debezium".into(),
            heard_as: "the bees um".into(),
        };
        let next = list.edited(same).unwrap();
        assert_eq!(next.words[0].heard_as, "the bees um");
        assert_eq!(next.len(), 3);
        let next = next.edited(VocabularyEdit::Remove { id }).unwrap();
        assert_eq!(next.words.len(), 1);
        assert!(next.edited(VocabularyEdit::Remove { id }).is_err());
        let blank = VocabularyEdit::Word {
            id: None,
            word: " , ".into(),
            heard_as: String::new(),
        };
        assert!(list.edited(blank).is_err());
    }
}
