//! Let the Windows console generate VT input, including Ctrl+C, for the
//! original terminal. Leave the code page, title and buffers untouched.
use std::{io, os::windows::io::AsRawHandle};
use windows_sys::Win32::{Foundation::HANDLE, System::Console::*};

pub(super) struct Console {
    input: HANDLE,
    output: HANDLE,
    old_input: u32,
    old_output: u32,
}

impl Console {
    pub(super) fn open() -> io::Result<Self> {
        let input = io::stdin().as_raw_handle();
        let output = io::stdout().as_raw_handle();
        let mut old_input = 0;
        let mut old_output = 0;
        // SAFETY: both standard handles are borrowed for the life of the
        // process. Read both before changing either mode. Drop rolls back a
        // partial change if setting the second mode fails.
        unsafe {
            if GetConsoleMode(input, &mut old_input) == 0
                || GetConsoleMode(output, &mut old_output) == 0
            {
                return Err(io::Error::last_os_error());
            }
            let saved = Self {
                input,
                output,
                old_input,
                old_output,
            };
            let keys = (old_input | ENABLE_VIRTUAL_TERMINAL_INPUT)
                & !(ENABLE_ECHO_INPUT
                    | ENABLE_LINE_INPUT
                    | ENABLE_PROCESSED_INPUT
                    | ENABLE_MOUSE_INPUT
                    | ENABLE_WINDOW_INPUT);
            let screen = old_output | ENABLE_PROCESSED_OUTPUT | ENABLE_VIRTUAL_TERMINAL_PROCESSING;
            if SetConsoleMode(input, keys) == 0 || SetConsoleMode(output, screen) == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(saved)
        }
    }

    pub(super) fn size(&self) -> io::Result<(u16, u16)> {
        // SAFETY: the API fills this structure before a successful return.
        unsafe {
            let mut info = std::mem::MaybeUninit::<CONSOLE_SCREEN_BUFFER_INFO>::uninit();
            if GetConsoleScreenBufferInfo(self.output, info.as_mut_ptr()) == 0 {
                return Err(io::Error::last_os_error());
            }
            let view = info.assume_init().srWindow;
            Ok((
                (view.Right - view.Left + 1) as u16,
                (view.Bottom - view.Top + 1) as u16,
            ))
        }
    }
}

impl Drop for Console {
    fn drop(&mut self) {
        // SAFETY: restore the saved modes on the same borrowed handles.
        unsafe {
            SetConsoleMode(self.output, self.old_output);
            SetConsoleMode(self.input, self.old_input);
        }
    }
}
