//! An Inbox summary grant alone never carries a private conversation.
//! Recheck the peer, shared folder and grant on every read and change.
use crate::reach_setup::Peer;
use crate::server::Host;
use crate::workspace::Workspace;
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use togle_session::{
    DeviceInboxRequest, DeviceInboxResult, InboxCommand, InboxDiscussion, InboxTarget, REPLY_LIMIT,
};

impl Host {
    pub(in crate::server) fn paired_inbox(
        &mut self,
        folder: &crate::reach_setup::SharedFolder,
        peer: &Peer<'_>,
        note: &Value,
    ) -> Result<Value> {
        let id = note["n"]
            .as_str()
            .filter(|n| n.len() == 24 && n.bytes().all(|b| b.is_ascii_hexdigit()))
            .context("Invalid Inbox request")?;
        let result = self
            .inbox_request(folder, peer, note, id)
            .unwrap_or(DeviceInboxResult::Unavailable);
        Ok(json!({"kind":"native-inbox-report","n":id,"response":result}))
    }

    fn inbox_request(
        &mut self,
        folder: &crate::reach_setup::SharedFolder,
        peer: &Peer<'_>,
        note: &Value,
        id: &str,
    ) -> Result<DeviceInboxResult> {
        let Some(grant) = self
            .reach_setup
            .access
            .inbox_epoch(peer.book, peer.pass, folder)?
        else {
            return Ok(DeviceInboxResult::Denied);
        };
        let at = note["at"].as_u64().context("Missing Inbox request time")?;
        ensure!(
            peer.now.saturating_sub(at) <= 60_000 && at <= peer.now.saturating_add(10_000),
            "Expired Inbox request"
        );
        let DeviceInboxRequest { access, command } =
            serde_json::from_value(note["request"].clone())?;
        let target = access.target;
        if grant != access.grant
            || !self.workspace.shared_inbox_target(folder, target)
            || matches!(command, InboxCommand::CreateTask { .. })
        {
            return Ok(DeviceInboxResult::Denied);
        }
        if let InboxCommand::Earlier { before } = &command {
            let view = earlier(&self.workspace, target, before)?;
            return Ok(DeviceInboxResult::Discussion(view));
        }
        // A second copy of these does nothing. Every other one counts once.
        if !matches!(
            command,
            InboxCommand::Read | InboxCommand::Seen | InboxCommand::Write { .. }
        ) {
            ensure!(
                self.reach_setup
                    .access
                    .reserve_reply(peer.pass, id, at, peer.now)?,
                "Already handled this request"
            );
        }
        if matches!(command, InboxCommand::Write { .. }) {
            let view = for_phone(self.workspace.inbox_discussion(target)?)?;
            ensure!(
                !view.note.is_some_and(|note| note.locked),
                "Only its own computer can change this reply"
            );
        }
        let discussion =
            self.inbox
                .handle(&mut self.workspace, &mut self.profiles, target, command)?;
        Ok(DeviceInboxResult::Discussion(for_phone(discussion)?))
    }
}

/// A device names the turns that it has by their number, as long as the report
/// itself keeps the ones before them. More of them come and none goes, so a
/// device can get a turn twice and never misses one.
const HELD: &str = "held ";
/// How much of the archive goes to a device at once.
const PART_BYTES: usize = 64 * 1024;

/// The part of a conversation before the one that a device has.
fn earlier(workspace: &Workspace, target: InboxTarget, before: &str) -> Result<InboxDiscussion> {
    let archived = |before| {
        let view = workspace.earlier_inbox_turns(target, before, PART_BYTES)?;
        for_phone(view)
    };
    let Some(held) = before.strip_prefix(HELD) else {
        return archived(before);
    };
    let held: usize = held.parse()?;
    let mut view = workspace.inbox_discussion(target)?;
    if held >= view.turns.len() && view.earlier.is_some() {
        return archived("");
    }
    view.turns.truncate(view.turns.len().saturating_sub(held));
    newest(view, held)
}

pub(crate) fn for_phone(view: InboxDiscussion) -> Result<InboxDiscussion> {
    newest(view, 0)
}

/// What a message to a device has room for. It has `held` later turns.
fn newest(mut view: InboxDiscussion, held: usize) -> Result<InboxDiscussion> {
    view.task = None;
    let mut remaining = 96 * 1024;
    let mut count = 0;
    for turn in view.turns.iter_mut().rev() {
        turn.text = crate::reach_setup::redacted(&turn.text, 16_000);
        let bytes = serde_json::to_vec(turn)?.len() + 1;
        if bytes > remaining {
            break;
        }
        remaining -= bytes;
        count += 1;
    }
    let left = view.turns.len() - count;
    if left > 0 {
        view.turns.drain(..left);
        view.earlier = Some(format!("{HELD}{}", held + count));
    }
    if let Some(note) = &mut view.note {
        let lines = note.reply.lines().skip_while(|line| line.is_empty());
        let whole = lines.collect::<Vec<_>>().join("\n");
        let shown = crate::reach_setup::redacted(&note.reply, 4 * REPLY_LIMIT);
        note.locked = shown != whole;
        if note.locked {
            note.reply = shown;
        }
        if let Some(asked) = &mut note.asked {
            asked.text = crate::reach_setup::redacted(&asked.text, 16_000);
        }
    }
    Ok(view)
}

#[cfg(test)]
mod tests {
    use super::*;
    use togle_session::{InboxAsked, InboxNote};

    #[test]
    fn a_device_gets_all_turns_in_parts_that_fit_into_a_message() -> Result<()> {
        use crate::workspace::inbox::tests::{fixture, publish, target};
        let (_root, mut ws, job) = fixture()?;
        let long = "x".repeat(6000);
        for index in 0..90 {
            publish(&mut ws, job, &[("a", &format!("Reply {index} {long}"))])?;
        }
        let topic = target(&ws, job, Some(0));
        let part = |view: &InboxDiscussion| {
            let bytes = serde_json::to_vec(&view.turns).unwrap().len();
            assert!(bytes < 100 * 1024 && !view.turns.is_empty(), "{bytes}");
            let texts = view.turns.iter().map(|turn| turn.text.clone());
            texts.collect::<Vec<_>>()
        };
        let view = for_phone(ws.inbox_discussion(topic)?)?;
        let whole = ws.inbox_discussion(topic)?.turns.len();
        assert!(view.turns.len() < whole, "The report has more than fits.");
        let mut all = part(&view);
        let mut before = view.earlier;
        let mut parts = 1;
        while let Some(place) = before {
            let view = earlier(&ws, topic, &place)?;
            all.splice(..0, part(&view));
            before = view.earlier;
            parts += 1;
        }
        assert!(parts > 4);
        all.retain(|text| text.contains("Reply") && !text.starts_with("Private"));
        let number = |text: &String| text.split("Reply ").nth(1)?.split(' ').next()?.parse().ok();
        let numbers: Vec<u32> = all.iter().filter_map(number).collect();
        assert_eq!(numbers, (0..90).collect::<Vec<_>>());
        // Nobody chooses another place with a wrong name.
        assert!(earlier(&ws, topic, "held -1").is_err());
        Ok(())
    }

    #[test]
    fn a_reply_that_a_device_sees_only_in_part_stays_as_it_is() {
        let shown = |reply: &str| {
            let note = InboxNote {
                reply: reply.into(),
                version: 4,
                asked: Some(InboxAsked::default()),
                ..InboxNote::default()
            };
            let view = InboxDiscussion {
                task: Some(3),
                note: Some(note),
                ..InboxDiscussion::default()
            };
            let view = for_phone(view).unwrap();
            assert_eq!(view.task, None);
            view.note.unwrap()
        };
        let plain = shown("Hi Maya,\n\nFriday works.\n");
        assert_eq!((plain.version, plain.locked), (4, false));
        assert_eq!(plain.reply, "Hi Maya,\n\nFriday works.\n");
        let long = "Friday works. ".repeat(500);
        assert_eq!(shown(&long).reply, long);
        let secret = shown("Hi Maya,\npassword: fixture-only-123\nAlex");
        assert!(secret.locked && !secret.reply.contains("fixture-only-123"));
    }
}
