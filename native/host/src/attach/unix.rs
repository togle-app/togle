//! Put only this terminal into byte-at-a-time mode for the lifetime of the viewer.
use std::io;

pub(super) struct Console(libc::termios);

impl Console {
    pub(super) fn open() -> io::Result<Self> {
        // SAFETY: tcgetattr initializes the structure on success. stdin is a
        // borrowed process handle. The original settings are restored in Drop.
        unsafe {
            let mut original = std::mem::MaybeUninit::uninit();
            if libc::tcgetattr(libc::STDIN_FILENO, original.as_mut_ptr()) != 0 {
                return Err(io::Error::last_os_error());
            }
            let original = original.assume_init();
            let mut raw = original;
            libc::cfmakeraw(&mut raw);
            if libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, &raw) != 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(Self(original))
        }
    }

    pub(super) fn size(&self) -> io::Result<(u16, u16)> {
        // SAFETY: TIOCGWINSZ writes a winsize when it succeeds.
        unsafe {
            let mut size = std::mem::MaybeUninit::<libc::winsize>::uninit();
            if libc::ioctl(libc::STDOUT_FILENO, libc::TIOCGWINSZ, size.as_mut_ptr()) != 0 {
                return Err(io::Error::last_os_error());
            }
            let size = size.assume_init();
            Ok((size.ws_col, size.ws_row))
        }
    }
}

impl Drop for Console {
    fn drop(&mut self) {
        // SAFETY: use the unmodified value read from this same terminal.
        unsafe {
            libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, &self.0);
        }
    }
}
