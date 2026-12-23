//! What the assistant remembers. A press asks for one change to the
//! revision on screen.
use super::{Edit, Memory};
use crate::ui::{
    Density,
    activity::moment,
    page::{
        self, ButtonStyle, Card, Confirm, Field, Page, Select, SmallStyle, Tip, Toggle, Words,
        actions, button, segments, small_button,
    },
};
use egui::Ui;
use togle_session::memory::{
    Area, CHANGED, Command, Habit, MAX_NOTES, NOTE_LIMIT, Preference, View,
};

const AREAS: [Area; 3] = [Area::All, Area::Agents, Area::Meeting];

/// What a press on the list asks for.
enum Step {
    Edit(Option<Preference>),
    Change(Command),
    /// Shows or leaves the question before everything is forgotten.
    Reset(bool),
}

impl Memory {
    pub(crate) fn show(
        &mut self,
        ui: &mut Ui,
        density: Density,
        (name, host): (&str, &str),
        enabled: bool,
    ) {
        let busy = self.queued.is_some() || self.flight.is_some();
        let page = Page {
            density,
            id: ui
                .id()
                .with(("memory", self.edit.as_ref().map(|edit| edit.id))),
            back: if self.edit.is_some() {
                "Back to memory"
            } else {
                "Back"
            },
            locked: busy || self.confirm_discard,
            busy,
        };
        let active = enabled && !busy;
        let (back, ()) = page.show(ui, |ui| {
            self.contents(ui, density, (name, host), active, busy);
        });
        if back {
            self.back();
        }
    }

    fn contents(
        &mut self,
        ui: &mut Ui,
        density: Density,
        (name, host): (&str, &str),
        active: bool,
        busy: bool,
    ) {
        let title = match &self.edit {
            Some(edit) if edit.original.is_some() => "Edit preference".to_owned(),
            Some(_) => format!("Teach {name}"),
            None => format!("What {name} remembers"),
        };
        page::heading(ui, density, &title, None);
        if self.confirm_discard {
            let ask = Confirm {
                title: "",
                text: "Discard this preference draft?",
                yes: "Discard draft",
                no: "Keep editing",
            };
            match ask.show(ui, density, true) {
                Some(true) => self.back(),
                Some(false) => self.confirm_discard = false,
                None => {}
            }
            return;
        }
        if let Some(problem) = &self.problem {
            Words::Problem.show(ui, density, problem);
            let again = ButtonStyle::Secondary;
            if button(ui, density, "Refresh memory", again, active).clicked() {
                self.refresh();
                return;
            }
        }
        let Some(view) = &self.view else {
            return;
        };
        if let Some(edit) = &mut self.edit {
            let ready = active && self.problem.as_deref() != Some(CHANGED);
            let editor = ui.push_id(edit.id, |ui| {
                edit.show(ui, density, name, view, ready, busy)
            });
            // A save that still waits for its turn stays.
            if let Some(command) = editor.inner {
                self.queued = Some(command);
            }
            return;
        }
        let list = List {
            density,
            name,
            host,
            view,
            active,
        };
        match list.show(ui, self.confirm_reset) {
            Some(Step::Edit(original)) => {
                self.edit = Some(Edit::new(original, ""));
                self.problem = None;
            }
            Some(Step::Change(command)) => self.queued = Some(command),
            Some(Step::Reset(ask)) => self.confirm_reset = ask,
            None => {}
        }
    }
}

struct List<'a> {
    density: Density,
    name: &'a str,
    host: &'a str,
    view: &'a View,
    active: bool,
}

impl List<'_> {
    fn show(&self, ui: &mut Ui, asking: bool) -> Option<Step> {
        let learn = self.learning(ui);
        let mut step = learn.then(|| {
            Step::Change(Command::Learn {
                at: self.view.at.clone(),
                enabled: !self.view.enabled,
            })
        });
        let teach = format!("Teach {}", self.name);
        let room = self.active && self.view.notes.len() < MAX_NOTES;
        if page::section(ui, self.density, "Preferences", Some((&teach, room))) {
            step = Some(Step::Edit(None));
        }
        if self.view.notes.is_empty() {
            let example = match self.density {
                Density::Desktop => {
                    "Try “Remember that I want a single sentence for each decision.”"
                }
                Density::Touch => "Try “Remember that I want one sentence for each decision.”",
            };
            Tip::Empty.show(ui, self.density, example);
        }
        for note in &self.view.notes {
            let pressed = ui.push_id(&note.id, |ui| self.note(ui, note)).inner;
            step = pressed.or(step);
        }
        page::section(ui, self.density, "Habits", None);
        if self.view.habits.is_empty() {
            let empty = match self.density {
                Density::Desktop => format!(
                    "When you repeat a check, choose meeting settings or reuse a request, you’ll see what {} learns here.",
                    self.name
                ),
                Density::Touch => {
                    "Repeated checks, meeting choices and requests will appear here.".to_owned()
                }
            };
            Tip::Empty.show(ui, self.density, empty);
        }
        for habit in &self.view.habits {
            let pressed = ui.push_id(&habit.id, |ui| self.habit(ui, habit)).inner;
            step = pressed.or(step);
        }
        self.reset(ui, asking).or(step)
    }

    /// Returns whether someone switched learning on or off.
    fn learning(&self, ui: &mut Ui) -> bool {
        let (density, host, on) = (self.density, self.host, self.view.enabled);
        if density == Density::Desktop {
            let switch = Toggle {
                title: "Learn my habits",
                detail: "Learn from your choices on this desktop and linked phones. Pause to stop learning and applying preferences.",
                on,
            };
            let switched = switch.show(ui, density, self.active);
            let kept = format!(
                "Patterns stay on {host} and expire after 90 days. {} asks before creating a skill or schedule.",
                self.name
            );
            Words::Note.show(ui, density, kept);
            return switched;
        }
        let (title, action) = if on {
            ("Learning on", "Pause learning")
        } else {
            ("Learning paused", "Resume learning")
        };
        Card::Plain.show(ui, density, |ui| {
            Words::Title.show(ui, density, title);
            let kept = format!(
                "Patterns stay on {host} for up to 90 days. Pausing stops learning and applying preferences."
            );
            Words::Note.show(ui, density, kept);
            button(ui, density, action, ButtonStyle::Secondary, self.active).clicked()
        })
    }

    fn note(&self, ui: &mut Ui, note: &Preference) -> Option<Step> {
        Card::Plain.show(ui, self.density, |ui| {
            Words::Small.show(ui, self.density, note.area.label());
            Words::Body.show(ui, self.density, &note.text);
            actions(ui, self.density, |ui| {
                if self.action(ui, "Edit", SmallStyle::Plain) {
                    return Some(Step::Edit(Some(note.clone())));
                }
                self.action(ui, "Forget", SmallStyle::Quiet)
                    .then(|| self.forget(&note.id))
            })
        })
    }

    fn habit(&self, ui: &mut Ui, habit: &Habit) -> Option<Step> {
        let density = self.density;
        let (at, id) = (&self.view.at, &habit.id);
        Card::Plain.show(ui, density, |ui| {
            Words::Title.show(ui, density, &habit.title);
            if density == Density::Desktop {
                Words::Body.show(ui, density, &habit.detail);
            } else {
                Words::Note.show(ui, density, &habit.detail);
            }
            let ignored = if habit.muted { "Ignored · " } else { "" };
            let unit = if habit.count == 1 {
                "choice"
            } else {
                "choices"
            };
            let when = moment(habit.at).map_or_else(String::new, |at| format!(" · {at}"));
            Words::Small.show(
                ui,
                density,
                format!("{ignored}{} {unit}{when}", habit.count),
            );
            actions(ui, density, |ui| {
                let offered = self.view.reviewable.contains(id) && !habit.muted;
                if offered && self.view.enabled && self.action(ui, "Review skill", SmallStyle::Main)
                {
                    return Some(Step::Change(Command::ReviewSkill {
                        at: at.clone(),
                        id: id.clone(),
                    }));
                }
                let mute = if habit.muted { "Use again" } else { "Ignore" };
                if self.action(ui, mute, SmallStyle::Quiet) {
                    return Some(Step::Change(Command::Mute {
                        at: at.clone(),
                        id: id.clone(),
                        muted: !habit.muted,
                    }));
                }
                self.action(ui, "Forget", SmallStyle::Quiet)
                    .then(|| self.forget(id))
            })
        })
    }

    fn action(&self, ui: &mut Ui, label: &str, style: SmallStyle) -> bool {
        small_button(ui, self.density, label, style, self.active).clicked()
    }

    fn forget(&self, id: &str) -> Step {
        Step::Change(Command::Forget {
            at: self.view.at.clone(),
            id: id.to_owned(),
        })
    }

    fn reset(&self, ui: &mut Ui, asking: bool) -> Option<Step> {
        let density = self.density;
        if !asking {
            let style = ButtonStyle::Secondary;
            let pressed = button(ui, density, "Reset memory", style, self.active).clicked();
            return pressed.then_some(Step::Reset(true));
        }
        let ask = Confirm {
            title: "Forget all preferences and patterns for this account?",
            text: match density {
                Density::Desktop => {
                    "Your conversations, skills and schedules will stay as they are."
                }
                Density::Touch => {
                    "Forget this account’s preferences and patterns? Chats, skills and schedules stay as they are."
                }
            },
            yes: "Forget all",
            no: "Keep",
        };
        ask.show(ui, density, self.active).map(|yes| {
            if yes {
                let at = self.view.at.clone();
                Step::Change(Command::Reset { at })
            } else {
                Step::Reset(false)
            }
        })
    }
}

impl Edit {
    fn show(
        &mut self,
        ui: &mut Ui,
        density: Density,
        name: &str,
        view: &View,
        active: bool,
        busy: bool,
    ) -> Option<Command> {
        if self.original.as_ref() != self.latest(view) {
            self.changed(ui, density, view, active);
        }
        ui.add_enabled_ui(!busy, |ui| self.fields(ui, density, name));
        let count = self.text.encode_utf16().count();
        if count > NOTE_LIMIT {
            let long = format!("Shorten to {NOTE_LIMIT} characters ({count} now).");
            Words::Problem.show(ui, density, long);
        }
        Words::Note.show(
            ui,
            density,
            "Relevant preferences go to your connected AI when you ask for help. They cannot grant permissions.",
        );
        let change = self.update(view);
        let ready = active && change.is_some();
        button(ui, density, "Save preference", ButtonStyle::Primary, ready)
            .clicked()
            .then_some(change)
            .flatten()
    }

    fn fields(&mut self, ui: &mut Ui, density: Density, name: &str) {
        let hint = match (density, self.area) {
            (Density::Touch, _) => "Keep replies short and show blockers first.",
            (_, Area::Meeting) => "Keep replies short and use my first language.",
            _ => "Show blockers first. Group updates by project.",
        };
        match density {
            Density::Desktop => {
                Select {
                    label: "Use for",
                    choices: &AREAS.map(|area| (area, area.label())),
                }
                .show(ui, density, &mut self.area);
            }
            Density::Touch => {
                let short = |area: Area| match area {
                    Area::Agents => "Agents",
                    _ => area.label(),
                };
                let choices = AREAS.map(|area| (area, short(area)));
                segments(ui, density, &choices, &mut self.area);
            }
        }
        let label = format!("What should {name} remember?");
        Field::text(&label, hint, NOTE_LIMIT, 4).show(ui, density, &mut self.text);
    }

    /// Someone saved or forgot this preference on another device.
    fn changed(&mut self, ui: &mut Ui, density: Density, view: &View, active: bool) {
        let latest = self.latest(view).cloned();
        Card::Plain.show(ui, density, |ui| {
            let Some(latest) = latest else {
                Words::Note.show(
                    ui,
                    density,
                    "This preference was forgotten. Copy your edit or save it as a new preference.",
                );
                let label = "Review as new preference";
                if small_button(ui, density, label, SmallStyle::Plain, active).clicked() {
                    self.original = None;
                }
                return;
            };
            Words::Title.show(ui, density, "The saved preference changed.");
            Words::Small.show(ui, density, latest.area.label());
            Words::Body.show(ui, density, &latest.text);
            actions(ui, density, |ui| {
                let (saved, mine) = ("Use saved preference", "Keep my edit");
                if small_button(ui, density, saved, SmallStyle::Plain, active).clicked() {
                    *self = Self::new(Some(latest), "");
                } else if small_button(ui, density, mine, SmallStyle::Quiet, active).clicked() {
                    self.original = Some(latest);
                }
            });
        });
    }
}
