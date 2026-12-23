//! Togle's icon for the windows of the desktop app. The taskbar, the dock and the window switcher show it.
//!
//! build.rs puts the same file into the Windows program, for Explorer and shortcuts.

use eframe::egui::IconData;
use std::sync::{Arc, LazyLock};

const FILE: &[u8] = include_bytes!("../../../build/icon.ico");

/// The icon for a new window. Without one, eframe shows the icon of egui.
pub fn icon() -> Arc<IconData> {
    static ICON: LazyLock<Arc<IconData>> = LazyLock::new(|| Arc::new(load()));
    ICON.clone()
}

fn load() -> IconData {
    // An app bundle for macOS has the icon in every size. An empty one here leaves it in place.
    let program = std::env::current_exe().unwrap_or_default();
    let folder = program.parent().unwrap_or(&program);
    if cfg!(target_os = "macos") && folder.ends_with("Contents/MacOS") {
        return IconData::default();
    }
    // The file ends with its largest picture, 256 pixels wide.
    let start = FILE
        .windows(8)
        .rposition(|bytes| bytes == b"\x89PNG\r\n\x1a\n")
        .unwrap_or_default();
    let mut icon = eframe::icon_data::from_png_bytes(&FILE[start..]).unwrap_or_default();
    // For Windows, eframe shrinks the picture and mixes in the color of transparent pixels.
    // They are black in the file, which gives the tile a grey edge. This is the color of the tile.
    if cfg!(windows) {
        for pixel in icon.rgba.as_chunks_mut::<4>().0 {
            if pixel[3] == 0 {
                *pixel = [0x54, 0x63, 0xe7, 0];
            }
        }
    }
    icon
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::icon_data::IconDataExt as _;

    #[test]
    fn a_window_gets_the_largest_picture() {
        let icon = icon();
        assert_eq!((icon.width, icon.height), (256, 256));
        let picture = icon.to_image().expect("a complete picture");
        assert_eq!(picture.get_pixel(0, 0)[3], 0, "the corner is transparent");
        let [red, green, blue, alpha] = picture.get_pixel(40, 128).0;
        assert!(
            blue > 200 && red < 130 && green < 140 && alpha == 255,
            "the tile is indigo"
        );
        let [red, green, blue, _] = picture.get_pixel(181, 82).0;
        assert!(green > red && green > blue, "the dot is mint");
        assert!(Arc::ptr_eq(&icon, &super::icon()), "every window shares it");
    }

    #[cfg(windows)]
    #[test]
    fn small_sizes_have_no_grey_edge() {
        let picture = icon().to_image().expect("a complete picture");
        for size in [16, 24, 32, 48] {
            let small = image::imageops::resize(&picture, size, size, image::imageops::Lanczos3);
            let edge = small
                .pixels()
                .filter(|pixel| (40..250).contains(&pixel[3]))
                .map(|pixel| pixel[2])
                .min();
            assert!(
                edge.is_some_and(|blue| blue > 180),
                "{size} pixels: {edge:?}"
            );
        }
    }

    /// build.rs links the icon into this test program too.
    #[cfg(windows)]
    #[test]
    fn the_windows_program_has_every_size_and_a_name() {
        use windows_sys::Win32::System::LibraryLoader::{
            FindResourceW, LoadResource, LockResource, SizeofResource,
        };
        let resource = |kind: usize, id: usize| {
            let program = std::ptr::null_mut();
            // SAFETY: the program stays loaded, and with it the resources that it holds.
            unsafe {
                let found = FindResourceW(program, id as *const u16, kind as *const u16);
                assert!(!found.is_null(), "no resource {kind}/{id}");
                let data = LockResource(LoadResource(program, found)).cast::<u8>();
                std::slice::from_raw_parts(data, SizeofResource(program, found) as usize)
            }
        };
        let list = resource(14, 1);
        assert_eq!(list[..6], FILE[..6]);
        let count = usize::from(u16::from_le_bytes([FILE[4], FILE[5]]));
        assert_eq!(list.len(), 6 + 14 * count);
        let entries = FILE[6..].as_chunks::<16>().0;
        for (entry, listed) in entries.iter().zip(list[6..].as_chunks::<14>().0) {
            assert_eq!(listed[..12], entry[..12]);
            let number =
                |at: usize| u32::from_le_bytes(entry[at..at + 4].try_into().unwrap()) as usize;
            let picture = resource(3, usize::from(u16::from_le_bytes([listed[12], listed[13]])));
            assert_eq!(picture, &FILE[number(12)..number(12) + number(8)]);
        }
        let name: Vec<u8> = "Togle Native Dev"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        assert!(
            resource(16, 1)
                .windows(name.len())
                .any(|bytes| bytes == name)
        );
    }
}
