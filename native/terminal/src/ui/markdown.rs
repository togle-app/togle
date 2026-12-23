//! One Markdown view for agent replies, Ask Geni and meeting briefs. Nothing
//! is fetched or opened while someone reads.
mod blocks;
mod links;
mod parse;
mod pasted;
mod words;

use super::Density;
#[cfg_attr(not(feature = "window"), allow(unused_imports))]
pub(crate) use blocks::section_colors;
use egui::{
    Ui,
    cache::{ComputerMut, FrameCache},
    vec2,
};
use parse::Document;
use std::sync::Arc;
use togle_session::{Quote, calls::notes::SectionKind};
use words::Chip;

/// Text larger than this is shown as it is.
const LIMIT: usize = 200_000;

/// Where a passage is shown. The design gives each place its own sizes.
#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(feature = "window"), allow(dead_code))]
pub(crate) enum Prose {
    /// A desktop conversation with an agent.
    Chat,
    /// The bubbles of the conversation under a task.
    Review,
    /// The same bubbles in a narrow window.
    Compact,
    /// The narrow Geni panel.
    Panel,
    /// Every conversation on the phone.
    Phone,
    /// The brief or the recap of a meeting.
    Brief,
    /// An answer about a meeting.
    Talk,
    /// The first words of a call's notes.
    Lead,
    /// One section of a call's notes. Its marks have the color of its kind.
    Section(SectionKind),
}

impl Prose {
    const fn density(self) -> Density {
        match self {
            Self::Phone => Density::Touch,
            _ => Density::Desktop,
        }
    }

    const fn size(self) -> f32 {
        match self {
            Self::Panel | Self::Section(_) => 13.,
            Self::Chat | Self::Compact | Self::Phone | Self::Talk | Self::Lead => 14.,
            Self::Review => 14.6,
            Self::Brief => 15.,
        }
    }

    pub(super) const fn line(self) -> f32 {
        match self {
            Self::Chat => 21.7,
            Self::Review => 23.,
            Self::Compact => 22.1,
            Self::Panel | Self::Section(_) => 20.15,
            Self::Phone => 22.,
            Self::Brief => 23.7,
            Self::Talk => 21.,
            Self::Lead => 22.4,
        }
    }

    /// A conversation with an agent on a computer.
    const fn talks(self) -> bool {
        matches!(self, Self::Chat | Self::Review | Self::Compact)
    }

    /// The size of a word of code.
    const fn code(self) -> f32 {
        match self {
            Self::Phone => 13.,
            _ => 12.,
        }
    }

    const fn chip(self) -> Chip {
        match self {
            Self::Chat | Self::Review | Self::Compact | Self::Brief | Self::Talk | Self::Lead => {
                Chip::Snug {
                    inset: vec2(5., 1.),
                    radius: 5,
                }
            }
            Self::Panel | Self::Section(_) => Chip::Snug {
                inset: vec2(3., 0.),
                radius: 3,
            },
            Self::Phone => Chip::Line,
        }
    }

    /// The notes of a call cite its transcript. Those times lead there.
    const fn cites(self) -> bool {
        matches!(self, Self::Lead | Self::Section(_))
    }
}

#[derive(Default)]
struct Parse;

impl ComputerMut<&str, Arc<Document>> for Parse {
    fn compute(&mut self, text: &str) -> Arc<Document> {
        Arc::new(Document::parse(text))
    }
}

#[derive(Default)]
struct ParseNotes;

impl ComputerMut<&str, Arc<Document>> for ParseNotes {
    fn compute(&mut self, text: &str) -> Arc<Document> {
        Arc::new(Document::notes(text))
    }
}

fn notes(ui: &Ui, text: &str) -> Arc<Document> {
    ui.memory_mut(|memory| {
        memory
            .caches
            .cache::<FrameCache<Arc<Document>, ParseNotes>>()
            .get(text)
    })
}

/// The moment of the call, in seconds, that someone pressed in the notes above.
#[cfg_attr(not(feature = "window"), allow(dead_code))]
pub(crate) fn cited(ui: &Ui) -> Option<i64> {
    ui.data_mut(|data| data.remove_temp::<i64>(words::cited_id()))
}

fn document(ui: &Ui, text: &str) -> Arc<Document> {
    ui.memory_mut(|memory| {
        memory
            .caches
            .cache::<FrameCache<Arc<Document>, Parse>>()
            .get(text)
    })
}

/// The words a reader sees, for a quote or a preview.
pub(super) fn visible(ui: &Ui, text: &str) -> Option<Quote> {
    if text.len() > LIMIT {
        return None;
    }
    Quote::from_visible_text(&document(ui, text).words)
}

/// The width that a short message needs, or nothing when it fills the row.
pub(super) fn width(ui: &Ui, prose: Prose, text: &str) -> Option<f32> {
    let document = document(ui, text);
    if document.words.trim().is_empty() {
        return None;
    }
    blocks::Page::new(prose).width(ui, &document.blocks)
}

pub(crate) fn show(ui: &mut Ui, prose: Prose, text: &str) {
    if text.is_empty() {
        return;
    }
    let document = (text.len() <= LIMIT).then(|| {
        if prose.cites() {
            notes(ui, text)
        } else {
            document(ui, text)
        }
    });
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
pub(super) fn message(ui: &mut Ui, prose: Prose, text: &str) {
    let restored = (text.len() <= LIMIT)
        .then(|| pasted::restore(text))
        .flatten();
    show(ui, prose, restored.as_deref().unwrap_or(text));
}
