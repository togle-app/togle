//! What Geni remembers on this computer: the preferences that someone wrote
//! and the habits that it learned. The host keeps both under a revision, so a
//! change never replaces what another device saved meanwhile.
use super::Press as Whole;
use togle_native_terminal::{
    pages::settings::{Button, End, Field, Line, More, Pick, Row},
    ui::{Symbol, moment},
    view::Look,
};
use togle_session::memory::{Area, Command, Habit, MAX_NOTES, NOTE_LIMIT, Preference, View};

/// The details with the form of a new preference, and those with the habits.
pub(super) const NEW: &str = "New preference";
pub(super) const HABITS: &str = "Habits";
/// The field of the form. What was undone in it belongs to one preference.
pub(super) const FIELD: &str = "Preference";
const AREAS: [Area; 3] = [Area::All, Area::Agents, Area::Meeting];

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Press {
    /// Learns and uses preferences, or pauses both.
    Learn(bool),
    /// Drops a preference or a habit.
    Forget(String),
    Edit(String),
    Area(Area),
    Save,
    /// Leaves the form. Words that nobody saved need a yes first.
    Close {
        sure: bool,
    },
    /// Goes on in the form after all.
    Stay,
    /// Takes the preference as another device saved it.
    Take,
    /// Goes on with the own words over the new state.
    Keep,
    Mute {
        habit: String,
        muted: bool,
    },
    /// Shows the skill that a habit suggests.
    Review(String),
    /// Asks before Geni forgets everything, or puts the question away.
    Ask(bool),
    Reset,
}

impl Press {
    /// The form shows other words from now on, so its field forgets what was
    /// undone in it.
    pub fn turns(&self) -> bool {
        matches!(
            self,
            Self::Edit(_) | Self::Save | Self::Take | Self::Close { sure: true }
        )
    }
}

fn on(press: Press) -> Whole {
    Whole::Memory(press)
}

fn button(look: Look, words: &str, press: Press) -> Button<Whole> {
    Button::new(look, words, on(press))
}

struct Form {
    /// The saved one that it changes.
    saved: Option<Preference>,
    area: Area,
    text: String,
    /// Asks before its words go.
    leaves: bool,
}

impl Default for Form {
    fn default() -> Self {
        Self {
            saved: None,
            area: Area::All,
            text: String::new(),
            leaves: false,
        }
    }
}

impl Form {
    fn of(saved: Preference) -> Self {
        Self {
            area: saved.area,
            text: saved.text.clone(),
            saved: Some(saved),
            leaves: false,
        }
    }

    fn edited(&self) -> bool {
        match &self.saved {
            Some(saved) => self.text != saved.text || self.area != saved.area,
            None => !self.text.trim().is_empty(),
        }
    }

    /// The preference as the computer has it now.
    fn now<'v>(&self, view: &'v View) -> Option<&'v Preference> {
        let saved = self.saved.as_ref()?;
        view.notes.iter().find(|note| note.id == saved.id)
    }

    /// Another device changed or forgot it.
    fn stale(&self, view: &View) -> bool {
        self.now(view) != self.saved.as_ref()
    }

    /// Why it can't be saved as it is, once there is something to say.
    fn wrong(&self, view: &View) -> Option<String> {
        let text = self.text.trim();
        let count = text.encode_utf16().count();
        let own = self.saved.as_ref().map(|saved| saved.id.as_str());
        let mut others = view
            .notes
            .iter()
            .filter(|note| Some(note.id.as_str()) != own);
        if count > NOTE_LIMIT {
            Some(format!("Shorten to {NOTE_LIMIT} characters ({count} now)."))
        } else if others.any(|note| note.text.to_lowercase() == text.to_lowercase()) {
            Some("This preference is already saved.".into())
        } else if own.is_none() && view.notes.len() >= MAX_NOTES {
            Some(full())
        } else {
            None
        }
    }

    fn change(&self, view: &View) -> Option<Command> {
        let text = self.text.trim();
        if text.is_empty() || !self.edited() || self.stale(view) || self.wrong(view).is_some() {
            return None;
        }
        Some(Command::Preference {
            at: view.at.clone(),
            id: self.saved.as_ref().map(|saved| saved.id.clone()),
            area: self.area,
            text: text.to_owned(),
        })
    }

    /// `step` is what the computer still does.
    fn lines(&mut self, view: &View, step: Option<&Step>) -> Vec<Line<'_, Whole>> {
        let mut lines = Vec::new();
        let saving = step == Some(&Step::Save);
        if self.leaves {
            lines.push(Line::Strong("Discard this preference draft?".into()));
            lines.push(Line::Buttons(vec![
                button(Look::Plain, "Keep editing", Press::Stay),
                button(Look::Danger, "Discard draft", Press::Close { sure: true }),
            ]));
            return lines;
        }
        if !saving && self.stale(view) {
            lines.extend(changed(self.now(view)));
        }
        let (saved, edited) = (self.saved.is_some(), self.edited());
        let wrong = self.wrong(view).filter(|_| edited);
        let ready = !changing(step) && self.change(view).is_some();
        let chosen = AREAS.iter().position(|area| *area == self.area);
        let options = AREAS.map(|area| (area.label().to_owned(), on(Press::Area(area))));
        // What goes to the computer stays as it is.
        let area = Pick::new("Apply to", chosen, options.into()).enabled(!saving);
        lines.push(Row::new("Apply to").end(End::Pick(area)).into());
        let field = Field::new(FIELD, &mut self.text)
            .hint("Show blockers first. Group updates by project.")
            .enabled(!saving);
        lines.push(field.lines().limit(NOTE_LIMIT).into());
        lines.push(match wrong {
            Some(words) => Line::Problem(words),
            None => Line::Small("Relevant preferences go to your connected AI when you ask for help. They cannot grant permissions.".into()),
        });
        let words = if saving {
            "Saving…"
        } else {
            "Save preference"
        };
        let mut buttons = vec![button(Look::Soft, words, Press::Save).when(ready)];
        if saved || edited {
            let close = Press::Close { sure: false };
            buttons.insert(0, button(Look::Plain, "Cancel", close).when(!saving));
        }
        lines.push(Line::Buttons(buttons));
        lines
    }
}

impl Form {
    /// The draft while this computer keeps no preferences.
    fn kept(&self) -> Vec<Line<'static, Whole>> {
        if !self.edited() {
            return Vec::new();
        }
        let discard = button(Look::Danger, "Discard draft", Press::Close { sure: true });
        vec![Line::Review(vec![
            Line::Strong("Nobody saved this preference. Geni can’t keep preferences now.".into()),
            Line::Text(self.text.clone()),
            Line::Buttons(vec![discard]),
        ])]
    }
}

fn full() -> String {
    format!("Forget a preference before adding another. This computer has {MAX_NOTES}.")
}

/// Someone saved or forgot this preference on another device. `now` is what
/// the computer has.
fn changed(now: Option<&Preference>) -> Vec<Line<'static, Whole>> {
    let Some(now) = now else {
        return vec![
            Line::Strong("This preference was forgotten.".into()),
            Line::Text("Copy your edit or save it as a new preference.".into()),
            Line::Buttons(vec![button(
                Look::Soft,
                "Review as new preference",
                Press::Keep,
            )]),
        ];
    };
    vec![
        Line::Strong("The saved preference changed.".into()),
        Line::Text(format!("{} · {}", now.area.label(), now.text)),
        Line::Buttons(vec![
            button(Look::Soft, "Use saved preference", Press::Take),
            button(Look::Soft, "Keep my edit", Press::Keep),
        ]),
    ]
}

/// What the computer still does for the page. Every change names the revision
/// that it is about, so there is only one at a time.
#[derive(Clone, Debug, PartialEq)]
enum Step {
    Learn(bool),
    Save,
    Forget(String),
    Mute(String),
    /// Sends the skill that a habit suggests. It changes nothing, so another
    /// press can take its place.
    Review(String),
    Reset,
}

fn changing(step: Option<&Step>) -> bool {
    step.is_some_and(|step| !matches!(step, Step::Review(_)))
}

/// What the computer remembers, and what someone changes about it.
#[derive(Default)]
pub(super) struct Memory {
    view: Option<View>,
    form: Form,
    /// Asks before Geni forgets everything.
    resets: bool,
    step: Option<Step>,
}

impl Memory {
    /// Another account or another host answers. Words that nobody saved stay
    /// for a new preference.
    pub fn disconnect(&mut self) {
        let kept = self.form.edited().then(|| std::mem::take(&mut self.form));
        *self = Self::default();
        if let Some(form) = kept {
            self.form = Form {
                saved: None,
                leaves: false,
                ..form
            };
        }
    }

    pub fn edited(&self) -> bool {
        self.form.edited()
    }

    /// The computer answered. `saved` says that it has the words of the form.
    pub fn receive(&mut self, view: View, saved: bool) {
        self.view = Some(view);
        if saved {
            self.form = Form::default();
        } else if !self.form.edited()
            && let Some(view) = &self.view
        {
            // A form without an edit follows the saved words.
            let now = self.form.now(view).cloned();
            if self.form.saved.is_some() {
                self.form = now.map(Form::of).unwrap_or_default();
            }
        }
    }

    /// The computer did what the last press asked for.
    pub fn done(&mut self, view: View) {
        match self.step.take() {
            Some(Step::Save) => return self.receive(view, true),
            Some(Step::Reset) => self.resets = false,
            _ => {}
        }
        self.receive(view, false);
    }

    /// It did not do that. The page shows what was there before, and what
    /// someone typed stays for another try.
    pub fn failed(&mut self) {
        self.step = None;
    }

    /// Does what a press means here. Returns what the computer has to do,
    /// once.
    pub fn act(&mut self, press: Press) -> Option<Command> {
        let command = self.command(press)?;
        self.step = Some(match &command {
            Command::Open => return Some(command),
            Command::ReviewSkill { id, .. } => Step::Review(id.clone()),
            Command::Learn { enabled, .. } => Step::Learn(*enabled),
            Command::Preference { .. } => Step::Save,
            Command::Forget { id, .. } => Step::Forget(id.clone()),
            Command::Mute { id, .. } => Step::Mute(id.clone()),
            Command::Reset { .. } => Step::Reset,
        });
        Some(command)
    }

    fn command(&mut self, press: Press) -> Option<Command> {
        let step = self.step.as_ref();
        let rests = match &press {
            Press::Learn(_) | Press::Forget(_) | Press::Mute { .. } => changing(step),
            Press::Reset | Press::Ask(_) => changing(step),
            Press::Review(id) => {
                changing(step) || matches!(step, Some(Step::Review(one)) if one == id)
            }
            Press::Save => changing(step),
            // The form stays as it went to the computer.
            Press::Edit(_)
            | Press::Area(_)
            | Press::Close { .. }
            | Press::Stay
            | Press::Take
            | Press::Keep => step == Some(&Step::Save),
        };
        if rests {
            return None;
        }
        let form = &mut self.form;
        if press == (Press::Close { sure: true }) {
            *form = Form::default();
        }
        let view = self.view.as_ref()?;
        let at = view.at.clone();
        match press {
            Press::Learn(enabled) => return Some(Command::Learn { at, enabled }),
            Press::Forget(id) => return Some(Command::Forget { at, id }),
            Press::Mute { habit: id, muted } => return Some(Command::Mute { at, id, muted }),
            Press::Review(id) => return Some(Command::ReviewSkill { at, id }),
            Press::Save => return form.change(view),
            // The question stays until the computer answered.
            Press::Reset => return self.resets.then_some(Command::Reset { at }),
            Press::Ask(asks) => self.resets = asks,
            Press::Edit(id) if !form.edited() => {
                let note = view.notes.iter().find(|note| note.id == id);
                *form = note.cloned().map(Form::of).unwrap_or_default();
            }
            Press::Edit(_) => {}
            Press::Area(area) => form.area = area,
            Press::Close { .. } if !form.edited() => *form = Form::default(),
            Press::Close { .. } => form.leaves = true,
            Press::Stay => form.leaves = false,
            Press::Take => {
                let now = form.now(view).cloned();
                *form = now.map(Form::of).unwrap_or_default();
            }
            Press::Keep => form.saved = form.now(view).cloned(),
        }
        None
    }

    /// The switch, the preferences with their form, and the habits.
    pub fn lines(&mut self) -> Vec<Line<'_, Whole>> {
        let Some(view) = &self.view else {
            return self.form.kept();
        };
        let step = self.step.as_ref();
        let free = !changing(step);
        let learns = match step {
            Some(Step::Learn(learns)) => *learns,
            _ => view.enabled,
        };
        let switch = free.then(|| on(Press::Learn(!learns)));
        let row = Row::new("Remember preferences").switch(learns, switch);
        let mut lines: Vec<Line<'_, Whole>> = vec![row.into()];
        let edited = self.form.edited() || step == Some(&Step::Save);
        let own = self.form.saved.as_ref().map(|saved| saved.id.clone());
        let mut form = Some(self.form.lines(view, step));
        for note in view.notes.iter().filter(|_| learns) {
            let row = Row::new(note.text.clone()).note(note.area.label());
            if own.as_ref() == Some(&note.id) {
                lines.push(row.into());
                lines.extend(form.take().map(Line::Review));
                continue;
            }
            let edit = on(Press::Edit(note.id.clone()));
            let edit = Button::icon(Symbol::Pencil, format!("Edit {}", note.text), edit);
            let forget = Press::Forget(note.id.clone());
            let forget = button(Look::Text, forgets(step, &note.id), forget).when(free);
            let forget = forget.label(format!("Forget {}", note.text));
            // Another edit has words that nobody saved.
            lines.push(row.button(edit.when(!edited)).button(forget).into());
        }
        if own.is_some() {
            lines.extend(form.take().map(Line::Review));
        } else if edited || learns && view.notes.len() < MAX_NOTES {
            lines.extend(form.take().map(|form| Line::More(More::new(NEW, form))));
        } else if learns {
            lines.push(Line::Small(full()));
        }
        lines.push(More::new(HABITS, habits(view, self.resets, step)).into());
        lines
    }
}

/// The words of the button that forgets this.
fn forgets(step: Option<&Step>, id: &str) -> &'static str {
    match step {
        Some(Step::Forget(one)) if one == id => "Forgetting…",
        _ => "Forget",
    }
}

fn habits(view: &View, resets: bool, step: Option<&Step>) -> Vec<Line<'static, Whole>> {
    let rows = view
        .habits
        .iter()
        .map(|habit| row(view, habit, step).into());
    let mut lines: Vec<Line<'static, Whole>> = rows.collect();
    if view.habits.is_empty() {
        lines.push(Line::Small("When you repeat a request, use a skill or ask twice for shorter answers, what Geni learned appears here.".into()));
    }
    lines.push(Line::Small("Habits stay on this computer and expire after 90 days. Geni asks before it creates a skill.".into()));
    let free = !changing(step);
    if !resets {
        let ask = button(Look::Soft, "Reset memory", Press::Ask(true));
        lines.push(Line::Buttons(vec![ask.when(free)]));
        return lines;
    }
    let reset = match step {
        Some(Step::Reset) => "Forgetting…",
        _ => "Forget all",
    };
    lines.push(Line::Review(vec![
        Line::Strong("Forget all preferences and habits for this account?".into()),
        Line::Text("Your conversations, skills and schedules stay as they are.".into()),
        Line::Buttons(vec![
            button(Look::Plain, "Keep", Press::Ask(false)).when(free),
            button(Look::Danger, reset, Press::Reset).when(free),
        ]),
    ]));
    lines
}

fn row(view: &View, habit: &Habit, step: Option<&Step>) -> Row<'static, Whole> {
    let ignored = if habit.muted { "Ignored · " } else { "" };
    let unit = if habit.count == 1 {
        "choice"
    } else {
        "choices"
    };
    let when = moment(habit.at).map_or_else(String::new, |at| format!(" · {at}"));
    let (detail, count) = (&habit.detail, habit.count);
    let note = format!("{detail} {ignored}{count} {unit}{when}");
    let mut row = Row::new(habit.title.clone()).note(note);
    let free = !changing(step);
    // `busy` is what the button says while the computer does it.
    let act = |words: &str, busy: Option<&str>, press| {
        button(Look::Text, busy.unwrap_or(words), press)
            .label(format!("{words} {}", habit.title))
            .when(free && busy.is_none())
    };
    let offered = view.reviewable.contains(&habit.id) && !habit.muted;
    if offered && view.enabled {
        let opens = matches!(step, Some(Step::Review(id)) if *id == habit.id);
        let review = Press::Review(habit.id.clone());
        row = row.button(act("Review skill", opens.then_some("Opening…"), review));
    }
    let words = if habit.muted { "Use again" } else { "Ignore" };
    let mute = Press::Mute {
        habit: habit.id.clone(),
        muted: !habit.muted,
    };
    let mutes = matches!(step, Some(Step::Mute(id)) if *id == habit.id);
    let gone = matches!(step, Some(Step::Forget(id)) if *id == habit.id);
    row.button(act(words, mutes.then_some("Saving…"), mute))
        .button(act(
            "Forget",
            gone.then_some("Forgetting…"),
            Press::Forget(habit.id.clone()),
        ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(at: &str, text: &str) -> View {
        View {
            at: at.into(),
            enabled: true,
            notes: vec![Preference {
                id: "one".into(),
                area: Area::Agents,
                text: text.into(),
            }],
            habits: vec![Habit {
                id: "habit".into(),
                title: "Agent updates · Answer length".into(),
                detail: "You asked for this twice.".into(),
                count: 2,
                at: 1_700_000_000_000,
                muted: false,
            }],
            reviewable: vec!["habit".into()],
            suggestion: None,
        }
    }

    fn memory(text: &str) -> Memory {
        let mut memory = Memory::default();
        memory.receive(view("1", text), false);
        memory
    }

    #[test]
    fn only_a_saved_preference_closes_its_form() {
        let mut memory = memory("Now");
        assert!(memory.act(Press::Save).is_none(), "nothing to save");
        memory.form.text = "Always lead with risks".into();
        memory.act(Press::Area(Area::Meeting));
        let sent = memory.act(Press::Save);
        assert!(
            matches!(sent, Some(Command::Preference { at, id: None, area, text })
            if at == "1" && area == Area::Meeting && text == "Always lead with risks")
        );
        assert!(memory.act(Press::Save).is_none(), "it goes out once");
        memory.act(Press::Area(Area::All));
        memory.act(Press::Close { sure: true });
        assert!(memory.form.area == Area::Meeting && memory.edited());
        // The computer said no, and the page reads again.
        memory.failed();
        memory.receive(view("2", "Updated"), false);
        assert!(memory.edited());
        let sent = memory.act(Press::Save);
        assert!(matches!(sent, Some(Command::Preference { at, .. }) if at == "2"));
        memory.done(view("3", "Updated"));
        assert!(!memory.edited() && memory.act(Press::Save).is_none());
    }

    #[test]
    fn one_change_at_a_time_goes_to_the_computer() {
        let mut memory = memory("Original");
        let sent = memory.act(Press::Learn(false));
        assert!(matches!(sent, Some(Command::Learn { enabled: false, .. })));
        // The next change needs the revision that this one brings.
        for press in [Press::Learn(true), Press::Forget("one".into())] {
            assert!(memory.act(press).is_none());
        }
        memory.failed();
        // Another press takes the place of a review.
        assert!(memory.act(Press::Review("habit".into())).is_some());
        assert!(memory.act(Press::Review("habit".into())).is_none());
        assert!(memory.act(Press::Forget("habit".into())).is_some());
        assert!(memory.act(Press::Review("habit".into())).is_none());
    }

    #[test]
    fn an_edit_never_replaces_what_another_device_saved() {
        let mut memory = memory("Original");
        memory.act(Press::Edit("one".into()));
        memory.receive(view("2", "Theirs"), false);
        assert_eq!(memory.form.text, "Theirs", "nobody typed here yet");
        memory.form.text = "My edit".into();
        memory.receive(view("3", "Other edit"), false);
        assert_eq!(memory.form.text, "My edit");
        assert!(memory.act(Press::Save).is_none());
        // It needs a choice first, and then a save of its own.
        assert!(memory.act(Press::Keep).is_none());
        let sent = memory.act(Press::Save);
        assert!(
            matches!(sent, Some(Command::Preference { at, id: Some(id), .. })
            if at == "3" && id == "one")
        );
        memory.failed();
        memory.form.saved.as_mut().unwrap().text = "Before".into();
        memory.act(Press::Take);
        assert!(memory.form.text == "Other edit" && !memory.edited());
        // One that is gone can only come back as a new one.
        memory.form.text = "My edit".into();
        let mut gone = view("4", "");
        gone.notes.clear();
        memory.receive(gone, false);
        assert!(memory.act(Press::Save).is_none());
        memory.act(Press::Keep);
        let sent = memory.act(Press::Save);
        assert!(matches!(sent, Some(Command::Preference { id: None, .. })));
    }

    #[test]
    fn words_that_nobody_saved_go_only_after_a_question() {
        let mut memory = memory("Original");
        memory.form.text = "Keep replies short".into();
        memory.act(Press::Edit("one".into()));
        assert_eq!(memory.form.text, "Keep replies short");
        memory.act(Press::Close { sure: false });
        assert!(memory.form.leaves && memory.edited());
        memory.act(Press::Stay);
        assert!(!memory.form.leaves);
        // Another account answers now.
        memory.disconnect();
        assert!(memory.edited() && memory.view.is_none());
        memory.receive(view("9", "Another"), false);
        memory.act(Press::Close { sure: true });
        assert!(!memory.edited());
    }

    #[test]
    fn geni_forgets_everything_only_after_a_question() {
        let mut memory = memory("Original");
        assert!(memory.act(Press::Reset).is_none());
        memory.act(Press::Ask(true));
        // The page reads again while someone thinks about it.
        memory.receive(view("1", "Original"), false);
        let sent = memory.act(Press::Reset);
        assert!(matches!(sent, Some(Command::Reset { at }) if at == "1"));
        assert!(memory.act(Press::Reset).is_none() && memory.resets);
        memory.done(view("2", "Original"));
        assert!(!memory.resets);
        memory.act(Press::Ask(true));
        memory.act(Press::Ask(false));
        assert!(memory.act(Press::Reset).is_none());
    }

    #[test]
    fn a_preference_is_new_and_fits() {
        let mut memory = memory("Show blockers first");
        memory.form.text = "show BLOCKERS first".into();
        let known = memory.view.as_ref().unwrap();
        let wrong = memory.form.wrong(known).unwrap();
        assert_eq!(wrong, "This preference is already saved.");
        memory.form.text = "x".repeat(NOTE_LIMIT + 1);
        assert!(memory.form.wrong(known).unwrap().starts_with("Shorten to"));
        assert!(memory.act(Press::Save).is_none());
        // The same words count once for the preference that has them.
        memory.form = Form::default();
        memory.act(Press::Edit("one".into()));
        memory.act(Press::Area(Area::All));
        assert!(memory.act(Press::Save).is_some());
    }
}
