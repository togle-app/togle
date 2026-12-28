//! A test in the place of the worker, for the whole app beside made-up
//! computers. It shows screens and answers what the page asks.
use super::{
    KeptScreens, LiveTerminal, Message,
    commands::{Delivery, channel},
    panes::Rendered,
    shells::Tell,
    worker::Shared,
};
use eframe::egui::Context;
use std::{collections::VecDeque, sync::mpsc::Receiver};
use togle_native_terminal::{Cell, Frame, Rgb, canvas::ScreenPlace};
use togle_session::{
    AgentStatus, PaneOffer, SharedTerminalPane,
    shell::{Conflict, Help, Helped},
};

const COLUMNS: usize = 60;
const ROWS: usize = 24;

pub(in crate::phone) struct Played {
    input: Receiver<Delivery>,
    shared: Shared,
    screens: KeptScreens,
    host: String,
    task: String,
    offer: PaneOffer,
    /// The tab that the page selected last.
    pane: Option<String>,
    questions: VecDeque<(Help, Tell)>,
    /// What the last command of the shell found, for as long as it is true.
    pub port: Option<Conflict>,
    /// Everything that someone typed.
    pub typed: String,
    /// What the terminal says about its agent.
    pub status: AgentStatus,
}

fn row(line: &str) -> Vec<Cell> {
    let cell = |letter: char| Cell {
        style: Default::default(),
        text: letter.into(),
        foreground: Rgb(200, 200, 200),
        background: Rgb(0, 0, 0),
        selected: false,
    };
    format!("{line:<COLUMNS$}").chars().map(cell).collect()
}

impl LiveTerminal {
    /// The test answers this page from now on.
    pub(in crate::phone) fn play(&mut self, ctx: &Context) -> Played {
        self.shared = Shared::new(ctx.clone());
        let (worker, input) = channel(16, self.shared.bell.clone());
        self.worker = worker;
        self.input = None;
        self.played = true;
        self.error = None;
        let panes = self.panes.iter().map(|pane| SharedTerminalPane {
            id: pane.id.clone(),
            label: pane.label.clone().unwrap_or("Project shell".into()),
        });
        Played {
            input,
            shared: self.shared.clone(),
            screens: self.screens.clone(),
            host: self.host.clone(),
            task: self.task.key.clone(),
            offer: PaneOffer {
                master_ended: false,
                token: "t".repeat(22),
                panes: panes.collect(),
            },
            pane: self.selected_pane(),
            questions: VecDeque::new(),
            port: None,
            typed: String::new(),
            status: AgentStatus::Ready,
        }
    }
}

impl Played {
    /// Takes what the page sent, and says at once who holds the port.
    pub fn hear(&mut self) {
        for (message, _) in self.input.try_iter() {
            match message {
                Message::Select(pane) => {
                    self.pane = pane;
                    self.questions.clear();
                }
                Message::Keys { bytes, .. } => self.typed += &bytes,
                Message::Shell {
                    help: Help::Port,
                    tell,
                    ..
                } => {
                    let _ = tell.send(Ok(Helped::Port(self.port.clone())));
                }
                Message::Shell { help, tell, .. } => self.questions.push_back((help, tell)),
                _ => {}
            }
        }
    }

    /// The selected terminal shows these lines, with the cursor at the end of
    /// the last one. The host answers questions about every shell.
    pub fn shows(&mut self, lines: &[&str]) {
        self.hear();
        let mut rows: Vec<_> = lines.iter().map(|line| row(line)).collect();
        rows.resize(ROWS, row(""));
        let last = lines.last().map_or(0, |line| line.chars().count());
        let frame = Frame {
            rows,
            background: Rgb(0, 0, 0),
            cursor: Some((last as u16, lines.len().saturating_sub(1) as u16)),
        };
        self.shared.mailbox().result = Some(Ok(Rendered {
            pane: self.pane.clone(),
            frame: Some(frame),
            marks: Default::default(),
            place: Some(ScreenPlace::default()),
            frame_taken: None,
            taken: None,
            instant: true,
            helps: self.pane.is_some(),
            history: 0,
            yolo: None,
            usage: None,
            offer: Some(self.offer.clone()),
            agent_status: Some(self.status),
        }));
    }

    /// Answers the question that the page asked. False when it asked nothing.
    pub fn answers(&mut self, help: Help, said: Result<Helped, String>) -> bool {
        self.hear();
        let Some((asked, tell)) = self.questions.pop_front() else {
            return false;
        };
        assert_eq!(asked, help);
        let _ = tell.send(said);
        true
    }

    /// The computer took the right to this terminal away.
    pub fn ends(&mut self, why: &str) {
        self.hear();
        self.shared
            .withdraw(&self.screens, &self.host, &self.task, Some(why.into()));
        self.questions.clear();
    }
}
