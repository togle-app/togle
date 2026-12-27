//! A viewer is a child of this window. Its only transport is a pair of
//! anonymous pipes owned by that window. Closing either end releases it.
use super::{
    proof::{Owner, Proof, Proven},
    windows::Attached,
};
use anyhow::{Context, Result, ensure};
use std::{
    fs::File,
    io::{self, Read, Write},
    os::windows::{io::AsHandle, process::CommandExt},
    path::Path,
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
};
use togle_native_host::Client;
use togle_session::{Action, Reply};
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

const MAX_INPUT: usize = 1024 * 1024;
const MAX_VIEW: usize = super::frame::HEADER + 1024 * 512 * 4;

/// The terminal of another program.
pub(super) trait Terminal {
    fn check(&self) -> Result<()>;
    fn read(&self, back: u16, pixels: &mut Vec<u8>) -> Result<()>;
    /// Types into it. Only a proof that is made for that allows it.
    fn write(&mut self, proven: Proven, keys: &str) -> Result<()>;
}

fn identity(client: &mut Client, session: u64) -> Result<Owner> {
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
    let mut proof = Proof::new(|| identity(&mut client, session))?;
    let (pid, started) = proof.owner();
    let view = Attached::open(pid, started)?;
    serve(&mut input, &mut output, &mut proof, view)
}

fn serve(
    input: &mut impl Read,
    output: &mut impl Write,
    proof: &mut Proof<impl FnMut() -> Result<Owner>>,
    mut view: impl Terminal,
) -> Result<()> {
    let (mut previous, mut pixels) = (Vec::new(), Vec::new());
    let mut request = [0; 3];
    while input.read_exact(&mut request).is_ok() {
        let size = length(input)?;
        ensure!(size <= MAX_INPUT);
        let mut keys = vec![0; size];
        input.read_exact(&mut keys)?;
        if size > 0 {
            view.write(proof.for_input()?, std::str::from_utf8(&keys)?)?;
        } else {
            proof.for_display()?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        cell::{Cell, RefCell},
        io::Cursor,
    };

    const P: Owner = (7, 70);
    const Q: Owner = (8, 80);

    /// What each terminal got, by its program.
    type Typed = RefCell<Vec<(Owner, String)>>;

    struct Pretend<'a>(Owner, &'a Typed);

    impl Terminal for Pretend<'_> {
        fn check(&self) -> Result<()> {
            Ok(())
        }

        fn read(&self, _: u16, pixels: &mut Vec<u8>) -> Result<()> {
            pixels.push(1);
            Ok(())
        }

        fn write(&mut self, proven: Proven, keys: &str) -> Result<()> {
            ensure!(proven.owner() == self.0);
            self.1.borrow_mut().push((self.0, keys.to_owned()));
            Ok(())
        }
    }

    fn packet(screen: bool, keys: &str) -> Vec<u8> {
        let mut packet = vec![u8::from(screen), 0, 0];
        packet.extend_from_slice(&(keys.len() as u32).to_le_bytes());
        packet.extend_from_slice(keys.as_bytes());
        packet
    }

    #[test]
    fn no_key_reaches_a_terminal_whose_conversation_went_away() -> Result<()> {
        // It went to another program, or the program got a second one.
        for next in [Some(Q), None] {
            let owner = Cell::new(Some(P));
            let typed = Typed::default();
            let ask = || owner.get().context("Not one terminal");
            let mut proof = Proof::new(ask)?;
            let send = |proof: &mut Proof<_>, packets: &[Vec<u8>]| {
                let mut shown = Vec::new();
                let done = serve(
                    &mut Cursor::new(packets.concat()),
                    &mut shown,
                    proof,
                    Pretend(P, &typed),
                );
                (done.is_ok(), shown.len())
            };
            assert_eq!(send(&mut proof, &[packet(false, "a")]), (true, 4));
            owner.set(next);
            proof.later(super::super::proof::BURST);
            // The screen goes on for now. The keys ask, and nothing after
            // them is read any more.
            let packets = [packet(true, ""), packet(false, "b"), packet(false, "c")];
            assert_eq!(send(&mut proof, &packets), (false, 5));
            assert_eq!(*typed.borrow(), [(P, "a".to_owned())]);
        }
        Ok(())
    }
}
