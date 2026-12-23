//! The Windows clipboard: borrowed for one paste and given back, or filled
//! for the person.
use crate::voice::field::Lease;
use anyhow::{Context, Result, bail, ensure};
use std::path::Path;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use windows_sys::Win32::Foundation::{GlobalFree, HANDLE, HWND};
use windows_sys::Win32::Graphics::Gdi::{CopyEnhMetaFileW, DeleteEnhMetaFile, HENHMETAFILE};
use windows_sys::Win32::System::DataExchange::*;
use windows_sys::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, HWND_MESSAGE};
use windows_sys::w;

const BITMAP: u32 = 2;
const METAFILE: u32 = 3;
const DIB: u32 = 8;
const PALETTE: u32 = 9;
const TEXT: u32 = 13;
const DRAWING: u32 = 14;
/// Formats that only their own app can draw, or that hold objects no other
/// program may copy.
const PRIVATE: [std::ops::RangeInclusive<u32>; 2] = [0x80..=0x8f, 0x200..=0x3ff];
/// More than this is not carried back and forth.
const MOST: usize = 128 * 1_024 * 1_024;

const CHANGED: &str = "The clipboard changed. Try dictation again.";
const KEPT: &str = "The clipboard could not be preserved.";

pub fn number() -> u32 {
    unsafe { GetClipboardSequenceNumber() }
}

/// The clipboard belongs to a window. This one lives as long as the borrowed
/// words are on it.
struct Owner(HWND);

impl Owner {
    fn new() -> Result<Self> {
        let window = unsafe {
            CreateWindowExW(
                0,
                w!("STATIC"),
                w!("Togle clipboard"),
                0,
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                null_mut(),
                null_mut(),
                std::ptr::null(),
            )
        };
        ensure!(!window.is_null(), "The clipboard is unavailable.");
        Ok(Self(window))
    }

    /// Other apps hold the clipboard for a moment at a time.
    fn open(&self) -> Result<Open> {
        for _ in 0..5 {
            if unsafe { OpenClipboard(self.0) } != 0 {
                return Ok(Open);
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        bail!("The clipboard is in use.")
    }
}

impl Drop for Owner {
    fn drop(&mut self) {
        unsafe { DestroyWindow(self.0) };
    }
}

struct Open;

impl Drop for Open {
    fn drop(&mut self) {
        unsafe { CloseClipboard() };
    }
}

impl Open {
    fn empty(&self) -> Result<()> {
        ensure!(unsafe { EmptyClipboard() } != 0, "The clipboard is in use.");
        Ok(())
    }

    fn put(&self, format: u32, bytes: &[u8]) -> Result<()> {
        // Windows takes the memory over when it accepts it.
        unsafe {
            let memory = GlobalAlloc(GMEM_MOVEABLE, bytes.len().max(1));
            ensure!(!memory.is_null(), "Not enough memory for the clipboard.");
            let place = GlobalLock(memory);
            if !place.is_null() {
                place.copy_from_nonoverlapping(bytes.as_ptr().cast(), bytes.len());
                GlobalUnlock(memory);
                if !SetClipboardData(format, memory).is_null() {
                    return Ok(());
                }
            }
            GlobalFree(memory);
        }
        bail!("The clipboard did not take the words.")
    }

    fn put_text(&self, text: &str) -> Result<()> {
        self.put(TEXT, &wide(text))
    }

    fn get(&self, format: u32) -> Option<Vec<u8>> {
        // The memory stays the clipboard's. It is read while it is open.
        unsafe {
            let memory: HANDLE = GetClipboardData(format);
            if memory.is_null() {
                return None;
            }
            let size = GlobalSize(memory);
            if size == 0 {
                return Some(Vec::new());
            }
            let place = GlobalLock(memory);
            if place.is_null() {
                return None;
            }
            let bytes = std::slice::from_raw_parts(place.cast::<u8>(), size).to_vec();
            GlobalUnlock(memory);
            Some(bytes)
        }
    }

    fn text(&self) -> Option<String> {
        let bytes = self.get(TEXT)?;
        let units = bytes.as_chunks::<2>().0.iter();
        let units = units.map(|unit| u16::from_le_bytes(*unit));
        let units: Vec<u16> = units.take_while(|unit| *unit != 0).collect();
        Some(String::from_utf16_lossy(&units))
    }

    fn formats(&self) -> Vec<u32> {
        let mut formats = Vec::new();
        let mut format = 0;
        loop {
            format = unsafe { EnumClipboardFormats(format) };
            if format == 0 {
                return formats;
            }
            formats.push(format);
        }
    }
}

/// Text as the clipboard holds it, with its end.
fn wide(text: &str) -> Vec<u8> {
    // Notepad and other old programs know only this kind of line break.
    let text = text.replace("\r\n", "\n").replace('\n', "\r\n");
    let units = text.encode_utf16().chain([0]);
    units.flat_map(u16::to_le_bytes).collect()
}

fn named(name: &str) -> u32 {
    let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
    unsafe { RegisterClipboardFormatW(name.as_ptr()) }
}

fn name(format: u32) -> String {
    let mut name = [0_u16; 128];
    let length = unsafe { GetClipboardFormatNameW(format, name.as_mut_ptr(), name.len() as i32) };
    String::from_utf16_lossy(&name[..usize::try_from(length).unwrap_or(0)])
}

/// What becomes of a format when the clipboard is saved.
#[derive(Debug, PartialEq, Eq)]
enum Keep {
    Bytes,
    Drawing,
    /// Windows makes it again from another one, or it only means something
    /// to the app that put it there.
    Leave,
    Impossible,
}

fn keep(format: u32, all: &[u32], name: &str) -> Keep {
    if PRIVATE.iter().any(|range| range.contains(&format)) {
        return Keep::Impossible;
    }
    let made_from = |other| {
        if all.contains(&other) {
            Keep::Leave
        } else {
            Keep::Impossible
        }
    };
    match format {
        BITMAP | PALETTE => made_from(DIB),
        METAFILE => made_from(DRAWING),
        DRAWING => Keep::Drawing,
        // The window of the app that copied, for OLE. It is gone by then.
        _ if matches!(name, "DataObject" | "Ole Private Data") => Keep::Leave,
        _ => Keep::Bytes,
    }
}

enum Saved {
    Bytes(u32, Vec<u8>),
    Drawing(HENHMETAFILE),
}

/// Holds a copy of everything that was on the clipboard.
pub struct Borrowed {
    owner: Owner,
    saved: Vec<Saved>,
    /// The clipboard's number when it was saved.
    captured: u32,
    /// Its number with Togle's words on it.
    published: Option<u32>,
    marker: u32,
    id: u64,
}

impl Borrowed {
    pub fn take() -> Result<Self, String> {
        Self::read().map_err(|error| error.to_string())
    }

    fn read() -> Result<Self> {
        static COUNT: AtomicU64 = AtomicU64::new(1);
        let owner = Owner::new()?;
        let captured = number();
        let open = owner.open()?;
        let mut lease = Self {
            owner,
            saved: Vec::new(),
            captured,
            published: None,
            marker: named("Togle.Dictation.ClipboardLease"),
            id: u64::from(std::process::id()) << 32 | COUNT.fetch_add(1, Ordering::Relaxed),
        };
        let formats = open.formats();
        let mut size = 0;
        // Every format is copied now. A promise of the other app would be
        // gone once Togle's words replace it.
        for format in &formats {
            match keep(*format, &formats, &name(*format)) {
                Keep::Leave => {}
                Keep::Impossible => bail!(KEPT),
                Keep::Drawing => {
                    let drawing =
                        unsafe { CopyEnhMetaFileW(GetClipboardData(DRAWING), std::ptr::null()) };
                    ensure!(!drawing.is_null(), KEPT);
                    lease.saved.push(Saved::Drawing(drawing));
                }
                Keep::Bytes => {
                    let bytes = open.get(*format).context(KEPT)?;
                    size += bytes.len();
                    ensure!(size <= MOST, KEPT);
                    lease.saved.push(Saved::Bytes(*format, bytes));
                }
            }
        }
        drop(open);
        ensure!(captured == number(), CHANGED);
        Ok(lease)
    }

    fn put(&mut self, fill: impl FnOnce(&Open) -> Result<()>) -> Result<()> {
        let open = self.owner.open()?;
        ensure!(self.captured == number(), CHANGED);
        open.empty()?;
        let filled = fill(&open).and_then(|()| {
            open.put(self.marker, &self.id.to_le_bytes())?;
            // Words that are only on their way don't belong in the history.
            for name in ["CanIncludeInClipboardHistory", "CanUploadToCloudClipboard"] {
                open.put(named(name), &[0; 4])?;
            }
            Ok(())
        });
        drop(open);
        // From here on the clipboard is Togle's, even when only a part went
        // in, and `give_back` puts the old one there.
        self.published = Some(number());
        filled
    }

    fn restore(&mut self) -> Result<()> {
        let Some(published) = self.published.take() else {
            return Ok(());
        };
        // Someone copied meanwhile: that is theirs.
        if number() != published {
            return Ok(());
        }
        let open = self.owner.open()?;
        let ours = open
            .get(self.marker)
            .is_none_or(|id| id.starts_with(&self.id.to_le_bytes()));
        if number() != published || !ours {
            return Ok(());
        }
        open.empty()?;
        let mut restored = Ok(());
        for saved in &mut self.saved {
            let result = match saved {
                Saved::Bytes(format, bytes) => open.put(*format, bytes),
                Saved::Drawing(drawing) => {
                    let taken = unsafe { SetClipboardData(DRAWING, *drawing) };
                    if taken.is_null() {
                        Err(anyhow::anyhow!(KEPT))
                    } else {
                        // Windows owns it now.
                        *drawing = null_mut();
                        Ok(())
                    }
                }
            };
            restored = restored.and(result);
        }
        restored
    }
}

impl Lease for Borrowed {
    fn publish(&mut self, text: &str) -> Result<(), String> {
        let put = self.put(|open| open.put_text(text));
        put.map_err(|error| error.to_string())
    }

    fn publish_picture(&mut self, file: &Path) -> Result<(), String> {
        // A plain text editor takes the path from the same paste.
        let path = format!("\"{}\" ", file.display());
        let put = picture(file).and_then(|(png, dib)| {
            self.put(|open| {
                open.put(DIB, &dib)?;
                open.put(named("PNG"), &png)?;
                open.put_text(&path)
            })
        });
        put.map_err(|error| error.to_string())
    }

    fn give_back(&mut self) -> Result<(), String> {
        self.restore().map_err(|error| error.to_string())
    }
}

impl Drop for Borrowed {
    fn drop(&mut self) {
        let _ = self.restore();
        for saved in &self.saved {
            if let Saved::Drawing(drawing) = saved
                && !drawing.is_null()
            {
                unsafe { DeleteEnhMetaFile(*drawing) };
            }
        }
    }
}

/// Copies for the person. These words may stay in the history like any other.
pub fn copy(text: &str, file: Option<&Path>) -> Result<()> {
    let picture = file.map(picture).transpose()?;
    ensure!(picture.is_some() || !text.is_empty(), "Nothing to copy.");
    let owner = Owner::new()?;
    let open = owner.open()?;
    open.empty()?;
    if let Some((png, dib)) = &picture {
        open.put(DIB, dib)?;
        open.put(named("PNG"), png)?;
    }
    if !text.is_empty() {
        open.put_text(text)?;
    }
    Ok(())
}

pub fn text() -> Option<String> {
    Owner::new().ok()?.open().ok()?.text()
}

/// The PNG file as it is, and the bitmap for older programs.
fn picture(file: &Path) -> Result<(Vec<u8>, Vec<u8>)> {
    let png = std::fs::read(file)?;
    let picture = image::load_from_memory_with_format(&png, image::ImageFormat::Png)?;
    Ok((png, bitmap(&picture.into_rgb8())?))
}

/// Rows from the bottom up, blue first, each filled up to four bytes.
fn bitmap(picture: &image::RgbImage) -> Result<Vec<u8>> {
    let (width, height) = picture.dimensions();
    let row = (width as usize * 3).next_multiple_of(4);
    let size = u32::try_from(row * height as usize)?;
    let mut bytes = Vec::with_capacity(40 + size as usize);
    bytes.extend(40_u32.to_le_bytes());
    bytes.extend(i32::try_from(width)?.to_le_bytes());
    bytes.extend(i32::try_from(height)?.to_le_bytes());
    bytes.extend(1_u16.to_le_bytes());
    bytes.extend(24_u16.to_le_bytes());
    bytes.extend(0_u32.to_le_bytes());
    bytes.extend(size.to_le_bytes());
    bytes.extend([0; 16]);
    for pixels in picture.rows().rev() {
        let start = bytes.len();
        for pixel in pixels {
            let [red, green, blue] = pixel.0;
            bytes.extend([blue, green, red]);
        }
        bytes.resize(start + row, 0);
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    // The clipboard of this computer belongs to the person, so no test
    // touches it.

    #[test]
    fn a_saved_clipboard_leaves_out_only_what_windows_makes_again() {
        let picture = [BITMAP, DIB, 17, PALETTE];
        assert_eq!(keep(BITMAP, &picture, ""), Keep::Leave);
        assert_eq!(keep(DIB, &picture, ""), Keep::Bytes);
        assert_eq!(keep(BITMAP, &[BITMAP], ""), Keep::Impossible);
        assert_eq!(keep(DRAWING, &[METAFILE, DRAWING], ""), Keep::Drawing);
        assert_eq!(keep(METAFILE, &[METAFILE, DRAWING], ""), Keep::Leave);
        assert_eq!(keep(0xc00e, &[], "DataObject"), Keep::Leave);
        assert_eq!(keep(0xc0aa, &[], "HTML Format"), Keep::Bytes);
        // Only the app that copied can draw this one.
        assert_eq!(keep(0x80, &[0x80], ""), Keep::Impossible);
    }

    #[test]
    fn text_ends_and_breaks_lines_the_way_windows_does() {
        let bytes = wide("a\nb\r\nč");
        let units = bytes.as_chunks::<2>().0.iter();
        let units: Vec<u16> = units.map(|unit| u16::from_le_bytes(*unit)).collect();
        assert_eq!(String::from_utf16(&units).unwrap(), "a\r\nb\r\nč\0");
    }

    #[test]
    fn a_picture_becomes_a_bitmap_from_the_bottom_up() {
        let mut picture = image::RgbImage::new(3, 2);
        picture.put_pixel(0, 0, image::Rgb([1, 2, 3]));
        picture.put_pixel(2, 1, image::Rgb([7, 8, 9]));
        let bytes = bitmap(&picture).unwrap();
        assert_eq!(bytes.len(), 40 + 12 * 2);
        assert_eq!(bytes[..4], 40_u32.to_le_bytes());
        assert_eq!(bytes[14..16], 24_u16.to_le_bytes());
        // The lower row comes first, blue before red.
        assert_eq!(bytes[40 + 6..40 + 9], [9, 8, 7]);
        assert_eq!(bytes[40 + 12..40 + 15], [3, 2, 1]);
    }
}
