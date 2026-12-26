use super::*;
use std::{collections::VecDeque, io, sync::mpsc::TryRecvError};
use togle_session::{Rgb, shell::Output};

/// A host that answers in this order.
#[derive(Default)]
struct Host {
    asked: Vec<Action>,
    says: VecDeque<Reply>,
}

impl Host {
    fn says(says: impl IntoIterator<Item = Reply>) -> Self {
        Self {
            says: says.into_iter().collect(),
            ..Self::default()
        }
    }
}

impl TerminalClient for Host {
    fn generation(&self) -> u64 {
        0
    }

    fn call(&mut self, action: Action) -> io::Result<Reply> {
        self.asked.push(action);
        Ok(self.says.pop_front().expect("nothing more to say"))
    }
}

/// A shell on a paired computer with its newest screen.
fn shell() -> Pane {
    let mut pane = Pane {
        handle: Some(5),
        helps: true,
        ..Pane::default()
    };
    pane.screen.frame = Some(Frame {
        rows: Vec::new(),
        background: Rgb(0, 0, 0),
        cursor: None,
    });
    pane
}

#[test]
fn a_question_goes_to_the_computer_of_the_shell_and_its_answer_comes_once() {
    let ctx = Context::default();
    let mut pane = shell();
    let answer = pane.ask(&ctx, Help::Output);
    let output = Output {
        command: Some("npm test".into()),
        lines: vec!["ok\u{200b}".into()],
        cut: false,
    };
    let mut host = Host::says([
        Reply::DeviceReadTicket(9),
        Reply::DeviceReadPending,
        Reply::ShellOutput(output),
    ]);
    for _ in 0..2 {
        pane.answer(&ctx, &mut host);
        assert_eq!(answer.try_recv(), Err(TryRecvError::Empty));
    }
    pane.answer(&ctx, &mut host);
    let Ok(Ok(Helped::Output(said))) = answer.try_recv() else {
        panic!("no output");
    };
    // Signs that nobody sees don't get past this computer either.
    assert_eq!(said.lines, ["ok"]);
    pane.answer(&ctx, &mut host);
    assert!(matches!(
        &host.asked[..],
        [
            Action::PairedTerminal {
                handle: 5,
                request: PairedTerminalRequest::Shell { ask: Help::Output },
            },
            Action::DeviceRead { ticket: 9 },
            Action::DeviceRead { ticket: 9 },
        ]
    ));
}

#[test]
fn a_refusal_another_answer_and_a_lost_terminal_all_end_a_question() {
    let ctx = Context::default();
    let mut pane = shell();
    let answer = pane.ask(&ctx, Help::Port);
    pane.answer(&ctx, &mut Host::says([Reply::Error("No access".into())]));
    assert_eq!(answer.try_recv(), Ok(Err("No access".into())));
    let answer = pane.ask(&ctx, Help::Port);
    pane.answer(&ctx, &mut Host::says([Reply::Ok]));
    assert_eq!(answer.try_recv(), Ok(Err(UNCLEAR.into())));
    let free = Help::Free {
        number: 1,
        port: 3001,
    };
    let answer = pane.ask(&ctx, free);
    pane.handle = None;
    pane.answer(&ctx, &mut Host::default());
    assert_eq!(answer.try_recv(), Err(TryRecvError::Disconnected));
}

#[test]
fn a_shell_is_quiet_only_at_its_newest_line_and_without_keys_on_their_way() {
    let mut pane = shell();
    assert!(pane.able() && pane.runs() && pane.lend());
    assert_eq!(pane.newest().map(|(number, _)| number), Some(0));
    pane.history = 3;
    assert!(pane.newest().is_none());
    pane.history = 0;
    pane.input = "ls".into();
    assert!(pane.typing() && !pane.lend());
    pane.input.clear();
    pane.live.sending = true;
    assert!(!pane.lend());
    pane.live.sending = false;
    pane.read_only = true;
    assert!(!pane.runs() && pane.newest().is_none() && pane.free().is_none());
}

#[test]
fn a_wish_leads_to_the_shell_that_it_names() {
    let ctx = Context::default();
    let mut group = Terminals {
        program: "codex".into(),
        computer: "Studio PC".into(),
        ..Terminals::default()
    };
    for (id, title) in [(None, "Agent terminal"), (Some("a"), "Terminal 2")] {
        let mut pane = shell();
        pane.title = title.into();
        group.panes.insert(id.map(str::to_owned), pane);
    }
    group.arrange(None);
    let names = |group: &mut Terminals, number| group.shell(number).map(|(_, name)| name);
    assert_eq!(
        names(&mut group, 0).as_deref(),
        Some("the terminal of Codex")
    );
    assert_eq!(names(&mut group, 1).as_deref(), Some("Terminal 2"));
    assert_eq!(names(&mut group, 7), None);

    group.follow_wish(&ctx, Wish::Ask(1));
    assert_eq!(group.asked, Some(1));
    group.layout.zoom = Some(PaneId::Primary);
    group.follow_wish(&ctx, Wish::Go(PaneId::Shell(1)));
    assert!(group.layout.current == PaneId::Shell(1) && group.layout.zoom.is_none());
    assert!(group.panes[&Some("a".to_owned())].focus);
    assert!(!group.agent_ended());
    group.panes.get_mut(&None).unwrap().read_only = true;
    assert!(group.agent_ended());
}
