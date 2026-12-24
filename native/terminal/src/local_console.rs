//! Follow one already-running Windows terminal. The screen and keys travel
//! only between this desktop and its viewer. This never starts an agent.
mod frame;
mod protocol;
mod windows;

use crate::{
    terminal_layout,
    terminal_pane::{Look, Screen, latest},
};
use anyhow::Result;
use eframe::egui::{Context, Ui};
use std::{
    sync::mpsc::{self, Receiver, SyncSender, TryRecvError},
    time::{Duration, Instant},
};
use togle_native_host::Client;
use togle_session::{Provider, ScreenView, Session};

pub(crate) use protocol::follow;

pub(crate) fn reply(draft: &str, files: &[std::path::PathBuf]) -> Result<String> {
    let mut text = draft.trim().to_owned();
    for file in files {
        if !text.is_empty() {
            text.push(' ');
        }
        text += &togle_native_terminal::keyboard::path_words(file)?;
    }
    let mut keys = togle_native_terminal::keyboard::paste(&text, true);
    anyhow::ensure!(!keys.is_empty(), "Enter a message.");
    keys.push('\r');
    Ok(keys)
}

struct Poll {
    screen: bool,
    back: u16,
    keys: String,
    submitted: bool,
}

struct Answer {
    view: Option<frame::View>,
    /// How far back this screen was asked for.
    back: u16,
    submitted: bool,
}

struct Reader {
    ask: SyncSender<Poll>,
    answers: Receiver<Answer>,
    polling: bool,
    last: Instant,
    last_back: u16,
}

impl Reader {
    fn start(ctx: &Context, client: &Client, id: u64) -> Result<Self> {
        let endpoint = client.endpoint().to_owned();
        let ctx = ctx.clone();
        let (ask, work) = mpsc::sync_channel::<Poll>(24);
        let (reply, answers) = mpsc::channel();
        std::thread::Builder::new()
            .name("togle-console".into())
            .spawn(move || {
                let run = || -> Result<()> {
                    let mut connection = None;
                    loop {
                        // A hidden page stops polling. Detach its helper, then
                        // recheck ownership before displaying or typing again.
                        let request = match work.recv_timeout(Duration::from_secs(8)) {
                            Ok(request) => request,
                            Err(mpsc::RecvTimeoutError::Timeout) => {
                                drop(connection.take());
                                let Ok(request) = work.recv() else {
                                    break;
                                };
                                request
                            }
                            Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        };
                        if connection.is_none() {
                            connection = Some(protocol::Connection::open(&endpoint, id)?);
                        }
                        let active = connection.as_mut().expect("verified connection");
                        let bytes = active.poll(request.screen, request.back, &request.keys)?;
                        let view = (!bytes.is_empty())
                            .then(|| frame::decode(&bytes))
                            .transpose()?;
                        let repaint = view.is_some() || request.submitted || !request.screen;
                        reply.send(Answer {
                            view,
                            back: request.back,
                            submitted: request.submitted,
                        })?;
                        if repaint {
                            ctx.request_repaint();
                        }
                    }
                    Ok(())
                };
                let _ = run();
                drop(reply);
                ctx.request_repaint();
            })?;
        Ok(Self {
            ask,
            answers,
            polling: false,
            last: Instant::now(),
            last_back: 0,
        })
    }
}

#[derive(Default)]
pub(crate) struct LocalConsole {
    session: u64,
    reader: Option<Reader>,
    screen: Screen,
    ready: bool,
    failed: bool,
    history: u16,
    back: u16,
    pub message: Option<String>,
    pub sending: bool,
    pub draft: String,
    pub files: Vec<std::path::PathBuf>,
    pub released: bool,
    /// Someone chose this agent and types next.
    pub focus: bool,
}

impl LocalConsole {
    pub fn ready(&self) -> bool {
        self.ready && !self.failed && !self.released
    }

    pub fn follows(&self) -> bool {
        self.reader.is_some() && !self.failed && !self.released
    }

    pub fn unfinished(&self) -> bool {
        self.sending || !self.draft.is_empty() || !self.files.is_empty()
    }

    pub fn retry(&mut self, ui: &mut Ui) {
        if self.failed && ui.button("Reconnect to original terminal").clicked() {
            self.failed = false;
            self.message = None;
            ui.ctx().request_repaint();
        }
    }

    /// A task checks liveness only. The actual console buffer is requested
    /// only while the user is on the terminal page.
    pub fn update(&mut self, ctx: &Context, client: &Client, session: &Session, screen: bool) {
        let outside = session.elsewhere()
            && session.agent_item()
            && session.ended
            && session
                .cli
                .as_ref()
                .is_some_and(|cli| cli.provider == Provider::Codex);
        if self.session != session.id {
            *self = Self {
                session: session.id,
                focus: self.focus,
                ..Self::default()
            };
        }
        if !outside || self.released {
            self.reader = None;
            self.ready = false;
            self.failed = false;
            self.screen = Screen::default();
            return;
        }
        if self.failed {
            return;
        }
        if self.reader.is_none() {
            self.reader = Reader::start(ctx, client, session.id).ok();
        }
        let Some(reader) = &mut self.reader else {
            self.failed = true;
            return;
        };
        loop {
            match reader.answers.try_recv() {
                Ok(answer) => {
                    self.ready = true;
                    reader.polling = false;
                    if answer.submitted {
                        self.sending = false;
                        self.draft.clear();
                        self.files.clear();
                        self.message = None;
                    }
                    if let Some(view) = answer.view {
                        self.history = view.history;
                        if self.back != answer.back {
                            // The reader moved again while this page was in flight.
                            // Don't briefly paint it over a newer position.
                            continue;
                        }
                        self.back = view.offset;
                        self.screen.set(
                            view.frame,
                            ScreenView {
                                pastes: true,
                                ..Default::default()
                            },
                        );
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.reader = None;
                    self.failed = true;
                    self.ready = false;
                    self.sending = false;
                    self.screen = Screen::default();
                    self.message =
                        Some("Lost the original terminal. Check it before sending again.".into());
                    return;
                }
            }
        }
        let delay = if !screen {
            1500
        } else if ctx.input(|i| i.focused) {
            32
        } else {
            220
        };
        let every = Duration::from_millis(delay);
        let moved = screen && reader.last_back != self.back;
        if !reader.polling && (!self.ready || moved || reader.last.elapsed() >= every) {
            let request = Poll {
                screen,
                back: self.back,
                keys: String::new(),
                submitted: false,
            };
            if reader.ask.try_send(request).is_ok() {
                reader.polling = true;
                reader.last_back = self.back;
                reader.last = Instant::now();
            }
        }
        if !reader.polling || screen {
            ctx.request_repaint_after(every);
        }
    }

    pub fn send(&mut self, keys: String, submitted: bool) {
        if !self.ready() || self.sending || keys.is_empty() {
            return;
        }
        let Some(reader) = &self.reader else { return };
        self.back = 0;
        let request = Poll {
            screen: self.screen.frame.is_some(),
            back: 0,
            keys,
            submitted,
        };
        if request.keys.len() > 1024 * 1024 || reader.ask.try_send(request).is_err() {
            self.message = Some(
                "The terminal could not accept the input. Check the text and try again.".into(),
            );
        } else {
            self.sending = submitted;
            self.message = None;
        }
    }

    pub fn show(&mut self, ui: &mut Ui, title: &str) {
        if let Some(message) = &self.message {
            ui.label(message);
        }
        let rect = ui.available_rect_before_wrap();
        let mut pane =
            terminal_layout::pane_ui(ui, ("original-console", self.session), rect, Some(false));
        let header = terminal_layout::pane_header(&mut pane, title, None, None, None);
        if self.screen.frame.is_none() {
            pane.centered_and_justified(|ui| ui.weak("Opening the original terminal…"));
            return;
        }
        let touched = self.screen.show(
            &mut pane,
            &Look {
                title,
                fit: true,
                follows: false,
                writable: true,
                back: self.back.into(),
                above: Some(self.history.into()),
                focus: header.focus,
                quiet: false,
                files: Some(true),
                away: false,
            },
        );
        if std::mem::take(&mut self.focus) || touched.response.clicked() {
            touched.response.request_focus();
        }
        if touched.scroll != 0 {
            self.back =
                (i32::from(self.back) + touched.scroll).clamp(0, i32::from(self.history)) as u16;
        }
        let id = pane.id().with("terminal-latest");
        if self.back > 0 && latest(&mut pane, rect, id) {
            self.back = 0;
            touched.response.request_focus();
            ui.ctx().request_repaint();
        }
        let mut words = touched.words;
        if let Some(files) = touched.files {
            match files.line() {
                Ok(text) => {
                    words += &togle_native_terminal::keyboard::paste(&text, true);
                    touched.response.request_focus();
                }
                Err(error) => self
                    .screen
                    .note("Couldn’t attach the file.", error.to_string()),
            }
        }
        self.send(words, false);
    }
}
