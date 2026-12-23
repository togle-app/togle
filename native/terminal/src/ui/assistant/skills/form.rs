//! The editor of one skill. Its shortcut follows the name until someone
//! writes their own.
use super::{SkillCommand, SkillDraft, SkillRevision, SkillSummary, skill_key};
use crate::ui::{
    Density,
    page::{ButtonStyle, Field, Tip, Words, actions, button},
};
use egui::Ui;

#[derive(Default)]
pub(super) struct Editor {
    pub(super) at: Option<SkillRevision>,
    original: SkillDraft,
    draft: SkillDraft,
    manual_key: bool,
    deleting: bool,
}

impl Editor {
    pub(super) fn review(draft: SkillDraft) -> Self {
        Self {
            draft,
            ..Default::default()
        }
    }

    pub(super) fn edit(at: SkillRevision, skill: SkillDraft) -> Self {
        Self {
            at: Some(at),
            original: skill.clone(),
            draft: skill,
            manual_key: true,
            deleting: false,
        }
    }

    pub(super) fn changed(&self) -> bool {
        self.draft != self.original
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        density: Density,
        host: &str,
        existing: &[SkillSummary],
    ) -> Option<SkillCommand> {
        let at = self.at.as_ref().map(|at| (&at.id, at.version));
        let id = ui.id().with(("skill-editor", host, at));
        ui.push_id(id, |ui| {
            self.fields(ui, density);
            self.finish(ui, density, host, existing)
        })
        .inner
    }

    fn fields(&mut self, ui: &mut Ui, density: Density) {
        let name =
            Field::line("Name", "Morning review", 60).show(ui, density, &mut self.draft.name);
        if name.changed() && !self.manual_key {
            self.draft.key = skill_key(&self.draft.name);
        }
        let mut shortcut = Field::line("Shortcut", "morning-review", 32);
        if density == Density::Desktop {
            shortcut = shortcut.after("/");
        }
        let shortcut = shortcut.show(ui, density, &mut self.draft.key);
        if shortcut.changed() {
            self.manual_key = true;
            if self.draft.key.starts_with('/') {
                self.draft.key.remove(0);
            }
        }
        if shortcut.lost_focus() {
            self.draft.key = skill_key(&self.draft.key);
        }
        let hint = match density {
            Density::Desktop => {
                "Review recent agent activity for {input}. Give me the three most important decisions."
            }
            Density::Touch => {
                "Review recent agent activity for {input}. Share the three most important decisions."
            }
        };
        let instructions = Field::text("Instructions", hint, 4_000, 6).show(
            ui,
            density,
            &mut self.draft.instructions,
        );
        if name.changed() || shortcut.changed() || instructions.changed() {
            self.deleting = false;
        }
    }

    /// What is wrong with the draft, once there is something to say.
    fn problem(&self, skill: &SkillDraft, taken: bool) -> Option<&'static str> {
        if taken {
            return Some("That shortcut is already in use.");
        }
        let started = !skill.name.trim().is_empty() && !skill.instructions.trim().is_empty();
        skill.validate().err().filter(|_| started)
    }

    fn finish(
        &mut self,
        ui: &mut Ui,
        density: Density,
        host: &str,
        existing: &[SkillSummary],
    ) -> Option<SkillCommand> {
        let key = skill_key(&self.draft.key);
        let example = if key.is_empty() { "shortcut" } else { &key };
        let note = match density {
            Density::Desktop => format!(
                "Use {{input}} for details you’ll add after /{example}. Saved skills are shared with phones allowed on this desktop."
            ),
            Density::Touch => format!(
                "Use {{input}} for details after /{example}. This skill is shared with phones allowed on {host}."
            ),
        };
        let skill = SkillDraft {
            key,
            ..self.draft.clone()
        };
        let taken = existing.iter().any(|row| {
            row.key == skill.key && self.at.as_ref().is_none_or(|at| at.id != row.at.id)
        });
        if let Some(problem) = self.problem(&skill, taken) {
            Tip::Warning.show(ui, density, problem);
        }
        Words::Note.show(ui, density, note);
        let ready = !taken && skill.validate().is_ok();
        let press = match density {
            Density::Desktop => actions(ui, density, |ui| self.buttons(ui, density, ready)),
            Density::Touch => self.buttons(ui, density, ready),
        };
        match press? {
            Press::Save => Some(SkillCommand::Save {
                at: self.at.clone(),
                skill,
            }),
            Press::Delete => {
                let at = self.at.clone()?;
                Some(SkillCommand::Delete { at })
            }
            Press::Ask(ask) => {
                self.deleting = ask;
                None
            }
        }
    }

    fn buttons(&self, ui: &mut Ui, density: Density, ready: bool) -> Option<Press> {
        let touch = density == Density::Touch;
        let press = |ui: &mut Ui, label, style, on| button(ui, density, label, style, on).clicked();
        if press(ui, "Save skill", ButtonStyle::Primary, ready) {
            return Some(Press::Save);
        }
        self.at.as_ref()?;
        if !self.deleting {
            let (label, style) = if touch {
                ("Delete skill", ButtonStyle::Danger)
            } else {
                ("Delete", ButtonStyle::Secondary)
            };
            return press(ui, label, style, true).then_some(Press::Ask(true));
        }
        // The phone asks first. The desktop puts the safe answer first.
        if !touch && press(ui, "Keep", ButtonStyle::Secondary, true) {
            return Some(Press::Ask(false));
        }
        if press(ui, "Confirm delete", ButtonStyle::Danger, true) {
            return Some(Press::Delete);
        }
        (touch && press(ui, "Keep", ButtonStyle::Link, true)).then_some(Press::Ask(false))
    }
}

enum Press {
    Save,
    /// Shows or leaves the question before the skill is deleted.
    Ask(bool),
    Delete,
}
