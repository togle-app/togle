//! A viewer is a child of this window. Its only transport is a pair of
//! anonymous pipes owned by that window. Closing either end releases it.
use super::windows::Attached;
use anyhow::{Context, Result, ensure};
use std::{
    fs::File,
    io::{self, Read, Write},
    os::windows::{io::AsHandle, process::CommandExt},
    path::Path,
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    time::{Duration, Instant},
};
use togle_native_host::Client;
use togle_session::{Action, Reply};
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

const MAX_INPUT: usize = 1024 * 1024;
const MAX_VIEW: usize = super::frame::HEADER + 1024 * 512 * 4;
const PERIOD: Duration = Duration::from_secs(2);

fn identity(client: &mut Client, session: u64) -> Result<(u32, u64)> {
    match client.call(Action::LocalConsole { session })? {
        Reply::LocalConsole { pid, created } => Ok((pid, created)),
        _ => anyhow::bail!("The owner of this terminal could not be verified."),
    }
}

fn length(reader: &mut impl Read) -> io::Result<usize> {
    let mut bytes = [0; 4];
    reader.read_exact(&mut bytes)?;
    Ok(u32::from_le_bytes(bytes) as usize)
}

/// Never attach the host or GUI itself to an agent console. Besides owning
/// their own standard handles, they must be unaffected by console signals.
pub(crate) fn follow(endpoint: &Path, session: u64) -> Result<()> {
    let mut input = File::from(io::stdin().as_handle().try_clone_to_owned()?);
    let mut output = File::from(io::stdout().as_handle().try_clone_to_owned()?);
    let mut client = Client::connect(endpoint)?;
    let (pid, started) = identity(&mut client, session)?;
    let mut view = Attached::open(pid, started)?;
    let mut checked = Instant::now();
    let (mut previous, mut pixels) = (Vec::new(), Vec::new());
    let mut request = [0; 3];
    while input.read_exact(&mut request).is_ok() {
        let size = length(&mut input)?;
        ensure!(size <= MAX_INPUT);
        let mut keys = vec![0; size];
        input.read_exact(&mut keys)?;
        if checked.elapsed() >= PERIOD
            || size > 0 && checked.elapsed() >= Duration::from_millis(250)
        {
            ensure!(identity(&mut client, session)? == (pid, started));
            checked = Instant::now();
        }
        if size > 0 {
            view.write(std::str::from_utf8(&keys)?)?;
        }
        if request[0] != 0 {
            let back = u16::from_le_bytes([request[1], request[2]]);
            pixels.clear();
            view.read(back, &mut pixels)?;
            if !pixels.is_empty() && pixels != previous {
                output.write_all(&(pixels.len() as u32).to_le_bytes())?;
                output.write_all(&pixels)?;
                std::mem::swap(&mut pixels, &mut previous);
                continue;
            }
        } else {
            view.check()?;
        }
        output.write_all(&0u32.to_le_bytes())?;
    }
    Ok(())
}

pub(super) struct Connection {
    child: Child,
    input: Option<ChildStdin>,
    output: ChildStdout,
}

impl Connection {
    pub(super) fn open(endpoint: &Path, session: u64) -> Result<Self> {
        let mut child = Command::new(std::env::current_exe()?)
            .arg("--follow-console")
            .arg(endpoint)
            .arg(session.to_string())
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let input = child.stdin.take().context("No viewer input")?;
        let output = child.stdout.take().context("No viewer output")?;
        Ok(Self {
            child,
            input: Some(input),
            output,
        })
    }

    pub(super) fn poll(&mut self, screen: bool, back: u16, keys: &str) -> Result<Vec<u8>> {
        ensure!(keys.len() <= MAX_INPUT);
        let input = self.input.as_mut().context("Viewer closed")?;
        let [lo, hi] = back.to_le_bytes();
        let mut packet = Vec::with_capacity(7 + keys.len());
        packet.extend_from_slice(&[u8::from(screen), lo, hi]);
        packet.extend_from_slice(&(keys.len() as u32).to_le_bytes());
        packet.extend_from_slice(keys.as_bytes());
        input.write_all(&packet)?;
        let size = length(&mut self.output)?;
        ensure!(size <= MAX_VIEW);
        let mut pixels = vec![0; size];
        self.output.read_exact(&mut pixels)?;
        Ok(pixels)
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        drop(self.input.take());
        let _ = self.child.wait();
    }
}
