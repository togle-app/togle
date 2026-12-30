//! Hand back is another local terminal on the existing PTY. It may read
//! frames and hold the ordinary writer lease, but it cannot launch an agent.
#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;
#[cfg(unix)]
use unix::Console;
#[cfg(windows)]
use windows::Console;

use super::checked;
use anyhow::{Context, Result, bail, ensure};
use std::{
    io::{self, IsTerminal, Read, Write},
    sync::mpsc::{self, RecvTimeoutError},
    time::Duration,
};
use togle_native_host::{Client, terminal_ansi};
use togle_session::{Action, INPUT_BYTES, LARGE_TERMINAL_CELLS, Reply, TERMINAL_SIDE};

pub(super) fn run(mut client: Client, session: u64, pid: u32) -> Result<()> {
    ensure!(
        io::stdin().is_terminal() && io::stdout().is_terminal(),
        "Run the Hand back command in an interactive terminal"
    );
    let Reply::Acquired { next_input } =
        checked(client.call(Action::AttachAgent { session, pid })?)?
    else {
        bail!("Could not attach to the original agent");
    };
    let result = view(&mut client, session, next_input);
    // A disconnect will also release this client's writer on the host.
    let _ = client.call(Action::Release { session });
    result
}

struct ScreenGuard;

impl Drop for ScreenGuard {
    fn drop(&mut self) {
        let mut output = io::stdout().lock();
        let _ = output.write_all(b"\x1b[0m\x1b[?7h\x1b[?25h\x1b[?2004l\x1b[?1049l");
        let _ = output.flush();
    }
}

fn geometry(width: u16, height: u16) -> (u16, u16) {
    let cols = width.clamp(1, TERMINAL_SIDE);
    let rows = height
        .saturating_sub(1)
        .clamp(1, TERMINAL_SIDE)
        .min((LARGE_TERMINAL_CELLS / u32::from(cols)) as u16);
    (cols, rows)
}

/// Ctrl+] can share a read with normal input. Ignore it inside bracketed
/// paste, even when either marker was split between reads.
#[derive(Default)]
struct DetachKey {
    paste: bool,
    matched: usize,
}

impl DetachKey {
    fn position(&mut self, bytes: &[u8]) -> Option<usize> {
        for (index, byte) in bytes.iter().copied().enumerate() {
            if byte == 0x1d && !self.paste {
                return Some(index);
            }
            let marker = if self.paste {
                b"\x1b[201~"
            } else {
                b"\x1b[200~"
            };
            if byte == marker[self.matched] {
                self.matched += 1;
                if self.matched == marker.len() {
                    self.paste = !self.paste;
                    self.matched = 0;
                }
            } else {
                self.matched = usize::from(byte == 0x1b);
            }
        }
        None
    }
}

fn keyboard() -> io::Result<mpsc::Receiver<io::Result<Vec<u8>>>> {
    let (tx, rx) = mpsc::sync_channel(8);
    // This short-lived CLI owns stdin until detach. Stop reading on Ctrl+]
    // immediately so no further line in the user's shell can be consumed.
    std::thread::Builder::new()
        .name("terminal-keys".into())
        .spawn(move || {
            let mut input = io::stdin().lock();
            let mut bytes = [0; INPUT_BYTES];
            let mut detach = DetachKey::default();
            loop {
                match input.read(&mut bytes) {
                    Ok(0) => break,
                    Ok(len) => {
                        let end = detach.position(&bytes[..len]).unwrap_or(len);
                        if end != 0 && tx.send(Ok(bytes[..end].to_vec())).is_err() {
                            break;
                        }
                        if end < len {
                            break;
                        }
                    }
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                    Err(error) => {
                        let _ = tx.send(Err(error));
                        break;
                    }
                }
            }
        })?;
    Ok(rx)
}

fn view(client: &mut Client, session: u64, mut sequence: u64) -> Result<()> {
    let console = Console::open().context("Could not open this terminal")?;
    let _restore = ScreenGuard;
    let mut output = io::stdout().lock();
    output.write_all(b"\x1b[?1049h\x1b[?2004h\x1b[?7l\x1b[2J")?;
    let input = keyboard()?;
    let mut size = None;
    let mut different_grid = false;
    let mut revision = None;
    let mut notice: Option<String> = None;
    let mut redraw = true;
    let mut interval = Duration::from_millis(32);
    loop {
        let (width, height) = console.size()?;
        let (cols, rows) = geometry(width, height);
        if size != Some((width, height)) {
            ensure!(
                matches!(
                    checked(client.call(Action::Resize {
                        session,
                        cols,
                        rows,
                        force: false,
                    })?)?,
                    Reply::Ok
                ),
                "Could not size this terminal"
            );
            size = Some((width, height));
            revision = None;
        }
        let Reply::Screen(mut screen) = checked(client.call(Action::Screen {
            session,
            revision,
            history_rows: 0,
            packed: true,
            drawing: None,
            grid: None,
        })?)?
        else {
            bail!("The original terminal screen is unavailable")
        };
        if let Some(frame) = screen.picture()? {
            different_grid = frame.rows.len() != usize::from(rows)
                || frame.rows.first().map_or(0, Vec::len) != usize::from(cols);
            // The shell around this takes a paste as the agent does.
            let whole = screen.view.is_none_or(|view| view.pastes);
            output.write_all(if whole {
                b"\x1b[?2004h"
            } else {
                b"\x1b[?2004l"
            })?;
            output.write_all(terminal_ansi(frame)?.as_bytes())?;
            revision = Some(screen.revision);
            interval = Duration::from_millis(32);
            redraw = true;
        }
        if redraw && height > rows {
            redraw = false;
            let hint = notice
                .as_deref()
                .unwrap_or("Togle  |  Ctrl+] to detach and keep the agent running");
            let line: String = hint
                .chars()
                .filter(|ch| !ch.is_control())
                .take(cols.saturating_sub(1) as usize)
                .collect();
            write!(
                output,
                "\x1b7\x1b[{};1H\x1b[0m\x1b[2K\x1b[2m{}\x1b[0m\x1b8",
                rows + 1,
                line
            )?;
        }
        output.flush()?;
        if screen.exit_code.is_some() {
            return Ok(());
        }
        let bytes = match input.recv_timeout(interval) {
            Ok(result) => result?,
            Err(RecvTimeoutError::Timeout) => {
                interval = (interval + Duration::from_millis(12)).min(Duration::from_millis(140));
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
        };
        interval = Duration::from_millis(20);
        let typing = different_grid
            && !std::str::from_utf8(&bytes).is_ok_and(togle_session::Wheel::navigation_only);
        let reply = checked(client.call(Action::Input {
            session,
            sequence,
            bytes,
        })?)?;
        notice = match reply {
            Reply::Queued => {
                // A paired writer can hold the grid when Hand back opens.
                // Reclaim it after local typing, never just from viewing it.
                if typing {
                    size = None;
                }
                None
            }
            Reply::InputNotice(note) => Some(note),
            _ => bail!("The terminal did not confirm the last keys. Reopen the original item."),
        };
        redraw = true;
        sequence += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_detach_key_ends_a_burst_but_never_a_paste() {
        let paste = b"ab\x1b[D\x1b[200~\x1dtext\x1b[201~cd";
        for cut in 0..=paste.len() {
            let mut key = DetachKey::default();
            assert_eq!(key.position(&paste[..cut]), None);
            assert_eq!(key.position(&paste[cut..]), None);
            assert_eq!(key.position(b"x\x1dnot-agent-input\r"), Some(1));
        }
        assert_eq!(DetachKey::default().position(b"\x1d"), Some(0));
    }

    #[test]
    fn viewer_reserves_a_status_row_without_overflowing_the_host_grid() {
        assert_eq!(geometry(80, 25), (80, 24));
        assert_eq!(geometry(320, 90), (320, 89));
        for (w, h) in [(0, 0), (1, 2), (96, 51), (160, 180), (u16::MAX, u16::MAX)] {
            let (cols, rows) = geometry(w, h);
            assert!(cols > 0 && rows > 0);
            assert!(u32::from(cols) * u32::from(rows) <= LARGE_TERMINAL_CELLS);
            assert!(rows < h || h <= 1);
        }
    }
}
