//! The saved requests of Geni in the settings, with the form of one of them.
//! The computer where Geni runs keeps them.
use super::{Block, Button, End, Field, Line, More, Row};
use crate::{ui::Symbol, view::Look};
use togle_session::skills::{
    SKILL_LIMIT, SkillCommand, SkillDraft, SkillResult, SkillRevision, SkillSummary, built_in,
    skill_key,
};

/// The details with the form of a new skill.
pub const NEW: &str = "New skill";
/// The most letters that a name, a shortcut and a request take.
const NAME: usize = 60;
const SHORTCUT: usize = 32;
const REQUEST: usize = 4_000;

#[derive(Clone, Debug, PartialEq)]
pub enum Press {
    Edit(SkillRevision),
    /// Asks before it removes one, or puts the question away.
    Ask(Option<SkillRevision>),
    Remove(SkillRevision),
    Save,
    Close,
}

/// The form of a skill.
#[derive(Default)]
struct Form {
    /// The saved one that it changes.
    at: Option<SkillRevision>,
    saved: SkillDraft,
    draft: SkillDraft,
}

impl Form {
    fn edited(&self) -> bool {
        self.draft != self.saved
    }

    /// What goes to the computer. A new skill takes its name from its
    /// shortcut.
    fn skill(&self) -> SkillDraft {
        let key = skill_key(&self.draft.key);
        let name = match self.draft.name.trim() {
            "" => named(&key),
            name => name.to_owned(),
        };
        SkillDraft {
            key,
            name,
            instructions: self.draft.instructions.trim().to_owned(),
        }
    }

    /// Whether another skill or a built-in command has the shortcut.
    fn taken(&self, skills: &[SkillSummary]) -> bool {
        let key = skill_key(&self.draft.key);
        let other = |row: &SkillSummary| self.at.as_ref().is_none_or(|at| at.id != row.at.id);
        built_in(&key) || skills.iter().any(|row| other(row) && row.key == key)
    }
}

/// "morning-brief" is "Morning brief".
fn named(key: &str) -> String {
    let words = key.replace('-', " ");
    let mut letters = words.chars();
    let first = letters.next().into_iter().flat_map(char::to_uppercase);
    first.chain(letters).collect()
}

/// What the computer still does for the page.
#[derive(Clone, Debug, PartialEq)]
enum Step {
    /// Sends the whole of a skill for the form.
    Open(SkillRevision),
    Save,
    Remove(SkillRevision),
}

#[derive(Default)]
pub struct Skills {
    saved: Option<Vec<SkillSummary>>,
    form: Form,
    /// The one that someone wants to remove.
    removes: Option<SkillRevision>,
    step: Option<Step>,
    /// The page scrolls to the skills when it shows them next.
    reveals: bool,
}

impl Skills {
    /// Someone typed something that no computer has yet.
    pub fn edited(&self) -> bool {
        self.form.edited()
    }

    /// A change is on its way, so the next one waits.
    fn changes(&self) -> bool {
        matches!(self.step, Some(Step::Save | Step::Remove(_)))
    }

    /// The page starts at the skills.
    pub fn reveal(&mut self) {
        self.reveals = true;
    }

    /// Another account answers, or another computer that is `elsewhere`. What
    /// someone typed stays. There it is a new skill.
    pub fn disconnect(&mut self, elsewhere: bool) {
        self.saved = None;
        self.removes = None;
        self.step = None;
        if !self.form.edited() {
            self.form = Form::default();
        } else if elsewhere {
            self.form.at = None;
        }
    }

    /// Puts a suggested skill into the form. Nobody saved it yet.
    pub fn review(&mut self, skill: SkillDraft) -> Result<(), &'static str> {
        if self.form.edited() || self.step == Some(Step::Save) {
            return Err("Save or cancel the other skill before you review this one.");
        }
        self.form = Form {
            draft: skill,
            ..Form::default()
        };
        self.reveals = true;
        Ok(())
    }

    /// The computer answered. `saved` says that it has the words of the form.
    pub fn receive(&mut self, answer: SkillResult, saved: bool) {
        match answer {
            SkillResult::Catalog { skills } => {
                let gone = |at: &SkillRevision| !skills.iter().any(|row| row.at.id == at.id);
                if matches!(&self.step, Some(Step::Remove(at)) if gone(at)) {
                    self.step = None;
                }
                self.saved = Some(skills);
                if saved {
                    self.form = Form::default();
                    self.step = None;
                }
            }
            SkillResult::Edit { at, skill } => {
                if matches!(&self.step, Some(Step::Open(open)) if open.id == at.id) {
                    self.step = None;
                }
                // Someone can have typed another one meanwhile.
                if !self.form.edited() {
                    self.form = Form {
                        at: Some(at),
                        saved: skill.clone(),
                        draft: skill,
                    };
                }
            }
        }
    }

    /// The computer did not do the last request, or nobody waits for it any
    /// more. What someone typed stays for another try.
    pub fn failed(&mut self) {
        self.step = None;
    }

    /// Does what a press means here. Returns what the computer has to do,
    /// once.
    pub fn act(&mut self, press: Press) -> Option<SkillCommand> {
        match press {
            Press::Edit(_) | Press::Remove(_) | Press::Save if self.changes() => {}
            Press::Edit(_) if self.form.edited() => {}
            Press::Edit(at) => {
                self.removes = None;
                let open = Some(Step::Open(at.clone()));
                if self.step != open {
                    self.step = open;
                    return Some(SkillCommand::Read { at });
                }
            }
            Press::Ask(at) => self.removes = at,
            Press::Remove(at) => {
                if self.removes.take().as_ref() == Some(&at) {
                    self.step = Some(Step::Remove(at.clone()));
                    return Some(SkillCommand::Delete { at });
                }
            }
            Press::Save => {
                self.step = Some(Step::Save);
                return Some(SkillCommand::Save {
                    at: self.form.at.clone(),
                    skill: self.form.skill(),
                });
            }
            Press::Close if self.step == Some(Step::Save) => {}
            Press::Close => self.form = Form::default(),
        }
        None
    }

    /// The list with its form. Nothing before the computer sent its list.
    /// `free` says whether the computer can answer.
    pub fn block<'a, K: 'a>(
        &'a mut self,
        free: bool,
        wrap: impl Fn(Press) -> K + Copy,
    ) -> Option<Block<'a, K>> {
        if self.saved.is_none() && !self.form.edited() {
            return None;
        }
        let reveals = std::mem::take(&mut self.reveals);
        let free = free && !self.changes();
        let saving = self.step == Some(Step::Save);
        let skills = self.saved.as_deref().unwrap_or_default();
        let button = |look, words: String, press| Button::new(look, words, wrap(press)).when(free);
        let icon = |symbol, words: String, press| Button::icon(symbol, words, wrap(press));
        let mut block = Block::new("Skills").reveal(reveals);
        let form = &mut self.form;
        let (own, edited) = (form.at.clone(), form.edited());
        let taken = form.taken(skills);
        let ready = free && !taken && form.skill().validate().is_ok();
        let mut form = Some(fields(form, taken, ready, saving, wrap));
        for item in skills {
            let about = [item.summary.as_str(), item.name.as_str()];
            let about = about.into_iter().find(|words| !words.is_empty());
            let about = match &self.step {
                Some(Step::Remove(at)) if *at == item.at => "Removing…",
                Some(Step::Open(at)) if *at == item.at => "Opening…",
                _ => about.unwrap_or_default(),
            };
            let row = Row::new(format!("/{}", item.key)).note(about);
            let name = |act: &str| format!("{act} /{}", item.key);
            if own.as_ref().is_some_and(|at| at.id == item.at.id) {
                block = block.line(row).lines(form.take().map(Line::Review));
            } else if self.removes.as_ref() == Some(&item.at) {
                let remove = Press::Remove(item.at.clone());
                block = block.line(row.end(End::Group(vec![
                    End::Button(button(Look::Plain, "Cancel".into(), Press::Ask(None))),
                    End::Button(button(Look::Soft, name("Remove"), remove)),
                ])));
            } else {
                let edit = icon(Symbol::Pencil, name("Edit"), Press::Edit(item.at.clone()));
                let ask = Press::Ask(Some(item.at.clone()));
                let ask = icon(Symbol::SmallX, name("Remove"), ask).when(free);
                // Another edit has words that nobody saved.
                block = block.line(row.button(edit.when(free && !edited)).button(ask));
            }
        }
        if own.is_none() && !edited && skills.len() >= SKILL_LIMIT {
            let words = "Remove an unused skill before you add another.";
            return Some(block.line(Line::Small(words.into())));
        }
        // The saved one that the form changes can be gone.
        Some(match form {
            Some(lines) => block.line(More::new(NEW, lines)),
            None => block,
        })
    }
}

fn fields<'a, K: 'a>(
    form: &'a mut Form,
    taken: bool,
    ready: bool,
    saving: bool,
    wrap: impl Fn(Press) -> K + Copy,
) -> Vec<Line<'a, K>> {
    let (saved, edited) = (form.at.is_some(), form.edited());
    let started = !form.draft.key.is_empty();
    // A suggestion of Geni brings a name of its own.
    let has_name = saved || !form.draft.name.is_empty();
    let mut lines = Vec::new();
    if has_name {
        let name = Field::new("Name", &mut form.draft.name).limit(NAME);
        lines.push(Line::Field(name.enabled(!saving)));
    }
    // What goes to the computer stays as it is.
    let key = Field::new("Shortcut", &mut form.draft.key).hint("brief");
    lines.push(Line::Field(key.limit(SHORTCUT).enabled(!saving)));
    let request = Field::new("Request", &mut form.draft.instructions);
    let request = request.lines().limit(REQUEST).enabled(!saving);
    lines.push(Line::Field(request));
    let words = if taken && started {
        "Choose a unique shortcut. Built-in commands are reserved."
    } else {
        "Write {input} where the words after the shortcut belong. Phones that use this Geni get the skill too."
    };
    lines.push(Line::Small(words.into()));
    let words = if saving { "Saving…" } else { "Save skill" };
    let save = Button::new(Look::Soft, words, wrap(Press::Save));
    let mut buttons = vec![save.when(ready)];
    if saved || edited {
        let close = Button::new(Look::Plain, "Cancel", wrap(Press::Close));
        buttons.insert(0, close.when(!saving));
    }
    lines.push(Line::Buttons(buttons));
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn summary(id: &str, key: &str, version: u64) -> SkillSummary {
        SkillSummary {
            at: SkillRevision {
                id: id.into(),
                version,
            },
            key: key.into(),
            name: named(key),
            needs_input: false,
            favorite_rank: None,
            summary: "Summarize my open tasks".into(),
        }
    }

    fn skills() -> Skills {
        let mut skills = Skills::default();
        let saved = vec![summary("s1", "brief", 1), summary("s2", "triage", 1)];
        skills.receive(SkillResult::Catalog { skills: saved }, false);
        skills
    }

    fn draft(key: &str, words: &str) -> SkillDraft {
        SkillDraft {
            key: key.into(),
            name: String::new(),
            instructions: words.into(),
        }
    }

    #[test]
    fn a_new_skill_needs_a_shortcut_of_its_own() {
        let mut form = Form::default();
        let saved = skills().saved.unwrap();
        form.draft = draft("/Brief", "Summarize my open tasks in three lines.");
        assert!(form.taken(&saved), "someone has it already");
        form.draft.key = "goal".into();
        assert!(form.taken(&saved), "a command of Geni");
        form.draft.key = "Morning brief".into();
        assert!(!form.taken(&saved));
        let skill = form.skill();
        let names = (skill.key.as_str(), skill.name.as_str());
        assert_eq!(names, ("morning-brief", "Morning brief"));
        assert!(skill.validate().is_ok() && form.edited());
    }

    #[test]
    fn a_skill_leaves_only_after_a_second_press() {
        let mut skills = skills();
        let at = skills.saved.as_ref().unwrap()[0].at.clone();
        assert!(skills.act(Press::Remove(at.clone())).is_none());
        assert!(skills.act(Press::Ask(Some(at.clone()))).is_none());
        let sent = skills.act(Press::Remove(at.clone()));
        assert_eq!(sent, Some(SkillCommand::Delete { at }));
        // Nothing else goes out before the computer answered.
        let other = skills.saved.as_ref().unwrap()[1].at.clone();
        assert!(skills.act(Press::Edit(other.clone())).is_none());
        // This list is from before the change.
        let list = |rows: Vec<SkillSummary>| SkillResult::Catalog { skills: rows };
        let rows = skills.saved.clone().unwrap();
        skills.receive(list(rows.clone()), false);
        assert!(skills.changes());
        skills.receive(list(rows[1..].to_vec()), false);
        assert!(!skills.changes());
        assert!(skills.act(Press::Edit(other)).is_some());
    }

    #[test]
    fn a_skill_goes_out_once_and_its_words_stay_until_it_is_saved() {
        let mut skills = skills();
        skills.form.draft = draft("release-notes", "Summarize the release notes.");
        assert!(skills.act(Press::Save).is_some());
        assert!(skills.act(Press::Save).is_none());
        assert!(skills.act(Press::Close).is_none() && skills.edited());
        assert!(skills.review(draft("other", "Another one.")).is_err());
        skills.failed();
        assert_eq!(skills.form.draft.key, "release-notes");
        assert!(skills.act(Press::Save).is_some(), "someone tries it again");
        let rows = skills.saved.clone().unwrap();
        skills.receive(SkillResult::Catalog { skills: rows }, true);
        assert!(!skills.edited() && !skills.changes());
    }

    /// A skill that Geni suggests is an edit like any other. Only a press on
    /// "Save skill" keeps it.
    #[test]
    fn a_suggested_skill_waits_for_someone_to_save_it() {
        let mut skills = skills();
        let suggested = draft("release-notes", "Summarize the release notes.");
        assert_eq!(skills.review(suggested.clone()), Ok(()));
        assert!(skills.edited() && skills.reveals);
        assert!(skills.review(draft("other", "Another one.")).is_err());
        assert_eq!(skills.form.draft, suggested, "the first one stays");
        // Another read of the list keeps it, and so does a failed save.
        let list = |skills: &Skills| SkillResult::Catalog {
            skills: skills.saved.clone().unwrap(),
        };
        let again = list(&skills);
        skills.receive(again, false);
        assert!(skills.edited());
        let sent = skills.act(Press::Save);
        assert!(matches!(sent, Some(SkillCommand::Save { at: None, .. })));
        assert!(skills.edited());
        let saved = list(&skills);
        skills.receive(saved, true);
        assert!(!skills.edited());
    }

    #[test]
    fn typed_words_stay_when_another_skill_or_computer_answers() {
        let mut skills = skills();
        let at = skills.saved.as_ref().unwrap()[0].at.clone();
        let read = skills.act(Press::Edit(at.clone()));
        assert_eq!(read, Some(SkillCommand::Read { at: at.clone() }));
        skills.receive(
            SkillResult::Edit {
                at: at.clone(),
                skill: draft("brief", "Summarize my open tasks"),
            },
            false,
        );
        assert!(!skills.edited());
        skills.form.draft.instructions = "Summarize them in three lines".into();
        let other = skills.saved.as_ref().unwrap()[1].at.clone();
        assert!(skills.act(Press::Edit(other.clone())).is_none());
        let late = SkillResult::Edit {
            at: other,
            skill: draft("triage", "Sort the Inbox"),
        };
        skills.receive(late, false);
        assert_eq!(skills.form.draft.key, "brief");
        skills.disconnect(false);
        assert!(skills.saved.is_none() && skills.edited());
        let sent = skills.act(Press::Save);
        assert!(matches!(sent, Some(SkillCommand::Save { at: Some(own), .. }) if own == at));
        skills.disconnect(true);
        let sent = skills.act(Press::Save);
        assert!(matches!(sent, Some(SkillCommand::Save { at: None, .. })));
    }
}
