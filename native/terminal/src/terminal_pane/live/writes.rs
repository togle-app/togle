//! Ordered input for one local PTY. Queue pressure is the only receipt
//! that permits retrying a write on the same sequence.
use anyhow::{Result, bail, ensure};
use std::{
    io,
    time::{Duration, Instant},
};
use togle_session::{Action, INPUT_BYTES, Reply, terminal_chunk_len};

const PER_FRAME: usize = 8;
const TIME_SLICE: Duration = Duration::from_millis(3);
// Reserve room for typing immediately after a maximum-length paste.
const CAPACITY: usize = super::super::PASTE + INPUT_BYTES;

pub(super) fn released(reply: Reply) -> Result<()> {
    match reply {
        Reply::Ok => Ok(()),
        // If ownership already lapsed, releasing it is complete. This
        // reply still rejects an input packet or a resize.
        Reply::Error(error) if error == "Acquire terminal input first" => Ok(()),
        Reply::Error(error) => bail!("{error}"),
        _ => bail!("Could not release input"),
    }
}

#[derive(Default)]
pub(super) struct Writes {
    text: String,
    sent: usize,
}

impl Writes {
    pub fn len(&self) -> usize {
        self.text.len() - self.sent
    }

    #[cfg(test)]
    pub fn append(&mut self, words: &str) -> Result<()> {
        self.enqueue(words, 0)
    }

    pub fn enqueue(&mut self, words: &str, in_flight: usize) -> Result<()> {
        let remaining = self.text.len() - self.sent;
        ensure!(
            words.len() <= CAPACITY.saturating_sub(remaining + in_flight),
            "The previous paste is still sending. Wait for it to finish and try again."
        );
        if self.sent > 0 && self.text.len() + words.len() > self.text.capacity() {
            self.text.drain(..self.sent);
            self.sent = 0;
        }
        self.text.push_str(words);
        Ok(())
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    pub fn clear(&mut self) {
        self.text.clear();
        self.sent = 0;
    }

    /// Hiding a pane should return its keyboard, but only after delivering the
    /// entire paste, including the closing bracket. A navigation event itself
    /// consumes no write budget. Subsequent frames drain the original lease.
    pub fn hide(
        &mut self,
        input: &mut Option<u64>,
        session: u64,
        advance: bool,
        mut call: impl FnMut(Action) -> io::Result<Reply>,
    ) -> Result<Option<String>> {
        let note = if advance {
            self.flush(input, |sequence, bytes| {
                call(Action::Input {
                    session,
                    sequence,
                    bytes: bytes.to_vec(),
                })
            })?
        } else {
            None
        };
        if self.is_empty() && input.take().is_some() {
            released(call(Action::Release { session })?)?;
        }
        Ok(note)
    }

    pub fn flush(
        &mut self,
        input: &mut Option<u64>,
        mut send: impl FnMut(u64, &[u8]) -> io::Result<Reply>,
    ) -> Result<Option<String>> {
        if self.is_empty() {
            return Ok(None);
        }
        let start = Instant::now();
        let mut note = None;
        for _ in 0..PER_FRAME {
            let Some(sequence) = input.take() else {
                self.clear();
                break;
            };
            let words = &self.text[self.sent..];
            let amount = terminal_chunk_len(words);
            match send(sequence, &words.as_bytes()[..amount]) {
                Ok(Reply::Queued) => {}
                Ok(Reply::InputNotice(text)) => note = Some(text),
                Ok(Reply::Error(error)) if error == "Terminal input queue is full" => {
                    *input = Some(sequence);
                    break;
                }
                reply => {
                    self.clear();
                    match reply? {
                        Reply::Error(error) => bail!("{error}"),
                        _ => bail!("Could not confirm terminal input"),
                    }
                }
            }
            *input = Some(sequence + 1);
            self.sent += amount;
            if self.sent == self.text.len() {
                self.clear();
                break;
            }
            if start.elapsed() >= TIME_SLICE {
                break;
            }
        }
        Ok(note)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_large_paste_yields_to_the_window_and_typing_stays_in_order() {
        let paste = "λ📱".repeat(100_000);
        let mut writes = Writes::default();
        let mut next = Some(27);
        let mut received = String::new();
        writes.append(&paste).unwrap();
        let mut count = 0;
        let mut accept = |sequence, bytes: &[u8]| {
            assert_eq!(sequence, 27 + count);
            count += 1;
            received.push_str(std::str::from_utf8(bytes).unwrap());
            Ok(Reply::Queued)
        };
        writes.flush(&mut next, &mut accept).unwrap();
        assert!(!writes.is_empty());
        assert!((28..=27 + PER_FRAME as u64).contains(&next.unwrap()));
        writes.append("after\r").unwrap();
        while !writes.is_empty() {
            writes.flush(&mut next, &mut accept).unwrap();
        }
        assert_eq!(received, paste + "after\r");
    }

    #[test]
    fn backpressure_retains_one_write_until_it_is_confirmed() {
        let mut writes = Writes::default();
        let mut next = Some(4);
        writes.append("hello").unwrap();
        let full = |_, _: &[u8]| Ok(Reply::Error("Terminal input queue is full".into()));
        writes.flush(&mut next, full).unwrap();
        assert_eq!(next, Some(4));
        assert!(writes.append(&"x".repeat(CAPACITY)).is_err());
        let note = writes
            .flush(&mut next, |sequence, bytes| {
                assert_eq!(sequence, 4);
                assert_eq!(bytes, b"hello");
                Ok(Reply::InputNotice("check the terminal".into()))
            })
            .unwrap();
        assert!(writes.is_empty());
        assert!(note.is_some());
        assert_eq!(next, Some(5));
    }

    #[test]
    fn hiding_after_losing_the_keyboard_does_not_disconnect_the_screen() {
        let mut writes = Writes::default();
        let mut next = Some(4);
        let lost = || Reply::Error("Acquire terminal input first".into());
        writes
            .hide(&mut next, 17, false, |action| {
                assert!(matches!(action, Action::Release { session: 17 }));
                Ok(lost())
            })
            .unwrap();
        assert!(next.is_none());
        writes.append("once").unwrap();
        assert!(writes.flush(&mut Some(4), |_, _| Ok(lost())).is_err());
        assert!(released(Reply::Error("Unknown session".into())).is_err());
    }

    #[test]
    fn a_hidden_pane_finishes_a_bracketed_paste_then_gives_back_the_keyboard_once() {
        let paste = format!("\x1b[200~{}\x1b[201~\r", "項目\r\n".repeat(20_000));
        let mut writes = Writes::default();
        let mut next = Some(8);
        let mut received = Vec::new();
        writes.append(&paste).unwrap();
        writes
            .flush(&mut next, |_, chunk| {
                received.extend_from_slice(chunk);
                Ok(Reply::Queued)
            })
            .unwrap();
        assert!(!writes.is_empty());
        writes
            .hide(&mut next, 17, false, |_| panic!("navigation sent input"))
            .unwrap();
        let mut expected = next.unwrap();
        let mut releases = 0;
        let mut full = true;
        for _ in 0..100 {
            writes
                .hide(&mut next, 17, true, |action| match action {
                    Action::Input {
                        session: 17,
                        sequence,
                        bytes,
                    } => {
                        assert_eq!(sequence, expected);
                        if std::mem::take(&mut full) {
                            return Ok(Reply::Error("Terminal input queue is full".into()));
                        }
                        expected += 1;
                        received.extend(bytes);
                        Ok(Reply::Queued)
                    }
                    Action::Release { session: 17 } => {
                        assert_eq!(received, paste.as_bytes());
                        releases += 1;
                        Ok(Reply::Ok)
                    }
                    _ => panic!("a hidden pane read output or switched writers"),
                })
                .unwrap();
        }
        assert_eq!(releases, 1);
        assert!(next.is_none() && writes.is_empty());
    }

    #[test]
    fn hiding_does_not_replay_an_unconfirmed_write_on_a_new_keyboard() {
        let mut writes = Writes::default();
        let mut next = Some(5);
        writes.append("must not replay").unwrap();
        assert!(
            writes
                .hide(
                    &mut next,
                    9,
                    true,
                    |_| Err(io::ErrorKind::BrokenPipe.into())
                )
                .is_err()
        );
        assert!(next.is_none() && writes.is_empty());
        writes
            .hide(&mut next, 9, true, |_| panic!("replayed"))
            .unwrap();
    }

    #[test]
    fn a_lost_receipt_cannot_replay_a_paste_or_its_tail() {
        let mut writes = Writes::default();
        let mut next = Some(2);
        writes.append(&"x".repeat(INPUT_BYTES + 20)).unwrap();
        let result = writes.flush(&mut next, |_, _| Err(io::ErrorKind::BrokenPipe.into()));
        assert!(result.is_err());
        assert!(next.is_none() && writes.is_empty());
        writes.append("late").unwrap();
        writes
            .flush(&mut next, |_, _| panic!("writer changed"))
            .unwrap();
        assert!(writes.is_empty());
    }
}
