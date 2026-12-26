//! Chooses the sessions that a goal follows.
use super::{
    GoalTarget, GoalView,
    editor::Edit,
    sessions::{matches, runs_on},
    view::{Press, put, small},
};
use crate::{
    pages::settings::{Button, Choice, Field, Line, Part, Row},
    ui::{SessionNames, title_without_provider},
    view::Look,
};
use egui::Ui;
use togle_session::goals::{GoalSession, MAX_SOURCES};

/// The list has this many sessions before someone asks for more.
const FIRST: usize = 24;

#[derive(Default)]
pub(super) struct Picker {
    filter: String,
    more: usize,
}

impl Picker {
    pub(super) fn more(&mut self) {
        self.more += 50;
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        view: &GoalView,
        host: &str,
        chosen: &[GoalTarget],
    ) -> Option<Press> {
        let search = Field::new("Search sessions", &mut self.filter)
            .hint("Find a session, device or project");
        put(ui, "search", vec![Part::Line(search.into())]);

        let mut count = Row::new(format!("{} of {MAX_SOURCES} selected", chosen.len()));
        if !chosen.is_empty() {
            count = count.button(Button::new(Look::Text, "Clear", Press::Edit(Edit::Empty)));
        }
        let mut parts = vec![Part::Line(count.into())];
        if chosen.iter().any(|target| view.session(target).is_none()) {
            let gone = Press::Edit(Edit::Gone);
            let gone = Button::new(Look::Outline, "Remove unavailable sessions", gone);
            parts.push(gone.into());
        }
        let names = SessionNames::new(
            view.sessions
                .iter()
                .map(|row| (row.target.key(), &row.title)),
        );
        let title = |row: &GoalSession| {
            let title = names.display(&row.target.key(), &row.title);
            title_without_provider(title, Some(row.agent)).to_owned()
        };
        let rows = view.sessions.iter().map(|row| (row, title(row)));
        let rows: Vec<_> = rows
            .filter(|(row, title)| matches(row, host, title, &self.filter))
            .collect();
        if rows.is_empty() {
            parts.push(small("No matching sessions."));
        } else {
            let shown = rows.iter().take(FIRST + self.more).map(|(row, title)| {
                let on = chosen.contains(&row.target);
                let state = row.state.label();
                let toggle = Press::Edit(Edit::Toggle(row.target.clone()));
                Choice::new(title, toggle)
                    .note(format!("{} · {state}", runs_on(row, title, host)))
                    .label(format!("{title}\n{} · {state}", row.project))
                    .on(on)
                    .when(on || chosen.len() < MAX_SOURCES)
            });
            parts.push(Part::Line(Line::List(shown.collect())));
        }
        if rows.len() > FIRST + self.more {
            let more = Press::Edit(Edit::More);
            parts.push(Button::new(Look::Text, "Show more sessions", more).into());
        }
        put(ui, "sessions", parts)
    }
}
