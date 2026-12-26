//! Starting a master and delivering its first message are separate actions.
//! Retry a read while the CLI opens. Neither write is retried.
use super::{DeviceReader, now, random_id};
use anyhow::{Context, Result, bail, ensure};
use serde_json::json;
use std::time::{Duration, Instant};
use togle_session::task_launch::{Linked, Outcome, Receipt, Start, valid_prompt};

impl DeviceReader {
    pub fn start_project_task(&mut self, start: &Start, text: &str) -> Result<Receipt> {
        ensure!(valid_prompt(text), "Review the task instructions first.");
        let value = self
            .native_request("native-start-task", serde_json::to_value(start)?)
            .context(
                "Check Sessions before trying again. The computer did not confirm the new session.",
            )?;
        let master = match serde_json::from_value::<Outcome>(value)? {
            Outcome::Started(id)
                if id
                    .parse::<u64>()
                    .is_ok_and(|n| n > 0 && n.to_string() == id) =>
            {
                id
            }
            Outcome::Denied => bail!("The computer no longer allows starting a task."),
            Outcome::Changed => {
                bail!("The agent, project or permission changed. Review the latest list.")
            }
            _ => bail!("Check Sessions before trying again. No new task was confirmed."),
        };
        // Once the session exists, even an uncertain reply belongs there.
        // Return its exact key so the person can inspect the terminal.
        let task = self
            .link_first_message(&master, text, start.personal)
            .ok()
            .flatten();
        Ok(Receipt { master, task })
    }

    fn link_first_message(
        &mut self,
        master: &str,
        text: &str,
        personal: bool,
    ) -> Result<Option<Linked>> {
        let limit = Instant::now() + Duration::from_secs(12);
        let tag = loop {
            let chat = self.chat(master)?;
            if chat.task != master
                || chat.state.as_deref() == Some("stopped")
                || chat.pending.as_ref().is_some_and(|rows| !rows.is_empty())
                || Instant::now() >= limit
            {
                return Ok(None);
            }
            if chat.can_send == Some(true)
                && chat.native_terminal == Some(true)
                && let Some(tag) = chat.conversation
            {
                break tag;
            }
            std::thread::sleep(Duration::from_millis(220));
        };
        let token = || -> Result<String> {
            Ok(random_id::<12>()?
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect())
        };
        let n = token()?;
        let at = now()?;
        let mut act = togle_session::quote::send_message(master, &token()?, at, text, None);
        act["conversation"] = json!(tag);
        let request = json!({"kind":"act","at":at,"n":n,"act":act,"linkTask":true});
        let reply = self.query(&request, |row| row["kind"] == "acted" && row["n"] == n)?;
        Ok(confirmed(&reply, master, personal))
    }
}

fn confirmed(reply: &serde_json::Value, master: &str, personal: bool) -> Option<Linked> {
    if reply["ok"] != true || !togle_session::confirms_delivery(reply["delivery"].as_str()) {
        return None;
    }
    match (
        personal,
        reply.get("linkedPersonal"),
        reply.get("linkedTask"),
    ) {
        (true, Some(id), None) if id.as_str() == Some(master) => Some(Linked::Personal),
        (false, None, Some(id)) => id.as_u64().filter(|id| *id > 0).map(Linked::Shared),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_reviewed_kind_of_task_and_master_can_be_confirmed() {
        let personal = json!({"ok":true,"delivery":"queued","linkedPersonal":"41"});
        assert_eq!(confirmed(&personal, "41", true), Some(Linked::Personal));
        assert_eq!(confirmed(&personal, "42", true), None);
        assert_eq!(confirmed(&personal, "41", false), None);
        let mut shared = json!({"ok":true,"delivery":"sent","linkedTask":72});
        assert_eq!(confirmed(&shared, "41", false), Some(Linked::Shared(72)));
        assert_eq!(confirmed(&shared, "41", true), None);
        shared["linkedPersonal"] = json!("41");
        assert_eq!(confirmed(&shared, "41", true), None);
        assert_eq!(confirmed(&shared, "41", false), None);
        for (field, value) in [("ok", json!(false)), ("delivery", json!(null))] {
            let mut failed = personal.clone();
            failed[field] = value;
            assert_eq!(confirmed(&failed, "41", true), None);
        }
    }
}
