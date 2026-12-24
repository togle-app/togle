//! The connection of a pane to its program: the screen it reads, the keys it
//! sends and the size it asks for.
use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use togle_native_host::Client;
use togle_native_terminal::{Frame, Terminal};
use togle_session::{Action, Provider, Reply, ScreenView, Session, Wheel};

/// The furthest that a pane looks back.
const HISTORY: u32 = 50_000;
/// A phone or another window can type here once nobody did in this one for
/// this long. The next key takes the input back.
const REST: Duration = Duration::from_secs(15);
/// The same while another app is in front.
const REST_BEHIND: Duration = Duration::from_secs(2);

pub(crate) struct Live {
    pub(crate) client: Client,
    endpoint: PathBuf,
    pub(crate) session: u64,
    pub(crate) agent_pid: Option<u32>,
    /// The agent whose own terminal this is.
    agent: Option<Provider>,
    pub(super) output: u64,
    pub(super) revision: Option<u64>,
    pub(crate) host_screen: bool,
    pub(super) history_rows: u32,
    /// How many rows above the live screen the host still has. An earlier
    /// host does not say it.
    kept: Option<u64>,
    /// The size that this pane asked for.
    pub(crate) grid: Option<(u16, u16)>,
    /// The size of the last screen.
    shown: Option<(u16, u16)>,
    pub(crate) input: Option<u64>,
    /// When someone last typed here.
    typed: Option<Instant>,
    /// Someone goes on with the agent in a terminal of their own.
    pub(crate) handed_back: bool,
    /// Typed words that the program did not take yet.
    outbox: String,
    pub(crate) ended: bool,
    /// Comes with each screen of a host that packs them. Such a host also
    /// takes large sizes.
    pub(super) view: Option<ScreenView>,
}

impl Live {
    pub(super) fn connect(endpoint: &Path, session: &Session) -> Result<Self> {
        Ok(Self {
            client: Client::connect(endpoint)?,
            endpoint: endpoint.to_owned(),
            session: session.id,
            agent_pid: (session.agent_item() && session.cli.is_some()).then_some(session.pid),
            agent: session.cli.as_ref().map(|cli| cli.provider),
            output: 0,
            revision: None,
            host_screen: true,
            history_rows: 0,
            kept: None,
            grid: None,
            shown: None,
            input: None,
            typed: None,
            handed_back: false,
            outbox: String::new(),
            ended: false,
            view: None,
        })
    }

    /// Starts over with the same program after the connection ended.
    pub(super) fn reconnect(&mut self) -> Result<()> {
        self.client = Client::connect(&self.endpoint)?;
        self.output = 0;
        self.revision = None;
        self.host_screen = true;
        self.grid = None;
        self.input = None;
        self.outbox.clear();
        self.view = None;
        Ok(())
    }

    /// Returns the screen when it changed.
    pub(super) fn refresh(&mut self, terminal: &mut Terminal) -> Result<Option<Frame>> {
        if self.ended && (!self.host_screen || self.revision.is_some()) {
            return Ok(None);
        }
        if self.host_screen {
            if let Some(changed) = self.screen(true)? {
                return Ok(changed);
            }
            self.host_screen = false;
        }
        let Reply::Output(output) = self.client.call(Action::Read {
            session: self.session,
            after: self.output,
        })?
        else {
            bail!("Could not read terminal output")
        };
        if output.start != self.output {
            bail!("This session exceeded its retained output. A fresh screen is required.");
        }
        self.output = output.next;
        self.end(output.exit_code.is_some());
        terminal.write(&output.bytes);
        if output.bytes.is_empty() {
            return Ok(None);
        }
        terminal.frame().map(Some)
    }

    /// None when the host has no screen of its own.
    fn screen(&mut self, follow: bool) -> Result<Option<Option<Frame>>> {
        let reply = self.client.call(Action::Screen {
            session: self.session,
            revision: self.revision,
            history_rows: self.history_rows,
            packed: true,
        })?;
        let mut screen = match reply {
            Reply::Screen(screen) => screen,
            Reply::ScreenUnavailable => return Ok(None),
            Reply::Error(error) if error == "Ghostty renderer is busy" => return Ok(Some(None)),
            Reply::Error(error) => bail!("{error}"),
            _ => bail!("Could not read the host terminal screen"),
        };
        self.revision = Some(screen.revision);
        self.history_rows = screen.history_rows;
        self.kept = screen.kept;
        self.end(screen.exit_code.is_some());
        let frame = screen.picture()?;
        if let Some(frame) = &frame {
            let columns = frame.rows.first().map_or(0, Vec::len);
            self.shown = Some((columns as u16, frame.rows.len() as u16));
        }
        let before = self.view.as_ref().map(|view| view.scrolled);
        if let Some(mut view) = screen.view {
            if let Some(agent) = self.agent {
                // A host that counts these lines also knows the wheel.
                let said = self.kept.map(|_| view.wheel);
                view.wheel = Wheel::of_agent(agent, said, view.scrolled);
            }
            // New lines push the ones a person reads further back.
            let more = before.map_or(0, |before| view.scrolled.saturating_sub(before));
            self.view = Some(view);
            if follow && more > 0 && self.history_rows > 0 {
                self.history(
                    self.history_rows
                        .saturating_add(more.min(u64::from(HISTORY)) as u32),
                );
                return self.screen(false);
            }
        }
        Ok(Some(frame))
    }

    fn end(&mut self, ended: bool) {
        self.ended = ended;
        if ended {
            self.input = None;
            self.outbox.clear();
        }
    }

    /// Whether the host takes sizes above 150 by 32.
    pub(super) fn large(&self) -> bool {
        self.view.is_some()
    }

    /// Older hosts imply a wheel for some agents, but never imply clicks.
    pub(super) fn reports_mouse(&self) -> bool {
        self.kept.is_some()
            && self.view.as_ref().is_some_and(|view| {
                matches!(
                    view.wheel,
                    Wheel::Mouse | Wheel::MouseBytes | Wheel::Claude | Wheel::Codex
                )
            })
    }

    pub(super) fn refresh_after(&self) -> Duration {
        // Fetch the program's echo on the next frame during interaction.
        // Quiet panes can wait without tying up the UI thread.
        if self.sending()
            || self
                .typed
                .is_some_and(|at| at.elapsed() < Duration::from_millis(180))
        {
            Duration::from_millis(10)
        } else {
            Duration::from_millis(40)
        }
    }

    pub(crate) fn release(&mut self) -> Result<()> {
        self.input = None;
        self.outbox.clear();
        // Another viewer can give the program its own size from now on.
        self.grid = None;
        match self.client.call(Action::Release {
            session: self.session,
        })? {
            Reply::Ok => Ok(()),
            Reply::Error(error) => bail!("{error}"),
            _ => bail!("Could not release input"),
        }
    }

    pub(super) fn sending(&self) -> bool {
        !self.outbox.is_empty()
    }

    /// Someone types here now. Another window or a terminal can be first.
    pub(super) fn take_keyboard(&mut self) -> Result<()> {
        if self.input.is_none() {
            self.take_input()?;
        }
        self.typed = Some(Instant::now());
        Ok(())
    }

    /// Adds words for the program. Returns a note of the host about them.
    pub(super) fn send(&mut self, words: &str) -> Result<Option<String>> {
        self.outbox.push_str(words);
        self.flush()
    }

    /// Lets others type once nobody does here. `front` says that this app has
    /// the keyboard.
    pub(super) fn rest(&mut self, front: bool) {
        let quiet = if front { REST } else { REST_BEHIND };
        if self.input.is_some()
            && self.outbox.is_empty()
            && self.typed.is_none_or(|at| at.elapsed() >= quiet)
        {
            // The program keeps the size that it has from here.
            let grid = self.grid;
            let _ = self.release();
            self.grid = grid;
        }
    }

    /// Long words go in pieces, as fast as the program takes them.
    pub(super) fn flush(&mut self) -> Result<Option<String>> {
        let mut note = None;
        while !self.outbox.is_empty() {
            // An error leaves the pane without input. It must be taken again.
            let Some(sequence) = self.input.take() else {
                self.outbox.clear();
                break;
            };
            let end = super::piece(&self.outbox);
            let reply = self.client.call(Action::Input {
                session: self.session,
                sequence,
                bytes: self.outbox.as_bytes()[..end].to_vec(),
            });
            match reply {
                Ok(Reply::Queued) => {}
                Ok(Reply::InputNotice(text)) => note = Some(text),
                Ok(Reply::Error(error)) if error == "Terminal input queue is full" => {
                    // The same words go again with the next refresh.
                    self.input = Some(sequence);
                    break;
                }
                reply => {
                    self.outbox.clear();
                    match reply? {
                        Reply::Error(error) => bail!("{error}"),
                        _ => bail!("Could not confirm terminal input"),
                    }
                }
            }
            self.input = Some(sequence + 1);
            self.outbox.drain(..end);
        }
        Ok(note)
    }

    pub(crate) fn finish_agent(&mut self, pid: u32) -> Result<()> {
        let temporary_input = self.input.is_none();
        if temporary_input {
            self.take_input()?;
        }
        let sequence = self
            .input
            .context("Take input on the agent terminal first")?;
        let result = self.client.call(Action::FinishAgent {
            session: self.session,
            pid,
            sequence,
        });
        if matches!(result, Ok(Reply::Queued)) {
            self.input = Some(sequence + 1);
        }
        if temporary_input {
            let _ = self.release();
        }
        match result? {
            Reply::Queued => Ok(()),
            Reply::Error(error) => bail!("{error}"),
            _ => bail!("Could not confirm the agent exit"),
        }
    }

    /// Asks once for each size. Another window can choose its own afterwards,
    /// until someone types here again.
    pub(super) fn resize(&mut self, cols: u16, rows: u16) -> Result<()> {
        if self.handed_back || self.grid == Some((cols, rows)) {
            return Ok(());
        }
        let first = self.input.is_none();
        self.grid = Some((cols, rows));
        if self.shown == self.grid {
            return Ok(());
        }
        // Someone else types there now, and keeps their size.
        if first && self.take_input().is_err() {
            self.grid = Some((cols, rows));
            return Ok(());
        }
        self.grid = Some((cols, rows));
        match self.client.call(Action::Resize {
            session: self.session,
            cols,
            rows,
        })? {
            Reply::Ok => Ok(()),
            Reply::Error(error) => bail!("{error}"),
            _ => bail!("Could not resize the terminal"),
        }
    }

    /// How many rows above the live screen can be read. For an earlier host
    /// these are all that scrolled out.
    pub(super) fn above(&self) -> Option<u64> {
        let scrolled = self.view.as_ref()?.scrolled;
        Some(self.kept.unwrap_or(scrolled))
    }

    pub(super) fn history(&mut self, rows: u32) {
        let rows = rows.min(HISTORY);
        if self.history_rows != rows {
            self.history_rows = rows;
            self.revision = None;
        }
    }

    /// The line at the top of a pane that looks back, counted from the first.
    pub(super) fn top_line(&self) -> Option<u64> {
        let view = self.view.as_ref()?;
        let back = u64::from(self.history_rows);
        (back > 0).then(|| view.scrolled.saturating_sub(back))
    }

    /// Looks back to a line again, as far as the program printed it.
    pub(super) fn look_back_to(&mut self, line: u64) {
        if let Some(view) = &self.view {
            let back = view.scrolled.saturating_sub(line).min(u64::from(HISTORY));
            self.history(back as u32);
        }
    }

    pub(crate) fn stop(&mut self) -> Result<()> {
        let temporary_input = self.input.is_none();
        if temporary_input {
            self.take_input()?;
        }
        let result = match self.client.call(Action::Stop {
            session: self.session,
        }) {
            Ok(Reply::Ok) => Ok(()),
            Ok(Reply::Error(error)) => Err(anyhow::anyhow!("{error}")),
            Ok(_) => Err(anyhow::anyhow!("Could not close the shell pane")),
            Err(error) => Err(error.into()),
        };
        if temporary_input && result.is_err() {
            let _ = self.release();
        }
        result
    }
}
