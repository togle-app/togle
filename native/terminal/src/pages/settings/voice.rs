//! Voice & meetings: the microphone and the language, where speech is heard,
//! and the words that Togle should know.
use super::{Block, Button, Field, Line, More, Page, Row};
use crate::{ui::Symbol, view::Look};
use togle_session::{
    InstallProgress,
    voice::{
        LANGUAGES, Microphone, Press as Keys, Receipt, SpeechPlace, SpeechState, Vocabulary,
        VocabularyEdit, VoiceCommand, VoiceSettings, VoiceState, prepare,
    },
};

/// The longest word, phrase and saved text, as the host takes them.
const WORD: usize = 80;
const TEXT: usize = 4_000;
/// How many of each the host keeps.
const WORDS: usize = 100;
const SNIPPETS: usize = 50;
/// How much of a dictation or a saved text shows in its row.
const SEEN: usize = 220;

pub struct VoiceView<'a> {
    pub state: &'a VoiceState,
    pub microphones: &'a [Microphone],
    /// The dictations that the host kept, the newest first.
    pub history: &'a [Receipt],
    /// Goes up with every answer to a change.
    pub answers: u64,
    /// Why the newest change was not taken.
    pub problem: Option<&'a str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Word,
    Snippet,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Press {
    Save(Box<VoiceSettings>),
    /// Gets speech recognition, or stops getting it.
    Install(bool),
    /// Saves what stands in the fields.
    Write(Kind),
    /// Puts a saved entry into the fields.
    Edit(Kind, u64),
    /// Leaves a saved entry as it is.
    Leave(Kind),
    Remove(u64),
    /// Shows what the saved words do to the sample text.
    Try,
    /// Empties the sample text and its result.
    Clear,
    /// A dictation goes to the clipboard.
    Copy(String),
    /// Every kept dictation goes away.
    Forget,
}

/// The fields for one word or one snippet.
#[derive(Clone, Debug, Default)]
struct Draft {
    id: Option<u64>,
    phrase: String,
    value: String,
}

impl Draft {
    fn is_empty(&self) -> bool {
        self.phrase.trim().is_empty() && self.value.trim().is_empty()
    }

    fn edit(&self, kind: Kind) -> VocabularyEdit {
        let (id, phrase) = (self.id, self.phrase.trim().to_owned());
        match kind {
            Kind::Word => VocabularyEdit::Word {
                id,
                word: phrase,
                heard_as: self.value.trim().to_owned(),
            },
            Kind::Snippet => VocabularyEdit::Snippet {
                id,
                phrase,
                text: self.value.clone(),
            },
        }
    }

    /// Whether the host would take it, or why not. Fields that someone still
    /// fills in have no reason yet.
    fn check(&self, kind: Kind, known: &Vocabulary) -> (bool, Option<String>) {
        let full = match kind {
            Kind::Word => known.words.len() >= WORDS,
            Kind::Snippet => known.snippets.len() >= SNIPPETS,
        };
        if self.phrase.trim().is_empty() {
            let room = "Remove or edit an entry to make room.";
            return (false, full.then(|| room.to_owned()));
        }
        if kind == Kind::Snippet && self.value.trim().is_empty() {
            return (false, None);
        }
        let refused = known.edited(self.edit(kind)).err();
        (refused.is_none(), refused)
    }
}

/// A change on its way to the host.
struct Wait {
    /// The first answer that can belong to it. A question that was on its way
    /// before it is answered first, so the one after that decides.
    answer: u64,
    /// The words and snippets with the change.
    wanted: Vocabulary,
    /// The fields that it empties.
    kind: Option<Kind>,
}

/// What someone has written on the page and not saved yet.
#[derive(Default)]
pub struct VoiceForm {
    word: Draft,
    snippet: Draft,
    sample: String,
    /// What the saved words made of the sample text.
    result: Option<String>,
    waits: Option<Wait>,
    /// Settings that show already while the host saves them, and the answer
    /// that comes with them.
    saving: Option<(VoiceSettings, u64)>,
}

impl VoiceForm {
    /// Leaving the page would lose something.
    pub fn unfinished(&self) -> bool {
        !self.word.is_empty() || !self.snippet.is_empty()
    }

    /// The page opens. What it waited for came long ago, or never comes.
    pub fn open(&mut self) {
        self.waits = None;
        self.saving = None;
    }

    fn draft(&mut self, kind: Kind) -> &mut Draft {
        match kind {
            Kind::Word => &mut self.word,
            Kind::Snippet => &mut self.snippet,
        }
    }

    /// Looks whether the host has taken the changes, or refused them.
    fn follow(&mut self, view: &VoiceView<'_>) {
        let refused = |answer| view.problem.is_some() && view.answers >= answer;
        if let Some(wait) = &self.waits {
            let taken = view.state.vocabulary == wait.wanted || view.answers > wait.answer;
            if refused(wait.answer) {
                self.waits = None;
            } else if taken {
                let kind = wait.kind;
                self.waits = None;
                if let Some(kind) = kind {
                    *self.draft(kind) = Draft::default();
                }
            }
        }
        self.saving.take_if(|(settings, answer)| {
            refused(*answer) || view.state.settings == *settings || view.answers > *answer
        });
    }

    pub fn page(&mut self, view: &VoiceView<'_>) -> Page<'_, Press> {
        self.follow(view);
        let waits = self.waits.is_some();
        let mut state = view.state.clone();
        if let Some((settings, _)) = &self.saving {
            state.settings = settings.clone();
        }
        let (settings, known) = (&state.settings, &state.vocabulary);
        let block = Block::new("Voice & dictation")
            .line(microphone(view.microphones, settings))
            .line(studio(settings))
            .line(language(settings))
            .lines(place(&state))
            .line(cleanup(&state))
            .line(history(settings))
            .line(listens(settings))
            .line(bar(settings))
            .lines(
                view.problem
                    .map(|problem| Line::Problem(problem.to_owned())),
            )
            .line(words(&mut self.word, known, waits))
            .line(snippets(&mut self.snippet, known, waits))
            .line(sample(&mut self.sample, self.result.as_deref()))
            .lines(recent(view.history))
            .line(models(&state));
        vec![block.into()]
    }

    /// What the host should do about a press. `Copy` is for the window.
    pub fn take(&mut self, press: Press, view: &VoiceView<'_>) -> Option<VoiceCommand> {
        let known = &view.state.vocabulary;
        let edit = match press {
            Press::Save(settings) => {
                self.saving = Some(((*settings).clone(), view.answers + 1));
                return Some(VoiceCommand::Save(*settings));
            }
            Press::Try => {
                let ready = prepare(&self.sample, known, 0);
                self.result = Some(ready.restore(&ready.text));
                return None;
            }
            Press::Clear => {
                (self.sample, self.result) = Default::default();
                return None;
            }
            Press::Install(get) => return Some(VoiceCommand::Install(get)),
            Press::Forget => return Some(VoiceCommand::Forget { id: None }),
            Press::Copy(_) => return None,
            Press::Leave(kind) => {
                *self.draft(kind) = Draft::default();
                return None;
            }
            Press::Edit(Kind::Word, id) => {
                let word = known.words.iter().find(|word| word.id == id)?;
                self.word = Draft {
                    id: Some(id),
                    phrase: word.word.clone(),
                    value: word.heard_as.clone(),
                };
                return None;
            }
            Press::Edit(Kind::Snippet, id) => {
                let mut saved = known.snippets.iter();
                let snippet = saved.find(|snippet| snippet.id == id)?;
                self.snippet = Draft {
                    id: Some(id),
                    phrase: snippet.phrase.clone(),
                    value: snippet.text.clone(),
                };
                return None;
            }
            // One change at a time, so its answer belongs to it.
            _ if self.waits.is_some() => return None,
            Press::Remove(id) => (VocabularyEdit::Remove { id }, None),
            Press::Write(kind) => (self.draft(kind).edit(kind), Some(kind)),
        };
        let (edit, kind) = edit;
        self.waits = Some(Wait {
            answer: view.answers + 1,
            wanted: known.edited(edit.clone()).ok()?,
            kind,
        });
        Some(VoiceCommand::Edit(edit))
    }
}

fn save(settings: &VoiceSettings, change: impl FnOnce(&mut VoiceSettings)) -> Press {
    let mut settings = settings.clone();
    change(&mut settings);
    Press::Save(Box::new(settings))
}

fn microphone(found: &[Microphone], settings: &VoiceSettings) -> Row<'static, Press> {
    let mut choices = vec![(String::new(), "System default".to_owned())];
    let listed = found.iter().any(|one| one.id == settings.microphone);
    if !settings.microphone.is_empty() && !listed {
        let words = "Saved microphone (not listed)";
        choices.push((settings.microphone.clone(), words.to_owned()));
    }
    choices.extend(found.iter().enumerate().map(|(at, one)| {
        let name = match one.name.as_str() {
            "" => format!("Microphone {}", at + 1),
            name => name.to_owned(),
        };
        (one.id.clone(), name)
    }));
    let chosen = choices
        .iter()
        .position(|(id, _)| *id == settings.microphone);
    let options = choices.into_iter().map(|(id, name)| {
        let press = save(settings, |settings| settings.microphone = id);
        (name, press)
    });
    Row::new("Microphone").pick(chosen, options.collect())
}

fn studio(settings: &VoiceSettings) -> Row<'static, Press> {
    let on = settings.studio_for_meetings;
    let press = save(settings, |settings| settings.studio_for_meetings = !on);
    Row::new("Use Togle Studio for meetings")
        .note("Open Togle Microphone for recordings and live captions. Requires Togle Studio on this computer.")
        .switch(on, Some(press))
}

fn language(settings: &VoiceSettings) -> Row<'static, Press> {
    let chosen = LANGUAGES
        .iter()
        .position(|(code, _)| *code == settings.language);
    let options = LANGUAGES.iter().map(|(code, name)| {
        let name = if *code == "auto" {
            "Detect automatically"
        } else {
            name
        };
        let press = save(settings, |settings| settings.language = (*code).to_owned());
        (name.to_owned(), press)
    });
    Row::new("Language").pick(chosen, options.collect())
}

/// Where the sound goes. The page always says so.
fn place(state: &VoiceState) -> Vec<Line<'static, Press>> {
    let settings = &state.settings;
    let online = state.online.as_deref();
    let away = settings.place == SpeechPlace::Online;
    let row = if online.is_some() || away {
        let service = online.unwrap_or("the online service");
        let options = [
            (SpeechPlace::Computer, "On this computer".to_owned()),
            (SpeechPlace::Online, format!("By {service}")),
        ];
        let options = options.map(|(place, words)| {
            let press = save(settings, |settings| settings.place = place);
            (words, press)
        });
        Row::new("Speech is heard").pick(Some(usize::from(away)), options.into())
    } else {
        Row::new("Speech is heard on this computer")
    };
    if away {
        let row = match online {
            Some(name) => row.note(format!(
                "Togle sends the sound of your dictations to {name}."
            )),
            None => row.trouble("No online service is connected. Dictation can’t hear anything."),
        };
        return vec![row.into()];
    }
    let stays =
        "Audio stays local by default. Live meeting AI never enables online dictation here.";
    let SpeechState::Missing { what, bytes } = &state.speech else {
        let row = match &state.speech {
            SpeechState::Failed(reason) => row.trouble(reason.clone()),
            SpeechState::Loading => row.note(format!("{stays} Loading speech recognition…")),
            _ => row.note(stays),
        };
        return vec![row.into()];
    };
    let (what, size) = (what.join(" and "), size(*bytes));
    let needs = format!("Dictation needs {what} ({size}) on this computer first.");
    // An earlier host can't get it.
    let Some(setup) = &state.setup else {
        return vec![row.trouble(needs).into()];
    };
    if let Some(progress) = setup.download {
        let stop = Button::new(Look::Text, "Stop", Press::Install(false));
        let row = Row::new(downloading(progress).0);
        return vec![row.button(stop.label("Stop the download")).into()];
    }
    let words = match &setup.problem {
        Some(_) => "Try again".to_owned(),
        None => format!("Download {size}"),
    };
    let get = Button::new(Look::Soft, words, Press::Install(true));
    let problem = setup.problem.clone().map(Line::Problem);
    let row = row.note(needs);
    // A list to choose from and a button don't fit into one row.
    let mut lines: Vec<Line<'static, Press>> = match online {
        Some(_) => vec![
            row.into(),
            Row::new("Speech recognition on this computer")
                .button(get)
                .into(),
        ],
        None => vec![row.button(get).into()],
    };
    lines.extend(problem);
    lines
}

fn cleanup(state: &VoiceState) -> Row<'static, Press> {
    let on = state.settings.clean_up;
    let note = match (&state.editor, on) {
        (_, false) => "Keep the original words and apply saved spellings and snippets.".to_owned(),
        (Some(name), true) => format!(
            "{name} gets the words, not the sound. After eight seconds Togle keeps the original words."
        ),
        (None, true) => {
            "Without a cleanup model or after eight seconds, keep the original words.".to_owned()
        }
    };
    let press = save(&state.settings, |settings| settings.clean_up = !on);
    Row::new("Clean up what I say")
        .note(note)
        .switch(on, Some(press))
}

fn history(settings: &VoiceSettings) -> Row<'static, Press> {
    let on = settings.keep_history;
    let press = save(settings, |settings| settings.keep_history = !on);
    Row::new("Keep recent dictations")
        .note("Keep the last 50 for seven days, encrypted on this computer.")
        .switch(on, Some(press))
}

fn listens(settings: &VoiceSettings) -> Row<'static, Press> {
    let ways = [
        (Keys::Hold, "While I hold the key"),
        (Keys::Once, "From one press to the next"),
    ];
    let chosen = ways.iter().position(|(way, _)| *way == settings.press);
    let options = ways.map(|(way, words)| {
        let press = save(settings, |settings| settings.press = way);
        (words.to_owned(), press)
    });
    Row::new("Togle listens").pick(chosen, options.into())
}

fn bar(settings: &VoiceSettings) -> Row<'static, Press> {
    let on = settings.show_bar;
    let press = save(settings, |settings| settings.show_bar = !on);
    Row::new("Keep the voice bar on screen")
        .note("When off, it shows only while you dictate.")
        .switch(on, Some(press))
}

/// The start of a long text.
fn seen(text: &str) -> String {
    match text.char_indices().nth(SEEN) {
        Some((end, _)) => format!("{}…", text[..end].trim_end()),
        None => text.to_owned(),
    }
}

/// The fields for one entry, their button and the entries below.
fn editor<'a>(
    kind: Kind,
    fields: Line<'a, Press>,
    (id, ready, reason): (Option<u64>, bool, Option<String>),
    waits: bool,
    entries: Vec<(u64, String, String)>,
) -> Vec<Line<'a, Press>> {
    let words = match (waits, id, kind) {
        (true, ..) => "Saving…",
        (_, Some(_), _) => "Save changes",
        (_, None, Kind::Word) => "Add term",
        (_, None, Kind::Snippet) => "Add snippet",
    };
    let mut buttons =
        vec![Button::new(Look::Soft, words, Press::Write(kind)).when(ready && !waits)];
    if id.is_some() {
        let leave = Button::new(Look::Text, "Cancel", Press::Leave(kind));
        buttons.push(leave.when(!waits));
    }
    let mut lines = vec![fields];
    lines.extend(reason.map(Line::Small));
    lines.push(Line::Buttons(buttons));
    let free = id.is_none() && !waits;
    let rows = entries.into_iter().map(|(own, name, note)| {
        let edit = Button::new(Look::Text, "Edit", Press::Edit(kind, own));
        let remove = Button::icon(Symbol::SmallX, format!("Remove {name}"), Press::Remove(own));
        let label = format!("Edit {name}");
        Row::new(name)
            .note(note)
            .button(edit.label(label).when(free))
            .button(remove.when(free))
    });
    let rows: Vec<_> = rows.collect();
    if !rows.is_empty() {
        lines.push(Line::Entries(rows));
    }
    lines
}

fn words<'a>(draft: &'a mut Draft, known: &Vocabulary, waits: bool) -> More<'a, Press> {
    let state = draft.check(Kind::Word, known);
    let state = (draft.id, state.0, state.1);
    let write = (state.1 && !waits).then_some(Press::Write(Kind::Word));
    let spelling = Field::new("Spelling", &mut draft.phrase)
        .hint("Togle")
        .limit(WORD)
        .enter(write.clone())
        .enabled(!waits);
    let heard = Field::new("Heard as", &mut draft.value)
        .hint("toggle (optional)")
        .limit(WORD)
        .enter(write)
        .enabled(!waits);
    let entries = known.words.iter().map(|word| {
        let heard = match word.heard_as.as_str() {
            "" => String::new(),
            heard => format!("Heard as “{heard}”"),
        };
        (word.id, word.word.clone(), heard)
    });
    let fields = Line::Pair(vec![spelling, heard]);
    let lines = editor(Kind::Word, fields, state, waits, entries.collect());
    More::new(
        format!("Names and terms · {} / {WORDS}", known.words.len()),
        lines,
    )
    .key("names and terms")
    .close()
}

fn snippets<'a>(draft: &'a mut Draft, known: &Vocabulary, waits: bool) -> More<'a, Press> {
    let state = draft.check(Kind::Snippet, known);
    let state = (draft.id, state.0, state.1);
    let phrase = Field::new("Spoken phrase", &mut draft.phrase)
        .hint("my work email")
        .limit(WORD)
        .enabled(!waits);
    let text = Field::new("Text to insert", &mut draft.value)
        .hint("Your email, signature or a reply you often use")
        .lines()
        .limit(TEXT)
        .enabled(!waits);
    let saved = known.snippets.iter();
    let entries = saved.map(|one| (one.id, one.phrase.clone(), seen(&one.text)));
    let mut lines = vec![Line::Field(phrase)];
    let fields = Line::Field(text);
    lines.extend(editor(
        Kind::Snippet,
        fields,
        state,
        waits,
        entries.collect(),
    ));
    More::new(
        format!("Snippets · {} / {SNIPPETS}", known.snippets.len()),
        lines,
    )
    .key("snippets")
    .close()
}

/// Shows what the saved words and snippets do, without a microphone.
fn sample<'a>(text: &'a mut String, result: Option<&str>) -> More<'a, Press> {
    let empty = text.trim().is_empty();
    let mut buttons = vec![Button::new(Look::Soft, "Preview text", Press::Try).when(!empty)];
    if !empty || result.is_some() {
        buttons.push(Button::new(Look::Text, "Reset sample", Press::Clear));
    }
    let field = Field::new("Sample text", text)
        .hint("Write what you would say")
        .lines()
        .limit(TEXT);
    let mut lines = vec![
        Line::Small("Text only. The microphone, clipboard and other apps stay untouched.".into()),
        Line::Field(field),
        Line::Buttons(buttons),
    ];
    if let Some(result) = result {
        lines.push(Line::Review(vec![
            Line::Small("Preview result".into()),
            Line::Text(result.to_owned()),
        ]));
    }
    More::new("Try sample text", lines).close()
}

/// The dictations that this computer kept.
fn recent(kept: &[Receipt]) -> Option<Line<'static, Press>> {
    if kept.is_empty() {
        return None;
    }
    let rows = kept.iter().map(|one| {
        let to = match one.destination.trim() {
            "" => "Dictation",
            to => to,
        };
        let copy = Button::new(Look::Text, "Copy", Press::Copy(one.text.clone()));
        let label = format!("Copy the dictation “{}”", seen(&one.text));
        Row::new(to).note(seen(&one.text)).button(copy.label(label))
    });
    let clear = Button::new(Look::Text, "Clear dictations", Press::Forget);
    let lines = vec![Line::Entries(rows.collect()), Line::Buttons(vec![clear])];
    let title = format!("Recent dictations · {}", kept.len());
    Some(
        More::new(title, lines)
            .key("recent dictations")
            .close()
            .into(),
    )
}

/// Which programs hear and correct the words.
fn models(state: &VoiceState) -> More<'static, Press> {
    let hears = "Parakeet recognizes 25 European languages. Whisper checks uncertain passages and handles other languages.";
    let hears = match &state.speech {
        SpeechState::Ready { with } => format!("{hears} In use: {with}."),
        _ => hears.to_owned(),
    };
    let rows = [
        ("Speech recognition on this computer", hears.as_str()),
        (
            "Online recognition is a separate choice",
            "The OpenAI option sends audio and bills your saved key.",
        ),
        (
            "Optional text cleanup",
            "A connected model can receive words for punctuation and corrections. Audio and snippet contents stay out of cleanup.",
        ),
        (
            "Inserting text",
            "Windows can type in other apps. macOS and Linux use fields inside Togle. The tray holds the last 10 dictations until you quit.",
        ),
    ];
    let rows = rows.map(|(title, note)| Row::new(title).note(note).into());
    More::new("Local speech models", rows.into())
}

/// "Downloading speech recognition · 120 of 868 MB", and the part of a hundred.
pub fn downloading(progress: InstallProgress) -> (String, u8) {
    const WHAT: &str = "Downloading speech recognition";
    let Some(total) = progress.total.filter(|total| *total > 0) else {
        return (format!("{WHAT}…"), 0);
    };
    let received = progress.received.min(total);
    let part = (received * 100 / total) as u8;
    let megabytes = |bytes: u64| (bytes as f64 / 1e6).round();
    let (received, total) = (megabytes(received), megabytes(total));
    (format!("{WHAT} · {received} of {total} MB"), part)
}

/// "574 MB", "1.9 GB".
pub fn size(bytes: u64) -> String {
    let bytes = bytes as f64;
    if bytes >= 1e9 {
        format!("{:.1} GB", bytes / 1e9)
    } else {
        format!("{} MB", (bytes / 1e6).round())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use togle_session::voice::Word;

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
            setup: None,
        }
    }

    fn view(state: &VoiceState) -> VoiceView<'_> {
        VoiceView {
            state,
            microphones: &[],
            history: &[],
            answers: 0,
            problem: None,
        }
    }

    #[test]
    fn a_word_is_changed_and_stays_until_the_host_took_it() {
        let state = state();
        let mut form = VoiceForm::default();
        assert_eq!(form.take(Press::Edit(Kind::Word, 7), &view(&state)), None);
        assert!(form.unfinished());
        form.word.phrase = " Togle Chat ".into();
        let saved = VoiceCommand::Edit(VocabularyEdit::Word {
            id: Some(7),
            word: "Togle Chat".into(),
            heard_as: "toggle".into(),
        });
        let write = Press::Write(Kind::Word);
        assert_eq!(form.take(write.clone(), &view(&state)), Some(saved));
        let second = form.take(Press::Remove(7), &view(&state));
        assert_eq!(second, None, "one change at a time");
        // A refusal keeps what was written.
        form.page(&VoiceView {
            answers: 1,
            problem: Some("That is too long."),
            ..view(&state)
        });
        assert!(form.unfinished());
        let again = VoiceView {
            answers: 1,
            ..view(&state)
        };
        assert!(form.take(write, &again).is_some());
        // An answer to an earlier question does not decide about it.
        form.page(&VoiceView {
            answers: 2,
            ..view(&state)
        });
        assert!(form.unfinished());
        let mut taken = state.clone();
        taken.vocabulary.words[0].word = "Togle Chat".into();
        form.page(&VoiceView {
            answers: 3,
            ..view(&taken)
        });
        assert!(!form.unfinished());
    }

    #[test]
    fn a_switch_turns_at_once_and_back_when_the_host_refuses() {
        let state = state();
        let mut form = VoiceForm::default();
        let press = save(&state.settings, |settings| settings.show_bar = false);
        let Press::Save(wanted) = press.clone() else {
            unreachable!()
        };
        let sent = form.take(press, &view(&state));
        assert_eq!(sent, Some(VoiceCommand::Save((*wanted).clone())));
        form.page(&view(&state));
        assert_eq!(form.saving.as_ref().map(|(saved, _)| saved), Some(&*wanted));
        form.page(&VoiceView {
            answers: 1,
            problem: Some("The disk is full."),
            ..view(&state)
        });
        assert!(form.saving.is_none());
    }

    #[test]
    fn the_sample_text_shows_the_saved_words() {
        let mut state = state();
        state.vocabulary.snippets = vec![togle_session::voice::Snippet {
            id: 8,
            phrase: "my work email".into(),
            text: "alex@northstar.example".into(),
        }];
        let mut form = VoiceForm {
            sample: "Write to my work email about toggle".into(),
            ..VoiceForm::default()
        };
        assert_eq!(form.take(Press::Try, &view(&state)), None);
        assert_eq!(
            form.result.as_deref(),
            Some("Write to alex@northstar.example about Togle")
        );
        assert!(!form.unfinished(), "a sample is nothing to save");
    }

    #[test]
    fn an_entry_that_the_host_would_refuse_is_not_sent() {
        let mut state = state();
        let mut draft = Draft::default();
        assert_eq!(draft.check(Kind::Word, &state.vocabulary), (false, None));
        draft.phrase = "Togle".into();
        let (ready, reason) = draft.check(Kind::Word, &state.vocabulary);
        assert!(!ready && reason.is_some(), "it is in the list already");
        draft.phrase = "Geni".into();
        assert_eq!(draft.check(Kind::Word, &state.vocabulary), (true, None));
        // A snippet without its text is still being written.
        let unfinished = draft.check(Kind::Snippet, &state.vocabulary);
        assert_eq!(unfinished, (false, None));
        state.vocabulary.words = (0..WORDS as u64)
            .map(|id| Word {
                id,
                word: format!("word {id}"),
                heard_as: String::new(),
            })
            .collect();
        let (ready, reason) = draft.check(Kind::Word, &state.vocabulary);
        assert!(!ready && reason.is_some());
        let (_, reason) = Draft::default().check(Kind::Word, &state.vocabulary);
        assert_eq!(
            reason.as_deref(),
            Some("Remove or edit an entry to make room.")
        );
    }

    #[test]
    fn a_long_text_shows_its_start() {
        assert_eq!(seen("Two boxes."), "Two boxes.");
        let long = "ä".repeat(SEEN + 1);
        assert_eq!(seen(&long).chars().count(), SEEN + 1);
        assert!(seen(&long).ends_with('…'));
    }
}
