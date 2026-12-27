use crate::voice::{Dictating, Order, Remote};
use eframe::egui;
use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawWindowHandle,
    Win32WindowHandle, WindowHandle,
};
use std::{
    io::Write,
    num::NonZeroIsize,
    os::windows::ffi::OsStrExt,
    ptr::{null, null_mut},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering},
    },
};
use togle_native_terminal::ui::{
    Answer, Answers, Density, Dialog,
    page::{ButtonStyle, Words},
};
use windows_sys::{
    Win32::{
        Foundation::{HWND, POINT},
        UI::{Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*},
    },
    w,
};

const TRAY_EVENT: u32 = WM_APP + 31;
const NOTIFY: u32 = WM_APP + 32;
const MICROPHONE: u32 = WM_APP + 33;
type Orders = Option<Remote>;
const OPEN: u8 = 1;
const REVIEW: u8 = 2;
const QUICK: u8 = 4;
const QUIT: u8 = 8;
const CHECK_ICON: usize = 1;
const QUICK_TASK: usize = 1;

#[derive(Clone, Copy)]
pub(crate) struct WorkspaceWindow {
    hwnd: usize,
    thread: u32,
    process: u32,
}

impl WorkspaceWindow {
    pub(crate) fn of(window: &impl HasWindowHandle) -> Option<Self> {
        let RawWindowHandle::Win32(raw) = window.window_handle().ok()?.as_raw() else {
            return None;
        };
        Self::new(raw.hwnd.get() as HWND)
    }

    fn new(hwnd: HWND) -> Option<Self> {
        let mut process = 0;
        // The handle comes from eframe or from a disposable Win32 test window.
        let thread = unsafe { GetWindowThreadProcessId(hwnd, &mut process) };
        (thread != 0 && process != 0).then_some(Self {
            hwnd: hwnd as usize,
            thread,
            process,
        })
    }

    fn handle(self) -> Option<HWND> {
        let hwnd = self.hwnd as HWND;
        let mut process = 0;
        // A stale HWND must not show or focus another application.
        let thread = unsafe { GetWindowThreadProcessId(hwnd, &mut process) };
        (thread == self.thread && process == self.process).then_some(hwnd)
    }

    pub(crate) fn show(self, focus: bool) -> bool {
        let Some(hwnd) = self.handle() else {
            return false;
        };
        // The Workspace and tray own different message loops. Queue the show
        // on the Workspace's thread so it can repaint after being hidden.
        unsafe {
            let command = if IsIconic(hwnd) != 0 {
                SW_RESTORE
            } else {
                SW_SHOWNA
            };
            let shown = ShowWindowAsync(hwnd, command) != 0;
            if shown && focus && !cfg!(test) {
                SetForegroundWindow(hwnd);
            }
            shown
        }
    }

    fn hidden(self) -> bool {
        self.handle()
            .is_some_and(|hwnd| unsafe { IsWindowVisible(hwnd) == 0 })
    }
}

/// A dialog of the system stands over it. A window that is gone has no handle.
impl HasWindowHandle for WorkspaceWindow {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let hwnd = self.handle().ok_or(HandleError::Unavailable)?;
        let hwnd = NonZeroIsize::new(hwnd as isize).ok_or(HandleError::Unavailable)?;
        let raw = RawWindowHandle::Win32(Win32WindowHandle::new(hwnd));
        // SAFETY: The window was there just now. Windows itself refuses a
        // handle whose window has gone since then.
        Ok(unsafe { WindowHandle::borrow_raw(raw) })
    }
}

impl HasDisplayHandle for WorkspaceWindow {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        Ok(DisplayHandle::windows())
    }
}

#[derive(Default)]
pub struct Events {
    pub review: bool,
    pub quick: bool,
    pub quit: bool,
}

#[derive(Default)]
pub struct QuitWarnings {
    pub capture: bool,
    pub drafts: bool,
    pub agents: bool,
    /// What Togle still saves, such as "your tasks".
    pub saving: Vec<&'static str>,
}

/// The note about changes that are not saved yet.
fn saving_note(areas: &[&str]) -> String {
    let areas = match areas.split_last() {
        Some((last, before)) if !before.is_empty() => {
            format!("{} and {last}", before.join(", "))
        }
        _ => areas.concat(),
    };
    format!("Togle is still saving changes to {areas}. If you quit now, you can lose them.")
}

/// What the window does after this frame's close request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Closing {
    Stay,
    /// Hidden in the tray or quitting. Draw nothing more.
    Leave,
    /// The person agreed to end the recording. Hide once it stopped.
    StopRecording,
}

#[derive(Default)]
pub struct WindowLifecycle {
    pub confirming: bool,
    /// The question came from the close button, which only hides the window.
    hiding: bool,
    quitting: bool,
}

impl WindowLifecycle {
    pub fn update(
        &mut self,
        ctx: &egui::Context,
        can_hide: bool,
        quit_from_tray: bool,
        warnings: QuitWarnings,
    ) -> Closing {
        use egui::ViewportCommand;

        if self.quitting {
            return Closing::Leave;
        }
        let already_confirming = self.confirming;
        let close = ctx.input(|input| input.viewport().close_requested());
        if close && can_hide && !quit_from_tray {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            // A hidden window must never keep listening.
            self.confirming = warnings.capture;
            self.hiding = warnings.capture;
            if !warnings.capture {
                ctx.send_viewport_cmd(ViewportCommand::Visible(false));
                return Closing::Leave;
            }
        } else if close || quit_from_tray {
            self.hiding = false;
            let saved = warnings.saving.is_empty();
            if !warnings.capture && !warnings.drafts && !warnings.agents && saved {
                self.quitting = true;
                if !close {
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
                return Closing::Leave;
            }
            self.confirming = true;
            if close {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            }
        }
        if self.confirming {
            let hiding = self.hiding;
            let density = Density::Desktop;
            let id = egui::Id::new("confirm-tray-quit");
            let dialog = Dialog::new(id, density).above_others().show(ctx, |ui| {
                let (title, leave, keep) = if hiding {
                    (
                        "Stop recording and close?",
                        "Stop and close",
                        "Keep recording",
                    )
                } else {
                    ("Quit Togle Dev?", "Quit Togle Dev", "Keep working")
                };
                Words::Title.show(ui, density, title);
                let saving = saving_note(&warnings.saving);
                let notes = [
                    (
                        hiding,
                        "This meeting is still recording. Closing the window stops it.",
                    ),
                    (
                        !hiding && warnings.capture,
                        "A meeting is being recorded. Quitting stops it.",
                    ),
                    (
                        !hiding && warnings.drafts,
                        "You have unsaved text or work in progress in this window.",
                    ),
                    (!hiding && !warnings.saving.is_empty(), saving.as_str()),
                    (
                        !hiding && warnings.agents,
                        "Active agent sessions keep running in the background.",
                    ),
                ];
                for (_, note) in notes.into_iter().filter(|(applies, _)| *applies) {
                    Words::Note.show(ui, density, note);
                }
                let answers = Answers::new(leave, ButtonStyle::Danger).cancel(keep);
                answers.guard(!already_confirming).show(ui, density)
            });
            let keep = dialog.inner == Some(Answer::Cancel);
            let leave = dialog.inner == Some(Answer::Confirm);
            if leave && hiding {
                self.confirming = false;
                return Closing::StopRecording;
            }
            if leave {
                self.quitting = true;
                ctx.send_viewport_cmd(ViewportCommand::Close);
                return Closing::Leave;
            }
            if keep || dialog.should_close() {
                self.confirming = false;
            }
        }
        Closing::Stay
    }
}

pub struct Tray {
    window: Arc<AtomicUsize>,
    ready: Arc<AtomicBool>,
    actions: Arc<AtomicU8>,
    last_unread: usize,
    /// What the next alert is about, when it may say so.
    about: Arc<Mutex<Option<String>>>,
    recording: bool,
}

/// The words of an alert: how many wait and, if someone chose so, the title of
/// the first one.
fn alert_words(waiting: usize, about: Option<&str>) -> String {
    const LONGEST: usize = 90;
    let Some(title) = about.map(str::trim).filter(|title| !title.is_empty()) else {
        let words = match waiting {
            1 => "An agent needs your attention.",
            _ => "Agents need your attention.",
        };
        return words.to_owned();
    };
    let mut short: String = title.chars().take(LONGEST).collect();
    if short.len() < title.len() {
        short.push('…');
    }
    match waiting {
        1 => format!("“{short}” needs your attention."),
        more => format!("“{short}” and {} more need your attention.", more - 1),
    }
}

impl Tray {
    /// Without voice typing the tray takes the Quick Task keys itself.
    pub fn new(ctx: egui::Context, frame: &eframe::Frame, voice: Orders) -> Option<Self> {
        let hotkey = voice.is_none();
        Self::start(ctx, WorkspaceWindow::of(frame)?, voice, hotkey)
    }

    fn start(
        ctx: egui::Context,
        workspace: WorkspaceWindow,
        voice: Orders,
        hotkey: bool,
    ) -> Option<Self> {
        let window = Arc::new(AtomicUsize::new(0));
        let ready = Arc::new(AtomicBool::new(false));
        let actions = Arc::new(AtomicU8::new(0));
        let target = window.clone();
        let events = actions.clone();
        let icon_ready = ready.clone();
        let about = Arc::new(Mutex::new(None));
        let told = about.clone();
        std::thread::Builder::new()
            .name("togle-windows-tray".into())
            .spawn(move || {
                run(
                    target,
                    events,
                    icon_ready,
                    workspace,
                    ctx,
                    (voice, hotkey),
                    &told,
                );
            })
            .ok()?;
        Some(Self {
            window,
            ready,
            actions,
            last_unread: 0,
            about,
            recording: false,
        })
    }

    /// The icon's tip says when this computer's microphone is on.
    pub fn recording(&mut self, on: bool) {
        if self.recording == on || !self.can_hide() {
            return;
        }
        let window = self.window.load(Ordering::Acquire) as HWND;
        if unsafe { PostMessageW(window, MICROPHONE, usize::from(on), 0) } != 0 {
            self.recording = on;
        }
    }

    pub fn can_hide(&self) -> bool {
        self.ready.load(Ordering::Acquire)
    }

    /// `about` is the title of what waits first. Without it an alert only says
    /// how many wait.
    pub fn poll(&mut self, ctx: &egui::Context, unread: usize, about: Option<String>) -> Events {
        if unread > self.last_unread {
            *self.about.lock().unwrap_or_else(PoisonError::into_inner) = about;
            let window = self.window.load(Ordering::Acquire) as HWND;
            if self.can_hide() && unsafe { PostMessageW(window, NOTIFY, unread, 0) } != 0 {
                self.last_unread = unread;
            }
        } else {
            self.last_unread = unread;
        }
        let actions = self.actions.swap(0, Ordering::AcqRel);
        if actions & (OPEN | REVIEW | QUICK | QUIT) != 0 {
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
        Events {
            review: actions & REVIEW != 0,
            quick: actions & QUICK != 0,
            quit: actions & QUIT != 0,
        }
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        self.ready.store(false, Ordering::Release);
        let window = self.window.swap(usize::MAX, Ordering::AcqRel);
        if window != 0 && window != usize::MAX {
            unsafe {
                PostMessageW(window as HWND, WM_CANCELMODE, 0, 0);
                PostMessageW(window as HWND, WM_CLOSE, 0, 0);
            }
        }
    }
}

fn run(
    target: Arc<AtomicUsize>,
    events: Arc<AtomicU8>,
    ready: Arc<AtomicBool>,
    workspace: WorkspaceWindow,
    ctx: egui::Context,
    (voice, hotkey): (Orders, bool),
    about: &Mutex<Option<String>>,
) {
    // The invisible window and its message loop live on the same OS thread.
    unsafe {
        let window = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            w!("STATIC"),
            w!("Togle Native Dev Tray"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            null_mut(),
            null(),
        );
        if window.is_null() {
            return;
        }
        if target
            .compare_exchange(0, window as usize, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            DestroyWindow(window);
            return;
        }
        let custom = icon();
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: window,
            uID: 1,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
            uCallbackMessage: TRAY_EVENT,
            hIcon: if custom.is_null() {
                LoadIconW(null_mut(), IDI_APPLICATION)
            } else {
                custom
            },
            ..Default::default()
        };
        let mut microphone = false;
        fill(&mut data.szTip, &tip(false, None));
        let mut has_tray = Shell_NotifyIconW(NIM_ADD, &data) != 0;
        // If Explorer restarts, restore a hidden Workspace when the icon cannot be re-added.
        let timer = SetTimer(window, CHECK_ICON, 5_000, None);
        ready.store(has_tray && timer != 0, Ordering::Release);
        ctx.request_repaint();
        let has_hotkey = hotkey
            && RegisterHotKey(
                window,
                QUICK_TASK as i32,
                MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT,
                u32::from(VK_F10),
            ) != 0;
        let mut event = MSG::default();
        while GetMessageW(&mut event, null_mut(), 0, 0) > 0 {
            let action = match event.message {
                WM_CLOSE => break,
                WM_HOTKEY if event.wParam == QUICK_TASK => QUICK,
                TRAY_EVENT if event.lParam as u32 == NIN_BALLOONUSERCLICK => REVIEW,
                TRAY_EVENT if matches!(event.lParam as u32, WM_LBUTTONUP | WM_LBUTTONDBLCLK) => {
                    OPEN
                }
                TRAY_EVENT if matches!(event.lParam as u32, WM_RBUTTONUP | WM_CONTEXTMENU) => {
                    let look = voice.as_ref().and_then(Remote::look);
                    match menu(window, &lines(look.as_ref())) {
                        Some(Press::Window(action)) => action,
                        Some(Press::Voice(order)) => {
                            if let Some(voice) = &voice {
                                voice.ask(order);
                            }
                            0
                        }
                        None => 0,
                    }
                }
                // The tip shows after the pointer rested here for a moment.
                TRAY_EVENT if event.lParam as u32 == WM_MOUSEMOVE => {
                    let look = voice.as_ref().and_then(Remote::look);
                    let before = data.szTip;
                    fill(&mut data.szTip, &tip(microphone, look.as_ref()));
                    if has_tray && data.szTip != before {
                        Shell_NotifyIconW(NIM_MODIFY, &data);
                    }
                    0
                }
                WM_TIMER if event.wParam == CHECK_ICON => {
                    if !has_tray || workspace.hidden() {
                        has_tray = Shell_NotifyIconW(NIM_MODIFY, &data) != 0
                            || Shell_NotifyIconW(NIM_ADD, &data) != 0;
                        ready.store(has_tray, Ordering::Release);
                        ctx.request_repaint();
                        if !has_tray && workspace.hidden() {
                            workspace.show(false);
                        }
                    }
                    0
                }
                MICROPHONE => {
                    microphone = event.wParam != 0;
                    let look = voice.as_ref().and_then(Remote::look);
                    fill(&mut data.szTip, &tip(microphone, look.as_ref()));
                    if has_tray {
                        Shell_NotifyIconW(NIM_MODIFY, &data);
                    }
                    0
                }
                NOTIFY if has_tray => {
                    let mut notification = data;
                    notification.uFlags = NIF_INFO;
                    notification.dwInfoFlags = NIIF_INFO | NIIF_RESPECT_QUIET_TIME;
                    fill(&mut notification.szInfoTitle, "Ask Geni");
                    let title = about.lock().unwrap_or_else(PoisonError::into_inner).take();
                    let words = alert_words(event.wParam, title.as_deref());
                    fill(&mut notification.szInfo, &words);
                    Shell_NotifyIconW(NIM_MODIFY, &notification);
                    0
                }
                _ => {
                    TranslateMessage(&event);
                    DispatchMessageW(&event);
                    0
                }
            };
            if action != 0 && target.load(Ordering::Acquire) != usize::MAX {
                events.fetch_or(action, Ordering::AcqRel);
                // The task box has its own window, over any app.
                if action != QUICK {
                    workspace.show(true);
                }
                ctx.request_repaint();
            }
        }
        ready.store(false, Ordering::Release);
        if timer != 0 {
            KillTimer(window, CHECK_ICON);
        }
        if has_hotkey {
            UnregisterHotKey(window, QUICK_TASK as i32);
        }
        if has_tray {
            Shell_NotifyIconW(NIM_DELETE, &data);
        }
        if !custom.is_null() {
            DestroyIcon(custom);
        }
        DestroyWindow(window);
        target.store(0, Ordering::Release);
    }
}

fn tip(recording: bool, voice: Option<&Dictating>) -> String {
    let status = match voice {
        _ if recording => "Microphone on",
        Some(voice) => voice.status,
        None => "",
    };
    let keys = voice.map(|voice| voice.keys.as_str()).unwrap_or_default();
    let parts = ["Togle Dev", status, keys].into_iter();
    let parts: Vec<_> = parts.filter(|part| !part.is_empty()).collect();
    parts.join(" · ")
}

/// What a line of the menu does.
#[derive(Clone, Debug, PartialEq)]
enum Press {
    Window(u8),
    Voice(Order),
}

#[derive(Clone, Debug, PartialEq)]
enum Line {
    Between,
    Note(String),
    Press(String, Press),
    Tick(String, bool, Press),
    More(String, Vec<(String, Press)>),
}

fn lines(voice: Option<&Dictating>) -> Vec<Line> {
    let press = |text: &str, what| Line::Press(text.into(), what);
    let quit = press("Quit Togle Dev", Press::Window(QUIT));
    let Some(voice) = voice else {
        return vec![
            press("Open Togle Dev", Press::Window(OPEN)),
            Line::Between,
            quit,
        ];
    };
    let keys = voice.keys.as_str();
    let mut lines = vec![Line::Note(voice.status.into()), Line::Between];
    lines.push(press(
        if voice.in_call {
            "Open Togle Dev · call in progress"
        } else {
            "Open Togle Dev"
        },
        Press::Window(OPEN),
    ));
    // Opening this menu takes the cursor out of its field, so a dictation
    // can only be ended here.
    lines.push(match (voice.listening, keys) {
        (true, "") => press("Finish dictation", Press::Voice(Order::Finish)),
        (true, _) => press(
            &format!("Finish dictation ({keys})"),
            Press::Voice(Order::Finish),
        ),
        (false, "") => Line::Note("Click the voice bar to dictate".into()),
        (false, _) => Line::Note(format!("Dictate with {keys}")),
    });
    if voice.entering {
        lines.push(Line::Note("Cancel dictation".into()));
    } else if voice.listening || voice.busy {
        lines.push(press("Cancel dictation", Press::Voice(Order::Cancel)));
    }
    let bar = Press::Voice(Order::ShowBar(!voice.shows_bar));
    lines.push(Line::Tick("Show voice bar".into(), voice.shows_bar, bar));
    if let Some((label, order)) = &voice.last {
        lines.push(press(label, Press::Voice(order.clone())));
    }
    if voice.recent.len() > 1 {
        let recent = voice.recent.iter();
        let recent = recent.map(|(text, order)| (text.clone(), Press::Voice(order.clone())));
        lines.push(Line::More(
            "Copy a recent dictation".into(),
            recent.collect(),
        ));
    }
    lines.push(press("Voice settings", Press::Voice(Order::Settings)));
    lines.push(Line::Between);
    lines.push(quit);
    lines
}

/// A menu of Windows with these lines. The number of a line is its place in
/// the list that comes with it, counted from 1.
fn build(lines: &[Line]) -> Option<(HMENU, Vec<Press>)> {
    // An ampersand would underline the next letter.
    let wide = |text: &str| -> Vec<u16> {
        let text = text.replace('&', "&&");
        text.encode_utf16().chain([0]).collect()
    };
    unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return None;
        }
        let mut presses = Vec::new();
        let add = |menu, presses: &mut Vec<Press>, text: &str, flags, what: &Press| {
            presses.push(what.clone());
            AppendMenuW(menu, MF_STRING | flags, presses.len(), wide(text).as_ptr());
        };
        for line in lines {
            match line {
                Line::Between => {
                    AppendMenuW(menu, MF_SEPARATOR, 0, null());
                }
                Line::Note(text) => {
                    AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, wide(text).as_ptr());
                }
                Line::Press(text, what) => add(menu, &mut presses, text, 0, what),
                Line::Tick(text, on, what) => {
                    let flags = if *on { MF_CHECKED } else { 0 };
                    add(menu, &mut presses, text, flags, what);
                }
                Line::More(text, rows) => {
                    let more = CreatePopupMenu();
                    for (text, what) in rows {
                        add(more, &mut presses, text, 0, what);
                    }
                    // It goes away with the menu it hangs on.
                    AppendMenuW(menu, MF_POPUP, more as usize, wide(text).as_ptr());
                }
            }
        }
        Some((menu, presses))
    }
}

fn menu(owner: HWND, lines: &[Line]) -> Option<Press> {
    // The owner is the invisible top-level tray window, so Windows can route menu input.
    unsafe {
        let mut pos = POINT::default();
        if GetCursorPos(&mut pos) == 0 {
            return None;
        }
        let (menu, presses) = build(lines)?;
        SetForegroundWindow(owner);
        let line = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
            pos.x,
            pos.y,
            0,
            owner,
            null(),
        );
        PostMessageW(owner, WM_NULL, 0, 0);
        DestroyMenu(menu);
        let line = usize::try_from(line).ok()?.checked_sub(1)?;
        presses.into_iter().nth(line)
    }
}

fn icon() -> HICON {
    let Ok(mut file) = tempfile::Builder::new().suffix(".ico").tempfile() else {
        return null_mut();
    };
    if file
        .write_all(include_bytes!("../../../build/icon.ico"))
        .and_then(|()| file.as_file().sync_all())
        .is_err()
    {
        return null_mut();
    }
    let path: Vec<_> = file
        .path()
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect();
    unsafe {
        LoadImageW(
            null_mut(),
            path.as_ptr(),
            IMAGE_ICON,
            32,
            32,
            LR_LOADFROMFILE,
        )
    }
}

fn fill(output: &mut [u16], text: &str) {
    output.fill(0);
    let capacity = output.len().saturating_sub(1);
    for (place, value) in output.iter_mut().take(capacity).zip(text.encode_utf16()) {
        *place = value;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{RawInput, ViewportCommand, ViewportEvent, ViewportId};

    #[test]
    fn an_alert_names_the_first_one_only_when_it_may() {
        assert_eq!(alert_words(1, None), "An agent needs your attention.");
        assert_eq!(alert_words(3, Some("  ")), "Agents need your attention.");
        let title = Some("Fix the dates");
        assert_eq!(
            alert_words(1, title),
            "“Fix the dates” needs your attention."
        );
        assert_eq!(
            alert_words(3, title),
            "“Fix the dates” and 2 more need your attention."
        );
        let long = "ä".repeat(400);
        // The system cuts an alert at 255 units.
        assert!(alert_words(12, Some(&long)).encode_utf16().count() < 200);
    }

    fn commands(
        lifecycle: &mut WindowLifecycle,
        close: bool,
        can_hide: bool,
        quit: bool,
        warnings: impl Fn() -> QuitWarnings,
    ) -> Vec<ViewportCommand> {
        let ctx = egui::Context::default();
        togle_native_terminal::theme::apply_desktop(&ctx);
        let mut input = RawInput::default();
        if close {
            input
                .viewports
                .get_mut(&ViewportId::ROOT)
                .unwrap()
                .events
                .push(ViewportEvent::Close);
        }
        ctx.run(input, |ctx| {
            lifecycle.update(ctx, can_hide, quit, warnings());
        })
        .viewport_output[&ViewportId::ROOT]
            .commands
            .clone()
    }

    #[test]
    fn caption_close_only_hides_if_the_tray_can_restore() {
        let mut lifecycle = WindowLifecycle::default();
        let warnings = || QuitWarnings {
            drafts: true,
            ..QuitWarnings::default()
        };
        assert_eq!(
            commands(&mut lifecycle, true, true, false, warnings),
            [
                ViewportCommand::CancelClose,
                ViewportCommand::Visible(false),
            ]
        );
        assert!(!lifecycle.confirming);
        let fallback = commands(&mut lifecycle, true, false, false, warnings);
        assert!(fallback.contains(&ViewportCommand::CancelClose));
        assert!(!fallback.contains(&ViewportCommand::Visible(false)));
        assert!(lifecycle.confirming);
    }

    fn texts(menu: HMENU) -> Vec<String> {
        let count = unsafe { GetMenuItemCount(menu) };
        let line = |at: i32| unsafe {
            let mut text = [0_u16; 128];
            let state = GetMenuState(menu, at as u32, MF_BYPOSITION);
            if state & MF_SEPARATOR != 0 {
                return String::new();
            }
            let length = GetMenuStringW(menu, at as u32, text.as_mut_ptr(), 128, MF_BYPOSITION);
            let text = String::from_utf16_lossy(&text[..length as usize]);
            let off = if state & MF_GRAYED != 0 { "-" } else { "" };
            let on = if state & MF_CHECKED != 0 { "+" } else { "" };
            format!("{off}{on}{text}")
        };
        (0..count).map(line).collect()
    }

    #[test]
    fn the_menu_ends_a_dictation_and_copies_earlier_ones() {
        assert_eq!(lines(None).len(), 3);
        let copy = |text: &str| (text.to_owned(), Order::Copy(text.into()));
        let mut voice = Dictating {
            status: "Listening to dictation",
            keys: "F9".into(),
            listening: true,
            shows_bar: true,
            recent: vec![copy("Rice & beans"), copy("two")],
            ..Dictating::default()
        };
        let (menu, presses) = build(&lines(Some(&voice))).unwrap();
        assert_eq!(
            texts(menu),
            [
                "-Listening to dictation",
                "",
                "Open Togle Dev",
                "Finish dictation (F9)",
                "Cancel dictation",
                "+Show voice bar",
                "Copy a recent dictation",
                "Voice settings",
                "",
                "Quit Togle Dev",
            ]
        );
        let more = unsafe { GetSubMenu(menu, 6) };
        assert_eq!(texts(more), ["Rice && beans", "two"]);
        let second = unsafe { GetMenuItemID(more, 1) } as usize;
        assert_eq!(presses[second - 1], Press::Voice(Order::Copy("two".into())));
        let quit = unsafe { GetMenuItemID(menu, 9) } as usize;
        assert_eq!(presses[quit - 1], Press::Window(QUIT));
        assert_eq!(unsafe { GetMenuItemID(menu, 0) }, 0);
        unsafe { DestroyMenu(menu) };

        voice.listening = false;
        voice.status = "Ready to dictate";
        voice.recent.truncate(1);
        voice.last = Some(("Copy last dictation", Order::Copy("two".into())));
        let calm = lines(Some(&voice));
        assert!(calm.contains(&Line::Note("Dictate with F9".into())));
        let last = Press::Voice(Order::Copy("two".into()));
        assert!(calm.contains(&Line::Press("Copy last dictation".into(), last)));
        assert!(!calm.iter().any(|line| matches!(line, Line::More(..))));
        assert_eq!(
            tip(false, Some(&voice)),
            "Togle Dev · Ready to dictate · F9"
        );
        (voice.busy, voice.entering) = (true, true);
        assert!(lines(Some(&voice)).contains(&Line::Note("Cancel dictation".into())));
    }

    #[test]
    fn a_recording_never_continues_in_a_hidden_window() {
        let ctx = egui::Context::default();
        togle_native_terminal::theme::apply_desktop(&ctx);
        let mut lifecycle = WindowLifecycle::default();
        let mut frame = |events: Vec<egui::Event>, close: bool| {
            let mut input = RawInput {
                events,
                ..RawInput::default()
            };
            if close {
                let root = input.viewports.get_mut(&ViewportId::ROOT).unwrap();
                root.events.push(ViewportEvent::Close);
            }
            let mut change = Closing::Stay;
            let output = ctx.run(input, |ctx| {
                let warnings = QuitWarnings {
                    capture: true,
                    ..QuitWarnings::default()
                };
                change = lifecycle.update(ctx, true, false, warnings);
            });
            let commands = output.viewport_output[&ViewportId::ROOT].commands.clone();
            assert!(!commands.contains(&ViewportCommand::Visible(false)));
            assert!(!commands.contains(&ViewportCommand::Close));
            let words = |text: &str| {
                output.shapes.iter().find_map(|shape| match &shape.shape {
                    egui::Shape::Text(shape) if shape.galley.text() == text => {
                        Some(shape.visual_bounding_rect().center())
                    }
                    _ => None,
                })
            };
            (change, words("Keep recording"), words("Stop and close"))
        };
        assert_eq!(frame(Vec::new(), true).0, Closing::Stay);
        // Enter keeps the recording, and the window stays.
        let enter = egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        assert_eq!(frame(vec![enter], false).0, Closing::Stay);
        assert!(frame(Vec::new(), false).2.is_none());

        frame(Vec::new(), true);
        frame(Vec::new(), false);
        let (_, keep, stop) = frame(Vec::new(), false);
        assert!(keep.is_some());
        let at = stop.unwrap();
        let press = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(vec![egui::Event::PointerMoved(at), press(true)], false);
        assert_eq!(frame(vec![press(false)], false).0, Closing::StopRecording);
        assert!(!lifecycle.confirming && !lifecycle.quitting);
        assert_eq!(tip(true, None), "Togle Dev · Microphone on");
        assert_eq!(tip(false, None), "Togle Dev");
    }

    #[test]
    fn tray_quit_bypasses_hiding_and_keeps_warnings_actionable() {
        let mut lifecycle = WindowLifecycle::default();
        let warnings = || QuitWarnings {
            agents: true,
            ..QuitWarnings::default()
        };
        let cautioned = commands(&mut lifecycle, false, true, true, warnings);
        assert!(!cautioned.contains(&ViewportCommand::Close));
        assert!(lifecycle.confirming);
        assert_eq!(
            commands(&mut lifecycle, false, true, true, QuitWarnings::default),
            [ViewportCommand::Close]
        );
        assert!(commands(&mut lifecycle, true, true, false, QuitWarnings::default).is_empty());
    }

    #[test]
    fn quitting_asks_while_changes_are_not_saved_and_names_them() {
        let mut lifecycle = WindowLifecycle::default();
        let warnings = || QuitWarnings {
            saving: vec!["your tasks"],
            ..QuitWarnings::default()
        };
        let quits = |commands: Vec<ViewportCommand>| commands.contains(&ViewportCommand::Close);
        assert!(!quits(commands(
            &mut lifecycle,
            false,
            true,
            true,
            warnings
        )));
        assert!(lifecycle.confirming);
        lifecycle.confirming = false;
        assert!(quits(commands(
            &mut lifecycle,
            false,
            true,
            true,
            QuitWarnings::default
        )));
        for (areas, words) in [
            (vec!["your tasks"], "to your tasks. "),
            (
                vec!["your tasks", "your messages"],
                "to your tasks and your messages. ",
            ),
            (
                vec!["your tasks", "the session list", "your messages"],
                "to your tasks, the session list and your messages. ",
            ),
        ] {
            assert!(saving_note(&areas).contains(words));
        }
    }

    #[test]
    fn pressing_enter_on_quit_warning_keeps_the_workspace_open() {
        let ctx = egui::Context::default();
        togle_native_terminal::theme::apply_desktop(&ctx);
        let mut lifecycle = WindowLifecycle::default();
        let render = |ctx: &egui::Context, lifecycle: &mut WindowLifecycle, quit| {
            lifecycle.update(
                ctx,
                true,
                quit,
                QuitWarnings {
                    drafts: true,
                    ..QuitWarnings::default()
                },
            );
        };
        let _ = ctx.run(RawInput::default(), |ctx| render(ctx, &mut lifecycle, true));
        let input = RawInput {
            events: vec![egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..RawInput::default()
        };
        let output = ctx.run(input, |ctx| render(ctx, &mut lifecycle, false));
        assert!(!lifecycle.confirming);
        assert!(
            !output.viewport_output[&ViewportId::ROOT]
                .commands
                .contains(&ViewportCommand::Close)
        );
    }

    struct TestWindow(HWND);

    impl Drop for TestWindow {
        fn drop(&mut self) {
            unsafe { DestroyWindow(self.0) };
        }
    }

    fn wait_for(mut condition: impl FnMut() -> bool) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(6);
        loop {
            let mut event = MSG::default();
            unsafe {
                while PeekMessageW(&mut event, null_mut(), 0, 0, PM_REMOVE) != 0 {
                    TranslateMessage(&event);
                    DispatchMessageW(&event);
                }
            }
            if condition() {
                return;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "Win32 tray operation timed out"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    #[test]
    #[ignore = "requires Windows Explorer and an isolated Native Dev fixture endpoint"]
    fn windows_tray_restores_its_own_window_and_leaves_fixture_host_work_running() {
        use std::path::Path;
        use togle_native_host::Client;
        use togle_session::{Action, Reply};

        let endpoint = std::env::var_os("TOGLE_NATIVE_TRAY_FIXTURE_ENDPOINT").unwrap();
        assert!(
            endpoint
                .to_string_lossy()
                .starts_with("togle-tray-fixture-")
        );
        let mut host = Client::connect(Path::new(&endpoint)).unwrap();
        let folder = tempfile::tempdir().unwrap();
        let Reply::Started(shell) = host
            .call(Action::StartProjectShell {
                folder: folder.path().to_path_buf(),
                title: None,
            })
            .unwrap()
        else {
            panic!("fixture shell did not start");
        };
        let Reply::Task(task) = host
            .call(Action::SaveTask {
                id: None,
                version: None,
                title: "Tray fixture task".into(),
                notes: "Synthetic fixture data".into(),
                done: false,
                account: None,
            })
            .unwrap()
        else {
            panic!("fixture task was not saved")
        };

        let window = TestWindow(unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                w!("STATIC"),
                w!("Togle Tray Fixture"),
                WS_POPUP,
                -30_000,
                -30_000,
                1,
                1,
                null_mut(),
                null_mut(),
                null_mut(),
                null(),
            )
        });
        let workspace = WorkspaceWindow::new(window.0).unwrap();
        unsafe { ShowWindow(window.0, SW_SHOWNA) };
        let ctx = egui::Context::default();
        let mut tray = Tray::start(ctx.clone(), workspace, None, false).unwrap();
        wait_for(|| tray.can_hide());

        let mut lifecycle = WindowLifecycle::default();
        let draft = String::from("Synthetic text waiting in the workspace editor");
        let warnings = || QuitWarnings {
            drafts: !draft.is_empty(),
            agents: true,
            ..QuitWarnings::default()
        };
        let hidden = commands(&mut lifecycle, true, tray.can_hide(), false, warnings);
        assert_eq!(
            hidden,
            [
                ViewportCommand::CancelClose,
                ViewportCommand::Visible(false)
            ]
        );
        unsafe { ShowWindow(window.0, SW_HIDE) };
        assert!(workspace.hidden());

        let tray_window = tray.window.load(Ordering::Acquire) as HWND;
        assert_ne!(
            unsafe { PostMessageW(tray_window, TRAY_EVENT, 0, WM_LBUTTONUP as isize) },
            0
        );
        wait_for(|| !workspace.hidden());
        assert_eq!(draft, "Synthetic text waiting in the workspace editor");

        tray.actions.fetch_or(QUIT, Ordering::AcqRel);
        assert!(tray.poll(&ctx, 0, None).quit);
        assert!(
            !commands(&mut lifecycle, false, tray.can_hide(), true, warnings)
                .contains(&ViewportCommand::Close)
        );
        assert!(lifecycle.confirming);
        assert_eq!(
            commands(
                &mut lifecycle,
                false,
                tray.can_hide(),
                true,
                QuitWarnings::default
            ),
            [ViewportCommand::Close]
        );
        drop(tray);
        drop(window);

        let Reply::Sessions(sessions) = host.call(Action::List).unwrap() else {
            panic!("fixture host exited")
        };
        assert!(
            sessions.iter().any(|session| session.id == shell.id
                && session.pid == shell.pid
                && !session.ended)
        );
        let Reply::Tasks(tasks) = host.call(Action::Tasks).unwrap() else {
            panic!("fixture task list disappeared")
        };
        assert!(
            tasks
                .iter()
                .any(|saved| saved.id == task.id && saved.notes == task.notes)
        );
        assert!(matches!(
            host.call(Action::Acquire { session: shell.id }).unwrap(),
            Reply::Acquired { .. }
        ));
        assert!(matches!(
            host.call(Action::Stop { session: shell.id }).unwrap(),
            Reply::Ok
        ));
    }
}
