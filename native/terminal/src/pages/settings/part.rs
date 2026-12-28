//! What a page of the settings consists of. `K` is what a control means. The
//! caller chooses it and gets it back when someone uses the control.
use super::{Act, Usage, suggestions::Suggestions};
use crate::{
    ui::{AgentMark, MenuItem, Symbol, menu},
    view::{El, Look},
};
use egui::{
    Color32, Context, Id, Key, Rect, Response, ScrollArea, Ui, pos2, text_edit::TextEditState,
};
use std::hash::Hash;

/// A page, from top to bottom.
pub type Page<'a, K> = Vec<Part<'a, K>>;

pub enum Part<'a, K> {
    Block(Block<'a, K>),
    /// A title of its own with a line below it, which may be empty.
    Title(String, String),
    /// Quiet words about the page.
    About(String),
    Small(Vec<Word<K>>),
    Note(Symbol, String),
    Problem(String),
    /// One of a few choices, all in sight.
    Seg(Seg<K>),
    Tiles(Vec<Tile<K>>),
    Button(Button<K>),
    /// A line outside any box.
    Line(Line<'a, K>),
    /// What a form is about, above its fields.
    Lead(String),
    /// The buttons that finish a form, at its end.
    Actions(Vec<Button<K>>),
    /// A large number with a line above and below it.
    Total(String, String, String),
    Usage(Usage),
    Own(El<'a, Act<K>>),
}

impl<'a, K> From<Block<'a, K>> for Part<'a, K> {
    fn from(block: Block<'a, K>) -> Self {
        Self::Block(block)
    }
}

impl<K> From<Button<K>> for Part<'_, K> {
    fn from(button: Button<K>) -> Self {
        Self::Button(button)
    }
}

/// Words in a sentence. Some of them can be pressed.
pub enum Word<K> {
    Plain(String),
    Link(String, K),
}

/// A box with lines, and a title over it.
pub struct Block<'a, K> {
    pub(super) title: String,
    /// The title is as large as the one of a part of the page.
    pub(super) large: bool,
    pub(super) pick: Option<Pick<K>>,
    pub(super) lines: Vec<Line<'a, K>>,
    /// It is a form, with more room between its lines.
    pub(super) form: bool,
    /// Scrolls into view in this frame.
    pub(super) reveal: bool,
}

impl<K> Default for Block<'_, K> {
    fn default() -> Self {
        Self {
            title: String::new(),
            large: false,
            pick: None,
            lines: Vec::new(),
            form: false,
            reveal: false,
        }
    }
}

impl<'a, K> Block<'a, K> {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            ..Self::default()
        }
    }

    /// Several fields that belong together, with their buttons.
    pub fn form() -> Self {
        Self {
            form: true,
            ..Self::default()
        }
    }

    /// Puts a choice beside a large title.
    pub fn pick(mut self, pick: Option<Pick<K>>) -> Self {
        self.large = true;
        self.pick = pick;
        self
    }

    pub fn line(mut self, line: impl Into<Line<'a, K>>) -> Self {
        self.lines.push(line.into());
        self
    }

    pub fn lines(mut self, lines: impl IntoIterator<Item = Line<'a, K>>) -> Self {
        self.lines.extend(lines);
        self
    }

    pub fn reveal(mut self, reveal: bool) -> Self {
        self.reveal = reveal;
        self
    }

    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }
}

/// A line of a block.
pub enum Line<'a, K> {
    Row(Row<'a, K>),
    /// The looks of the whole app.
    Looks(Vec<AppLook<K>>),
    Screen(Screen),
    More(More<'a, K>),
    /// Something to read or to fill in before the next step.
    Review(Vec<Line<'a, K>>),
    Title(String),
    /// The title of a review.
    Strong(String),
    Text(String),
    Small(String),
    Problem(String),
    Warning(String),
    Field(Field<'a, K>),
    /// Fields beside each other, or below each other on a narrow page.
    Pair(Vec<Field<'a, K>>),
    /// What someone saved. A long list scrolls.
    Entries(Vec<Row<'a, K>>),
    /// Buttons beside each other.
    Buttons(Vec<Button<K>>),
    /// A button as wide as the form around it.
    Button(Button<K>),
    /// An account with its button.
    Account {
        name: String,
        address: String,
        button: Option<Button<K>>,
    },
    /// The agent of an account and what it is used for.
    Agent {
        mark: AgentMark,
        title: String,
        note: String,
        press: K,
    },
    /// One tool of an account.
    Tool(Tool<K>),
    /// Things to choose from. A long list scrolls.
    List(Vec<Choice<K>>),
    Own(El<'a, Act<K>>),
}

impl<'a, K> From<Row<'a, K>> for Line<'a, K> {
    fn from(row: Row<'a, K>) -> Self {
        Self::Row(row)
    }
}

impl<'a, K> From<Field<'a, K>> for Line<'a, K> {
    fn from(field: Field<'a, K>) -> Self {
        Self::Field(field)
    }
}

impl<'a, K> From<More<'a, K>> for Line<'a, K> {
    fn from(more: More<'a, K>) -> Self {
        Self::More(more)
    }
}

/// One of the things in a list.
pub struct Choice<K> {
    pub(super) title: String,
    pub(super) note: String,
    pub(super) on: bool,
    pub(super) label: Option<String>,
    /// `None` is one that can't be chosen now.
    pub(super) press: Option<K>,
}

impl<K> Choice<K> {
    pub fn new(title: impl Into<String>, press: K) -> Self {
        Self {
            title: title.into(),
            note: String::new(),
            on: false,
            label: None,
            press: Some(press),
        }
    }

    pub fn note(mut self, note: impl Into<String>) -> Self {
        self.note = note.into();
        self
    }

    /// Its name for a screen reader, when its title alone is not enough.
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Whether it is the chosen one.
    pub fn on(mut self, on: bool) -> Self {
        self.on = on;
        self
    }

    /// Whether it can be chosen now.
    pub fn when(mut self, usable: bool) -> Self {
        if !usable {
            self.press = None;
        }
        self
    }
}

pub struct Tool<K> {
    pub symbol: Symbol,
    pub title: String,
    pub note: String,
    /// The note tells of a problem.
    pub trouble: bool,
    pub label: String,
    pub press: K,
}

/// A title, a note below it, and what can be changed beside them.
pub struct Row<'a, K> {
    pub(super) mark: Option<Mark>,
    pub(super) title: String,
    pub(super) note: String,
    pub(super) trouble: bool,
    pub(super) ends: Vec<End<'a, K>>,
}

/// What stands before a row.
pub enum Mark {
    Symbol(Symbol),
    Agent(AgentMark),
    Face(String, Color32),
    Geni,
    /// The mark of Togle beside its plan.
    Orb,
}

impl<'a, K> Row<'a, K> {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            mark: None,
            title: title.into(),
            note: String::new(),
            trouble: false,
            ends: Vec::new(),
        }
    }

    pub fn note(mut self, note: impl Into<String>) -> Self {
        self.note = note.into();
        self
    }

    /// The note in the color of a warning.
    pub fn trouble(mut self, note: impl Into<String>) -> Self {
        self.trouble = true;
        self.note(note)
    }

    pub fn mark(mut self, mark: Mark) -> Self {
        self.mark = Some(mark);
        self
    }

    pub fn end(mut self, end: End<'a, K>) -> Self {
        self.ends.push(end);
        self
    }

    /// A switch that has the name of the row. `None` is one that can't be
    /// used now.
    pub fn switch(self, on: bool, set: Option<K>) -> Self {
        let label = self.title.clone();
        self.switch_as(label, on, set)
    }

    pub fn switch_as(self, label: impl Into<String>, on: bool, set: Option<K>) -> Self {
        let label = label.into();
        self.end(End::Switch { label, on, set })
    }

    /// A list to choose from that has the name of the row.
    pub fn pick(self, chosen: Option<usize>, options: Vec<(String, K)>) -> Self {
        let pick = Pick::new(self.title.clone(), chosen, options);
        self.end(End::Pick(pick))
    }

    pub fn button(self, button: Button<K>) -> Self {
        self.end(End::Button(button))
    }
}

/// What stands at the end of a row.
pub enum End<'a, K> {
    Switch {
        label: String,
        on: bool,
        set: Option<K>,
    },
    Pick(Pick<K>),
    Button(Button<K>),
    /// Actions behind one button.
    Menu(Pick<K>),
    /// Buttons and words that belong together, at their usual size.
    Group(Vec<End<'a, K>>),
    Strong(String),
    /// Quiet words in place of a control.
    Small(String),
    /// Keys to press.
    Keys(String),
    Symbol(Symbol),
    /// A short text field.
    Field(Field<'a, K>),
}

/// A list to choose from.
pub struct Pick<K> {
    pub(super) label: String,
    pub(super) chosen: Option<usize>,
    pub(super) options: Vec<(String, K)>,
    /// Shows while nothing of the list is chosen.
    pub(super) hint: String,
    pub(super) enabled: bool,
    /// These options take something away.
    pub(super) danger: Vec<usize>,
}

impl<K> Pick<K> {
    pub fn new(label: impl Into<String>, chosen: Option<usize>, options: Vec<(String, K)>) -> Self {
        Self {
            label: label.into(),
            chosen,
            options,
            hint: String::new(),
            enabled: true,
            danger: Vec::new(),
        }
    }

    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = hint.into();
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// The last option takes something away.
    pub fn danger(mut self) -> Self {
        self.danger.extend(self.options.len().checked_sub(1));
        self
    }

    pub(super) fn value(&self) -> &str {
        let chosen = self.chosen.and_then(|chosen| self.options.get(chosen));
        chosen.map_or(&self.hint, |(words, _)| words)
    }
}

/// The height from which on a list scrolls.
const LONGEST: f32 = 320.;

/// The open list of a [`Pick`], which lies over the page.
pub(super) struct Menu<K> {
    pub label: String,
    pub chosen: Option<usize>,
    pub options: Vec<(String, K)>,
    pub danger: Vec<usize>,
}

impl<K> Menu<K> {
    pub fn key(&self) -> (&'static str, String) {
        ("menu", self.label.clone())
    }

    pub fn show(self, opener: &Response) -> Option<K> {
        let taken = menu(opener, |ui| {
            let long = ScrollArea::vertical().max_height(LONGEST);
            long.show(ui, |ui| self.rows(ui)).inner
        });
        let at = taken.flatten()?;
        self.options.into_iter().nth(at).map(|(_, set)| set)
    }

    fn rows(&self, ui: &mut Ui) -> Option<usize> {
        let focused = ui.memory(|memory| memory.focused());
        let seen = ui.id().with("in-sight");
        let moved = ui.data_mut(|data| {
            let before: Option<Id> = data.get_temp(seen);
            data.insert_temp(seen, focused.unwrap_or(Id::NULL));
            before.is_some_and(|before| Some(before) != focused)
        });
        let mut taken = None;
        for (at, (words, _)) in self.options.iter().enumerate() {
            let mut item = MenuItem::new(words);
            if let Some(chosen) = self.chosen {
                item = item.checked(chosen == at);
            }
            if self.danger.contains(&at) {
                item = item.danger();
            }
            let (id, top) = (ui.next_auto_id(), ui.cursor().min);
            if item.show(ui, true) {
                taken = Some(at);
            }
            // The arrow keys bring the next row into sight.
            if moved && focused == Some(id) {
                let row = Rect::from_min_max(top, pos2(top.x, ui.cursor().top()));
                ui.scroll_to_rect(row, None);
            }
        }
        taken
    }
}

pub struct Button<K> {
    pub(super) look: Look,
    pub(super) symbol: Option<Symbol>,
    pub(super) words: String,
    pub(super) label: Option<String>,
    /// `None` is one that can't be used now.
    pub(super) press: Option<K>,
    /// Why it can't be used, or what it does.
    pub(super) tip: String,
}

impl<K> Button<K> {
    pub fn new(look: Look, words: impl Into<String>, press: impl Into<Option<K>>) -> Self {
        Self {
            look,
            symbol: None,
            words: words.into(),
            label: None,
            press: press.into(),
            tip: String::new(),
        }
    }

    /// Only an icon. Its name shows beside the pointer.
    pub fn icon(symbol: Symbol, label: impl Into<String>, press: impl Into<Option<K>>) -> Self {
        Self::new(Look::Plain, "", press)
            .symbol(symbol)
            .label(label)
    }

    pub fn symbol(mut self, symbol: Symbol) -> Self {
        self.symbol = Some(symbol);
        self
    }

    /// Its name for a screen reader, when its words alone are not enough.
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn tip(mut self, tip: impl Into<String>) -> Self {
        self.tip = tip.into();
        self
    }

    /// Whether it can be used now.
    pub fn when(mut self, usable: bool) -> Self {
        if !usable {
            self.press = None;
        }
        self
    }
}

/// Something that someone types.
pub struct Field<'a, K> {
    pub(super) id: Id,
    pub(super) title: String,
    pub(super) hint: String,
    pub(super) text: &'a mut String,
    pub(super) suggestions: Option<Suggestions<K>>,
    /// More than one line.
    pub(super) lines: bool,
    /// Shows dots instead of the text.
    pub(super) secret: bool,
    /// The most characters that it takes.
    pub(super) limit: usize,
    /// What the Enter key means.
    pub(super) enter: Option<K>,
    /// What leaving it means.
    pub(super) leave: Option<K>,
    /// Takes the keys when it shows for the first time.
    pub(super) start: bool,
    pub(super) enabled: bool,
}

/// Where egui keeps the cursor of the field with this title, and what was
/// undone in it. A field that held a secret forgets both.
pub fn field_id(title: &str) -> Id {
    Id::new(("settings-field", title))
}

/// Drops a used secret from the undo history that egui keeps for its field.
pub fn forget(ctx: &Context, title: &str) {
    let field = field_id(title);
    ctx.memory_mut(|memory| memory.surrender_focus(field));
    ctx.data_mut(|data| data.remove::<TextEditState>(field));
}

impl<'a, K> Field<'a, K> {
    pub fn new(title: impl Into<String>, text: &'a mut String) -> Self {
        let title = title.into();
        Self {
            id: field_id(&title),
            title,
            hint: String::new(),
            text,
            suggestions: None,
            lines: false,
            secret: false,
            limit: usize::MAX,
            enter: None,
            leave: None,
            start: false,
            enabled: true,
        }
    }

    /// Tells it from others with the same title on the page.
    pub fn key(mut self, key: impl Hash) -> Self {
        self.id = self.id.with(key);
        self
    }

    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = hint.into();
        self
    }

    /// A dropdown filtered by the words typed into this field. Without an
    /// empty message the field accepts custom values and hides exact matches.
    pub fn suggest(
        mut self,
        label: &str,
        choices: Vec<(String, String, K)>,
        empty: Option<&'static str>,
    ) -> Self {
        self.suggestions = Some(Suggestions::new(label, self.text, choices, empty));
        self
    }

    pub fn lines(mut self) -> Self {
        self.lines = true;
        self
    }

    pub fn secret(mut self) -> Self {
        self.secret = true;
        self
    }

    pub fn limit(mut self, limit: usize) -> Self {
        self.limit = limit;
        self
    }

    pub fn enter(mut self, enter: impl Into<Option<K>>) -> Self {
        self.enter = enter.into();
        self
    }

    pub fn leave(mut self, leave: impl Into<Option<K>>) -> Self {
        self.leave = leave.into();
        self
    }

    pub fn start(mut self) -> Self {
        self.start = true;
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
}

/// What the keys mean in a field that shows.
pub(super) struct Typed<K> {
    pub id: Id,
    pub suggestions: Option<Suggestions<K>>,
    pub enter: Option<K>,
    pub leave: Option<K>,
    pub start: bool,
}

impl<K: Clone> Typed<K> {
    /// The Enter key in it. Call it before the field shows, because the field
    /// gives the keys back on Enter.
    pub fn sent(&self, ctx: &Context) -> Option<K> {
        let here = ctx.memory(|memory| memory.has_focus(self.id));
        if !here {
            return None;
        }
        if let Some(list) = &self.suggestions
            && let Some(taken) = list.key(ctx, self.id)
        {
            return Some(taken);
        }
        let pressed = ctx.input(|input| input.key_pressed(Key::Enter));
        pressed.then(|| self.enter.clone()).flatten()
    }

    /// Whether someone went on to something else. Call it after it showed.
    pub fn left(self, ctx: &Context) -> Option<K> {
        let here = ctx.memory(|memory| memory.has_focus(self.id));
        let pass = ctx.cumulative_pass_nr();
        // Whether it had the keys, and when it showed for the last time.
        let known = self.id.with("typing");
        let before = ctx.data_mut(|data| {
            let before: Option<(bool, u64)> = data.get_temp(known);
            data.insert_temp(known, (here, pass));
            before.filter(|(_, last)| last + 2 >= pass)
        });
        match before {
            None if self.start => ctx.memory_mut(|memory| memory.request_focus(self.id)),
            Some((true, _)) if !here => return self.leave,
            _ => {}
        }
        None
    }
}

/// Lines that show after a press on their title.
pub struct More<'a, K> {
    pub(super) title: String,
    pub(super) lines: Vec<Line<'a, K>>,
    /// Shows its lines from the start.
    pub(super) open: bool,
    /// It lists the tools of an account.
    pub(super) tools: bool,
    /// Its fields stand close together.
    pub(super) close: bool,
    /// Tells it from others with the same title.
    pub(super) key: String,
}

impl<'a, K> More<'a, K> {
    pub fn new(title: impl Into<String>, lines: Vec<Line<'a, K>>) -> Self {
        let title = title.into();
        Self {
            key: title.clone(),
            title,
            lines,
            open: false,
            tools: false,
            close: false,
        }
    }

    pub fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }

    /// Leaves less room between its fields.
    pub fn close(mut self) -> Self {
        self.close = true;
        self
    }

    /// The tools of an account, whose name tells them from other tools.
    pub fn tools(mut self, account: &str) -> Self {
        self.tools = true;
        self.key = format!("tools of {account}");
        self
    }

    /// Keeps it open while the words of its title change.
    pub fn key(mut self, key: impl Into<String>) -> Self {
        self.key = key.into();
        self
    }
}

/// A look of the whole app.
pub struct AppLook<K> {
    pub kind: Appearance,
    pub chosen: bool,
    pub press: K,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Appearance {
    Light,
    Dark,
    System,
}

impl Appearance {
    pub const ALL: [Self; 3] = [Self::Light, Self::Dark, Self::System];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Light => "Light",
            Self::Dark => "Dark",
            Self::System => "System",
        }
    }
}

/// How a terminal writes.
pub struct Screen {
    pub size: f32,
    pub fill: Color32,
    pub ink: Color32,
    /// The color of the words before a command.
    pub mark: Color32,
    pub prompt: String,
    pub command: String,
    pub answer: String,
}

pub struct Seg<K> {
    pub label: String,
    pub chosen: usize,
    pub options: Vec<(String, Option<Symbol>, K)>,
}

/// A computer or a phone to choose.
pub struct Tile<K> {
    pub symbol: Symbol,
    pub name: String,
    pub state: String,
    pub online: bool,
    pub chosen: bool,
    pub press: K,
}
