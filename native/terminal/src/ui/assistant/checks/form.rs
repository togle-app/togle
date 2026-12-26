//! The interval, the to-dos that go to an agent, and that agent.
use super::{Folder, Press, Selection, small};
use crate::{
    pages::settings::{Block, Button, Choice, End, Line, Part, Pick, Row, Seg},
    ui::{Density, activity::moment},
    view::Look,
};
use togle_session::checks::{CheckView, Frequency, MAX_ITEMS};

/// The computer and what it said last.
pub(super) struct Around<'a> {
    pub density: Density,
    pub host: &'a str,
    pub view: &'a CheckView,
    /// The folder where the agent works, on a computer that can change it.
    pub folder: Folder<'a>,
}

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

    pub(super) fn parts(&self, around: &Around<'_>) -> Vec<Part<'static, Press>> {
        let view = around.view;
        let mut parts = self.interval(around);
        parts.extend(queue(view));
        if !view.items.is_empty() {
            let list = Line::List(
                view.items
                    .iter()
                    .map(|row| {
                        let on = self.items.contains(&row.at);
                        let room = on || self.items.len() < MAX_ITEMS;
                        let choice = Choice::new(&row.text, Press::Toggle(row.at.clone()));
                        choice.on(on).when(room)
                    })
                    .collect(),
            );
            parts.push(Block::new("Give work to an agent").line(list).into());
        }
        if !self.items.is_empty() {
            parts.push(self.agent(around));
            let start = if self.items.len() == 1 {
                "Start now."
            } else {
                "Start the first now. Each check starts at most one more after the previous result."
            };
            parts.push(small(format!(
                "{start} Review results before marking items done."
            )));
            // The agent reads this line before the task.
            parts.extend(view.sender.as_ref().map(small));
        }
        if let Err(problem) = self.save(view)
            && !view.starting
        {
            parts.push(Part::Line(Line::Warning(problem.into())));
        }
        parts
    }

    fn interval(&self, around: &Around<'_>) -> Vec<Part<'static, Press>> {
        let (host, view) = (around.host, around.view);
        let kept = self.frequency.is_none_or(|draft| draft == view.frequency);
        let next = view
            .next
            .filter(|_| kept)
            .and_then(|at| moment(u64::try_from(at).ok()?.checked_mul(1000)?))
            .map_or_else(String::new, |at| format!(" · Next {at}"));
        let frequency = self.frequency.unwrap_or(view.frequency);
        let options = Frequency::ALL.iter().map(|every| {
            let words = every.label().to_owned();
            (words, None, Press::Every(*every))
        });
        let about = match around.density {
            Density::Desktop => {
                "Checks run locally while Togle is open. Only the items you select go to an agent."
                    .to_owned()
            }
            Density::Touch => format!(
                "Checks use Tasks on {host} while Togle is open. Only selected items go to an agent. Your phone list stays separate."
            ),
        };
        let mut parts = vec![
            small(format!("{host} · {} open{next}", view.open)),
            Part::Seg(Seg {
                label: "Automatic tasks".into(),
                chosen: Frequency::ALL
                    .iter()
                    .position(|every| *every == frequency)
                    .unwrap_or_default(),
                options: options.collect(),
            }),
            small(about),
        ];
        if !view.note.is_empty() {
            parts.push(small(format!("Last check · {}", view.note)));
        }
        parts
    }

    fn agent(&self, around: &Around<'_>) -> Part<'static, Press> {
        let (host, view) = (around.host, around.view);
        let workers = view.workers.iter();
        let options = workers.map(|worker| {
            let choose = Press::Agent(worker.key.clone());
            (worker.name.clone(), choose)
        });
        let chosen = view
            .workers
            .iter()
            .position(|worker| Some(&worker.key) == self.worker.as_ref());
        let pick = Pick::new("Run on", chosen, options.collect()).hint("Choose agent");
        let mut row = Row::new("Run on").end(End::Pick(pick));
        if let Some(worker) = self.worker(view) {
            let left = match worker.remaining {
                Some(left) => format!("{left}% left"),
                None if worker.usage_private() => "Usage private".to_owned(),
                None => "Unknown allowance".to_owned(),
            };
            let folder = view.folder.as_deref().unwrap_or(host);
            row = row.note(format!("{folder} · {left}"));
        } else if view.workers.is_empty() && around.density == Density::Touch {
            row = row.note(format!(
                "Choose a project folder on {host} or wait for an agent with available usage."
            ));
        }
        let mut block = Block::default().line(row);
        if let Some(folder) = around.folder {
            let choose = Button::new(Look::Outline, "Choose folder…", Press::Folder);
            let row = Row::new("Project folder").note(folder.to_string_lossy());
            block = block.line(row.button(choose));
        }
        block.into()
    }
}

/// What still waits for its turn. A row can be gone from the list by now.
fn queue(view: &CheckView) -> Option<Part<'static, Press>> {
    if view.queued.is_empty() {
        return None;
    }
    let rows = view.queued.iter().map(|id| {
        let row = view.items.iter().find(|row| row.at.task == *id);
        Line::Text(row.map_or_else(|| "Changed to-do".into(), |row| row.text.clone()))
    });
    let title = format!("{} queued. Saving replaces this queue.", view.queued.len());
    Some(Block::new(title).lines(rows).into())
}
