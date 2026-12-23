//! Pictures of a conversation. Togle keeps copies of the ones that came with
//! an imported session, and a person can save them.
mod previews;
use super::{Pressed, Request};
use eframe::egui::{Ui, vec2};
pub(super) use previews::Pictures;
use togle_native_terminal::ui::{FileAction, FileTag};
use togle_session::{Action, ImageAttachment};

/// Files that a dialog or the agent accepts.
const TYPES: [&str; 3] = ["png", "jpg", "jpeg"];

/// A message still on its way has no transcript image to load yet.
pub(super) fn said(ui: &mut Ui, images: &[ImageAttachment], session: u64, pressed: &mut Pressed) {
    row(
        ui,
        6.,
        images,
        |image| (image.copied, false),
        session,
        pressed,
    );
}

/// Over the reply that they go with.
pub(super) fn attached(
    ui: &mut Ui,
    images: &[ImageAttachment],
    copies: bool,
    session: u64,
    pressed: &mut Pressed,
) {
    row(
        ui,
        10.,
        images,
        |image| (image.copied || copies, true),
        session,
        pressed,
    );
}

fn row(
    ui: &mut Ui,
    gap: f32,
    images: &[ImageAttachment],
    kind: impl Fn(&ImageAttachment) -> (bool, bool),
    session: u64,
    pressed: &mut Pressed,
) {
    if images.is_empty() {
        return;
    }
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(gap, gap);
        for image in images {
            let (copy, draft) = kind(image);
            let tag = FileTag {
                name: &image.name,
                draft,
                copy,
            };
            match tag.show(ui) {
                Some(FileAction::Remove) => {
                    pressed.request = Some(Request::RemoveImage(image.id));
                }
                Some(FileAction::Save) => save(image, session, pressed),
                None => {}
            }
        }
    });
}

fn save(image: &ImageAttachment, session: u64, pressed: &mut Pressed) {
    let dialog = rfd::FileDialog::new()
        .set_file_name(&image.name)
        .add_filter("Images", &TYPES);
    if let Some(destination) = dialog.save_file() {
        pressed.act(Action::SaveCopiedImage {
            session,
            image: image.id,
            destination,
        });
    }
}

/// Asks for pictures to send, four at most.
pub(super) fn choose() -> Vec<std::path::PathBuf> {
    let dialog = rfd::FileDialog::new().add_filter("Images", &TYPES);
    let files = dialog.pick_files().unwrap_or_default();
    files.into_iter().take(4).collect()
}
