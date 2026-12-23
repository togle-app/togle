//! Chooses the sessions that a goal follows. The phone groups them by agent
//! and computer. The desktop shows one list.
use super::{
    Density, GoalTarget, GoalView,
    sessions::{color, matches, runner, runs_on},
};
use crate::ui::{
    SessionNames,
    page::{Card, Field, Item, SmallStyle, Words, line, small_button},
    title_without_provider,
};
use egui::Ui;
use togle_session::goals::{GoalSession, MAX_SOURCES};

/// The desktop shows this many sessions before someone asks for more.
const FIRST: usize = 24;

#[derive(Default)]
pub(super) struct Picker {
    filter: String,
    more: usize,
}

struct List<'a> {
    density: Density,
    view: &'a GoalView,
    host: &'a str,
    names: SessionNames,
}

impl Picker {
    /// Returns whether the choice changed.
    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        density: Density,
        view: &GoalView,
        host: &str,
        chosen: &mut Vec<GoalTarget>,
    ) -> bool {
        let before = chosen.clone();
        let names = SessionNames::new(
            view.sessions
                .iter()
                .map(|row| (row.target.key(), &row.title)),
        );
        let list = List {
            density,
            view,
            host,
            names,
        };
        match density {
            Density::Desktop => {
                self.search(ui, density, view);
                count(ui, density, chosen);
                remove_missing(ui, density, view, chosen);
                self.desktop(ui, &list, chosen);
            }
            Density::Touch => {
                count(ui, density, chosen);
                self.search(ui, density, view);
                self.phone(ui, &list, chosen);
                remove_missing(ui, density, view, chosen);
            }
        }
        *chosen != before
    }

    fn search(&mut self, ui: &mut Ui, density: Density, view: &GoalView) {
        let hint = match density {
            Density::Desktop => "Find a session, device or project",
            Density::Touch if view.sessions.len() > 5 => "Agent, project or device",
            Density::Touch => return,
        };
        Field::search("Search sessions", hint).show(ui, density, &mut self.filter);
    }

    fn found<'a>(&self, list: &'a List<'_>) -> Vec<(&'a GoalSession, &'a str)> {
        let rows = list.view.sessions.iter().map(|row| (row, list.title(row)));
        rows.filter(|(row, title)| matches(row, list.host, title, &self.filter))
            .collect()
    }

    fn desktop(&mut self, ui: &mut Ui, list: &List<'_>, chosen: &mut Vec<GoalTarget>) {
        let rows = self.found(list);
        if rows.is_empty() {
            Words::Note.show(ui, list.density, "No matching sessions.");
        }
        let shown = FIRST + self.more;
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 0.;
            for (row, title) in rows.iter().take(shown) {
                let about = format!("{} · {}", runs_on(row, title, list.host), row.state.label());
                let item = Item::new(title, &about).state(color(ui, row.state));
                list.choice(ui, item, row, title, chosen);
            }
        });
        let more = "Show more sessions";
        if rows.len() > shown
            && small_button(ui, list.density, more, SmallStyle::Quiet, true).clicked()
        {
            self.more += 50;
        }
    }

    fn phone(&self, ui: &mut Ui, list: &List<'_>, chosen: &mut Vec<GoalTarget>) {
        let rows = self.found(list);
        if rows.is_empty() {
            let empty = if self.filter.trim().is_empty() {
                "No shared sessions are online."
            } else {
                "No matching sessions."
            };
            Words::Note.show(ui, list.density, empty);
        }
        let mut groups: Vec<(String, Vec<(&GoalSession, &str)>)> = Vec::new();
        for (row, title) in rows {
            let name = runner(row, list.host);
            let same = |group: &&mut (String, Vec<(&GoalSession, &str)>)| {
                let first = &group.1[0].0;
                first.agent == row.agent && first.target.host == row.target.host
            };
            match groups.iter_mut().find(same) {
                Some((_, rows)) => rows.push((row, title)),
                None => groups.push((name, vec![(row, title)])),
            }
        }
        for (name, rows) in &groups {
            if let [(row, title)] = rows.as_slice() {
                let about = format!("{name} · {}", row.state.label());
                let item = Item::new(title, &about).agent(row.agent);
                list.choice(ui, item, row, title, chosen);
                continue;
            }
            Card::Plain.show(ui, list.density, |ui| {
                ui.spacing_mut().item_spacing.y = 0.;
                list.whole_group(ui, name, rows, chosen);
                for (row, title) in rows {
                    let about = format!("{} · {}", row.project, row.state.label());
                    let item = Item::new(title, &about).divided(true);
                    list.choice(ui, item, row, title, chosen);
                }
            });
        }
    }
}

impl List<'_> {
    fn title<'a>(&'a self, row: &'a GoalSession) -> &'a str {
        let title = self.names.display(&row.target.key(), &row.title);
        title_without_provider(title, Some(row.agent))
    }

    fn choice(
        &self,
        ui: &mut Ui,
        item: Item<'_>,
        row: &GoalSession,
        title: &str,
        chosen: &mut Vec<GoalTarget>,
    ) {
        let on = chosen.contains(&row.target);
        let room = on || chosen.len() < MAX_SOURCES;
        let label = format!("{title}\n{} · {}", row.project, row.state.label());
        let id = (&row.target.version, row.target.key());
        let item = item.check(on).label(&label);
        let row_shown = ui.push_id(id, |ui| item.show(ui, self.density, room));
        if row_shown.inner.clicked() {
            if on {
                chosen.retain(|target| *target != row.target);
            } else {
                chosen.push(row.target.clone());
            }
        }
    }

    /// The first row of a group chooses or leaves every session in it.
    fn whole_group(
        &self,
        ui: &mut Ui,
        name: &str,
        rows: &[(&GoalSession, &str)],
        chosen: &mut Vec<GoalTarget>,
    ) {
        let missing: Vec<_> = rows
            .iter()
            .map(|(row, _)| &row.target)
            .filter(|target| !chosen.contains(target))
            .cloned()
            .collect();
        let all = missing.is_empty();
        let room = all || chosen.len() + missing.len() <= MAX_SOURCES;
        let about = format!("Select all {} sessions", rows.len());
        let item = Item::new(name, &about).agent(rows[0].0.agent).check(all);
        if !item.show(ui, self.density, room).clicked() {
            return;
        }
        if all {
            chosen.retain(|target| rows.iter().all(|(row, _)| row.target != *target));
        } else {
            chosen.extend(missing);
        }
    }
}

fn count(ui: &mut Ui, density: Density, chosen: &mut Vec<GoalTarget>) {
    let text = format!("{} of {MAX_SOURCES} selected", chosen.len());
    let (words, style) = match density {
        Density::Desktop => (Words::Small, SmallStyle::Quiet),
        Density::Touch => (Words::Title, SmallStyle::Plain),
    };
    let clear = (!chosen.is_empty()).then_some(("Clear", style, true));
    if line(ui, density, (words, &text), clear) {
        chosen.clear();
    }
}

fn remove_missing(ui: &mut Ui, density: Density, view: &GoalView, chosen: &mut Vec<GoalTarget>) {
    if chosen.iter().all(|target| view.session(target).is_some()) {
        return;
    }
    let style = match density {
        Density::Desktop => SmallStyle::Quiet,
        Density::Touch => SmallStyle::Plain,
    };
    if small_button(ui, density, "Remove unavailable sessions", style, true).clicked() {
        chosen.retain(|target| view.session(target).is_some());
    }
}
