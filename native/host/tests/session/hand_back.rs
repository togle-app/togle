//! End-to-end coverage of the external terminal viewer through the native
//! PTY implementation on each desktop OS, including Windows ConPTY.
use super::{Action, Client, Reply, Session, until};
use portable_pty::{CommandBuilder, PtySize, native_pty_system};
use std::{
    io::{Read, Write},
    path::Path,
    thread,
};

pub(super) fn verify(
    client: &mut Client,
    endpoint: &Path,
    master: &Session,
    shell: &Session,
) -> anyhow::Result<()> {
    let session = master.id;
    let pid = master.pid;
    let claim = || Action::AttachAgent { session, pid };
    assert!(matches!(
        client.call(Action::AttachAgent {
            session,
            pid: pid.wrapping_add(1)
        })?,
        Reply::Error(_)
    ));
    assert!(matches!(
        client.call(Action::AttachAgent {
            session: shell.id,
            pid: shell.pid
        })?,
        Reply::Error(_)
    ));
    let mut other = Client::connect(endpoint)?;
    assert!(matches!(
        client.call(Action::Acquire { session })?,
        Reply::Acquired { .. }
    ));
    assert!(matches!(other.call(claim())?, Reply::Error(_)));
    assert!(matches!(
        other.call(Action::HandBackAgent { session, pid })?,
        Reply::Error(_)
    ));
    let Reply::AttachProgram(program) = client.call(Action::HandBackAgent { session, pid })? else {
        anyhow::bail!("Could not hand the agent back");
    };
    assert_eq!(
        program.canonicalize()?,
        Path::new(env!("CARGO_BIN_EXE_togle-native-host")).canonicalize()?
    );
    if std::env::var_os("TOGLE_GHOSTTY_VT").is_none() {
        assert!(matches!(other.call(claim())?, Reply::Acquired { .. }));
        assert!(matches!(
            other.call(Action::Release { session })?,
            Reply::Ok
        ));
        return Ok(());
    }
    let pty = native_pty_system().openpty(PtySize {
        rows: 25,
        cols: 96,
        ..Default::default()
    })?;
    let mut command = CommandBuilder::new(program);
    command.arg(endpoint);
    command.args(["attach", &session.to_string(), &pid.to_string()]);
    let mut viewer = pty.slave.spawn_command(command)?;
    drop(pty.slave);
    let mut reader = pty.master.try_clone_reader()?;
    let mut writer = pty.master.take_writer()?;
    // ConPTY requests the cursor location before launching the child. Run
    // the actual VT decoder to answer it and assert what the user would see.
    let library = std::env::var_os("TOGLE_GHOSTTY_VT").unwrap();
    let mut terminal =
        unsafe { togle_native_ghostty::Terminal::load(Path::new(&library), 96, 25) }?;
    terminal.enable_replies()?;
    let (send, recv) = std::sync::mpsc::sync_channel(16);
    thread::spawn(move || {
        let mut buffer = [0; 4096];
        while let Ok(len) = reader.read(&mut buffer) {
            if len == 0 || send.send(buffer[..len].to_vec()).is_err() {
                break;
            }
        }
    });
    let mut wait_for = |writer: &mut dyn Write, text: &str| -> anyhow::Result<()> {
        let started = std::time::Instant::now();
        loop {
            if let Ok(bytes) = recv.recv_timeout(std::time::Duration::from_millis(100)) {
                terminal.write(&bytes);
                let replies = terminal.take_replies();
                if !replies.is_empty() {
                    writer.write_all(&replies)?;
                    writer.flush()?;
                }
            }
            let frame = terminal.frame()?;
            let visible = frame
                .rows
                .iter()
                .map(|row| {
                    row.iter()
                        .map(|cell| cell.text.as_str())
                        .collect::<String>()
                })
                .collect::<Vec<_>>();
            if visible.iter().any(|line| line.contains(text)) {
                return Ok(());
            }
            if started.elapsed().as_secs() >= 10 || viewer.try_wait()?.is_some() {
                let lines: Vec<_> = visible
                    .iter()
                    .map(|row| row.trim_end())
                    .filter(|line| !line.is_empty())
                    .collect();
                anyhow::bail!("Viewer did not draw {text:?}. Last screen: {lines:?}")
            }
        }
    };
    wait_for(&mut *writer, "Ctrl+]")?;
    // Ordinary typing stays open to concurrent clients; hand-back attach remains exclusive.
    assert!(matches!(client.call(claim())?, Reply::Error(_)));
    assert!(matches!(
        client.call(Action::HandBackAgent { session, pid })?,
        Reply::Error(_)
    ));
    writer.write_all(b"from-external-window\r")?;
    writer.flush()?;
    wait_for(&mut *writer, "CLI received from-external-window")?;
    // An edited command must be caught before the next repaint. The
    // following detach may share the final read with a second command.
    writer.write_all(b"/reume\x1b[D\x1b[D\x1b[Ds\r")?;
    writer.flush()?;
    wait_for(&mut *writer, "/resume would change")?;
    writer.write_all(b"/quit\r\x1d")?;
    writer.flush()?;
    assert!(until(|| viewer.try_wait().unwrap()).success());
    assert!(matches!(other.call(claim())?, Reply::Acquired { .. }));
    assert!(matches!(
        other.call(Action::Release { session })?,
        Reply::Ok
    ));
    let rows = super::list(client);
    for original in [master, shell] {
        assert!(
            rows.iter()
                .any(|row| row.id == original.id && row.pid == original.pid && !row.ended)
        );
    }
    Ok(())
}
