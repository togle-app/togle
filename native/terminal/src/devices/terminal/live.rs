//! A terminal on another device that sends each new screen by itself. The
//! window takes what came and hands over keys without waiting for an answer.
use super::{Pane, Session, TerminalClient};
use crate::terminal_pane::piece;
use eframe::egui;
use std::time::{Duration, Instant};
use togle_session::{
    Action, PairedTerminalRequest, PairedTerminalScreen, Reply, SharedTerminalPane,
};

/// How often the window asks for what came, and while someone types.
const LOOKS: Duration = Duration::from_millis(40);
const TYPING: Duration = Duration::from_millis(16);
/// Someone types for this long after a key.
const TYPES: Duration = Duration::from_secs(1);
/// A terminal that got lost opens again by itself, but not over and over.
const AGAIN: Duration = Duration::from_secs(10);
const LOST: &str = "The paired terminal disconnected.";

#[derive(Default)]
pub(super) struct Live {
    pub on: bool,
    typed: Option<Instant>,
    /// The last screen that came, also while someone reads further back.
    pub newest: Option<PairedTerminalScreen>,
    pub pages: super::history::Pages,
    /// The rows that someone reads can be different now.
    pub stale: bool,
    /// Someone went back to the newest line before older ones arrived.
    pub skip: bool,
    /// How many bytes of the keys the program has had time to show.
    pub taken: Option<u64>,
    /// When it last opened again by itself.
    again: Option<Instant>,
}

impl Live {
    pub fn close(&mut self) {
        *self = Self {
            again: self.again,
            ..Self::default()
        };
    }
}

impl Pane {
    /// Hands over the keys and takes what came since the last time.
    pub(super) fn follow(
        &mut self,
        ctx: &egui::Context,
        client: &mut impl TerminalClient,
        session: &Session<'_>,
    ) -> Option<Vec<SharedTerminalPane>> {
        self.newest_line(client, session);
        self.send_keys(client);
        let handle = self.handle.filter(|_| self.live.on)?;
        let size = self.size.filter(|_| session.visible && !self.read_only);
        let request = PairedTerminalRequest::Follow { size };
        let mut panes = None;
        match client.call(Action::PairedTerminal { handle, request }) {
            Ok(Reply::DeviceReadPending) => {}
            Ok(Reply::PairedTerminal(view)) => match self.install(session.ghostty, view, true) {
                Ok(found) => panes = found,
                Err(error) => self.fail(client, error.to_string()),
            },
            Ok(Reply::Error(error)) => self.lose(client, error),
            _ => self.lose(client, LOST.into()),
        }
        if self.live.on {
            let types =
                !self.input.is_empty() || self.live.typed.is_some_and(|at| at.elapsed() < TYPES);
            ctx.request_repaint_after(if types { TYPING } else { LOOKS });
        }
        panes
    }

    /// Goes back from older lines to the screen that came last, without
    /// asking for it.
    fn newest_line(&mut self, client: &mut impl TerminalClient, session: &Session<'_>) {
        if self.scroll != Some(0) {
            return;
        }
        let Some(screen) = self.live.newest.take() else {
            return;
        };
        self.scroll = None;
        self.live.stale = false;
        self.live.skip |= self.seeking.take().is_some();
        match self.display(session.ghostty, &screen) {
            Ok(()) => self.live.newest = Some(screen),
            Err(error) => self.fail(client, error.to_string()),
        }
    }

    /// Hands over the typed words. The host sends them on at once.
    pub(super) fn send_keys(&mut self, client: &mut impl TerminalClient) {
        let reads = self.history > 0 || self.scroll.is_some() || self.seeking.is_some();
        self.foresee();
        while !self.input.is_empty()
            && let Some(handle) = self.handle.filter(|_| self.live.on && !reads)
        {
            let end = piece(&self.input);
            let request = PairedTerminalRequest::Input {
                text: self.input[..end].to_owned(),
            };
            match client.call(Action::PairedTerminal { handle, request }) {
                Ok(Reply::Ok) => {
                    self.input.drain(..end);
                    self.sent(end);
                    self.live.typed = Some(Instant::now());
                }
                // A long paste is still on its way. The rest waits here.
                Ok(Reply::DeviceReadPending) => return,
                Ok(Reply::Error(error)) => self.lose(client, error),
                // The host may have accepted this write before the receipt
                // went missing. Replaying it could run a command twice.
                _ => self.fail(
                    client,
                    "The last keys may have been sent. Reconnect and check the terminal.".into(),
                ),
            }
        }
    }

    /// The way to the terminal broke. It opens again by itself, and the last
    /// screen stays until then. Keys that went out are never sent again.
    fn lose(&mut self, client: &mut impl TerminalClient, error: String) {
        if self.live.again.is_some_and(|at| at.elapsed() < AGAIN) {
            return self.fail(client, error);
        }
        let words = std::mem::take(&mut self.input);
        self.rest(client);
        self.input = words;
        self.live.again = Some(Instant::now());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use togle_session::PairedTerminalView;

    /// The host of this window, with one terminal that sends its screens.
    #[derive(Default)]
    struct Near {
        library: std::path::PathBuf,
        typed: String,
        asked: Vec<u32>,
        came: Vec<PairedTerminalView>,
        opened: usize,
        lost: bool,
        lose_receipt: bool,
        full: bool,
    }

    impl TerminalClient for Near {
        fn generation(&self) -> u64 {
            0
        }

        fn call(&mut self, action: Action) -> std::io::Result<Reply> {
            let request = match action {
                Action::OpenPairedTerminal { live, .. } => {
                    assert!(live);
                    self.opened += 1;
                    self.lost = false;
                    return Ok(Reply::DeviceReadTicket(1));
                }
                Action::DeviceRead { ticket: 1 } => {
                    return Ok(Reply::PairedTerminal(screen(0, 100, "first")));
                }
                Action::DeviceRead { .. } => {
                    let rows = *self.asked.last().unwrap();
                    return Ok(Reply::PairedTerminal(screen(rows, 100, "older")));
                }
                Action::PairedTerminal { request, .. } => request,
                action => panic!("Unexpected {action:?}"),
            };
            Ok(match request {
                PairedTerminalRequest::Close => Reply::Ok,
                _ if self.lost => Reply::Error("The paired host disconnected".into()),
                PairedTerminalRequest::Input { .. } if self.full => Reply::DeviceReadPending,
                PairedTerminalRequest::Input { text } => {
                    self.typed.push_str(&text);
                    if self.lose_receipt {
                        return Err(std::io::ErrorKind::ConnectionReset.into());
                    }
                    Reply::Ok
                }
                PairedTerminalRequest::Follow { .. } if self.came.is_empty() => {
                    Reply::DeviceReadPending
                }
                PairedTerminalRequest::Follow { .. } => Reply::PairedTerminal(self.came.remove(0)),
                PairedTerminalRequest::History { rows } => {
                    self.asked.push(rows);
                    Reply::DeviceReadTicket(2)
                }
                request => panic!("Unexpected {request:?}"),
            })
        }
    }

    fn screen(history: u32, scrolled: u64, words: &str) -> PairedTerminalView {
        PairedTerminalView {
            handle: 5,
            screen: Some(PairedTerminalScreen {
                cols: 20,
                rows: 4,
                history,
                scrolled,
                kept: Some(scrolled),
                wheel: Default::default(),
                ansi: words.into(),
                marks: Default::default(),
            }),
            live: true,
            ..Default::default()
        }
    }

    fn shown(pane: &Pane) -> String {
        let frame = pane.screen.frame.as_ref().unwrap();
        let row = frame.rows[0].iter().map(|cell| cell.text.as_str());
        row.collect::<String>().trim().to_owned()
    }

    fn update(pane: &mut Pane, near: &mut Near) {
        let library = near.library.clone();
        let session = Session {
            ghostty: &library,
            device: "far",
            task: "7",
            visible: true,
        };
        pane.update(&egui::Context::default(), near, &session, None);
    }

    /// An open terminal with its first screen.
    fn open() -> Option<(Pane, Near)> {
        let library = std::env::var_os("TOGLE_GHOSTTY_VT")?;
        let mut near = Near {
            library: Path::new(&library).to_owned(),
            ..Near::default()
        };
        let mut pane = Pane::default();
        update(&mut pane, &mut near);
        update(&mut pane, &mut near);
        assert!(pane.live.on && pane.ticket.is_none());
        assert_eq!(shown(&pane), "first");
        Some((pane, near))
    }

    #[test]
    fn keys_go_out_at_once_and_screens_come_without_asking() {
        let Some((mut pane, mut near)) = open() else {
            return;
        };
        pane.write(&egui::Context::default(), "ls");
        pane.send_keys(&mut near);
        assert_eq!((near.typed.as_str(), pane.input.as_str()), ("ls", ""));
        near.came = vec![screen(0, 100, "second"), screen(0, 100, "third")];
        update(&mut pane, &mut near);
        assert_eq!(shown(&pane), "second");
        update(&mut pane, &mut near);
        assert_eq!(shown(&pane), "third");
        // A long paste is on its way. What follows waits here.
        near.full = true;
        pane.write(&egui::Context::default(), "cd");
        update(&mut pane, &mut near);
        assert_eq!((near.typed.as_str(), pane.input.as_str()), ("ls", "cd"));
        near.full = false;
        update(&mut pane, &mut near);
        assert_eq!((near.typed.as_str(), pane.input.as_str()), ("lscd", ""));
    }

    #[test]
    fn a_letter_shows_before_the_other_device_answers() {
        let Some((mut pane, mut near)) = open() else {
            return;
        };
        let ctx = egui::Context::default();
        let says = |words: &str, taken| PairedTerminalView {
            taken: Some(taken),
            ..screen(0, 100, words)
        };
        // What the person sees, and what the other device sent.
        let seen = |pane: &mut Pane| {
            let real = shown(pane);
            let mut row = pane.ahead().0;
            row.iter_mut()
                .for_each(|row| row.swap(&mut pane.screen.frame));
            let seen = shown(pane);
            row.iter_mut()
                .for_each(|row| row.swap(&mut pane.screen.frame));
            assert_eq!(shown(pane), real);
            (seen, real)
        };
        let both = |seen: &str, real: &str| (seen.to_owned(), real.to_owned());
        near.came = vec![says("$ ", 0)];
        update(&mut pane, &mut near);
        // A program has to show the first letter itself, for a password.
        pane.write(&ctx, "l");
        assert_eq!(seen(&mut pane), both("$", "$"));
        near.came = vec![says("$ l", 1)];
        update(&mut pane, &mut near);
        pane.write(&ctx, "s");
        assert_eq!(seen(&mut pane), both("$ ls", "$ l"));
        // The words wait while a long paste goes out, and count only once.
        near.full = true;
        pane.write(&ctx, " -");
        update(&mut pane, &mut near);
        assert_eq!(seen(&mut pane), both("$ ls -", "$ l"));
        near.full = false;
        update(&mut pane, &mut near);
        assert_eq!((near.typed.as_str(), pane.told), ("ls -", 0));
        assert_eq!(seen(&mut pane), both("$ ls -", "$ l"));
        // The program read them all and shows none of them, also not a
        // moment later when its screen is surely complete.
        near.came = vec![says("$ l", 4)];
        update(&mut pane, &mut near);
        let more = pane.ahead().1.expect("the guess ends by itself");
        std::thread::sleep(more);
        assert_eq!(seen(&mut pane), both("$ l", "$ l"));
        // A new connection counts from the start.
        near.lost = true;
        update(&mut pane, &mut near);
        assert!(pane.live.taken.is_none());
        assert_eq!(seen(&mut pane), both("$ l", "$ l"));
    }

    #[test]
    fn rapid_wheel_turns_accumulate_while_the_first_page_is_in_flight() {
        let mut pane = Pane {
            handle: Some(5),
            ..Pane::default()
        };
        let mut near = Near::default();
        pane.move_by(3);
        update(&mut pane, &mut near);
        assert_eq!(near.asked, [3]);
        assert_eq!(pane.position(), 3);
        pane.move_by(4);
        pane.move_by(6);
        pane.move_by(-1);
        assert_eq!(pane.position(), 12);
        // A slow response for row 3 must not pull the scroll handle back.
        update(&mut pane, &mut near);
        assert_eq!((pane.position(), pane.history), (12, 0));
        update(&mut pane, &mut near);
        assert_eq!(near.asked, [3, 12]);
        // A reversal all the way to the prompt cancels the older ticket.
        pane.write(&egui::Context::default(), "a");
        update(&mut pane, &mut near);
        assert_eq!(pane.position(), 0);
        assert!(pane.ticket.is_none() && pane.scroll.is_none());
        assert_eq!(pane.input, "a");
    }

    #[test]
    fn pointer_and_key_bursts_cannot_overtake_a_blocked_writer() {
        let ctx = egui::Context::default();
        let mut pane = Pane {
            handle: Some(5),
            ..Pane::default()
        };
        pane.live.on = true;
        let mut near = Near {
            full: true,
            ..Near::default()
        };
        let burst = [
            "go",
            "\x1b[<0;110;21M",
            "\x1b[<0;110;21m",
            "é",
            "\x1b[3~",
            "\r",
        ];
        for keys in burst {
            pane.write(&ctx, keys);
            pane.send_keys(&mut near);
        }
        assert!(near.typed.is_empty());
        near.full = false;
        pane.send_keys(&mut near);
        pane.send_keys(&mut near);
        assert_eq!(near.typed, burst.concat());
        assert!(pane.input.is_empty());
    }

    #[test]
    fn typing_while_a_page_loads_cancels_the_jump_and_sends_once() {
        let Some((mut pane, mut near)) = open() else {
            return;
        };
        let ctx = egui::Context::default();
        pane.move_by(7);
        update(&mut pane, &mut near);
        assert!(pane.ticket.is_some());
        near.full = true;
        near.came.push(screen(0, 107, "prompt"));
        pane.write(&ctx, "ab");
        update(&mut pane, &mut near);
        assert_eq!((pane.position(), shown(&pane).as_str()), (0, "prompt"));
        assert!(pane.ticket.is_none() && near.typed.is_empty());
        pane.write(&ctx, "\x7fc\r");
        near.full = false;
        update(&mut pane, &mut near);
        update(&mut pane, &mut near);
        assert_eq!((near.typed.as_str(), pane.told), ("ab\x7fc\r", 0));
        assert_eq!(near.asked, [7]);
        assert_eq!(shown(&pane), "prompt");
    }

    #[test]
    fn older_lines_stay_in_place_and_the_newest_is_there_at_once() {
        let Some((mut pane, mut near)) = open() else {
            return;
        };
        pane.scroll = Some(3);
        update(&mut pane, &mut near);
        update(&mut pane, &mut near);
        assert_eq!((shown(&pane).as_str(), pane.history), ("older", 3));
        // Six lines more came. The same rows are six further back now.
        near.came = vec![screen(0, 106, "newer")];
        update(&mut pane, &mut near);
        assert_eq!(shown(&pane), "older");
        pane.next_poll = None;
        update(&mut pane, &mut near);
        assert_eq!(near.asked, [3, 9]);
        // Someone types before those rows are here.
        pane.write(&egui::Context::default(), "x");
        update(&mut pane, &mut near);
        assert_eq!((shown(&pane).as_str(), pane.history), ("newer", 0));
        assert_eq!(near.typed, "x");
        update(&mut pane, &mut near);
        assert_eq!((shown(&pane).as_str(), pane.history), ("newer", 0));
        assert!(pane.ticket.is_none());
    }

    #[test]
    fn a_lost_write_receipt_never_replays_the_command() {
        let mut pane = Pane {
            handle: Some(5),
            ..Pane::default()
        };
        pane.live.on = true;
        pane.screen.pointer = true;
        let mut near = Near {
            lose_receipt: true,
            ..Near::default()
        };
        pane.write(&egui::Context::default(), "echo once\r");
        pane.send_keys(&mut near);
        update(&mut pane, &mut near);
        assert_eq!(near.typed, "echo once\r");
        assert!(pane.fault.is_some() && !pane.screen.pointer && pane.input.is_empty());
        assert_eq!(near.opened, 0);
    }

    #[test]
    fn a_lost_terminal_opens_again_and_keeps_its_last_screen() {
        let Some((mut pane, mut near)) = open() else {
            return;
        };
        near.lost = true;
        pane.write(&egui::Context::default(), "later");
        update(&mut pane, &mut near);
        assert_eq!(near.opened, 2);
        assert_eq!(shown(&pane), "first");
        assert!(pane.fault.is_none());
        update(&mut pane, &mut near);
        update(&mut pane, &mut near);
        assert_eq!(near.typed, "later");
        // It does not go on like this for ever.
        near.lost = true;
        update(&mut pane, &mut near);
        assert_eq!(near.opened, 2);
        assert_eq!(pane.fault.as_deref(), Some("The paired host disconnected"));
    }
}
