//! The to-dos a call's notes give to the person at this computer.
use super::notes::{plain_owner, without_citations};
use regex::Regex;
use std::collections::BTreeSet;
use std::sync::LazyLock;
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

const MOST: usize = 8;
const LONGEST: usize = 160;

macro_rules! pattern {
    ($name:ident, $text:expr) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($text).unwrap());
    };
}
pattern!(HEADING, r"^\s{0,3}(#{1,6})\s+(.*?)\s*#*\s*$");
pattern!(
    TODO_HEADING,
    r"^(?:to[- ]?dos?|action items?|next steps?|follow[- ]ups?)$"
);
pattern!(
    ITEM,
    r"^\s*(?:[-*+]|[0-9]+[.)])\s+(?:\[[ xX]\]\s*)?(.+?)\s*$"
);
// "You: send it", "**You**: send it", "**You:** send it".
pattern!(OWNED, r"^\**([^:*\n]{1,40}?)\**\s*:\**\s+(.+)$");
// One or two capitalized words before a colon read as a person's name.
pattern!(NAME, r"^\p{Lu}[\p{L}'’-]*(?:\s+\p{Lu}[\p{L}'’-]*)?$");
// A name alone on a line in bold: the items under it are that person's.
pattern!(ALONE, r"^\*\*([^*:\n]{1,40}):?\*\*:?$");

fn fold(text: &str) -> String {
    text.nfd()
        .filter(|&letter| !is_combining_mark(letter))
        .flat_map(char::to_lowercase)
        .collect::<String>()
        .trim()
        .to_owned()
}

/// Whether two to-dos say the same, apart from accents, capitals and a full stop at the end.
pub fn same(a: &str, b: &str) -> bool {
    fold(a.trim_end().trim_end_matches('.')) == fold(b.trim_end().trim_end_matches('.'))
}

/// Items under a "To do" heading that start with one of the person's names or "You", or sit under a sub-heading or a
/// bold line with that name. Items for others, and items nobody owns, stay in the notes only.
pub fn mine(notes: &str, names: &[&str]) -> Vec<String> {
    let mine: BTreeSet<String> = std::iter::once("you")
        .chain(
            names
                .iter()
                .flat_map(|name| [*name, name.split_whitespace().next().unwrap_or_default()]),
        )
        .map(fold)
        .filter(|name| !name.is_empty())
        .collect();
    let mut found: Vec<String> = Vec::new();
    // The level of the to-do heading above the line, and whose items a sub-heading says follow.
    let mut level = 0;
    let mut group: Option<String> = None;
    for line in notes.lines() {
        if let Some(heading) = HEADING.captures(line) {
            let depth = heading[1].len();
            let title = fold(&heading[2].replace(['*', '_', '`', ':'], ""));
            if TODO_HEADING.is_match(&title) {
                (level, group) = (depth, None);
            } else if level > 0 && depth > level {
                group = Some(title);
            } else {
                (level, group) = (0, None);
            }
            continue;
        }
        if level == 0 {
            continue;
        }
        if let Some(alone) = ALONE.captures(line.trim()) {
            group = Some(fold(&alone[1]));
            continue;
        }
        let Some(item) = ITEM.captures(line).map(|item| item[1].to_owned()) else {
            continue;
        };
        let plain = plain_owner(&item);
        let owned = OWNED
            .captures(&plain)
            .map(|owned| (owned[1].to_owned(), owned[2].to_owned()));
        // Under a name, a line that says it is someone else's is not the person's.
        if group.is_some()
            && owned
                .as_ref()
                .is_some_and(|(name, _)| !mine.contains(&fold(name)) && NAME.is_match(name.trim()))
        {
            continue;
        }
        let (owner, task) = match (&group, owned) {
            (Some(group), _) => (group.clone(), item.clone()),
            (None, Some((name, task))) => (fold(&name), task),
            (None, None) => continue,
        };
        if !mine.contains(&owner) {
            continue;
        }
        let text = without_citations(&task).replace(['*', '_', '`'], "");
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if text.is_empty() || found.iter().any(|other| fold(other) == fold(&text)) {
            continue;
        }
        found.push(shortened(&text));
        if found.len() == MOST {
            break;
        }
    }
    found
}

fn shortened(text: &str) -> String {
    if text.chars().count() <= LONGEST {
        return text.to_owned();
    }
    let cut: String = text.chars().take(LONGEST - 1).collect();
    format!("{}…", cut.trim_end())
}
