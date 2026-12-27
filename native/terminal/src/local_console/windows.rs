//! The console belongs to the CLI. Never change its size, modes, selection,
//! buffers or control handler. Only the short-lived viewer attaches to it.
use super::{proof::Proven, protocol::Terminal};
use anyhow::{Context, Result, ensure};
use std::{
    fs::{File, OpenOptions},
    io,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::Path,
};
use windows_sys::Win32::{
    Foundation::{FILETIME, WAIT_TIMEOUT},
    System::{Console::*, Threading::*},
};

pub(super) struct Attached {
    process: OwnedHandle,
    pid: u32,
    created: u64,
    screen: File,
    // Lazily opened only after a deliberate key or a submitted message.
    keyboard: Option<File>,
    _attachment: Attachment,
}

struct Attachment;

impl Drop for Attachment {
    fn drop(&mut self) {
        // SAFETY: The viewer attaches once. Only this process detaches.
        unsafe {
            FreeConsole();
        }
    }
}

fn success(ok: i32) -> io::Result<()> {
    if ok == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

impl Attached {
    pub(super) fn open(pid: u32, created: u64) -> Result<Self> {
        ensure!(pid != 0 && pid != u32::MAX && created != 0);
        // SAFETY: We ask for query and wait rights only. The successful
        // handle stays open until detach, even if the agent exits first.
        let process = unsafe {
            let raw = OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                0,
                pid,
            );
            ensure!(!raw.is_null(), "This program has ended.");
            OwnedHandle::from_raw_handle(raw)
        };
        let raw = process.as_raw_handle();
        let mut times = [FILETIME::default(); 4];
        let mut image = vec![0u16; 32768];
        let mut length = image.len() as u32;
        // SAFETY: The process is open, the time outputs are distinct, and
        // the filename buffer has the capacity supplied to Windows.
        unsafe {
            success(GetProcessTimes(
                raw,
                &mut times[0],
                &mut times[1],
                &mut times[2],
                &mut times[3],
            ))?;
            success(QueryFullProcessImageNameW(
                raw,
                0,
                image.as_mut_ptr(),
                &mut length,
            ))?;
        }
        let began = (u64::from(times[0].dwHighDateTime) << 32) | u64::from(times[0].dwLowDateTime);
        let image = String::from_utf16(&image[..length as usize])?;
        ensure!(
            created == began
                && Path::new(&image)
                    .file_name()
                    .is_some_and(|name| name.eq_ignore_ascii_case("codex.exe")),
            "This is no longer the requested program."
        );
        // SAFETY: Never called by the desktop or host process. The helper
        // has already duplicated the two private pipe handles.
        unsafe {
            FreeConsole();
            success(AttachConsole(pid))?;
        }
        let attachment = Attachment;
        let view = Self {
            process,
            pid,
            created,
            screen: File::open("CONOUT$")?,
            keyboard: None,
            _attachment: attachment,
        };
        view.check()?;
        Ok(view)
    }
}

impl Terminal for Attached {
    fn check(&self) -> Result<()> {
        let mut pids = [0u32; 128];
        // SAFETY: The process handle remains owned. The PID list is bounded
        // and a result larger than the buffer is rejected.
        unsafe {
            ensure!(WaitForSingleObject(self.process.as_raw_handle(), 0) == WAIT_TIMEOUT);
            let count = GetConsoleProcessList(pids.as_mut_ptr(), pids.len() as u32) as usize;
            ensure!(pids.get(..count).is_some_and(|ids| ids.contains(&self.pid)));
        }
        Ok(())
    }

    fn read(&self, offset: u16, pixels: &mut Vec<u8>) -> Result<()> {
        self.check()?;
        let screen = self.screen.as_raw_handle();
        let mut info = CONSOLE_SCREEN_BUFFER_INFOEX {
            cbSize: std::mem::size_of::<CONSOLE_SCREEN_BUFFER_INFOEX>() as u32,
            ..Default::default()
        };
        // SAFETY: CONOUT$ is open and the output structure is writable.
        unsafe {
            success(GetConsoleScreenBufferInfoEx(screen, &mut info))?;
        }
        let mut rect = info.srWindow;
        let (width, height) = (rect.Right - rect.Left + 1, rect.Bottom - rect.Top + 1);
        ensure!((1..=1024).contains(&width) && (1..=512).contains(&height));
        let back = (offset as i32).min(i32::from(rect.Top)).max(0) as i16;
        rect.Top -= back;
        rect.Bottom -= back;
        let size = COORD {
            X: width,
            Y: height,
        };
        let before = rect;
        let mut cells = vec![CHAR_INFO::default(); width as usize * height as usize];
        let mut caret = CONSOLE_CURSOR_INFO::default();
        // SAFETY: The buffer describes size.X * size.Y CHAR_INFOs. The
        // screen may resize concurrently, so a clipped read is retried.
        unsafe {
            success(ReadConsoleOutputW(
                screen,
                cells.as_mut_ptr(),
                size,
                COORD::default(),
                &mut rect,
            ))?;
            let _ = GetConsoleCursorInfo(screen, &mut caret);
        }
        if (rect.Left, rect.Top, rect.Right, rect.Bottom)
            != (before.Left, before.Top, before.Right, before.Bottom)
        {
            return Ok(());
        }
        let cursor = if caret.bVisible != 0 && back == 0 {
            (
                info.dwCursorPosition.X - rect.Left,
                info.dwCursorPosition.Y - rect.Top,
            )
        } else {
            (-1, -1)
        };
        pixels.clear();
        for word in [width, height, cursor.0, cursor.1, back, info.srWindow.Top] {
            pixels.extend_from_slice(&word.to_le_bytes());
        }
        for rgb in info.ColorTable {
            pixels.extend_from_slice(&rgb.to_le_bytes());
        }
        for cell in cells {
            // SAFETY: ReadConsoleOutputW populated the Unicode member.
            pixels.extend_from_slice(&unsafe { cell.Char.UnicodeChar }.to_le_bytes());
            pixels.extend_from_slice(&cell.Attributes.to_le_bytes());
        }
        Ok(())
    }

    fn write(&mut self, proven: Proven, keys: &str) -> Result<()> {
        ensure!(proven.owner() == (self.pid, self.created));
        self.check()?;
        if self.keyboard.is_none() {
            self.keyboard = Some(OpenOptions::new().write(true).open("CONIN$")?);
        }
        let input = self.keyboard.as_ref().context("No input")?.as_raw_handle();
        let mut events = Vec::with_capacity(512);
        for code in keys.encode_utf16() {
            key(code, &mut events);
            if events.len() == 512 {
                self.check()?;
                write_events(input, &events)?;
                events.clear();
            }
        }
        self.check()?;
        write_events(input, &events)
    }
}

fn write_events(input: std::os::windows::io::RawHandle, events: &[INPUT_RECORD]) -> Result<()> {
    if !events.is_empty() {
        let mut count = 0;
        // SAFETY: The handle is still open and each record is initialized.
        // Do not retry an uncertain or partial write.
        unsafe {
            success(WriteConsoleInputW(
                input,
                events.as_ptr(),
                events.len() as u32,
                &mut count,
            ))?;
        }
        ensure!(
            count as usize == events.len(),
            "The terminal accepted only part of this input."
        );
    }
    Ok(())
}

fn key(code: u16, events: &mut Vec<INPUT_RECORD>) {
    let (vk, text, modifiers) = match code {
        127 => (8, 8, 0),
        8 | 9 | 13 | 27 => (code, code, 0),
        1..=26 => (code + 64, code, LEFT_CTRL_PRESSED),
        97..=122 => (code - 32, code, 0),
        65..=90 => (code, code, SHIFT_PRESSED),
        32 | 48..=57 => (code, code, 0),
        _ => (0, code, 0),
    };
    for down in [1, 0] {
        let input = KEY_EVENT_RECORD {
            bKeyDown: down,
            wRepeatCount: 1,
            wVirtualKeyCode: vk,
            dwControlKeyState: modifiers,
            uChar: KEY_EVENT_RECORD_0 { UnicodeChar: text },
            ..Default::default()
        };
        events.push(INPUT_RECORD {
            EventType: KEY_EVENT as u16,
            Event: INPUT_RECORD_0 { KeyEvent: input },
        });
    }
}
