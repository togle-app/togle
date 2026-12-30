//! Typed words show at once, before the other device does.
use super::Pane;
use eframe::egui;
use std::time::{Duration, Instant};
use togle_native_terminal::{Cell, Frame};

/// The rows that take the place of real ones while a frame is drawn.
#[derive(PartialEq)]
pub(super) struct Rows {
    rows: Vec<(usize, Vec<Cell>)>,
    cursor: Option<(u16, u16)>,
}

impl Rows {
    /// Puts them on the screen. The same again takes them away.
    pub(super) fn swap(&mut self, screen: &mut Option<Frame>) {
        let Some(frame) = screen else {
            return;
        };
        for (row, cells) in &mut self.rows {
            if let Some(real) = frame.rows.get_mut(*row) {
                std::mem::swap(real, cells);
            }
        }
        std::mem::swap(&mut frame.cursor, &mut self.cursor);
    }

    pub(super) fn places(&self) -> impl Iterator<Item = usize> {
        self.rows.iter().map(|(row, _)| *row)
    }
}

impl Pane {
    /// Only newly received terminal pixels can confirm a visible edit.
    pub(super) fn real(&mut self, frame_taken: Option<u64>) {
        if self.history == 0
            && let Some(frame) = &self.screen.frame
        {
            let now = Instant::now();
            self.ahead.came(frame, frame_taken, now);
            // An earlier host can only say how many bytes it has read by
            // now. It cannot tell us that this screen already shows Enter.
            self.ahead.receipt(self.live.taken, now);
        }
    }

    /// The program has had more keys. `still` says that the other device has
    /// no newer screen than the last one it sent. That says something about
    /// the letters here only when this is the screen that the person sees.
    pub(super) fn receipt(&mut self, still: bool) {
        let now = Instant::now();
        let newest = still
            && self.position() == 0
            && !self.earlier
            && !self.live.stale
            && self.decoder.target().is_none();
        if let Some(frame) = self.screen.frame.as_ref().filter(|_| newest) {
            self.ahead.still(frame, self.live.taken, now);
        }
        self.ahead.receipt(self.live.taken, now);
    }

    /// Follows the waiting words that are new. They all pass here before they
    /// go out, because the other device counts them too.
    pub(super) fn foresee(&mut self) {
        let live = self.handle.is_some()
            && !self.earlier
            && !self.read_only
            && self.history == 0
            && self.position() == 0;
        let new = &self.input[self.told..];
        if live
            && !new.is_empty()
            && let Some(frame) = &self.screen.frame
        {
            self.ahead.typed(frame, new, Instant::now());
            self.told = self.input.len();
        }
    }

    /// These words are on their way.
    pub(super) fn sent(&mut self, bytes: usize) {
        if bytes > self.told {
            self.ahead
                .sent_without_preview(bytes - self.told, Instant::now());
        }
        self.told = self.told.saturating_sub(bytes);
    }

    /// What to draw in place of real rows, and when that changes by itself.
    pub(super) fn ahead(&self) -> (Option<Rows>, Option<Duration>) {
        let live = self.history == 0 && self.position() == 0 && !self.earlier;
        let Some(frame) = self.screen.frame.as_ref().filter(|_| live) else {
            return (None, None);
        };
        let now = Instant::now();
        let rows = self.ahead.edit(frame, now).map(|edit| Rows {
            rows: edit.rows.to_vec(),
            cursor: edit.cursor,
        });
        (rows, self.ahead.changes_in(now))
    }

    /// Someone typed after the pane drew these `rows`. The new letters show in
    /// the same frame, because egui draws it a second time. That pass has no
    /// keys in it, so nothing goes out twice.
    pub(super) fn draw_again(&self, ctx: &egui::Context, rows: Option<&Rows>) {
        if self.ahead().0.as_ref() != rows {
            ctx.request_discard("a typed letter");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use togle_session::{PairedTerminalView, Rgb};

    fn prompt(words: &str) -> Frame {
        let background = Rgb(0, 0, 0);
        let row = |text: &str| {
            text.chars()
                .chain(std::iter::repeat(' '))
                .take(24)
                .map(|ch| Cell {
                    text: ch.to_string(),
                    style: Default::default(),
                    foreground: Rgb(255, 255, 255),
                    background,
                    selected: false,
                })
                .collect()
        };
        let rule = "─".repeat(24);
        Frame {
            rows: vec![
                row(&rule),
                row(&format!("› {words}")),
                row(&rule),
                row("  ? for shortcuts"),
            ],
            cursor: Some((2 + words.len() as u16, 1)),
            background,
        }
    }

    #[test]
    fn typing_before_a_live_picture_keeps_the_next_enter_receipt_aligned() {
        for taken in [4, 5] {
            let mut pane = Pane {
                handle: Some(5),
                ..Default::default()
            };
            pane.sent(4);
            pane.screen.frame = Some(prompt("test"));
            pane.real(Some(4));
            pane.input.push('\r');
            pane.foresee();
            pane.live.taken = Some(5);
            pane.screen.frame = Some(prompt(""));
            pane.real(Some(taken));
            pane.input.push_str("yes");
            pane.foresee();
            assert_eq!(pane.ahead().0.is_some(), taken == 5);
        }
    }

    #[test]
    fn only_a_screen_after_enter_allows_the_next_answer_to_show() {
        for taken in [None, Some(0), Some(1)] {
            let mut pane = Pane {
                handle: Some(5),
                ..Pane::default()
            };
            pane.screen.frame = Some(prompt("run"));
            pane.real(Some(0));
            pane.input.push('\r');
            pane.foresee();
            pane.live.taken = Some(1);
            pane.screen.frame = Some(prompt(""));
            pane.real(taken);
            pane.input.push_str("yes");
            pane.foresee();
            assert_eq!(pane.ahead().0.is_some(), taken == Some(1), "{taken:?}");
        }
    }

    #[test]
    fn a_receipt_for_enter_shows_the_next_answer_when_its_screen_is_the_one_here() {
        for (still, stale) in [(true, false), (false, false), (true, true)] {
            let mut pane = Pane {
                handle: Some(5),
                ..Pane::default()
            };
            pane.live.on = true;
            pane.screen.frame = Some(prompt("run"));
            pane.real(Some(0));
            pane.input.push('\r');
            pane.foresee();
            pane.screen.frame = Some(prompt(""));
            pane.real(Some(0));
            pane.live.stale = stale;
            let view = PairedTerminalView {
                handle: 5,
                live: true,
                taken: Some(1),
                still,
                ..Default::default()
            };
            let ctx = egui::Context::default();
            pane.accept(&ctx, Path::new("unused"), view, true).unwrap();
            pane.input.push_str("yes");
            pane.foresee();
            assert_eq!(pane.ahead().0.is_some(), still && !stale);
        }
    }

    #[test]
    fn an_older_empty_screen_keeps_the_pending_line_but_the_latest_receipt_limits_it() {
        for taken in [None, Some(0)] {
            let mut pane = Pane {
                handle: Some(5),
                ..Pane::default()
            };
            pane.screen.frame = Some(prompt(""));
            pane.real(Some(0));
            pane.input.push('r');
            pane.foresee();
            pane.input.push_str("un");
            pane.foresee();
            assert_eq!(
                pane.ahead().0.unwrap().rows[0].1[2..5]
                    .iter()
                    .map(|c| c.text.as_str())
                    .collect::<String>(),
                "run"
            );
            pane.live.taken = Some(3);
            pane.real(taken);
            let (row, expires) = pane.ahead();
            assert!(row.is_some() && expires.is_some(), "{taken:?}");
        }
    }
}
