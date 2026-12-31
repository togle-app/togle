//! A terminal on another device that sends each new screen by itself. The
//! window takes what came and hands over keys without waiting for an answer.
use super::{Pane, Session, TerminalClient};
use crate::terminal_pane::piece;
use eframe::egui;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use togle_native_terminal::canvas::after;
use togle_session::{
    Action, PairedTerminalRequest, PairedTerminalScreen, Reply, SharedTerminalPane,
};

/// How often the window asks for what came, and while someone types.
const LOOKS: Duration = Duration::from_millis(40);
const TYPING: Duration = Duration::from_millis(16);
/// Someone types for this long after a key.
const TYPES: Duration = Duration::from_secs(1);
/// A quiet terminal should not ask again on every redraw of another pane.
/// The thread of the line looks for it and wakes the window when something
/// came. So this only says that the terminal is still in view.
const QUIET: Duration = Duration::from_millis(500);
const BEHIND: Duration = Duration::from_millis(500);
/// Only a single brief interruption can keep unsent input.
pub(super) const AGAIN: Duration = Duration::from_secs(10);
pub(super) const LOST: &str = "The paired terminal disconnected.";
const BROKE: &str = "The connection broke while you typed. Check the last words.";
const LONG: &str = "The connection was away for a while. Type the last words again.";

#[derive(Default)]
pub(super) struct Live {
    pub on: bool,
    pace: Pace,
    /// A prefix was accepted but a suffix still sits in this window.
    pub partial: bool,
    /// Keys left the pane, and the host has not taken them yet.
    pub sending: bool,
    /// The last screen that came, also while someone reads further back.
    pub newest: Option<Arc<PairedTerminalScreen>>,
    pub pages: super::history::Pages,
    /// Someone goes further back.
    pub up: bool,
    /// The top line of the last page that was asked for in advance.
    pub asked: Option<u64>,
    /// The ticket is for a page that nobody looks at yet.
    pub further: bool,
    /// The rows that someone reads can be different now.
    pub stale: bool,
    /// Someone went back to the newest line before older ones arrived.
    pub skip: bool,
    /// How many bytes of the keys the program has had time to show.
    pub taken: Option<u64>,
    /// How many bytes went out over this connection.
    sent: u64,
    /// When it last opened again by itself.
    again: Option<Instant>,
    /// Every key before that arrived. What someone types meanwhile follows.
    whole: bool,
}

#[derive(Default)]
struct Pace {
    typed: Option<Instant>,
    quiet_since: Option<Instant>,
    next: Option<Instant>,
    visible: bool,
    size: Option<(u16, u16)>,
}

impl Pace {
    fn typing(&self, now: Instant) -> bool {
        self.typed
            .is_some_and(|at| now.saturating_duration_since(at) < TYPES)
    }

    /// The first write cancels an idle wait. More writes in the same
    /// burst go straight out without moving the next read deadline.
    fn typed(&mut self, now: Instant) {
        if !self.typing(now) {
            self.next = None;
        }
        self.typed = Some(now);
    }

    fn wait(&self, now: Instant, visible: bool, size: Option<(u16, u16)>) -> Option<Duration> {
        if self.visible != visible || self.size != size {
            return None;
        }
        self.next?
            .checked_duration_since(now)
            .filter(|left| !left.is_zero())
    }

    fn checked(
        &mut self,
        now: Instant,
        visible: bool,
        size: Option<(u16, u16)>,
        busy: bool,
        empty: bool,
    ) -> Duration {
        self.visible = visible;
        self.size = size;
        self.next = None;
        let typing = self.typing(now);
        if busy || typing || !empty {
            self.quiet_since = None;
        }
        if busy {
            return TYPING;
        }
        let delay = if !visible {
            BEHIND
        } else if typing {
            TYPING
        } else if empty && now.duration_since(*self.quiet_since.get_or_insert(now)) >= TYPES {
            QUIET
        } else {
            LOOKS
        };
        self.next = Some(now + delay);
        delay
    }
}

impl Live {
    pub fn close(&mut self) {
        *self = Self {
            again: self.again,
            whole: self.whole,
            ..Self::default()
        };
    }
}

impl Pane {
    // Work that needs an immediate host response. Once the host accepts
    // the keys, repeated UI passes only need one read per typing interval.
    fn urgent(&self) -> bool {
        self.needs_drain()
            || self.scroll.is_some()
            || self.seeking.is_some()
            || !self.asks.is_empty()
    }

    /// Hands over the keys and takes what came since the last time.
    pub(super) fn follow(
        &mut self,
        ctx: &egui::Context,
        client: &mut impl TerminalClient,
        session: &Session<'_>,
    ) -> Option<Vec<SharedTerminalPane>> {
        client.wakes(ctx);
        self.newest_line(ctx, client, session);
        let handle = self.handle.filter(|_| self.live.on)?;
        let size = self.size.filter(|_| session.visible && !self.read_only);
        if !self.urgent()
            && !client.arrived(handle)
            && let Some(wait) = self.live.pace.wait(Instant::now(), session.visible, size)
        {
            after(ctx, wait);
            return None;
        }
        // Line uses this only for local polling frequency. It never
        // forwards the measurement to the host on a Follow.
        let request = PairedTerminalRequest::Follow { size };
        let mut panes = None;
        let mut empty = false;
        match client.call(Action::PairedTerminal { handle, request }) {
            Ok(Reply::DeviceReadPending) => empty = true,
            Ok(Reply::PairedTerminal(view)) => {
                match self.accept(ctx, session.ghostty, view, true) {
                    Ok(found) => panes = found,
                    Err(error) => self.fail(client, error.to_string()),
                }
            }
            Ok(Reply::Error(error)) => self.lose(client, error),
            _ => self.lose(client, LOST.into()),
        }
        if self.live.on {
            // The local host may already know that an agent exited, or
            // refused a burst and cleared its queue. Check this before
            // retrying the bytes that didn't fit last frame.
            self.upload(ctx, client);
            self.answer(ctx, client);
            self.send_keys(client);
            let busy = self.urgent();
            let wait = self
                .live
                .pace
                .checked(Instant::now(), session.visible, size, busy, empty);
            after(ctx, wait);
        }
        panes
    }

    /// Goes back from older lines to the screen that came last, without
    /// asking for it.
    fn newest_line(
        &mut self,
        ctx: &egui::Context,
        client: &mut impl TerminalClient,
        session: &Session<'_>,
    ) {
        if self.scroll != Some(0) {
            return;
        }
        let Some(screen) = self.live.newest.clone() else {
            return;
        };
        self.scroll = None;
        self.live.stale = false;
        self.live.skip |= self.seeking.take().is_some();
        if let Err(error) = self.decoder.submit(ctx, session.ghostty, screen) {
            self.fail(client, error.to_string());
        }
    }

    /// Hands over the typed words. The host sends them on at once.
    pub(super) fn send_keys(&mut self, client: &mut impl TerminalClient) {
        // A return to the prompt can be decoding. Keys belong to the
        // live program already and don't have to wait for its pixels.
        let reads = self.position() > 0 || self.scroll.is_some() || self.seeking.is_some();
        self.foresee();
        while !self.input.is_empty()
            && let Some(handle) = self
                .handle
                .filter(|_| self.live.on && !self.read_only && !reads)
        {
            let end = piece(&self.input);
            let request = self.keys(self.input[..end].to_owned());
            match client.call(Action::PairedTerminal { handle, request }) {
                Ok(Reply::Ok) => {
                    self.input.drain(..end);
                    self.sent(end);
                    self.live.sent += end as u64;
                    self.live.partial = !self.input.is_empty();
                    self.live.pace.typed(Instant::now());
                }
                // A long paste is still on its way. The rest waits here.
                Ok(Reply::DeviceReadPending) => break,
                Ok(Reply::Error(error)) => self.lose(client, error),
                // The host may have accepted this write before the receipt
                // went missing. Replaying it could run a command twice.
                _ => self.fail(
                    client,
                    "The last keys may have been sent. Reconnect and check the terminal.".into(),
                ),
            }
        }
        let handle = self.handle.filter(|_| self.live.on);
        self.live.sending = handle.is_some_and(|handle| client.sending(handle));
    }

    /// The terminal opens again after a short break, right where it was.
    pub(super) fn returns(&self) -> bool {
        let again = self.live.again.filter(|at| at.elapsed() < AGAIN);
        self.live.whole && again.is_some() && self.fault.is_none() && self.screen.frame.is_some()
    }

    /// After a longer break the program can show something else.
    pub(super) fn forget_old_words(&mut self) {
        if !self.input.is_empty() && self.live.again.is_some_and(|at| at.elapsed() >= AGAIN) {
            self.input.clear();
            self.screen.told(LONG);
        }
    }

    /// Only connection failures are temporary. A refusal or a closed
    /// program must not cause repeated opens.
    fn interrupted(error: &str) -> bool {
        crate::terminal_pane::host_changing(error)
            || matches!(
                error,
                LOST | "The paired terminal disconnected"
                    | "The other computer disconnected"
                    | "The other computer did not reply"
                    | "The terminal was disconnected."
            )
    }

    pub(super) fn open_failed(
        &mut self,
        ctx: &egui::Context,
        client: &mut impl TerminalClient,
        error: String,
    ) {
        if self.handle.is_some() || self.writing || !Self::interrupted(&error) {
            return self.fail(client, error);
        }
        self.wait_to_reopen(client);
        if let Some((_, wait)) = self.reopen {
            after(ctx, wait);
        }
    }

    /// Keep the last frame, but never carry keystrokes over a second
    /// interruption. A new lease could already be at a different prompt.
    fn wait_to_reopen(&mut self, client: &mut impl TerminalClient) {
        let delay = self.reopen.map_or(Duration::from_secs(1), |(_, delay)| {
            (delay * 2).min(Duration::from_secs(8))
        });
        let typing = !self.input.is_empty() || self.live.sending;
        self.rest(client);
        self.live.whole = false;
        self.reopen = Some((Instant::now() + delay, delay));
        self.screen
            .progress("Reconnecting…", "Waiting for the other computer.");
        if typing {
            self.screen.told(BROKE);
        }
    }

    /// The way to the terminal broke. It opens again by itself, and the last
    /// screen stays until then. Keys that went out are never sent again. If
    /// one of them has no receipt, the ones after it stay here too, because
    /// the rest of a line can be a different command.
    fn lose(&mut self, client: &mut impl TerminalClient, error: String) {
        if self.live.partial {
            // A new lease may not be in the same prompt or paste mode.
            // A suffix on its own can be a completely different command.
            return self.fail(client, super::line::PARTLY.into());
        }
        let left = self.handle.map(|handle| client.unsent(handle));
        let left = match left.unwrap_or_else(|| Ok(String::new())) {
            Ok(words) => words,
            Err(reason) => return self.fail(client, reason),
        };
        self.input.insert_str(0, &left);
        let sent = self.live.sent.saturating_sub(left.len() as u64);
        if !Self::interrupted(&error) {
            return self.fail(client, error);
        }
        if self.live.again.is_some_and(|at| at.elapsed() < AGAIN) {
            return self.wait_to_reopen(client);
        }
        let whole = sent == 0 || self.live.taken >= Some(sent);
        let words = std::mem::take(&mut self.input);
        self.rest(client);
        if whole {
            self.input = words;
        } else {
            self.screen.told(BROKE);
        }
        self.live.whole = whole;
        self.live.again = Some(Instant::now());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use togle_session::PairedTerminalView;

    #[test]
    fn quiet_panes_do_not_poll_on_every_redraw_or_delay_typing_or_resize() {
        let mut pace = Pace::default();
        let start = Instant::now();
        let size = Some((100, 40));
        assert_eq!(pace.checked(start, true, size, false, true), LOOKS);
        assert_eq!(pace.wait(start, true, size), Some(LOOKS));
        let now = start + TYPES;
        assert_eq!(pace.checked(now, true, size, false, true), QUIET);
        assert_eq!(pace.wait(now, true, size), Some(QUIET));
        assert_eq!(pace.wait(now + QUIET, true, size), None);
        assert_eq!(pace.wait(now, true, Some((110, 40))), None);
        assert_eq!(pace.checked(now, false, None, false, false), BEHIND);
        assert_eq!(pace.wait(now, false, None), Some(BEHIND));
        assert_eq!(pace.wait(now, true, None), None);
        assert_eq!(pace.checked(now, true, size, true, true), TYPING);
        assert_eq!(pace.wait(now, true, size), None);
        assert_eq!(pace.checked(now, true, size, false, false), LOOKS);
        assert_eq!(pace.wait(now, true, size), Some(LOOKS));
        assert_eq!(pace.wait(now + LOOKS, true, size), None);
    }

    #[test]
    fn typing_interrupts_an_idle_wait_and_caps_reads_even_during_key_repeat() {
        let mut pace = Pace::default();
        let start = Instant::now();
        pace.checked(start, true, None, false, true);
        let start = start + TYPES;
        assert_eq!(pace.checked(start, true, None, false, true), QUIET);
        // 250 redraws in a second, with a key every 20 ms. Neither the
        // redraws nor the new writes should reset the 16 ms read timer.
        let mut reads = Vec::new();
        for ms in (0..1000).step_by(4) {
            let now = start + Duration::from_millis(ms);
            if ms % 20 == 0 {
                pace.typed(now);
            }
            if pace.wait(now, true, None).is_none() {
                reads.push(ms);
                assert_eq!(pace.checked(now, true, None, false, true), TYPING);
            }
        }
        assert_eq!(reads, (0..1000).step_by(16).collect::<Vec<_>>());
        let idle = start + TYPES * 2;
        assert_eq!(pace.checked(idle, true, None, false, true), LOOKS);
        pace.typed(idle);
        assert_eq!(pace.wait(idle, true, None), None);
    }

    /// The host of this window, with one terminal that sends its screens.
    #[derive(Default)]
    struct Near {
        library: std::path::PathBuf,
        typed: String,
        asked: Vec<u32>,
        came: Vec<PairedTerminalView>,
        opened: usize,
        open_error: Option<&'static str>,
        lost: bool,
        lose_receipt: bool,
        reject_tail: bool,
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
                    if let Some(error) = self.open_error.take() {
                        return Ok(Reply::Error(error.into()));
                    }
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
                _ if self.lost => Reply::Error("The other computer disconnected".into()),
                PairedTerminalRequest::Input { .. } if self.full => Reply::DeviceReadPending,
                PairedTerminalRequest::Input { .. }
                    if self.reject_tail && !self.typed.is_empty() =>
                {
                    Reply::Error("The other computer disconnected".into())
                }
                PairedTerminalRequest::Input { text, .. } => {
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
                PairedTerminalRequest::History { rows, .. } => {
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
                fills: false,
                cols: 20,
                rows: 4,
                history,
                taken: None,
                scrolled,
                kept: Some(scrolled),
                wheel: Default::default(),
                drawing: None,
                clicks: None,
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
        pane.finish_decoding().unwrap();
    }

    // Deliver a scripted remote reply on the next scheduled poll.
    fn next_poll(pane: &mut Pane, near: &mut Near) {
        pane.live.pace.next = None;
        update(pane, near);
    }

    #[test]
    fn repeated_redraws_skip_reads_but_never_block_input_or_retry_before_a_refusal() {
        let mut pane = Pane {
            handle: Some(5),
            ..Pane::default()
        };
        pane.live.on = true;
        let ctx = egui::Context::default();
        let mut near = Near::default();
        pane.write(&ctx, "a");
        pane.send_keys(&mut near);
        // Set a deadline well beyond any scheduler jitter. Leave one
        // report in the host mailbox to detect redundant reads.
        pane.live.pace.visible = true;
        pane.live.pace.next = Some(Instant::now() + AGAIN);
        near.came.push(PairedTerminalView {
            handle: 5,
            ..Default::default()
        });
        update(&mut pane, &mut near);
        assert_eq!(near.came.len(), 1);
        pane.write(&ctx, "b");
        pane.send_keys(&mut near);
        assert_eq!(near.typed, "ab");
        // Queued input must first check if the host has refused it,
        // even before the read deadline.
        near.full = true;
        pane.write(&ctx, "discard\r");
        pane.send_keys(&mut near);
        near.full = false;
        near.came[0].input_refused = true;
        update(&mut pane, &mut near);
        assert!(near.came.is_empty() && pane.input.is_empty());
        assert_eq!(near.typed, "ab");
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
        next_poll(&mut pane, &mut near);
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
        next_poll(&mut pane, &mut near);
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
    fn byte_receipts_and_partial_echoes_do_not_replay_the_local_edit() {
        let Some((mut pane, mut near)) = open() else {
            return;
        };
        let ctx = egui::Context::default();
        let send = |pane: &mut Pane, near: &mut Near, words, taken| {
            let mut view = screen(0, 100, words);
            view.taken = Some(taken);
            if words.is_empty() {
                view.screen = None;
            }
            near.came.push(view);
            next_poll(pane, near);
        };
        send(&mut pane, &mut near, "$ ", 0);
        pane.write(&ctx, "l");
        send(&mut pane, &mut near, "$ l", 1);
        pane.write(&ctx, "s -la");
        for (echo, read) in [
            ("", 3),
            ("$ ls", 3),
            ("", 6),
            ("$ l", 6),
            ("$ ls -", 6),
            ("$ ls -l", 6),
            ("$ ls -la", 6),
        ] {
            send(&mut pane, &mut near, echo, read);
            let mut row = pane.ahead().0;
            if let Some(row) = row.as_mut() {
                row.swap(&mut pane.screen.frame);
            }
            assert_eq!(shown(&pane), "$ ls -la", "after {echo:?}");
            if let Some(row) = row.as_mut() {
                row.swap(&mut pane.screen.frame);
            }
        }
        assert!(pane.ahead().0.is_none());
        assert_eq!(near.typed, "ls -la");
    }

    #[test]
    fn a_split_resize_before_the_echo_keeps_the_same_editor_without_resending() {
        let Some((mut pane, mut near)) = open() else {
            return;
        };
        let editor = |cols: u16, prompt: &str| {
            let rule = "─".repeat(usize::from(cols));
            let text = format!("{rule}\r\n{prompt}\r\n{rule}\r\n  ? for shortcuts\x1b[2;3H");
            let mut view = screen(0, 100, &text);
            let frame = view.screen.as_mut().unwrap();
            frame.cols = cols;
            frame.taken = Some(0);
            view.taken = Some(0);
            view
        };
        near.came.push(editor(40, "› "));
        update(&mut pane, &mut near);
        pane.write(&egui::Context::default(), "one");
        pane.send_keys(&mut near);
        assert!(pane.ahead().0.is_some() && pane.input.is_empty());
        near.came.push(editor(30, "› "));
        update(&mut pane, &mut near);
        let mut row = pane.ahead().0.unwrap();
        row.swap(&mut pane.screen.frame);
        let frame = pane.screen.frame.as_ref().unwrap();
        let text: String = frame.rows[1][2..5]
            .iter()
            .map(|cell| cell.text.as_str())
            .collect();
        assert_eq!(text, "one");
        assert_eq!(frame.cursor, Some((5, 1)));
        row.swap(&mut pane.screen.frame);
        near.came.push(editor(44, "› Password: "));
        next_poll(&mut pane, &mut near);
        assert!(pane.ahead().0.is_none());
        assert_eq!(near.typed, "one");
    }

    #[test]
    fn rapid_wheel_turns_accumulate_while_the_first_page_is_in_flight() {
        let Some((mut pane, mut near)) = open() else {
            return;
        };
        pane.move_by(3);
        update(&mut pane, &mut near);
        assert_eq!(near.asked, [3]);
        assert_eq!(pane.position(), 3);
        pane.move_by(4);
        pane.move_by(6);
        pane.move_by(-1);
        assert_eq!(pane.position(), 12);
        // A slow response for row 3 must not pull the scroll handle back. The
        // rows still move with the wheel.
        update(&mut pane, &mut near);
        assert_eq!((pane.position(), pane.history), (12, 3));
        update(&mut pane, &mut near);
        assert_eq!(near.asked, [3, 12]);
        // A reversal all the way to the prompt cancels the older ticket.
        pane.write(&egui::Context::default(), "a");
        update(&mut pane, &mut near);
        assert_eq!(pane.position(), 0);
        assert!(pane.ticket.is_none() && pane.scroll.is_none());
        assert_eq!((pane.input.as_str(), near.typed.as_str()), ("", "a"));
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
    fn pending_host_notices_precede_a_retry_of_backpressured_input() {
        for ended in [false, true] {
            let mut pane = Pane {
                handle: Some(5),
                ..Pane::default()
            };
            pane.live.on = true;
            let mut near = Near {
                full: true,
                ..Near::default()
            };
            let ctx = egui::Context::default();
            pane.write(&ctx, "discard\r");
            pane.send_keys(&mut near);
            assert_eq!(pane.input, "discard\r");
            near.full = false;
            near.came.push(PairedTerminalView {
                handle: 5,
                panes: ended.then(Vec::new),
                master_ended: ended,
                input_refused: !ended,
                input_notice: (!ended).then(|| "In use".into()),
                ..Default::default()
            });
            update(&mut pane, &mut near);
            assert!(near.typed.is_empty() && pane.input.is_empty());
            pane.write(&ctx, "new");
            pane.send_keys(&mut near);
            assert_eq!(near.typed, if ended { "" } else { "new" });
        }
    }

    #[test]
    fn a_notice_about_one_key_preserves_later_input() {
        let mut pane = Pane {
            handle: Some(5),
            ..Pane::default()
        };
        pane.live.on = true;
        let mut near = Near::default();
        near.came.push(PairedTerminalView {
            handle: 5,
            input_notice: Some("Use the session list to navigate".into()),
            ..Default::default()
        });
        pane.write(&egui::Context::default(), "later");
        update(&mut pane, &mut near);
        assert_eq!(near.typed, "later");
    }

    #[test]
    fn interrupted_departures_warn_without_reopening_or_replaying_the_last_keys() {
        for (lost, partial, uncertain) in [
            (true, false, false),
            (false, true, false),
            (false, false, true),
            (false, false, false),
        ] {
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
            let prefix = "x".repeat(togle_session::INPUT_BYTES);
            let keys = format!("{prefix}private tail\r");
            pane.write(&ctx, &keys);
            pane.send_keys(&mut near);
            assert_eq!(pane.input, keys);
            let mut group = super::super::Terminals::default();
            group.panes.insert(Some("shell".into()), pane);
            let drain = |group: &mut super::super::Terminals, near: &mut Near| {
                group.drain(&ctx, near, Path::new("unused"), "far", "7");
            };
            let warned = || ctx.data(|d| d.get_temp::<bool>(super::super::interrupted_input()));
            drain(&mut group, &mut near);
            assert!(group.needs_drain() && warned().is_none());
            near.full = false;
            near.lost = lost;
            near.reject_tail = partial;
            near.lose_receipt = uncertain;
            drain(&mut group, &mut near);
            group.rest(&mut near);
            drain(&mut group, &mut near);
            assert!(!group.needs_drain() && !group.connected());
            assert_eq!(near.opened, 0);
            assert_eq!(warned().unwrap_or(false), lost || partial || uncertain);
            if lost {
                assert!(near.typed.is_empty());
            } else if partial || uncertain {
                assert_eq!(near.typed, prefix);
            } else {
                assert_eq!(near.typed, keys);
            }
        }
    }

    #[test]
    fn a_partial_paste_never_continues_on_a_new_connection() {
        let mut pane = Pane {
            handle: Some(5),
            ..Pane::default()
        };
        pane.live.on = true;
        let mut near = Near {
            reject_tail: true,
            ..Near::default()
        };
        let start = "x".repeat(togle_session::INPUT_BYTES);
        pane.write(&egui::Context::default(), &format!("{start}do not run\r"));
        pane.send_keys(&mut near);
        assert_eq!(near.typed, start);
        assert!(pane.input.is_empty() && pane.fault.is_some());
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
    fn failed_opens_back_off_until_the_computer_returns_without_sending_old_keys() {
        let Some((mut pane, mut near)) = open() else {
            return;
        };
        pane.write(&egui::Context::default(), "later");
        near.lost = true;
        next_poll(&mut pane, &mut near);
        for seconds in [1, 2, 4, 8, 8] {
            near.open_error = Some("The other computer did not reply");
            update(&mut pane, &mut near);
            assert!(pane.input.is_empty() && pane.ticket.is_none() && pane.fault.is_none());
            assert_eq!(shown(&pane), "first");
            let opened = near.opened;
            update(&mut pane, &mut near);
            assert_eq!(near.opened, opened);
            assert_eq!(pane.reopen.unwrap().1, Duration::from_secs(seconds));
            pane.reopen.as_mut().unwrap().0 = Instant::now();
            update(&mut pane, &mut near);
            assert_eq!(near.opened, opened + 1);
        }
        update(&mut pane, &mut near);
        update(&mut pane, &mut near);
        assert!(pane.live.on && pane.reopen.is_none() && near.typed.is_empty());
    }

    #[test]
    fn a_refusal_ends_automatic_retries() {
        let mut pane = Pane::default();
        let mut near = Near::default();
        for reason in [
            "The other computer did not reply",
            "The other computer is no longer paired",
        ] {
            near.open_error = Some(reason);
            update(&mut pane, &mut near);
            update(&mut pane, &mut near);
            if let Some((at, _)) = &mut pane.reopen {
                *at = Instant::now();
            }
        }
        update(&mut pane, &mut near);
        assert_eq!(
            pane.fault.as_deref(),
            Some("The other computer is no longer paired")
        );
        assert!(pane.reopen.is_none());
        assert_eq!(near.opened, 2);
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
        // A second interruption waits instead of spinning or needing a click.
        near.lost = true;
        next_poll(&mut pane, &mut near);
        assert_eq!(near.opened, 2);
        assert!(pane.fault.is_none() && pane.reopen.is_some());
        assert_eq!(shown(&pane), "first");
        update(&mut pane, &mut near);
        assert_eq!(near.opened, 2);
        pane.reopen.as_mut().unwrap().0 = Instant::now();
        update(&mut pane, &mut near);
        update(&mut pane, &mut near);
        assert_eq!(near.opened, 3);
        assert!(pane.live.on && pane.reopen.is_none());
        assert_eq!(near.typed, "later");
    }
}
