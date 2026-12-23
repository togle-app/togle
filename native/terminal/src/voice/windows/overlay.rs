//! A window above every app that Togle draws itself. It never takes the
//! keyboard unless it was made for that, clicks go through where it is clear,
//! and screenshots and shared screens leave it out.
use crate::voice::paint::{Canvas, Painter, Part, difference, pixels};
use crate::voice::service::Look;
use egui::{
    CentralPanel, ClippedPrimitive, Context, CursorIcon, Event, Frame, Key, Modifiers,
    MouseWheelUnit, PointerButton, Pos2, RawInput, Rect, TextureId, TexturesDelta, Theme, Ui,
    ViewportId, ViewportInfo, pos2, vec2,
};
use std::cell::{Cell, RefCell};
use std::ptr::{null, null_mut};
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use togle_native_terminal::{theme, ui::show::PART_ROUND};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::w;

/// The fastest that anything here moves.
const FRAME: Duration = Duration::from_millis(16);

/// windows-sys keeps this one with the common controls.
const WM_MOUSELEAVE: u32 = 0x02a3;

/// What Windows said since the last frame, in pixels of the window.
struct Inbox {
    events: RefCell<Vec<Raw>>,
    cursor: Cell<HCURSOR>,
    takes_keys: bool,
    /// The first half of a character that needs two.
    half: Cell<Option<u16>>,
}

enum Raw {
    Moved(Pos2),
    Button(Pos2, bool),
    Left,
    Wheel(f32),
    Key(Key, bool, bool),
    Text(String),
    /// The screens or their scale changed.
    Screens,
}

pub struct Overlay {
    window: HWND,
    inbox: Box<Inbox>,
    pub ctx: Context,
    painter: Painter,
    surface: Option<Surface>,
    base: Option<Base>,
    /// The clear part of the picture, in pixels.
    hole: Part,
    shapes: Vec<ClippedPrimitive>,
    place: Rect,
    scale: f32,
    look: Option<Look>,
    visible: bool,
    start: Instant,
    due: Option<Instant>,
    pointer: Option<Pos2>,
}

/// A picture that lies under everything, with one pixel for each of the
/// surface.
pub struct Base {
    pub clear: Vec<u32>,
    /// The same picture as it looks outside the chosen part.
    pub shaded: Vec<u32>,
}

/// One frame of an overlay.
pub struct View<'a> {
    /// In pixels of all screens.
    pub place: Rect,
    pub scale: f32,
    pub look: Look,
    /// What it shows is not what it showed before.
    pub changed: bool,
    /// The chosen part of the picture, in points. The drawing says it. None
    /// is all of it.
    pub hole: Option<&'a Cell<Option<Rect>>>,
}

impl Overlay {
    /// `title` is only for tools that list windows.
    pub fn new(title: &str, takes_keys: bool) -> Option<Self> {
        let inbox = Box::new(Inbox {
            events: RefCell::default(),
            cursor: Cell::new(unsafe { LoadCursorW(null_mut(), IDC_ARROW) }),
            takes_keys,
            half: Cell::new(None),
        });
        let title: Vec<u16> = title.encode_utf16().chain([0]).collect();
        let quiet = if takes_keys { 0 } else { WS_EX_NOACTIVATE };
        // Safety: the inbox outlives the window. It is dropped after it.
        let window = unsafe {
            let window = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | quiet,
                class()?,
                title.as_ptr(),
                WS_POPUP,
                0,
                0,
                1,
                1,
                null_mut(),
                null_mut(),
                GetModuleHandleW(null()),
                null(),
            );
            if window.is_null() {
                return None;
            }
            SetWindowLongPtrW(window, GWLP_USERDATA, &raw const *inbox as isize);
            SetWindowDisplayAffinity(window, WDA_EXCLUDEFROMCAPTURE);
            window
        };
        let ctx = Context::default();
        theme::apply_desktop_style(&ctx);
        ctx.set_theme(Theme::Dark);
        Some(Self {
            window,
            inbox,
            ctx,
            painter: Painter::default(),
            surface: None,
            base: None,
            hole: Part::default(),
            shapes: Vec::new(),
            place: Rect::NOTHING,
            scale: 1.,
            look: None,
            visible: false,
            start: Instant::now(),
            due: None,
            pointer: None,
        })
    }

    pub fn window(&self) -> HWND {
        self.window
    }

    /// Something waits for the next frame.
    #[cfg(test)]
    pub fn waiting(&self) -> bool {
        !self.inbox.events.borrow().is_empty()
    }

    /// Whether the screens changed since the last question.
    pub fn screens_changed(&self) -> bool {
        let mut events = self.inbox.events.borrow_mut();
        let before = events.len();
        events.retain(|event| !matches!(event, Raw::Screens));
        events.len() != before
    }

    pub fn set_base(&mut self, picture: Base) {
        self.base = Some(picture);
        self.surface = None;
    }

    /// Puts it away and gives the picture back. A large surface is not kept.
    pub fn close(&mut self) -> Option<Base> {
        self.hide();
        self.surface = None;
        self.shapes.clear();
        self.base.take()
    }

    pub fn hide(&mut self) {
        if std::mem::take(&mut self.visible) {
            unsafe { ShowWindow(self.window, SW_HIDE) };
        }
        self.inbox.events.borrow_mut().clear();
        self.pointer = None;
        self.due = None;
    }

    pub fn show(&mut self) {
        if cfg!(test) {
            return;
        }
        // Show Desktop hides it without a word.
        let gone = self.visible && unsafe { IsWindowVisible(self.window) } == 0;
        if self.visible && !gone {
            return;
        }
        self.visible = true;
        unsafe {
            let command = if self.inbox.takes_keys {
                SW_SHOW
            } else {
                SW_SHOWNOACTIVATE
            };
            ShowWindow(self.window, command);
            let keep = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
            SetWindowPos(self.window, HWND_TOPMOST, 0, 0, 0, 0, keep);
        }
    }

    /// Draws when something changed. Returns when it wants to draw again.
    pub fn frame(&mut self, view: &View<'_>, add: &mut dyn FnMut(&mut Ui)) -> Option<Instant> {
        let now = Instant::now();
        let events = self.inbox.events.take();
        let sized = self.surface.is_none()
            || self.place.size() != view.place.size()
            || self.scale != view.scale;
        let due = self.due.is_some_and(|due| due <= now);
        let looks = self.look != Some(view.look);
        if !(view.changed || sized || due || looks || !events.is_empty()) {
            if self.place != view.place {
                self.place = view.place;
                self.hand_over(Part::default());
            }
            return self.due;
        }
        self.place = view.place;
        self.scale = view.scale;
        if looks {
            self.look = Some(view.look);
            theme::set_reduced_motion(&self.ctx, view.look.still);
        }
        let size = view.place.size() / view.scale;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            time: Some(now.duration_since(self.start).as_secs_f64()),
            focused: self.inbox.takes_keys,
            events: self.translate(events),
            viewports: std::iter::once((
                ViewportId::ROOT,
                ViewportInfo {
                    native_pixels_per_point: Some(view.scale),
                    ..ViewportInfo::default()
                },
            ))
            .collect(),
            ..RawInput::default()
        };
        let output = self.ctx.run(input, |ctx| {
            CentralPanel::default()
                .frame(Frame::NONE)
                .show(ctx, |ui| add(ui));
        });
        let again = output
            .viewport_output
            .get(&ViewportId::ROOT)
            .map_or(Duration::MAX, |output| output.repaint_delay);
        self.due = now
            .checked_add(again.max(FRAME))
            .filter(|_| again < Duration::from_secs(3_600));
        self.point(output.platform_output.cursor_icon);
        let shapes = self.ctx.tessellate(output.shapes, output.pixels_per_point);
        let hole = view.hole.and_then(Cell::get);
        self.paint(shapes, &output.textures_delta, sized, hole);
        self.due
    }

    fn translate(&mut self, events: Vec<Raw>) -> Vec<Event> {
        let scale = self.scale;
        let modifiers = modifiers();
        let mut translated = Vec::with_capacity(events.len());
        for event in events {
            translated.push(match event {
                Raw::Moved(at) => {
                    self.pointer = Some(at);
                    Event::PointerMoved((at.to_vec2() / scale).to_pos2())
                }
                Raw::Button(at, pressed) => Event::PointerButton {
                    pos: (at.to_vec2() / scale).to_pos2(),
                    button: PointerButton::Primary,
                    pressed,
                    modifiers,
                },
                Raw::Left => {
                    self.pointer = None;
                    Event::PointerGone
                }
                Raw::Wheel(lines) => Event::MouseWheel {
                    unit: MouseWheelUnit::Line,
                    delta: vec2(0., lines),
                    modifiers,
                },
                Raw::Key(key, pressed, repeat) => Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat,
                    modifiers,
                },
                Raw::Text(text) => Event::Text(text),
                Raw::Screens => continue,
            });
        }
        translated
    }

    fn point(&self, icon: CursorIcon) {
        let name = match icon {
            CursorIcon::PointingHand => IDC_HAND,
            CursorIcon::Grab | CursorIcon::Grabbing | CursorIcon::Move => IDC_SIZEALL,
            CursorIcon::Text => IDC_IBEAM,
            CursorIcon::Crosshair => IDC_CROSS,
            _ => IDC_ARROW,
        };
        // The next move of the pointer shows it.
        self.inbox
            .cursor
            .set(unsafe { LoadCursorW(null_mut(), name) });
    }

    fn paint(
        &mut self,
        shapes: Vec<ClippedPrimitive>,
        textures: &TexturesDelta,
        sized: bool,
        hole: Option<Rect>,
    ) {
        // New letters only add to the font texture. Anything else can change
        // what an unchanged shape looks like.
        let pictures = textures
            .set
            .iter()
            .any(|(id, delta)| *id != TextureId::default() || delta.pos.is_none());
        self.painter.load(textures);
        let (width, height) = pixels(self.place.size(), 1.);
        if sized {
            self.surface = Surface::new(width, height);
        }
        let Some(surface) = &mut self.surface else {
            return;
        };
        let mut canvas = surface.canvas();
        let whole = canvas.whole();
        let hole = hole.map_or(whole, |hole| Part::of(hole, self.scale).intersect(whole));
        let mut part = if sized || pictures {
            whole
        } else {
            difference(&self.shapes, &shapes, self.scale).intersect(whole)
        };
        if self.base.is_some() && self.hole != hole {
            part = part.union(self.hole).union(hole).intersect(whole);
        }
        self.hole = hole;
        if !part.is_empty() {
            match self
                .base
                .as_ref()
                .filter(|base| base.clear.len() == width * height)
            {
                Some(base) => {
                    let round = if hole == whole {
                        0.
                    } else {
                        PART_ROUND * self.scale
                    };
                    canvas.copy_around(base, part, hole, round);
                }
                None => canvas.clear(part),
            }
            self.painter.paint(&mut canvas, &shapes, self.scale, part);
        }
        self.painter.unload(textures);
        self.shapes = shapes;
        self.hand_over(part);
    }

    /// Gives Windows the pixels that changed, and the place.
    fn hand_over(&self, part: Part) {
        let Some(surface) = &self.surface else {
            return;
        };
        let at = POINT {
            x: self.place.left().round() as i32,
            y: self.place.top().round() as i32,
        };
        unsafe {
            if part.is_empty() {
                let keep = SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER;
                SetWindowPos(self.window, null_mut(), at.x, at.y, 0, 0, keep);
                return;
            }
            GdiFlush();
            let size = SIZE {
                cx: surface.width as i32,
                cy: surface.height as i32,
            };
            let from = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let dirty = RECT {
                left: part.left as i32,
                top: part.top as i32,
                right: part.right as i32,
                bottom: part.bottom as i32,
            };
            let update = UPDATELAYEREDWINDOWINFO {
                cbSize: size_of::<UPDATELAYEREDWINDOWINFO>() as u32,
                hdcDst: null_mut(),
                pptDst: &at,
                psize: &size,
                hdcSrc: surface.device,
                pptSrc: &from,
                crKey: 0,
                pblend: &blend,
                dwFlags: ULW_ALPHA,
                prcDirty: &dirty,
            };
            UpdateLayeredWindowIndirect(self.window, &update);
        }
    }

    /// The pixels as they are on the screen now.
    #[cfg(test)]
    pub fn read(&mut self) -> Option<(usize, Vec<u32>)> {
        let surface = self.surface.as_mut()?;
        let width = surface.width;
        Some((width, surface.canvas().pixels.to_vec()))
    }
}

impl Drop for Overlay {
    fn drop(&mut self) {
        unsafe {
            SetWindowLongPtrW(self.window, GWLP_USERDATA, 0);
            DestroyWindow(self.window);
        }
    }
}

fn modifiers() -> Modifiers {
    let down = |key: VIRTUAL_KEY| unsafe { GetKeyState(i32::from(key)) < 0 };
    let ctrl = down(VK_CONTROL);
    Modifiers {
        alt: down(VK_MENU),
        ctrl,
        shift: down(VK_SHIFT),
        mac_cmd: false,
        command: ctrl,
    }
}

impl Canvas<'_> {
    /// The clear picture in the hole and the shaded one around it.
    fn copy_around(&mut self, base: &Base, part: Part, hole: Part, round: f32) {
        self.copy(&base.shaded, part);
        for y in part.top.max(hole.top)..part.bottom.min(hole.bottom) {
            // The corners are round. The dashed line covers the steps.
            let near = (y - hole.top).min(hole.bottom - 1 - y) as f32 + 0.5;
            let up = (round - near).max(0.);
            let inset = round - (round * round - up * up).max(0.).sqrt();
            let inset = inset.round() as usize;
            let row = Part {
                left: hole.left + inset,
                top: y,
                right: hole.right.saturating_sub(inset),
                bottom: y + 1,
            };
            let row = row.intersect(part);
            if !row.is_empty() {
                self.copy(&base.clear, row);
            }
        }
    }
}

/// The memory that Togle paints and Windows reads.
struct Surface {
    device: HDC,
    bitmap: HBITMAP,
    before: HGDIOBJ,
    memory: *mut u32,
    width: usize,
    height: usize,
}

impl Surface {
    fn new(width: usize, height: usize) -> Option<Self> {
        let header = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: i32::try_from(width).ok()?,
                // From the top down.
                biHeight: -i32::try_from(height).ok()?,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        unsafe {
            let device = CreateCompatibleDC(null_mut());
            let mut memory = null_mut();
            let bitmap =
                CreateDIBSection(device, &header, DIB_RGB_COLORS, &mut memory, null_mut(), 0);
            if bitmap.is_null() || memory.is_null() {
                DeleteDC(device);
                return None;
            }
            Some(Self {
                device,
                bitmap,
                before: SelectObject(device, bitmap),
                memory: memory.cast(),
                width,
                height,
            })
        }
    }

    fn canvas(&mut self) -> Canvas<'_> {
        // Safety: the bitmap has four bytes for each pixel and lives as long
        // as this. Nothing else writes to it.
        let pixels =
            unsafe { std::slice::from_raw_parts_mut(self.memory, self.width * self.height) };
        Canvas {
            width: self.width,
            height: self.height,
            pixels,
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.device, self.before);
            DeleteObject(self.bitmap);
            DeleteDC(self.device);
        }
    }
}

fn class() -> Option<*const u16> {
    static CLASS: OnceLock<bool> = OnceLock::new();
    let name = w!("TogleVoice");
    let made = *CLASS.get_or_init(|| {
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(procedure),
            hInstance: unsafe { GetModuleHandleW(null()) },
            lpszClassName: name,
            ..Default::default()
        };
        unsafe { RegisterClassExW(&class) != 0 }
    });
    made.then_some(name)
}

unsafe extern "system" fn procedure(
    window: HWND,
    message: u32,
    wide: WPARAM,
    long: LPARAM,
) -> LRESULT {
    // Safety: the pointer is set right after the window was made and removed
    // before the inbox goes away, on this same thread.
    let inbox = unsafe { (GetWindowLongPtrW(window, GWLP_USERDATA) as *const Inbox).as_ref() };
    let Some(inbox) = inbox else {
        return unsafe { DefWindowProcW(window, message, wide, long) };
    };
    let tell = |event| inbox.events.borrow_mut().push(event);
    let at = || pos2(f32::from(long as i16), f32::from((long >> 16) as i16));
    match message {
        WM_MOUSEMOVE => {
            let mut leave = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: window,
                dwHoverTime: 0,
            };
            unsafe { TrackMouseEvent(&mut leave) };
            tell(Raw::Moved(at()));
        }
        WM_LBUTTONDOWN => {
            // A drag goes on where the bar is clear, and beside it.
            unsafe { SetCapture(window) };
            tell(Raw::Moved(at()));
            tell(Raw::Button(at(), true));
        }
        WM_LBUTTONUP => {
            tell(Raw::Button(at(), false));
            unsafe { ReleaseCapture() };
        }
        WM_MOUSELEAVE => tell(Raw::Left),
        WM_MOUSEWHEEL => tell(Raw::Wheel(f32::from((wide >> 16) as i16) / 120.)),
        WM_MOUSEACTIVATE if !inbox.takes_keys => return MA_NOACTIVATE as LRESULT,
        WM_SETCURSOR => {
            unsafe { SetCursor(inbox.cursor.get()) };
            return 1;
        }
        WM_DISPLAYCHANGE | WM_DPICHANGED | WM_SETTINGCHANGE => tell(Raw::Screens),
        WM_KEYDOWN | WM_KEYUP if inbox.takes_keys => {
            if let Some(key) = named(wide as u16) {
                let repeat = long >> 30 & 1 == 1;
                tell(Raw::Key(key, message == WM_KEYDOWN, repeat));
            }
        }
        WM_CHAR if inbox.takes_keys => {
            let unit = wide as u16;
            let units = match inbox.half.take() {
                Some(half) => vec![half, unit],
                None if (0xd800..0xdc00).contains(&unit) => {
                    inbox.half.set(Some(unit));
                    return 0;
                }
                None => vec![unit],
            };
            let text = String::from_utf16_lossy(&units);
            if !text.chars().any(char::is_control) {
                tell(Raw::Text(text));
            }
        }
        // Only Togle puts it away.
        WM_CLOSE => {}
        _ => return unsafe { DefWindowProcW(window, message, wide, long) },
    }
    0
}

/// The keys that do something in these windows. The rest arrives as text.
fn named(key: VIRTUAL_KEY) -> Option<Key> {
    Some(match key {
        VK_RETURN => Key::Enter,
        VK_ESCAPE => Key::Escape,
        VK_BACK => Key::Backspace,
        VK_DELETE => Key::Delete,
        VK_LEFT => Key::ArrowLeft,
        VK_RIGHT => Key::ArrowRight,
        VK_UP => Key::ArrowUp,
        VK_DOWN => Key::ArrowDown,
        VK_HOME => Key::Home,
        VK_END => Key::End,
        VK_TAB => Key::Tab,
        VK_F8 => Key::F8,
        VK_A => Key::A,
        VK_Z => Key::Z,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Color32, Sense};

    // These windows are made and painted, and never shown.

    fn view(changed: bool) -> View<'static> {
        View {
            place: Rect::from_min_size(pos2(-4_000., -4_000.), vec2(300., 150.)),
            scale: 1.5,
            look: Look { still: true },
            changed,
            hole: None,
        }
    }

    #[test]
    fn it_paints_what_changed_and_answers_a_press() {
        let mut overlay = Overlay::new("Togle test", false).unwrap();
        let mut color = Color32::RED;
        let mut pressed = 0;
        let mut frames = 0;
        let mut draw = |overlay: &mut Overlay, color: Color32, changed: bool| {
            overlay.frame(&view(changed), &mut |ui| {
                frames += 1;
                let place = Rect::from_min_size(pos2(20., 20.), vec2(100., 40.));
                ui.painter().rect_filled(place, 0, color);
                if ui
                    .interact(place, ui.id().with("press"), Sense::click())
                    .clicked()
                {
                    pressed += 1;
                }
            })
        };
        while draw(&mut overlay, color, false).is_some() {
            std::thread::sleep(FRAME);
        }
        let (width, pixels) = overlay.read().unwrap();
        assert_eq!((width, pixels.len()), (300, 300 * 150));
        assert_eq!(pixels[40 * 300 + 40], 0xffff_0000);
        assert_eq!(pixels[0], 0);
        color = Color32::BLUE;
        draw(&mut overlay, color, true);
        assert_eq!(overlay.read().unwrap().1[40 * 300 + 40], 0xff00_00ff);
        // Windows tells about a press in pixels: 60 on the screen is 40 here.
        let at = (60_isize) << 16 | 60;
        unsafe {
            SendMessageW(overlay.window(), WM_LBUTTONDOWN, 0, at);
            SendMessageW(overlay.window(), WM_LBUTTONUP, 0, at);
            assert_eq!(
                SendMessageW(overlay.window(), WM_MOUSEACTIVATE, 0, 0),
                MA_NOACTIVATE as isize
            );
        }
        assert!(overlay.waiting());
        draw(&mut overlay, color, false);
        while draw(&mut overlay, color, false).is_some() {
            std::thread::sleep(FRAME);
        }
        assert_eq!(pressed, 1);
        assert!(frames >= 3);
        assert_eq!(unsafe { IsWindowVisible(overlay.window()) }, 0);
    }

    #[test]
    fn a_picture_lies_under_the_drawing_and_captures_leave_the_window_out() {
        let mut overlay = Overlay::new("Togle test", true).unwrap();
        overlay.set_base(Base {
            clear: vec![0xff00_ff00; 300 * 150],
            shaded: vec![0xff00_8800; 300 * 150],
        });
        overlay.frame(&view(true), &mut |ui| {
            let place = Rect::from_min_size(pos2(0., 0.), vec2(10., 10.));
            ui.painter().rect_filled(place, 0, Color32::WHITE);
        });
        let (_, pixels) = overlay.read().unwrap();
        assert_eq!((pixels[0], pixels[100]), (0xffff_ffff, 0xff00_ff00));
        // A part is chosen: 30 to 90 pixels across, 15 to 60 down.
        let hole = Cell::new(Some(Rect::from_min_max(pos2(20., 10.), pos2(60., 40.))));
        let chosen = View {
            hole: Some(&hole),
            ..view(true)
        };
        overlay.frame(&chosen, &mut |_| {});
        let (_, pixels) = overlay.read().unwrap();
        let at = |x: usize, y: usize| pixels[y * 300 + x] == 0xff00_ff00;
        assert!(at(60, 40) && at(30, 40) && at(89, 40) && at(60, 15) && at(60, 59));
        assert!(!at(29, 40) && !at(90, 40) && !at(60, 14) && !at(60, 60) && !at(0, 0));
        // The corner is round.
        assert!(!at(30, 15) && !at(89, 59));
        let mut affinity = 0;
        unsafe {
            GetWindowDisplayAffinity(overlay.window(), &mut affinity);
            // Half of a character waits for the other one.
            for unit in "a😀".encode_utf16() {
                SendMessageW(overlay.window(), WM_CHAR, unit.into(), 0);
            }
            SendMessageW(overlay.window(), WM_CHAR, 13, 0);
        }
        assert_eq!(affinity, WDA_EXCLUDEFROMCAPTURE);
        let events = overlay.inbox.events.take();
        let typed: Vec<_> = events
            .iter()
            .filter_map(|event| match event {
                Raw::Text(text) => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(typed, ["a", "😀"]);
    }
}
