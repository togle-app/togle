//! The dialogs that Geni opens over the window: its commands, a new skill, a
//! preference, and what waits for someone. Nothing is saved before someone
//! looked at it here.
use super::{Client, Destination, Errand, Geni, assistant, panel::Surroundings};
use eframe::egui::Context;
use std::time::{Duration, Instant};
use togle_native_terminal::{
    lend,
    pages::geni::{
        CommandRow, FormAction, Guide, GuideAction, Info, InfoAction, PreferenceForm, SkillForm,
        Standing, guide, info, preference_form, skill_form,
    },
    view,
};
use togle_session::{
    Action, Reply,
    memory::{Area, Command, MAX_NOTES, NOTE_LIMIT, View},
    skills::{SkillDraft, built_in, skill_key},
};

/// What is open. It belongs to the account that was connected then.
pub(super) struct Dialog {
    context: Option<String>,
    kind: Kind,
}

pub(super) enum Kind {
    Guide {
        query: String,
        /// What someone sent is no command.
        wrong: bool,
    },
    Skill(Skill),
    Preference(Box<Preference>),
    /// No agent reads GitHub.
    Github,
}

impl Dialog {
    /// It has words that no computer keeps yet. They stay when Ask Geni closes
    /// around the dialog.
    pub(super) fn edited(&self) -> bool {
        match &self.kind {
            Kind::Guide { .. } | Kind::Github => false,
            Kind::Skill(skill) => !skill.name.is_empty() || !skill.request.trim().is_empty(),
            Kind::Preference(page) => !page.text.trim().is_empty(),
        }
    }
}

/// A new skill before a computer keeps it.
#[derive(Default)]
pub(super) struct Skill {
    name: String,
    request: String,
    /// The computer still saves these words.
    saving: bool,
    /// Why the computer did not save these words.
    failed: Option<String>,
}

pub(super) struct Preference {
    text: String,
    area: usize,
    /// What the computer remembers now.
    known: Option<View>,
    /// It has to say that, or to say it again after it saved nothing.
    reads: bool,
    /// The computer still saves these words.
    saving: bool,
    /// Why the computer did not answer or save these words.
    failed: Option<String>,
}

/// The areas in the order of the list.
const AREAS: [Area; 3] = [Area::All, Area::Agents, Area::Meeting];

const SAVED: &str = "Preference saved";
const UNSURE: &str =
    "Togle did not confirm this preference. Check the saved ones before you try again.";

/// Nobody knows whether a new skill is there.
pub(super) const UNSURE_SKILL: &str =
    "This computer did not confirm the change. Check your skills before you try again.";

/// How long a few words stay on the screen.
const SAID: Duration = Duration::from_millis(2_900);

/// What the next frame does with the dialog.
enum Next {
    Stays,
    Closes,
    Goes(Destination),
}

impl Geni {
    fn context(&self) -> Option<String> {
        let connection = self.connection.as_ref();
        connection.and_then(|connection| connection.context.clone())
    }

    pub(super) fn open_dialog(&mut self, kind: Kind) {
        self.dialog = Some(Dialog {
            context: self.context(),
            kind,
        });
    }

    /// Shows a preference with these words before a computer keeps it.
    pub(super) fn review_preference(&mut self, client: &mut Client, text: String) {
        let area = Area::suggest(&text, Area::All);
        let mut page = Preference {
            text,
            area: AREAS.iter().position(|one| *one == area).unwrap_or(0),
            known: None,
            reads: true,
            saving: false,
            failed: None,
        };
        // A read for an earlier dialog says nothing new.
        self.memory_sent.take_if(|(_, saves)| !*saves);
        self.follow_memory(client, &mut page);
        self.open_dialog(Kind::Preference(Box::new(page)));
    }

    /// Someone reviews a preference for the account in use. The dialog takes
    /// the answers itself.
    pub(super) fn reviews_preference(&self) -> bool {
        self.dialog.as_ref().is_some_and(|dialog| {
            matches!(dialog.kind, Kind::Preference(_)) && dialog.context == self.context()
        })
    }

    fn ask_memory(&mut self, client: &mut Client, page: &mut Preference, command: Command) {
        let Some(context) = self.context() else {
            page.failed = Some("Connect an AI account first.".to_owned());
            (page.reads, page.saving) = (false, false);
            return;
        };
        let saves = command.revision().is_some();
        let action = Action::GeniMemory { context, command };
        let sent = match saves {
            true => Errand::start(client, action),
            false => Errand::look(client, action),
        };
        self.memory_sent = Some((sent, saves));
    }

    /// Reads what the computer remembers, once it is done with everything
    /// before. Returns whether it has the words of this page now.
    fn follow_memory(&mut self, client: &mut Client, page: &mut Preference) -> bool {
        if self.memory_answer(client, Some(&mut *page)) {
            return true;
        }
        if page.reads && self.memory_sent.is_none() {
            self.ask_memory(client, page, Command::Open);
            self.memory_answer(client, Some(page));
        }
        false
    }

    /// Takes the answer of the computer. `page` is the dialog that is open.
    /// Returns whether its words are saved.
    pub(super) fn memory_answer(&mut self, client: &Client, page: Option<&mut Preference>) -> bool {
        let sent = self.memory_sent.as_ref();
        let Some(reply) = sent.and_then(|(sent, _)| sent.take(client)) else {
            return false;
        };
        let saves = self.memory_sent.take().is_some_and(|(_, saves)| saves);
        let result = match reply {
            Ok(Reply::GeniMemory(view)) => Ok(view),
            Ok(Reply::Error(message)) => Err(message),
            _ if saves => Err(UNSURE.to_owned()),
            _ => Err("Could not read the saved preferences. Try again.".to_owned()),
        };
        let page = page.filter(|page| page.saving == saves);
        match (page, result) {
            (Some(_), Ok(_)) if saves => {
                self.say_now(SAVED.to_owned());
                return true;
            }
            (Some(page), Ok(view)) => {
                page.known = Some(view);
                page.reads = false;
            }
            (Some(page), Err(words)) if saves => {
                page.saving = false;
                page.failed = Some(words);
                // The list can have changed on another device.
                page.reads = true;
            }
            (Some(page), Err(words)) => {
                page.reads = false;
                page.failed.get_or_insert(words);
            }
            // The dialog of this preference is closed.
            (None, Ok(_)) if saves => self.say_now(SAVED.to_owned()),
            (None, Err(words)) if saves => self.prompt_error = Some(words),
            (None, _) => {}
        }
        false
    }

    /// Another account or another host answers from now on. Nobody knows
    /// whether a preference that was on its way is saved.
    pub(super) fn interrupt_memory(&mut self) {
        let Some((_, saves)) = self.memory_sent.take() else {
            return;
        };
        let page = match self.dialog.as_mut().map(|dialog| &mut dialog.kind) {
            Some(Kind::Preference(page)) => Some(page),
            _ => None,
        };
        match page {
            Some(page) if page.saving == saves => {
                page.reads = true;
                if saves {
                    page.saving = false;
                    page.failed = Some(UNSURE.to_owned());
                }
            }
            _ if saves => self.prompt_error = Some(UNSURE.to_owned()),
            _ => {}
        }
    }

    /// Takes the answers for a dialog while Ask Geni is closed or shows another
    /// page. Once its words are saved it is over. Otherwise it is there again,
    /// with its words and the reason.
    pub(super) fn settle_dialog(&mut self, client: &mut Client) {
        let hidden = !self.open || self.lent;
        let context = self.context();
        if hidden {
            lend::open(
                self,
                |geni| &mut geni.dialog,
                |geni, dialog| {
                    let saved = match &mut dialog.kind {
                        Kind::Skill(skill) if skill.saving => {
                            // Someone pressed Save, so it still goes out.
                            geni.skill_request(client);
                            geni.skill_saved(skill)
                        }
                        Kind::Preference(page) if dialog.context == context => {
                            geni.memory_answer(client, Some(page.as_mut()))
                        }
                        _ => false,
                    };
                    !saved
                },
            );
        }
        if !self.reviews_preference() {
            self.memory_answer(client, None);
        }
    }

    /// Shows the dialog that is open, and does what someone decides there.
    pub(super) fn show_dialog(
        &mut self,
        ctx: &Context,
        client: &mut Client,
        around: &Surroundings<'_>,
    ) -> Option<Destination> {
        self.show_said(ctx);
        let mut goes = None;
        lend::open(
            self,
            |geni| &mut geni.dialog,
            |geni, dialog| match geni.draw_dialog(ctx, client, around, dialog) {
                // Another dialog can be open by now.
                Next::Stays => geni.dialog.is_none(),
                Next::Closes => {
                    ctx.request_repaint();
                    false
                }
                Next::Goes(destination) => {
                    goes = Some(destination);
                    false
                }
            },
        );
        goes
    }

    fn draw_dialog(
        &mut self,
        ctx: &Context,
        client: &mut Client,
        around: &Surroundings<'_>,
        dialog: &mut Dialog,
    ) -> Next {
        let narrow = view::narrow(ctx);
        // The skills belong to the computer, whatever account it uses.
        let skill = matches!(dialog.kind, Kind::Skill(_));
        if !skill && dialog.context != self.context() {
            let next = gone(ctx, narrow);
            // The words may have been on their way to the last account.
            if let (Next::Closes, Kind::Preference(page)) = (&next, &mut dialog.kind)
                && let Some(words) = page.failed.take()
            {
                self.prompt_error = Some(words);
            }
            return next;
        }
        match &mut dialog.kind {
            Kind::Guide { query, wrong } => {
                self.show_guide(ctx, client, around, narrow, query, *wrong)
            }
            Kind::Skill(skill) => self.show_skill(ctx, client, around, narrow, skill),
            Kind::Preference(page) => self.show_preference(ctx, client, around, narrow, page),
            Kind::Github => github(ctx, narrow),
        }
    }

    fn show_guide(
        &mut self,
        ctx: &Context,
        client: &mut Client,
        around: &Surroundings<'_>,
        narrow: bool,
        query: &mut String,
        wrong: bool,
    ) -> Next {
        self.skill_request(client);
        let listed = self.listed(client, around);
        let row = |row: &assistant::Listed| CommandRow {
            name: row.name.clone(),
            title: row.title.clone(),
        };
        let rows: Vec<_> = listed.iter().map(row).collect();
        let page = Guide {
            query,
            wrong,
            rows: &rows,
        };
        match guide(ctx, narrow, page).actions.first() {
            Some(GuideAction::Choose(at)) => {
                self.take_command(ctx, &listed[*at]);
                Next::Closes
            }
            Some(GuideAction::Close) => Next::Closes,
            None => Next::Stays,
        }
    }

    fn show_skill(
        &mut self,
        ctx: &Context,
        client: &mut Client,
        around: &Surroundings<'_>,
        narrow: bool,
        skill: &mut Skill,
    ) -> Next {
        // The names that are taken already.
        self.skill_request(client);
        if self.skill_saved(skill) {
            return Next::Closes;
        }
        let problem = match skill.saving {
            true => Some("Saving the skill…"),
            false => skill.wrong(self.skills.has(&skill.name)),
        };
        let before = (skill.name.clone(), skill.request.clone());
        // What goes to the computer stays as it is.
        let mut kept = before.clone();
        let (name, request) = match skill.saving {
            true => (&mut kept.0, &mut kept.1),
            false => (&mut skill.name, &mut skill.request),
        };
        let page = SkillForm {
            host: around.host(),
            name,
            request,
            standing: Standing {
                problem: problem.map(str::to_owned),
                failed: skill.failed.clone(),
            },
        };
        let seen = skill_form(ctx, narrow, page);
        let typed = skill.name.to_lowercase();
        skill.name = typed.trim_start_matches('/').to_owned();
        if before != (skill.name.clone(), skill.request.clone()) {
            skill.failed = None;
        }
        match seen.actions.first() {
            // The answer still has to say whether these words are saved.
            _ if skill.saving => return Next::Stays,
            Some(FormAction::Close) => return Next::Closes,
            Some(FormAction::Save) => {}
            _ => return Next::Stays,
        }
        self.skills.add(skill.draft());
        skill.saving = true;
        self.skill_request(client);
        match self.skill_saved(skill) {
            true => Next::Closes,
            false => Next::Stays,
        }
    }

    /// Whether the computer has the skill of the dialog now.
    fn skill_saved(&mut self, skill: &mut Skill) -> bool {
        if !skill.saving || self.skills.saving() {
            return false;
        }
        skill.saving = false;
        let end = self.skills.take_end();
        skill.failed = end.unwrap_or_else(|| Err(UNSURE_SKILL.into())).err();
        let saved = skill.failed.is_none();
        if saved {
            self.say_now(format!("Skill saved · /{}", skill.name));
        }
        saved
    }

    fn show_preference(
        &mut self,
        ctx: &Context,
        client: &mut Client,
        around: &Surroundings<'_>,
        narrow: bool,
        page: &mut Preference,
    ) -> Next {
        if self.follow_memory(client, page) {
            return Next::Closes;
        }
        let areas = AREAS.map(Area::label);
        let waits = page.waits();
        let standing = Standing {
            problem: waits.map(str::to_owned).or_else(|| page.wrong()),
            failed: page.failed.clone(),
        };
        let known = page.known.as_ref();
        // What goes to the computer stays as it is.
        let mut kept = page.text.clone();
        let form = PreferenceForm {
            host: around.host(),
            text: match page.saving {
                true => &mut kept,
                false => &mut page.text,
            },
            areas: &areas,
            area: page.area,
            limit: NOTE_LIMIT,
            saved: known.map(|known| (known.notes.len(), MAX_NOTES)),
            standing,
        };
        let before = form.text.clone();
        let seen = preference_form(ctx, narrow, form);
        let chosen = view::pick(seen.answer("area"), &areas, Some(page.area));
        let chosen = chosen.filter(|_| !page.saving);
        if let Some(area) = chosen {
            page.area = area;
        }
        if chosen.is_some() || page.text != before {
            page.failed = None;
        }
        match seen.actions.first() {
            // The answer still has to say whether these words are saved.
            _ if page.saving => return Next::Stays,
            Some(FormAction::Close) => return Next::Closes,
            Some(FormAction::Save) if waits.is_none() => {}
            _ => return Next::Stays,
        }
        let at = page.known.as_ref().map(|known| known.at.clone());
        let command = Command::Preference {
            at: at.unwrap_or_default(),
            id: None,
            area: AREAS[page.area],
            text: page.text.trim().to_owned(),
        };
        page.saving = true;
        page.failed = None;
        self.ask_memory(client, page, command);
        match self.follow_memory(client, page) {
            true => Next::Closes,
            false => Next::Stays,
        }
    }

    /// Shows a few words that go away by themselves.
    pub(super) fn say_now(&mut self, words: String) {
        self.said = Some((words, Instant::now()));
    }

    fn show_said(&mut self, ctx: &Context) {
        let Some((words, at)) = &self.said else {
            return;
        };
        let left = SAID.saturating_sub(at.elapsed());
        let seen = view::toast(ctx, view::narrow(ctx), words, None, ());
        if left.is_zero() || !seen.actions.is_empty() {
            self.said = None;
        }
        ctx.request_repaint_after(left);
    }
}

impl Skill {
    pub(super) fn new(request: String) -> Self {
        Self {
            request,
            ..Default::default()
        }
    }

    /// Why it can't be saved as it is.
    fn wrong(&self, taken: bool) -> Option<&'static str> {
        let name = &self.name;
        if name.is_empty() || skill_key(name) != *name || taken || built_in(name) {
            Some(
                "Use a unique name with letters, digits or hyphens. Built-in commands are reserved.",
            )
        } else if self.request.trim().is_empty() {
            Some("Enter a request for the skill.")
        } else {
            None
        }
    }

    fn draft(&self) -> SkillDraft {
        SkillDraft {
            key: self.name.clone(),
            name: named(&self.name),
            instructions: self.request.trim().to_owned(),
        }
    }
}

impl Preference {
    /// What the computer still does before someone can save it.
    fn waits(&self) -> Option<&'static str> {
        if self.saving {
            Some("Saving the preference…")
        } else {
            self.reads.then_some("Reading the saved preferences…")
        }
    }

    /// Why it can't be saved as it is.
    fn wrong(&self) -> Option<String> {
        let Some(known) = &self.known else {
            let words = "Could not read the saved preferences. Open this review again.";
            return Some(self.failed.clone().unwrap_or_else(|| words.to_owned()));
        };
        let text = self.text.trim();
        let same = |note: &togle_session::memory::Preference| {
            note.text.to_lowercase() == text.to_lowercase()
        };
        let words = if !known.enabled {
            "Enable Remember preferences in Geni settings first."
        } else if text.is_empty() || text.encode_utf16().count() > NOTE_LIMIT {
            return Some(format!("Use 1 to {NOTE_LIMIT} characters."));
        } else if known.notes.iter().any(same) {
            "This preference is already saved."
        } else if known.notes.len() >= MAX_NOTES {
            return Some(format!(
                "Forget a preference before adding another. This computer has {MAX_NOTES}."
            ));
        } else {
            return None;
        };
        Some(words.to_owned())
    }
}

/// "release-notes" is called "Release notes" in lists.
fn named(key: &str) -> String {
    let words = key.replace('-', " ");
    let mut letters = words.chars();
    let first = letters.next().map(|first| first.to_ascii_uppercase());
    first.into_iter().chain(letters).collect()
}

/// The account changed while the dialog was open.
fn gone(ctx: &Context, narrow: bool) -> Next {
    let words =
        "The computer or profile changed. Return to the original conversation to review again.";
    let page = Info {
        title: "Geni unavailable",
        words: words.to_owned(),
        more: None,
        press: None,
    };
    match info(ctx, narrow, page).actions.first() {
        Some(_) => Next::Closes,
        None => Next::Stays,
    }
}

fn github(ctx: &Context, narrow: bool) -> Next {
    let words = "GitHub review requests and failed checks need their own authorized connection. No agent reads GitHub here yet.";
    let page = Info {
        title: "GitHub checks",
        words: words.to_owned(),
        more: Some("No GitHub setup or request was started.".to_owned()),
        press: Some("Connected tools"),
    };
    match info(ctx, narrow, page).actions.first() {
        Some(InfoAction::Press) => Next::Goes(Destination::Accounts),
        Some(InfoAction::Close) => Next::Closes,
        None => Next::Stays,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use togle_session::{memory, skills::SkillResult};

    /// A context without the fonts of the window can't draw the first word of
    /// the dialog.
    #[test]
    fn a_dialog_stays_open_with_its_words_when_it_fails_to_draw() {
        use crate::{
            geni::panel::tests::alone,
            made_up_host::{Held, frame},
        };
        let host = Held::start(|_| {
            let skills = Vec::new();
            Some(Reply::GeniSkills(SkillResult::Catalog { skills }))
        });
        host.hold(false);
        let (mut client, _window) = host.client();
        let mut geni = Geni {
            open: true,
            ..Geni::default()
        };
        let mut skill = Skill::new("Summarize {input}".into());
        skill.name = "release-notes".into();
        geni.open_dialog(Kind::Skill(skill));

        let (bare, ready) = (Context::default(), Context::default());
        togle_native_terminal::theme::register_fonts(&ready);
        for (ctx, works) in [(&bare, false), (&ready, true), (&ready, true)] {
            let drawn = frame(ctx, |ctx| {
                let goes = alone(|around| geni.show_dialog(ctx, &mut client, around));
                assert!(goes.is_none());
            });
            assert_eq!(drawn, works);
            match geni.dialog.as_ref().map(|dialog| &dialog.kind) {
                Some(Kind::Skill(skill)) => {
                    assert_eq!(skill.name, "release-notes");
                    assert_eq!(skill.request, "Summarize {input}");
                }
                _ => panic!("the dialog is gone"),
            }
        }
    }

    #[test]
    fn a_skill_is_saved_once_and_holds_no_frame() {
        use crate::made_up_host::Held;
        let host = Held::start(|_| {
            let skills = Vec::new();
            Some(Reply::GeniSkills(SkillResult::Catalog { skills }))
        });
        let (mut client, _window) = host.client();
        let mut geni = Geni::default();
        let mut skill = Skill::new("Summarize {input}".into());
        skill.name = "release-notes".into();
        geni.skills.add(skill.draft());
        skill.saving = true;
        for _ in 0..20 {
            geni.skill_request(&mut client);
            assert!(!geni.skill_saved(&mut skill) && skill.saving);
        }
        host.hold(false);
        Held::until(|| {
            geni.skill_request(&mut client);
            geni.skill_saved(&mut skill).then_some(())
        });
        assert!(!skill.saving && skill.failed.is_none() && geni.said.is_some());
        assert_eq!(host.asked(), ["GeniSkills"]);
    }

    /// Ask Geni closes while the computer still saves the skill. A refused one
    /// is there again with its words and the reason, and a saved one is over.
    #[test]
    fn a_skill_whose_panel_closes_keeps_its_words_until_it_is_saved() {
        use crate::made_up_host::Held;
        for refused in [true, false] {
            let host = Held::start(move |_| {
                let skills = Vec::new();
                Some(match refused {
                    true => Reply::Error("This name is taken.".into()),
                    false => Reply::GeniSkills(SkillResult::Catalog { skills }),
                })
            });
            let (mut client, _window) = host.client();
            let mut geni = Geni {
                open: true,
                ..Geni::default()
            };
            let mut skill = Skill::new("Summarize {input}".into());
            skill.name = "release-notes".into();
            skill.saving = true;
            geni.skills.add(skill.draft());
            geni.skill_request(&mut client);
            geni.open_dialog(Kind::Skill(skill));
            geni.close();
            for _ in 0..20 {
                geni.settle_dialog(&mut client);
                assert!(geni.dialog.is_some());
            }
            host.hold(false);
            Held::until(|| {
                geni.settle_dialog(&mut client);
                (!geni.skills.saving()).then_some(())
            });
            match geni.dialog.take().map(|dialog| dialog.kind) {
                Some(Kind::Skill(skill)) if refused => {
                    assert_eq!(skill.failed.as_deref(), Some("This name is taken."));
                    assert_eq!(skill.name, "release-notes");
                    assert_eq!(skill.request, "Summarize {input}");
                    assert!(!skill.saving && geni.said.is_none());
                }
                None if !refused => assert!(geni.said.is_some()),
                _ => panic!("refused: {refused}"),
            }
            assert_eq!(host.asked(), ["GeniSkills"]);
        }
    }

    /// The preference dialog does the same.
    #[test]
    fn a_preference_whose_panel_closes_keeps_its_words_until_it_is_saved() {
        use crate::made_up_host::Held;
        let host = Held::start(|_| Some(Reply::Error("The preferences changed.".into())));
        let (mut client, _window) = host.client();
        let connection = serde_json::json!({
            "available": true, "memory": true, "model": null, "profile": "work",
            "context": "work",
        });
        let mut geni = Geni {
            connection: serde_json::from_value(connection).unwrap(),
            open: true,
            ..Geni::default()
        };
        let mut page = Preference {
            text: "Show blockers first".into(),
            area: 0,
            known: None,
            reads: false,
            saving: true,
            failed: None,
        };
        let save = Command::Preference {
            at: "1".into(),
            id: None,
            area: Area::All,
            text: page.text.clone(),
        };
        geni.ask_memory(&mut client, &mut page, save);
        geni.open_dialog(Kind::Preference(Box::new(page)));
        geni.close();
        geni.settle_dialog(&mut client);
        assert!(geni.dialog.is_some() && geni.memory_sent.is_some());
        host.hold(false);
        Held::until(|| {
            geni.settle_dialog(&mut client);
            geni.memory_sent.is_none().then_some(())
        });
        let Some(Kind::Preference(page)) = geni.dialog.take().map(|dialog| dialog.kind) else {
            panic!("the words are gone")
        };
        assert_eq!(page.failed.as_deref(), Some("The preferences changed."));
        assert_eq!(page.text, "Show blockers first");
        assert!(!page.saving);
    }

    #[test]
    fn a_preference_goes_out_once_and_a_refusal_keeps_its_words() {
        use crate::made_up_host::Held;
        let host = Held::start(|action| {
            let Action::GeniMemory { command, .. } = action else {
                panic!("another request")
            };
            Some(match command {
                Command::Open => Reply::GeniMemory(View {
                    at: "1".into(),
                    enabled: true,
                    notes: Vec::new(),
                    habits: Vec::new(),
                    reviewable: Vec::new(),
                    suggestion: None,
                }),
                _ => Reply::Error("The preferences changed.".into()),
            })
        });
        let (mut client, _window) = host.client();
        let connection = serde_json::json!({
            "available": true, "memory": true, "model": null, "profile": "work",
            "context": "work",
        });
        let mut geni = Geni {
            connection: serde_json::from_value(connection).unwrap(),
            ..Geni::default()
        };
        geni.review_preference(&mut client, "Show blockers first".into());
        assert!(geni.reviews_preference());
        let Some(Kind::Preference(mut page)) = geni.dialog.take().map(|dialog| dialog.kind) else {
            panic!("no dialog")
        };
        assert_eq!(page.waits(), Some("Reading the saved preferences…"));
        host.hold(false);
        Held::until(|| {
            assert!(!geni.follow_memory(&mut client, &mut page));
            page.known.is_some().then_some(())
        });
        assert!(page.waits().is_none() && page.wrong().is_none());

        host.hold(true);
        page.saving = true;
        let save = |text: &str| Command::Preference {
            at: "1".into(),
            id: None,
            area: Area::All,
            text: text.into(),
        };
        geni.ask_memory(&mut client, &mut page, save("Show blockers first"));
        for _ in 0..10 {
            assert!(!geni.follow_memory(&mut client, &mut page) && page.saving);
        }
        host.hold(false);
        Held::until(|| {
            assert!(!geni.follow_memory(&mut client, &mut page));
            page.waits().is_none().then_some(())
        });
        assert_eq!(page.failed.as_deref(), Some("The preferences changed."));
        assert_eq!(page.text, "Show blockers first");
        // It reads the list again, because another device can have changed it.
        assert_eq!(host.asked(), ["GeniMemory"; 3]);

        // Someone closed the dialog before the answer came.
        page.saving = true;
        geni.ask_memory(&mut client, &mut page, save("Another one"));
        drop(page);
        Held::until(|| {
            geni.memory_answer(&client, None);
            geni.memory_sent.is_none().then_some(())
        });
        assert_eq!(
            geni.prompt_error.as_deref(),
            Some("The preferences changed.")
        );
    }

    #[test]
    fn a_skill_needs_a_free_name_and_a_request() {
        let mut skill = Skill::new("Summarize {input}".into());
        for name in ["", "tasks", "clear", "two words", "Größe"] {
            skill.name = name.into();
            assert!(skill.wrong(false).unwrap().starts_with("Use a unique name"));
        }
        skill.name = "release-notes".into();
        assert!(skill.wrong(true).is_some(), "another skill has it");
        assert_eq!(skill.wrong(false), None);
        assert_eq!(skill.draft().name, "Release notes");
        skill.request = "  ".into();
        assert_eq!(skill.wrong(false), Some("Enter a request for the skill."));
    }

    #[test]
    fn a_preference_is_short_new_and_fits() {
        let note = |text: String| memory::Preference {
            id: text.clone(),
            area: Area::All,
            text,
        };
        let known = |enabled, notes: Vec<String>| View {
            at: "1".into(),
            enabled,
            notes: notes.into_iter().map(note).collect(),
            habits: Vec::new(),
            reviewable: Vec::new(),
            suggestion: None,
        };
        let mut page = Preference {
            text: "Show blockers first".into(),
            area: 0,
            known: None,
            reads: false,
            saving: false,
            failed: Some("The computer is away.".into()),
        };
        assert_eq!(page.wrong().unwrap(), "The computer is away.");
        page.known = Some(known(false, Vec::new()));
        assert!(page.wrong().unwrap().starts_with("Enable Remember"));
        page.known = Some(known(true, vec!["show BLOCKERS first".into()]));
        assert_eq!(page.wrong().unwrap(), "This preference is already saved.");
        page.known = Some(known(true, vec!["Other".into()]));
        assert_eq!(page.wrong(), None);
        page.text = "x".repeat(NOTE_LIMIT + 1);
        assert!(page.wrong().unwrap().starts_with("Use 1 to"));
        page.text = "New".into();
        let many = (0..MAX_NOTES).map(|at| at.to_string()).collect();
        page.known = Some(known(true, many));
        assert!(page.wrong().unwrap().starts_with("Forget a preference"));
    }
}
