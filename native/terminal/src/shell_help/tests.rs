use super::*;
use togle_session::shell::{Conflict, Holder, Offer};

fn around() -> Around {
    Around {
        panes: vec![
            (11, PaneId::Primary, "the terminal of Codex".into()),
            (21, PaneId::Shell(21), "Terminal 2".into()),
            (22, PaneId::Shell(22), "Terminal 3".into()),
        ],
        ids: Vec::new(),
        computer: "Studio PC".into(),
        agent: "Codex".into(),
        mark: None,
        only_shells: false,
    }
}

fn conflict(holder: Holder) -> Conflict {
    Conflict {
        number: 1,
        port: 3000,
        holder,
        offer: Offer::Full,
    }
}

#[test]
fn the_card_names_who_listens_and_leads_only_to_a_known_terminal() {
    let mut port = Port::default();
    let around = around();
    let mut held = |holder: Holder| port_held(&mut port, 22, holder, &around);
    assert_eq!(
        held(Holder::Session(21)),
        (
            "Terminal 2 uses it.".into(),
            Some((PaneId::Shell(21), "Terminal 2".into()))
        )
    );
    let (words, go) = held(Holder::Session(11));
    assert_eq!(words, "The terminal of Codex uses it.");
    assert_eq!(go, Some((PaneId::Primary, "the terminal of Codex".into())));
    let (words, go) = held(Holder::Session(22));
    assert!(words.contains("this terminal started") && go.is_none());
    let (words, go) = held(Holder::Program("node.exe".into()));
    assert!(words == "node.exe uses it, outside Togle." && go.is_none());
    // Nobody named that session yet.
    let (words, go) = held(Holder::Session(31));
    assert!(words == "Another terminal of Togle uses it." && go.is_none());
    port.other = Some((31, "Storefront".into()));
    let (words, go) = port_held(&mut port, 22, Holder::Session(31), &around);
    assert_eq!(words, "A terminal of “Storefront” uses it.");
    assert_eq!(go, Some((PaneId::Shell(31), "“Storefront”".into())));
}

/// A paired computer calls its terminals by IDs of its own.
#[test]
fn the_card_of_a_paired_computer_finds_the_terminal_by_its_id() {
    let ids = vec![(None, 0), (Some("a".to_owned()), 1)];
    let panes = vec![
        (0, PaneId::Primary, "Agent terminal".to_owned()),
        (1, PaneId::Shell(1), "Terminal 2".to_owned()),
    ];
    let around = Around::paired("Studio PC", "codex", ids.clone(), panes.clone());
    assert!(around.agent == "Codex" && !around.only_shells);
    let mut port = Port::default();
    let mut held = |here, holder| port_held(&mut port, here, holder, &around);
    let (words, go) = held(2, Holder::Pane(None));
    assert_eq!(words, "The terminal of Codex uses it.");
    assert_eq!(go, Some((PaneId::Primary, "the terminal of Codex".into())));
    let (words, go) = held(2, Holder::Pane(Some("a".into())));
    assert_eq!(words, "Terminal 2 uses it.");
    assert_eq!(go, Some((PaneId::Shell(1), "Terminal 2".into())));
    let (words, go) = held(1, Holder::Pane(Some("a".into())));
    assert!(words.contains("this terminal started") && go.is_none());
    for holder in [Holder::Pane(Some("gone".into())), Holder::Elsewhere] {
        let (words, go) = held(1, holder);
        assert!(words == "Another terminal of Togle uses it." && go.is_none());
    }
    let shells = Around::paired("Studio PC", "terminal", ids, panes);
    assert!(shells.only_shells && shells.agent == "agent");
    assert_eq!(shells.name(0).unwrap().1, "Agent terminal");
}

/// An agent whose conversation comes a moment later, or never.
struct Later(Option<Refusal>);

impl Reader for Later {
    fn agent(&self) -> String {
        "Codex".into()
    }

    fn place(&self) -> Result<chat::Place<'_>, Refusal> {
        match &self.0 {
            Some(refusal) => Err(refusal.clone()),
            None => Ok(chat::Place {
                text: "Look at this.",
                quote: None,
                pictures: 0,
                waits: false,
                refused: None,
            }),
        }
    }

    fn put(&mut self, _: &Context, _: &str, _: bool) -> Result<(), String> {
        panic!("nobody pressed anything")
    }

    fn handed(&mut self, _: &Context) -> Option<Handed> {
        panic!("nothing went out")
    }
}

/// Someone presses the button before the conversation is read. The press
/// waits for it, and says why when it takes too long.
#[test]
fn an_output_waits_for_the_conversation_that_it_goes_into() {
    let ctx = Context::default();
    togle_native_terminal::theme::apply_desktop_style(&ctx);
    let soon = Refusal {
        soon: true,
        ..refused("Codex", chat::READS)
    };
    let asked = || {
        let (tell, answer) = std::sync::mpsc::sync_channel(1);
        let lines = ["one failure".to_owned()];
        let output = Output::new(Some("npm test"), lines, false);
        tell.send(Ok(Helped::Output(output))).unwrap();
        ShellHelp {
            reading: Some((21, "Terminal 2".into())),
            output: Some(answer),
            ..ShellHelp::default()
        }
    };
    let turn = |help: &mut ShellHelp, to: &mut Later| {
        let mut note = None;
        let _ = ctx.run(Default::default(), |ctx| {
            note = note.take().or(help.output(ctx, to));
        });
        note
    };
    let (mut help, mut to) = (asked(), Later(Some(soon.clone())));
    for _ in 0..3 {
        assert_eq!(turn(&mut help, &mut to), None);
        assert!(help.text().is_none());
    }
    to.0 = None;
    assert_eq!(turn(&mut help, &mut to), None);
    let words = "Look at this.\n\nTerminal 2 > npm test\none failure";
    assert_eq!(help.text(), Some((words, 1)));
    turn(&mut help, &mut to);
    assert_eq!(help.text(), Some((words, 1)), "one dialog for one press");

    // It never comes, and the shell says so.
    let mut help = asked();
    to.0 = Some(soon.clone());
    assert_eq!(turn(&mut help, &mut to), None);
    let late = Instant::now().checked_sub(PATIENCE).expect("a while ago");
    help.came.as_mut().expect("the output waits").since = late;
    let note = (21, soon.title.clone(), soon.why.clone());
    assert_eq!(turn(&mut help, &mut to), Some(note));
    assert!(help.came.is_none() && help.text().is_none());

    // What doesn't end by itself is said at once.
    let mut help = asked();
    to.0 = Some(no_agent());
    let note = turn(&mut help, &mut to).expect("the reason");
    assert_eq!(note.1, "This session has no agent.");
}

fn port_held(
    port: &mut Port,
    here: u64,
    holder: Holder,
    around: &Around,
) -> (String, Option<(PaneId, String)>) {
    port.held(here, &conflict(holder), around)
}
