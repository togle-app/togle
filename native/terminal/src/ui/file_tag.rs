//! The files that go with a message on a computer, side by side in the look of
//! the design. They stand over the reply box while the reply is being
//! written, and with the message once it is said.
use super::{Symbol, banner::place};
use crate::{
    theme::Palette,
    view::{self, *},
};
use egui::Ui;
use taffy::prelude::AlignItems;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileAction {
    Save,
    Remove,
}

#[derive(Clone, Copy, Debug)]
pub struct FileTag<'a> {
    pub name: &'a str,
    /// Togle keeps a copy that a person can save.
    pub copy: bool,
}

impl FileTag<'_> {
    /// `draft` says that it goes with the reply in the box and can still be
    /// taken out.
    fn draw<'b>(self, p: &'static Palette, draft: bool) -> El<'b, FileAction> {
        let name = self.name;
        let remove = format!("Remove {name}");
        flex()
            .align(AlignItems::CENTER)
            .gap(6.)
            .pad(if draft {
                (4., 5., 4., 9.)
            } else {
                (4., 9., 4., 9.)
            })
            .radius(7.)
            .border(1., p.line)
            .fill(p.raised)
            .font(12., 510)
            .max_w(if self.copy { 300. } else { 210. })
            .kids([
                icon(Symbol::Paperclip, 14.).ink(p.muted),
                text(name).ellipsis().tip(name),
            ])
            .kid_if(self.copy, || {
                press(p)
                    .pad((1., 4.))
                    .no_shrink()
                    .nowrap()
                    .ink(p.accent)
                    .kid(text("Save copy"))
                    .label(format!("Save a copy of {name}"))
                    .on(FileAction::Save)
            })
            .kid_if(draft, || {
                press(p)
                    .pad(2.)
                    .no_shrink()
                    .ink(p.muted)
                    .kid(icon(Symbol::SmallX, 12.))
                    .label(&remove)
                    .tip(&remove)
                    .on(FileAction::Remove)
            })
    }
}

/// Returns the file that someone pressed, by its place, and what for.
pub fn file_tags<'a>(
    ui: &mut Ui,
    draft: bool,
    files: impl IntoIterator<Item = FileTag<'a>>,
) -> Option<(usize, FileAction)> {
    let p = view::colors(ui);
    let files = files.into_iter().enumerate();
    let files = files.map(|(index, file)| file.draw(p, draft).map(move |action| (index, action)));
    place(ui, "files", row().wrap().gap(6.).kids(files))
}

/// How wide the files of a message are side by side.
pub fn file_tags_width<'a>(ui: &Ui, files: impl IntoIterator<Item = FileTag<'a>>) -> f32 {
    let p = view::colors(ui);
    let files = files.into_iter().map(|file| file.draw(p, false));
    let wide = view::lay(ui, row().gap(6.).kids(files), None, None)
        .size()
        .x;
    // A part of a point less would put the last one on a line of its own.
    wide.ceil() + 1.
}

#[cfg(all(test, feature = "terminal-accessibility"))]
mod tests {
    use super::*;
    use crate::ui::stage::Stage;

    #[test]
    fn a_file_says_its_name_and_only_a_draft_lets_it_go() {
        let names = [
            "plan.png",
            "A long name of a photo from the last summer.png",
        ];
        let part = |draft, copy| {
            move |ui: &mut Ui| {
                let files = names.map(|name| FileTag { name, copy });
                file_tags(ui, draft, files)
            }
        };
        for width in [240., 700.] {
            let stage = Stage::new(width);
            let shown = stage.show(part(false, false));
            assert!(names.iter().all(|name| shown.has(name)));
            assert!(shown.buttons().is_empty());
            let long = format!("Remove {}", names[1]);
            let gone = stage.press(&long, part(true, true));
            assert_eq!(gone, Some((1, FileAction::Remove)));
            let kept = stage.press("Save a copy of plan.png", part(true, true));
            assert_eq!(kept, Some((0, FileAction::Save)));
        }
    }
}
