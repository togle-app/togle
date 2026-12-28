//! A paired device asks about a shell that it has open. Reading the output and
//! the ports takes longer than a key, so the host goes on meanwhile. The right
//! of the device can end in that time, and the answer waits for a second look.
use super::{Host, Mutex, gate_closed, terminals::Found};
use crate::reach_setup::{Caller, Peer, ShellQuestion, now};
use anyhow::Result;
use serde_json::Value;
use togle_native_reach::{DeviceKind, check_device_protocol};
use togle_session::shell::Helped;

/// None for every other request, and for a device without the right. The
/// ordinary way refuses that one and ends what it has open.
pub(super) fn answer(
    host: &Mutex<Host>,
    folder: &crate::reach_setup::SharedFolder,
    from: &Caller<'_>,
    note: &Value,
) -> Option<Value> {
    if !ShellQuestion::asks(note) {
        return None;
    }
    let (asked, terminals) = {
        let mut host = host.lock().unwrap();
        let asked = host.asked_about(folder, from, note)?;
        (asked, host.terminals.clone())
    };
    let found = asked.and_then(|question| terminals.look(question.session, question.help));
    let mut host = host.lock().unwrap();
    let said = match found {
        Ok(found) => {
            let asked = host.asked_about(folder, from, note)?;
            asked.and_then(|question| {
                let helped = match found {
                    Found::Said(helped) => helped,
                    Found::Command(command) => {
                        host.terminals.type_command(None, command)?;
                        Helped::Typed
                    }
                };
                Ok((question, helped))
            })
        }
        Err(error) => Err(error),
    };
    Some(ShellQuestion::answer(note, &host.sessions, said))
}

impl Host {
    fn asked_about(
        &mut self,
        folder: &crate::reach_setup::SharedFolder,
        from: &Caller<'_>,
        note: &Value,
    ) -> Option<Result<ShellQuestion>> {
        let rests = self.shutting_down || gate_closed(self.update_gate.as_deref());
        if rests || check_device_protocol(note).is_err() {
            return None;
        }
        let now = now().ok()?;
        let pass = from.book.trusted(from.device, now)?;
        let may = self.reach_setup.access.terminal(from.book, pass);
        if pass.role == DeviceKind::Server || !may.is_ok_and(|may| may) {
            return None;
        }
        let peer = Peer {
            book: from.book,
            pass,
            now,
            connection: from.connection,
        };
        self.device_terminals
            .question(&self.sessions, folder, &peer, note)
    }
}
