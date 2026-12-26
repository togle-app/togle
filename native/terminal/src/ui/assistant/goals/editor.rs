//! What the agents should accomplish, and which sessions work on it.
use super::{
    GoalTarget, GoalView, Request,
    picker::Picker,
    view::{Press, put, question, small, warning},
};
use crate::{
    pages::settings::{Button, Field, Part, forget},
    view::Look,
};
use egui::Ui;
use togle_session::goals::{MAX_SOURCES, validate_title};

const OUTCOME: &str = "What should the agents accomplish?";

pub(super) struct Editor {
    at: String,
    title: String,
    initial: String,
    selected: Option<Vec<GoalTarget>>,
    linked: Vec<GoalTarget>,
    picker: Picker,
    confirm: bool,
    /// Nobody has seen it yet.
    fresh: bool,
}

/// What someone changes in the editor.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Edit {
    /// Links a session or leaves it.
    Toggle(GoalTarget),
    /// Leaves every session.
    Empty,
    /// Leaves the sessions that are not there any more.
    Gone,
    /// Lists more sessions.
    More,
    /// Asks whether the goal should go, or stops asking.
    Ask(bool),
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
            fresh: true,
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
    pub(super) fn chosen(&self, view: &GoalView) -> Vec<GoalTarget> {
        self.selected
            .clone()
            .unwrap_or_else(|| view.suggest(&self.title))
    }

    pub(super) fn change(&mut self, view: &GoalView, edit: Edit) {
        let mut chosen = self.chosen(view);
        match edit {
            Edit::Ask(ask) => {
                self.confirm = ask;
                return;
            }
            Edit::More => {
                self.picker.more();
                return;
            }
            Edit::Toggle(target) => {
                if let Some(at) = chosen.iter().position(|one| *one == target) {
                    chosen.remove(at);
                } else if chosen.len() < MAX_SOURCES {
                    chosen.push(target);
                }
            }
            Edit::Empty => chosen.clear(),
            Edit::Gone => chosen.retain(|target| view.session(target).is_some()),
        }
        self.selected = Some(chosen);
        self.confirm = false;
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        view: &GoalView,
        names: (&str, &str),
        enabled: bool,
    ) -> Option<Press> {
        if std::mem::take(&mut self.fresh) {
            // Nobody can undo back to the words of another goal.
            forget(ui.ctx(), OUTCOME);
        }
        let form = ui.add_enabled_ui(enabled, |ui| self.fields(ui, view, names));
        let mut after = self.save(view, enabled);
        if view.title.is_some() {
            after.push(self.clear(enabled && self.at == view.at));
        }
        let done = put(ui, "actions", after);
        form.inner.or(done)
    }

    fn fields(
        &mut self,
        ui: &mut Ui,
        view: &GoalView,
        (name, host): (&str, &str),
    ) -> Option<Press> {
        let before = self.title.clone();
        let field = Field::new(OUTCOME, &mut self.title)
            .hint("Ship the pricing page by Friday")
            .limit(240);
        put(ui, "outcome", vec![Part::Line(field.into())]);
        if self.title != before {
            self.confirm = false;
        }
        let mut about = Vec::new();
        let title = self.title.trim();
        if let Err(problem) = validate_title(title)
            && !title.is_empty()
        {
            about.push(warning(problem));
        }
        about.push(small(format!(
            "{name} on {host} follows these sessions, flags blockers and drafts next steps. You review each message before it goes out."
        )));
        if self.at != view.at {
            about.push(warning(
                "This goal changed elsewhere. Reopen it to see the latest version.",
            ));
        }
        if view.missing > 0 {
            let plural = if view.missing == 1 { "" } else { "s" };
            about.push(warning(format!(
                "Saving removes {} unavailable session{plural}.",
                view.missing
            )));
        }
        if view.computers {
            let more = Press::Send(Request::Discover, false);
            let more = Button::new(Look::Outline, "Show agents on other computers", more);
            about.push(more.into());
            if view.partial {
                about.push(small(
                    "Some computers are offline or have not shared Chat. Check access before saving.",
                ));
            }
        }
        let chosen = self.chosen(view);
        if self.selected.is_none() && !chosen.is_empty() {
            about.push(small(
                "Suggested from the goal. Adjust the selection below.",
            ));
        }
        let more = put(ui, "about", about);
        let picked = self.picker.show(ui, view, host, &chosen);
        more.or(picked)
    }

    fn save(&self, view: &GoalView, enabled: bool) -> Vec<Part<'static, Press>> {
        let sources = self.chosen(view);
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
        let request = Request::Save {
            at: self.at.clone(),
            title: title.into(),
            sources,
        };
        let save = Press::Send(request.clone(), false);
        let plan = Press::Send(request, true);
        vec![
            small(about),
            Part::Actions(vec![
                Button::new(Look::Outline, "Save goal", save).when(ready),
                Button::new(Look::Primary, "Save & plan", plan).when(ready && view.can_plan),
            ]),
        ]
    }

    fn clear(&self, current: bool) -> Part<'static, Press> {
        let ask = |ask| Press::Edit(Edit::Ask(ask));
        if !self.confirm {
            let clear = Button::new(Look::Text, "Clear goal", ask(true));
            return clear.when(current).into();
        }
        let at = self.at.clone();
        question(
            (
                "Clear this goal?",
                "Clearing the goal leaves your agents running.",
            ),
            ("Keep goal", ask(false)),
            ("Confirm clear", Press::Send(Request::Clear { at }, false)),
            current,
        )
    }
}
