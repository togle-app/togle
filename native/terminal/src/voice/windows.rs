//! The voice thread on Windows: the keys that work from every app, the bar
//! above them, and the loop that wakes for both.
mod clipboard;
mod desk;
mod overlay;
mod show;

use super::host::{self, Host};
use super::service::{
    Ask, BarFrame, Board, Desktop, Drawn, Look, Screen, Service, ShowTurn, Start, Wake, keep_up,
};
use super::typist::Typist;
use crate::tray::WorkspaceWindow;
use egui::{Id, Pos2, Rect, TextureHandle, TextureOptions, Vec2, pos2, vec2};
use overlay::{Overlay, View};
use show::Show;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};
use togle_native_terminal::ui::{
    keys::{Hotkey, Keys},
    voice_bar::{BarView, Wave, voice_bar},
};
use windows_sys::Win32::Foundation::{LPARAM, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW,
};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForMonitor, MDT_EFFECTIVE_DPI,
    SetThreadDpiAwarenessContext,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// Wakes the voice thread for what is in its channel.
const LOOK: u32 = WM_APP + 41;
const ESCAPE: i32 = 9;

/// Reaches the voice thread from anywhere.
#[derive(Clone)]
pub struct Bell {
    orders: Sender<Wake>,
    thread: Arc<AtomicU32>,
}

impl Bell {
    /// Tells a test what the window asked for.
    #[cfg(test)]
    pub fn pretend() -> (Self, Receiver<Wake>) {
        let (orders, asks) = mpsc::channel();
        let thread = Arc::default();
        (Self { orders, thread }, asks)
    }

    pub fn ring(&self, wake: Wake) {
        let _ = self.orders.send(wake);
        let thread = self.thread.load(Ordering::Acquire);
        if thread != 0 {
            unsafe { PostThreadMessageW(thread, LOOK, 0, 0) };
        }
    }

    pub fn ask(&self, ask: Ask) {
        self.ring(Wake::Ask(ask));
    }
}

pub struct Settings {
    pub endpoint: PathBuf,
    pub folder: PathBuf,
    pub dev: bool,
    pub main: WorkspaceWindow,
}

pub fn start(settings: Settings, board: Arc<Board>) -> std::io::Result<Bell> {
    let (send, orders) = mpsc::channel();
    let bell = Bell {
        orders: send,
        thread: Arc::default(),
    };
    let own = bell.clone();
    std::thread::Builder::new()
        .name("togle-voice".into())
        .spawn(move || {
            let work = |first| run(&settings, &board, &own, &orders, first);
            keep_up(&board, &orders, work, || rest(&orders));
            // Another program can get the number of this thread.
            own.thread.store(0, Ordering::Release);
        })?;
    Ok(bell)
}

/// Waits for the next thing after a failure. The keys of this thread still
/// work, so that one of them can start the voice again. Only Esc goes back to
/// the other apps.
fn rest(orders: &Receiver<Wake>) -> Option<Wake> {
    unsafe { UnregisterHotKey(null_mut(), ESCAPE) };
    let mut message = MSG::default();
    loop {
        if let Ok(wake) = orders.try_recv() {
            return Some(wake);
        }
        unsafe {
            MsgWaitForMultipleObjectsEx(0, null_mut(), u32::MAX, QS_ALLINPUT, MWMO_INPUTAVAILABLE)
        };
        while unsafe { PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE) } != 0 {
            match message.message {
                WM_QUIT => return None,
                WM_HOTKEY if message.hwnd.is_null() => {
                    if let Some(what) = hotkey(&message) {
                        return Some(Wake::Key(what));
                    }
                }
                LOOK if message.hwnd.is_null() => {}
                _ => unsafe {
                    TranslateMessage(&message);
                    DispatchMessageW(&message);
                },
            }
        }
    }
}

/// Which of the three went down.
fn hotkey(message: &MSG) -> Option<Hotkey> {
    let id = message.wParam as i32;
    Hotkey::ALL.into_iter().find(|key| *key as i32 == id)
}

fn run(
    settings: &Settings,
    board: &Arc<Board>,
    bell: &Bell,
    orders: &Receiver<Wake>,
    first: Option<Wake>,
) {
    let mut message = MSG::default();
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        // The first look makes the queue that the others post to.
        PeekMessageW(&mut message, null_mut(), WM_USER, WM_USER, PM_NOREMOVE);
        bell.thread.store(GetCurrentThreadId(), Ordering::Release);
    }
    let (host, commands) = mpsc::channel();
    let mut link = Host::new(settings.endpoint.clone());
    let answers = bell.clone();
    let linked = std::thread::Builder::new()
        .name("togle-voice-host".into())
        .spawn(move || host::run(&mut link, &commands, &|said| answers.ring(Wake::Host(said))));
    if linked.is_err() {
        return;
    }
    let answers = bell.clone();
    let typist = Typist::new(
        Arc::new(|| Box::new(desk::Apps::new())),
        Arc::new(move |ticket, done| answers.ring(Wake::Typed(ticket, done))),
    );
    let start = Start {
        desktop: Computer {
            main: settings.main,
            bar: None,
            shown: None,
            picture: None,
            screens: std::cell::RefCell::default(),
            show: None,
            bell: bell.clone(),
            pictures: settings.folder.join("pictures"),
        },
        typist: Some(typist),
        host,
        board: board.clone(),
        holds: true,
        folder: settings.folder.clone(),
        dev: settings.dev,
    };
    let mut service = Service::new(start, Instant::now());
    if let Some(first) = first {
        service.wake(first, Instant::now());
    }
    service.tick(Instant::now());
    loop {
        let now = Instant::now();
        let wait = service.next(now).map_or(u32::MAX, |at| {
            let left = at.saturating_duration_since(now);
            u32::try_from(left.as_micros().div_ceil(1_000)).unwrap_or(u32::MAX)
        });
        unsafe {
            MsgWaitForMultipleObjectsEx(0, null_mut(), wait, QS_ALLINPUT, MWMO_INPUTAVAILABLE)
        };
        let now = Instant::now();
        while unsafe { PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE) } != 0 {
            match message.message {
                WM_QUIT => return,
                WM_HOTKEY if message.hwnd.is_null() => {
                    if message.wParam as i32 == ESCAPE {
                        service.escape(now);
                    } else if let Some(what) = hotkey(&message) {
                        service.press(what, now);
                    }
                }
                LOOK if message.hwnd.is_null() => {}
                _ => unsafe {
                    TranslateMessage(&message);
                    DispatchMessageW(&message);
                },
            }
        }
        while let Ok(wake) = orders.try_recv() {
            let quit = matches!(wake, Wake::Ask(Ask::Quit));
            service.wake(wake, now);
            if quit {
                service.desktop().bar(None);
                return;
            }
        }
        service.tick(now);
    }
}

struct Computer {
    main: WorkspaceWindow,
    bar: Option<Overlay>,
    /// What the bar showed last.
    shown: Option<(BarView, bool, Wave)>,
    picture: Option<(PathBuf, TextureHandle)>,
    /// Looked up once a second, and when Windows says that they changed.
    screens: std::cell::RefCell<Option<(Instant, Vec<Screen>)>>,
    /// Made with the first press of the Show key.
    show: Option<Show>,
    bell: Bell,
    /// Where the pictures of Show are kept.
    pictures: PathBuf,
}

impl Desktop for Computer {
    fn take(&mut self, what: Hotkey, keys: Option<&Keys>) -> bool {
        let id = what as i32;
        unsafe { UnregisterHotKey(null_mut(), id) };
        let Some(keys) = keys else {
            return true;
        };
        let Some(code) = keys.code() else {
            return false;
        };
        let modifiers = [
            (keys.ctrl, MOD_CONTROL),
            (keys.alt, MOD_ALT),
            (keys.shift, MOD_SHIFT),
            (keys.system, MOD_WIN),
        ];
        let modifiers = modifiers
            .into_iter()
            .filter(|(down, _)| *down)
            .fold(MOD_NOREPEAT, |all, (_, one)| all | one);
        unsafe { RegisterHotKey(null_mut(), id, modifiers, u32::from(code)) != 0 }
    }

    fn held(&self, keys: &Keys) -> bool {
        keys.code().is_some_and(desk::down)
    }

    fn escape(&mut self, on: bool) {
        unsafe {
            if on {
                RegisterHotKey(null_mut(), ESCAPE, MOD_NOREPEAT, u32::from(VK_ESCAPE));
            } else {
                UnregisterHotKey(null_mut(), ESCAPE);
            }
        }
    }

    fn pastes(&self) -> bool {
        let keys = desk::down(VK_CONTROL) && desk::down(VK_V)
            || desk::down(VK_SHIFT) && desk::down(VK_INSERT);
        keys && !desk::down(VK_MENU)
    }

    fn front_program(&self) -> Option<String> {
        desk::program(desk::front()?.1)
    }

    fn screens(&self) -> Vec<Screen> {
        let changed = self.bar.as_ref().is_some_and(Overlay::screens_changed);
        let mut known = self.screens.borrow_mut();
        match &*known {
            Some((at, screens)) if !changed && at.elapsed() < Duration::from_secs(1) => {
                screens.clone()
            }
            _ => {
                let found = screens();
                *known = Some((Instant::now(), found.clone()));
                found
            }
        }
    }

    fn pointer(&self) -> Pos2 {
        let mut at = POINT::default();
        unsafe { GetCursorPos(&mut at) };
        pos2(at.x as f32, at.y as f32)
    }

    fn bar(&mut self, frame: Option<BarFrame<'_>>) -> Drawn {
        let Some(frame) = frame else {
            if let Some(bar) = &mut self.bar {
                bar.hide();
            }
            self.shown = None;
            self.picture = None;
            return Drawn::default();
        };
        if self.bar.is_none() {
            self.bar = Overlay::new("Togle voice bar", false);
        }
        let Some(bar) = &mut self.bar else {
            return Drawn::default();
        };
        let mut view = frame.view.clone();
        if self.picture.as_ref().map(|(file, _)| file.as_path()) != frame.picture {
            self.picture = frame.picture.and_then(|file| {
                let texture = preview(&bar.ctx, file)?;
                Some((file.to_owned(), texture))
            });
        }
        view.picture = self
            .picture
            .as_ref()
            .map(|(_, texture)| (texture.id(), texture.size_vec2()));
        let changed = self.shown.as_ref().is_none_or(|(shown, open, wave)| {
            *shown != view || *open != frame.open || wave != frame.wave
        });
        let mut actions = Vec::new();
        let surface = View {
            place: frame.place,
            scale: frame.scale,
            look: frame.look,
            changed,
            hole: None,
        };
        let again = bar.frame(&surface, &mut |ui| {
            let action = voice_bar(ui, Id::new("voice-bar"), &view, frame.open, frame.wave);
            actions.extend(action);
        });
        bar.show();
        if changed {
            self.shown = Some((view, frame.open, frame.wave.clone()));
        }
        Drawn { actions, again }
    }

    fn raise(&mut self) {
        self.main.show(true);
    }

    fn shows(&self) -> bool {
        true
    }

    fn freeze(&mut self, look: Look, finish: &str) -> bool {
        if self.show.is_none() {
            self.show = Show::new();
        }
        let show = self.show.as_mut();
        show.is_some_and(|show| show.freeze(look, finish))
    }

    fn draw_show(&mut self) -> ShowTurn {
        let show = self.show.as_mut();
        show.map_or_else(ShowTurn::default, Show::draw)
    }

    fn leave_words(&mut self) -> bool {
        self.show.as_mut().is_some_and(Show::leave_words)
    }

    fn take_picture(&mut self, id: u64) {
        let shot = self.show.as_mut().and_then(Show::close);
        let (bell, folder) = (self.bell.clone(), self.pictures.clone());
        let save = move || {
            // Someone waits for this answer, whatever happens.
            let save = AssertUnwindSafe(|| shot?.save(&folder, chrono::Utc::now()).ok());
            bell.ring(Wake::Picture(id, catch_unwind(save).ok().flatten()));
        };
        let thread = std::thread::Builder::new().name("togle-show".into());
        if thread.spawn(save).is_err() {
            self.bell.ring(Wake::Picture(id, None));
        }
    }

    fn drop_picture(&mut self) {
        if let Some(show) = &mut self.show {
            show.close();
        }
    }
}

/// A small copy of the picture for the bar.
fn preview(ctx: &egui::Context, file: &Path) -> Option<TextureHandle> {
    let picture = image::open(file).ok()?;
    let most = 704;
    let picture = if picture.width().max(picture.height()) > most {
        picture.thumbnail(most, most)
    } else {
        picture
    };
    let picture = picture.into_rgb8();
    let size = [picture.width() as usize, picture.height() as usize];
    let picture = egui::ColorImage::from_rgb(size, picture.as_raw());
    Some(ctx.load_texture("picture", picture, TextureOptions::LINEAR))
}

fn screens() -> Vec<Screen> {
    unsafe extern "system" fn found(monitor: HMONITOR, _: HDC, _: *mut RECT, list: LPARAM) -> i32 {
        // Safety: `list` is the vector of the call below, which waits.
        let list = unsafe { &mut *(list as *mut Vec<Screen>) };
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        let (mut across, mut down) = (96, 96);
        let known = unsafe {
            GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut across, &mut down);
            GetMonitorInfoW(monitor, (&raw mut info).cast::<MONITORINFO>()) != 0
        };
        if known {
            let area = info.monitorInfo.rcWork;
            let end = info.szDevice.iter().position(|unit| *unit == 0);
            let name = &info.szDevice[..end.unwrap_or(info.szDevice.len())];
            list.push(Screen {
                id: String::from_utf16_lossy(name),
                free: rect(area),
                scale: across as f32 / 96.,
            });
        }
        1
    }
    let mut list: Vec<Screen> = Vec::new();
    unsafe {
        EnumDisplayMonitors(
            null_mut(),
            std::ptr::null(),
            Some(found),
            &raw mut list as LPARAM,
        )
    };
    list
}

fn rect(area: RECT) -> Rect {
    let size: Vec2 = vec2(
        (area.right - area.left) as f32,
        (area.bottom - area.top) as f32,
    );
    Rect::from_min_size(pos2(area.left as f32, area.top as f32), size)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_computers_screens_have_a_name_and_free_room() {
        let screens = screens();
        for screen in &screens {
            assert!(!screen.id.is_empty());
            assert!(screen.scale >= 1. && screen.free.area() > 0.);
        }
        // A build server may have none.
        assert!(screens.len() < 32);
    }
}
