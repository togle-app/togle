//! What Ctrl+V brings into a program besides words. A picture without words,
//! such as a screenshot, is kept as a file for a week, and the program gets
//! its path. Claude Code and Codex attach it as a picture.
use anyhow::{Context, Result, bail, ensure};
use chrono::{DateTime, Utc};
use eframe::egui;
use image::{ImageFormat, RgbaImage};
use std::{
    fs::{self, OpenOptions},
    io::{Cursor, ErrorKind, Write},
    path::{Path, PathBuf},
    sync::mpsc,
    time::{Duration, SystemTime},
};

const KEEP: Duration = Duration::from_secs(7 * 24 * 60 * 60);
const MOST: usize = 25 * 1024 * 1024;

#[derive(Debug, PartialEq)]
pub(crate) enum Clip {
    Empty,
    Words(String),
    /// Files that someone copied, or the picture as a new file.
    Files(Vec<PathBuf>),
}

pub(crate) type Reading = mpsc::Receiver<Result<Clip>>;

/// Reads it away from the window. A large picture takes a moment to write.
pub(crate) fn read(folder: PathBuf) -> Result<Reading> {
    let (send, receive) = mpsc::sync_channel(1);
    std::thread::Builder::new()
        .name("togle-clipboard".into())
        .spawn(move || {
            let _ = send.send(clip(&folder));
        })?;
    Ok(receive)
}

/// Files that someone pastes into a message.
#[derive(Default)]
pub(crate) struct Pasting(Option<Reading>);

impl Pasting {
    /// Someone pasted, and the clipboard holds something other than words.
    pub fn asked(input: &egui::InputState) -> bool {
        let empty =
            |event: &egui::Event| matches!(event, egui::Event::Paste(words) if words.is_empty());
        input.events.iter().any(empty)
    }

    pub fn start(&mut self) -> Result<()> {
        if self.0.is_none() {
            let folder = togle_native_host::dev_home()?.join("pasted");
            self.0 = Some(read(folder)?);
        }
        Ok(())
    }

    pub fn busy(&self) -> bool {
        self.0.is_some()
    }

    /// The files, once they are there. Words are already in their field.
    pub fn poll(&mut self, ctx: &egui::Context) -> Option<Result<Vec<PathBuf>>> {
        let answer = match self.0.as_ref()?.try_recv() {
            Err(mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(60));
                return None;
            }
            Ok(Ok(Clip::Files(files))) => Ok(files),
            Ok(Ok(Clip::Words(_) | Clip::Empty)) | Err(_) => Ok(Vec::new()),
            Ok(Err(error)) => Err(error),
        };
        self.0 = None;
        Some(answer)
    }

    #[cfg(test)]
    pub fn from(clip: Result<Clip>) -> Self {
        let (send, receive) = mpsc::sync_channel(1);
        send.send(clip).unwrap();
        Self(Some(receive))
    }
}

fn clip(folder: &Path) -> Result<Clip> {
    let mut clipboard = arboard::Clipboard::new().context("Could not open the clipboard")?;
    match clipboard.get_text() {
        Ok(words) if !words.is_empty() => return Ok(Clip::Words(words)),
        _ => {}
    }
    #[cfg(windows)]
    let files = copied_files();
    #[cfg(not(windows))]
    let files = clipboard.get().file_list().ok();
    if let Some(files) = files
        && !files.is_empty()
    {
        return Ok(Clip::Files(files));
    }
    let picture = match clipboard.get_image() {
        Ok(picture) => picture,
        Err(arboard::Error::ContentNotAvailable) => return Ok(Clip::Empty),
        Err(_) => bail!("That is not a picture Togle can paste."),
    };
    let (width, height) = (picture.width as u32, picture.height as u32);
    let picture = RgbaImage::from_raw(width, height, picture.bytes.into_owned())
        .context("That is not a picture Togle can paste.")?;
    let file = save(folder, &picture, Utc::now())?;
    prune(folder, SystemTime::now());
    Ok(Clip::Files(vec![file]))
}

/// The files that someone copied. Windows has a function for this, and it ends
/// the program when the list of the other program is damaged.
#[cfg(windows)]
fn copied_files() -> Option<Vec<PathBuf>> {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt, ptr, slice};
    use windows_sys::Win32::System::{
        DataExchange::{
            CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
        },
        Memory::{GlobalLock, GlobalSize, GlobalUnlock},
    };
    const CF_HDROP: u32 = 15;

    struct Open;
    impl Drop for Open {
        fn drop(&mut self) {
            unsafe { CloseClipboard() };
        }
    }
    if unsafe { IsClipboardFormatAvailable(CF_HDROP) } == 0 {
        return None;
    }
    // Another program can have it open for a moment.
    let mut tries = 0;
    let _open = loop {
        if unsafe { OpenClipboard(ptr::null_mut()) } != 0 {
            break Open;
        }
        tries += 1;
        if tries == 5 {
            return None;
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    let list = unsafe {
        let data = GetClipboardData(CF_HDROP);
        let bytes = match data.is_null() {
            true => return None,
            false => GlobalLock(data).cast::<u8>(),
        };
        if bytes.is_null() {
            return None;
        }
        let list = slice::from_raw_parts(bytes, GlobalSize(data)).to_vec();
        GlobalUnlock(data);
        list
    };
    let names = names_of(&list)?;
    let paths = names.iter().map(|name| OsString::from_wide(name).into());
    Some(paths.collect())
}

/// The names in a list of copied files, `None` for a damaged one. Its head has
/// the place of the first name, a point, and two switches. Each name ends with
/// a zero, and so does the list.
#[cfg(any(windows, test))]
fn names_of(list: &[u8]) -> Option<Vec<Vec<u16>>> {
    let number = |at: usize| {
        let bytes = list.get(at..at + 4)?;
        Some(u32::from_le_bytes(bytes.try_into().ok()?))
    };
    let names = list.get(number(0)? as usize..)?;
    let letters: Vec<u16> = match number(16)? {
        // An old program. Letters outside ASCII depend on its language.
        0 if names.is_ascii() => names.iter().map(|byte| u16::from(*byte)).collect(),
        0 => return None,
        _ => names
            .as_chunks()
            .0
            .iter()
            .map(|pair| u16::from_le_bytes(*pair))
            .collect(),
    };
    let mut found = Vec::new();
    let mut rest = &letters[..];
    loop {
        let end = rest.iter().position(|letter| *letter == 0)?;
        if end == 0 {
            return Some(found);
        }
        found.push(rest[..end].to_vec());
        rest = &rest[end + 1..];
    }
}

/// A picture that Togle Show copied, and the words spoken with it. A program
/// on another computer cannot open its path.
pub(crate) fn shown_picture(text: &str) -> Option<(PathBuf, String)> {
    let quoted = text.strip_prefix('"').and_then(|t| t.split_once("\" "));
    let (path, words) = quoted.unwrap_or((text, ""));
    let path = path.trim();
    let inner = path.strip_prefix('"').and_then(|p| p.strip_suffix('"'));
    let path = Path::new(inner.unwrap_or(path));
    let stamp = path.file_name()?.to_str()?;
    let stamp = stamp.strip_prefix("show-")?.strip_suffix("Z.png")?;
    let digits = |c: char| if c.is_ascii_digit() { '0' } else { c };
    let shown = stamp
        .chars()
        .map(digits)
        .eq("0000-00-00T00-00-00-000".chars())
        && path.is_absolute()
        && path.parent()?.ends_with("pictures")
        && !path.to_str()?.contains(['"', '\r', '\n']);
    shown.then(|| (path.to_owned(), words.to_owned()))
}

/// The name has no space in it, so that the path stays one word.
fn save(folder: &Path, picture: &RgbaImage, now: DateTime<Utc>) -> Result<PathBuf> {
    ensure!(
        picture.width() > 0 && picture.height() > 0,
        "There was no picture to paste."
    );
    let mut bytes = Cursor::new(Vec::new());
    picture.write_to(&mut bytes, ImageFormat::Png)?;
    let bytes = bytes.into_inner();
    ensure!(bytes.len() <= MOST, "That picture is too big to paste.");
    fs::create_dir_all(folder)?;
    let stamp = now.format("%Y%m%d-%H%M%S");
    for number in 1..1000 {
        let name = match number {
            1 => format!("paste-{stamp}.png"),
            _ => format!("paste-{stamp}-{number}.png"),
        };
        let path = folder.join(name);
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        match options.open(&path) {
            Ok(mut file) => {
                file.write_all(&bytes)?;
                return Ok(path);
            }
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error.into()),
        }
    }
    bail!("Too many pictures were pasted at once.")
}

/// Deletes the pictures that were pasted more than a week ago.
fn prune(folder: &Path, now: SystemTime) {
    for file in fs::read_dir(folder).into_iter().flatten().flatten() {
        let name = file.file_name();
        let ours = name.to_str().is_some_and(|name| {
            let stem = name.strip_prefix("paste-").and_then(|name| {
                let kinds = [".png", ".jpg", ".gif", ".webp"];
                kinds.iter().find_map(|kind| name.strip_suffix(kind))
            });
            stem.is_some_and(|stem| {
                let mut letters = stem.chars();
                !stem.is_empty()
                    && letters.all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
            })
        });
        let old = ours
            && file.metadata().is_ok_and(|file| {
                let changed = file.is_file().then(|| file.modified().ok()).flatten();
                changed.is_some_and(|at| now.duration_since(at).is_ok_and(|age| age > KEEP))
            });
        if old {
            let _ = fs::remove_file(file.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_damaged_list_of_copied_files_is_no_list() {
        let head = |names: u32, wide: u32| {
            let mut list = names.to_le_bytes().to_vec();
            list.extend([0; 12]);
            list.extend(wide.to_le_bytes());
            list
        };
        let wide =
            |words: &str| -> Vec<u8> { words.encode_utf16().flat_map(u16::to_le_bytes).collect() };
        let list = |head: Vec<u8>, names: Vec<u8>| [head, names].concat();
        let read = |list: &[u8]| {
            let names = names_of(list)?;
            Some(
                names
                    .iter()
                    .map(|name| String::from_utf16_lossy(name))
                    .collect::<Vec<_>>(),
            )
        };
        let two = ["C:\\a b.txt".to_owned(), "D:\\ü.png".to_owned()];
        let good = list(head(20, 1), wide("C:\\a b.txt\0D:\\ü.png\0\0"));
        assert_eq!(read(&good), Some(two.to_vec()));
        // The memory of the clipboard can be larger than the list.
        let longer = list(good.clone(), vec![7; 9]);
        assert_eq!(read(&longer), Some(two.to_vec()));
        let old = list(head(20, 0), b"C:\\a.txt\0\0".to_vec());
        assert_eq!(read(&old), Some(vec!["C:\\a.txt".to_owned()]));
        for damaged in [
            Vec::new(),
            vec![1, 2, 3, 4],
            head(20, 1),
            head(u32::MAX, 1),
            list(head(0x7fff_ff00, 1), vec![0; 8]),
            list(head(20, 1), wide("C:\\a.txt")),
            list(head(20, 1), wide("C:\\a.txt\0")),
            list(head(20, 1), vec![0]),
            list(head(20, 0), vec![0xff, 0, 0]),
        ] {
            assert_eq!(read(&damaged), None, "{damaged:?}");
        }
    }

    #[test]
    fn pasted_files_arrive_once_and_words_stay_in_their_field() {
        let ctx = egui::Context::default();
        let mut pasting = Pasting::default();
        assert!(pasting.poll(&ctx).is_none() && !pasting.busy());
        let files = vec![PathBuf::from("paste-1.png")];
        let mut pasting = Pasting::from(Ok(Clip::Files(files.clone())));
        assert!(pasting.busy());
        assert_eq!(pasting.poll(&ctx).unwrap().unwrap(), files);
        assert!(pasting.poll(&ctx).is_none() && !pasting.busy());
        let mut pasting = Pasting::from(Ok(Clip::Words("Look".into())));
        assert!(pasting.poll(&ctx).unwrap().unwrap().is_empty());
        let mut pasting = Pasting::from(Err(anyhow::anyhow!("no")));
        assert!(pasting.poll(&ctx).unwrap().is_err() && !pasting.busy());
        let (send, receive) = mpsc::sync_channel::<Result<Clip>>(1);
        let mut pasting = Pasting(Some(receive));
        assert!(pasting.poll(&ctx).is_none() && pasting.busy());
        drop(send);
        assert!(pasting.poll(&ctx).unwrap().unwrap().is_empty());
    }

    #[test]
    fn a_pasted_picture_becomes_a_file_that_is_kept_for_a_week() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path().join("pasted");
        let mut picture = RgbaImage::new(3, 2);
        picture.put_pixel(2, 1, image::Rgba([9, 8, 7, 255]));
        let now: DateTime<Utc> = "2026-12-23T04:05:06Z".parse().unwrap();
        let first = save(&folder, &picture, now).unwrap();
        let second = save(&folder, &picture, now).unwrap();
        assert_eq!(first, folder.join("paste-20261223-040506.png"));
        assert_eq!(second, folder.join("paste-20261223-040506-2.png"));
        assert_eq!(image::open(&first).unwrap().into_rgba8(), picture);
        assert!(save(&folder, &RgbaImage::new(0, 0), now).is_err());

        let others = ["notes.png", "paste-a b.png", "paste-.png", "paste-1.txt"];
        for name in others {
            fs::write(folder.join(name), "x").unwrap();
        }
        fs::create_dir(folder.join("paste-folder.png")).unwrap();
        prune(&folder, SystemTime::now());
        assert!(first.exists() && second.exists());
        prune(&folder, SystemTime::now() + KEEP + Duration::from_secs(60));
        assert!(!first.exists() && !second.exists());
        assert!(others.iter().all(|name| folder.join(name).exists()));
        assert!(folder.join("paste-folder.png").exists());
    }
}
