//! Follow-ups from meetings. Each one can become a task.
use super::{Command, Tag, TaskTab};
use eframe::egui;
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};
use togle_native_host::Client;
use togle_native_terminal::ui::{
    BarLead, Density, EntryIntro, Icon, Listed, MenuItem, PageBar, ReviewAction, StartPane, menu,
    page::{ButtonStyle, button},
    review_actions, task_details,
    task_list::{ListFolds, ListRow, ListSearch, RowAction, list_note, list_rows},
};
use togle_session::{Action, Reply, TaskSuggestion};

#[derive(Default)]
pub(super) struct SuggestedPanel {
    rows: Vec<TaskSuggestion>,
    /// The host has sent them at least once.
    listed: bool,
    /// This host is too old to send them.
    missing: bool,
    checked: Option<Instant>,
    /// Why the last read failed.
    unread: Option<String>,
    search: ListSearch,
    /// Shows only the follow-ups of this meeting.
    from: Option<u64>,
    folds: ListFolds,
    selected: Option<u64>,
    /// A narrow window shows the page of the selected one.
    open: bool,
    /// The meeting that someone wants to see.
    meeting: Option<u64>,
    /// The one that someone adds to Tasks (true) or dismisses.
    change: Option<(u64, bool)>,
}

impl SuggestedPanel {
    pub(super) fn take_meeting(&mut self) -> Option<u64> {
        self.meeting.take()
    }

    pub(super) fn unread(&self) -> Option<&str> {
        self.unread.as_deref()
    }

    /// Whether a narrow window shows the page instead of the list.
    pub(super) fn reads(&self) -> bool {
        self.open && self.selected.is_some()
    }

    pub(super) fn refresh(&mut self, ctx: &egui::Context, client: &mut Client) {
        self.missing = !client.supports_task_suggestions();
        if self.missing {
            return;
        }
        let interval = Duration::from_secs(1);
        ctx.request_repaint_after(interval);
        if self.checked.is_some_and(|last| last.elapsed() < interval) {
            return;
        }
        self.checked = Some(Instant::now());
        self.unread = match client.call(Action::TaskSuggestions) {
            Ok(Reply::TaskSuggestions(rows)) => {
                self.take(rows);
                None
            }
            Ok(Reply::Error(error)) => Some(error),
            _ => Some("Could not read suggested tasks.".into()),
        };
    }

    fn take(&mut self, rows: Vec<TaskSuggestion>) {
        self.rows = rows;
        self.listed = true;
        let rows = &self.rows;
        self.from = self
            .from
            .filter(|meeting| rows.iter().any(|row| row.meeting == *meeting));
        self.selected = self
            .selected
            .filter(|id| rows.iter().any(|row| row.id == *id));
    }

    fn shown(&self) -> Vec<&TaskSuggestion> {
        let query = self.search.text().trim().to_lowercase();
        let rows = self.rows.iter();
        rows.filter(|row| self.from.is_none_or(|meeting| row.meeting == meeting))
            .filter(|row| {
                query.is_empty()
                    || row.text.to_lowercase().contains(&query)
                    || row.meeting_title.to_lowercase().contains(&query)
            })
            .collect()
    }

    /// `entry` draws the box for a new task.
    pub(super) fn list(
        &mut self,
        ui: &mut egui::Ui,
        entry: impl FnOnce(&mut egui::Ui) -> Option<Command>,
    ) -> (Option<TaskTab>, Option<Command>) {
        let meetings: BTreeMap<_, _> = self
            .rows
            .iter()
            .map(|row| (row.meeting, row.meeting_title.clone()))
            .collect();
        let from = self.from.and_then(|meeting| meetings.get(&meeting));
        let tags: Vec<Tag> = from
            .map(|name| (name.clone(), "meeting"))
            .into_iter()
            .collect();
        let header = TaskTab::Suggested.header("suggestions", &tags);
        let head = header.show(ui, &mut self.search, entry);
        menu(&head.filter, |ui| {
            let every = MenuItem::new("All meetings").checked(self.from.is_none());
            if every.show(ui, true) {
                self.from = None;
            }
            for (meeting, name) in &meetings {
                let chosen = self.from == Some(*meeting);
                if MenuItem::new(name).checked(chosen).show(ui, true) {
                    self.from = Some(*meeting);
                }
            }
        });
        if head.cleared.is_some() {
            self.from = None;
        }
        list_rows(ui, "suggested", |ui| self.entries(ui));
        (head.tab, head.entry.flatten())
    }

    fn entries(&mut self, ui: &mut egui::Ui) {
        if self.missing {
            list_note(ui, "Update the Native host to see meeting follow-ups.");
            return;
        }
        let query = self.search.text().trim();
        let filtered = self.from.is_some() || !query.is_empty();
        let filter = filtered.then(|| egui::Id::new((self.from, query)));
        let mut folds = std::mem::take(&mut self.folds);
        let shown = self.shown();
        if shown.is_empty() {
            self.folds = folds;
            if filtered {
                list_note(ui, "No matching suggestions.");
            } else if self.listed {
                let text = "No suggested tasks yet. Meeting follow-ups will appear here.";
                list_note(ui, text);
            }
            return;
        }
        let count = (shown.len(), "suggestions");
        let (mut chosen, mut added) = (None, None);
        if folds.group(ui, "From meetings", count, filter) {
            for row in shown {
                let shown = ListRow {
                    sign: Icon::Calendar.into(),
                    title: &row.text,
                    state: None,
                    detail: &row.meeting_title,
                    selected: self.selected == Some(row.id),
                    action: RowAction::Add("Add to Tasks"),
                };
                let shown = ui.push_id(row.id, |ui| shown.show(ui)).inner;
                if shown.button.is_some_and(|button| button.clicked()) {
                    added = Some(row.id);
                } else if shown.row.clicked() {
                    chosen = Some(row.id);
                }
            }
        }
        self.folds = folds;
        if let Some(id) = chosen {
            self.selected = Some(id);
            self.open = true;
        }
        if let Some(id) = added {
            self.change = Some((id, true));
        }
    }

    pub(super) fn page(&mut self, ui: &mut egui::Ui, alone: bool) {
        let mut rows = self.rows.iter();
        let Some(row) = rows.find(|row| Some(row.id) == self.selected) else {
            StartPane {
                listed: Listed::Suggestions,
                title: "Suggested tasks",
                text: "Add a follow-up to keep it in Tasks.",
                action: None,
            }
            .show(ui);
            return;
        };
        let bar = PageBar {
            title: &row.text,
            alone,
            lead: Some(BarLead::From(Icon::Calendar, &row.meeting_title)),
        };
        let (back, opens) = bar.show(ui, |ui, _| {
            let open = ReviewAction::OpenMeeting.button(ui, Density::Desktop, true);
            open.clicked()
        });
        if back {
            self.open = false;
            ui.ctx().request_repaint();
        }
        if opens {
            self.meeting = Some(row.meeting);
        }
        let id = egui::Id::new(("suggestion", row.id));
        let change = task_details(ui, id, |ui| {
            // The bar names the meeting unless the way back takes its place.
            let intro = EntryIntro {
                title: &row.text,
                brief: None,
                sign: Icon::Calendar.into(),
                state: None,
                detail: if alone {
                    &row.meeting_title
                } else {
                    "Follow-up from a meeting"
                },
                account: None,
            };
            intro.show(ui);
            review_actions(ui, |ui| {
                let press = |ui: &mut egui::Ui, label, style| {
                    button(ui, Density::Desktop, label, style, true).clicked()
                };
                let add = press(ui, "Add to Tasks", ButtonStyle::Primary);
                let dismiss = press(ui, "Dismiss", ButtonStyle::Secondary);
                (add || dismiss).then_some((row.id, add))
            })
        });
        self.change = change.or(self.change.take());
    }

    /// Sends what someone decided. Returns what to say about it.
    pub(super) fn settle(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
    ) -> Option<Result<&'static str, String>> {
        let (id, add) = self.change.take()?;
        self.checked = None;
        ctx.request_repaint();
        Some(
            match client.call(Action::ResolveTaskSuggestion { id, add }) {
                Ok(Reply::TaskSuggestionResolved { task }) => {
                    self.resolved(id);
                    Ok(if task.is_some() {
                        "Added to Tasks"
                    } else {
                        "Suggestion dismissed"
                    })
                }
                Ok(Reply::Error(error)) => Err(error),
                _ => Err("Could not update this suggestion.".into()),
            },
        )
    }

    /// The next one takes the place of a decided one on the page.
    fn resolved(&mut self, id: u64) {
        if self.selected == Some(id) {
            let shown = self.shown();
            let place = shown.iter().position(|row| row.id == id);
            self.selected = place.and_then(|place| {
                let after = shown.get(place + 1);
                let next = after.or_else(|| shown.get(place.checked_sub(1)?));
                next.map(|row| row.id)
            });
            self.open = false;
        }
        self.rows.retain(|row| row.id != id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn suggestion(id: u64, meeting: u64, text: &str) -> TaskSuggestion {
        TaskSuggestion {
            id,
            meeting,
            meeting_title: format!("Meeting {meeting}"),
            text: text.into(),
        }
    }

    fn panel() -> SuggestedPanel {
        let mut panel = SuggestedPanel::default();
        panel.take(vec![
            suggestion(1, 7, "Send the notes"),
            suggestion(2, 8, "Book the room"),
            suggestion(3, 7, "Check the notes"),
        ]);
        panel
    }

    fn ids(panel: &SuggestedPanel) -> Vec<u64> {
        panel.shown().iter().map(|row| row.id).collect()
    }

    #[test]
    fn a_decided_suggestion_gives_its_place_to_the_next_one() {
        let mut panel = panel();
        panel.selected = Some(2);
        panel.open = true;
        panel.resolved(2);
        assert_eq!((panel.selected, ids(&panel)), (Some(3), vec![1, 3]));
        // A narrow window goes back to the list.
        assert!(!panel.reads());
        panel.resolved(3);
        assert_eq!(panel.selected, Some(1));
        panel.resolved(1);
        assert_eq!(panel.selected, None);
    }

    #[test]
    fn another_decision_keeps_the_open_suggestion() {
        let mut panel = panel();
        panel.selected = Some(2);
        panel.open = true;
        panel.resolved(1);
        assert_eq!(panel.selected, Some(2));
        assert!(panel.reads());
    }

    #[test]
    fn a_filter_ends_with_the_last_follow_up_of_its_meeting() {
        let mut panel = panel();
        panel.from = Some(7);
        assert_eq!(ids(&panel), [1, 3]);
        panel.search = ListSearch::of(" CHECK ");
        assert_eq!(ids(&panel), [3]);
        panel.selected = Some(3);
        panel.take(vec![suggestion(2, 8, "Book the room")]);
        assert_eq!((panel.from, panel.selected), (None, None));
    }
}
