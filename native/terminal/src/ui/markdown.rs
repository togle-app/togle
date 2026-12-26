//! One Markdown view for agent replies, Ask Geni and meeting briefs. Nothing
//! is fetched or opened while someone reads.
mod blocks;
mod links;
mod parse;
mod pasted;
mod words;

use egui::{
    Id, Ui,
    cache::{ComputerMut, FrameCache},
    vec2,
};
use parse::{Block, Document};
use std::sync::Arc;
use togle_session::Quote;
use words::Chip;

/// Text larger than this is shown as it is.
const LIMIT: usize = 200_000;

/// Wider than any row. A passage that fills its row wants this much.
const FULL: f32 = 10_000.;

/// Where a passage is shown. The design gives each place its own sizes.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(not(feature = "window"), allow(dead_code))]
pub(crate) enum Prose {
    /// A desktop conversation with an agent.
    Chat,
    /// The bubbles of the conversation under a task.
    Review,
    /// The same bubbles in a narrow window.
    Compact,
    /// The bubbles on the page of a task, of a person or of the agent.
    Bubble { small: bool, mine: bool },
    /// The narrow Geni panel.
    Panel,
    /// An answer in the conversation with Geni.
    Geni,
    /// The brief or the recap of a meeting.
    Brief,
}

impl Prose {
    const fn size(self) -> f32 {
        match self {
            Self::Panel => 13.,
            Self::Geni => 13.5,
            Self::Chat | Self::Compact => 14.,
            Self::Bubble { small: true, .. } => 14.,
            Self::Bubble { .. } => 14.5,
            Self::Review => 14.6,
            Self::Brief => 15.,
        }
    }

    pub(super) const fn line(self) -> f32 {
        match self {
            Self::Chat => 21.7,
            Self::Review => 23.,
            Self::Compact => 22.1,
            Self::Bubble { small: true, .. } => 22.68,
            Self::Bubble { .. } => 23.49,
            Self::Panel => 20.15,
            Self::Geni => 21.6,
            Self::Brief => 23.7,
        }
    }

    /// A conversation with an agent on a computer.
    const fn talks(self) -> bool {
        matches!(
            self,
            Self::Chat | Self::Review | Self::Compact | Self::Bubble { .. }
        )
    }

    /// The words of the agent on the page of a task are a little lighter.
    const fn quiet(self) -> bool {
        matches!(self, Self::Bubble { mine: false, .. })
    }

    const fn chip(self) -> Chip {
        match self {
            Self::Chat
            | Self::Review
            | Self::Compact
            | Self::Bubble { .. }
            | Self::Geni
            | Self::Brief => Chip {
                inset: vec2(5., 1.),
                radius: 5,
            },
            Self::Panel => Chip {
                inset: vec2(3., 0.),
                radius: 3,
            },
        }
    }
}

#[derive(Default)]
struct Parse;

impl ComputerMut<&str, Arc<Document>> for Parse {
    fn compute(&mut self, text: &str) -> Arc<Document> {
        Arc::new(Document::parse(text))
    }
}

fn document(ui: &Ui, text: &str) -> Arc<Document> {
    ui.memory_mut(|memory| {
        memory
            .caches
            .cache::<FrameCache<Arc<Document>, Parse>>()
            .get(text)
    })
}

/// A part of a message that has no formats, so a page can lay it out itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Simple {
    Words(String),
    List(Vec<String>),
}

/// The parts of a message, or nothing when one of them needs more than plain
/// words.
pub(crate) fn simple(ui: &Ui, text: &str) -> Option<Vec<Simple>> {
    if text.len() > LIMIT {
        return None;
    }
    let document = document(ui, text);
    if document.blocks.is_empty() {
        return None;
    }
    let plain = |words: &parse::Inline| {
        let bare = |style: &parse::Style| *style == parse::Style::default();
        let all = words.runs.iter().all(|(_, style)| bare(style));
        all.then(|| words.words.trim_end_matches('\n').to_owned())
    };
    let blocks = document.blocks.iter().map(|block| match block {
        Block::Text(words) => plain(words).map(Simple::Words),
        Block::List { start: None, items } => {
            let points = items.iter().map(|item| match &item.blocks[..] {
                [Block::Text(words)] if item.done.is_none() => plain(words),
                _ => None,
            });
            points.collect::<Option<Vec<_>>>().map(Simple::List)
        }
        _ => None,
    });
    blocks.collect()
}

/// The words a reader sees, for a quote or a preview.
pub(crate) fn visible(ui: &Ui, text: &str) -> Option<Quote> {
    if text.len() > LIMIT {
        return None;
    }
    Quote::from_visible_text(&document(ui, text).words)
}

/// The width that a message needs, or nothing when it fills the row.
pub(super) fn width(ui: &Ui, prose: Prose, text: &str) -> Option<f32> {
    let document = document(ui, text);
    if document.words.trim().is_empty() {
        return None;
    }
    blocks::Page::new(prose).width(ui, &document.blocks)
}

/// The width that a page gives [`show`], or [`message`] for the words of a
/// person, when nothing limits it. The key keeps it for the next frames, as a
/// long conversation has many messages and few of them change.
pub(crate) fn wanted(ui: &Ui, key: Id, prose: Prose, text: &str) -> f32 {
    let scale = ui.ctx().pixels_per_point().to_bits();
    let of = Id::new((text, prose, scale));
    let known = ui.data(|data| data.get_temp::<(Id, f32)>(key));
    if let Some((_, wide)) = known.filter(|(known, _)| *known == of) {
        return wide;
    }
    let mine = matches!(prose, Prose::Bubble { mine: true, .. });
    let wide = (text.len() <= LIMIT)
        .then(|| {
            let restored = mine.then(|| pasted::restore(text)).flatten();
            width(ui, prose, restored.as_deref().unwrap_or(text))
        })
        .flatten()
        .unwrap_or(FULL);
    ui.data_mut(|data| data.insert_temp(key, (of, wide)));
    wide
}

pub(crate) fn show(ui: &mut Ui, prose: Prose, text: &str) {
    if text.is_empty() {
        return;
    }
    let document = (text.len() <= LIMIT).then(|| document(ui, text));
    match document {
        Some(document) if !document.blocks.is_empty() => {
            // Labels, tables and code blocks each set their own spacing.
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing.y = 0.;
                blocks::Page::new(prose).show(ui, &document.blocks);
            });
        }
        _ => {
            ui.add(egui::Label::new(text).wrap().selectable(true));
        }
    }
}

/// A person's own message. A table that a terminal saved on one line gets
/// its rows back first.
pub(crate) fn message(ui: &mut Ui, prose: Prose, text: &str) {
    let restored = (text.len() <= LIMIT)
        .then(|| pasted::restore(text))
        .flatten();
    show(ui, prose, restored.as_deref().unwrap_or(text));
}

/// Whether [`message`] gives a table its rows back.
pub(crate) fn has_pasted_table(text: &str) -> bool {
    text.len() <= LIMIT && pasted::restore(text).is_some()
}
