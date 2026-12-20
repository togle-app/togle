use eframe::egui;
use std::{
    io::Write,
    os::windows::ffi::OsStrExt,
    ptr::{null, null_mut},
    sync::{
        Arc,
        atomic::{AtomicU8, AtomicUsize, Ordering},
    },
};
use windows_sys::{
    Win32::{
        Foundation::HWND,
        UI::{Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*},
    },
    w,
};

const TRAY_EVENT: u32 = WM_APP + 31;
const NOTIFY: u32 = WM_APP + 32;
const OPEN: u8 = 1;
const REVIEW: u8 = 2;
const QUICK: u8 = 4;

pub struct Tray {
    window: Arc<AtomicUsize>,
    actions: Arc<AtomicU8>,
    last_unread: usize,
}

impl Tray {
    pub fn new(ctx: egui::Context) -> Self {
        let window = Arc::new(AtomicUsize::new(0));
        let actions = Arc::new(AtomicU8::new(0));
        let target = window.clone();
        let events = actions.clone();
        let _ = std::thread::Builder::new()
            .name("togle-windows-tray".into())
            .spawn(move || {
                run(target, events, ctx);
            });
        Self {
            window,
            actions,
            last_unread: 0,
        }
    }

    pub fn poll(&mut self, ctx: &egui::Context, unread: usize) -> (bool, bool) {
        if unread > self.last_unread {
            let window = self.window.load(Ordering::Acquire) as HWND;
            if !window.is_null() {
                unsafe { PostMessageW(window, NOTIFY, unread, 0) };
                self.last_unread = unread;
            }
        } else {
            self.last_unread = unread;
        }
        let actions = self.actions.swap(0, Ordering::AcqRel);
        if actions & (OPEN | REVIEW | QUICK) != 0 {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
        (actions & REVIEW != 0, actions & QUICK != 0)
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        let window = self.window.swap(usize::MAX, Ordering::AcqRel);
        if window != 0 && window != usize::MAX {
            unsafe { PostMessageW(window as HWND, WM_CLOSE, 0, 0) };
        }
    }
}

fn run(target: Arc<AtomicUsize>, events: Arc<AtomicU8>, ctx: egui::Context) {
    // The invisible window and its message loop live on the same OS thread.
    unsafe {
        let window = CreateWindowExW(
            0,
            w!("STATIC"),
            w!("Togle Native Dev Tray"),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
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
        fill(&mut data.szTip, "Togle Native Dev");
        let has_tray = Shell_NotifyIconW(NIM_ADD, &data) != 0;
        let has_hotkey = RegisterHotKey(
            window,
            1,
            MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT,
            u32::from(VK_F10),
        ) != 0;
        let mut event = MSG::default();
        while GetMessageW(&mut event, null_mut(), 0, 0) > 0 {
            let action = match event.message {
                WM_CLOSE => break,
                WM_HOTKEY if event.wParam == 1 => QUICK,
                TRAY_EVENT if event.lParam as u32 == NIN_BALLOONUSERCLICK => REVIEW,
                TRAY_EVENT if matches!(event.lParam as u32, WM_LBUTTONUP | WM_LBUTTONDBLCLK) => {
                    OPEN
                }
                NOTIFY if has_tray => {
                    data.uFlags = NIF_INFO;
                    data.dwInfoFlags = NIIF_INFO | NIIF_RESPECT_QUIET_TIME;
                    fill(&mut data.szInfoTitle, "Ask Geni");
                    fill(
                        &mut data.szInfo,
                        if event.wParam == 1 {
                            "An agent needs your attention."
                        } else {
                            "Agents need your attention."
                        },
                    );
                    Shell_NotifyIconW(NIM_MODIFY, &data);
                    0
                }
                _ => {
                    TranslateMessage(&event);
                    DispatchMessageW(&event);
                    0
                }
            };
            if action != 0 {
                events.fetch_or(action, Ordering::AcqRel);
                ctx.request_repaint();
            }
        }
        if has_hotkey {
            UnregisterHotKey(window, 1);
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
