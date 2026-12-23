//! What the agents should accomplish, and which sessions work on it.
use super::{Density, GoalTarget, GoalView, Request, picker::Picker, view::Step};
use crate::ui::page::{
    ButtonStyle, Confirm, Field, SmallStyle, Tip, Words, button, halves, small_button,
};
use egui::Ui;
use togle_session::goals::{MAX_SOURCES, validate_title};

pub(super) struct Editor {
    at: String,
    title: String,
    initial: String,
    selected: Option<Vec<GoalTarget>>,
    linked: Vec<GoalTarget>,
    picker: Picker,
    confirm: bool,
}

impl Editor {
    pub(super) fn new(view: &GoalView, initial: String) -> Self {
        let saved = view.title.clone().unwrap_or_default();
        let replacing = !initial.is_empty();
        let selected = (!replacing && view.title.is_some()).then(|| view.linked.clone());
        Self {
            at: view.at.clone(),
            title: if replacing { initial } else { saved.clone() },
            initial: saved,
            selected,
            linked: view.linked.clone(),
            picker: Picker::default(),
            confirm: false,
        }
    }

    pub(super) fn dirty(&self) -> bool {
        self.initial != self.title
            || self
                .selected
                .as_ref()
                .is_some_and(|selected| selected != &self.linked)
    }

    /// The sessions on screen. Until someone chooses, the goal suggests them.
    fn sessions(&self, view: &GoalView) -> Vec<GoalTarget> {
        self.selected
            .clone()
            .unwrap_or_else(|| view.suggest(&self.title))
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        density: Density,
        view: &GoalView,
        (name, host): (&str, &str),
        enabled: bool,
    ) -> Option<Step> {
        let form = ui.add_enabled_ui(enabled, |ui| self.fields(ui, density, view, (name, host)));
        let mut step = form.inner;
        if density == Density::Touch {
            step = self.save(ui, density, view, enabled).or(step);
        }
        if view.title.is_some() {
            step = self.clear(ui, density, view, enabled).or(step);
        }
        step
    }

    fn fields(
        &mut self,
        ui: &mut Ui,
        density: Density,
        view: &GoalView,
        (name, host): (&str, &str),
    ) -> Option<Step> {
        let label = "What should the agents accomplish?";
        let hint = "Ship the pricing page by Friday";
        let editor = Field::line(label, hint, 240).show(ui, density, &mut self.title);
        if editor.changed() {
            self.confirm = false;
        }
        let title = self.title.trim();
        if let Err(problem) = validate_title(title)
            && !title.is_empty()
        {
            Tip::Warning.show(ui, density, problem);
        }
        let about = format!(
            "{name} on {host} follows these sessions, flags blockers and drafts next steps. You review each message before it goes out."
        );
        Words::Note.show(ui, density, about);
        if self.at != view.at {
            let stale = "This goal changed elsewhere. Reopen it to see the latest version.";
            Tip::Warning.show(ui, density, stale);
        }
        if view.missing > 0 {
            let plural = if view.missing == 1 { "" } else { "s" };
            let gone = format!(
                "Saving removes {} unavailable session{plural}.",
                view.missing
            );
            Tip::Warning.show(ui, density, gone);
        }
        let mut step = None;
        if view.computers {
            let more = "Show agents on other computers";
            if small_button(ui, density, more, SmallStyle::Plain, true).clicked() {
                step = Some(Step::Send(Request::Discover, false));
            }
            if view.partial {
                let partial = "Some computers are offline or have not shared Chat. Check access before saving.";
                Words::Note.show(ui, density, partial);
            }
        }
        let mut sessions = self.sessions(view);
        if self.selected.is_none() && !sessions.is_empty() {
            let suggested = "Suggested from the goal. Adjust the selection below.";
            Words::Small.show(ui, density, suggested);
        }
        if self.picker.show(ui, density, view, host, &mut sessions) {
            self.selected = Some(sessions);
            self.confirm = false;
        }
        step
    }

    /// The desktop keeps these actions below the page while it scrolls.
    pub(super) fn save(
        &self,
        ui: &mut Ui,
        density: Density,
        view: &GoalView,
        enabled: bool,
    ) -> Option<Step> {
        let sources = self.sessions(view);
        let title = self.title.trim();
        let ready = enabled
            && self.at == view.at
            && validate_title(title).is_ok()
            && (1..=MAX_SOURCES).contains(&sources.len())
            && sources.iter().all(|target| view.session(target).is_some());
        let about = if view.can_plan {
            "Following uses local checks. Planning shares recent messages from these agents with your AI model."
        } else {
            "Following uses local checks. Connect a model to plan next steps."
        };
        let [save, plan] = match density {
            Density::Desktop => {
                Words::Small.show(ui, density, about);
                halves(
                    ui,
                    density,
                    [
                        ("Save goal", ButtonStyle::Secondary, ready),
                        ("Save & plan", ButtonStyle::Primary, ready && view.can_plan),
                    ],
                )
            }
            Density::Touch => {
                Words::Note.show(ui, density, about);
                let mut press = |label, style, on| button(ui, density, label, style, on).clicked();
                let plan = press("Save & plan", ButtonStyle::Primary, ready && view.can_plan);
                [press("Save goal", ButtonStyle::Secondary, ready), plan]
            }
        };
        (save || plan).then(|| {
            let request = Request::Save {
                at: self.at.clone(),
                title: title.into(),
                sources,
            };
            Step::Send(request, plan)
        })
    }

    fn clear(
        &mut self,
        ui: &mut Ui,
        density: Density,
        view: &GoalView,
        enabled: bool,
    ) -> Option<Step> {
        let current = enabled && self.at == view.at;
        if !self.confirm {
            let clear = button(ui, density, "Clear goal", ButtonStyle::Link, current);
            self.confirm = clear.clicked();
            return None;
        }
        let ask = Confirm {
            title: "Clear this goal?",
            text: "Clearing the goal leaves your agents running.",
            yes: "Confirm clear",
            no: "Keep goal",
        };
        let answer = ask.show(ui, density, current)?;
        self.confirm = false;
        answer.then(|| {
            let at = self.at.clone();
            Step::Send(Request::Clear { at }, false)
        })
    }
}
