//! The Voice section of Settings: the microphone and the language, where
//! speech is heard, and the words that Togle should know.
use super::{
    Density,
    page::{ButtonStyle, Face, Field, SmallStyle, Toggle, Words, actions, button, small_button},
};
use crate::theme::palette;
use egui::{
    Align, ComboBox, Id, Key, Layout, Modifiers, RichText, Stroke, TextWrapMode, Ui, UiBuilder,
    vec2,
};
use togle_session::voice::{
    LANGUAGES, Microphone, Press, SpeechPlace, SpeechState, VocabularyEdit, VoiceCommand,
    VoiceSettings, VoiceState,
};

/// The longest word, phrase and saved text, as the host takes them.
const WORD: usize = 80;
const TEXT: usize = 4_000;

pub struct VoicePage<'a> {
    pub state: &'a VoiceState,
    pub microphones: &'a [Microphone],
    /// Goes up with every answer to a change.
    pub answers: u64,
    /// Why the newest change was not taken.
    pub problem: Option<&'a str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Word,
    Snippet,
}

#[derive(Clone, Debug)]
struct Draft {
    kind: Kind,
    id: Option<u64>,
    phrase: String,
    value: String,
}

/// What someone has written on the page and not saved yet.
#[derive(Default)]
pub struct VoiceForm {
    open: bool,
    draft: Option<Draft>,
    /// The answer that a change waits for, and what to say when it is taken.
    waits: Option<(u64, &'static str)>,
    note: &'static str,
}

impl VoiceForm {
    /// Leaving the page would lose something.
    pub fn unfinished(&self) -> bool {
        self.draft
            .as_ref()
            .is_some_and(|draft| !draft.phrase.trim().is_empty() || !draft.value.trim().is_empty())
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        density: Density,
        page: &VoicePage<'_>,
    ) -> Option<VoiceCommand> {
        if let Some((answer, note)) = self.waits
            && page.answers >= answer
        {
            self.waits = None;
            if page.problem.is_none() {
                self.note = note;
                self.draft = None;
            }
        }
        let mut settings = page.state.settings.clone();
        microphone(ui, density, page.microphones, &mut settings);
        choice(
            ui,
            density,
            "Language",
            &languages(),
            &mut settings.language,
        );
        let mut command = self.words(ui, density, page);
        place(ui, density, page.state, &mut settings);
        let how = [
            (Press::Hold, "While I hold the key"),
            (Press::Once, "From one press to the next"),
        ];
        choice(ui, density, "Togle listens", &how, &mut settings.press);
        let cleaner = match &page.state.editor {
            Some(name) => format!("{name} gets the words, not the sound."),
            None => "Connect an AI model for Geni first. Until then Togle types what it hears."
                .to_owned(),
        };
        for (title, detail, on) in [
            (
                "Clean up what I say",
                cleaner.as_str(),
                &mut settings.clean_up,
            ),
            (
                "Keep the voice bar on screen",
                "Turned off, it shows only while you dictate.",
                &mut settings.show_bar,
            ),
        ] {
            let toggle = Toggle {
                title,
                detail,
                on: *on,
            };
            if switch(ui, density, toggle) {
                *on ^= true;
            }
        }
        if settings.keep_history {
            // An earlier version could turn this on. Nothing here does.
            let toggle = Toggle {
                title: "Keep recent dictations",
                detail: "The last 50, for seven days, encrypted on this computer. Turned off, no new ones are kept.",
                on: true,
            };
            settings.keep_history = !switch(ui, density, toggle);
        }
        if let Some(problem) = page.problem {
            Words::Problem.show(ui, density, problem);
        }
        if settings != page.state.settings {
            command = Some(VoiceCommand::Save(settings));
        }
        command
    }

    fn words(
        &mut self,
        ui: &mut Ui,
        density: Density,
        page: &VoicePage<'_>,
    ) -> Option<VoiceCommand> {
        let known = &page.state.vocabulary;
        let count = known.words.len() + known.snippets.len();
        let count = match count {
            0 => "None".to_owned(),
            1 => "1 entry".to_owned(),
            count => format!("{count} entries"),
        };
        let pressed = setting(ui, density, "Names and terms", "", |ui| {
            let face = Face::small(ui, density, &count, SmallStyle::Plain);
            let face = face.named(format!("Names and terms, {count}"));
            face.show(ui, true)
                .on_hover_text(
                    "Names and terms spelled your way, and phrases that type a longer text",
                )
                .clicked()
        });
        if pressed {
            self.open ^= true;
            self.note = "";
        }
        if !self.open {
            return None;
        }
        let free = self.draft.is_none() && self.waits.is_none();
        let mut edit = None;
        let mut draft = None;
        if head(ui, density, "Words", "Add word", free) {
            draft = Some((Kind::Word, None, "", ""));
        }
        Words::Note.show(
            ui,
            density,
            "Names and terms to spell correctly. Add “heard as” to fix a recurring mistake.",
        );
        for word in &known.words {
            let heard = match word.heard_as.as_str() {
                "" => String::new(),
                heard => format!("Heard as: {heard}"),
            };
            match entry(ui, density, ["word", &word.word, &heard], free) {
                Some(true) => {
                    draft = Some((Kind::Word, Some(word.id), &word.word, &word.heard_as));
                }
                Some(false) => edit = Some(VocabularyEdit::Remove { id: word.id }),
                None => {}
            }
        }
        if known.words.is_empty() {
            Words::Note.show(ui, density, "No words saved yet.");
        }
        if head(ui, density, "Snippets", "Add snippet", free) {
            draft = Some((Kind::Snippet, None, "", ""));
        }
        Words::Note.show(
            ui,
            density,
            "Say a distinctive phrase, such as “my work email”, to insert your saved text exactly.",
        );
        for snippet in &known.snippets {
            match entry(
                ui,
                density,
                ["snippet", &snippet.phrase, &snippet.text],
                free,
            ) {
                Some(true) => {
                    let (phrase, text) = (snippet.phrase.as_str(), snippet.text.as_str());
                    draft = Some((Kind::Snippet, Some(snippet.id), phrase, text));
                }
                Some(false) => edit = Some(VocabularyEdit::Remove { id: snippet.id }),
                None => {}
            }
        }
        if known.snippets.is_empty() {
            Words::Note.show(ui, density, "No snippets saved yet.");
        }
        if let Some((kind, id, phrase, value)) = draft {
            self.draft = Some(Draft {
                kind,
                id,
                phrase: phrase.into(),
                value: value.into(),
            });
            self.note = "";
        }
        if self.draft.is_some() {
            edit = self.form(ui, density).or(edit);
        } else if !self.note.is_empty() {
            Words::Note.show(ui, density, self.note);
        }
        let done = ui
            .scope(|ui| small_button(ui, density, "Done", SmallStyle::Quiet, free))
            .inner;
        if done.clicked() {
            self.open = false;
        }
        let edit = edit?;
        self.waits = Some((
            page.answers + 1,
            match edit {
                VocabularyEdit::Remove { .. } => "Removed.",
                _ => "Saved. Applies to your next dictation.",
            },
        ));
        Some(VoiceCommand::Edit(edit))
    }

    fn form(&mut self, ui: &mut Ui, density: Density) -> Option<VocabularyEdit> {
        let busy = self.waits.is_some();
        let draft = self.draft.as_mut()?;
        let title = match (draft.kind, draft.id) {
            (Kind::Word, None) => "Add a word",
            (Kind::Word, Some(_)) => "Change a word",
            (Kind::Snippet, None) => "Add a snippet",
            (Kind::Snippet, Some(_)) => "Change a snippet",
        };
        ui.add_space(6.);
        Words::Title.show(ui, density, title);
        let (first, second) = match draft.kind {
            Kind::Word => (
                Field::line("Spelling", "Togle", WORD),
                Field::line("Heard as", "toggle (optional)", WORD),
            ),
            Kind::Snippet => (
                Field::line("Phrase", "my work email", WORD),
                Field::text(
                    "Types this text",
                    "Your email, signature, or a reply you often use",
                    TEXT,
                    4,
                ),
            ),
        };
        let mut enter = false;
        ui.add_enabled_ui(!busy, |ui| {
            let phrase = first.show(ui, density, &mut draft.phrase);
            // The first field takes the cursor once, when the form opens.
            let opened = Id::new("vocabulary-form");
            let known = ui.data(|data| data.get_temp::<Option<u64>>(opened));
            let this = Some(draft.id.unwrap_or(0) << 1 | u64::from(draft.kind == Kind::Word));
            if known != Some(this) {
                ui.data_mut(|data| data.insert_temp(opened, this));
                phrase.request_focus();
                phrase.scroll_to_me(None);
            }
            let value = second.show(ui, density, &mut draft.value);
            let entered = ui.input(|input| input.key_pressed(Key::Enter));
            let one_line = draft.kind == Kind::Word && value.lost_focus();
            enter = entered && (phrase.lost_focus() || one_line);
        });
        let ready = !draft.phrase.trim().is_empty()
            && (draft.kind == Kind::Word || !draft.value.trim().is_empty());
        let label = if busy { "Saving…" } else { "Save" };
        let (save, cancel) = actions(ui, density, |ui| {
            let save = button(ui, density, label, ButtonStyle::Primary, ready && !busy);
            let cancel = button(ui, density, "Cancel", ButtonStyle::Link, !busy);
            (save.clicked(), cancel.clicked())
        });
        let leaves = !busy && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape));
        let edit = (save || enter && ready && !busy).then(|| {
            let (id, phrase) = (draft.id, draft.phrase.trim().to_owned());
            match draft.kind {
                Kind::Word => VocabularyEdit::Word {
                    id,
                    word: phrase,
                    heard_as: draft.value.trim().to_owned(),
                },
                Kind::Snippet => VocabularyEdit::Snippet {
                    id,
                    phrase,
                    text: draft.value.clone(),
                },
            }
        });
        if cancel || leaves {
            self.draft = None;
        }
        if self.draft.is_none() || edit.is_some() {
            ui.data_mut(|data| data.remove::<Option<u64>>(Id::new("vocabulary-form")));
        }
        edit
    }
}

/// A name with what is chosen on the right.
fn setting<R>(
    ui: &mut Ui,
    density: Density,
    name: &str,
    note: &str,
    add: impl FnOnce(&mut Ui) -> R,
) -> R {
    ui.add_space(3.);
    let width = ui.available_width();
    let shown = ui.horizontal(|ui| {
        ui.set_min_height(28.);
        let left = vec2((width * 0.42).floor(), 28.);
        ui.allocate_ui_with_layout(left, Layout::left_to_right(Align::Center), |ui| {
            ui.set_min_width(left.x);
            Words::Body.show(ui, density, name);
        });
        ui.with_layout(Layout::right_to_left(Align::Center), add)
            .inner
    });
    if !note.is_empty() {
        Words::Note.show(ui, density, note);
    }
    shown.inner
}

fn choice<T: Clone + PartialEq>(
    ui: &mut Ui,
    density: Density,
    name: &str,
    choices: &[(T, &str)],
    value: &mut T,
) {
    setting(ui, density, name, "", |ui| {
        let colors = palette(ui.visuals());
        let line = Stroke::new(1_f32, colors.line);
        let widgets = &mut ui.visuals_mut().widgets;
        for state in [&mut widgets.inactive, &mut widgets.hovered] {
            state.weak_bg_fill = colors.surface;
            state.bg_stroke = line;
            state.corner_radius = 8.into();
            state.expansion = 0.;
        }
        let words = |text: &str| RichText::new(text).size(12.5).color(colors.ink);
        let chosen = choices.iter().find(|(choice, _)| choice == value);
        let chosen = chosen.map_or("", |(_, name)| name);
        let width = ui.available_width().min(240.).floor();
        let list = ComboBox::from_id_salt(name)
            .width(width)
            .truncate()
            .selected_text(words(chosen))
            .show_ui(ui, |ui| {
                ui.set_max_width(width.max(160.));
                ui.style_mut().wrap_mode = Some(TextWrapMode::Truncate);
                for (choice, text) in choices {
                    if ui.selectable_label(choice == value, words(text)).clicked() {
                        *value = choice.clone();
                    }
                }
            });
        // A screen reader says the setting with its value.
        list.response.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::WidgetType::ComboBox,
                true,
                format!("{name}: {chosen}"),
            )
        });
    });
}

fn microphone(
    ui: &mut Ui,
    density: Density,
    microphones: &[Microphone],
    settings: &mut VoiceSettings,
) {
    let mut choices = vec![(String::new(), "System default")];
    let known = microphones
        .iter()
        .any(|microphone| microphone.id == settings.microphone);
    if !settings.microphone.is_empty() && !known {
        choices.push((settings.microphone.clone(), "Saved microphone (not listed)"));
    }
    let names: Vec<_> = microphones
        .iter()
        .enumerate()
        .map(|(at, microphone)| match microphone.name.as_str() {
            "" => format!("Microphone {}", at + 1),
            name => name.to_owned(),
        })
        .collect();
    let listed = microphones.iter().zip(&names);
    choices.extend(listed.map(|(microphone, name)| (microphone.id.clone(), name.as_str())));
    choice(
        ui,
        density,
        "Microphone",
        &choices,
        &mut settings.microphone,
    );
}

fn languages() -> Vec<(String, &'static str)> {
    let names = LANGUAGES.iter().map(|(code, name)| {
        let name = if *code == "auto" { "Detected" } else { name };
        ((*code).to_owned(), name)
    });
    names.collect()
}

/// Where the sound goes. The page always says so.
fn place(ui: &mut Ui, density: Density, state: &VoiceState, settings: &mut VoiceSettings) {
    let online = state.online.as_deref();
    let service = online.unwrap_or("the online service");
    if online.is_some() || settings.place == SpeechPlace::Online {
        let by = format!("By {service}");
        let choices = [
            (SpeechPlace::Computer, "On this computer"),
            (SpeechPlace::Online, by.as_str()),
        ];
        choice(
            ui,
            density,
            "Speech is heard",
            &choices,
            &mut settings.place,
        );
    }
    if state.settings.place == SpeechPlace::Online {
        let note = match online {
            Some(name) => format!("Togle sends the sound of your dictations to {name}."),
            None => "No online service is connected. Dictation can't hear anything.".into(),
        };
        Words::Note.show(ui, density, note);
        return;
    }
    let ready = "The sound of your dictations stays on this computer.";
    match &state.speech {
        SpeechState::Missing { what, bytes } => {
            let (what, size) = (what.join(" and "), size(*bytes));
            Words::Note.show(
                ui,
                density,
                format!(
                    "Speech is heard on this computer, so dictation needs {what} ({size}) here first. Install it in the Togle app under Settings, Voice."
                ),
            );
        }
        SpeechState::Failed(reason) => {
            Words::Problem.show(ui, density, reason);
        }
        SpeechState::Loading => {
            Words::Note.show(ui, density, format!("{ready} Loading speech recognition…"));
        }
        SpeechState::Asleep => {
            Words::Note.show(ui, density, ready);
        }
        SpeechState::Ready { with } => {
            Words::Note.show(ui, density, format!("{ready} {with}"));
        }
    }
}

/// A switch has room around its words. Here they line up with the rows above.
fn switch(ui: &mut Ui, density: Density, toggle: Toggle<'_>) -> bool {
    let room = match density {
        Density::Desktop => vec2(8., 0.),
        Density::Touch => vec2(0., 0.),
    };
    let place = ui.available_rect_before_wrap().expand2(room);
    let mut wide = ui.new_child(UiBuilder::new().max_rect(place));
    let pressed = toggle.show(&mut wide, density, true);
    ui.advance_cursor_after_rect(wide.min_rect().shrink2(room));
    pressed
}

/// "574 MB", "1.9 GB".
fn size(bytes: u64) -> String {
    let bytes = bytes as f64;
    if bytes >= 1e9 {
        format!("{:.1} GB", bytes / 1e9)
    } else {
        format!("{} MB", (bytes / 1e6).round())
    }
}

/// The name of a list, with the button that adds to it.
fn head(ui: &mut Ui, density: Density, name: &str, add: &str, enabled: bool) -> bool {
    ui.add_space(6.);
    ui.horizontal(|ui| {
        Words::Title.show(ui, density, name);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            small_button(ui, density, add, SmallStyle::Plain, enabled).clicked()
        })
        .inner
    })
    .inner
}

/// One entry of a list. True to change it, false to remove it.
fn entry(
    ui: &mut Ui,
    density: Density,
    [kind, name, detail]: [&str; 3],
    enabled: bool,
) -> Option<bool> {
    let shown = ui.horizontal(|ui| {
        let words = (ui.available_width() - 132.).max(60.);
        // One line stands beside the middle of the buttons.
        let (high, layout) = if detail.is_empty() {
            (26., Layout::left_to_right(Align::Center))
        } else {
            (34., Layout::top_down(Align::Min))
        };
        ui.allocate_ui_with_layout(vec2(words, high), layout, |ui| {
            ui.set_min_width(words);
            ui.spacing_mut().item_spacing.y = 1.;
            let colors = palette(ui.visuals());
            let name = RichText::new(name).strong().size(13.).color(colors.ink);
            ui.add(egui::Label::new(name).truncate());
            if !detail.is_empty() {
                let first = detail.lines().next().unwrap_or_default();
                let detail = RichText::new(first).size(11.5).color(colors.muted);
                ui.add(egui::Label::new(detail).truncate());
            }
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let mut pressed = None;
            for (label, does) in [("Remove", false), ("Edit", true)] {
                let face = Face::small(ui, density, label, SmallStyle::Quiet);
                let face = face.named(format!("{label} {kind} {name}"));
                if face.show(ui, enabled).clicked() {
                    pressed = Some(does);
                }
            }
            pressed
        })
        .inner
    });
    shown.inner
}

#[cfg(all(test, feature = "terminal-accessibility"))]
mod tests {
    use super::*;
    use crate::ui::stage::Stage;
    use std::cell::RefCell;
    use togle_session::voice::{Vocabulary, Word};

    fn state() -> VoiceState {
        VoiceState {
            settings: VoiceSettings::default(),
            vocabulary: Vocabulary {
                words: vec![Word {
                    id: 7,
                    word: "Togle".into(),
                    heard_as: "toggle".into(),
                }],
                snippets: Vec::new(),
            },
            speech: SpeechState::Asleep,
            online: None,
            editor: None,
        }
    }

    fn page(state: &VoiceState) -> VoicePage<'_> {
        VoicePage {
            state,
            microphones: &[],
            answers: 0,
            problem: None,
        }
    }

    #[test]
    fn it_says_where_the_sound_goes() {
        let stage = Stage::new(440.);
        let mut state = state();
        let shows = |state: &VoiceState, text: &str| {
            let form = RefCell::new(VoiceForm::default());
            let shown = stage.show(|ui| {
                form.borrow_mut().show(ui, Density::Desktop, &page(state));
            });
            shown.says(text)
        };
        assert!(shows(&state, "stays on this computer."));
        // Nothing offers to send the sound away while no service is there.
        assert!(!shows(&state, "Speech is heard:"));
        state.online = Some("OpenAI".into());
        assert!(shows(&state, "Speech is heard: On this computer"));
        state.settings.place = SpeechPlace::Online;
        assert!(shows(
            &state,
            "Togle sends the sound of your dictations to OpenAI."
        ));
        state.online = None;
        assert!(shows(&state, "Dictation can't hear anything."));
        state.settings.place = SpeechPlace::Computer;
        state.speech = SpeechState::Missing {
            what: vec!["the speech engine".into(), "Parakeet".into()],
            bytes: 1_353_670_523,
        };
        assert!(shows(
            &state,
            "needs the speech engine and Parakeet (1.4 GB) here first."
        ));
    }

    #[test]
    fn a_switch_saves_at_once() {
        let stage = Stage::new(440.);
        let state = state();
        let form = RefCell::new(VoiceForm::default());
        let show = |ui: &mut Ui| form.borrow_mut().show(ui, Density::Desktop, &page(&state));
        let command = stage.press("Keep the voice bar on screen", show);
        let mut wanted = state.settings.clone();
        wanted.show_bar ^= true;
        assert_eq!(command, Some(VoiceCommand::Save(wanted)));
    }

    #[test]
    fn a_word_is_changed_and_stays_until_the_host_took_it() {
        let stage = Stage::new(440.);
        let state = state();
        let form = RefCell::new(VoiceForm::default());
        let answer = RefCell::new((0, None));
        let show = |ui: &mut Ui| {
            let (answers, problem) = *answer.borrow();
            let page = VoicePage {
                answers,
                problem,
                ..page(&state)
            };
            form.borrow_mut().show(ui, Density::Desktop, &page)
        };
        stage.press("Names and terms, 1 entry", show);
        stage.press("Edit word Togle", show);
        assert!(form.borrow().unfinished());
        if let Some(draft) = &mut form.borrow_mut().draft {
            draft.phrase = " Togle Chat ".into();
        }
        let saved = VoiceCommand::Edit(VocabularyEdit::Word {
            id: Some(7),
            word: "Togle Chat".into(),
            heard_as: "toggle".into(),
        });
        assert_eq!(stage.press("Save", show), Some(saved));
        // A refusal keeps what was written.
        *answer.borrow_mut() = (1, Some("That is too long."));
        let refused = stage.show(show);
        assert!(refused.says("That is too long."));
        assert!(form.borrow().unfinished());
        assert!(stage.press("Save", show).is_some());
        *answer.borrow_mut() = (2, None);
        let taken = stage.show(show);
        assert!(!form.borrow().unfinished());
        assert!(taken.says("Saved. Applies to your next dictation."));
        assert_eq!(
            stage.press("Remove word Togle", show),
            Some(VoiceCommand::Edit(VocabularyEdit::Remove { id: 7 }))
        );
    }
}
