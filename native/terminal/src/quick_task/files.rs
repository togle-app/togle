//! Files that go with a task. An agent on this computer looks at pictures
//! and gets every other file as its path. The dialogs that choose them don't
//! stand over the main window, so that one goes on too.
use crate::{
    clipboard::Pasting,
    file_dialog::{Choosing, FileDialog},
};
use anyhow::{Result, ensure};
use eframe::egui::Context;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tempfile::TempPath;

/// Files in one message.
const MOST: usize = 8;
/// What an agent takes as a picture.
const PICTURE_BYTES: u64 = 8 * 1024 * 1024;

pub(super) struct Attached {
    pub path: PathBuf,
    /// A PNG or JPEG that an agent can look at.
    pub picture: bool,
    /// A screenshot of Togle's own. It goes away with the draft.
    own: Option<TempPath>,
}

impl Attached {
    pub fn name(&self) -> String {
        if self.own.is_some() {
            return "Screenshot".into();
        }
        let name = self.path.file_name().unwrap_or(self.path.as_os_str());
        name.to_string_lossy().into_owned()
    }
}

#[derive(Default)]
pub(super) struct Files {
    pub list: Vec<Attached>,
}

impl Files {
    fn room(&self) -> Result<()> {
        ensure!(
            self.list.len() < MOST,
            "Attach up to {MOST} files per message."
        );
        Ok(())
    }

    pub fn add(&mut self, path: PathBuf) -> Result<()> {
        if self.list.iter().any(|file| file.path == path) {
            return Ok(());
        }
        self.room()?;
        ensure!(path.exists(), "That file is gone. Choose it again.");
        self.list.push(Attached {
            picture: is_picture(&path),
            path,
            own: None,
        });
        Ok(())
    }

    pub fn add_all(&mut self, paths: impl IntoIterator<Item = PathBuf>) -> Result<()> {
        paths.into_iter().try_for_each(|path| self.add(path))
    }

    /// A screenshot that the person just took.
    pub fn add_own(&mut self, file: TempPath) -> Result<()> {
        self.room()?;
        self.list.push(Attached {
            path: file.to_path_buf(),
            picture: true,
            own: Some(file),
        });
        Ok(())
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// The only picture, if nothing else is attached. Another device takes no
    /// more than that with a message.
    pub fn one_picture(&self) -> Option<PathBuf> {
        match self.list.as_slice() {
            [file] if file.picture => Some(file.path.clone()),
            _ => None,
        }
    }

    /// The words with the paths of all files that do not go as pictures, and
    /// the first pictures by themselves.
    pub fn split(&mut self, words: &str, pictures: usize) -> Result<(String, Vec<PathBuf>)> {
        let mut looks = Vec::new();
        let mut paths = Vec::new();
        for file in &mut self.list {
            if file.picture && looks.len() < pictures {
                looks.push(file.path.clone());
                continue;
            }
            // The agent opens this path later, so the file has to stay.
            if let Some(own) = file.own.take() {
                file.path = own.keep()?;
            }
            paths.push(file.path.to_string_lossy().into_owned());
        }
        if paths.is_empty() {
            return Ok((words.to_owned(), looks));
        }
        let files = format!("Attached files\n{}", paths.join("\n"));
        let words = words.trim();
        let text = if words.is_empty() {
            files
        } else {
            format!("{words}\n\n{files}")
        };
        Ok((text, looks))
    }
}

/// Its content decides, because a name can say anything.
fn is_picture(path: &Path) -> bool {
    use image::ImageFormat::{Jpeg, Png};
    let small = path
        .metadata()
        .is_ok_and(|file| file.is_file() && (1..=PICTURE_BYTES).contains(&file.len()));
    let start = || {
        let mut start = Vec::new();
        let file = std::fs::File::open(path).ok()?;
        file.take(32).read_to_end(&mut start).ok()?;
        image::guess_format(&start).ok()
    };
    small && matches!(start(), Some(Png | Jpeg))
}

/// What the person chose or pasted.
#[derive(Debug, PartialEq)]
pub(super) enum Choice {
    Files(Vec<PathBuf>),
    Folder(PathBuf),
    Nothing,
}

/// What a dialog of the box asks for.
enum Wants {
    Files,
    Folder,
}

/// A dialog of the system, or a paste, that is not done yet.
#[derive(Default)]
pub(super) struct Picking {
    dialog: Choosing<Wants>,
    paste: Pasting,
}

impl Picking {
    /// While a dialog is open the box stays, although it lost the keyboard.
    pub fn has_dialog(&self) -> bool {
        self.dialog.waits()
    }

    pub fn busy(&self) -> bool {
        self.dialog.waits() || self.paste.busy()
    }

    pub fn choose_files(&mut self, ctx: &Context) {
        let dialog = FileDialog::files().title("Attach files").apart();
        self.dialog.open(ctx, dialog, Wants::Files);
    }

    pub fn choose_folder(&mut self, ctx: &Context, start: PathBuf) {
        let mut dialog = FileDialog::folder().title("Choose a folder").apart();
        if start.is_dir() {
            dialog = dialog.starts_in(start);
        }
        self.dialog.open(ctx, dialog, Wants::Folder);
    }

    pub fn paste(&mut self) -> Result<()> {
        self.paste.start()
    }

    /// What came back since the last look.
    pub fn poll(&mut self, ctx: &Context) -> Option<Result<Choice>> {
        if self.busy() {
            ctx.request_repaint_after(Duration::from_millis(60));
        }
        if let Some(answer) = self.dialog.take() {
            return Some(Ok(match (answer.place, answer.paths.as_slice()) {
                (_, []) => Choice::Nothing,
                (Wants::Files, files) => Choice::Files(files.to_vec()),
                (Wants::Folder, [folder, ..]) => Choice::Folder(folder.clone()),
            }));
        }
        self.paste.poll(ctx).map(|files| files.map(Choice::Files))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(folder: &Path, name: &str, bytes: &[u8]) -> PathBuf {
        let path = folder.join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    }

    #[test]
    fn pictures_go_as_pictures_and_all_other_files_as_their_paths() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path();
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbaImage::new(2, 2)
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        let first = write(folder, "first.png", png.get_ref());
        let second = write(folder, "second.png", png.get_ref());
        let plan = write(folder, "release plan.pdf", b"%PDF-1.7");
        let fake = write(folder, "not a picture.png", b"words");
        let mut files = Files::default();
        files
            .add_all([&first, &plan, &second, &fake, &plan].map(Clone::clone))
            .unwrap();
        assert_eq!(files.list.len(), 4, "the same file goes once");
        assert_eq!(files.one_picture(), None);

        let (text, pictures) = files.split(" Compare them ", 4).unwrap();
        assert_eq!(pictures, [first.clone(), second.clone()]);
        let paths = format!("{}\n{}", plan.display(), fake.display());
        assert_eq!(text, format!("Compare them\n\nAttached files\n{paths}"));
        let (text, pictures) = files.split("", 1).unwrap();
        assert_eq!(pictures, [first]);
        assert!(text.starts_with("Attached files\n"));
        assert!(text.contains(&second.display().to_string()));

        let mut plain = Files::default();
        assert_eq!(plain.split("Go on", 4).unwrap(), ("Go on".into(), vec![]));
        plain.add(second.clone()).unwrap();
        assert_eq!(plain.one_picture(), Some(second));
        assert!(plain.add(folder.join("gone.txt")).is_err());
    }

    #[test]
    fn eight_files_fit_in_a_message_and_the_ninth_says_so() {
        let folder = tempfile::tempdir().unwrap();
        let mut files = Files::default();
        for index in 0..8 {
            let path = write(folder.path(), &format!("{index}.txt"), b"x");
            files.add(path).unwrap();
        }
        let ninth = write(folder.path(), "9.txt", b"x");
        let error = files.add(ninth).unwrap_err().to_string();
        assert_eq!(error, "Attach up to 8 files per message.");
        assert_eq!(files.list.len(), 8);
    }

    #[test]
    fn a_screenshot_goes_away_with_the_draft_unless_an_agent_opens_it_later() {
        let mut files = Files::default();
        let shot = tempfile::NamedTempFile::new().unwrap().into_temp_path();
        let path = shot.to_path_buf();
        files.add_own(shot).unwrap();
        assert_eq!(files.list[0].name(), "Screenshot");
        assert_eq!(
            files.split("Look", 1).unwrap().1,
            std::slice::from_ref(&path)
        );
        drop(files);
        assert!(!path.exists());

        let mut files = Files::default();
        let shot = tempfile::NamedTempFile::new().unwrap().into_temp_path();
        let path = shot.to_path_buf();
        files.add_own(shot).unwrap();
        let (text, _) = files.split("Look", 0).unwrap();
        assert!(text.contains(&path.display().to_string()));
        drop(files);
        assert!(path.exists());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn an_answer_of_a_dialog_arrives_once() {
        let ctx = Context::default();
        let dialog = crate::file_dialog::MadeUp::over(&ctx);
        let mut picking = Picking::default();
        assert!(picking.poll(&ctx).is_none() && !picking.busy());
        let start = tempfile::tempdir().unwrap();
        picking.choose_folder(&ctx, start.path().to_owned());
        assert!(picking.has_dialog() && picking.poll(&ctx).is_none());
        dialog.choose(["Project"]);
        let answer = picking.poll(&ctx).unwrap().unwrap();
        assert_eq!(answer, Choice::Folder("Project".into()));
        assert!(!picking.has_dialog() && picking.poll(&ctx).is_none());

        picking.choose_files(&ctx);
        dialog.choose(["first.txt", "second.txt"]);
        let answer = picking.poll(&ctx).unwrap().unwrap();
        let files = ["first.txt", "second.txt"].map(PathBuf::from);
        assert_eq!(answer, Choice::Files(files.into()));
        picking.choose_folder(&ctx, PathBuf::from("gone"));
        dialog.cancel();
        assert_eq!(picking.poll(&ctx).unwrap().unwrap(), Choice::Nothing);

        // Both say what they are for, and neither stands over the window.
        let asked: [String; 3] = dialog.asked().try_into().unwrap();
        let [folder, files, gone] = asked;
        assert!(folder.contains("Choose a folder") && files.contains("Attach files"));
        assert!(folder.contains("folder: Some") && gone.contains("folder: None"));
        assert!(folder.contains("apart: true") && files.contains("apart: true"));
    }
}
