//! Follow one already-running Windows terminal. The screen and keys travel
//! only between this desktop and its viewer. This never starts an agent.
mod frame;
mod proof;
mod protocol;
mod reader;
mod windows;

use crate::notes::{self, Tone};
use crate::{
    terminal_layout,
    terminal_pane::{Look, Screen, bar, latest, pad},
};
use anyhow::Result;
use eframe::egui::{Context, Ui};
use reader::Reader;
use std::sync::mpsc::TryRecvError;
use togle_native_host::Client;
use togle_native_terminal::{pages::terminal::Connection, ui::SessionStatus, view::Look as Style};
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

#[derive(Default)]
pub(crate) struct LocalConsole {
    session: u64,
    reader: Option<Reader>,
    screen: Screen,
    ready: bool,
    failed: bool,
    lost_connection: bool,
    history: u16,
    back: u16,
    /// The same for the screen that is here.
    shown: u16,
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
        self.reader.is_some() && self.ready()
    }

    pub fn unfinished(&self) -> bool {
        self.sending || !self.draft.is_empty() || !self.files.is_empty()
    }

    /// Someone still chooses files for its terminal.
    pub fn chooses(&self) -> bool {
        self.screen.chooses()
    }

    /// Files that go with the reply, `most` of them.
    pub fn attach(&mut self, files: impl IntoIterator<Item = std::path::PathBuf>, most: usize) {
        for file in files {
            if self.files.len() < most && !self.files.contains(&file) {
                self.files.push(file);
            }
        }
    }

    pub fn pause(&mut self) {
        if let Some(reader) = &mut self.reader {
            reader.pause();
        }
    }

    fn detach(&mut self) {
        self.reader = None;
        self.ready = false;
        self.history = 0;
        self.back = 0;
        self.screen = Screen::default();
        // The old reader can no longer confirm delivery. Keep the draft,
        // including its files, and never replay it on the next connection.
        if std::mem::take(&mut self.sending) {
            self.message = Some("The terminal changed. Check it before sending again.".into());
        }
    }

    pub fn can_retry(&self) -> bool {
        self.failed && self.lost_connection && !self.released
    }

    fn lost(&mut self) {
        // Failing to prove ownership on the first poll is a read-only
        // conversation, not a broken connection.
        self.lost_connection = self.ready;
        self.detach();
        self.failed = true;
    }

    fn eligible(session: &Session) -> bool {
        session.outside == Some(togle_session::Outside::Terminal)
            && session.agent_item()
            && session.ended
            && session
                .cli
                .as_ref()
                .is_some_and(|cli| cli.provider == Provider::Codex)
    }

    pub fn retry(&mut self, ui: &mut Ui) {
        let again = [(Style::Text, "Reconnect", ())];
        let words = "The connection to the original terminal ended.";
        if self.can_retry() && notes::line(ui, Tone::Warn, words, again).is_some() {
            self.lost_connection = false;
            self.failed = false;
            self.message = None;
            ui.ctx().request_repaint();
        }
    }

    /// A task checks liveness only. The actual console buffer is requested
    /// only while the user is on the terminal page.
    pub fn update(&mut self, ctx: &Context, client: &Client, session: &Session, screen: bool) {
        let outside = Self::eligible(session);
        if self.session != session.id {
            *self = Self {
                session: session.id,
                focus: self.focus,
                ..Self::default()
            };
        }
        if !outside || self.released {
            if self.reader.is_some() || self.sending {
                self.detach();
            }
            self.failed = false;
            self.lost_connection = false;
            return;
        }
        if self.failed {
            return;
        }
        if self
            .reader
            .as_ref()
            .is_some_and(|reader| !reader.matches(client, session.pid))
        {
            self.detach();
        }
        if self.reader.is_none() {
            self.reader = Reader::start(ctx, client, session.id, session.pid).ok();
        }
        let Some(reader) = &mut self.reader else {
            self.failed = true;
            return;
        };
        loop {
            match reader.receive() {
                Ok(answer) => {
                    self.ready = true;
                    if answer.submitted {
                        self.sending = false;
                        self.draft.clear();
                        self.files.clear();
                        self.message = None;
                    }
                    if let Some(view) = answer.view {
                        if self.back != answer.back {
                            // The reader moved again while this page was in flight.
                            // Don't briefly paint it over a newer position.
                            continue;
                        }
                        self.history = view.history;
                        self.back = view.offset;
                        self.shown = view.offset;
                        self.screen.set(
                            view.frame,
                            ScreenView {
                                pastes: true,
                                scrolled: view.history.into(),
                                ..Default::default()
                            },
                        );
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.lost();
                    return;
                }
            }
        }
        reader.observe(ctx, screen, self.back);
    }

    pub fn send(&mut self, keys: String, submitted: bool) {
        if !self.ready() || self.sending || keys.is_empty() {
            return;
        }
        let Some(reader) = &self.reader else { return };
        if keys.len() > 1024 * 1024 || !reader.send(keys, submitted) {
            self.message = Some(
                "The terminal could not accept the input. Check the text and try again.".into(),
            );
        } else {
            self.back = 0;
            self.sending = submitted;
            self.message = None;
        }
    }

    pub fn show(&mut self, ui: &mut Ui, title: &str, session: &Session) {
        if let Some(message) = &self.message {
            ui.label(message);
        }
        let bounds = terminal_layout::place(ui);
        let mut pane = terminal_layout::pane_ui(ui, ("original-console", self.session), bounds);
        let controls = Some(terminal_layout::Controls::default());
        let name = terminal_layout::Title {
            text: title,
            mark: None,
            active: true,
        };
        let header = terminal_layout::pane_header(&mut pane, name, None, controls);
        let rect = pane.available_rect_before_wrap();
        self.screen.pad = pad(true);
        if header.find {
            self.screen.look_for_words(self.back.into());
            self.focus |= !self.screen.finds_words();
        }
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
                shown: self.shown.into(),
                above: Some(self.history.into()),
                focus: header.focus,
                quiet: false,
                keys_taken: false,
                files: Some(true),
                away: false,
                uploads: false,
            },
        );
        if let Some(bar) = bar(rect) {
            let connection = Connection::Live {
                state: SessionStatus::from_local(session),
                says: None,
                reads: false,
            };
            let foot = terminal_layout::foot(ui, "original-foot", bar, &connection, Some(true));
            if foot.attaches {
                self.screen.wants_files = true;
                ui.ctx().request_repaint();
            }
        }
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
                    if !touched.elsewhere {
                        touched.response.request_focus();
                    }
                }
                Err(error) => self
                    .screen
                    .note("Couldn’t attach the file.", error.to_string()),
            }
        }
        if self.back != 0 && !words.is_empty() {
            ui.ctx().request_repaint();
        }
        self.send(words, false);
    }
}

#[cfg(test)]
#[test]
fn detaching_keeps_an_unconfirmed_draft_without_leaving_the_keyboard_busy() {
    let mut console = LocalConsole {
        draft: "unsaved".into(),
        files: vec!["attached.png".into()],
        sending: true,
        ready: true,
        back: 8,
        history: 100,
        ..Default::default()
    };
    console.detach();
    assert!(!console.ready() && !console.sending && console.unfinished());
    assert_eq!((console.back, console.history), (0, 0));
    assert_eq!(console.draft, "unsaved");
    assert_eq!(console.files, [std::path::PathBuf::from("attached.png")]);
    assert!(console.message.is_some());
}

#[cfg(test)]
#[test]
fn external_readonly_reconnect_requires_a_previously_verified_terminal() {
    use togle_session::Outside;
    let mut session: Session = serde_json::from_value(serde_json::json!({
        "id": 9, "pid": 0, "folder": ".", "ended": true,
        "cli":{"id":"one", "name":"One", "provider":"codex"}
    }))
    .unwrap();
    for place in [Outside::Window, Outside::Background, Outside::Saved] {
        session.outside = Some(place);
        assert!(!LocalConsole::eligible(&session));
    }
    session.outside = Some(Outside::Terminal);
    assert!(LocalConsole::eligible(&session));
    let mut console = LocalConsole::default();
    console.lost();
    assert!(!console.ready() && !console.can_retry() && console.message.is_none());
    let mut previous = LocalConsole {
        ready: true,
        ..Default::default()
    };
    previous.lost();
    assert!(!previous.ready() && previous.can_retry());
    previous.lost();
    assert!(!previous.can_retry());
}
