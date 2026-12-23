//! The conversations that this phone showed last. They stay in memory while
//! the app runs, so a page opens with what was read last and someone can read
//! on while a computer is away, as `ReportUsage.tsx` does in the original.
use super::History;
use togle_native_reach::{DeviceChat, DeviceTasks};

/// The newest ones stay.
const MOST: usize = 12;

struct Conversation {
    host: String,
    chat: DeviceChat,
    history: History,
}

impl Conversation {
    fn is(&self, host: &str, task: &str) -> bool {
        self.host == host && self.chat.task == task
    }
}

#[derive(Default)]
pub(in crate::phone) struct Kept(Vec<Conversation>);

impl Kept {
    pub fn keep(&mut self, host: String, chat: DeviceChat, mut history: History) {
        self.0.retain(|kept| !kept.is(&host, &chat.task));
        history.rest();
        self.0.push(Conversation {
            host,
            chat,
            history,
        });
        let over = self.0.len().saturating_sub(MOST);
        self.0.drain(..over);
    }

    pub fn take(&mut self, host: &str, task: &str) -> Option<(DeviceChat, History)> {
        let index = self.0.iter().position(|kept| kept.is(host, task))?;
        let kept = self.0.remove(index);
        Some((kept.chat, kept.history))
    }

    /// A device says what it shares now. What this phone may no longer read
    /// there goes at once.
    pub fn follow(&mut self, host: &str, report: &DeviceTasks) {
        self.0.retain(|kept| {
            let mut rows = report.tasks.iter();
            kept.host != host || rows.any(|row| row.can_read && row.key == kept.chat.task)
        });
    }

    /// Only these devices still belong to the group.
    pub fn only(&mut self, devices: &[(String, String)]) {
        self.0
            .retain(|kept| devices.iter().any(|(id, _)| *id == kept.host));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn chat(task: &str, text: &str) -> DeviceChat {
        let line = json!({"kind": "agent", "text": text});
        serde_json::from_value(json!({"task": task, "activity": [line]})).unwrap()
    }

    fn keep(kept: &mut Kept, host: &str, task: &str) {
        kept.keep(host.into(), chat(task, "Done"), History::default());
    }

    #[test]
    fn the_newest_conversations_stay() {
        let mut kept = Kept::default();
        for task in 0..MOST + 2 {
            keep(&mut kept, "pc", &task.to_string());
        }
        assert!(kept.take("pc", "0").is_none() && kept.take("pc", "1").is_none());
        let (read, _) = kept.take("pc", "2").unwrap();
        assert_eq!(read.activity[0].text, "Done");
        assert!(kept.take("pc", "2").is_none(), "the page has it now");
        kept.keep("pc".into(), chat("3", "Newer"), History::default());
        let (read, _) = kept.take("pc", "3").unwrap();
        assert_eq!(read.activity[0].text, "Newer");
        assert!(kept.take("pc", "3").is_none());
    }

    #[test]
    fn a_device_takes_back_what_it_stops_sharing() {
        let mut kept = Kept::default();
        for (host, task) in [("pc", "1"), ("pc", "2"), ("pc", "3"), ("vps", "1")] {
            keep(&mut kept, host, task);
        }
        let row = |key: &str, read: bool| {
            json!({
                "key": key, "title": "CLI", "folder": "project", "state": "idle", "canRead": read
            })
        };
        let report = json!({"tasks": [row("1", true), row("2", false)]});
        kept.follow("pc", &serde_json::from_value(report).unwrap());
        assert!(kept.take("pc", "2").is_none() && kept.take("pc", "3").is_none());
        assert!(kept.take("pc", "1").is_some());
        kept.only(&[("pc".into(), "PC".into())]);
        assert!(kept.take("vps", "1").is_none());
    }
}
