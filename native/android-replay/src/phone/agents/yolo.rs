//! What someone reads before a phone turns YOLO on, in the chat of a session
//! and above its terminal.
use super::{DeviceTask, SessionHost, program};
use eframe::egui::Id;
use togle_native_reach::DevicePrompt;
use togle_native_terminal::{
    pages::team::command::{Included, Yolo},
    ui::{AgentMark, agent_caption, provider_for},
};
use togle_session::{Provider, SeenRequest};

pub(in crate::phone) struct YoloReview {
    /// The session, and every command or change that YOLO approves at once.
    pub page: Yolo,
    /// The same requests for the computer that approves them.
    pub seen: Vec<SeenRequest>,
}

impl YoloReview {
    /// `ends` is for a terminal: its YOLO goes when someone leaves it.
    pub fn of(row: &DeviceTask, host: &SessionHost<'_>, ends: bool) -> Self {
        let provider = provider_for(&row.agent);
        let agent = provider
            .map(|known| agent_caption(known, row.profile_label.as_deref()))
            .unwrap_or_else(|| program(row).to_string());
        let mut pending = Vec::new();
        let mut seen = Vec::new();
        // Another request waits that this phone can't show whole.
        let mut there = row.refusal.is_some();
        for request in &row.pending {
            let edits = match request.prompt {
                DevicePrompt::Command(_) => false,
                DevicePrompt::Edit(_) => true,
                DevicePrompt::Question { .. } | DevicePrompt::Other => continue,
            };
            let (Some(review), Ok(id)) = (request.review(), request.id.parse::<u64>()) else {
                there = true;
                continue;
            };
            // A phone knows only the name of the session's folder, so it
            // can't tell whether this is another one.
            let about = [Some(review.folder), review.note];
            pending.push(Included {
                request: id,
                edits,
                command: review.action.into_owned(),
                about: about.into_iter().flatten().map(str::to_owned).collect(),
            });
            seen.push(SeenRequest {
                request: id,
                mark: request.mark().map(str::to_owned),
            });
        }
        let page = Yolo {
            session: Id::new((host.name, &row.key)).value(),
            place: host.name.to_owned(),
            title: host.title(row).to_owned(),
            mark: AgentMark::reported(&row.agent),
            agent,
            folder: row.folder.clone(),
            claude: provider == Some(Provider::Claude),
            pending,
            decides: there.then(|| host.name.to_owned()),
            ends,
        };
        Self { page, seen }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn row(pending: Value) -> DeviceTask {
        serde_json::from_value(json!({"key": "7", "title": "Export", "folder": "web",
            "agent": "claude", "state": "waiting", "canRead": true, "pending": pending}))
        .expect("a session")
    }

    const HOST: SessionHost<'static> = SessionHost {
        name: "Studio PC",
        server: false,
        names: None,
    };

    /// YOLO says yes to all of them at once, so the person reads each one, and
    /// the computer hears which ones they were.
    #[test]
    fn every_command_that_waits_is_in_the_review() {
        let approval = "a".repeat(43);
        let row = row(json!([
            {"id": "4", "kind": "command", "command": "cargo test", "folder": "D:/web",
                "approval": approval, "mark": "ab"},
            {"id": "5", "kind": "question", "question": "Which one?", "choices": ["New"]},
            {"id": "6", "kind": "edit", "files": ["src/a.rs"], "folder": "D:/web",
                "approval": approval},
            {"id": "8", "kind": "command", "command": "rm -rf old", "folder": "D:/web/old",
                "note": "Runs in the background.", "approval": approval, "mark": "cd"}
        ]));
        let YoloReview { page, seen } = YoloReview::of(&row, &HOST, false);
        let shown = page.pending.iter().map(|one| (&*one.command, one.edits));
        assert_eq!(
            shown.collect::<Vec<_>>(),
            [
                ("cargo test", false),
                ("src/a.rs", true),
                ("rm -rf old", false)
            ]
        );
        assert_eq!(
            page.pending[2].about,
            ["D:/web/old", "Runs in the background."]
        );
        assert_eq!((page.decides, page.claude), (None, true));
        let seen: Vec<_> = seen
            .into_iter()
            .map(|one| (one.request, one.mark))
            .collect();
        let mark = |mark: &str| Some(mark.to_owned());
        assert_eq!(seen, [(4, mark("ab")), (6, None), (8, mark("cd"))]);
    }

    /// Its computer decides about it, and approves nothing in its place.
    #[test]
    fn a_command_that_this_phone_cannot_show_is_not_approved_from_here() {
        let hidden = "Review this command on its computer";
        let approval = "a".repeat(43);
        let mut row = row(json!([{"id": "4", "kind": "command", "command": hidden,
            "folder": "D:/web", "approval": approval}]));
        let decides = |row: &DeviceTask| YoloReview::of(row, &HOST, false).page.decides;
        assert_eq!(decides(&row).as_deref(), Some("Studio PC"));
        let review = YoloReview::of(&row, &HOST, false);
        assert!(review.page.pending.is_empty() && review.seen.is_empty());
        row.pending.clear();
        assert_eq!(decides(&row), None);
        let refusal = json!({"request": "4", "why": "hidden", "token": "t".repeat(43)});
        row.refusal = serde_json::from_value(refusal).expect("a refusal");
        assert_eq!(decides(&row).as_deref(), Some("Studio PC"));
    }
}
