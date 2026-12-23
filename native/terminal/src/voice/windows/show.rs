//! F8 Show on Windows: the screen under the pointer stands still in a window
//! above every app until the person has shown what they mean.
use super::overlay::{Base, Overlay, View};
use crate::voice::picture::Shot;
use crate::voice::service::{Look, ShowTurn};
use egui::{Rect, pos2};
use std::cell::Cell;
use std::ptr::null_mut;
use togle_native_terminal::ui::show::{SHADE, ShowSurface};
use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub struct Show {
    overlay: Overlay,
    /// None while no screen is frozen.
    frozen: Option<Frozen>,
}

struct Frozen {
    /// In pixels of all screens.
    screen: Rect,
    scale: f32,
    surface: ShowSurface,
    /// The window that was in front.
    before: HWND,
    look: Look,
    /// The keys that finish it.
    keys: String,
    /// It was not shown yet.
    new: bool,
    /// Something changed that no event told.
    changed: bool,
}

impl Show {
    pub fn new() -> Option<Self> {
        Some(Self {
            overlay: Overlay::new("Togle show", true)?,
            frozen: None,
        })
    }

    /// Takes the screen that the pointer is on. It shows with the first
    /// `draw`: until then the field with the cursor can still be found.
    pub fn freeze(&mut self, look: Look, keys: &str) -> bool {
        let Some((area, scale)) = screen() else {
            return false;
        };
        let Some(picture) = capture(area) else {
            return false;
        };
        let before = unsafe { GetForegroundWindow() };
        self.place(area, scale, picture, before, look, keys);
        true
    }

    fn place(
        &mut self,
        area: RECT,
        scale: f32,
        mut picture: Vec<u32>,
        before: HWND,
        look: Look,
        keys: &str,
    ) {
        let shaded = shade(&mut picture);
        self.overlay.set_base(Base {
            clear: picture,
            shaded,
        });
        self.frozen = Some(Frozen {
            screen: rect(area),
            scale,
            surface: ShowSurface::default(),
            before,
            look,
            keys: keys.into(),
            new: true,
            changed: true,
        });
    }

    pub fn draw(&mut self) -> ShowTurn {
        let Some(frozen) = &mut self.frozen else {
            return ShowTurn::default();
        };
        let mut action = None;
        let hole = Cell::new(None);
        let view = View {
            place: frozen.screen,
            scale: frozen.scale,
            look: frozen.look,
            changed: std::mem::take(&mut frozen.changed),
            hole: Some(&hole),
        };
        let (surface, keys) = (&mut frozen.surface, &frozen.keys);
        let again = self.overlay.frame(&view, &mut |ui| {
            action = surface.show(ui, keys).or(action);
            hole.set(surface.part());
        });
        let first = std::mem::take(&mut frozen.new);
        self.overlay.show();
        if first && !cfg!(test) {
            // Words can be typed at once. A click gives the keyboard too.
            unsafe { SetForegroundWindow(self.overlay.window()) };
        }
        ShowTurn { action, again }
    }

    /// Esc while words are typed on the picture.
    pub fn leave_words(&mut self) -> bool {
        self.frozen.as_mut().is_some_and(|frozen| {
            frozen.changed = true;
            frozen.surface.leave_words()
        })
    }

    /// Puts it away. The app from before is in front again, because only the
    /// window in front may hand that on.
    pub fn close(&mut self) -> Option<Shot> {
        let frozen = self.frozen.take()?;
        if !cfg!(test) && !frozen.before.is_null() {
            unsafe { SetForegroundWindow(frozen.before) };
        }
        let base = self.overlay.close()?;
        Some(Shot {
            pixels: base.clear,
            width: frozen.screen.width() as usize,
            scale: frozen.scale,
            surface: frozen.surface,
        })
    }
}

fn rect(area: RECT) -> Rect {
    Rect::from_min_max(
        pos2(area.left as f32, area.top as f32),
        pos2(area.right as f32, area.bottom as f32),
    )
}

/// The whole screen under the pointer, and its scale.
fn screen() -> Option<(RECT, f32)> {
    let mut at = POINT::default();
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let (mut across, mut down) = (96, 96);
    unsafe {
        GetCursorPos(&mut at);
        let monitor = MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST);
        if GetMonitorInfoW(monitor, &mut info) == 0 {
            return None;
        }
        GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut across, &mut down);
    }
    Some((info.rcMonitor, across as f32 / 96.))
}

/// What the screen shows now, without the windows that captures leave out.
fn capture(area: RECT) -> Option<Vec<u32>> {
    let (width, height) = (area.right - area.left, area.bottom - area.top);
    let count = usize::try_from(width).ok()? * usize::try_from(height).ok()?;
    if count == 0 || count > 40_000_000 {
        return None;
    }
    let mut pixels = vec![0_u32; count];
    let header = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            // From the top down.
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..Default::default()
        },
        ..Default::default()
    };
    unsafe {
        let desktop = GetDC(null_mut());
        let memory = CreateCompatibleDC(desktop);
        let bitmap = CreateCompatibleBitmap(desktop, width, height);
        let before = SelectObject(memory, bitmap);
        let copied = BitBlt(
            memory,
            0,
            0,
            width,
            height,
            desktop,
            area.left,
            area.top,
            SRCCOPY | CAPTUREBLT,
        );
        SelectObject(memory, before);
        let lines = GetDIBits(
            memory,
            bitmap,
            0,
            height as u32,
            pixels.as_mut_ptr().cast(),
            &raw const header as *mut BITMAPINFO,
            DIB_RGB_COLORS,
        );
        DeleteObject(bitmap);
        DeleteDC(memory);
        ReleaseDC(null_mut(), desktop);
        (copied != 0 && lines == height).then_some(pixels)
    }
}

/// The picture as it looks outside the chosen part. The screen gives no alpha,
/// and the picture gets it here too.
fn shade(picture: &mut [u32]) -> Vec<u32> {
    let mut shaded = vec![0; picture.len()];
    let left = ((1. - SHADE) * 256.) as u32;
    // Eight million pixels take a while, so each core does a part.
    let part = picture.len().div_ceil(8).max(1);
    std::thread::scope(|scope| {
        for (from, to) in picture.chunks_mut(part).zip(shaded.chunks_mut(part)) {
            scope.spawn(move || {
                for (from, to) in from.iter_mut().zip(to) {
                    *from |= 0xff00_0000;
                    // Red and blue at once, then green.
                    let ends = ((*from & 0x00ff_00ff) * left) >> 8 & 0x00ff_00ff;
                    let green = ((*from & 0x0000_ff00) * left) >> 8 & 0x0000_ff00;
                    *to = 0xff00_0000 | ends | green;
                }
            });
        }
    });
    shaded
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::vec2;
    use togle_native_terminal::ui::show::ShowAction;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_F8, VK_RETURN};

    // The picture is made up, and the window is never shown.

    fn stage() -> Show {
        let mut show = Show::new().unwrap();
        let area = RECT {
            left: -5_000,
            top: -5_000,
            right: -4_400,
            bottom: -4_600,
        };
        let picture = vec![0x0064_c832; 600 * 400];
        show.place(area, 1., picture, null_mut(), Look { still: true }, "F8");
        show
    }

    /// The person waits for the first frame, and nobody waits for the file.
    #[test]
    #[ignore = "Measures how long a large screen takes"]
    fn a_large_screen_is_quick_enough() {
        let (width, height) = (3_840, 2_160);
        let area = RECT {
            left: -9_000,
            top: -9_000,
            right: width - 9_000,
            bottom: height - 9_000,
        };
        let count = (width * height) as u32;
        let picture = (0..count).map(|at| at.wrapping_mul(2_654_435)).collect();
        let mut show = Show::new().unwrap();
        let start = std::time::Instant::now();
        show.place(area, 1.5, picture, null_mut(), Look { still: true }, "F8");
        show.draw();
        println!("first frame {:?}", start.elapsed());
        mouse(&show, WM_LBUTTONDOWN, 200, 200);
        mouse(&show, WM_MOUSEMOVE, 3_000, 1_800);
        let start = std::time::Instant::now();
        show.draw();
        println!("next frame {:?}", start.elapsed());
        mouse(&show, WM_LBUTTONUP, 3_000, 1_800);
        show.draw();
        let folder = tempfile::tempdir().unwrap();
        let start = std::time::Instant::now();
        let shot = show.close().unwrap();
        println!("put away {:?}", start.elapsed());
        let start = std::time::Instant::now();
        let file = shot.save(folder.path(), chrono::Utc::now()).unwrap();
        println!(
            "saved {:?}, {} bytes",
            start.elapsed(),
            file.metadata().unwrap().len()
        );
    }

    fn mouse(show: &Show, message: u32, x: i32, y: i32) {
        let at = (y << 16 | x & 0xffff) as isize;
        unsafe { SendMessageW(show.overlay.window(), message, 0, at) };
    }

    fn drag(show: &mut Show, from: (i32, i32), to: (i32, i32)) {
        mouse(show, WM_MOUSEMOVE, from.0, from.1);
        show.draw();
        mouse(show, WM_LBUTTONDOWN, from.0, from.1);
        show.draw();
        mouse(show, WM_MOUSEMOVE, to.0, to.1);
        show.draw();
        mouse(show, WM_LBUTTONUP, to.0, to.1);
        show.draw();
    }

    #[test]
    fn the_rest_of_the_screen_darkens_around_the_chosen_part() {
        let mut show = stage();
        show.draw();
        let at = |show: &mut Show, x: usize, y: usize| {
            let (width, pixels) = show.overlay.read().unwrap();
            pixels[y * width + x]
        };
        let (clear, dark) = (0xff64_c832, 0xff36_6d1b);
        assert_eq!(at(&mut show, 10, 10), clear);
        drag(&mut show, (100, 100), (300, 200));
        assert_eq!(at(&mut show, 10, 10), dark);
        assert_eq!(at(&mut show, 200, 150), clear);
        assert_eq!(at(&mut show, 200, 250), dark);
        // An arrow is drawn on it, and the rest stays.
        drag(&mut show, (150, 150), (250, 150));
        let ink = at(&mut show, 200, 150);
        assert!(ink >> 16 & 0xff > 200 && ink >> 8 & 0xff < 80, "{ink:x}");
        assert_eq!(at(&mut show, 200, 180), clear);
        let shot = show.close().unwrap();
        assert_eq!((shot.width, shot.pixels.len()), (600, 600 * 400));
        assert_eq!(shot.pixels[0], clear);
        let part = shot.surface.part().unwrap();
        assert_eq!(
            part,
            Rect::from_min_size(pos2(100., 100.), vec2(200., 100.))
        );
        assert!(show.close().is_none());
        assert_eq!(show.draw().action, None);
    }

    #[test]
    fn enter_finishes_and_esc_leaves() {
        let mut show = stage();
        show.draw();
        assert!(!show.leave_words());
        let key = |show: &mut Show, key: u16| {
            unsafe { SendMessageW(show.overlay.window(), WM_KEYDOWN, key.into(), 0) };
            show.draw().action
        };
        assert_eq!(key(&mut show, VK_RETURN), Some(ShowAction::Finish));
        assert_eq!(key(&mut show, VK_ESCAPE), Some(ShowAction::Cancel));
        // Another app may have taken the keys, and then only this window
        // hears about them.
        assert_eq!(key(&mut show, VK_F8), Some(ShowAction::Finish));
    }
}
