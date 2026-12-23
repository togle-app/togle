//! The recap that paired devices see. The person reads and changes every word before it leaves the private notes.
use super::parts::{Foot, FootAnswer, problem, sheet_title};
use crate::{
    theme::palette,
    ui::{
        Density, Dialog,
        page::{ButtonStyle, Field},
        paragraph,
    },
};
use egui::{Context, FontId, Id};
use togle_session::MeetingRecap;

const TEXT_LIMIT: usize = 6_000;
const MOST: usize = 20;
const LONGEST: usize = 300;

#[derive(Clone, Debug)]
pub struct RecapEditor {
    meeting: u64,
    version: u64,
    text: String,
    follow_ups: String,
    fresh: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RecapEvent {
    Close,
    Save {
        version: u64,
        text: String,
        follow_ups: Vec<String>,
    },
}

impl RecapEditor {
    /// Starts with the shared recap, or with the notes of the call and the person's to-dos in them.
    pub fn new(
        meeting: u64,
        version: u64,
        recap: Option<&MeetingRecap>,
        notes: Option<&str>,
        todos: &[String],
    ) -> Self {
        let (text, follow_ups) = match recap {
            Some(recap) => (recap.text.clone(), recap.follow_ups.join("\n")),
            None => {
                let notes = notes.unwrap_or_default().trim();
                let text = notes.chars().take(TEXT_LIMIT).collect();
                (text, todos.join("\n"))
            }
        };
        Self {
            meeting,
            version,
            text,
            follow_ups,
            fresh: true,
        }
    }

    pub fn meeting(&self) -> u64 {
        self.meeting
    }

    fn lines(&self) -> Vec<String> {
        self.follow_ups
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_owned)
            .collect()
    }

    fn valid(&self) -> bool {
        let lines = self.lines();
        lines.len() <= MOST && lines.iter().all(|line| line.chars().count() <= LONGEST)
    }

    /// `version` is the meeting as the computer has it now.
    pub fn show(
        &mut self,
        ctx: &Context,
        version: Option<u64>,
        working: bool,
        failed: Option<&str>,
    ) -> Option<RecapEvent> {
        let id = Id::new("meeting-recap");
        let shown = Dialog::new(id, Density::Desktop)
            .sheet(410.)
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 0.;
                if sheet_title(ui, "Review meeting recap") {
                    return Some(RecapEvent::Close);
                }
                ui.add_space(13.);
                let muted = palette(ui.visuals()).muted;
                let text = "Only the text below appears on your paired devices. Guests receive nothing. Your transcript and live conversation stay on this computer.";
                paragraph(ui, text, FontId::proportional(13.), muted, 19.2);
                ui.add_space(13.);
                let field = Field::text("Recap", "", TEXT_LIMIT, 6);
                let field = field.show(ui, Density::Desktop, &mut self.text);
                if std::mem::take(&mut self.fresh) {
                    field.request_focus();
                }
                ui.add_space(12.);
                let label = "Suggested tasks · one per line";
                let field = Field::text(label, "", TEXT_LIMIT + MOST, 3);
                field.show(ui, Density::Desktop, &mut self.follow_ups);
                let current = version == Some(self.version);
                let alert = if !current && !working {
                    Some("This meeting changed. Reopen the recap to review the latest notes.")
                } else if !self.valid() {
                    Some("Add up to 20 follow-ups of 300 characters each.")
                } else {
                    failed
                };
                if let Some(text) = alert {
                    ui.add_space(12.);
                    problem(ui, text);
                }
                ui.add_space(19.);
                let ready = current && self.valid() && !self.text.trim().is_empty();
                let foot = Foot {
                    main: if working { "Saving…" } else { "Share recap" },
                    style: ButtonStyle::Primary,
                    enabled: ready && !working,
                    other: "Cancel",
                    left: None,
                };
                match foot.show(ui)? {
                    FootAnswer::Main => Some(RecapEvent::Save {
                        version: self.version,
                        text: self.text.trim().to_owned(),
                        follow_ups: self.lines(),
                    }),
                    FootAnswer::Other | FootAnswer::Left => Some(RecapEvent::Close),
                }
            });
        if shown.inner.is_none() && shown.should_close() {
            return Some(RecapEvent::Close);
        }
        shown.inner
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recap_starts_with_the_notes_and_keeps_what_was_shared() {
        let todos = vec!["Send the prices".to_owned()];
        let editor = RecapEditor::new(3, 1, None, Some(" We agreed. "), &todos);
        assert_eq!(
            (editor.text.as_str(), editor.lines()),
            ("We agreed.", todos.clone())
        );
        let recap = MeetingRecap {
            text: "Short".into(),
            at: 0,
            follow_ups: Vec::new(),
        };
        let editor = RecapEditor::new(3, 1, Some(&recap), Some("Notes"), &todos);
        assert_eq!(editor.text, "Short");
        assert!(editor.lines().is_empty());
    }

    #[test]
    fn twenty_short_follow_ups_are_the_most() {
        let mut editor = RecapEditor::new(3, 1, None, None, &[]);
        editor.follow_ups = "one\n\n two \n".into();
        assert_eq!(editor.lines(), ["one", "two"]);
        assert!(editor.valid());
        editor.follow_ups = "x\n".repeat(21);
        assert!(!editor.valid());
        editor.follow_ups = "x".repeat(301);
        assert!(!editor.valid());
    }
}
