//! One editor and shortcut menu for desktop and phone. Only a deliberate
//! Send can invoke a saved instruction. Editing never calls a model.
use super::super::{
    Density, Icon,
    page::{self, ButtonStyle, Card, Item, Page, Tip, Words, button},
};
use egui::Ui;
use togle_session::skills::{
    SKILL_CHANGED, SKILL_LIMIT, SkillCommand, SkillDraft, SkillResult, SkillRevision, SkillSummary,
    skill_key, skill_parts,
};

mod form;
mod menu;
use form::Editor;
pub use menu::{Menu, Shortcut};

#[derive(Default)]
enum Screen {
    #[default]
    Chat,
    List,
    Form(Box<Editor>),
}

/// What a press on these pages asks for.
enum Step {
    Create,
    Send(SkillCommand),
    Refresh,
}

#[derive(Default)]
pub struct Skills {
    available: bool,
    catalog: Vec<SkillSummary>,
    selected: Option<(String, SkillRevision)>,
    page: Screen,
    queued: Option<SkillCommand>,
    loading: bool,
    writing: bool,
    problem: Option<String>,
    /// The highlighted shortcut, and whether a key just moved to it.
    active: usize,
    moved: bool,
}

impl Skills {
    pub fn configure(&mut self, available: bool) {
        if !available {
            *self = Self::default();
        }
        self.available = available;
    }

    pub fn available(&self) -> bool {
        self.available
    }

    pub fn shown(&self) -> bool {
        !matches!(self.page, Screen::Chat)
    }

    pub fn dirty(&self) -> bool {
        self.writing
            || matches!(&self.page, Screen::Form(editor) if editor.changed())
            || self.queued.as_ref().is_some_and(SkillCommand::writes)
    }

    pub fn busy(&self) -> bool {
        self.loading || self.queued.is_some()
    }

    pub fn refresh(&mut self) {
        if self.available && !self.busy() && !matches!(self.page, Screen::Form(_)) {
            self.problem = None;
            self.queued = Some(SkillCommand::List);
        }
    }

    pub fn open(&mut self) {
        if self.available && !self.dirty() {
            self.page = Screen::List;
            self.refresh();
        }
    }

    pub(super) fn review(&mut self, draft: SkillDraft) -> bool {
        if !self.available || self.dirty() || self.busy() || self.shown() {
            return false;
        }
        self.problem = None;
        self.page = Screen::Form(Box::new(Editor::review(draft)));
        true
    }

    fn create(&mut self) {
        self.problem = None;
        self.page = Screen::Form(Box::default());
        self.queued = None;
    }

    pub fn open_requested(&mut self, create: bool) -> bool {
        if !self.available || self.busy() || self.shown() {
            return false;
        }
        if create {
            self.create()
        } else {
            self.open()
        }
        true
    }

    pub fn take_request(&mut self) -> Option<SkillCommand> {
        let command = self.queued.take()?;
        self.writing = command.writes();
        self.loading = true;
        self.problem = None;
        Some(command)
    }

    pub fn receive(&mut self, reply: SkillResult) {
        self.loading = false;
        let writing = std::mem::take(&mut self.writing);
        self.problem = None;
        match reply {
            SkillResult::Catalog { skills } => {
                self.catalog = skills;
                if writing && self.shown() {
                    self.page = Screen::List;
                }
            }
            SkillResult::Edit { at, skill } => {
                if self.shown() {
                    self.page = Screen::Form(Box::new(Editor::edit(at, skill)));
                }
            }
        }
    }

    pub fn failed(&mut self, message: String) {
        self.loading = false;
        self.writing = false;
        self.queued = None;
        self.problem = Some(message);
    }

    pub fn dismiss_unedited(&mut self) {
        if !self.dirty() {
            self.page = Screen::Chat;
        }
    }

    pub fn interrupt(&mut self) {
        if self.busy() {
            self.failed(
                "The request was interrupted. Check the saved skills before trying again.".into(),
            );
        }
    }

    /// Selecting /name binds the draft to that version even if a second
    /// client edits the skill while the person is entering arguments.
    pub fn edited(&mut self, draft: &str) {
        self.active = 0;
        if let Some((key, _)) = &self.selected
            && !skill_parts(draft).is_some_and(|(name, _)| name.eq_ignore_ascii_case(key))
        {
            self.selected = None;
        }
    }

    pub fn invocation(&self, draft: &str) -> Result<Option<SkillRevision>, String> {
        let Some((key, args)) = skill_parts(draft) else {
            return Ok(None);
        };
        let selected = self
            .selected
            .as_ref()
            .filter(|(name, _)| key.eq_ignore_ascii_case(name));
        let Some(skill) = self
            .catalog
            .iter()
            .find(|item| key.eq_ignore_ascii_case(&item.key))
        else {
            return Err(if selected.is_some() {
                SKILL_CHANGED.to_owned()
            } else {
                "Choose a skill from the slash menu.".into()
            });
        };
        if selected.is_some_and(|(_, at)| *at != skill.at) {
            return Err(SKILL_CHANGED.to_owned());
        }
        if skill.needs_input && args.is_empty() {
            return Err(format!("Add a detail after /{}.", skill.key));
        }
        Ok(Some(skill.at.clone()))
    }

    pub fn show(&mut self, ui: &mut Ui, density: Density, host: &str) {
        let editing = matches!(self.page, Screen::Form(_));
        let busy = self.busy();
        let page = Page {
            density,
            id: ui.id().with(("geni-skills", host, editing)),
            back: if editing {
                "Back to skills"
            } else {
                "Back to Ask Geni"
            },
            locked: busy,
            busy,
        };
        let (back, step) = page.show(ui, |ui| self.contents(ui, density, host));
        if back {
            self.problem = None;
            if editing {
                self.open_list_after_edit();
            } else {
                self.page = Screen::Chat;
            }
            return;
        }
        match step {
            Some(Step::Create) => {
                self.create();
                ui.ctx().request_repaint();
            }
            Some(Step::Send(command)) => self.queued = Some(command),
            Some(Step::Refresh) => self.refresh(),
            None => {}
        }
    }

    fn contents(&mut self, ui: &mut Ui, density: Density, host: &str) -> Option<Step> {
        let busy = self.busy();
        if let Screen::Form(editor) = &mut self.page {
            let title = if editor.at.is_some() {
                "Edit skill"
            } else {
                "Create a skill"
            };
            page::heading(ui, density, title, None);
            if let Some(problem) = &self.problem {
                Words::Problem.show(ui, density, problem);
            }
            let form = ui.add_enabled_ui(!busy, |ui| editor.show(ui, density, host, &self.catalog));
            return form.inner.map(Step::Send);
        }
        let mut step = None;
        let title = match density {
            Density::Desktop => "Skills",
            Density::Touch => "My skills",
        };
        let room = !busy && self.catalog.len() < SKILL_LIMIT;
        if page::heading(ui, density, title, Some(("New skill", room))) {
            step = Some(Step::Create);
        }
        Words::Note.show(
            ui,
            density,
            "Type / in Ask Geni to see skills for the current conversation.",
        );
        if let Some(problem) = &self.problem {
            Words::Problem.show(ui, density, problem);
            let again = "Refresh skills";
            if button(ui, density, again, ButtonStyle::Secondary, !busy).clicked() {
                step = Some(Step::Refresh);
            }
        }
        if self.catalog.is_empty() {
            if !busy {
                Tip::Note.show(ui, density, match density {
                    Density::Desktop => "Save a request you use often, like “Summarize what’s blocking the release and who needs an answer.”",
                    Density::Touch => "Save a request you use often, like “Show me what’s blocking the release and who needs an answer.”",
                });
            }
            return step;
        }
        if let Some(command) = self.list(ui, density, !busy) {
            step = Some(Step::Send(command));
        }
        if self.catalog.len() >= SKILL_LIMIT {
            let full = "Remove an unused skill before creating another.";
            Words::Note.show(ui, density, full);
        }
        step
    }

    fn list(&self, ui: &mut Ui, density: Density, enabled: bool) -> Option<SkillCommand> {
        let touch = density == Density::Touch;
        let mut chosen = None;
        let mut list = |ui: &mut Ui| {
            for (index, skill) in self.catalog.iter().enumerate() {
                let (key, label) = (format!("/{}", skill.key), format!("Edit /{}", skill.key));
                let row = Item::new(&skill.name, &key)
                    .icon(Icon::Slash)
                    .divided(touch && index > 0)
                    .label(&label);
                let row = ui.push_id(&skill.at.id, |ui| row.show(ui, density, enabled));
                if row.inner.clicked() {
                    let at = skill.at.clone();
                    chosen = Some(SkillCommand::Read { at });
                }
            }
        };
        match density {
            Density::Touch => Card::Plain.show(ui, density, list),
            Density::Desktop => list(ui),
        }
        chosen
    }

    fn open_list_after_edit(&mut self) {
        self.page = Screen::List;
        self.refresh();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn catalog(version: u64) -> SkillResult {
        SkillResult::Catalog {
            skills: vec![SkillSummary {
                at: SkillRevision {
                    id: "a".repeat(32),
                    version,
                },
                name: "Get updates".into(),
                key: "progress".into(),
                needs_input: true,
                favorite_rank: None,
                summary: String::new(),
            }],
        }
    }

    #[test]
    fn saved_shortcuts_do_not_run_until_complete_or_follow_an_edit() {
        let mut skills = Skills::default();
        assert!(!skills.open_requested(true));
        skills.configure(true);
        skills.receive(catalog(1));
        assert!(skills.invocation("/progress").is_err());
        assert!(skills.invocation("/unknown hello").is_err());
        assert_eq!(skills.invocation("plain message"), Ok(None));
        let at = skills.invocation("/PROGRESS test").unwrap().unwrap();
        skills.selected = Some(("progress".to_owned(), at));
        skills.edited("/progress Example");
        skills.receive(catalog(2));
        assert_eq!(
            skills.invocation("/progress User"),
            Err(SKILL_CHANGED.into())
        );
        skills.edited("");
        assert_eq!(
            skills
                .invocation("/progress User")
                .unwrap()
                .unwrap()
                .version,
            2
        );
        skills.configure(false);
        assert!(skills.invocation("/progress User").is_err());
    }

    #[test]
    fn changing_access_clears_the_editor_and_only_saves_close_a_new_form() {
        let mut skills = Skills::default();
        skills.configure(true);
        skills.refresh();
        assert!(matches!(skills.take_request(), Some(SkillCommand::List)));
        skills.create();
        skills.receive(catalog(1));
        assert!(matches!(skills.page, Screen::Form(_)));
        let at = skills.catalog[0].at.clone();
        let skill = SkillDraft {
            name: "Get updates".into(),
            key: "progress".into(),
            instructions: "Report {input}".into(),
        };
        skills.receive(SkillResult::Edit {
            at: at.clone(),
            skill: skill.clone(),
        });
        assert!(!skills.dirty());
        skills.queued = Some(SkillCommand::Save {
            at: Some(at),
            skill,
        });
        assert!(skills.dirty());
        let _ = skills.take_request();
        assert!(skills.dirty());
        skills.interrupt();
        assert!(skills.shown() && !skills.busy());
        assert!(skills.problem.is_some());
        skills.configure(false);
        assert!(skills.catalog.is_empty() && !skills.shown());
    }

    #[test]
    fn short_and_narrow_screens_keep_the_editor_within_the_panel() {
        for (density, size) in [
            (Density::Touch, egui::vec2(320., 208.)),
            (Density::Touch, egui::vec2(411., 655.)),
            (Density::Desktop, egui::vec2(358., 580.)),
        ] {
            let ctx = egui::Context::default();
            crate::theme::register_fonts(&ctx);
            let mut skills = Skills::default();
            skills.configure(true);
            assert!(skills.open_requested(true));
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
            for _ in 0..3 {
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            skills.show(ui, density, "Office computer");
                            assert!(
                                ui.min_rect().right() <= screen.right() + 1.,
                                "{size:?} {:?}",
                                ui.min_rect()
                            );
                        });
                    },
                );
            }
            assert!(skills.shown() && !skills.dirty());
        }
    }
}
