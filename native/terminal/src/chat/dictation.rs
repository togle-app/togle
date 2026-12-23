//! Holding F9 records a reply. The words go into the box, and the person
//! reads them before sending.
use super::ChatPanel;
use eframe::egui::{Event, Key, Ui};
use std::time::{Duration, Instant};
use togle_native_host::Client;
use togle_session::{Action, Reply};

pub(super) struct Dictation {
    held: bool,
    checked: Instant,
}

impl ChatPanel {
    pub(super) fn drop_dictation(&mut self, client: &mut Client, session: u64) {
        if let Some(state) = &mut self.dictation
            && state.held
        {
            state.held = false;
            let _ = client.call(Action::FinishDictation {
                session,
                transcribe: false,
            });
        }
    }

    pub(super) fn dictation_line(&self) -> Option<&'static str> {
        let state = self.dictation.as_ref()?;
        Some(if state.held {
            "Recording. Release F9 to transcribe."
        } else {
            "Finishing dictation…"
        })
    }

    pub(super) fn poll_dictation(&mut self, ui: &Ui, client: &mut Client, session: u64) {
        let (focused, press, release) = ui.input(|input| {
            let press = input.events.iter().any(|event| {
                matches!(
                    event,
                    Event::Key {
                        key: Key::F9,
                        pressed: true,
                        repeat: false,
                        ..
                    }
                )
            });
            (input.focused, press, input.key_released(Key::F9))
        });
        if !focused {
            self.drop_dictation(client, session);
        }
        let accepts = self
            .view
            .as_ref()
            .is_some_and(|view| view.queue.accepts && !view.disconnected);
        let operation = match &mut self.dictation {
            Some(state) if state.held && release => {
                state.held = false;
                Action::FinishDictation {
                    session,
                    transcribe: focused,
                }
            }
            Some(state) if state.checked.elapsed() >= Duration::from_millis(250) => {
                state.checked = Instant::now();
                Action::Dictation { session }
            }
            None if focused && press && !release && accepts => {
                self.dictation = Some(Dictation {
                    held: true,
                    checked: Instant::now(),
                });
                Action::StartDictation { session }
            }
            _ => return,
        };
        match client.call(operation) {
            Ok(Reply::Dictation { busy, text }) => {
                if !busy {
                    self.dictation = None;
                }
                if let Some(text) = text.filter(|text| !text.trim().is_empty()) {
                    self.dictated(client, session, text.trim());
                }
            }
            Ok(Reply::Error(error)) => {
                self.error = Some(error);
                self.dictation = None;
            }
            _ => {
                self.error = Some("Dictation disconnected.".into());
                self.dictation = None;
            }
        }
    }

    fn dictated(&mut self, client: &mut Client, session: u64, text: &str) {
        let draft = &mut self.draft.text;
        if !draft.is_empty() && !draft.ends_with(char::is_whitespace) {
            draft.push(' ');
        }
        draft.push_str(text);
        if !self.save_draft(client, session, self.draft.version) {
            self.error = Some("The draft changed. Review the dictated text before saving.".into());
        }
    }
}
