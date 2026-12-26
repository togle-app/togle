//! The notes for a meeting as the Calendar shows them. Geni and other agents
//! write them as Markdown.
use togle_session::planner::EXCERPT;

/// What stands above a text that has no title of its own.
const TITLE: &str = "What to cover";

/// The titles of a brief with the text below each of them. Text in front of
/// the first title comes without one.
pub(super) fn parts(brief: &str) -> Vec<(String, String)> {
    let mut parts: Vec<(String, Vec<String>)> = Vec::new();
    for line in brief.lines() {
        if let Some(title) = title(line) {
            parts.push((title, Vec::new()));
            continue;
        }
        if parts.is_empty() {
            parts.push((String::new(), Vec::new()));
        }
        if let Some((_, lines)) = parts.last_mut() {
            lines.push(plain(line));
        }
    }
    let mut parts: Vec<_> = parts
        .into_iter()
        .map(|(title, lines)| (title, together(&lines)))
        .filter(|(title, text)| !title.is_empty() || !text.is_empty())
        .collect();
    if let [(title, _)] = &mut parts[..]
        && title.is_empty()
    {
        *title = TITLE.into();
    }
    parts
}

/// The same as plain text, for someone who reviews what others will read.
pub(super) fn excerpt(brief: &str) -> String {
    let parts = parts(brief).into_iter().map(|(title, text)| {
        let lines = [title, text];
        let lines = lines.into_iter().filter(|line| !line.is_empty());
        lines.collect::<Vec<_>>().join("\n")
    });
    let text = parts.collect::<Vec<_>>().join("\n\n");
    if text.chars().count() <= EXCERPT {
        return text;
    }
    // It ends with a whole word.
    let cut: String = text.chars().take(EXCERPT - 1).collect();
    let end = cut.rfind(char::is_whitespace).unwrap_or(cut.len());
    format!("{}…", cut[..end].trim_end())
}

/// A line with `#` in front, or one that is bold from its start to its end.
fn title(line: &str) -> Option<String> {
    let line = line.trim();
    let signs = line.len() - line.trim_start_matches('#').len();
    let words = if (1..=6).contains(&signs) && line[signs..].starts_with(' ') {
        &line[signs..]
    } else {
        let bold = line.strip_suffix(':').unwrap_or(line);
        let inner = bold.strip_prefix("**")?.strip_suffix("**")?;
        if inner.contains("**") {
            return None;
        }
        inner
    };
    let words = plain(words);
    let words = words.trim().trim_end_matches(':').trim_end();
    (!words.is_empty()).then(|| words.to_owned())
}

/// A line without the signs of Markdown. Points of a list keep a mark.
fn plain(line: &str) -> String {
    let line = line.trim_end();
    let rest = line.trim_start();
    let inside = &line[..line.len() - rest.len()];
    let point = ["- ", "* ", "+ "]
        .iter()
        .find_map(|sign| rest.strip_prefix(sign));
    let (mark, rest) = match point {
        Some(rest) => ("• ", rest),
        None => ("", rest),
    };
    let rest = rest.replace("**", "").replace("__", "").replace('`', "");
    format!("{inside}{mark}{}", rest.trim())
}

/// Lines with at most one empty line between them, and none at the ends.
fn together(lines: &[String]) -> String {
    let mut text = String::new();
    let mut gap = false;
    for line in lines {
        if line.trim().is_empty() {
            gap = !text.is_empty();
            continue;
        }
        if !text.is_empty() {
            text.push_str(if gap { "\n\n" } else { "\n" });
        }
        text.push_str(line);
        gap = false;
    }
    text
}

/// "Invitation and 2 sources"
pub(super) fn origin(sources: usize) -> String {
    match sources {
        0 => "Invitation".into(),
        1 => "Invitation and 1 source".into(),
        count => format!("Invitation and {count} sources"),
    }
}

/// What someone who prepares a meeting reads for it.
pub(super) fn offer(who: &str, sources: usize) -> String {
    match sources {
        0 => format!("{who} will use this invitation."),
        1 => format!("{who} will use this invitation and 1 source."),
        count => format!("{who} will use this invitation and {count} sources."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair(title: &str, text: &str) -> (String, String) {
        (title.into(), text.into())
    }

    #[test]
    fn a_brief_keeps_its_titles_and_its_points() {
        let brief = "Two things are open.\n\n## What to cover\n- **Export** check\n- `CSV` dates\n\n\n**One question to ask:**\nWho signs off?\n";
        assert_eq!(
            parts(brief),
            [
                pair("", "Two things are open."),
                pair("What to cover", "• Export check\n• CSV dates"),
                pair("One question to ask", "Who signs off?"),
            ]
        );
        assert_eq!(
            excerpt(brief),
            "Two things are open.\n\nWhat to cover\n• Export check\n• CSV dates\n\nOne question to ask\nWho signs off?"
        );
        // A bold word in a line is no title.
        let line = "**Leo** checks **Tokyo**";
        assert_eq!(parts(line), [pair("What to cover", "Leo checks Tokyo")]);
        assert!(parts(" \n").is_empty() && excerpt("").is_empty());
    }

    #[test]
    fn a_long_brief_ends_with_a_whole_word_for_others() {
        let brief = "überall ".repeat(600);
        let text = excerpt(&brief);
        assert!(text.chars().count() <= EXCERPT);
        assert!(text.ends_with("überall…"), "{text}");
    }

    #[test]
    fn sources_are_counted_in_words() {
        let origins = [0, 1, 3].map(origin);
        assert_eq!(
            origins,
            [
                "Invitation",
                "Invitation and 1 source",
                "Invitation and 3 sources"
            ]
        );
        assert_eq!(
            offer("Geni", 1),
            "Geni will use this invitation and 1 source."
        );
    }
}
