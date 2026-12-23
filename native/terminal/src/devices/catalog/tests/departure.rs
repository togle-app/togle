//! Simulate an in-flight write as the user leaves the first of two
//! same-named agents. The new session must never receive the old lease.
use super::*;
use crate::devices::terminal::TerminalClient;
use std::path::Path;
use togle_session::{PairedTerminalRequest, PairedTerminalView};

#[derive(Default)]
struct Connection {
    generation: u64,
    received: Vec<(u64, String)>,
    closed: Vec<u64>,
    waiting: bool,
    wrong_handle: bool,
}

impl TerminalClient for Connection {
    fn generation(&self) -> u64 {
        self.generation
    }

    fn call(&mut self, action: Action) -> std::io::Result<Reply> {
        Ok(match action {
            Action::PairedTerminal {
                handle,
                request: PairedTerminalRequest::Input { text },
            } => {
                self.received.push((handle, text));
                self.waiting = true;
                Reply::DeviceReadTicket(17)
            }
            Action::DeviceRead { ticket: 17 } if std::mem::take(&mut self.waiting) => {
                Reply::DeviceReadPending
            }
            Action::DeviceRead { ticket: 17 } => Reply::PairedTerminal(PairedTerminalView {
                handle: if self.wrong_handle { 502 } else { 501 },
                screen: None,
                panes: None,
                pane_token: None,
                master_ended: false,
                pane_error: None,
                input_notice: None,
                added_pane: None,
                files: false,
            }),
            Action::PairedTerminal {
                handle,
                request: PairedTerminalRequest::Close,
            } => {
                self.closed.push(handle);
                Reply::Ok
            }
            _ => panic!("Departure may only complete existing input or close the original lease"),
        })
    }
}

fn switch(text: &str) -> PairedSessions {
    let mut paired = PairedSessions::default();
    paired.replace_hosts(vec![host("one", "scope")]);
    let mut rows = vec![row("first"), row("second")];
    for session in &mut rows {
        session.title = "Same title".into();
    }
    report(
        paired.catalog.entries.get_mut("one").unwrap(),
        Instant::now(),
        rows,
    );
    paired.device = Some("one".into());
    paired.selected = Some(("first".into(), "Same title".into()));
    paired.terminals.pending_input(501, text);
    paired.select(("second".into(), "Same title".into()));
    assert!(paired.departing.is_some());
    assert!(paired.has_unfinished_input());
    assert!(!paired.terminals.input_pending());
    paired
}

fn poll(paired: &mut PairedSessions, client: &mut Connection) {
    paired.finish_departure(&egui::Context::default(), client, Path::new("unused"));
}

#[test]
fn committed_keys_stay_with_their_original_agent_and_pane() {
    let input = format!("{}雪", "a".repeat(togle_session::INPUT_BYTES - 1));
    let mut paired = switch(&input);
    let mut client = Connection::default();
    for _ in 0..6 {
        poll(&mut paired, &mut client);
    }
    assert!(paired.departing.is_none());
    assert_eq!(client.received.len(), 2);
    assert!(client.received.iter().all(|(id, _)| *id == 501));
    assert_eq!(
        client
            .received
            .iter()
            .map(|(_, s)| s.as_str())
            .collect::<String>(),
        input
    );
    assert_eq!(client.closed, [501]);
    assert!(!paired.has_unfinished_input());
    assert_eq!(paired.selected.unwrap().0, "second");
}

#[test]
fn losing_the_original_grant_or_connection_drops_unsent_input() {
    for reconnect in [true, false] {
        let mut paired = switch("private keys");
        let mut client = Connection::default();
        if reconnect {
            client.generation = 1;
        } else {
            let mut revoked = row("first");
            revoked.terminal = false;
            report(
                paired.catalog.entries.get_mut("one").unwrap(),
                Instant::now(),
                vec![revoked, row("second")],
            );
        }
        poll(&mut paired, &mut client);
        assert!(paired.departing.is_none() && client.received.is_empty());
        assert_eq!(client.closed.is_empty(), reconnect);
    }
}

#[test]
fn changed_handle_cannot_take_over_the_next_chunk() {
    let mut paired = switch(&"x".repeat(togle_session::INPUT_BYTES + 1));
    let mut client = Connection {
        wrong_handle: true,
        ..Default::default()
    };
    for _ in 0..6 {
        poll(&mut paired, &mut client);
    }
    assert!(paired.departing.is_none());
    assert_eq!(client.received.len(), 1);
    assert_eq!(client.closed, [501]);
}
