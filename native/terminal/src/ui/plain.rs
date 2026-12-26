//! The first words of a Markdown text, for places that only say what it is
//! about. Marks, code blocks and line breaks fall away.
use pulldown_cmark::{Event, Parser, Tag, TagEnd};

/// At most `limit` characters, cut after a whole word.
pub fn plain(markdown: &str, limit: usize) -> String {
    let mut words = String::new();
    let mut length = 0;
    let mut code = false;
    for event in Parser::new(markdown) {
        match event {
            Event::Start(Tag::CodeBlock(_)) => code = true,
            Event::End(TagEnd::CodeBlock) => code = false,
            _ if code => {}
            Event::Text(text) | Event::Code(text) | Event::Html(text) | Event::InlineHtml(text) => {
                words.push_str(&text);
                length += text.chars().count();
            }
            Event::SoftBreak
            | Event::HardBreak
            | Event::Rule
            | Event::End(TagEnd::Paragraph | TagEnd::Heading(_) | TagEnd::Item) => words.push(' '),
            _ => {}
        }
        // The rest can't be seen, however long the reply is.
        if length > limit {
            break;
        }
    }
    let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
    shorten(&words, limit)
}

fn shorten(words: &str, limit: usize) -> String {
    let Some((end, _)) = words.char_indices().nth(limit) else {
        return words.to_owned();
    };
    let start = &words[..end];
    // One word that is longer than the limit has to break.
    let whole = start.rfind(' ').map_or(start, |space| &start[..space]);
    let whole = whole.trim_end_matches([',', ';', ':', '.', ' ']);
    format!("{whole}…")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_breaks_and_code_blocks_fall_away() {
        let reply = "## Done\n\nThe **export** works:\n\n- `csv` is\n  checked\n- so is [json](https://example.com)\n\n```sh\ncargo test\n```\n\nPlease look.";
        assert_eq!(
            plain(reply, 200),
            "Done The export works: csv is checked so is json Please look."
        );
        assert_eq!(plain("a < b and <b>c</b>", 200), "a < b and <b>c</b>");
        assert_eq!(plain("```\nonly code\n```", 200), "");
    }

    #[test]
    fn a_long_reply_ends_after_a_whole_word() {
        assert_eq!(
            plain("All six checks passed, really.", 23),
            "All six checks passed…"
        );
        assert_eq!(plain("All six checks passed", 21), "All six checks passed");
        assert_eq!(plain("Zusammenfassungen", 6), "Zusamm…");
        assert_eq!(plain("한국어 문장입니다", 5), "한국어…");
        let long = "word ".repeat(100_000);
        assert!(plain(&long, 40).chars().count() <= 41);
    }
}
