//! One Markdown view for agent replies, Ask Geni and meeting briefs. Nothing
//! is fetched or opened while someone reads.
mod blocks;
mod links;
mod parse;
mod pasted;
mod words;

use super::Density;
use egui::{
    Ui,
    cache::{ComputerMut, FrameCache},
    vec2,
};
use parse::Document;
use std::sync::Arc;
use togle_session::Quote;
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
}

impl Prose {
    const fn density(self) -> Density {
        match self {
            Self::Chat | Self::Review | Self::Compact | Self::Panel => Density::Desktop,
            Self::Phone => Density::Touch,
        }
    }

    const fn size(self) -> f32 {
        match self {
            Self::Panel => 13.,
            Self::Chat | Self::Compact | Self::Phone => 14.,
            Self::Review => 14.6,
        }
    }

    pub(super) const fn line(self) -> f32 {
        match self {
            Self::Chat => 21.7,
            Self::Review => 23.,
            Self::Compact => 22.1,
            Self::Panel => 20.15,
            Self::Phone => 22.,
        }
    }

    /// A conversation with an agent on a computer.
    const fn talks(self) -> bool {
        matches!(self, Self::Chat | Self::Review | Self::Compact)
    }

    /// The size of a word of code.
    const fn code(self) -> f32 {
        match self {
            Self::Chat | Self::Review | Self::Compact | Self::Panel => 12.,
            Self::Phone => 13.,
        }
    }

    const fn chip(self) -> Chip {
        match self {
            Self::Chat | Self::Review | Self::Compact => Chip::Snug {
                inset: vec2(5., 1.),
                radius: 5,
            },
            Self::Panel => Chip::Snug {
                inset: vec2(3., 0.),
                radius: 3,
            },
            Self::Phone => Chip::Line,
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
pub(super) fn message(ui: &mut Ui, prose: Prose, text: &str) {
    let restored = (text.len() <= LIMIT)
        .then(|| pasted::restore(text))
        .flatten();
    show(ui, prose, restored.as_deref().unwrap_or(text));
}
