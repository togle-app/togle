//! Reads Markdown into blocks. Raw HTML stays text, and a picture becomes a
//! named link, so reading a reply never loads anything.
use super::links::{self, Links};
use pulldown_cmark::{
    Alignment, CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd, TextMergeStream,
};
use std::ops::Range;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Style {
    pub code: bool,
    pub link: bool,
    /// A time that leads to the transcript.
    pub time: bool,
    pub strong: usize,
    pub emphasis: usize,
    pub strike: usize,
}

/// One run of text with its styles and links.
#[derive(Default)]
pub(super) struct Inline {
    pub words: String,
    pub links: Links,
    pub runs: Vec<(Range<usize>, Style)>,
    /// The characters of each cited time, and its seconds into the call.
    pub times: Vec<(Range<usize>, i64)>,
}

pub(super) enum Block {
    Text(Inline),
    Heading(HeadingLevel, Inline),
    Code {
        language: String,
        text: String,
    },
    Quote(Vec<Block>),
    List {
        start: Option<u64>,
        items: Vec<Item>,
    },
    Table(Table),
    Rule,
}

pub(super) struct Item {
    /// Set for a checklist entry.
    pub done: Option<bool>,
    pub blocks: Vec<Block>,
}

pub(super) struct Table {
    pub align: Vec<Alignment>,
    pub head: Vec<Inline>,
    pub rows: Vec<Vec<Inline>>,
}

#[derive(Default)]
pub(super) struct Document {
    pub blocks: Vec<Block>,
    /// What a reader sees, without markup or hidden addresses.
    pub words: String,
}

impl Inline {
    fn push(&mut self, value: &str, style: Style) {
        if value.is_empty() {
            return;
        }
        let start = self.words.len();
        self.words.push_str(value);
        if let Some((range, last)) = self.runs.last_mut()
            && *last == style
        {
            range.end = self.words.len();
        } else {
            self.runs.push((start..self.words.len(), style));
        }
    }

    fn prose(&mut self, text: &str, style: Style) {
        for token in text.split_inclusive(char::is_whitespace) {
            let Some((range, target)) = links::bare(token.trim_end()) else {
                self.push(token, style);
                continue;
            };
            self.push(&token[..range.start], style);
            let start = self.words.len();
            let linked = Style {
                link: true,
                ..style
            };
            self.push(&token[range.clone()], linked);
            self.links.add(&self.words, start, target);
            self.push(&token[range.end..], style);
        }
    }

    /// Takes the times out of their brackets, so each one can lead to its line.
    fn cite(&mut self, text: &str, style: Style) {
        let mut rest = 0;
        for (range, times) in togle_session::calls::notes::citations(text) {
            self.prose(&text[rest..range.start], style);
            rest = range.end;
            for (index, time) in times.iter().enumerate() {
                if index > 0 {
                    self.push(" ", style);
                }
                let from = self.words.chars().count();
                let chip = Style {
                    time: true,
                    ..Style::default()
                };
                self.push(&time.label, chip);
                let to = from + time.label.chars().count();
                self.times.push((from..to, time.seconds));
            }
        }
        self.prose(&text[rest..], style);
    }

    fn is_empty(&self) -> bool {
        self.words.trim().is_empty()
    }
}

/// The styles and the address that are open at one point of a paragraph.
#[derive(Default)]
struct Open {
    style: Style,
    label: bool,
    pictures: usize,
    target: Option<(usize, url::Url)>,
}

struct Reader<'a> {
    events: TextMergeStream<'a, Parser<'a>>,
    done: Option<bool>,
    words: String,
    /// Whether times in brackets lead to a transcript.
    times: bool,
}

impl Document {
    pub fn parse(input: &str) -> Self {
        Self::read(input, false)
    }

    /// The notes of a call, whose times lead to its transcript.
    pub fn notes(input: &str) -> Self {
        Self::read(input, true)
    }

    fn read(input: &str, times: bool) -> Self {
        let options =
            Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS | Options::ENABLE_TABLES;
        let mut reader = Reader {
            events: TextMergeStream::new(Parser::new_ext(input, options)),
            done: None,
            words: String::new(),
            times,
        };
        Self {
            blocks: reader.blocks(),
            words: reader.words,
        }
    }
}

impl Reader<'_> {
    fn blocks(&mut self) -> Vec<Block> {
        let mut blocks = Vec::new();
        // A tight list item holds its words without a paragraph.
        let mut loose = (Inline::default(), Open::default());
        while let Some(event) = self.events.next() {
            let block = match event {
                Event::Start(Tag::Paragraph) => self.inline(TagEnd::Paragraph).map(Block::Text),
                Event::Start(Tag::Heading { level, .. }) => self
                    .inline(TagEnd::Heading(level))
                    .map(|text| Block::Heading(level, text)),
                Event::Start(Tag::CodeBlock(kind)) => {
                    let language = match kind {
                        CodeBlockKind::Fenced(info) => {
                            info.split_whitespace().next().unwrap_or("").to_owned()
                        }
                        CodeBlockKind::Indented => String::new(),
                    };
                    let text = self.literal(TagEnd::CodeBlock);
                    self.said(&text);
                    Some(Block::Code { language, text })
                }
                Event::Start(Tag::HtmlBlock) => {
                    let mut raw = Inline::default();
                    raw.push(&self.literal(TagEnd::HtmlBlock), Style::default());
                    (!raw.is_empty()).then_some(Block::Text(raw))
                }
                Event::Start(Tag::BlockQuote(_)) => {
                    self.flush(&mut loose, &mut blocks);
                    Some(Block::Quote(self.blocks()))
                }
                Event::Start(Tag::List(start)) => {
                    self.flush(&mut loose, &mut blocks);
                    Some(self.list(start))
                }
                Event::Start(Tag::Table(align)) => Some(self.table(align)),
                Event::Rule => Some(Block::Rule),
                Event::End(end) if !is_inline(end) => break,
                other => {
                    self.word(&mut loose.0, &mut loose.1, other);
                    continue;
                }
            };
            self.flush(&mut loose, &mut blocks);
            blocks.extend(block);
        }
        self.flush(&mut loose, &mut blocks);
        blocks
    }

    fn flush(&mut self, loose: &mut (Inline, Open), blocks: &mut Vec<Block>) {
        let (text, _) = std::mem::take(loose);
        if !text.is_empty() {
            self.said(&text.words);
            blocks.push(Block::Text(text));
        }
    }

    fn said(&mut self, words: &str) {
        self.words.push_str(words.trim_end_matches('\n'));
        self.words.push('\n');
    }

    fn literal(&mut self, end: TagEnd) -> String {
        let mut text = String::new();
        for event in self.events.by_ref() {
            match event {
                Event::End(tag) if tag == end => break,
                Event::Text(part) | Event::Html(part) => text.push_str(&part),
                _ => {}
            }
        }
        text.truncate(text.trim_end_matches('\n').len());
        text
    }

    fn inline(&mut self, end: TagEnd) -> Option<Inline> {
        let text = self.cell(end);
        if text.is_empty() {
            return None;
        }
        self.said(&text.words);
        Some(text)
    }

    fn cell(&mut self, end: TagEnd) -> Inline {
        let mut text = Inline::default();
        let mut open = Open::default();
        while let Some(event) = self.events.next() {
            if event == Event::End(end) {
                break;
            }
            self.word(&mut text, &mut open, event);
        }
        text
    }

    fn list(&mut self, start: Option<u64>) -> Block {
        let mut items = Vec::new();
        while let Some(event) = self.events.next() {
            match event {
                Event::Start(Tag::Item) => {
                    let marker = match start {
                        Some(first) => format!("{}. ", first.saturating_add(items.len() as u64)),
                        None => "• ".to_owned(),
                    };
                    self.words.push_str(&marker);
                    let outer = self.done.take();
                    let blocks = self.blocks();
                    let done = std::mem::replace(&mut self.done, outer);
                    items.push(Item { done, blocks });
                }
                Event::End(TagEnd::List(_)) => break,
                _ => {}
            }
        }
        Block::List { start, items }
    }

    fn table(&mut self, align: Vec<Alignment>) -> Block {
        let mut table = Table {
            align,
            head: Vec::new(),
            rows: Vec::new(),
        };
        let mut row = Vec::new();
        while let Some(event) = self.events.next() {
            match event {
                Event::Start(Tag::TableCell) => row.push(self.cell(TagEnd::TableCell)),
                Event::End(end @ (TagEnd::TableHead | TagEnd::TableRow)) => {
                    let cells = std::mem::take(&mut row);
                    let words: Vec<_> = cells.iter().map(|cell| cell.words.as_str()).collect();
                    self.said(&words.join("  |  "));
                    if end == TagEnd::TableHead {
                        table.head = cells;
                    } else {
                        table.rows.push(cells);
                    }
                }
                Event::End(TagEnd::Table) => break,
                _ => {}
            }
        }
        Block::Table(table)
    }

    fn word(&mut self, text: &mut Inline, open: &mut Open, event: Event<'_>) {
        let style = open.style;
        match event {
            Event::Start(Tag::Strong) => open.style.strong += 1,
            Event::Start(Tag::Emphasis) => open.style.emphasis += 1,
            Event::Start(Tag::Strikethrough) => open.style.strike += 1,
            Event::Start(Tag::Image { dest_url, .. }) => {
                if open.pictures == 0 && !open.label {
                    open.target = links::web_url(&dest_url).map(|url| (text.words.len(), url));
                    open.style.link = open.target.is_some();
                }
                open.pictures += 1;
                text.push("Image: ", open.style);
            }
            Event::Start(Tag::Link { dest_url, .. }) if open.pictures == 0 => {
                open.label = true;
                open.target = links::web_url(&dest_url).map(|url| (text.words.len(), url));
                open.style.link = open.target.is_some();
            }
            Event::End(TagEnd::Strong) => open.style.strong -= 1,
            Event::End(TagEnd::Emphasis) => open.style.emphasis -= 1,
            Event::End(TagEnd::Strikethrough) => open.style.strike -= 1,
            Event::End(TagEnd::Image) => {
                open.pictures -= 1;
                if text.words.ends_with("Image: ") {
                    text.push("picture", style);
                }
                if open.pictures == 0 && !open.label {
                    finish(text, open);
                }
            }
            Event::End(TagEnd::Link) if open.pictures == 0 => {
                open.label = false;
                finish(text, open);
            }
            Event::Text(words) if self.times && !open.label && open.pictures == 0 => {
                text.cite(&words, style);
            }
            Event::Text(words) if !open.label && open.pictures == 0 => text.prose(&words, style),
            Event::Text(words) | Event::Html(words) | Event::InlineHtml(words) => {
                text.push(&words, style)
            }
            Event::Code(words) | Event::InlineMath(words) | Event::DisplayMath(words) => {
                let code = Style {
                    code: true,
                    ..style
                };
                text.push(&words, code);
            }
            Event::TaskListMarker(done) => self.done = Some(done),
            // Agents write one point per line, so a line break stays.
            Event::SoftBreak | Event::HardBreak => text.push("\n", style),
            _ => {}
        }
    }
}

fn finish(text: &mut Inline, open: &mut Open) {
    if let Some((start, target)) = open.target.take() {
        text.links.add(&text.words, start, target);
    }
    open.style.link = false;
}

fn is_inline(end: TagEnd) -> bool {
    matches!(
        end,
        TagEnd::Strong | TagEnd::Emphasis | TagEnd::Strikethrough | TagEnd::Link | TagEnd::Image
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outline(blocks: &[Block]) -> Vec<String> {
        blocks
            .iter()
            .map(|block| match block {
                Block::Text(text) => format!("text {}", text.words),
                Block::Heading(level, text) => format!("{level} {}", text.words),
                Block::Code { language, text } => format!("code {language} {text}"),
                Block::Quote(inner) => format!("quote {:?}", outline(inner)),
                Block::List { start, items } => {
                    let items: Vec<_> = items
                        .iter()
                        .map(|item| (item.done, outline(&item.blocks)))
                        .collect();
                    format!("list {start:?} {items:?}")
                }
                Block::Table(table) => format!("table {}x{}", table.head.len(), table.rows.len()),
                Block::Rule => "rule".to_owned(),
            })
            .collect()
    }

    #[test]
    fn every_kind_of_block_keeps_its_own_words() {
        let document = Document::parse(
            "# Result\nTwo **fixes**\nand one check\n\n---\n\n> Quoted\n\n3. First\n   - inner\n4. Second\n\n- [x] Done\n- [ ] Open\n\n```rust ignore\nlet x = 2;\n\nlet y = 3;\n```\n\n| Name | Value |\n| --- | ---: |\n| one | two |",
        );
        assert_eq!(
            outline(&document.blocks),
            [
                "h1 Result",
                "text Two fixes\nand one check",
                "rule",
                "quote [\"text Quoted\"]",
                "list Some(3) [(None, [\"text First\", \"list None [(None, [\\\"text inner\\\"])]\"]), (None, [\"text Second\"])]",
                "list None [(Some(true), [\"text Done\"]), (Some(false), [\"text Open\"])]",
                "code rust let x = 2;\n\nlet y = 3;",
                "table 2x1",
            ]
        );
        assert!(document.words.contains("3. First\n• inner\n4. Second\n"));
        assert!(document.words.contains("one  |  two"));
    }

    #[test]
    fn html_and_pictures_are_words_that_load_nothing() {
        let document = Document::parse(
            "<div>\nKept\n</div>\n\nA <b>bold</b> claim ![chart](https://example.org/a.png) ![](file:///private)",
        );
        assert_eq!(
            outline(&document.blocks),
            [
                "text <div>\nKept\n</div>",
                "text A <b>bold</b> claim Image: chart Image: picture",
            ]
        );
        assert!(!document.words.contains("example.org"));
        assert!(!document.words.contains("private"));
    }

    #[test]
    fn a_quote_uses_visible_words_without_any_hidden_address() {
        let raw = "# Review **[changes](https://hidden.invalid/a_(b))** &amp; [tests][test]\n\n![chart](file:///private)\n\n[test]: https://never.invalid/";
        let document = Document::parse(raw);
        assert_eq!(
            togle_session::Quote::from_visible_text(&document.words)
                .unwrap()
                .as_str(),
            "Review changes & tests Image: chart"
        );
        let Block::Heading(_, title) = &document.blocks[0] else {
            panic!("the title is a heading")
        };
        assert!(title.runs.iter().any(|(_, run)| run.strong > 0 && run.link));
        assert_eq!(Document::parse("plain\nnext").words.trim(), "plain\nnext");
    }

    #[test]
    fn code_stays_literal() {
        let document = Document::parse("Use `[text](url)` & `<b>`");
        let Block::Text(text) = &document.blocks[0] else {
            panic!("one paragraph")
        };
        assert_eq!(text.words, "Use [text](url) & <b>");
        let code: Vec<_> = text
            .runs
            .iter()
            .filter(|(_, run)| run.code)
            .map(|(range, _)| &text.words[range.clone()])
            .collect();
        assert_eq!(code, ["[text](url)", "<b>"]);
    }
}
