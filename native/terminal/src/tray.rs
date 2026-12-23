use eframe::egui;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    io::Write,
    os::windows::ffi::OsStrExt,
    ptr::{null, null_mut},
    sync::{
        Arc,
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
const OPEN: u8 = 1;
const REVIEW: u8 = 2;
const QUICK: u8 = 4;
const QUIT: u8 = 8;
const CHECK_ICON: usize = 1;
const QUICK_TASK: usize = 1;

#[derive(Clone, Copy)]
struct WorkspaceWindow {
    hwnd: usize,
    thread: u32,
    process: u32,
}

impl WorkspaceWindow {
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

    fn show(self, focus: bool) -> bool {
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
            if !warnings.capture && !warnings.drafts && !warnings.agents {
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
                    (
                        !hiding && warnings.agents,
                        "Active agent sessions will continue running on the host.",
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
    recording: bool,
}

impl Tray {
    pub fn new(ctx: egui::Context, frame: &eframe::Frame) -> Option<Self> {
        let RawWindowHandle::Win32(raw) = frame.window_handle().ok()?.as_raw() else {
            return None;
        };
        let workspace = WorkspaceWindow::new(raw.hwnd.get() as HWND)?;
        Self::start(ctx, workspace, true)
    }

    fn start(ctx: egui::Context, workspace: WorkspaceWindow, hotkey: bool) -> Option<Self> {
        let window = Arc::new(AtomicUsize::new(0));
        let ready = Arc::new(AtomicBool::new(false));
        let actions = Arc::new(AtomicU8::new(0));
        let target = window.clone();
        let events = actions.clone();
        let icon_ready = ready.clone();
        std::thread::Builder::new()
            .name("togle-windows-tray".into())
            .spawn(move || {
                run(target, events, icon_ready, workspace, ctx, hotkey);
            })
            .ok()?;
        Some(Self {
            window,
            ready,
            actions,
            last_unread: 0,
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

    pub fn poll(&mut self, ctx: &egui::Context, unread: usize) -> Events {
        if unread > self.last_unread {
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
    hotkey: bool,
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
        fill(&mut data.szTip, tip(false));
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
                    menu(window)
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
                    fill(&mut data.szTip, tip(event.wParam != 0));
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
                    fill(
                        &mut notification.szInfo,
                        if event.wParam == 1 {
                            "An agent needs your attention."
                        } else {
                            "Agents need your attention."
                        },
                    );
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
                workspace.show(true);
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

fn tip(recording: bool) -> &'static str {
    if recording {
        "Togle Dev · Microphone on"
    } else {
        "Togle Dev"
    }
}

fn menu(owner: HWND) -> u8 {
    // The owner is the invisible top-level tray window, so Windows can route menu input.
    unsafe {
        let mut pos = POINT::default();
        if GetCursorPos(&mut pos) == 0 {
            return 0;
        }
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return 0;
        }
        let mut action = 0;
        if AppendMenuW(menu, MF_STRING, OPEN.into(), w!("Open Togle Dev")) != 0
            && AppendMenuW(menu, MF_SEPARATOR, 0, null()) != 0
            && AppendMenuW(menu, MF_STRING, QUIT.into(), w!("Quit Togle Dev")) != 0
        {
            SetForegroundWindow(owner);
            action = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
                pos.x,
                pos.y,
                0,
                owner,
                null(),
            ) as u8;
            PostMessageW(owner, WM_NULL, 0, 0);
        }
        DestroyMenu(menu);
        action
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
        assert_eq!(tip(true), "Togle Dev · Microphone on");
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
        let mut tray = Tray::start(ctx.clone(), workspace, false).unwrap();
        wait_for(|| tray.can_hide());

        let mut lifecycle = WindowLifecycle::default();
        let draft = String::from("Synthetic text waiting in the workspace editor");
        let warnings = || QuitWarnings {
            drafts: !draft.is_empty(),
            agents: true,
            capture: false,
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
        assert!(tray.poll(&ctx, 0).quit);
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
