//! The interval, the to-dos that go to an agent, and that agent.
use super::Selection;
use crate::ui::{
    Density,
    activity::moment,
    page::{Card, Item, Select, SmallStyle, Tip, Words, actions, segments, small_button},
};
use egui::Ui;
use togle_session::checks::{CheckView, Frequency, MAX_ITEMS};

impl Selection {
    /// What the main action does with the current choice.
    pub(super) fn label(&self, view: &CheckView) -> String {
        match self.items.len() {
            0 if self.frequency.unwrap_or(view.frequency) == Frequency::Off => {
                "Turn off checks".into()
            }
            0 if !view.queued.is_empty() => "Clear queue and save".into(),
            0 => "Save checks".into(),
            1 => "Start task".into(),
            count => format!("Start first and queue {}", count - 1),
        }
    }

    /// Returns whether someone chose another folder.
    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        density: Density,
        host: &str,
        view: &CheckView,
        folder: Option<super::FolderEditor<'_>>,
    ) -> bool {
        self.interval(ui, density, host, view);
        self.queue(ui, density, view);
        self.tasks(ui, density, view);
        let mut moved = false;
        if !self.items.is_empty() {
            self.agent(ui, density, host, view);
            moved = folder.is_some_and(|choose| choose(ui));
            let start = if self.items.len() == 1 {
                "Start now."
            } else {
                "Start the first now. Each check starts at most one more after the previous result."
            };
            let review = format!("{start} Review results before marking items done.");
            match density {
                Density::Desktop => Words::Body.show(ui, density, review),
                Density::Touch => Words::Note.show(ui, density, review),
            };
            // The agent reads this line before the task.
            if let Some(sender) = &view.sender {
                Words::Small.show(ui, density, sender);
            }
        }
        if let Err(problem) = self.save(view)
            && !view.starting
        {
            Tip::Warning.show(ui, density, problem);
        }
        moved
    }

    fn interval(&mut self, ui: &mut Ui, density: Density, host: &str, view: &CheckView) {
        let kept = self.frequency.is_none_or(|draft| draft == view.frequency);
        let next = view
            .next
            .filter(|_| kept)
            .and_then(|at| moment(u64::try_from(at).ok()?.checked_mul(1000)?))
            .map_or_else(String::new, |at| format!(" · Next {at}"));
        let about = format!("{host} · {} open{next}", view.open);
        match density {
            Density::Desktop => Words::Note.show(ui, density, about),
            Density::Touch => Words::Small.show(ui, density, about),
        };
        let choices = Frequency::ALL.map(|value| (value, value.label()));
        let mut frequency = self.frequency.unwrap_or(view.frequency);
        if segments(ui, density, &choices, &mut frequency) {
            self.frequency = Some(frequency);
        }
        match density {
            Density::Desktop => Words::Body.show(ui, density, "Checks run locally while Togle is open. Only the items you select go to an agent."),
            Density::Touch => Words::Note.show(ui, density, format!("Checks use To-do on {host} while Togle is open. Only selected items go to an agent. Your phone list stays separate.")),
        };
        if !view.note.is_empty() {
            Words::Small.show(ui, density, format!("Last check · {}", view.note));
        }
    }

    fn queue(&self, ui: &mut Ui, density: Density, view: &CheckView) {
        if view.queued.is_empty() {
            return;
        }
        let rows = view.queued.iter().map(|id| {
            let row = view.items.iter().find(|row| row.at.task == *id);
            row.map_or("Changed to-do", |row| row.text.as_str())
        });
        let title = format!("{} queued. Saving replaces this queue.", view.queued.len());
        if density == Density::Desktop {
            let lines: Vec<_> = std::iter::once(title.as_str()).chain(rows).collect();
            Tip::Note.show(ui, density, lines.join("\n"));
            return;
        }
        Card::Plain.show(ui, density, |ui| {
            Words::Title.show(ui, density, &title);
            for row in rows {
                Words::Body.show(ui, density, row);
            }
        });
    }

    fn tasks(&mut self, ui: &mut Ui, density: Density, view: &CheckView) {
        if view.items.is_empty() {
            return;
        }
        let mut list = |ui: &mut Ui| {
            Words::Title.show(ui, density, "Give work to an agent");
            for row in &view.items {
                let on = self.items.contains(&row.at);
                let item = Item::new(&row.text, "")
                    .check(on)
                    .divided(density == Density::Touch);
                let room = on || self.items.len() < MAX_ITEMS;
                let row_id = row.at.task;
                let press = ui.push_id(row_id, |ui| item.show(ui, density, room));
                if press.inner.clicked() {
                    self.toggle(&row.at);
                }
            }
        };
        match density {
            Density::Desktop => {
                ui.scope(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.;
                    list(ui);
                });
            }
            Density::Touch => Card::Plain.show(ui, density, list),
        }
    }

    fn agent(&mut self, ui: &mut Ui, density: Density, host: &str, view: &CheckView) {
        match density {
            Density::Desktop => {
                let choices: Vec<_> = view
                    .workers
                    .iter()
                    .enumerate()
                    .map(|(index, worker)| (Some(index), worker.name.as_str()))
                    .chain(view.workers.is_empty().then_some((None, "Choose agent")))
                    .collect();
                let mut chosen = view
                    .workers
                    .iter()
                    .position(|worker| Some(&worker.key) == self.worker.as_ref());
                let select = Select {
                    label: "Run on",
                    choices: &choices,
                };
                if select.show(ui, density, &mut chosen) {
                    self.worker = chosen.map(|index| view.workers[index].key.clone());
                }
            }
            Density::Touch => {
                Words::Title.show(ui, density, "Run on");
                if view.workers.is_empty() {
                    let wait = format!(
                        "Choose a project folder on {host} or wait for an agent with available usage."
                    );
                    Words::Note.show(ui, density, wait);
                }
                actions(ui, density, |ui| {
                    for worker in &view.workers {
                        let style = if self.worker.as_ref() == Some(&worker.key) {
                            SmallStyle::Main
                        } else {
                            SmallStyle::Plain
                        };
                        let chip = small_button(ui, density, &worker.name, style, true);
                        if chip.clicked() {
                            self.worker = Some(worker.key.clone());
                        }
                    }
                });
            }
        }
        if let Some(worker) = self.worker(view) {
            let left = worker.remaining.map_or_else(
                || "Unknown allowance".to_owned(),
                |left| format!("{left}% left"),
            );
            let folder = view.folder.as_deref().unwrap_or(host);
            Words::Small.show(ui, density, format!("{folder} · {left}"));
        }
    }
}
