//! Pictures of a conversation. Togle keeps copies of the ones that came with
//! an imported session, and a person can save them.
mod previews;
use super::{Pressed, Request};
use eframe::egui::Ui;
pub(super) use previews::Pictures;
use togle_native_terminal::ui::{FileAction, FileTag, file_tags, file_tags_width};
use togle_session::{Action, ImageAttachment};

/// Files that a dialog or the agent accepts.
const TYPES: [&str; 3] = ["png", "jpg", "jpeg"];

/// A message still on its way has no transcript image to load yet.
pub(super) fn said(ui: &mut Ui, images: &[ImageAttachment], session: u64, pressed: &mut Pressed) {
    row(ui, images, false, |image| image.copied, session, pressed);
}

/// How wide [`said`] is where nothing limits it.
pub(super) fn said_width(ui: &Ui, images: &[ImageAttachment]) -> f32 {
    let files = images.iter().map(|image| FileTag {
        name: &image.name,
        copy: image.copied,
    });
    file_tags_width(ui, files)
}

/// Over the reply that they go with.
pub(super) fn attached(
    ui: &mut Ui,
    images: &[ImageAttachment],
    copies: bool,
    session: u64,
    pressed: &mut Pressed,
) {
    let copy = |image: &ImageAttachment| image.copied || copies;
    row(ui, images, true, copy, session, pressed);
}

fn row(
    ui: &mut Ui,
    images: &[ImageAttachment],
    draft: bool,
    copy: impl Fn(&ImageAttachment) -> bool,
    session: u64,
    pressed: &mut Pressed,
) {
    if images.is_empty() {
        return;
    }
    let files = images.iter().map(|image| FileTag {
        name: &image.name,
        copy: copy(image),
    });
    let Some((index, action)) = file_tags(ui, draft, files) else {
        return;
    };
    let image = &images[index];
    match action {
        FileAction::Remove => pressed.request = Some(Request::RemoveImage(image.id)),
        FileAction::Save => save(image, session, pressed),
    }
}

/// The files that go with a reply to the terminal of the earlier app. Returns
/// the place of the one that someone takes out.
#[cfg(windows)]
pub(super) fn taken_out(ui: &mut Ui, files: &[std::path::PathBuf]) -> Option<usize> {
    if files.is_empty() {
        return None;
    }
    let names = files
        .iter()
        .map(|path| path.file_name().unwrap_or_default().to_string_lossy());
    let names: Vec<_> = names.collect();
    let tags = names.iter().map(|name| FileTag { name, copy: false });
    file_tags(ui, true, tags).map(|(index, _)| index)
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
