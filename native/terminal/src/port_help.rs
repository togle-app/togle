//! Follows one shell for a server that finds its port taken. A screen that may
//! say so makes this device ask the computer of the shell, which knows who
//! listens there and which port is free. The person starts the new command.
use crate::{
    Frame,
    canvas::after,
    pages::shell::{self as page, PortOffer, PortPress},
};
use egui::{Context, Rect, Ui};
use std::{
    sync::mpsc::{Receiver, TryRecvError},
    time::{Duration, Instant},
};
use togle_session::shell::{Conflict, Help, Helped, Holder, Offer, UNCLEAR, may_say_busy};

/// A program that still prints has not failed yet.
const QUIET: Duration = Duration::from_millis(400);
/// How soon a card learns that the port is free again.
const AGAIN: Duration = Duration::from_secs(3);
/// The words of an error can stand above the screen of such a low terminal.
const LOW: usize = 20;

/// What the host says to one question, once it does.
pub type Answer = Receiver<Result<Helped, String>>;

pub fn poll(answer: &mut Option<Answer>) -> Option<Result<Helped, String>> {
    let said = match answer.as_ref()?.try_recv() {
        Ok(said) => said,
        Err(TryRecvError::Empty) => return None,
        Err(TryRecvError::Disconnected) => Err(UNCLEAR.to_owned()),
    };
    *answer = None;
    Some(said)
}

/// A shell with a prompt, on this computer or on a paired one.
pub trait Prompt {
    /// The newest screen, with the number of its output. Nothing while
    /// someone looks back.
    fn newest(&self) -> Option<(u64, &Frame)>;
    /// How far down the line with the cursor ends. Nothing while someone
    /// looks back.
    fn cursor_end(&self, ui: &Ui) -> Option<f32>;
    /// Someone is typing here, or typed words are still on their way.
    fn typing(&self) -> bool;
    /// The host may type here now. Returns false while words from here are
    /// still on their way.
    fn lend(&mut self) -> bool;
    fn ask(&mut self, ctx: &Context, help: Help) -> Answer;
}

#[derive(Default)]
pub struct Port {
    /// The output of the last frame, and since when it stands.
    revision: Option<u64>,
    since: Option<Instant>,
    /// The output that the host was asked about, and when.
    asked: Option<(u64, Instant)>,
    answer: Option<Answer>,
    /// The host could not say anything the last time.
    failed: bool,
    found: Option<Conflict>,
    /// Someone put the card about this command and port away.
    closed: Option<(u64, u16)>,
    /// Someone chose this port. It waits until the connection is free.
    chosen: Option<(u64, u16)>,
    typing: Option<Answer>,
    typed: Option<Typed>,
    problem: Option<String>,
}

/// A command that the host put into the prompt.
struct Typed {
    port: u16,
    command: String,
    /// The shell showed it.
    shown: bool,
}

/// The words on a screen. A long line goes on in the next row.
fn words(cells: impl Iterator<Item = impl AsRef<str>>) -> String {
    let mut words = String::new();
    for cell in cells {
        let cell = cell.as_ref();
        words += if cell.is_empty() { " " } else { cell };
    }
    words
}

fn screen(frame: &Frame) -> String {
    words(frame.rows.iter().flatten().map(|cell| &cell.text))
}

/// The words in front of the cursor.
fn before_cursor(frame: &Frame) -> String {
    let (x, y) = frame.cursor.unwrap_or_default();
    let (x, y) = (usize::from(x), usize::from(y));
    let above = frame.rows.iter().take(y).flatten();
    let line = frame
        .rows
        .get(y)
        .into_iter()
        .flat_map(|row| row.iter().take(x));
    words(above.chain(line).map(|cell| &cell.text))
}

/// Who listens there, in one sentence. `own` means the shell with the card, and
/// `name` is what this device calls the terminal that holds the port.
pub fn held(holder: &Holder, own: bool, name: Option<&str>) -> String {
    match (holder, name) {
        (Holder::Program(name), _) => format!("{name} uses it, outside Togle."),
        (Holder::Unknown, _) => "Another program uses it.".to_owned(),
        _ if own => "A program that this terminal started still uses it.".to_owned(),
        (_, None) => "Another terminal of Togle uses it.".to_owned(),
        (_, Some(name)) => {
            let mut letters = name.chars();
            let first = letters.next().map(|ch| ch.to_uppercase().to_string());
            first.unwrap_or_default() + letters.as_str() + " uses it."
        }
    }
}

impl Port {
    /// What the card is about. Nothing after someone put it away.
    pub fn found(&self) -> Option<&Conflict> {
        self.found.as_ref().filter(|_| !self.is_closed())
    }

    /// Asks the host what it has to, once in every frame of the shell. True
    /// when the command came into the prompt, which needs the keyboard then.
    pub fn turn(&mut self, ctx: &Context, shell: &mut impl Prompt) -> bool {
        self.follow(ctx, shell);
        self.type_it(ctx, shell);
        match poll(&mut self.typing) {
            Some(Ok(_)) => {
                self.typed = self.found.as_ref().and_then(|found| match &found.offer {
                    Offer::Command { port, command } => Some(Typed {
                        port: *port,
                        command: command.clone(),
                        shown: false,
                    }),
                    _ => None,
                });
                self.problem = None;
                true
            }
            Some(Err(why)) => {
                self.problem = Some(why);
                // The offer can be another one by now.
                self.asked = None;
                false
            }
            None => false,
        }
    }

    fn learn(&mut self, found: Option<Conflict>) {
        let key = |conflict: &Option<Conflict>| conflict.as_ref().map(|one| (one.number, one.port));
        if key(&self.found) != key(&found) {
            self.typed = None;
            self.problem = None;
        }
        self.found = found;
    }

    /// Asks when the screen rests, and again while a card shows.
    fn follow(&mut self, ctx: &Context, shell: &mut impl Prompt) {
        if self.typing.is_none()
            && let Some(said) = poll(&mut self.answer)
        {
            self.failed = said.is_err();
            if let Ok(Helped::Port(found)) = said {
                self.learn(found);
            }
        }
        let Some((revision, frame)) = shell.newest() else {
            return;
        };
        if let Some(typed) = &mut self.typed {
            let stands = before_cursor(frame).ends_with(&typed.command);
            typed.shown |= stands;
            if typed.shown && !stands {
                // It runs, or someone changed it. The host knows what is true
                // now.
                (self.typed, self.found, self.asked) = (None, None, None);
            }
        }
        let now = Instant::now();
        if self.revision != Some(revision) {
            self.revision = Some(revision);
            self.since = Some(now);
        }
        // The card stands still while the host types.
        if self.answer.is_some() || self.chosen.is_some() || self.typing.is_some() {
            return;
        }
        let shows = self.failed || self.found().is_some();
        let new = self.asked.is_none_or(|(asked, _)| asked != revision);
        let quiet = self.since.map_or(QUIET, |since| now - since);
        let last = self.asked.map_or(AGAIN, |(_, at)| now - at);
        if !(new && quiet >= QUIET || shows && last >= AGAIN) {
            let mut wait = Duration::MAX;
            if new {
                wait = QUIET.saturating_sub(quiet);
            }
            if shows {
                wait = wait.min(AGAIN.saturating_sub(last));
            }
            if wait < Duration::MAX {
                after(ctx, wait);
            }
            return;
        }
        self.asked = Some((revision, now));
        if shows || frame.rows.len() < LOW || may_say_busy(&screen(frame)) {
            self.answer = Some(shell.ask(ctx, Help::Port));
        }
    }

    /// The host puts the command into the prompt itself, so this device gives
    /// its input away first.
    fn type_it(&mut self, ctx: &Context, shell: &mut impl Prompt) {
        if let Some((number, port)) = self.chosen {
            if !shell.lend() {
                ctx.request_repaint();
                return;
            }
            self.chosen = None;
            self.typing = Some(shell.ask(ctx, Help::Free { number, port }));
        }
    }

    /// Shows the card in `room`. `holder` says who listens there, and `go`
    /// names the terminal that does. True when someone wants to see that one.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        shell: &impl Prompt,
        room: Rect,
        computer: &str,
        holder: &str,
        go: Option<&str>,
    ) -> bool {
        let Some(found) = self.found() else {
            return false;
        };
        // Someone looks at earlier lines.
        let Some(prompt) = shell.cursor_end(ui) else {
            return false;
        };
        let busy = self.chosen.is_some() || self.typing.is_some();
        let offer = match (&found.offer, &self.typed) {
            (_, Some(typed)) => PortOffer::Typed { port: typed.port },
            (Offer::Command { port, command }, None) => PortOffer::Command {
                port: *port,
                command,
                busy,
            },
            (Offer::Unknown { port }, None) => PortOffer::Unknown { free: *port },
            (Offer::Full, None) => PortOffer::Full,
        };
        let card = page::Port {
            port: found.port,
            computer,
            holder,
            offer,
            go,
            problem: self.problem.as_deref(),
        };
        let pressed = page::show_port(ui, room, prompt, &card);
        let key = (found.number, found.port);
        let mut goes = false;
        for press in pressed {
            match press {
                PortPress::Close => self.closed = Some(key),
                PortPress::Go => goes = true,
                PortPress::Use if shell.typing() => {
                    self.problem = Some("Your last keys are still on their way. Try again.".into());
                }
                PortPress::Use => {
                    self.problem = None;
                    self.chosen = self.offered();
                }
            }
            ui.ctx().request_repaint();
        }
        goes
    }

    fn is_closed(&self) -> bool {
        let found = self.found.as_ref();
        self.closed.is_some() && self.closed == found.map(|found| (found.number, found.port))
    }

    fn offered(&self) -> Option<(u64, u16)> {
        let found = self.found.as_ref()?;
        match found.offer {
            Offer::Command { port, .. } => Some((found.number, port)),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::{SyncSender, sync_channel};
    use togle_session::{Cell, CellStyle, Rgb};

    fn cells(text: &str) -> Vec<Cell> {
        let letters = text.chars().map(|letter| Cell {
            text: letter.to_string(),
            style: CellStyle::default(),
            foreground: Rgb(0, 0, 0),
            background: Rgb(0, 0, 0),
            selected: false,
        });
        letters.collect()
    }

    fn shows(lines: &[&str]) -> Frame {
        let last = lines.last().map_or(0, |line| line.chars().count());
        let mut rows: Vec<_> = lines.iter().map(|line| cells(line)).collect();
        rows.resize(LOW, Vec::new());
        Frame {
            rows,
            background: Rgb(0, 0, 0),
            cursor: Some((last as u16, lines.len().saturating_sub(1) as u16)),
        }
    }

    type Asked = (Help, SyncSender<Result<Helped, String>>);

    /// A made-up shell. The test is its host.
    struct Made {
        drawn: u64,
        frame: Frame,
        typing: bool,
        asked: Vec<Asked>,
    }

    impl Made {
        fn draws(&mut self, lines: &[&str]) {
            self.drawn += 1;
            self.frame = shows(lines);
        }

        fn says(&mut self, wanted: Help, said: Result<Helped, String>) {
            let (help, tell) = self.asked.pop().expect("a question");
            assert_eq!(help, wanted);
            tell.send(said).unwrap();
        }
    }

    impl Prompt for Made {
        fn newest(&self) -> Option<(u64, &Frame)> {
            Some((self.drawn, &self.frame))
        }

        fn cursor_end(&self, _ui: &Ui) -> Option<f32> {
            Some(100.)
        }

        fn typing(&self) -> bool {
            self.typing
        }

        fn lend(&mut self) -> bool {
            !self.typing
        }

        fn ask(&mut self, _ctx: &Context, help: Help) -> Answer {
            let (tell, answer) = sync_channel(1);
            self.asked.push((help, tell));
            answer
        }
    }

    const COMMAND: &str = "npm run dev -- --port 3001";
    const TAKEN: [&str; 3] = ["$ npm run dev", "Error: Port 3000 is already in use", "$ "];

    fn conflict() -> Conflict {
        Conflict {
            number: 4,
            port: 3000,
            holder: Holder::Program("node.exe".into()),
            offer: Offer::Command {
                port: 3001,
                command: COMMAND.into(),
            },
        }
    }

    /// The screen rests for as long as it takes to ask.
    fn rests(port: &mut Port, shell: &mut Made) -> bool {
        let ctx = Context::default();
        let typed = port.turn(&ctx, shell);
        std::thread::sleep(QUIET);
        port.turn(&ctx, shell) || typed
    }

    fn made(lines: &[&str]) -> Made {
        Made {
            drawn: 1,
            frame: shows(lines),
            typing: false,
            asked: Vec::new(),
        }
    }

    #[test]
    fn only_a_screen_that_rests_and_may_say_busy_asks_the_host() {
        let mut port = Port::default();
        let mut shell = made(&["$ ls", "src", "$ "]);
        assert!(!rests(&mut port, &mut shell) && shell.asked.is_empty());
        shell.draws(&TAKEN);
        let ctx = Context::default();
        port.turn(&ctx, &mut shell);
        assert!(shell.asked.is_empty(), "it still prints");
        rests(&mut port, &mut shell);
        shell.says(Help::Port, Ok(Helped::Port(Some(conflict()))));
        port.turn(&ctx, &mut shell);
        assert_eq!(port.found(), Some(&conflict()));
        // Someone puts the card away. Only another command brings it back.
        port.closed = Some((4, 3000));
        assert_eq!(port.found(), None);
        port.learn(Some(Conflict {
            number: 5,
            ..conflict()
        }));
        assert!(port.found().is_some());
    }

    #[test]
    fn the_host_types_a_chosen_port_after_the_last_keys_and_the_card_ends_with_it() {
        let ctx = Context::default();
        let mut port = Port::default();
        let mut shell = made(&TAKEN);
        port.learn(Some(conflict()));
        port.chosen = port.offered();
        shell.typing = true;
        assert!(!port.turn(&ctx, &mut shell) && shell.asked.is_empty());
        shell.typing = false;
        assert!(!port.turn(&ctx, &mut shell));
        let free = Help::Free {
            number: 4,
            port: 3001,
        };
        shell.says(free, Err("You have typed at this prompt.".into()));
        assert!(!port.turn(&ctx, &mut shell));
        assert_eq!(
            port.problem.as_deref(),
            Some("You have typed at this prompt.")
        );
        assert!(port.typed.is_none() && port.found().is_some());

        shell.asked.clear();
        (port.answer, port.chosen) = (None, port.offered());
        port.turn(&ctx, &mut shell);
        shell.says(free, Ok(Helped::Typed));
        assert!(
            port.turn(&ctx, &mut shell),
            "the prompt needs the keyboard now"
        );
        assert_eq!(port.typed.as_ref().unwrap().port, 3001);
        // The command shows a moment later, and stays until someone starts it.
        let line = format!("$ {COMMAND}");
        shell.draws(&["$ npm run dev", "Error: Port 3000 is already in use", &line]);
        port.turn(&ctx, &mut shell);
        assert!(port.typed.as_ref().unwrap().shown && port.found().is_some());
        shell.draws(&[&line, "Ready on http://localhost:3001"]);
        port.turn(&ctx, &mut shell);
        assert!(port.typed.is_none() && port.found().is_none());
    }

    #[test]
    fn the_words_before_the_cursor_go_on_over_a_wrapped_row() {
        let frame = Frame {
            rows: vec![cells("$ npm run"), cells(" dev -- X"), cells("         ")],
            background: Rgb(0, 0, 0),
            cursor: Some((7, 1)),
        };
        assert_eq!(before_cursor(&frame), "$ npm run dev --");
        assert!(screen(&frame).contains("run dev -- X"));
    }

    #[test]
    fn the_holder_has_a_name_only_where_this_device_knows_one() {
        let said = |holder, own, name| held(&holder, own, name);
        let program = Holder::Program("node.exe".into());
        assert_eq!(
            said(program, false, None),
            "node.exe uses it, outside Togle."
        );
        assert_eq!(
            said(Holder::Unknown, false, None),
            "Another program uses it."
        );
        let pane = || Holder::Pane(Some("a".into()));
        let own = said(pane(), true, Some("Terminal 2"));
        assert_eq!(own, "A program that this terminal started still uses it.");
        let named = said(pane(), false, Some("the terminal of Codex"));
        assert_eq!(named, "The terminal of Codex uses it.");
        let unnamed = "Another terminal of Togle uses it.";
        assert_eq!(said(pane(), false, None), unnamed);
        assert_eq!(said(Holder::Elsewhere, false, None), unnamed);
    }
}
